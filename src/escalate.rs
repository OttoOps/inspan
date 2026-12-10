use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{BOARD, Card, CardRef, LaunchArgs, NewCard};
use crate::clock::local_clock;
use crate::store::Link;
use crate::wf::{WATCHER, Wf};

pub const OPEN_THREAD: &str = "Open thread";
pub const NUDGE_AGAIN: &str = "Nudge again";
pub const RELAUNCH: &str = "Relaunch";
pub const CLOSE_LINK: &str = "Close link";
pub const DISMISS: &str = "Dismiss";

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum EscalationReason {
    Idle,
    Failed,
}

/// What the watcher saw when it escalated a board ticket, for the board to render live.
///
/// `thread` and `recovered` are never stored: each read of the card fills them from the
/// ticket's link as it stands, so they follow a move and a recovery.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CardEscalation {
    pub reason: EscalationReason,
    pub idle_since: String,
    pub nudges: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_runs: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
    #[serde(default, skip_deserializing)]
    pub thread: Option<String>,
    #[serde(default, skip_deserializing)]
    pub recovered: bool,
}

impl CardEscalation {
    pub fn body(&self, label: &str) -> String {
        let nudged = match self.nudges {
            1 => "1 nudge went unanswered".to_string(),
            n => format!("{n} nudges went unanswered"),
        };
        let latest = self.ended.as_deref().filter(|s| *s != "failed");
        let what = match (self.reason, self.failed_runs.unwrap_or(1)) {
            (EscalationReason::Idle, _) => {
                format!("No activity since {}, and {nudged}.", local_clock(&self.idle_since))
            }
            (EscalationReason::Failed, 1) => match latest {
                Some(s) => format!("Its last run was {s}, and {nudged}."),
                None => format!("Its last run failed, and {nudged}."),
            },
            (EscalationReason::Failed, n) => format!("Its last {n} runs failed, and {nudged}."),
        };
        format!("{label} stopped and isn't responding.\n{what}\nOpen its thread to see where it stopped.")
    }
}

pub fn escalation_options(ln: &Link) -> Vec<String> {
    let relaunch = ln.identity.issue.is_some().then_some(RELAUNCH);
    [Some(OPEN_THREAD), Some(NUDGE_AGAIN), relaunch, Some(CLOSE_LINK)].into_iter().flatten().map(String::from).collect()
}

#[derive(Clone, Copy)]
pub enum EscalateAct {
    Open,
    Nudge,
    Relaunch,
    Close,
    Dismiss,
}

impl EscalateAct {
    pub fn parse(text: &str) -> Option<EscalateAct> {
        [
            (OPEN_THREAD, EscalateAct::Open),
            (NUDGE_AGAIN, EscalateAct::Nudge),
            (RELAUNCH, EscalateAct::Relaunch),
            (CLOSE_LINK, EscalateAct::Close),
            (DISMISS, EscalateAct::Dismiss),
        ]
        .into_iter()
        .find(|(word, _)| word.eq_ignore_ascii_case(text.trim()))
        .map(|(_, act)| act)
    }
}

impl Wf {
    pub(crate) fn escalate_to_board(&self, ln: &Link, esc: &CardEscalation) -> Result<String> {
        let body = esc.body(&ln.label);
        let handle = self.store.msg_new(WATCHER, BOARD, "escalate", &body, &self.now())?;
        self.board_card(NewCard {
            kind: "escalate",
            label: Some(&ln.label),
            ticket: Some(&ln.child),
            link: ln.link.as_deref(),
            body: &body,
            handle: Some(&handle),
            options: Some(escalation_options(ln)),
            pr: None,
            approval: None,
            offer: None,
            worker: None,
            escalation: Some(esc),
        })?;
        Ok(handle)
    }

    pub(crate) fn live_escalation(&self, mut c: Card) -> Card {
        let Some(e) = c.escalation.as_mut() else { return c };
        let ln = c.ticket.as_deref().and_then(|t| self.store.link_get(t).ok().flatten());
        e.thread = c.ticket.clone();
        e.recovered =
            ln.as_ref().is_none_or(|l| l.closed || !l.escalated || l.busy_since.is_some() || l.gate.is_some());
        if let Some(url) = ln.and_then(|l| l.link) {
            c.link = Some(url);
        }
        if e.recovered && !c.options.iter().any(|o| o == DISMISS) {
            c.options.push(DISMISS.into());
        }
        c
    }

    pub(crate) async fn answer_escalation(&self, card: &Card, act: EscalateAct) -> Result<Value> {
        let ticket = card.ticket.as_deref().ok_or_else(|| anyhow!("card {} has no ticket thread", card.id))?;
        let seen = CardRef { at: Some(&card.at), token: Some(&card.token) };
        if !matches!(act, EscalateAct::Open | EscalateAct::Dismiss) {
            self.ensure_card_open(card).await?;
        }
        let mut out = match act {
            EscalateAct::Open => {
                let url = card.link.as_deref().ok_or_else(|| anyhow!("T3 has not given this thread a link yet"))?;
                json!({"open": url, "resolved": false})
            }
            EscalateAct::Dismiss => self.dismiss_at(&card.id, &seen).await?,
            EscalateAct::Close => self.close_ticket(ticket, true).await?,
            EscalateAct::Relaunch => self.relaunch_ticket(ticket).await?,
            EscalateAct::Nudge => self.nudge_again(card, ticket).await?,
        };
        out["card"] = json!(card.id);
        Ok(out)
    }

    async fn ensure_card_open(&self, card: &Card) -> Result<()> {
        let _g = self.lock.lock().await;
        if !self.cards()?.iter().any(|c| c.seq == card.seq) {
            bail!("card {} was already answered, so nothing was done", card.id);
        }
        Ok(())
    }

    async fn relaunch_ticket(&self, ticket: &str) -> Result<Value> {
        let ln = self
            .store
            .link_get(ticket)?
            .filter(|l| !l.closed && l.parent == BOARD)
            .ok_or_else(|| anyhow!("this ticket is already closed; dismiss the card instead"))?;
        let issue = ln
            .identity
            .issue
            .clone()
            .ok_or_else(|| anyhow!("{} has no issue to launch again; close its link instead", ln.label))?;
        let closed = self.close_ticket(ticket, true).await?;
        let args = LaunchArgs {
            issue: issue.clone(),
            parent_issue: ln.identity.parent_issue.clone(),
            part: ln.identity.part.clone(),
            project: ln.project.clone(),
            title: None,
            model: None,
            effort: None,
            profile: ln.profile.clone(),
            node: ln.identity.issue_node.clone(),
        };
        let launch = self.launch_ticket(args).await.map_err(|e| {
            anyhow!("closed {}, but launching {issue} again failed: {e:#}; launch it from the board", ln.label)
        })?;
        Ok(json!({"closed": closed, "launch": launch}))
    }

    async fn nudge_again(&self, card: &Card, ticket: &str) -> Result<Value> {
        let _g = self.lock.lock().await;
        let mut ln = self
            .store
            .link_get(ticket)?
            .filter(|l| !l.closed)
            .ok_or_else(|| anyhow!("card {}'s ticket is closed; dismiss it instead", card.id))?;
        if !self.cards()?.iter().any(|c| c.seq == card.seq) {
            bail!("card {} was already answered, so no nudge was sent", card.id);
        }
        let now = self.now();
        let why = "The user asked the board to nudge you again: this thread has gone quiet with its link to \
                   its parent open and no gate.";
        let action = format!("nudge {} from the board", ln.label);
        self.nudge(&ln, why, " This nudge came from the user.", action, &mut Vec::new()).await?;
        ln.nudges = ln.nudges.max(ln.params.miss);
        ln.last_nudge = Some(now.clone());
        ln.escalated = false;
        ln.escalation = None;
        self.store.link_save(&ln)?;
        self.store.waiting_resolve_seq(BOARD, card.seq, Some("answered: nudge again"), &now)?;
        self.changed();
        Ok(json!({"nudged": ln.label}))
    }
}
