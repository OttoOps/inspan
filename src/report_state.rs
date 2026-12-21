use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::clock::parse_ts;
use crate::store::NewIssue;

pub const HISTORY_CAP: usize = 16;

/// How long after its last read a report not known closed is read again.
pub const REREAD: SignedDuration = SignedDuration::from_mins(30);

/// How long after its last read a closed report is read again, so a reopen still shows.
pub const REREAD_CLOSED: SignedDuration = SignedDuration::from_hours(6);

/// How long after GitHub closed its issue a launched report whose ticket finished is still read,
/// so a reopen can bring it back to New issues.
pub const LAUNCHED_WATCH: SignedDuration = SignedDuration::from_hours(30 * 24);

/// The most issues one pass asks GitHub about, all under one owner, in one query.
pub const ASKS_PER_PASS: usize = 100;
pub const REPOS_PER_PASS: usize = 20;

/// A thread reports an issue right after filing it, so the first read of a report with no node id
/// accepts only an issue GitHub created up to this long before the report.
pub const FILED_BEFORE: SignedDuration = SignedDuration::from_hours(1);

/// How far a reporting machine's clock may run behind GitHub's.
pub const CLOCK_SKEW: SignedDuration = SignedDuration::from_mins(1);

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ReportState {
    Open,
    Closed,
    #[default]
    Unknown,
}

/// Two failed reads sent in the same second can't be ordered, so the stale record keeps the
/// greater of their reasons.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StaleReason {
    Failed,
    NotFound,
    Identity,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReportStale {
    pub since: String,
    pub last: String,
    pub reason: StaleReason,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReportChange {
    pub state: ReportState,
    pub seen_at: String,
}

/// What inspan last verified on GitHub about a reported issue. A report that no read has
/// verified, a legacy one included, is `unknown`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReportGithub {
    #[serde(default)]
    pub state: ReportState,
    #[serde(default)]
    pub checked_at: Option<String>,
    #[serde(default)]
    pub stale: Option<ReportStale>,
    #[serde(default)]
    pub node_id: Option<String>,
    #[serde(default)]
    pub repo_id: Option<String>,
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub number: Option<u64>,
    #[serde(default)]
    pub closed_at: Option<String>,
    #[serde(default)]
    pub history: Vec<ReportChange>,
}

impl ReportGithub {
    /// The `owner/repo` and number to ask GitHub under: where GitHub last placed the issue, else
    /// where it was reported.
    pub fn ask<'a>(&'a self, report: &'a NewIssue) -> (&'a str, u64) {
        match (&self.repo, self.number) {
            (Some(repo), Some(number)) => (repo, number),
            _ => (&report.repo, report.number),
        }
    }

    /// Whether the issue is open again after a verified close.
    pub fn reopened(&self) -> bool {
        self.state == ReportState::Open && self.history.iter().any(|c| c.state == ReportState::Closed)
    }

    /// When the newest read inspan kept was sent: the last verified one or the newest failed one.
    pub fn last_read(&self) -> Option<Timestamp> {
        let failed = self.stale.as_ref().map(|s| s.last.as_str());
        [self.checked_at.as_deref(), failed].into_iter().flatten().filter_map(parse_ts).max()
    }

    /// Whether a read is due at `now`: at once for a report never read, and otherwise once
    /// [`REREAD`], or [`REREAD_CLOSED`] for a closed report, has passed since the last one.
    pub fn due(&self, now: Timestamp) -> bool {
        let every = if self.state == ReportState::Closed { REREAD_CLOSED } else { REREAD };
        self.last_read().is_none_or(|last| last.checked_add(every).is_ok_and(|next| next <= now))
    }

    /// Whether a launched report whose ticket finished is due a read at `now`: every
    /// [`REREAD_CLOSED`], until GitHub has shown its issue closed for [`LAUNCHED_WATCH`].
    pub fn launched_due(&self, now: Timestamp) -> bool {
        let closed_since = match self.state {
            ReportState::Closed => {
                let seen = self.history.iter().rev().find(|c| c.state == ReportState::Closed).map(|c| &c.seen_at);
                self.closed_at.as_ref().or(seen).and_then(|at| parse_ts(at))
            }
            _ => None,
        };
        let watched = closed_since.is_none_or(|at| at.checked_add(LAUNCHED_WATCH).is_ok_and(|end| end > now));
        watched && self.last_read().is_none_or(|last| last.checked_add(REREAD_CLOSED).is_ok_and(|next| next <= now))
    }
}

/// One issue to read on GitHub: the `owner/repo` and number to ask under, and the node id a read
/// verified, which the read asks by instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueAsk {
    pub repo: String,
    pub number: u64,
    pub node: Option<String>,
}

impl IssueAsk {
    pub(crate) fn of(report: &NewIssue) -> Option<IssueAsk> {
        let (repo, number) = report.github.ask(report);
        let (owner, name) = repo.split_once('/')?;
        let named = crate::github_app::is_owner(owner) && crate::github_app::is_repo_name(name);
        let fits = (1..=i32::MAX as u64).contains(&number);
        (named && fits).then(|| IssueAsk { repo: repo.to_string(), number, node: report.github.node_id.clone() })
    }

    fn owner(&self) -> String {
        self.repo.split('/').next().unwrap_or_default().to_ascii_lowercase()
    }

    pub(crate) fn identity(&self) -> String {
        match &self.node {
            Some(node) => format!("node {node}"),
            None => format!("slug {}#{}", self.repo.to_ascii_lowercase(), self.number),
        }
    }
}

/// A pass's reads: the distinct asks to send, and for each report the ask that answers it, with
/// the `owner/repo` and number it is asked under.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadPlan {
    pub asks: Vec<IssueAsk>,
    pub reports: Vec<PlannedRead>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedRead {
    pub ask: usize,
    pub key: String,
    pub asked: String,
    pub number: u64,
}

impl ReadPlan {
    /// The reads to apply, each report given its ask's outcome and sent at `at`.
    pub fn reads(&self, outcomes: &[ReadOutcome], at: &str) -> Vec<ReportRead> {
        self.reports
            .iter()
            .map(|p| ReportRead {
                key: p.key.clone(),
                asked: p.asked.clone(),
                number: p.number,
                at: at.to_string(),
                outcome: outcomes.get(p.ask).cloned().unwrap_or(ReadOutcome::Failed),
            })
            .collect()
    }
}

/// The reports due at `now`, by the owner each is asked under in name order, each owner's longest
/// unread first. A report GitHub's query can't name, such as one numbered past GraphQL's `Int`, is
/// left out.
pub fn due_by_owner(reports: &[(String, NewIssue)], now: Timestamp) -> Vec<(String, Vec<Due<'_>>)> {
    let mut owners: BTreeMap<String, Vec<Due>> = BTreeMap::new();
    for (key, report) in reports.iter().filter(|(_, r)| r.github.due(now)) {
        if let Some(ask) = IssueAsk::of(report) {
            owners.entry(ask.owner()).or_default().push(Due { key, report, ask });
        }
    }
    for reports in owners.values_mut() {
        reports.sort_by_cached_key(|d| (d.report.github.last_read().or_else(|| parse_ts(&d.report.at)), d.key));
    }
    owners.into_iter().collect()
}

/// A report due for a read, under the key it is stored by, with what to ask.
#[derive(Clone, Debug)]
pub struct Due<'a> {
    pub key: &'a str,
    pub report: &'a NewIssue,
    pub ask: IssueAsk,
}

/// The owner to read this pass: the first in name order after `last`, the owner read last, and the
/// first of all after the last owner or before any read, so each owner with reports due gets a turn.
pub fn next_owner<'d, 'a>(due: &'d [(String, Vec<Due<'a>>)], last: Option<&str>) -> Option<&'d (String, Vec<Due<'a>>)> {
    due.iter().find(|(owner, _)| last.is_some_and(|l| owner.as_str() > l)).or_else(|| due.first())
}

/// One owner's reads for a pass. Reports that share a verified node id, or the place they are
/// asked at, share one ask, and the plan holds at most [`ASKS_PER_PASS`] asks in at most
/// [`REPOS_PER_PASS`] repositories, the longest waiting first.
pub fn plan(reports: &[Due]) -> ReadPlan {
    let mut plan = ReadPlan::default();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut repos: HashSet<String> = HashSet::new();
    for d in reports {
        let at = match seen.get(&d.ask.identity()) {
            Some(at) => *at,
            None if plan.asks.len() == ASKS_PER_PASS => continue,
            None if repos.len() == REPOS_PER_PASS && !repos.contains(&d.ask.repo.to_ascii_lowercase()) => continue,
            None => {
                repos.insert(d.ask.repo.to_ascii_lowercase());
                plan.asks.push(d.ask.clone());
                seen.insert(d.ask.identity(), plan.asks.len() - 1);
                plan.asks.len() - 1
            }
        };
        let (asked, number) = d.report.github.ask(d.report);
        plan.reports.push(PlannedRead { ask: at, key: d.key.to_string(), asked: asked.to_string(), number });
    }
    plan
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueFacts {
    pub node_id: String,
    pub repo_id: String,
    pub repo: String,
    pub number: u64,
    pub closed: bool,
    pub closed_at: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadOutcome {
    Found(IssueFacts),
    NotFound,
    Failed,
}

/// One read of a reported issue, for the reports stored under `key`. `asked` and `number` are
/// the `owner/repo` and number the read named, and `at` when it was sent. The read applies only to
/// a report filed in an earlier second than it was sent, whose [`ReportGithub::ask`] gives that
/// `owner/repo` and number or whose verified node id the read returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportRead {
    pub key: String,
    pub asked: String,
    pub number: u64,
    pub at: String,
    pub outcome: ReadOutcome,
}

fn named(report: &NewIssue, asked: &str) -> bool {
    asked.eq_ignore_ascii_case(&report.repo)
}

pub(crate) fn filed_just_before(created_at: &str, reported_at: &str) -> bool {
    filed_with_skew(created_at, reported_at, SignedDuration::ZERO)
}

fn filed_with_skew(created_at: &str, reported_at: &str, skew: SignedDuration) -> bool {
    let (Some(created), Some(reported)) = (parse_ts(created_at), parse_ts(reported_at)) else { return false };
    match (reported.checked_sub(FILED_BEFORE), reported.checked_add(skew)) {
        (Ok(earliest), Ok(latest)) => earliest <= created && created <= latest,
        _ => false,
    }
}

/// Whether `facts` describe the reported issue. A verified node id decides alone. Without one, the
/// read must name the report's own repository, give its number, and describe an issue GitHub
/// created in the hour before the report, so another owner's repository, a repository renamed into
/// the slug and an issue filed at a reused slug all read as another issue.
pub fn same_issue(report: &NewIssue, asked: &str, facts: &IssueFacts) -> bool {
    match &report.github.node_id {
        Some(id) => *id == facts.node_id,
        None => {
            named(report, asked)
                && facts.number == report.number
                && filed_with_skew(&facts.created_at, &report.at, CLOCK_SKEW)
        }
    }
}

fn older(at: &str, than: Option<&str>) -> bool {
    match (parse_ts(at), than.and_then(parse_ts)) {
        (Some(a), Some(b)) => a < b,
        (None, _) => true,
        (Some(_), None) => false,
    }
}

fn newer(at: &str, than: Option<&str>) -> bool {
    match (parse_ts(at), than.and_then(parse_ts)) {
        (Some(a), Some(b)) => a > b,
        (Some(_), None) => true,
        (None, _) => false,
    }
}

fn mark_stale(g: &mut ReportGithub, reason: StaleReason, at: &str) {
    let at = at.to_string();
    g.stale = Some(match g.stale.take() {
        None => ReportStale { since: at.clone(), last: at, reason },
        Some(s) => {
            let since = if older(&at, Some(&s.since)) { at.clone() } else { s.since };
            if older(&at, Some(&s.last)) {
                ReportStale { since, last: s.last, reason: s.reason }
            } else if newer(&at, Some(&s.last)) {
                ReportStale { since, last: at, reason }
            } else {
                ReportStale { since, last: s.last, reason: reason.max(s.reason) }
            }
        }
    });
}

fn after_verified(stale: ReportStale, at: &str) -> Option<ReportStale> {
    if newer(&stale.since, Some(at)) {
        Some(stale)
    } else {
        newer(&stale.last, Some(at)).then(|| ReportStale { since: stale.last.clone(), ..stale })
    }
}

/// The report's GitHub record after `read`, or `None` when the read changes nothing. A read sent
/// no later than the last verified one is ignored, since reads sent in the same second can't be
/// ordered. A failed read, an issue GitHub cannot find and an answer that names another issue keep
/// the last known state and mark it stale; only a verified read moves the state, so nothing but
/// GitHub's own answer about this issue proves it closed.
pub fn apply(report: &NewIssue, read: &ReportRead) -> Option<ReportGithub> {
    apply_with_conflict(report, read, false)
}

pub(crate) fn apply_with_conflict(report: &NewIssue, read: &ReportRead, contested: bool) -> Option<ReportGithub> {
    let (repo, number) = report.github.ask(report);
    let asked_here = read.asked.eq_ignore_ascii_case(repo) && read.number == number;
    let its_node = matches!(&read.outcome, ReadOutcome::Found(f) if report.github.node_id.as_ref() == Some(&f.node_id));
    if !(asked_here || its_node) || !newer(&read.at, Some(&report.at)) {
        return None;
    }
    let mut g = report.github.clone();
    if !newer(&read.at, g.checked_at.as_deref()) {
        return None;
    }
    match &read.outcome {
        ReadOutcome::Found(f) if same_issue(report, &read.asked, f) && !contested => {
            let state = if f.closed { ReportState::Closed } else { ReportState::Open };
            g.node_id = Some(f.node_id.clone());
            g.repo_id = Some(f.repo_id.clone());
            g.repo = Some(f.repo.clone());
            g.number = Some(f.number);
            g.checked_at = Some(read.at.clone());
            g.stale = g.stale.and_then(|s| after_verified(s, &read.at));
            if f.closed {
                g.closed_at = f.closed_at.clone().or(g.closed_at);
            }
            if g.state != state {
                g.state = state;
                g.history.push(ReportChange { state, seen_at: read.at.clone() });
                let over = g.history.len().saturating_sub(HISTORY_CAP);
                g.history.drain(..over);
            }
        }
        ReadOutcome::Found(_) => mark_stale(&mut g, StaleReason::Identity, &read.at),
        ReadOutcome::NotFound => mark_stale(&mut g, StaleReason::NotFound, &read.at),
        ReadOutcome::Failed => mark_stale(&mut g, StaleReason::Failed, &read.at),
    }
    (g != report.github).then_some(g)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILED: &str = "2026-11-17T12:00:00Z";

    fn report(repo: &str, number: u64) -> NewIssue {
        NewIssue {
            url: format!("https://github.com/{repo}/issues/{number}"),
            repo: repo.into(),
            number,
            label: format!("{}#{number}", repo.rsplit('/').next().unwrap()),
            title: None,
            note: None,
            thread: "th-a".into(),
            thread_link: None,
            thread_title: None,
            at: FILED.into(),
            dismissed_at: None,
            restored_at: None,
            github: ReportGithub::default(),
        }
    }

    fn facts(node: &str, repo: &str, number: u64, closed: bool) -> IssueFacts {
        IssueFacts {
            node_id: node.into(),
            repo_id: format!("R_{repo}"),
            repo: repo.into(),
            number,
            closed,
            closed_at: closed.then(|| "2026-11-17T12:30:00Z".to_string()),
            created_at: "2026-11-17T11:59:00Z".into(),
        }
    }

    fn read(asked: &str, at: &str, outcome: ReadOutcome) -> ReportRead {
        read_at(asked, 4, at, outcome)
    }

    fn read_at(asked: &str, number: u64, at: &str, outcome: ReadOutcome) -> ReportRead {
        ReportRead { key: String::new(), asked: asked.into(), number, at: at.into(), outcome }
    }

    fn found(asked: &str, at: &str, f: IssueFacts) -> ReportRead {
        read(asked, at, ReadOutcome::Found(f))
    }

    fn applied(r: &mut NewIssue, rd: &ReportRead) -> bool {
        match apply(r, rd) {
            Some(g) => {
                r.github = g;
                true
            }
            None => false,
        }
    }

    #[test]
    fn a_launched_report_is_read_every_six_hours_until_its_issue_has_been_closed_a_month() {
        let mut r = report("acme/widgets", 4);
        assert!(r.github.launched_due(ts(FILED)), "never read");
        assert!(applied(
            &mut r,
            &found("acme/widgets", "2026-11-17T13:00:00Z", facts("I_4", "acme/widgets", 4, false))
        ));
        assert!(!r.github.launched_due(ts("2026-11-17T18:59:00Z")), "an open one waits six hours too");
        assert!(r.github.launched_due(ts("2026-11-17T19:00:00Z")));
        assert!(applied(&mut r, &found("acme/widgets", "2026-11-17T19:00:00Z", facts("I_4", "acme/widgets", 4, true))));
        assert!(r.github.launched_due(ts("2026-12-17T12:29:00Z")), "closed at 12:30 a month before");
        assert!(!r.github.launched_due(ts("2026-12-17T12:30:00Z")));
        r.github.closed_at = None;
        assert!(r.github.launched_due(ts("2026-12-17T18:59:00Z")), "with no closedAt, from when the close was seen");
        assert!(!r.github.launched_due(ts("2026-12-17T19:00:00Z")));
    }

    #[test]
    fn a_verified_read_records_identity_state_and_freshness_once() {
        let mut r = report("acme/widgets", 4);
        assert_eq!(r.github.state, ReportState::Unknown);
        let rd = found("acme/widgets", "2026-11-17T13:00:00Z", facts("I_4", "acme/widgets", 4, false));
        assert!(applied(&mut r, &rd));
        assert_eq!(r.github.state, ReportState::Open);
        assert_eq!(r.github.checked_at.as_deref(), Some("2026-11-17T13:00:00Z"));
        assert_eq!(r.github.node_id.as_deref(), Some("I_4"));
        assert_eq!(r.github.repo_id.as_deref(), Some("R_acme/widgets"));
        assert_eq!(r.github.repo.as_deref(), Some("acme/widgets"));
        assert_eq!(r.github.history, [ReportChange { state: ReportState::Open, seen_at: rd.at.clone() }]);
        assert!(!applied(&mut r, &rd), "the same read again changes nothing");
    }

    #[test]
    fn a_failed_read_keeps_the_last_known_state_and_marks_it_stale() {
        let mut r = report("acme/widgets", 4);
        applied(&mut r, &found("acme/widgets", "2026-11-17T13:00:00Z", facts("I_4", "acme/widgets", 4, true)));
        let before = r.github.clone();
        for (at, outcome, reason) in [
            ("2026-11-17T13:10:00Z", ReadOutcome::Failed, StaleReason::Failed),
            ("2026-11-17T13:20:00Z", ReadOutcome::NotFound, StaleReason::NotFound),
        ] {
            assert!(applied(&mut r, &read("acme/widgets", at, outcome)));
            assert_eq!(r.github.state, ReportState::Closed);
            assert_eq!(r.github.checked_at, before.checked_at);
            let since = "2026-11-17T13:10:00Z".into();
            assert_eq!(r.github.stale, Some(ReportStale { since, last: at.into(), reason }));
        }
        assert!(!applied(&mut r, &read("acme/widgets", "2026-11-17T13:20:00Z", ReadOutcome::NotFound)));
        assert!(applied(&mut r, &found("acme/widgets", "2026-11-17T13:30:00Z", facts("I_4", "acme/widgets", 4, true))));
        assert_eq!(r.github.stale, None);
        assert_eq!(r.github.history.len(), 1);
    }

    #[test]
    fn a_failure_on_a_report_never_verified_leaves_it_unknown() {
        let mut r = report("acme/widgets", 4);
        assert!(applied(&mut r, &read("acme/widgets", "2026-11-17T13:00:00Z", ReadOutcome::Failed)));
        assert_eq!(r.github.state, ReportState::Unknown);
        assert_eq!(r.github.checked_at, None);
    }

    #[test]
    fn a_read_sent_before_the_last_verified_one_is_ignored() {
        let mut r = report("acme/widgets", 4);
        applied(&mut r, &found("acme/widgets", "2026-11-17T13:00:00Z", facts("I_4", "acme/widgets", 4, false)));
        let old = found("acme/widgets", "2026-11-17T12:50:00Z", facts("I_4", "acme/widgets", 4, true));
        assert!(!applied(&mut r, &old));
        let same_second = found("acme/widgets", "2026-11-17T13:00:00Z", facts("I_4", "acme/widgets", 4, true));
        assert!(!applied(&mut r, &same_second), "a read sent in the same second can't be ordered");
        assert!(!applied(&mut r, &read("acme/widgets", "2026-11-17T12:50:00Z", ReadOutcome::Failed)));
        assert!(!applied(&mut r, &read("acme/widgets", "not a time", ReadOutcome::Failed)));
        assert_eq!(r.github.state, ReportState::Open);
    }

    #[test]
    fn a_verified_read_older_than_a_newer_failure_keeps_it_stale() {
        let mut r = report("acme/widgets", 4);
        applied(&mut r, &read("acme/widgets", "2026-11-17T13:20:00Z", ReadOutcome::NotFound));
        applied(&mut r, &read("acme/widgets", "2026-11-17T13:00:00Z", ReadOutcome::Failed));
        let stale = |since: &str| ReportStale {
            since: since.into(),
            last: "2026-11-17T13:20:00Z".into(),
            reason: StaleReason::NotFound,
        };
        assert_eq!(r.github.stale, Some(stale("2026-11-17T13:00:00Z")), "the newest failure names the reason");
        applied(&mut r, &found("acme/widgets", "2026-11-17T13:10:00Z", facts("I_4", "acme/widgets", 4, false)));
        assert_eq!(r.github.state, ReportState::Open);
        assert_eq!(r.github.stale, Some(stale("2026-11-17T13:20:00Z")));
        applied(&mut r, &found("acme/widgets", "2026-11-17T13:30:00Z", facts("I_4", "acme/widgets", 4, false)));
        assert_eq!(r.github.stale, None);
    }

    #[test]
    fn a_later_read_under_the_old_name_still_reaches_a_renamed_issue() {
        let mut r = report("acme/old", 4);
        applied(&mut r, &found("acme/old", "2026-11-17T13:00:00Z", facts("I_4", "acme/new", 4, true)));
        assert_eq!(r.github.ask(&r), ("acme/new", 4));
        assert!(applied(&mut r, &found("acme/old", "2026-11-17T13:05:00Z", facts("I_4", "acme/new", 4, false))));
        assert!(r.github.reopened());
    }

    #[test]
    fn a_read_sent_before_the_report_was_filed_is_ignored() {
        let mut r = report("acme/widgets", 4);
        assert!(!applied(&mut r, &read("acme/widgets", "2026-11-17T11:00:00Z", ReadOutcome::Failed)));
        assert!(!applied(&mut r, &read("acme/widgets", FILED, ReadOutcome::Failed)));
        assert_eq!(r.github, ReportGithub::default());
    }

    #[test]
    fn a_late_verified_read_keeps_the_first_failure_sent_after_it() {
        let mut r = report("acme/widgets", 4);
        applied(&mut r, &read("acme/widgets", "2026-11-17T13:10:00Z", ReadOutcome::Failed));
        applied(&mut r, &read("acme/widgets", "2026-11-17T13:20:00Z", ReadOutcome::Failed));
        applied(&mut r, &found("acme/widgets", "2026-11-17T13:05:00Z", facts("I_4", "acme/widgets", 4, false)));
        assert_eq!(r.github.stale.as_ref().map(|s| s.since.as_str()), Some("2026-11-17T13:10:00Z"));
    }

    #[test]
    fn failed_reads_sent_in_the_same_second_settle_on_one_reason() {
        let mut r = report("acme/widgets", 4);
        let at = "2026-11-17T13:10:00Z";
        applied(&mut r, &read("acme/widgets", at, ReadOutcome::NotFound));
        applied(&mut r, &read("acme/widgets", at, ReadOutcome::Failed));
        let settled = r.github.clone();
        assert_eq!(settled.stale.as_ref().map(|s| s.reason), Some(StaleReason::NotFound));
        for outcome in [ReadOutcome::NotFound, ReadOutcome::Failed] {
            assert!(!applied(&mut r, &read("acme/widgets", at, outcome)), "a replay changes nothing");
        }
        assert_eq!(r.github, settled);
    }

    #[test]
    fn close_and_reopen_stay_in_the_history() {
        let mut r = report("acme/widgets", 4);
        let f = |closed| facts("I_4", "acme/widgets", 4, closed);
        applied(&mut r, &found("acme/widgets", "2026-11-17T13:00:00Z", f(false)));
        applied(&mut r, &found("acme/widgets", "2026-11-17T14:00:00Z", f(true)));
        assert!(!r.github.reopened());
        assert_eq!(r.github.closed_at.as_deref(), Some("2026-11-17T12:30:00Z"));
        applied(&mut r, &found("acme/widgets", "2026-11-17T15:00:00Z", f(false)));
        assert!(r.github.reopened());
        assert_eq!(r.github.closed_at.as_deref(), Some("2026-11-17T12:30:00Z"), "the last close is kept");
        let states: Vec<ReportState> = r.github.history.iter().map(|c| c.state).collect();
        assert_eq!(states, [ReportState::Open, ReportState::Closed, ReportState::Open]);
        for h in 0..24 {
            applied(&mut r, &found("acme/widgets", &format!("2026-11-18T{h:02}:00:00Z"), f(h % 2 == 0)));
        }
        assert_eq!(r.github.history.len(), HISTORY_CAP);
    }

    #[test]
    fn the_same_short_name_under_another_owner_is_another_issue() {
        let mut r = report("acme/widgets", 4);
        let other = found("other/widgets", "2026-11-17T13:00:00Z", facts("I_other4", "other/widgets", 4, true));
        assert!(!applied(&mut r, &other), "a read of other/widgets#4 says nothing about acme/widgets#4");
        assert_eq!(r.github, ReportGithub::default());
    }

    #[test]
    fn a_renamed_repository_is_followed_through_githubs_redirect() {
        let mut r = report("acme/old", 4);
        let redirected = found("acme/old", "2026-11-17T13:00:00Z", facts("I_4", "acme/new", 4, false));
        assert!(applied(&mut r, &redirected));
        assert_eq!(r.github.repo.as_deref(), Some("acme/new"));
        assert_eq!(r.github.ask(&r), ("acme/new", 4));
        let renamed = found("acme/new", "2026-11-17T14:00:00Z", facts("I_4", "acme/new", 4, true));
        assert!(applied(&mut r, &renamed));
        assert_eq!(r.github.state, ReportState::Closed);
    }

    #[test]
    fn a_name_the_report_never_had_cannot_verify_a_legacy_report() {
        let mut r = report("acme/old", 4);
        let unaliased = found("acme/new", "2026-11-17T13:00:00Z", facts("I_4", "acme/new", 4, true));
        assert!(!applied(&mut r, &unaliased));
        assert_eq!(r.github, ReportGithub::default());
    }

    #[test]
    fn a_reused_slug_names_another_issue() {
        let mut verified = report("acme/widgets", 4);
        applied(&mut verified, &found("acme/widgets", "2026-11-17T13:00:00Z", facts("I_4", "acme/widgets", 4, false)));
        let reused = found("acme/widgets", "2026-11-17T14:00:00Z", facts("I_new4", "acme/widgets", 4, true));
        assert!(applied(&mut verified, &reused));
        assert_eq!(verified.github.state, ReportState::Open, "the last known state stays");
        assert_eq!(verified.github.node_id.as_deref(), Some("I_4"));
        assert_eq!(verified.github.stale.as_ref().map(|s| s.reason), Some(StaleReason::Identity));

        let mut legacy = report("acme/widgets", 4);
        let mut other = facts("I_new4", "acme/widgets", 4, true);
        for (created, at, why) in [
            ("2026-11-17T12:02:00Z", "2026-11-17T14:00:00Z", "an issue created after the report is not it"),
            (
                "2026-11-17T10:59:00Z",
                "2026-11-17T14:10:00Z",
                "an issue from a repository renamed into the slug is not it",
            ),
        ] {
            other.created_at = created.into();
            assert!(applied(&mut legacy, &found("acme/widgets", at, other.clone())));
            assert_eq!(legacy.github.state, ReportState::Unknown, "{why}");
            assert_eq!(legacy.github.node_id, None, "{why}");
        }
        let mut reported = facts("I_4", "acme/widgets", 4, true);
        reported.created_at = "2026-11-17T12:00:40Z".into();
        assert!(applied(&mut legacy, &found("acme/widgets", "2026-11-17T14:20:00Z", reported)));
        assert_eq!(legacy.github.state, ReportState::Closed, "a clock seconds behind GitHub's still verifies");
        assert_eq!(legacy.github.node_id.as_deref(), Some("I_4"));
    }

    #[test]
    fn a_verified_node_id_decides_alone() {
        let mut r = report("acme/widgets", 4);
        applied(&mut r, &found("acme/widgets", "2026-11-17T13:00:00Z", facts("I_4", "acme/widgets", 4, false)));
        let moved = found("acme/widgets", "2026-11-17T14:00:00Z", facts("I_4", "acme/gadgets", 17, true));
        assert!(applied(&mut r, &moved), "GitHub follows a transfer from the old slug");
        assert_eq!(r.github.state, ReportState::Closed);
        assert_eq!(r.github.ask(&r), ("acme/gadgets", 17));
        let old_slug = found("acme/widgets", "2026-11-17T15:00:00Z", facts("I_5", "acme/widgets", 4, false));
        assert!(!applied(&mut r, &old_slug), "a read of the old slug is not about this report any more");
        let other = ReadOutcome::Found(facts("I_5", "acme/gadgets", 17, false));
        assert!(applied(&mut r, &read_at("acme/gadgets", 17, "2026-11-17T15:10:00Z", other)));
        assert_eq!(r.github.state, ReportState::Closed);
        assert_eq!(r.github.stale.as_ref().map(|s| s.reason), Some(StaleReason::Identity));
    }

    fn ts(at: &str) -> Timestamp {
        parse_ts(at).unwrap()
    }

    fn keyed(repo: &str, number: u64) -> (String, NewIssue) {
        (format!("{repo}#{number}").to_ascii_lowercase(), report(repo, number))
    }

    fn first_plan(due: &[(String, Vec<Due>)]) -> ReadPlan {
        plan(&next_owner(due, None).unwrap().1)
    }

    fn asked(plan: &ReadPlan) -> Vec<String> {
        plan.asks.iter().map(|a| format!("{}#{}", a.repo, a.number)).collect()
    }

    #[test]
    fn a_report_is_read_at_once_then_every_half_hour_and_a_closed_one_every_six_hours() {
        let mut r = report("acme/widgets", 4);
        assert!(r.github.due(ts(FILED)), "a report never read is due at once");
        applied(&mut r, &found("acme/widgets", "2026-11-17T13:00:00Z", facts("I_4", "acme/widgets", 4, false)));
        assert!(!r.github.due(ts("2026-11-17T13:29:59Z")));
        assert!(r.github.due(ts("2026-11-17T13:30:00Z")));
        applied(&mut r, &read("acme/widgets", "2026-11-17T13:30:00Z", ReadOutcome::Failed));
        assert_eq!(r.github.last_read(), Some(ts("2026-11-17T13:30:00Z")), "a failed read counts as a read");
        assert!(!r.github.due(ts("2026-11-17T13:45:00Z")));
        applied(&mut r, &found("acme/widgets", "2026-11-17T14:00:00Z", facts("I_4", "acme/widgets", 4, true)));
        assert!(!r.github.due(ts("2026-11-17T19:59:00Z")), "a closed report waits six hours");
        assert!(r.github.due(ts("2026-11-17T20:00:00Z")), "and is read again, so a reopen shows");
    }

    #[test]
    fn a_pass_reads_one_owner_and_every_owner_gets_a_turn() {
        let reports =
            [keyed("acme/widgets", 1), keyed("other/widgets", 2), keyed("Acme/gadgets", 3), keyed("zeta/w", 4)];
        let due = due_by_owner(&reports, ts(FILED));
        let owner = |last: Option<&str>| next_owner(&due, last).map(|(o, _)| o.as_str());
        assert_eq!(asked(&first_plan(&due)), ["Acme/gadgets#3", "acme/widgets#1"], "owners match ignoring case");
        assert_eq!(
            [owner(None), owner(Some("acme")), owner(Some("other")), owner(Some("zeta"))],
            [Some("acme"), Some("other"), Some("zeta"), Some("acme")]
        );
        assert_eq!(owner(Some("beta")), Some("other"), "the next owner after one with nothing due any more");
        assert!(next_owner(&due_by_owner(&[], ts(FILED)), None).is_none());
    }

    #[test]
    fn an_owner_with_more_due_than_one_query_holds_reads_the_longest_unread_first() {
        let mut reports: Vec<(String, NewIssue)> =
            (1..=ASKS_PER_PASS as u64 + 1).map(|n| keyed("acme/widgets", n)).collect();
        let last = "2026-11-17T13:00:00Z";
        let first = reports[0].1.clone();
        applied(&mut reports[0].1, &read_at("acme/widgets", 1, last, ReadOutcome::Failed));
        assert_ne!(reports[0].1, first);
        let now = ts("2026-11-17T13:30:00Z");
        let p = first_plan(&due_by_owner(&reports, now));
        assert_eq!(p.asks.len(), ASKS_PER_PASS);
        assert!(!p.reports.iter().any(|r| r.number == 1), "the report read last waits for the next turn");
        for (_, r) in reports.iter_mut().filter(|(_, r)| p.asks.iter().any(|a| a.number == r.number)) {
            let number = r.number;
            applied(r, &read_at("acme/widgets", number, "2026-11-17T13:30:00Z", ReadOutcome::Failed));
        }
        assert_eq!(asked(&first_plan(&due_by_owner(&reports, now))), ["acme/widgets#1"]);
    }

    #[test]
    fn newer_reports_never_starve_one_that_has_waited_longer() {
        let mut reports: Vec<(String, NewIssue)> = (1..=ASKS_PER_PASS as u64)
            .map(|n| keyed("acme/widgets", n))
            .map(|(k, mut r)| {
                r.at = "2026-11-17T12:30:00Z".into();
                (k, r)
            })
            .collect();
        reports.push(keyed("acme/zebra", 1));
        let mut reread = keyed("acme/zebra", 2);
        applied(&mut reread.1, &read_at("acme/zebra", 2, "2026-11-17T12:10:00Z", ReadOutcome::Failed));
        reports.push(reread);
        let p = first_plan(&due_by_owner(&reports, ts("2026-11-17T13:00:00Z")));
        assert_eq!(asked(&p)[..2], ["acme/zebra#1", "acme/zebra#2"], "filed, then read, before the others came");
        assert_eq!(p.asks.len(), ASKS_PER_PASS);
    }

    #[test]
    fn a_query_names_few_enough_repositories_and_fills_up_within_them() {
        let mut reports: Vec<(String, NewIssue)> =
            (0..REPOS_PER_PASS + 10).map(|n| keyed(&format!("acme/r{n:02}"), 1)).collect();
        let mut later = keyed("acme/r00", 2);
        later.1.at = "2026-11-17T12:30:00Z".into();
        reports.push(later);
        let p = first_plan(&due_by_owner(&reports, ts("2026-11-17T13:00:00Z")));
        let repos: HashSet<_> = p.asks.iter().map(|a| a.repo.clone()).collect();
        assert_eq!(repos.len(), REPOS_PER_PASS);
        assert!(asked(&p).contains(&"acme/r00#2".to_string()), "a named repository still takes more asks");
        assert!(!asked(&p).contains(&format!("acme/r{REPOS_PER_PASS}#1")), "the next repository waits its turn");
    }

    #[test]
    fn reports_of_one_verified_node_or_one_place_share_an_ask() {
        let mut old = keyed("acme/old", 4);
        applied(&mut old.1, &found("acme/old", "2026-11-17T13:00:00Z", facts("I_4", "acme/new", 4, false)));
        let mut new = keyed("acme/new", 4);
        applied(
            &mut new.1,
            &read_at("acme/new", 4, "2026-11-17T13:00:00Z", ReadOutcome::Found(facts("I_4", "acme/new", 4, false))),
        );
        let unverified = keyed("acme/new", 5);
        let mut again = unverified.clone();
        again.0 = "acme/new#5 n9".into();
        let reports = [old, new, unverified, again];
        let p = first_plan(&due_by_owner(&reports, ts("2026-11-17T14:00:00Z")));
        assert_eq!(p.asks.len(), 2, "{p:?}");
        assert_eq!(p.asks.iter().filter(|a| a.node.as_deref() == Some("I_4")).count(), 1);
        let by_key = |k: &str| p.reports.iter().find(|r| r.key == k).unwrap();
        assert_eq!(by_key("acme/old#4").ask, by_key("acme/new#4").ask);
        assert_eq!((by_key("acme/old#4").asked.as_str(), by_key("acme/old#4").number), ("acme/new", 4));
        assert_eq!(by_key("acme/new#5").ask, by_key("acme/new#5 n9").ask);
        let reads = p.reads(&[ReadOutcome::NotFound], "2026-11-17T14:00:00Z");
        assert_eq!(reads.len(), 4);
        assert!(reads.iter().all(|r| r.at == "2026-11-17T14:00:00Z"));
        let missing = reads.iter().filter(|r| r.outcome == ReadOutcome::Failed).count();
        assert_eq!(missing, 2, "an ask with no outcome reads as failed");
    }

    #[test]
    fn a_report_graphql_cannot_name_is_never_asked() {
        let reports = [keyed("acme/widgets", 0), keyed("acme/widgets", 1 << 31), keyed("acme/wid gets", 4)];
        assert!(due_by_owner(&reports, ts(FILED)).is_empty());
    }

    #[test]
    fn a_legacy_record_reads_unknown() {
        let legacy = r#"{"url":"https://github.com/acme/widgets/issues/4","repo":"acme/widgets","number":4,
            "label":"widgets#4","title":null,"note":null,"thread":"th-a","threadLink":null,"threadTitle":null,
            "at":"2026-11-17T12:00:00Z","dismissedAt":null}"#;
        let r: NewIssue = serde_json::from_str(legacy).unwrap();
        assert_eq!(r.github, ReportGithub::default());
        assert_eq!(r.github.state, ReportState::Unknown);
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["github"]["state"], "unknown");
        assert_eq!(v["github"]["checkedAt"], serde_json::Value::Null);
    }
}
