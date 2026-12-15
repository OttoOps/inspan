use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{BOARD, Card, CardRef, LaunchArgs, NewCard};
use crate::clock::{iso, local_clock, parse_ts, plus_minutes};
use crate::store::Link;
use crate::wf::Wf;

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
    pub fn from_legacy(body: &str, label: &str, ln: Option<&Link>, at: &str) -> CardEscalation {
        let body = body.strip_prefix(label).unwrap_or(body);
        let after = |pat: &str| body.find(pat).map(|i| &body[i + pat.len()..]);
        let num = |pat: &str| {
            let rest = after(pat)?;
            rest[..rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len())].parse::<i64>().ok()
        };
        let failed = num(" failed ").filter(|_| body.contains(" runs in a row"));
        let ended = after(" had its last run end ").and_then(|r| r.split_whitespace().next()).map(String::from);
        let (reason, failed_runs, ended) = match (failed, ended) {
            (Some(n), _) => (EscalationReason::Failed, Some(n), Some("failed".to_string())),
            (None, Some(status)) => (EscalationReason::Failed, Some(1), Some(status)),
            (None, None) => (EscalationReason::Idle, None, None),
        };
        let idle = num(" has sat idle for ").and_then(|m| Some(iso(plus_minutes(parse_ts(at)?, -(m as f64)))));
        let seen = ln.map(|l| l.last_seen.clone().unwrap_or_else(|| l.last_up.clone()));
        CardEscalation {
            reason,
            idle_since: idle.or(seen).unwrap_or_else(|| at.to_string()),
            nudges: num(" through ").or(ln.map(|l| l.nudges)).unwrap_or(0),
            failed_runs,
            ended,
            thread: None,
            recovered: false,
        }
    }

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
    escalation_options_for(ln.identity.issue.is_some())
}

pub fn escalation_options_for(has_issue: bool) -> Vec<String> {
    let relaunch = has_issue.then_some(RELAUNCH);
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
    pub(crate) fn escalate_to_board(
        &self,
        ln: &mut Link,
        esc: &CardEscalation,
        run: Option<String>,
        now: &str,
    ) -> Result<bool> {
        let body = esc.body(&ln.label);
        let data = self.card_data(
            NewCard {
                kind: "escalate",
                label: Some(&ln.label),
                ticket: Some(&ln.child),
                link: ln.link.as_deref(),
                body: &body,
                handle: None,
                options: Some(escalation_options(ln)),
                pr: None,
                approval: None,
                offer: None,
                worker: None,
                blocker: crate::board::Blocker::default(),
                escalation: Some(esc),
                watch: None,
            },
            None,
        );
        let text = crate::board::card_text(&self.redact(body.clone()));
        let queued = self.store.queue_escalation(ln, &body, run, now, Some((text, data)))?;
        if queued {
            self.changed();
        }
        Ok(queued)
    }

    pub(crate) fn live_escalation(&self, mut c: Card) -> Card {
        let Some(e) = c.escalation.as_mut() else { return c };
        let ln = c.ticket.as_deref().and_then(|t| self.store.link_get(t).ok().flatten());
        e.thread = c.ticket.clone();
        e.recovered =
            ln.as_ref().is_none_or(|l| l.closed || !l.escalated || l.busy_since.is_some() || l.gate.is_some());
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
            note: None,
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

#[cfg(test)]
mod tests {
    use super::*;

    const AT: &str = "2026-11-17T14:00:00Z";

    fn legacy(how: &str) -> String {
        format!(
            "Retry failed checks {how} through 2 nudges, with no gate open. Look at it, then wf.reply, relaunch it, or \
             wf.close({{child: \"mcp:t\"}}). Its thread: mcp:t"
        )
    }

    #[test]
    fn a_legacy_idle_body_dates_the_idle_from_the_card() {
        let e = CardEscalation::from_legacy(&legacy("has sat idle for 90 min"), "Retry failed checks", None, AT);
        assert_eq!((e.reason, e.nudges, e.failed_runs, e.ended), (EscalationReason::Idle, 2, None, None));
        assert_eq!(e.idle_since, "2026-11-17T12:30:00Z");
    }

    #[test]
    fn a_legacy_failed_body_keeps_its_run_count() {
        let e = CardEscalation::from_legacy(&legacy("failed 3 runs in a row"), "Retry failed checks", None, AT);
        assert_eq!((e.reason, e.failed_runs, e.ended.as_deref()), (EscalationReason::Failed, Some(3), Some("failed")));
        assert!(e.body("Retry failed checks").contains("Its last 3 runs failed, and 2 nudges went unanswered."));
    }

    #[test]
    fn a_legacy_bad_end_body_keeps_how_the_run_ended() {
        let e =
            CardEscalation::from_legacy(&legacy("had its last run end interrupted"), "Retry failed checks", None, AT);
        assert_eq!(
            (e.reason, e.failed_runs, e.ended.as_deref()),
            (EscalationReason::Failed, Some(1), Some("interrupted"))
        );
        assert!(e.body("Retry failed checks").contains("Its last run was interrupted"));
    }

    #[test]
    fn an_unreadable_body_falls_back_to_an_idle_card_dated_at_the_card() {
        let e = CardEscalation::from_legacy("something else", "Retry failed checks", None, AT);
        assert_eq!((e.reason, e.nudges, e.idle_since.as_str()), (EscalationReason::Idle, 0, AT));
    }
}
