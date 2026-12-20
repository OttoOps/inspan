use super::{Connection, Link, OptionalExtension, Result, Stamp, Store, Tell, Value, WaitingItem, bail, params};
use crate::board::BOARD;
use crate::clock::{iso, parse_ts, plus_minutes};
use crate::exception::{ExceptionCard, ExceptionScope, Outcome};
use crate::wf::header;
use anyhow::ensure;
use rusqlite::TransactionBehavior;
use serde_json::json;

fn link(c: &Connection, thread: &str) -> Result<Option<Link>> {
    let raw: Option<String> =
        c.query_row("SELECT data FROM links WHERE child = ?1", [thread], |r| r.get(0)).optional()?;
    Ok(raw.as_deref().map(serde_json::from_str).transpose()?)
}

fn active(c: &Connection, thread: &str) -> Result<Option<Link>> {
    let caller = link(c, thread)?;
    ensure!(caller.as_ref().is_none_or(|l| !l.closed), "the requesting thread's link has closed");
    Ok(caller)
}

fn binding(c: &Connection, thread: &str) -> Result<Option<Stamp>> {
    Ok(active(c, thread)?.as_ref().map(Link::stamp))
}

fn still_bound(link: Option<&Link>, data: &Value) -> bool {
    link.is_none_or(|l| !l.closed) && mark(link.map(Link::stamp)) == data["binding"]
}

fn mark(stamp: Option<Stamp>) -> Value {
    json!(stamp.map(|s| [s.binding, s.epoch]))
}

fn same_request(saved: &Value, request: &ExceptionCard) -> bool {
    let without_ticket = |mut value: Value| {
        if let Some(fields) = value.as_object_mut() {
            fields.remove("ticket");
        }
        value
    };
    without_ticket(saved.clone()) == without_ticket(json!(request))
}

fn trusted(c: &Connection, session: Option<i64>, at: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM board_sessions WHERE seq = ?1 AND token_hash LIKE 'approval:%' AND expires_at > ?2)",
        params![session, at], |r| r.get(0),
    )?)
}

impl Store {
    pub(crate) fn exception_ticket(&self, thread: &str, data: &Value) -> Result<Option<String>> {
        let worker = self.links_where(
            "WHERE child = ?1 AND closed = 0 AND EXISTS (
               SELECT 1 FROM links AS ticket WHERE ticket.child = links.parent AND ticket.parent = ?2 AND ticket.closed = 0
             )",
            params![thread, BOARD],
        )?.pop();
        Ok(worker.filter(|w| w.role == "worker" && still_bound(Some(w), data)).map(|w| w.parent))
    }

    pub(crate) fn open_exception(&self, request: ExceptionCard, mut item: WaitingItem) -> Result<Value> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let stamp = binding(&tx, &request.thread)?;
        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT id, data FROM waiting WHERE owner = ?1
             AND json_valid(data) AND json_extract(data, '$.kind') = 'exception'
             AND (resolved_at IS NULL OR json_extract(data, '$.decision') = 'pushing')
             AND json_extract(data, '$.exception.thread') = ?2",
                params![BOARD, request.thread],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((id, raw)) = existing {
            let data: Value = serde_json::from_str(&raw)?;
            let old: ExceptionCard = serde_json::from_value(data["exception"].clone())?;
            ensure!(data["decision"] != "pushing", "push {} is in progress. Wait for its result", old.request);
            if old.scope == request.scope
                && old.review == request.review
                && old.project == request.project
                && data["binding"] == mark(stamp)
            {
                return Ok(old.pending(&id));
            }
            bail!(
                "one exception is already pending on card {id}. To withdraw it call wf.exception.cancel({{request: \"{}\"}})",
                old.request
            );
        }
        let (idx, id) = Self::waiting_slot(&tx, BOARD)?;
        item.id = id;
        let data = json!({"kind": "exception", "exception": request, "binding": mark(stamp), "options": []});
        Self::insert_waiting(&tx, BOARD, &item, Some(&data))?;
        tx.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![format!("waiting_cursor:{BOARD}"), idx.to_string()],
        )?;
        self.commit(tx)?;
        Ok(request.pending(&item.id))
    }

    pub(crate) fn resolve_exception(
        &self,
        seq: i64,
        request: &ExceptionCard,
        outcome: Outcome,
        at: &str,
        session: Option<i64>,
    ) -> Result<Option<String>> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let finishing = outcome.finishes_push();
        let raw: Option<String> = tx
            .query_row(
                "SELECT data FROM waiting WHERE owner = ?1 AND seq = ?2
                 AND ((NOT ?3 AND resolved_at IS NULL) OR (?3 AND json_extract(data, '$.decision') = 'pushing'))",
                params![BOARD, seq, finishing],
                |r| r.get(0),
            )
            .optional()?;
        let Some(raw) = raw else {
            if matches!(outcome, Outcome::Expired | Outcome::Unconfirmed | Outcome::Reassigned) {
                return Ok(None);
            }
            bail!("this request has already closed");
        };
        let data: Value = serde_json::from_str(&raw)?;
        ensure!(data["kind"] == "exception" && same_request(&data["exception"], request), "the request changed");
        let live = link(&tx, &request.thread)?;
        let current = still_bound(live.as_ref(), &data);
        if current && outcome == Outcome::Reassigned {
            return Ok(None);
        }
        if matches!(outcome, Outcome::Approved | Outcome::Pushing) {
            ensure!(
                matches!(request.scope, ExceptionScope::GithubPush(_)) == (outcome == Outcome::Pushing),
                "this decision does not match the requested action"
            );
            ensure!(trusted(&tx, session, at)?, "this approval session expired or was revoked");
            ensure!(current, "the requesting thread's link changed");
            ensure!(request.expires_at.as_str() > at, "this request expired");
        }
        if let Some(event) = outcome.activity(request)
            && let ExceptionScope::GithubPush(push) = &request.scope
        {
            let handle = Self::msg_insert(&tx, BOARD, BOARD, "event", &event, at)?;
            tx.execute(
                "UPDATE messages SET project_id = ?2, repo = ?3 WHERE seq = ?1",
                params![super::handle_seq(&handle), request.project, push.repo],
            )?;
        }
        tx.execute(
            "UPDATE waiting SET resolved_at = ?3, note = ?4, data = json_set(data, '$.decision', ?5, '$.approver', ?6, '$.detail', ?7)
             WHERE owner = ?1 AND seq = ?2",
            params![BOARD, seq, at, outcome.note(), outcome.status(), session.or_else(|| data["approver"].as_i64()),outcome.detail()],
        )?;
        let handle = if current && !matches!(outcome, Outcome::Cancelled | Outcome::Pushing) {
            let body = outcome.message(request);
            let tell = Tell {
                from: BOARD,
                to: &request.thread,
                stamp: live.as_ref().map(Link::stamp),
                kind: "reply",
                body: &body,
            };
            let handle = Self::queue_tell(&tx, tell, at, |h| format!("{}\n{body}", header("reply", BOARD, h, None)))?;
            tx.execute(
                "UPDATE outbox SET pinned = 1, client_request_id = ?2 WHERE handle = ?1",
                params![handle, format!("inspan-exception-{}", request.request)],
            )?;
            Some(handle)
        } else {
            None
        };
        self.commit(tx)?;
        Ok(handle)
    }

    pub(crate) fn due_exceptions(&self, now: &str, cutoff: &str) -> Result<Vec<(i64, ExceptionCard, Outcome)>> {
        let conn = self.lock();
        let mut st = conn.prepare(
            "SELECT seq, data, resolved_at IS NULL FROM waiting
             WHERE owner = ?1 AND json_valid(data) AND json_extract(data, '$.kind') = 'exception'
             AND (resolved_at IS NULL OR (resolved_at <= ?2 AND json_extract(data, '$.decision') = 'pushing'))",
        )?;
        let mut rows = st.query(params![BOARD, cutoff])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let mut data: Value = serde_json::from_str(&row.get::<_, String>(1)?)?;
            let request: ExceptionCard = serde_json::from_value(data["exception"].take())?;
            let outcome = if !row.get::<_, bool>(2)? {
                Outcome::Unconfirmed
            } else if !still_bound(link(&conn, &request.thread)?.as_ref(), &data) {
                Outcome::Reassigned
            } else if request.expires_at.as_str() <= now {
                Outcome::Expired
            } else {
                continue;
            };
            out.push((row.get(0)?, request, outcome));
        }
        Ok(out)
    }

    pub(crate) fn check_push(&self, seq: i64, request: &ExceptionCard, now: &str) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let raw: String = tx.query_row(
            "SELECT data FROM waiting WHERE owner = ?1 AND seq = ?2 AND json_extract(data, '$.decision') = 'pushing'",
            params![BOARD, seq],
            |r| r.get(0),
        )?;
        let data: Value = serde_json::from_str(&raw)?;
        ensure!(
            same_request(&data["exception"], request) && data["binding"] == mark(binding(&tx, &request.thread)?),
            "the push request changed"
        );
        ensure!(
            request.expires_at.as_str() > now && trusted(&tx, data["approver"].as_i64(), now)?,
            "approval expired or was revoked"
        );
        Ok(())
    }

    pub(crate) fn take_exception(
        &self,
        me: &str,
        id: &str,
        at: &str,
        check: impl FnOnce(&ExceptionCard) -> Result<()>,
    ) -> Result<Value> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row: Option<(i64, String, Option<String>)> = tx
            .query_row(
                "SELECT seq, data, resolved_at FROM waiting WHERE owner = ?1
             AND json_valid(data) AND json_extract(data, '$.kind') = 'exception'
             AND json_extract(data, '$.exception.request') = ?2 AND json_extract(data, '$.exception.thread') = ?3",
                params![BOARD, id, me],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((seq, raw, resolved)) = row else { bail!("no such exception for this thread") };
        let data: Value = serde_json::from_str(&raw)?;
        let request: ExceptionCard = serde_json::from_value(data["exception"].clone())?;
        ensure!(data["binding"] == mark(binding(&tx, me)?), "the requesting thread's link changed");
        let state = |s: &str| json!({"request": id, "status": s});
        let Some(resolved) = resolved else {
            return Ok(state(if request.expires_at.as_str() <= at { "expired" } else { "pending" }));
        };
        match data["decision"].as_str() {
            Some("approved") if matches!(request.scope, ExceptionScope::Process { .. }) => {}
            Some(status @ ("pushing" | "pushed" | "unchanged" | "unconfirmed")) => return Ok(state(status)),
            Some(status @ ("stopped" | "rejected")) => {
                return Ok(json!({"request":id,"status":status,"detail":data["detail"]}));
            }
            Some("denied") => return Ok(state("denied")),
            Some("expired") => return Ok(state("expired")),
            _ => return Ok(state("cancelled")),
        }
        if !data["takenAt"].is_null() {
            return Ok(state("used"));
        }
        check(&request)?;
        if !trusted(&tx, data["approver"].as_i64(), at)? {
            return Ok(state("cancelled"));
        }
        let approved = parse_ts(&resolved).ok_or_else(|| anyhow::anyhow!("invalid decision time"))?;
        if iso(plus_minutes(approved, 60.0)).as_str() <= at || resolved.as_str() > at {
            return Ok(state("expired"));
        }
        tx.execute(
            "UPDATE waiting SET data = json_set(data, '$.takenAt', ?3), note = 'Approved once and claimed'
             WHERE owner = ?1 AND seq = ?2",
            params![BOARD, seq, at],
        )?;
        self.commit(tx)?;
        Ok(json!({"request": id, "status": "granted", "scope": request.scope}))
    }
}
