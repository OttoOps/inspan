use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{BOARD, Card, NewCard};
use crate::clock::local_clock;
use crate::harness::{Delivery, HarnessError, Message, ModelSelection, Organize, ReadThread, Thread, to_json};
use crate::pools::{Avoid, MoveOnLimit};
use crate::store::{Rebind, UnfinishedMove};
use crate::wf::{ACTIVE, WATCHER, Wf};

pub const MOVE: &str = "move";
pub const WAIT: &str = "wait";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub thread: String,
    pub run: String,
    pub pool: String,
    pub instance_id: String,
    pub title: String,
}

fn offered_key(thread: &str, run: &str) -> String {
    format!("move_offer:{thread}:{run}")
}

fn fork_key(thread: &str, run: &str) -> String {
    format!("move_fork:{thread}:{run}")
}

impl Wf {
    pub(crate) async fn offer_moves(&self, failed: &[Thread]) -> Vec<String> {
        let mut actions = Vec::new();
        if let Err(e) = self.retire_offers(failed) {
            tracing::warn!("move offers not checked: {e:#}");
        }
        for t in failed {
            match self.offer_move(t).await {
                Ok(Some(a)) => actions.push(a),
                Ok(None) => {}
                Err(e) => tracing::warn!("move offer skipped thread {}: {}", t.id, self.t3.redact(format!("{e:#}"))),
            }
        }
        actions
    }

    fn retire_offers(&self, failed: &[Thread]) -> Result<()> {
        let moved = |o: &Offer| self.store.moved_to(&o.thread).is_ok_and(|to| to.is_some());
        self.resolve_cards(|c| c.offer.as_ref().is_some_and(moved), "the thread was already moved")?;
        let still = |o: &Offer| failed.iter().any(|t| t.id == o.thread && t.latest_run_id.as_ref() == Some(&o.run));
        self.resolve_cards(|c| c.offer.as_ref().is_some_and(|o| !still(o)), "the thread ran again")?;
        Ok(())
    }

    async fn offer_move(&self, t: &Thread) -> Result<Option<String>> {
        let (thread, Some(run)) = (t.id.as_str(), t.latest_run_id.as_deref()) else {
            return Ok(None);
        };
        let Some(instance) = t.provider_instance_id.as_deref() else { return Ok(None) };
        if t.status != "failed" || t.archived == Some(true) {
            return Ok(None);
        }
        if !self.store.limit_stop(thread, run)?.is_some_and(|s| s.limit) {
            return Ok(None);
        }
        let Some(pick) = self.store.pick_by_thread(thread)? else { return Ok(None) };
        if self.store.ask_thread(thread)? || self.store.moved_to(thread)?.is_some() {
            return Ok(None);
        }
        let Some(policy) = self.config().pools.get(&pick.pool).map(|p| p.move_on_limit) else { return Ok(None) };
        if policy == MoveOnLimit::Never || !self.harness().features().pool_moves {
            return Ok(None);
        }
        let key = offered_key(thread, run);
        if self.store.meta_get(&key)?.is_some() {
            return Ok(None);
        }
        let link = self.store.link_get(thread)?.filter(|l| !l.closed);
        let title = t.title.as_deref().filter(|s| !s.is_empty()).unwrap_or(thread).to_string();
        let label = link.as_ref().map_or(title.clone(), |l| l.label.clone());
        let url = t.link.clone().or_else(|| link.as_ref().and_then(|l| l.link.clone()));
        let offer =
            Offer { thread: thread.into(), run: run.into(), pool: pick.pool, instance_id: instance.into(), title };
        let mut failed = None;
        if policy == MoveOnLimit::Auto {
            let moved = {
                let _g = self.lock.lock().await;
                self.move_thread(None, &offer).await
            };
            match moved {
                Ok(out) => {
                    let new = out["thread"].as_str().unwrap_or_default();
                    if let Err(e) = self.store.meta_set(&key, new) {
                        tracing::warn!("moved {label} to {new}, but recording the move failed: {e:#}");
                    }
                    self.changed();
                    let to = out["instanceId"].as_str().unwrap_or_default();
                    let mut action = format!("moved {label} off {instance} to {new} on {to}");
                    let warnings: Vec<&str> =
                        out["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                    if !warnings.is_empty() {
                        let only_settle = out["settleFailed"] == true && warnings.len() == 1;
                        let fork = out["link"].as_str();
                        let here = fork.map(|u| format!(", here: {u}")).unwrap_or_default();
                        let body = format!(
                            "**ACTION NEEDED:** check {label}, which moved off {instance} to {new} on {to} \
                             without finishing{here}\n\n{}",
                            warnings.join("\n")
                        );
                        let _g = self.lock.lock().await;
                        let handle = self.store.msg_new(WATCHER, BOARD, "report", &body, &self.now())?;
                        if only_settle {
                            let left = UnfinishedMove {
                                fork: new.into(),
                                link: fork.map(String::from),
                                resumed: true,
                                report: Some(handle.clone()),
                            };
                            if let Err(e) = self.store.unfinished_move_put(thread, &left) {
                                tracing::warn!("the report on {label} will stay open after {thread} settles: {e:#}");
                            }
                        }
                        let id = self.report_move(&label, new, fork, &body, Some(&handle))?;
                        action.push_str(&format!("; {}, so reported it as {id}", warnings.join("; ")));
                    }
                    return Ok(Some(action));
                }
                Err(e) => failed = Some(self.t3.redact(format!("{e:#}"))),
            }
        }
        let _g = self.lock.lock().await;
        if self.store.meta_get(&key)?.is_some() || self.store.moved_to(thread)?.is_some() {
            return Ok(None);
        }
        let reset =
            self.store.limits()?.get(instance).map(|l| format!(" until {}", local_clock(&l.until))).unwrap_or_default();
        let here = url.as_deref().map(|u| format!(", here: {u}")).unwrap_or_default();
        let failed_note = if failed.is_some() { " and moving it automatically failed" } else { "" };
        let mut body = format!(
            "**ACTION NEEDED:** {label} stopped on a usage limit on {instance}{reset}{failed_note}: reply \"{MOVE}\" \
             to move it to a ready member of pool {}, or \"{WAIT}\" to leave it until the reset{here}",
            offer.pool
        );
        let handle = match &failed {
            Some(e) => {
                body.push_str(&format!("\n\nPool {} has moveOnLimit \"auto\", but the move failed: {e}", offer.pool));
                Some(self.store.msg_new(WATCHER, BOARD, "report", &body, &self.now())?)
            }
            None => None,
        };
        let id = self.card_add(NewCard {
            kind: "report",
            label: Some(&label),
            ticket: Some(thread),
            link: url.as_deref(),
            body: &body,
            handle: handle.as_deref(),
            options: Some(vec![MOVE.into(), WAIT.into()]),
            pr: None,
            approval: None,
            offer: Some(&offer),
            worker: None,
            blocker: crate::board::Blocker::default(),
            escalation: None,
            watch: None,
        })?;
        self.store.meta_set(&key, &id)?;
        Ok(Some(match failed {
            Some(_) => format!("could not move {label} off {instance} automatically, so offered it as {id}"),
            None => format!("offered to move {label} off {instance} as {id}"),
        }))
    }

    fn report_move(
        &self,
        label: &str,
        fork: &str,
        link: Option<&str>,
        body: &str,
        handle: Option<&str>,
    ) -> Result<String> {
        self.card_add(NewCard {
            kind: "report",
            label: Some(label),
            ticket: Some(fork),
            link,
            body,
            handle,
            options: None,
            pr: None,
            approval: None,
            offer: None,
            worker: None,
            blocker: crate::board::Blocker::default(),
            escalation: None,
            watch: None,
        })
    }

    pub(crate) async fn finish_moves(&self) -> Vec<String> {
        let mut actions = Vec::new();
        let _g = self.lock.lock().await;
        let unfinished = match self.store.unfinished_moves() {
            Ok(u) => u,
            Err(e) => {
                tracing::warn!("unfinished moves not checked: {e:#}");
                return actions;
            }
        };
        for (old, left) in unfinished {
            if let Err(e) = self.finish_move(&old, left, &mut actions).await {
                tracing::warn!("move of {old} not finished: {}", self.t3.redact(format!("{e:#}")));
            }
        }
        actions
    }

    async fn finish_move(&self, old: &str, mut left: UnfinishedMove, actions: &mut Vec<String>) -> Result<()> {
        let reported = if left.resumed { Ok(()) } else { self.report_cut_off(old, &mut left, actions) };
        let settled = self.settle_moved(old).await;
        reported?;
        let Some(done) = settled? else { return Ok(()) };
        if let Some(report) = &left.report {
            self.resolve_cards(|c| c.handle.as_ref() == Some(report), done)?;
        }
        self.store.unfinished_move_drop(old)?;
        actions.push(format!("finished moving {old} to {}: {done}", left.fork));
        Ok(())
    }

    fn report_cut_off(&self, old: &str, left: &mut UnfinishedMove, actions: &mut Vec<String>) -> Result<()> {
        let label = self.store.link_get(&left.fork)?.map_or_else(|| left.fork.clone(), |l| l.label);
        let here = left.link.as_deref().map(|u| format!(", here: {u}")).unwrap_or_default();
        let body = format!(
            "**ACTION NEEDED:** check {label}: its move to {} was cut off, so the fork may not have been resumed. \
             Send it a message if it has not carried on{here}",
            left.fork
        );
        let id = self.report_move(&label, &left.fork, left.link.as_deref(), &body, None)?;
        left.resumed = true;
        self.store.unfinished_move_put(old, left)?;
        actions.push(format!("the move of {old} to {} was cut off, so reported it as {id}", left.fork));
        Ok(())
    }

    async fn settle_moved(&self, old: &str) -> Result<Option<&'static str>> {
        Ok(Some(match self.harness().read_thread(&ReadThread::latest(old)).await.map(|r| r.thread) {
            Ok(th) if th.archived == Some(true) => "the old thread was archived",
            Ok(th) if th.settled == Some(true) => "the old thread settled",
            Ok(th) if ACTIVE.contains(&th.status.as_str()) || th.status == "waiting" => return Ok(None),
            Ok(_) => {
                self.harness().organize(old, Organize::Settle).await?;
                "the old thread settled"
            }
            Err(e) if e.is_not_found() => "the old thread is gone",
            Err(e) => return Err(e.into()),
        }))
    }

    pub(crate) async fn answer_offer(&self, card: &Card, offer: &Offer, text: &str) -> Result<Value> {
        let note = match text.to_ascii_lowercase().as_str() {
            WAIT => {
                self.store.waiting_resolve_seq(BOARD, card.seq, Some("answered: wait"), &self.now())?;
                self.changed();
                return Ok(json!({"card": card.id, "moved": false}));
            }
            MOVE => self.move_thread(Some(card.seq), offer).await?,
            _ => bail!("card {} takes \"{MOVE}\" or \"{WAIT}\"", card.id),
        };
        self.changed();
        let mut out = note;
        out["card"] = json!(card.id);
        Ok(out)
    }

    async fn move_thread(&self, card: Option<i64>, o: &Offer) -> Result<Value> {
        if !self.harness().features().pool_moves {
            return Err(HarnessError::Unsupported("moving a thread to a new thread").into());
        }
        let old = &o.thread;
        if let Some(to) = self.store.moved_to(old)? {
            bail!("{} was already moved to {to}, so nothing was moved", o.title);
        }
        let read = self.harness().read_thread(&ReadThread::latest(old)).await?;
        let ran = read.recent_runs.iter().find(|r| r.run_id == o.run).and_then(|r| r.model.clone());
        let th = read.thread;
        if th.status != "failed" || th.latest_run_id.as_ref() != Some(&o.run) || th.active_run_id.is_some() {
            bail!("{} ran again after its usage limit, so nothing was moved", o.title);
        }
        let old_binding = self.store.link_get(old)?.filter(|l| !l.closed).map(|l| l.binding);
        let why = "is the member the thread stopped on";
        let held = self.store.pick_by_thread(old)?.and_then(|p| p.tags);
        let avoid = Avoid {
            instance: &o.instance_id,
            why,
            model: ran.as_deref().or(th.model.as_deref()),
            tags: held.as_deref(),
        };
        let picked = self.pick_avoiding(&o.pool, Some(avoid)).await?;
        let key = fork_key(old, &o.run);
        let new = match self.store.meta_get(&key)? {
            Some(new) => new,
            None => {
                let new = self.harness().transfer(old, &o.run, &o.title).await?;
                self.store.meta_set(&key, &new).map_err(|e| {
                    anyhow!(
                        "forked {} as {new}, but recording the fork failed, so nothing moved and answering \
                         \"{MOVE}\" again forks a new thread: archive {new} before retrying: {e:#}",
                        o.title
                    )
                })?;
                new
            }
        };
        if new != *old && self.store.link_get(&new)?.is_some_and(|l| !l.closed) {
            bail!("fork {new} already has an open workflow link; archive or move it before retrying");
        }
        let model = ModelSelection::from_json(&picked.model_selection);
        let configured = match &model {
            Ok(m) => self.harness().configure(&new, m).await,
            Err(e) => Err(e.clone()),
        };
        configured.map_err(|e| {
            anyhow!("forked {} as {new}, but moving the fork to {} failed: {e}", o.title, picked.instance_id)
        })?;
        let f = self.harness().read_thread(&ReadThread::latest(&new)).await?.thread;
        self.answer_read(&new, Ok((&to_json(&f), false)));
        if f.provider_instance_id.as_ref() != Some(&picked.instance_id) {
            bail!(
                "forked {} as {new}, but the fork runs on {} instead of {}",
                o.title,
                f.provider_instance_id.as_deref().unwrap_or("an unknown instance"),
                picked.instance_id
            );
        }
        let link = f.link.clone();
        let summary = format!("moved {} from {} to {new} {}", o.title, o.instance_id, picked.summary());
        let resolution = format!("answered: move; {summary}");
        let dispatch = if old.as_str() < new.as_str() {
            (self.store.lock_dispatch(old).await?, Some(self.store.lock_dispatch(&new).await?))
        } else if new.as_str() < old.as_str() {
            (self.store.lock_dispatch(&new).await?, Some(self.store.lock_dispatch(old).await?))
        } else {
            (self.store.lock_dispatch(old).await?, None)
        };
        let rebound = self
            .store
            .rebind_checked(
                &Rebind {
                    old,
                    new: &new,
                    link: link.as_deref(),
                    board: BOARD,
                    card: card.map(|c| (c, resolution.as_str())),
                    pick: picked.seq,
                    summary: &summary,
                    at: &self.now(),
                },
                Some(old_binding),
            )
            .map_err(|e| {
                anyhow!(
                    "forked {} as {new}, but moving its workflow links to the fork failed, \
                     so nothing moved and answering \"{MOVE}\" again reuses that fork: {e:#}",
                    o.title
                )
            })?;
        drop(dispatch);
        let mut warnings = Vec::new();
        let resume = format!(
            "This thread is a fork of {}, which stopped on a usage limit on {}. It now runs on {}{}. \
             The last run may have stopped partway: check where the work stands, then carry on from there.",
            th.link.as_deref().unwrap_or(old),
            o.instance_id,
            picked.instance_id,
            if rebound { ", and its workflow link moved with it" } else { "" }
        );
        let resume =
            Message { thread_id: new.clone(), message: resume, delivery: Delivery::Auto, client_request_id: None };
        if let Err(e) = self.harness().send(&resume).await {
            warnings.push(format!("resuming the fork failed, so send it a message by hand: {e}"));
        }
        let mut settle_failed = false;
        if new != *old {
            let left = UnfinishedMove { fork: new.clone(), link: link.clone(), resumed: true, report: None };
            if warnings.is_empty()
                && let Err(e) = self.store.unfinished_move_put(old, &left)
            {
                tracing::warn!("moved {old} to {new}, but recording that the fork was resumed failed: {e:#}");
            }
            let recorded = match self.harness().organize(old, Organize::Settle).await {
                Ok(()) => self.store.unfinished_move_drop(old),
                Err(e) => {
                    settle_failed = true;
                    warnings.push(format!("settling the old thread failed, so inspan keeps trying: {e}"));
                    self.store.unfinished_move_put(old, &left)
                }
            };
            if let Err(e) = recorded {
                tracing::warn!("moved {old} to {new}, but recording how the settle went failed: {e:#}");
            }
        }
        let mut out = json!({"moved": true, "from": old, "thread": new, "link": link, "instanceId": picked.instance_id,
                             "reason": picked.reason, "pick": picked.seq, "summary": summary});
        if !warnings.is_empty() {
            out["warnings"] = json!(warnings);
        }
        if settle_failed {
            out["settleFailed"] = json!(true);
        }
        Ok(out)
    }
}
