use std::collections::HashMap;

use anyhow::Result;
use serde_json::json;

use crate::board::{BOARD, NewCard, board_join_call};
use crate::harness::Thread;
use crate::store::Pending;
use crate::wf::{ENDED_BADLY, WATCHER, Wf, child_join_call, header, thread_is_busy, thread_is_stopped};

const PENDING_GRACE_MINUTES: f64 = 5.0;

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
        let th = match self.read_thread(thread).await {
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
        let Ok(typed) = serde_json::from_value::<Thread>(th.clone()) else {
            return Seen::Alive;
        };
        if thread_is_busy(&typed) || !thread_is_stopped(&typed) {
            return Seen::Alive;
        }
        let ended = self.mins(th["updatedAt"].as_str()).or_else(|| self.mins(Some(&p.at))).unwrap_or(0.0);
        let status = th["status"].as_str().unwrap_or_default();
        if ENDED_BADLY.contains(&status) || status == "rolled_back" {
            Seen::Failed(status.to_string(), ended)
        } else {
            Seen::Stopped(ended)
        }
    }

    fn drop_pending(&self, p: &Pending, thread: &str, why: &str, actions: &mut Vec<String>) -> Result<()> {
        let body = format!("{}'s thread {why} before it joined, so t3cm dropped its launch.", p.label);
        if p.parent == BOARD {
            self.resolve_ticket_cards(thread, &format!("launch dropped: thread {why}"))?;
            self.store.msg_new(WATCHER, BOARD, "note", &body, &self.now())?;
            self.flow_soon();
        } else {
            self.report_up(p, &format!("{body} Launch it again if the work still needs it."))?;
        }
        self.store.pending_remove(&p.parent, &p.label)?;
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
        let body = format!(
            "{}'s thread ended {status} {ended:.0} min ago before it joined, so t3cm dropped its launch.",
            p.label
        );
        if p.parent == BOARD {
            self.resolve_ticket_cards(thread, &format!("launch dropped: thread ended {status}"))?;
            let text = format!("{body} Open its thread to see what went wrong, then launch the issue again.");
            let handle = self.store.msg_new(WATCHER, BOARD, "report", &text, &self.now())?;
            self.board_card(NewCard {
                kind: "report",
                label: Some(&p.label),
                ticket: Some(thread),
                link: p.link.as_deref(),
                body: &text,
                handle: Some(&handle),
                options: None,
                pr: None,
                approval: None,
                offer: None,
                worker: None,
            })?;
            self.flow_soon();
        } else {
            let link = p.link.as_deref().map(|l| format!(" Its thread: {l}.")).unwrap_or_default();
            self.report_up(p, &format!("{body}{link} Launch it again if the work still needs it."))?;
        }
        self.store.pending_remove(&p.parent, &p.label)?;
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
        let now = self.now();
        let call = match p.parent == BOARD {
            true => board_join_call(&p.label, &p.identity),
            false => child_join_call(&p.parent, &p.label, &p.role, p.params, &p.identity),
        };
        let why = format!("Your turn ended {ended:.0} min ago and this thread has not joined its t3cm link yet.");
        let handle = self.store.msg_new(WATCHER, thread, "nudge", &why, &now)?;
        let text = format!(
            "{}\n{why} Before anything else, call the t3cm `execute` tool with:\n{call}\nThen carry on with your brief.",
            header("nudge", "watcher", &handle, None)
        );
        let sent = self.t3.call("t3_thread_send", json!({"threadId": thread, "message": text, "mode": "queue"})).await;
        if sent.is_err() {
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
            let next = match p.thread {
                Some(_) => {
                    "Open its thread to see where it stopped. Archiving or deleting that thread drops the \
                            launch and frees its slot."
                }
                None => "Its launch never returned a thread.",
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
