use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use serde_json::Value;

use crate::board::BOARD;
use crate::clock::parse_ts;
use crate::config::Config;
use crate::harness::ThreadRead;
use crate::store::{Link, Pending};
use crate::wf::{ACTIVE, Wf, truthy};

pub(crate) const RUN_ENDED: &str = "latestRunCompletedAt";

pub(crate) fn run_ended(read: &ThreadRead) -> Option<&str> {
    let latest = read.thread.latest_run_id.as_deref()?;
    read.recent_runs.iter().find(|r| r.run_id == latest)?.completed_at.as_deref()
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LastRun {
    busy: bool,
    waits: bool,
    seen_busy: Option<Timestamp>,
    ended: Option<Timestamp>,
}

impl LastRun {
    pub(crate) fn record(&mut self, th: &Value, at: &str) {
        let waited = self.waits;
        self.waits = truthy(&th["blockedOnThreadWait"]) || truthy(&th["pendingBackgroundTasks"]);
        self.busy = self.waits || th["status"].as_str().is_some_and(|s| ACTIVE.contains(&s));
        if self.busy || waited {
            self.seen_busy = parse_ts(at);
        }
        self.ended = th[RUN_ENDED].as_str().or(th["updatedAt"].as_str()).and_then(parse_ts);
    }

    /// `None` while the thread is busy, and when no read says when it last ran.
    pub(crate) fn quiet_since(&self) -> Option<Timestamp> {
        let ended = self.ended.filter(|_| !self.busy)?;
        Some(self.seen_busy.map_or(ended, |seen| seen.max(ended)))
    }
}

impl Wf {
    pub(crate) fn idle_tickets(&self, cfg: &Config, open_links: &[Link], pending: &[Pending]) -> HashSet<String> {
        let limit = cfg.idle_release_minutes();
        if limit == 0 {
            return HashSet::new();
        }
        let joined: HashSet<&str> = open_links.iter().map(|l| l.child.as_str()).collect();
        let launching: HashSet<&str> = pending
            .iter()
            .filter(|p| !p.thread.as_deref().is_some_and(|t| joined.contains(t)))
            .map(|p| p.parent.as_str())
            .collect();
        let mut under: HashMap<&str, Vec<&str>> = HashMap::new();
        for l in open_links {
            under.entry(l.parent.as_str()).or_default().push(l.child.as_str());
        }
        let now = self.clock.now();
        let mins = |t: Timestamp| now.duration_since(t).as_secs_f64() / 60.0;
        let grace = self.pass_grace_mins();
        let reads = self.reads.lock().unwrap_or_else(|e| e.into_inner());
        let idle = |thread: &str| {
            !launching.contains(thread)
                && reads
                    .get(thread)
                    .and_then(|r| r.quiet())
                    .is_some_and(|(read_at, since)| mins(read_at) <= grace && mins(since) >= limit as f64)
        };
        let all_idle = |ticket: &str| {
            let mut seen = HashSet::from([ticket]);
            let mut left = vec![ticket];
            while let Some(thread) = left.pop() {
                if !idle(thread) {
                    return false;
                }
                left.extend(under.get(thread).into_iter().flatten().copied().filter(|t| seen.insert(t)));
            }
            true
        };
        under.get(BOARD).into_iter().flatten().filter(|t| all_idle(t)).map(|t| t.to_string()).collect()
    }
}
