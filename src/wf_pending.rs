use std::collections::HashMap;

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

use crate::board::{BOARD, LaunchArgs, NewCard, Prelaunch, Swap, board_join_call, card_text, parse_github_issue_only};
use crate::harness::{Delivery, Message, Thread};
use crate::issues::issue_key;
use crate::store::{DroppedLaunch, Pending, PendingExpect};
use crate::wf::{ENDED_BADLY, WATCHER, Wf, child_join_call, header, thread_is_busy, thread_is_stopped};

const PENDING_GRACE_MINUTES: f64 = 5.0;
const DROPPED_BY_HAND: &str = "launch dropped by hand";

enum Seen {
    Gone(&'static str),
    Failed(String, f64),
    Stopped(f64),
    Alive,
}

#[derive(Clone, Copy)]
enum Parent {
    Open,
    Closed,
    Gone,
}

impl Parent {
    fn orphans(self, p: &Pending) -> bool {
        match self {
            Parent::Open => false,
            Parent::Closed => !p.unlinked,
            Parent::Gone => true,
        }
    }
}

impl Wf {
    pub async fn drop_launch(&self, label: &str, launch_id: &str) -> Result<Value> {
        let d = self.drop_board_launch(label, launch_id).await?;
        let v = self.finish_drop(d);
        let back = back_on_list(v["report"].as_str());
        let body = format!("{label}'s launch was dropped by hand before it joined, so its slot is free.{back}");
        if let Err(e) = self.store.msg_new(WATCHER, BOARD, "note", &body, &self.now()) {
            tracing::warn!(label, "dropped {label}, but noting it on the board failed: {e:#}");
        }
        Ok(v)
    }

    /// Put a board launch's report back on New issues under its first id once the launch ended
    /// before its thread joined, unless another ticket or launch holds the issue. Returns the id.
    fn return_unjoined(&self, p: &Pending) -> Option<String> {
        if p.parent != BOARD {
            return None;
        }
        let slug = p.identity.issue.as_deref()?;
        let issue = parse_github_issue_only(slug)?;
        match self.issue_held_elsewhere(p, slug) {
            Ok(false) => {}
            Ok(true) => return None,
            Err(e) => {
                tracing::warn!(label = %p.label, "{} ended unjoined, but checking who holds {slug} failed: {e:#}", p.label);
                return None;
            }
        }
        let restored = match p.launch.new_issue_seq {
            Some(seq) => match self.store.new_issue_return_launched_seq(seq) {
                Ok(Some(hit)) => Ok(Some(hit)),
                Ok(None) => self.store.new_issue_return_launched(&issue_key(&issue), p.identity.issue_node.as_deref()),
                Err(e) => Err(e),
            },
            None => self.store.new_issue_return_launched(&issue_key(&issue), p.identity.issue_node.as_deref()),
        };
        match restored {
            Ok(Some((seq, _))) => {
                self.changed();
                Some(format!("n{seq}"))
            }
            Ok(None) => None,
            Err(e) => {
                tracing::warn!(label = %p.label, "{} ended unjoined, but putting its report back failed: {e:#}", p.label);
                None
            }
        }
    }

    pub async fn retry_launch(&self, label: &str, launch_id: &str) -> Result<Value> {
        let (label, launch_id) = (label.to_string(), launch_id.to_string());
        self.detached("retryLaunch", move |me| async move { me.retry_launch_inline(&label, &launch_id).await }).await
    }

    async fn retry_launch_inline(&self, label: &str, launch_id: &str) -> Result<Value> {
        let stuck = self.stuck_launch(label, launch_id).await?;
        if stuck.launch.map_run.as_ref().is_some_and(|g| !g.cloud_checked) {
            bail!(
                "cannot retry {label}: its map run planned it from a map graph saved before cloud ids were checked; \
                 drop it, and the run's next pick checks the child again"
            );
        }
        let swap = Swap::new(stuck);
        let held = self.hold_stuck(&swap).await?;
        let seen = swap.stuck();
        let node = if seen.launch.new_issue_seq.is_some() || seen.launch.require_open {
            seen.identity.issue_node.clone()
        } else {
            self.node_still_at_slug(seen).await?
        };
        let slug = seen.identity.issue.clone().unwrap_or_default();
        let claim = self.claim_held_launch(&slug, node.as_deref())?;
        let epic = match &claim {
            Some(c) => Box::pin(c.preview()).await,
            None => None,
        };
        let flow = self.flow_lock.lock().await;
        let p = seen.clone();
        let args = LaunchArgs {
            node,
            issue: p.identity.issue.unwrap_or_default(),
            parent_issue: p.identity.parent_issue,
            part: p.identity.part,
            project: p.project,
            title: None,
            model: None,
            effort: None,
            profile: p.profile,
            note: None,
        };
        let mut pre = Prelaunch::new(claim, epic).with_models(p.launch.model_overrides).swapping(&swap);
        if let Some(seq) = p.launch.new_issue_seq {
            pre = pre.for_report(seq, p.launch.require_open);
        } else if p.launch.require_open {
            pre = pre.requiring_open();
        }
        let launched = Box::pin(self.launch_unlocked(args, pre)).await;
        drop(flow);
        drop(held);
        let dropped = swap.into_dropped().map(|d| self.finish_drop(d));
        let (mut launch, moved) = match launched {
            Err(e) if dropped.is_some() => {
                let error = self.redact(format!("{e:#}"));
                (json!({"ok": false, "label": label, "error": error}), None)
            }
            other => other?,
        };
        if dropped.is_none() && launch["nodeMoved"] == true {
            let why = launch["error"].as_str().unwrap_or_default();
            if self.board_pending(label, launch_id).is_ok() {
                bail!("cannot retry {label} yet: {why}; its stuck launch stays");
            }
            bail!("cannot retry {label} yet: {why}");
        }
        self.move_launched_status(&mut launch, moved).await;
        Ok(json!({"ok": launch["ok"], "dropped": dropped, "launch": launch}))
    }

    fn board_pending(&self, label: &str, launch_id: &str) -> Result<Pending> {
        self.store
            .pending_all()?
            .into_iter()
            .find(|p| p.parent == BOARD && p.label == label && p.launch_id.as_deref() == Some(launch_id))
            .ok_or_else(|| anyhow!("no pending launch {label:?} with launch id {launch_id} on the board"))
    }

    async fn node_still_at_slug(&self, p: &Pending) -> Result<Option<String>> {
        let (Some(saved), Some(slug)) = (p.identity.issue_node.as_deref(), p.identity.issue.as_deref()) else {
            return Ok(None);
        };
        let Some(issue) = parse_github_issue_only(slug) else { return Ok(None) };
        let Some((owner, repo, number)) = issue.github_parts() else { return Ok(None) };
        match crate::github::read_issue_node(&*self.github, owner, repo, number).await {
            Ok(node) => Ok((node.id == saved).then_some(node.id)),
            Err(e) if self.slug_held_elsewhere(p, slug)? => bail!(
                "cannot retry {} yet: reading {slug} from GitHub failed ({}), and another ticket holds that slug; try again shortly",
                p.label,
                e.message
            ),
            Err(e) => {
                tracing::warn!(label = %p.label, "retrying {}: reading its issue's node id failed: {}", p.label, e.message);
                Ok(None)
            }
        }
    }

    pub(crate) fn issue_held_elsewhere(&self, row: &Pending, slug: &str) -> Result<bool> {
        let node = row.identity.issue_node.as_deref();
        let same = |other_slug: Option<&str>, other_node: Option<&str>| {
            other_slug.is_some_and(|i| self.same_issue_slug(i, slug))
                && !node.zip(other_node).is_some_and(|(a, b)| a != b)
        };
        let links = self.store.children(BOARD, true)?;
        let pending = self.store.pending_all()?;
        let mut others = pending.iter().filter(|p| p.parent == BOARD && p.launch_id != row.launch_id);
        let claims = self.claimed_launches(&[]);
        Ok(links.iter().any(|l| same(l.identity.issue.as_deref(), l.identity.issue_node.as_deref()))
            || others.any(|p| same(p.identity.issue.as_deref(), p.identity.issue_node.as_deref()))
            || claims.iter().any(|c| same(Some(c.issue.as_str()), c.node.as_deref())))
    }

    pub(crate) fn slug_held_elsewhere(&self, row: &Pending, slug: &str) -> Result<bool> {
        let links = self.store.children(BOARD, true)?;
        let pending = self.store.pending_all()?;
        let others = pending.iter().filter(|p| p.parent == BOARD && p.launch_id != row.launch_id);
        let claims = self.claimed_launches(&[]);
        Ok(links
            .iter()
            .map(|l| &l.identity)
            .chain(others.map(|p| &p.identity))
            .filter_map(|i| i.issue.as_deref())
            .chain(claims.iter().map(|c| c.issue.as_str()))
            .any(|i| self.same_issue_slug(i, slug)))
    }

    async fn drop_board_launch(&self, label: &str, launch_id: &str) -> Result<DroppedLaunch> {
        let missing = || anyhow!("no pending launch {label:?} with launch id {launch_id} on the board");
        let _g = self.lock.lock().await;
        let seen = self.board_pending(label, launch_id)?;
        if seen.thread.is_none() && self.launch_in_flight(label) {
            bail!(
                "{label} is still launching: T3 has not answered its launch request yet, or a Retry is launching it again, so drop it once that ends"
            );
        }
        let jira = self.jira_ticket(seen.identity.issue.as_deref().unwrap_or(&seen.label));
        self.store.pending_drop_jira(BOARD, &seen, DROPPED_BY_HAND, &self.now(), jira.as_ref())?.ok_or_else(missing)
    }

    async fn stuck_launch(&self, label: &str, launch_id: &str) -> Result<Pending> {
        let _g = self.lock.lock().await;
        let seen = self.board_pending(label, launch_id)?;
        if seen.identity.issue.is_none() {
            bail!("{label} has no issue to launch again; drop it instead");
        }
        self.store.pending_joined(BOARD, label)?;
        Ok(seen)
    }

    pub(crate) fn swap_stuck(&self, stuck: &Pending, new: &Pending) -> Result<DroppedLaunch> {
        let (label, launch_id) = (stuck.label.as_str(), stuck.launch_id.as_deref().unwrap_or_default());
        let jira = self.jira_ticket(stuck.identity.issue.as_deref().unwrap_or(&stuck.label));
        self.store
            .pending_swap_jira(BOARD, stuck, new, DROPPED_BY_HAND, &self.now(), jira.as_ref())?
            .ok_or_else(|| anyhow!("no pending launch {label:?} with launch id {launch_id} on the board"))
    }

    fn finish_drop(&self, d: DroppedLaunch) -> Value {
        self.clear_resend_scan(&d.pending);
        let label = d.pending.label.as_str();
        let mut cards = d.cards;
        if let Some(thread) = &d.pending.thread {
            match self.resolve_ticket_cards(thread, DROPPED_BY_HAND) {
                Ok(more) => cards.extend(more),
                Err(e) => tracing::warn!(label, "dropped {label}, but resolving its thread's cards failed: {e:#}"),
            }
        }
        tracing::info!(label, "dropped pending launch {label} by hand");
        let report = self.return_unjoined(&d.pending);
        self.changed();
        self.flow_soon();
        json!({
            "ok": true,
            "label": label,
            "issue": d.pending.identity.issue,
            "thread": d.pending.thread,
            "link": d.pending.link,
            "picks": d.picks,
            "cards": cards,
            "report": report,
        })
    }

    pub(crate) async fn reconcile_pending(&self, actions: &mut Vec<String>) -> Result<()> {
        let mut parents: HashMap<String, Parent> = HashMap::new();
        for p in self.store.pending_all()? {
            let label = p.label.clone();
            if let Err(e) = self.reconcile_row(p, &mut parents, actions).await {
                tracing::warn!("reconciling pending launch {label} failed, retrying next pass: {e:#}");
            }
        }
        Ok(())
    }

    async fn reconcile_row(
        &self,
        mut p: Pending,
        parents: &mut HashMap<String, Parent>,
        actions: &mut Vec<String>,
    ) -> Result<()> {
        if p.parent != BOARD {
            let parent = match parents.get(&p.parent) {
                Some(s) => *s,
                None => {
                    let s = self.parent_state(&p.parent).await?;
                    parents.insert(p.parent.clone(), s);
                    s
                }
            };
            if parent.orphans(&p) {
                self.store.pending_remove(&p.parent, &p.label)?;
                actions.push(format!("dropped pending {}: parent closed", p.label));
                return Ok(());
            }
        }
        if let Some(thread) = p.thread.clone()
            && self.store.link_get(&thread)?.is_none_or(|l| l.closed)
        {
            let seen = self.seen_pending(&p, &thread).await;
            if !self.store.pending_exists(&p.parent, &p.label)? {
                return Ok(());
            }
            match seen {
                Seen::Gone(why) => return self.drop_pending(&p, &thread, why, actions),
                Seen::Failed(status, ended) if ended >= PENDING_GRACE_MINUTES => {
                    return self.fail_pending(&p, &thread, &status, ended, actions);
                }
                Seen::Stopped(ended) if p.nudged.is_none() && ended >= PENDING_GRACE_MINUTES => {
                    let still_pending = self.nudge_pending(&mut p, &thread, ended, actions).await?;
                    if !still_pending {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        self.report_never_joined(p, actions)
    }

    async fn parent_state(&self, parent: &str) -> Result<Parent> {
        let gone = match self.read_thread(parent).await {
            Ok(th) => th["archived"] == true,
            Err(e) => e.is_not_found(),
        };
        if gone {
            return Ok(Parent::Gone);
        }
        Ok(match self.store.link_get(parent)? {
            Some(ln) if ln.closed => Parent::Closed,
            _ => Parent::Open,
        })
    }

    async fn seen_pending(&self, p: &Pending, thread: &str) -> Seen {
        let mut th = match self.read_thread(thread).await {
            Ok(th) => th,
            Err(e) if e.is_not_found() => return Seen::Gone("was deleted"),
            Err(_) => return Seen::Alive,
        };
        if th["archived"] == true {
            return Seen::Gone("was archived");
        }
        if th["settled"] == true {
            return Seen::Gone("was settled");
        }
        if let Some(fields) = th.as_object_mut() {
            fields.remove("pullRequests");
        }
        let Ok(typed) = serde_json::from_value::<Thread>(th) else {
            return Seen::Alive;
        };
        if thread_is_busy(&typed) || !thread_is_stopped(&typed) {
            return Seen::Alive;
        }
        let ended = self.mins(typed.updated_at.as_deref()).or_else(|| self.mins(Some(&p.at))).unwrap_or(0.0);
        if ENDED_BADLY.contains(&typed.status.as_str()) || typed.status == "rolled_back" {
            Seen::Failed(typed.status, ended)
        } else {
            Seen::Stopped(ended)
        }
    }

    fn drop_pending(&self, p: &Pending, thread: &str, why: &str, actions: &mut Vec<String>) -> Result<()> {
        let now = self.now();
        let removed = self.store.pending_remove_matched(
            &p.parent,
            &p.label,
            None,
            PendingExpect { launch_id: p.launch_id.as_deref(), stage: None, thread: Some(Some(thread)) },
            |matched| {
                (matched.parent == BOARD)
                    .then(|| self.jira_ticket(matched.identity.issue.as_deref().unwrap_or(&matched.label)))
                    .flatten()
                    .map(|id| (id, now.clone()))
            },
            Some(&now),
        )?;
        if !removed {
            return Ok(());
        }
        let back = back_on_list(self.return_unjoined(p).as_deref());
        let body = format!("{}'s thread {why} before it joined, so inspan dropped its launch.{back}", p.label);
        if p.parent == BOARD {
            self.resolve_ticket_cards(thread, &format!("launch dropped: thread {why}"))?;
            self.store.msg_new(WATCHER, BOARD, "note", &body, &now)?;
            self.flow_soon();
        } else {
            self.report_up(p, &format!("{body} Launch it again if the work still needs it."))?;
        }
        actions.push(format!("dropped pending {}: thread {why}", p.label));
        Ok(())
    }

    fn fail_pending(
        &self,
        p: &Pending,
        thread: &str,
        status: &str,
        ended: f64,
        actions: &mut Vec<String>,
    ) -> Result<()> {
        let now = self.now();
        if p.parent == BOARD {
            // Redact before entering Store::pending_fail_board so no T3 token lock is ever acquired
            // while holding the Store mutex (prevents lock inversion with HTTP 401 reauth).
            let label_safe = self.redact(p.label.clone());
            let status_safe = self.redact(status.to_string());
            let gh_key = p.identity.issue.as_deref().and_then(parse_github_issue_only).map(|issue| issue_key(&issue));
            let github_restore = gh_key.as_deref().map(|k| (k, p.identity.issue_node.as_deref()));
            let resolve_note = format!("launch dropped: thread ended {status_safe}");
            let removed = self.store.pending_fail_board(
                &p.label,
                p.launch_id.as_deref(),
                thread,
                &resolve_note,
                &now,
                github_restore,
                |matched| {
                    self.jira_ticket(matched.identity.issue.as_deref().unwrap_or(&matched.label))
                        .map(|id| (id, now.clone()))
                },
                |matched, restored| {
                    let back = back_on_list(restored);
                    let body = format!(
                        "{label_safe}'s thread ended {status_safe} {ended:.0} min ago before it joined, so inspan dropped its launch.{back}"
                    );
                    let text = format!("{body} Open its thread to see what went wrong, then launch the issue again.");
                    let redacted = card_text(&text);
                    let data = self.card_data(
                        NewCard {
                            kind: "report",
                            label: Some(&matched.label),
                            ticket: Some(thread),
                            link: matched.link.as_deref(),
                            body: &text,
                            handle: None,
                            options: None,
                            pr: None,
                            approval: None,
                            offer: None,
                            worker: None,
                            blocker: crate::board::Blocker::default(),
                            escalation: None,
                            watch: None,
                        },
                        None,
                    );
                    (text, redacted, data)
                },
            )?;
            if !removed {
                return Ok(());
            }
            self.release_worker_holds(thread)?;
            self.changed();
            self.flow_soon();
        } else {
            let removed = self.store.pending_remove_matched(
                &p.parent,
                &p.label,
                None,
                PendingExpect { launch_id: p.launch_id.as_deref(), stage: None, thread: Some(Some(thread)) },
                |_| None,
                Some(&now),
            )?;
            if !removed {
                return Ok(());
            }
            let body = format!(
                "{}'s thread ended {status} {ended:.0} min ago before it joined, so inspan dropped its launch.",
                p.label
            );
            let link = p.link.as_deref().map(|l| format!(" Its thread: {l}.")).unwrap_or_default();
            self.report_up(p, &format!("{body}{link} Launch it again if the work still needs it."))?;
        }
        actions.push(format!("dropped pending {}: ended {status}", p.label));
        Ok(())
    }

    async fn nudge_pending(
        &self,
        p: &mut Pending,
        thread: &str,
        ended: f64,
        actions: &mut Vec<String>,
    ) -> Result<bool> {
        if self.limited(thread, None).await {
            return Ok(true);
        }
        let now = self.now();
        let call = match p.parent == BOARD {
            true => board_join_call(&p.label, &p.identity, p.profile.as_deref(), p.launch_id.as_deref()),
            false => child_join_call(
                &p.parent,
                &p.label,
                &p.role,
                p.params,
                &p.identity,
                p.profile.as_deref(),
                p.launch_id.as_deref(),
            ),
        };
        let why = format!("Your turn ended {ended:.0} min ago and this thread has not joined its inspan link yet.");
        let handle = self.store.msg_new(WATCHER, thread, "nudge", &why, &now)?;
        let text = format!(
            "{}\n{why} Before anything else, call the inspan `execute` tool with:\n{call}\nThen carry on with your brief.",
            header("nudge", "watcher", &handle, None)
        );
        let send =
            Message { thread_id: thread.into(), message: text, delivery: Delivery::Queue, client_request_id: None };
        if self.harness().send(&send).await.is_err() {
            return Ok(true);
        }
        actions.push(format!("nudge pending {}", p.label));
        if !self.store.pending_mark_nudged(&p.parent, &p.label, &now)? {
            return Ok(false);
        }
        p.nudged = Some(now);
        Ok(true)
    }

    fn report_never_joined(&self, p: Pending, actions: &mut Vec<String>) -> Result<()> {
        if p.reported {
            return Ok(());
        }
        let age = self.mins(Some(&p.at)).unwrap_or(0.0);
        if age < p.params.down as f64 || !self.store.pending_exists(&p.parent, &p.label)? {
            return Ok(());
        }
        if p.parent == BOARD {
            let fix = match p.identity.issue {
                Some(_) => "Retry on its board row launches it again, and Drop frees its slot.",
                None => "Drop on its board row frees its slot.",
            };
            let next = match p.thread {
                Some(_) => format!(
                    "Open its thread to see where it stopped. {fix} Archiving or deleting that thread frees the slot too."
                ),
                None => format!("Its launch never returned a thread. {fix}"),
            };
            let body = format!("{} was opened {age:.0} min ago and never joined. {next}", p.label);
            let handle = self.store.msg_new(WATCHER, BOARD, "report", &body, &self.now())?;
            self.board_card(NewCard {
                kind: "report",
                label: Some(&p.label),
                ticket: p.thread.as_deref(),
                link: p.link.as_deref(),
                body: &body,
                handle: Some(&handle),
                options: None,
                pr: None,
                approval: None,
                offer: None,
                worker: None,
                blocker: crate::board::Blocker::default(),
                escalation: None,
                watch: None,
            })?;
        } else {
            let thread = p.link.as_deref().map(|l| format!(" Its thread: {l}.")).unwrap_or_default();
            let body = format!(
                "{} was opened {age:.0} min ago and never joined.{thread} Check its launch; wf.sweep() drops it.",
                p.label
            );
            self.report_up(&p, &body)?;
        }
        self.store.pending_mark_reported(&p.parent, &p.label)?;
        actions.push(format!("report never-joined {}", p.label));
        Ok(())
    }

    fn report_up(&self, p: &Pending, body: &str) -> Result<()> {
        let now = self.now();
        let handle = self.store.msg_new(WATCHER, &p.parent, "report", body, &now)?;
        let msg = format!("{}\n{body}", header("report", &p.label, &handle, None));
        self.store.outbox_push(&p.parent, &msg, &handle, &now)
    }
}

fn back_on_list(report: Option<&str>) -> String {
    report.map(|id| format!(" Its report is back on New issues as {id}.")).unwrap_or_default()
}
