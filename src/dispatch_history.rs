use serde::Serialize;
use serde_json::{Value, json};

use crate::board::BOARD;
use crate::clock::{iso, parse_ts, plus_minutes};
use crate::codehost::{ChangeRef, Forge};
use crate::reconcile::LAST_CHECK;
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
    pub gaps: Vec<HistoryGap>,
    pub merges: HistoryCount,
    pub starts: HistoryCount,
    pub truncated: bool,
    pub events: Vec<HistoryEvent>,
    pub error: Option<String>,
}

impl DispatchHistory {
    fn unavailable(from: String, as_of: String, error: String) -> DispatchHistory {
        DispatchHistory {
            status: HistoryStatus::Unavailable,
            window_mins: HISTORY_WINDOW_MINS,
            from,
            as_of,
            recorded_since: None,
            observed_through: None,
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
        let observed_through = self.store.meta_get(LAST_CHECK).ok().flatten();
        let gaps = self.history_gaps(&from, read.recorded_since.as_deref(), observed_through.as_deref());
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
            observed_through,
            gaps,
            merges,
            starts,
            truncated: merges.shown < merges.total || starts.shown < starts.total,
            events,
            error: None,
        }
    }

    fn history_gaps(&self, from: &str, recorded: Option<&str>, checked: Option<&str>) -> Vec<HistoryGap> {
        let mut gaps = Vec::new();
        if recorded.is_none_or(|r| r > from) {
            gaps.push(HistoryGap { kind: HistoryGapKind::Recording, since: recorded.map(String::from) });
        }
        let config = self.config();
        let every = config.board.reconcile_idle_minutes.max(config.watcher_interval_secs.max(60) / 60);
        let stale = checked.and_then(parse_ts).is_none_or(|t| {
            plus_minutes(t, 3.0 * every as f64) < self.clock.now() || config.board.reconcile_idle_minutes == 0
        });
        if stale {
            gaps.push(HistoryGap { kind: HistoryGapKind::Watcher, since: checked.map(String::from) });
        }
        gaps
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
            }),
            tickets,
            repo: json!(key),
            project,
        }
    }

    fn start_event(&self, l: &Link) -> HistoryEvent {
        let (repo, project) = self.place_of(&l.child);
        HistoryEvent {
            id: format!("start:{}", l.child),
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
