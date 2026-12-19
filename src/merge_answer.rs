use std::fs::{File, TryLockError};

use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::board::{BOARD, Card};
use crate::codehost::{Branch, Change, ChangeRef, CodeHost, Forge};
use crate::merge::MergeArgs;
use crate::reconcile::{CardPr, CardStage};
use crate::store::{Link, MergeWait, WaitStatus, Wake};
use crate::wf::{WATCHER, Wf, capped, header};
use crate::wf_pr::{chain_label, same_head};

const DONE: &str = "merged-in-code";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Answered {
    pub repo: String,
    pub pr: u64,
    pub head: String,
    #[serde(default)]
    pub pull_request_id: Option<String>,
    #[serde(default)]
    pub enqueuing: bool,
    #[serde(default)]
    pub misses: u32,
    pub ticket: String,
    pub worker: String,
    pub worker_label: String,
    pub answer: String,
    pub card: String,
    pub method: Option<String>,
    pub approved: Vec<String>,
    pub after: Vec<CardStage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

impl Answered {
    pub(crate) fn key(&self) -> String {
        key(&self.repo, self.pr)
    }

    pub(crate) fn matches(&self, change: &Change) -> bool {
        self.pull_request_id.as_ref().is_some_and(|id| !id.is_empty() && Some(id) == change.id.as_ref())
    }

    pub(crate) fn matches_head(&self, change: &Change) -> bool {
        self.matches(change) && self.head == change.head
    }

    fn change(&self) -> ChangeRef {
        ChangeRef::of_key(&self.repo, self.pr)
    }

    fn url(&self, host: &dyn CodeHost) -> String {
        host.url(&self.change())
    }

    fn merged(&self, host: &dyn CodeHost, commit: &str) -> String {
        match self.answer.as_str() {
            "" => format!(
                "{} merged on {} at {}, outside inspan (merge commit {commit})",
                self.url(host),
                self.change().forge.name(),
                short(commit)
            ),
            a => {
                format!(
                    "{} merged at {} on the user's {} (merge commit {commit})",
                    self.url(host),
                    short(commit),
                    json!(a)
                )
            }
        }
    }
}

pub(crate) enum MergeClaim {
    Board,
    Standalone(usize),
}

pub(crate) struct MergeLease<'a> {
    wf: &'a Wf,
    key: (String, u64),
    file: Option<File>,
}

impl Drop for MergeLease<'_> {
    fn drop(&mut self) {
        if let Some(file) = &self.file {
            let _ = file.unlock();
        }
        let mut claims = self.wf.merging.lock().unwrap_or_else(|e| e.into_inner());
        match claims.get_mut(&self.key) {
            Some(MergeClaim::Standalone(n)) if *n > 1 => *n -= 1,
            _ => {
                claims.remove(&self.key);
            }
        }
    }
}

pub(crate) enum Job<'a> {
    Merge(Box<Answered>, MergeLease<'a>),
    Done(Value),
    Reply((String, String)),
    Forward(MergeLease<'a>),
}

pub(crate) const ANSWERED: &str = "merge_answer:";

pub(crate) fn key(repo: &str, pr: u64) -> String {
    format!("{ANSWERED}{repo}#{pr}")
}

fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

fn full_sha(head: Option<&String>) -> Option<String> {
    head.filter(|h| h.len() == 40 && h.chars().all(|c| c.is_ascii_hexdigit())).map(|h| h.to_ascii_lowercase())
}

fn listed(ids: &[&str]) -> String {
    match ids {
        [] => String::new(),
        [one] => one.to_string(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// The bare words `merge_job` acts on as merge commands rather than forwarding them: `hold` and `fix` on a merge
/// gate, `requeue` on an approved card, and `ok` on an approved report.
pub(crate) fn merge_command(card: &Card, text: &str) -> bool {
    let Some(p) = card.pr.as_ref().filter(|_| card.worker.is_none()) else { return false };
    match text.trim().to_ascii_lowercase().as_str() {
        "hold" | "fix" => card.kind == "gate" && p.merge_gate,
        "requeue" => card.approval.is_some(),
        "ok" => card.approval.is_some() && card.kind == "report",
        _ => false,
    }
}

impl Wf {
    pub(crate) fn answered_get(&self, repo: &str, pr: u64) -> Result<Option<Answered>> {
        Ok(self.store.meta_get(&key(repo, pr))?.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub(crate) fn answered_all(&self) -> Result<Vec<Answered>> {
        self.store.merge_answers()
    }

    pub(crate) fn answered_put(&self, a: &Answered) -> Result<()> {
        self.store.meta_set(&a.key(), &serde_json::to_string(a)?)
    }

    pub(crate) fn answered_drop(&self, repo: &str, pr: u64) -> Result<()> {
        self.store.meta_del(&key(repo, pr)).map(|_| ())
    }

    pub(crate) fn try_lease_merge(&self, repo: &str, pr: u64) -> Result<Option<MergeLease<'_>>> {
        self.try_claim_merge(repo, pr, false)
    }

    pub(crate) fn try_claim_merge(&self, repo: &str, pr: u64, standalone: bool) -> Result<Option<MergeLease<'_>>> {
        let key = (repo.to_string(), pr);
        {
            let mut claims = self.merging.lock().unwrap_or_else(|e| e.into_inner());
            match claims.get_mut(&key) {
                Some(MergeClaim::Standalone(n)) if standalone => *n += 1,
                Some(_) => return Ok(None),
                None => {
                    claims.insert(key.clone(), if standalone { MergeClaim::Standalone(1) } else { MergeClaim::Board });
                }
            }
        }
        let mut lease = MergeLease { wf: self, key, file: None };
        let path = self.store.path();
        if path != std::path::Path::new(":memory:") {
            let dir = path.with_file_name("merge-locks");
            std::fs::create_dir_all(&dir)?;
            let id: String = Sha256::digest(format!("{repo}#{pr}")).iter().map(|b| format!("{b:02x}")).collect();
            let file = File::options().create(true).truncate(false).read(true).write(true).open(dir.join(id))?;
            let lock = if standalone { file.try_lock_shared() } else { file.try_lock() };
            match lock {
                Ok(()) => lease.file = Some(file),
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(e)) => return Err(e.into()),
            }
        }
        Ok(Some(lease))
    }

    fn lease_merge(&self, p: &CardPr) -> Result<MergeLease<'_>> {
        self.try_lease_merge(&p.repo, p.number)?
            .ok_or_else(|| anyhow!("a merge is already running for {}#{}", p.repo, p.number))
    }

    fn answer_wait(&self, rec: &Answered, status: WaitStatus, state: String) -> Result<MergeWait> {
        Ok(MergeWait {
            repo: rec.repo.clone(),
            pr: rec.pr,
            head: rec.head.clone(),
            pull_request_id: rec.pull_request_id.clone().unwrap_or_default(),
            method: rec.method.as_ref().map(|m| m.to_ascii_uppercase()),
            thread: Some(rec.ticket.clone()),
            label: self.store.link_get(&rec.ticket)?.map(|l| l.label),
            merge_state: state,
            at: rec.at.clone().unwrap_or_else(|| self.now()),
            status,
            approval: self.new_id(),
            failures: 0,
            last_error: None,
            advancing: None,
        })
    }

    pub(crate) fn resume_answer(&self, rec: &Answered, change: &Change) -> Result<Option<MergeWait>> {
        let status = if change.queued || rec.enqueuing { WaitStatus::Sent } else { WaitStatus::Waiting };
        let wait = self.answer_wait(rec, status, change.merge_state.clone())?;
        Ok(self.store.bind_merge_wait(rec, &wait)?.then_some(wait))
    }

    pub(crate) fn return_answer(
        &self,
        rec: &Answered,
        body: &str,
        card: Option<(i64, &str)>,
    ) -> Result<(String, String)> {
        let handle = self.store.return_merge_answer(rec, card, body, &self.now(), |h| {
            format!("{}\n{}", header("reply", BOARD, h, None), capped(body, h, self.config().reply_cap))
        })?;
        self.changed();
        Ok(handle)
    }

    fn supersede(&self, card: &Card, rec: &Answered, text: &str) -> Result<Option<Job<'_>>> {
        let body = format!("The user says {} about {}: {}", json!(text), card.id, card.text);
        let note = format!("answered: {}", self.redact(text.to_string()));
        Ok(Some(Job::Reply(self.return_answer(rec, &body, Some((card.seq, &note)))?)))
    }

    pub(crate) fn answer_ticket(&self, rec: &Answered) -> Result<String> {
        Ok(self
            .store
            .link_get(&rec.worker)?
            .map(|l| l.parent)
            .filter(|p| p != BOARD)
            .unwrap_or_else(|| rec.ticket.clone()))
    }

    fn worker_of(&self, ticket: &str, repo: &str, pr: u64) -> Result<Option<Link>> {
        Ok(self.store.children(ticket, true)?.into_iter().find(|w| {
            w.role == "worker" && !w.closed && w.pr.as_ref().is_some_and(|p| p.repo == repo && p.number == pr)
        }))
    }

    pub(crate) fn merge_job(&self, card: &Card, ticket: &str, text: &str) -> Result<Option<Job<'_>>> {
        let Some(p) = card.pr.as_ref().filter(|_| card.worker.is_none()) else { return Ok(None) };
        if self.store.link_get(ticket)?.is_none_or(|t| t.closed || t.parent != BOARD) {
            return Ok(None);
        }
        let ready = card.kind == "gate" && p.ready;
        let hold = card.kind == "gate" && p.merge_gate && matches!(text.to_ascii_lowercase().as_str(), "hold" | "fix");
        if !ready && !hold && card.approval.is_none() {
            return Ok(None);
        }
        let enabled = self.config().board.reconcile_idle_minutes != 0;
        if ready
            && enabled
            && let Some(job) = self.ready_job(card, p, ticket, text)?
        {
            return Ok(Some(job));
        }
        let lease = self.lease_merge(p);
        let Some(mut rec) = self.answered_get(&p.repo, p.number)? else {
            if ready
                && enabled
                && self.worker_of(ticket, &p.repo, p.number)?.is_some_and(|w| w.brief.and_then(|b| b.method).is_some())
            {
                let lease = lease?;
                if !self.cards()?.iter().any(|c| c.seq == card.seq && c.ticket == card.ticket) {
                    anyhow::bail!("merge card {} was resolved or changed owners", card.id);
                }
                return Ok(Some(Job::Forward(lease)));
            }
            return Ok(None);
        };
        let lease = lease?;
        rec.ticket = self.answer_ticket(&rec)?;
        if rec.ticket != ticket {
            if card.approval.is_some() && card.approval == rec.approval {
                anyhow::bail!("the merge card changed owners; refresh the board");
            }
            return Ok(None);
        }
        if ready || hold || !enabled {
            return self.supersede(card, &rec, text);
        }
        let Some(head) = full_sha(p.head.as_ref()) else { return Ok(None) };
        let merge = match text.to_ascii_lowercase().as_str() {
            "ok" if card.kind == "report" => false,
            "requeue" | "merge" => true,
            _ => return self.supersede(card, &rec, text),
        };
        rec.enqueuing = false;
        rec.misses = 0;
        if !same_head(&rec.head, &head) {
            rec.approved.clear();
        }
        rec.head = head;
        rec.card = card.id.clone();
        rec.answer = text.to_string();
        rec.at = Some(self.now());
        rec.approval = None;
        let note = format!("answered: {text}");
        if merge {
            self.store.resolve_merge_answer(card.seq, &note, &self.now(), &rec, None)?;
            self.changed();
            return Ok(Some(Job::Merge(Box::new(rec), lease)));
        }
        let seen = self.store.pr_seen_get(&p.repo, p.number)?;
        let state = seen.and_then(|s| s.merge_state).unwrap_or_else(|| "UNKNOWN".into());
        let wait = self.answer_wait(&rec, WaitStatus::Sent, state)?;
        rec.approval = Some(wait.approval.clone());
        self.store.resolve_merge_answer(card.seq, &note, &self.now(), &rec, Some(&wait))?;
        self.changed();
        let note = format!(
            "the board's answer \"ok\" on card {} accepted {} at head {}; inspan keeps waiting for {} to merge it",
            card.id,
            rec.url(&*self.host),
            short(&rec.head),
            rec.change().forge.name()
        );
        self.handled(&rec.worker, ticket, &note)?;
        Ok(Some(Job::Done(json!({"card": card.id, "accepted": rec.head, "delivery": "inspan"}))))
    }

    fn ready_job(&self, card: &Card, p: &CardPr, ticket: &str, text: &str) -> Result<Option<Job<'_>>> {
        let Some(option) = card.options.iter().find(|o| o.eq_ignore_ascii_case(text) && o.starts_with("merge")) else {
            return Ok(None);
        };
        let (Some(after), Some(head)) = (p.after.as_ref(), full_sha(p.head.as_ref())) else { return Ok(None) };
        let Some(w) = self.worker_of(ticket, &p.repo, p.number)? else { return Ok(None) };
        let Some(method) = w.brief.as_ref().and_then(|b| b.method.clone()) else { return Ok(None) };
        let Some(k) = (0..=after.len()).find(|k| {
            let ids: Vec<&str> = ["merge"].into_iter().chain(after[..*k].iter().map(|s| s.id.as_str())).collect();
            chain_label(&ids) == *option
        }) else {
            return Ok(None);
        };
        let rec = Answered {
            repo: p.repo.clone(),
            pr: p.number,
            head,
            pull_request_id: p.pull_request_id.clone(),
            enqueuing: false,
            misses: 0,
            ticket: ticket.into(),
            worker: w.child.clone(),
            worker_label: w.label.clone(),
            answer: option.clone(),
            card: card.id.clone(),
            method: Some(method),
            approved: after[..k].iter().map(|s| s.id.clone()).collect(),
            after: after.clone(),
            approval: None,
            at: Some(self.now()),
        };
        let lease = self.lease_merge(p)?;
        self.store.resolve_merge_answer(card.seq, &format!("answered: {text}"), &self.now(), &rec, None)?;
        let note = format!(
            "the board's answer {} on card {} went to inspan, which merges {} at head {} in code",
            json!(option),
            card.id,
            rec.url(&*self.host),
            short(&rec.head)
        );
        self.handled(&rec.worker, ticket, &note)?;
        self.changed();
        Ok(Some(Job::Merge(Box::new(rec), lease)))
    }

    pub(crate) async fn run_merge(&self, rec: Answered, said: &str, card_text: &str) -> Result<Value> {
        let args = MergeArgs { repo: rec.repo.clone(), pr: rec.pr, head: rec.head.clone(), method: rec.method.clone() };
        let out = match self.merge(Some(&rec.ticket), args, Some(&rec)).await {
            Ok(v) => v,
            Err(e) => json!({"status": "error", "reason": format!("{e:#}")}),
        };
        let status = out["status"].as_str().unwrap_or_default().to_string();
        let mut result = json!({"card": rec.card, "delivery": "inspan", "merge": out});
        match status.as_str() {
            "merged" => {
                let commit = out["commit"].as_str().unwrap_or_default().to_string();
                self.merged_part_status(&rec.repo, rec.pr).await;
                let woken = self.after_merge(&rec, &commit).await?;
                for t in woken {
                    self.flush_to(&t).await?;
                }
            }
            "queued" | "waiting" => {
                let _g = self.lock.lock().await;
                let forge = rec.change().forge.name();
                let what = match status.as_str() {
                    "queued" => format!("it is in the merge queue at position {}", out["position"]),
                    _ if out["unconfirmed"] == true => {
                        format!("the merge result is unconfirmed. Check {forge} before retrying")
                    }
                    _ => format!(
                        "{forge} does not let it merge yet (merge state {})",
                        out["mergeState"].as_str().unwrap_or("UNKNOWN")
                    ),
                };
                let follow = if out["unconfirmed"] == true {
                    format!("inspan will watch {forge} for completion without resubmitting")
                } else {
                    format!("It merges once {forge} allows, and an admin merge on {forge} counts too")
                };
                let note = format!(
                    "inspan holds the approval for {} at head {}: {what}. {follow}",
                    rec.url(&*self.host),
                    short(&rec.head)
                );
                self.handled(&rec.worker, &rec.ticket, &note)?;
                self.changed();
            }
            _ => {
                let reason = out["reason"].as_str().unwrap_or("no reason given").to_string();
                let body = format!(
                    "The user says {} about {}: {card_text}\n\ninspan ran wf.merge for it at head {}, and the outcome was {status}: {reason}. \
                     inspan left this to the ticket: act on that outcome as \"On the user's word\" item 2 says.",
                    json!(said),
                    rec.card,
                    rec.head
                );
                let _g = self.lock.lock().await;
                if self.answered_get(&rec.repo, rec.pr)?.is_some_and(|cur| cur.card == rec.card) {
                    let (ticket, handle) = self.return_answer(&rec, &body, None)?;
                    result["ticket"] = self.deliver_queued(&ticket, &handle).await?;
                }
            }
        }
        Ok(result)
    }

    pub(crate) fn code_merged(
        &self,
        repo: &str,
        number: u64,
        change: &Change,
        cards: &[Card],
    ) -> Result<Option<Answered>> {
        let head = &change.head;
        if let Some(rec) = self.answered_get(repo, number)? {
            if rec.matches(change) && same_head(&rec.head, head) {
                return Ok(Some(rec));
            }
            self.answered_drop(repo, number)?;
        }
        let ready = cards.iter().find(|c| {
            c.kind == "gate"
                && c.worker.is_none()
                && c.pr.as_ref().is_some_and(|p| {
                    p.ready
                        && p.pull_request_id.is_some()
                        && p.pull_request_id == change.id
                        && p.after.is_some()
                        && p.head.as_deref().is_some_and(|h| same_head(h, head))
                })
        });
        let Some((card, p)) = ready.and_then(|c| c.pr.as_ref().map(|p| (c, p))) else { return Ok(None) };
        let Some(ticket) = card.ticket.as_deref() else { return Ok(None) };
        if self.store.link_get(ticket)?.is_none_or(|t| t.closed || t.parent != BOARD) {
            return Ok(None);
        }
        let Some(w) = self.worker_of(ticket, repo, number)? else { return Ok(None) };
        Ok(Some(Answered {
            repo: repo.into(),
            pr: number,
            head: head.into(),
            pull_request_id: p.pull_request_id.clone(),
            enqueuing: false,
            misses: 0,
            ticket: ticket.into(),
            worker: w.child,
            worker_label: w.label,
            answer: String::new(),
            card: card.id.clone(),
            method: None,
            approved: Vec::new(),
            after: p.after.clone().unwrap_or_default(),
            approval: None,
            at: None,
        }))
    }

    pub(crate) fn merge_unfinished(&self, rec: &Answered) -> Result<bool> {
        Ok(!rec.answer.is_empty() && !self.store.pr_event_seen(&rec.repo, rec.pr, DONE, &rec.worker)?)
    }

    pub(crate) async fn after_merge(&self, rec: &Answered, commit: &str) -> Result<Vec<String>> {
        let done = |to: &str, what: &str| self.store.pr_event_seen(&rec.repo, rec.pr, &format!("{DONE}{what}"), to);
        let mark = |to: &str, what: &str| {
            self.store.pr_event_mark(&rec.repo, rec.pr, &format!("{DONE}{what}"), to, &self.now()).map(|_| ())
        };
        let finished = || -> Result<bool> {
            let finished = done(&rec.worker, "")?;
            if finished {
                self.answered_drop(&rec.repo, rec.pr)?;
            }
            Ok(finished)
        };
        if finished()? {
            return Ok(Vec::new());
        }
        let branch = self.delete_branch(rec).await;
        let _g = self.lock.lock().await;
        if finished()? {
            return Ok(Vec::new());
        }
        let now = self.now();
        let wake = |to: &str, what: &str, kind: &str, body: &str, cap: Option<usize>| {
            let event = format!("{DONE}{what}");
            let w = Wake {
                repo: &rec.repo,
                pr: rec.pr,
                event: Some(&event),
                ticket: to,
                from: WATCHER,
                kind,
                body,
                at: &now,
            };
            let text = |h: &str| match cap {
                Some(cap) => format!("{}\n{}", header(kind, WATCHER, h, None), capped(body, h, cap)),
                None => format!("{}\n{body}", header(kind, WATCHER, h, None)),
            };
            self.store.pr_event_wake(&w, text).map(|_| ())
        };
        let owner = self.answer_ticket(rec)?;
        let ticket = owner.as_str();
        let pr_left: Vec<&str> = rec.after.iter().filter(|s| s.scope == "pr").map(|s| s.id.as_str()).collect();
        let handoff = format!("Merged #{} at {commit}. Hand off.", rec.pr);
        let mut flush = Vec::new();
        let worker_line = match self.store.link_get(&rec.worker)?.filter(|l| !l.closed) {
            Some(mut wl) if pr_left.is_empty() => {
                wake(&rec.worker, ":handoff", "reply", &handoff, None)?;
                if wl.gate.as_deref() == Some("merge") {
                    wl.gate = None;
                    wl.gate_since = None;
                    wl.worker_gate_pr = None;
                    self.store.link_save(&wl)?;
                }
                flush.push(rec.worker.clone());
                format!("sent {} {}", rec.worker_label, json!(handoff))
            }
            Some(_) => format!(
                "has not told {}, which still owns the PR's {} stage; send it \"Delivered: <summary>. Hand off.\" once the PR's stages finish",
                rec.worker_label,
                listed(&pr_left)
            ),
            None => format!("found {}'s link closed, so it told no worker", rec.worker_label),
        };
        let what = rec.merged(&*self.host, commit);
        let ticket_open = self.store.link_get(ticket)?.is_some_and(|t| !t.closed);
        if done(ticket, ":ticket")? {
        } else if rec.after.is_empty() || !ticket_open {
            self.handled(&rec.worker, ticket, &format!("{what}; inspan {branch} and {worker_line}"))?;
            mark(ticket, ":ticket")?;
        } else {
            let stages: Vec<String> = rec.after.iter().map(|s| format!("{} ({})", s.id, s.scope)).collect();
            let ids: Vec<&str> = rec.approved.iter().map(String::as_str).collect();
            let approved = if ids.is_empty() { "none of them".to_string() } else { listed(&ids) };
            let body = format!(
                "{} is merged: {what}. inspan {branch} and {worker_line}.\nRemaining delivery stages for this PR, in order: {}. \
                 The user's answer approved {approved}. Run them as \"Delivery stages\" says.",
                rec.worker_label,
                stages.join(", ")
            );
            wake(ticket, ":ticket", "event", &body, Some(self.config().reply_cap))?;
            flush.push(ticket.to_string());
        }
        let own: Vec<i64> = self
            .cards()?
            .into_iter()
            .filter(|c| {
                c.kind == "gate"
                    && c.worker.is_none()
                    && c.ticket.as_deref() == Some(ticket)
                    && c.pr.as_ref().is_some_and(|p| p.repo == rec.repo && p.number == rec.pr)
            })
            .map(|c| c.seq)
            .collect();
        let note = format!("merged at {}", short(commit));
        self.store.waiting_resolve_releasing(BOARD, &own, &[ticket], &note, &self.now())?;
        self.sync_merge_gate_pr(ticket)?;
        self.sync_relay_gate(ticket)?;
        self.store.merge_wait_remove(&rec.repo, rec.pr)?;
        mark(&rec.worker, "")?;
        self.answered_drop(&rec.repo, rec.pr)?;
        self.flow_soon();
        self.changed();
        Ok(flush)
    }

    async fn delete_branch(&self, rec: &Answered) -> String {
        let change = rec.change();
        let forge = change.forge.name();
        let what = match change.forge {
            Forge::Github => "the PR",
            Forge::Gitlab { .. } => "the merge request",
        };
        match self.host.delete_branch(&change, rec.pull_request_id.as_deref().unwrap_or_default(), &rec.head).await {
            Branch::Unread(e) => format!("left the branch, as it could not read it on {forge} ({e})"),
            Branch::NotMerged(b) => format!("left branch {b}, as {forge} does not show {what} merged yet"),
            Branch::Fork(b) => format!("left branch {b}, which is on a fork"),
            Branch::Gone(b) => format!("found branch {b} already deleted on {forge}"),
            Branch::TipMoved { branch, tip } => {
                format!("left branch {branch}, as its tip {} is not the merged head", short(&tip))
            }
            Branch::Deleted(b) => format!("deleted branch {b}"),
            Branch::Failed { branch, why } => format!("could not delete branch {branch} ({why})"),
        }
    }
}
