use jiff::SignedDuration;
use serde::{Deserialize, Serialize};

use crate::clock::parse_ts;
use crate::store::NewIssue;

pub const HISTORY_CAP: usize = 16;

/// How far a reporting machine's clock may run behind GitHub's: an issue GitHub says was created
/// up to this long after its report still counts as the reported issue.
pub const CLOCK_SKEW: SignedDuration = SignedDuration::from_mins(5);

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ReportState {
    Open,
    Closed,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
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
    pub closed_at: Option<String>,
    #[serde(default)]
    pub history: Vec<ReportChange>,
}

impl ReportGithub {
    /// The `owner/repo` to ask GitHub under: where GitHub last placed the issue, else where it was
    /// reported.
    pub fn ask_repo<'a>(&'a self, report: &'a NewIssue) -> &'a str {
        self.repo.as_deref().unwrap_or(&report.repo)
    }

    /// Whether the issue is open again after a verified close.
    pub fn reopened(&self) -> bool {
        self.state == ReportState::Open && self.history.iter().any(|c| c.state == ReportState::Closed)
    }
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

/// One read of a reported issue, for the report stored under `key`. `asked` is the `owner/repo`
/// the read named, and `at` when it was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportRead {
    pub key: String,
    pub asked: String,
    pub at: String,
    pub outcome: ReadOutcome,
}

fn named(report: &NewIssue, asked: &str) -> bool {
    asked.eq_ignore_ascii_case(&report.repo)
        || report.github.repo.as_deref().is_some_and(|r| r.eq_ignore_ascii_case(asked))
}

fn filed_by(created_at: &str, reported_at: &str) -> bool {
    match (parse_ts(created_at), parse_ts(reported_at).and_then(|t| t.checked_add(CLOCK_SKEW).ok())) {
        (Some(created), Some(latest)) => created <= latest,
        _ => false,
    }
}

/// Whether `facts` describe the reported issue. A verified node id decides alone. Without one, the
/// read must name the report's repository or the one GitHub last placed it in, give the same
/// number, and describe an issue created before it was reported, so a slug reused since names
/// another issue.
pub fn same_issue(report: &NewIssue, asked: &str, facts: &IssueFacts) -> bool {
    match &report.github.node_id {
        Some(id) => *id == facts.node_id,
        None => named(report, asked) && facts.number == report.number && filed_by(&facts.created_at, &report.at),
    }
}

fn older(at: &str, than: Option<&str>) -> bool {
    match (parse_ts(at), than.and_then(parse_ts)) {
        (Some(a), Some(b)) => a < b,
        (None, _) => true,
        (Some(_), None) => false,
    }
}

fn mark_stale(g: &mut ReportGithub, reason: StaleReason, at: &str) {
    g.stale = Some(match g.stale.take() {
        Some(s) if older(at, Some(&s.since)) => ReportStale { since: at.to_string(), reason: s.reason },
        Some(s) => ReportStale { since: s.since, reason },
        None => ReportStale { since: at.to_string(), reason },
    });
}

/// The report's GitHub record after `read`, or `None` when the read changes nothing. A read sent
/// before the last verified one is ignored. A failed read, an issue GitHub cannot find and an
/// answer that names another issue keep the last known state and mark it stale; only a verified
/// read moves the state, so nothing but GitHub's own answer about this issue proves it closed.
pub fn apply(report: &NewIssue, read: &ReportRead) -> Option<ReportGithub> {
    let mut g = report.github.clone();
    if older(&read.at, g.checked_at.as_deref()) {
        return None;
    }
    match &read.outcome {
        ReadOutcome::Found(f) if same_issue(report, &read.asked, f) => {
            let state = if f.closed { ReportState::Closed } else { ReportState::Open };
            g.node_id = Some(f.node_id.clone());
            g.repo_id = Some(f.repo_id.clone());
            g.repo = Some(f.repo.clone());
            g.checked_at = Some(read.at.clone());
            g.stale = g.stale.filter(|s| older(&read.at, Some(&s.since)));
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
        ReportRead { key: String::new(), asked: asked.into(), at: at.into(), outcome }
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
            assert_eq!(r.github.stale, Some(ReportStale { since: "2026-11-17T13:10:00Z".into(), reason }));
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
        assert!(!applied(&mut r, &read("acme/widgets", "2026-11-17T12:50:00Z", ReadOutcome::Failed)));
        assert!(!applied(&mut r, &read("acme/widgets", "not a time", ReadOutcome::Failed)));
        assert_eq!(r.github.state, ReportState::Open);
    }

    #[test]
    fn a_verified_read_older_than_a_newer_failure_keeps_it_stale() {
        let mut r = report("acme/widgets", 4);
        applied(&mut r, &read("acme/widgets", "2026-11-17T13:10:00Z", ReadOutcome::Failed));
        applied(&mut r, &found("acme/widgets", "2026-11-17T13:00:00Z", facts("I_4", "acme/widgets", 4, false)));
        assert_eq!(r.github.state, ReportState::Open);
        assert_eq!(r.github.stale.as_ref().map(|s| s.since.as_str()), Some("2026-11-17T13:10:00Z"));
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
        assert!(applied(&mut r, &other));
        assert_eq!(r.github.state, ReportState::Unknown);
        assert_eq!(r.github.node_id, None);
        assert_eq!(r.github.stale.as_ref().map(|s| s.reason), Some(StaleReason::Identity));
    }

    #[test]
    fn a_renamed_repository_is_followed_through_githubs_redirect() {
        let mut r = report("acme/old", 4);
        let redirected = found("acme/old", "2026-11-17T13:00:00Z", facts("I_4", "acme/new", 4, false));
        assert!(applied(&mut r, &redirected));
        assert_eq!(r.github.repo.as_deref(), Some("acme/new"));
        assert_eq!(r.github.ask_repo(&r), "acme/new");
        let renamed = found("acme/new", "2026-11-17T14:00:00Z", facts("I_4", "acme/new", 4, true));
        assert!(applied(&mut r, &renamed));
        assert_eq!(r.github.state, ReportState::Closed);
    }

    #[test]
    fn a_name_the_report_never_had_cannot_verify_a_legacy_report() {
        let mut r = report("acme/old", 4);
        let unaliased = found("acme/new", "2026-11-17T13:00:00Z", facts("I_4", "acme/new", 4, true));
        assert!(applied(&mut r, &unaliased));
        assert_eq!(r.github.state, ReportState::Unknown);
        assert_eq!(r.github.stale.as_ref().map(|s| s.reason), Some(StaleReason::Identity));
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
        let mut later = facts("I_new4", "acme/widgets", 4, true);
        later.created_at = "2026-11-17T12:06:00Z".into();
        assert!(applied(&mut legacy, &found("acme/widgets", "2026-11-17T14:00:00Z", later.clone())));
        assert_eq!(legacy.github.state, ReportState::Unknown, "an issue created after the report is not it");
        later.created_at = "2026-11-17T12:04:00Z".into();
        assert!(applied(&mut legacy, &found("acme/widgets", "2026-11-17T14:10:00Z", later)));
        assert_eq!(legacy.github.state, ReportState::Closed, "a clock a few minutes behind GitHub's still verifies");
    }

    #[test]
    fn a_verified_node_id_decides_alone() {
        let mut r = report("acme/widgets", 4);
        applied(&mut r, &found("acme/widgets", "2026-11-17T13:00:00Z", facts("I_4", "acme/widgets", 4, false)));
        let moved = found("acme/gadgets", "2026-11-17T14:00:00Z", facts("I_4", "acme/gadgets", 17, true));
        assert!(applied(&mut r, &moved));
        assert_eq!(r.github.state, ReportState::Closed);
        assert_eq!(r.github.repo.as_deref(), Some("acme/gadgets"));
        let other_number = found("acme/widgets", "2026-11-17T15:00:00Z", facts("I_5", "acme/widgets", 4, false));
        assert!(applied(&mut r, &other_number));
        assert_eq!(r.github.state, ReportState::Closed);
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
