use serde::Serialize;
use serde_json::{Value, json};

use crate::board::BOARD;
use crate::clock::{iso, parse_ts, plus_minutes};
use crate::codehost::{ChangeRef, Forge};
use crate::store::{HistoryRead, Link, MergeSeen};
use crate::wf::Wf;

pub const HISTORY_WINDOW_MINS: u64 = 60;
pub const HISTORY_SHOWN: usize = 50;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum HistoryStatus {
    Complete,
    Partial,
    Unavailable,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum HistoryGapKind {
    Recording,
    Watcher,
    Lost,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HistoryGap {
    pub kind: HistoryGapKind,
    pub since: Option<String>,
}

#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct HistoryCount {
    pub total: usize,
    pub shown: usize,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum HistoryKind {
    Merge,
    Start,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HistoryPr {
    pub forge: String,
    pub repo: String,
    pub number: u64,
    pub reference: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub title: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HistoryTicket {
    pub thread: String,
    pub missing: bool,
    pub label: Option<String>,
    pub issue: Option<String>,
    pub part: Option<String>,
    pub initiative: Option<String>,
    pub done: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HistoryEvent {
    pub id: String,
    pub kind: HistoryKind,
    pub observed_at: String,
    pub merged_at: Option<String>,
    pub pr: Option<HistoryPr>,
    pub tickets: Vec<HistoryTicket>,
    pub repo: Value,
    pub project: Value,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DispatchHistory {
    pub status: HistoryStatus,
    pub window_mins: u64,
    pub from: String,
    pub as_of: String,
    pub recorded_since: Option<String>,
    pub observed_through: Option<String>,
    pub stale_after: Option<String>,
    pub gaps: Vec<HistoryGap>,
    pub merges: HistoryCount,
    pub starts: HistoryCount,
    pub truncated: bool,
    pub events: Vec<HistoryEvent>,
    pub error: Option<String>,
}

impl DispatchHistory {
    pub(crate) fn redact(&mut self, redact: &dyn Fn(String) -> String) {
        let text = |s: &mut String| *s = redact(std::mem::take(s));
        let opt = |s: &mut Option<String>| {
            if let Some(v) = s.as_mut() {
                *v = redact(std::mem::take(v));
            }
        };
        for e in &mut self.events {
            let raw = std::mem::take(&mut e.id);
            e.id = if redact(raw.clone()) == raw { raw } else { redacted_id(&raw) };
            e.repo = crate::wf::redact_board_json(std::mem::take(&mut e.repo), redact);
            e.project = crate::wf::redact_board_json(std::mem::take(&mut e.project), redact);
            if let Some(pr) = e.pr.as_mut() {
                text(&mut pr.repo);
                text(&mut pr.reference);
                text(&mut pr.url);
                if let Some(title) = &mut pr.title {
                    *title = crate::activity::redact_inline_secrets(&redact(std::mem::take(title)));
                }
            }
            for t in &mut e.tickets {
                text(&mut t.thread);
                opt(&mut t.label);
                opt(&mut t.issue);
                opt(&mut t.part);
                opt(&mut t.initiative);
            }
        }
        opt(&mut self.error);
    }

    fn unavailable(from: String, as_of: String, error: String) -> DispatchHistory {
        DispatchHistory {
            status: HistoryStatus::Unavailable,
            window_mins: HISTORY_WINDOW_MINS,
            from,
            as_of,
            recorded_since: None,
            observed_through: None,
            stale_after: None,
            gaps: Vec::new(),
            merges: HistoryCount::default(),
            starts: HistoryCount::default(),
            truncated: false,
            events: Vec::new(),
            error: Some(error),
        }
    }
}

fn forge_name(f: &Forge) -> &'static str {
    match f {
        Forge::Github => "github",
        Forge::Gitlab { .. } => "gitlab",
    }
}

fn ticket_ref(thread: &str, link: Option<&Link>) -> HistoryTicket {
    match link {
        Some(l) => HistoryTicket {
            thread: thread.into(),
            missing: false,
            label: Some(l.label.clone()),
            issue: l.identity.issue.clone(),
            part: l.identity.part.clone(),
            initiative: l.identity.parent_issue.clone(),
            done: l.closed,
        },
        None => HistoryTicket {
            thread: thread.into(),
            missing: true,
            label: None,
            issue: None,
            part: None,
            initiative: None,
            done: false,
        },
    }
}

impl Wf {
    pub fn dispatch_history(&self) -> DispatchHistory {
        let now = self.clock.now();
        let as_of = iso(now);
        let from = iso(plus_minutes(now, -(HISTORY_WINDOW_MINS as f64)));
        match self.store.dispatch_history(&from, &as_of, HISTORY_SHOWN) {
            Ok(read) => self.history_of(read, from, as_of),
            Err(e) => {
                tracing::warn!("dispatch history read failed: {e:#}");
                DispatchHistory::unavailable(from, as_of, self.redact(format!("{e:#}")))
            }
        }
    }

    fn history_of(&self, read: HistoryRead, from: String, as_of: String) -> DispatchHistory {
        let stale_after = self.history_stale_after(read.checked.as_deref());
        let gaps = self.history_gaps(&from, &read, stale_after.as_deref());
        let merges = HistoryCount { total: read.merge_total, shown: read.merges.len() };
        let starts = HistoryCount { total: read.start_total, shown: read.starts.len() };
        let mut events: Vec<HistoryEvent> = read
            .merges
            .iter()
            .map(|m| self.merge_event(m, &read))
            .chain(read.starts.iter().map(|l| self.start_event(l)))
            .collect();
        events.sort_by(|a, b| b.observed_at.cmp(&a.observed_at).then_with(|| a.id.cmp(&b.id)));
        DispatchHistory {
            status: if gaps.is_empty() { HistoryStatus::Complete } else { HistoryStatus::Partial },
            window_mins: HISTORY_WINDOW_MINS,
            from,
            as_of,
            recorded_since: read.recorded_since,
            observed_through: read.checked,
            stale_after,
            gaps,
            merges,
            starts,
            truncated: merges.shown < merges.total || starts.shown < starts.total,
            events,
            error: None,
        }
    }

    fn history_stale_after(&self, checked: Option<&str>) -> Option<String> {
        let config = self.config();
        if config.board.reconcile_idle_minutes == 0 {
            return None;
        }
        let every = config.board.reconcile_idle_minutes.max(config.watcher_interval_secs.max(60) / 60);
        checked.and_then(parse_ts).map(|t| iso(plus_minutes(t, 3.0 * every as f64)))
    }

    fn history_gaps(&self, from: &str, read: &HistoryRead, stale_after: Option<&str>) -> Vec<HistoryGap> {
        let mut gaps = Vec::new();
        let recorded = read.recorded_since.as_deref();
        if recorded.is_none_or(|r| r > from) {
            gaps.push(HistoryGap { kind: HistoryGapKind::Recording, since: recorded.map(String::from) });
        }
        if stale_after.is_none_or(|s| s < iso(self.clock.now()).as_str()) {
            gaps.push(HistoryGap { kind: HistoryGapKind::Watcher, since: read.checked.clone() });
        }
        if let Some(lost) = read.lost.as_deref().filter(|l| *l >= from) {
            gaps.push(HistoryGap { kind: HistoryGapKind::Lost, since: Some(lost.into()) });
        }
        gaps
    }

    pub(crate) fn record_merge(
        &self,
        repo: &str,
        pr: u64,
        merged_at: Option<&str>,
        tickets: &[&str],
        title: Option<&str>,
    ) {
        let now = self.now();
        let title = title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| crate::activity::redact_inline_secrets(&self.redact(s.to_string())))
            .map(|s| crate::review_text::clip(&s, 240));
        match self.store.merge_seen_with_title(repo, pr, &now, merged_at, tickets, title.as_deref()) {
            Ok(true) => {
                self.changed();
            }
            Ok(false) => {}
            Err(e) => {
                tracing::warn!("recording the merge of {repo}#{pr} for dispatch history failed: {e:#}");
                if let Err(e) = self.store.history_lost(&now) {
                    tracing::warn!("marking dispatch history incomplete failed: {e:#}");
                }
            }
        }
    }

    pub(crate) fn board_ticket_of(&self, thread: &str) -> Option<String> {
        let ln = self.store.link_get(thread).ok().flatten()?;
        if ln.parent == BOARD {
            return Some(ln.child);
        }
        let up = self.store.link_get(&ln.parent).ok().flatten()?;
        (up.parent == BOARD).then_some(up.child)
    }

    fn merge_event(&self, m: &MergeSeen, read: &HistoryRead) -> HistoryEvent {
        let change = ChangeRef::of_key(&m.repo, m.pr);
        let key = change.key();
        let tickets: Vec<HistoryTicket> = m
            .tickets
            .iter()
            .filter_map(|t| match read.tickets.get(t) {
                Some(l) if l.parent == BOARD => Some(ticket_ref(t, Some(l))),
                Some(_) => None,
                None => Some(ticket_ref(t, None)),
            })
            .collect();
        let project = tickets.iter().find(|t| !t.missing).map_or(Value::Null, |t| self.place_of(&t.thread).1);
        HistoryEvent {
            id: format!("merge:{}:{key}#{}", forge_name(&change.forge), m.pr),
            kind: HistoryKind::Merge,
            observed_at: m.observed_at.clone(),
            merged_at: m.merged_at.clone(),
            pr: Some(HistoryPr {
                forge: forge_name(&change.forge).into(),
                repo: key.clone(),
                number: m.pr,
                reference: format!("{key}#{}", m.pr),
                url: self.host.url(&change),
                title: m.title.clone(),
            }),
            tickets,
            repo: json!(key),
            project,
        }
    }

    fn start_event(&self, l: &Link) -> HistoryEvent {
        let (repo, project) = self.place_of(&l.child);
        HistoryEvent {
            id: format!("start:{}", l.launch_id.as_deref().unwrap_or(&l.child)),
            kind: HistoryKind::Start,
            observed_at: l.opened.clone(),
            merged_at: None,
            pr: None,
            tickets: vec![ticket_ref(&l.child, Some(l))],
            repo,
            project,
        }
    }
}

fn redacted_id(raw: &str) -> String {
    static KEY: std::sync::OnceLock<ring::hmac::Key> = std::sync::OnceLock::new();
    let key = KEY.get_or_init(|| {
        ring::hmac::Key::generate(ring::hmac::HMAC_SHA256, &ring::rand::SystemRandom::new())
            .expect("the system random source is available")
    });
    let tag = ring::hmac::sign(key, raw.as_bytes());
    let kind = raw.split(':').next().unwrap_or("event");
    format!("redacted:{kind}:{}", tag.as_ref()[..12].iter().map(|b| format!("{b:02x}")).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_reaches_every_event_string_including_its_id() {
        let mut h = DispatchHistory::unavailable("f".into(), "t".into(), "cred-9 failed".into());
        h.events.push(HistoryEvent {
            id: "merge:github:acme/cred-9#7".into(),
            kind: HistoryKind::Merge,
            observed_at: "t".into(),
            merged_at: None,
            pr: Some(HistoryPr {
                forge: "github".into(),
                repo: "acme/cred-9".into(),
                number: 7,
                reference: "acme/cred-9#7".into(),
                url: "https://github.com/acme/cred-9/pull/7".into(),
                title: Some("Rotate cred-9".into()),
            }),
            tickets: vec![HistoryTicket {
                thread: "mcp:cred-9".into(),
                missing: false,
                label: Some("cred-9".into()),
                issue: Some("acme/cred-9#1".into()),
                part: None,
                initiative: Some("acme/cred-9#2".into()),
                done: false,
            }],
            repo: Value::String("acme/cred-9".into()),
            project: serde_json::json!({"title": "cred-9"}),
        });

        h.redact(&|s: String| s.replace("cred-9", "[redacted]"));

        let text = serde_json::to_string(&h).unwrap();
        assert!(!text.contains("cred-9"), "{text}");
    }

    #[test]
    fn two_merges_whose_ids_redact_alike_keep_distinct_ids() {
        let mut h = DispatchHistory::unavailable("f".into(), "t".into(), String::new());
        for repo in ["acme/cred-1", "acme/cred-2"] {
            h.events.push(HistoryEvent {
                id: format!("merge:github:{repo}#7"),
                kind: HistoryKind::Merge,
                observed_at: "t".into(),
                merged_at: None,
                pr: None,
                tickets: vec![],
                repo: Value::String(repo.into()),
                project: Value::Null,
            });
        }

        h.redact(&|s: String| s.replace("cred-1", "[redacted]").replace("cred-2", "[redacted]"));

        assert_ne!(h.events[0].id, h.events[1].id);
        assert!(
            h.events.iter().all(|e| e.id.starts_with("redacted:merge:") && !e.id.contains("cred")),
            "{:?}",
            h.events
        );
        assert_eq!(h.events[0].id, redacted_id("merge:github:acme/cred-1#7"), "stable across snapshots");
    }
}
