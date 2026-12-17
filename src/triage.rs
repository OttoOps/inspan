use serde::Serialize;

use crate::report_state::{ReportState, StaleReason};
use crate::store::NewIssue;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Disposition {
    Triage,
    Routed,
    Closed,
    Dismissed,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum TriageReason {
    Unchecked,
    Open,
    Reopened,
    CoverageEnded,
    Unverified,
    Pr,
    Worker,
    Ticket,
    Card,
    Run,
    Queued,
    Closed,
    Dismissed,
}

/// The kinds of route, best first: the first one a report has is the one it shows.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum RouteKind {
    Pr,
    Worker,
    Ticket,
    Card,
    Run,
    Queue,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TriageRoute {
    pub kind: RouteKind,
    pub label: String,
    pub url: Option<String>,
    pub thread: Option<String>,
    pub link: Option<String>,
    pub id: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Triage {
    pub disposition: Disposition,
    pub reason: TriageReason,
    pub why: String,
    pub route: Option<TriageRoute>,
}

#[derive(Clone, Debug)]
pub struct Lead {
    pub route: TriageRoute,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    Merged(u64),
    Closed(u64),
    Gone(u64),
    Worker(String),
    Ticket(String),
}

impl Ended {
    fn words(&self) -> String {
        match self {
            Ended::Merged(n) => format!("PR #{n} merged"),
            Ended::Closed(n) => format!("PR #{n} closed unmerged"),
            Ended::Gone(n) => format!("PR #{n} is no longer tracked as open"),
            Ended::Worker(label) => format!("worker {label} finished with no pull request"),
            Ended::Ticket(label) => format!("ticket {label} finished"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Evidence {
    pub leads: Vec<Lead>,
    pub ended: Vec<Ended>,
}

const NOBODY: &str = "nothing on the board covers it";

/// One report's disposition. A dismissal stands first, then a close GitHub confirmed, then any
/// route to the work, and only then does the report wait in triage, with the reason it does.
pub fn decide(report: &NewIssue, ev: &Evidence) -> Triage {
    let gh = &report.github;
    let doubt = gh.stale.as_ref().map(|s| s.reason);
    if report.dismissed_at.is_some() {
        return plain(Disposition::Dismissed, TriageReason::Dismissed, "Dismissed by hand; Restore puts it back.");
    }
    if gh.state == ReportState::Closed {
        let why = match doubt {
            Some(r) => format!("Closed on GitHub at the last check; {} since.", stale_words(r)),
            None => "Closed on GitHub.".to_string(),
        };
        return plain(Disposition::Closed, TriageReason::Closed, &why);
    }
    if let Some(lead) = ev.leads.iter().min_by_key(|l| l.route.kind) {
        let reason = match lead.route.kind {
            RouteKind::Pr => TriageReason::Pr,
            RouteKind::Worker => TriageReason::Worker,
            RouteKind::Ticket => TriageReason::Ticket,
            RouteKind::Card => TriageReason::Card,
            RouteKind::Run => TriageReason::Run,
            RouteKind::Queue => TriageReason::Queued,
        };
        return Triage {
            disposition: Disposition::Routed,
            reason,
            why: lead.why.clone(),
            route: Some(lead.route.clone()),
        };
    }
    let since = match doubt {
        Some(r) => format!(" at the last check; {} since", stale_words(r)),
        None => String::new(),
    };
    let (reason, why) = if gh.reopened() {
        (TriageReason::Reopened, format!("Reopened on GitHub after a close{since}, and {NOBODY}."))
    } else if let Some(first) = ev.ended.iter().find(|e| matches!(e, Ended::Merged(_))).or(ev.ended.first()) {
        let more = match ev.ended.len() {
            1 => String::new(),
            n => format!(" (and {} more)", n - 1),
        };
        let state = match (gh.state, doubt) {
            (ReportState::Open, None) => "GitHub still shows the issue open".to_string(),
            (ReportState::Open, Some(r)) => {
                format!("GitHub showed the issue open at the last check; {} since", stale_words(r))
            }
            (_, None) => "GitHub has not confirmed the issue closed".to_string(),
            (_, Some(r)) => format!("GitHub has not confirmed the issue closed; {}", stale_words(r)),
        };
        (
            TriageReason::CoverageEnded,
            format!("{}{more}, but {state}, and nothing else covers it.", cap(&first.words())),
        )
    } else if matches!(doubt, Some(StaleReason::NotFound | StaleReason::Identity))
        || (gh.state == ReportState::Unknown && doubt.is_some())
    {
        let why = match doubt {
            Some(StaleReason::NotFound) => {
                "GitHub could not find the issue at the last check, so its state is unknown."
            }
            Some(StaleReason::Identity) => {
                "Its repo#number now names another issue on GitHub, so this report can't be checked."
            }
            _ => "Reads of the issue on GitHub have failed, so its state is unknown.",
        };
        (TriageReason::Unverified, why.to_string())
    } else if gh.state == ReportState::Open {
        (TriageReason::Open, format!("Open on GitHub{since}, and {NOBODY}."))
    } else {
        (TriageReason::Unchecked, format!("Not checked on GitHub yet, and {NOBODY}."))
    };
    Triage { disposition: Disposition::Triage, reason, why, route: None }
}

fn plain(disposition: Disposition, reason: TriageReason, why: &str) -> Triage {
    Triage { disposition, reason, why: why.to_string(), route: None }
}

fn stale_words(reason: StaleReason) -> &'static str {
    match reason {
        StaleReason::Failed => "reads of it have failed",
        StaleReason::NotFound => "GitHub could not find it",
        StaleReason::Identity => "its repo#number names another issue",
    }
}

fn cap(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report_state::{ReportChange, ReportGithub, ReportStale};

    fn report(state: ReportState) -> NewIssue {
        NewIssue {
            url: "https://github.com/acme/widgets/issues/7".into(),
            repo: "acme/widgets".into(),
            number: 7,
            label: "widgets#7".into(),
            title: None,
            note: None,
            thread: "mcp:t".into(),
            thread_link: None,
            thread_title: None,
            at: "2026-11-17T12:00:00Z".into(),
            dismissed_at: None,
            restored_at: None,
            github: ReportGithub { state, ..Default::default() },
        }
    }

    fn stale(r: &mut NewIssue, reason: StaleReason) {
        let at = "2026-11-17T13:00:00Z".to_string();
        r.github.stale = Some(ReportStale { since: at.clone(), last: at, reason });
    }

    fn lead(kind: RouteKind, label: &str) -> Lead {
        Lead {
            route: TriageRoute { kind, label: label.into(), url: None, thread: None, link: None, id: None },
            why: format!("{label} has it."),
        }
    }

    fn of(r: &NewIssue, leads: Vec<Lead>, ended: Vec<Ended>) -> (Disposition, TriageReason) {
        let t = decide(r, &Evidence { leads, ended });
        (t.disposition, t.reason)
    }

    #[test]
    fn a_dismissal_stands_over_a_close_and_a_route() {
        let mut r = report(ReportState::Closed);
        r.dismissed_at = Some("2026-11-17T12:30:00Z".into());
        assert_eq!(of(&r, vec![lead(RouteKind::Pr, "#1")], vec![]), (Disposition::Dismissed, TriageReason::Dismissed));
    }

    #[test]
    fn a_confirmed_close_goes_to_history_even_with_work_on_it() {
        let r = report(ReportState::Closed);
        assert_eq!(of(&r, vec![lead(RouteKind::Worker, "w")], vec![]), (Disposition::Closed, TriageReason::Closed));
        let mut r = report(ReportState::Closed);
        stale(&mut r, StaleReason::Failed);
        let t = decide(&r, &Evidence::default());
        assert_eq!(t.disposition, Disposition::Closed);
        assert_eq!(t.why, "Closed on GitHub at the last check; reads of it have failed since.");
    }

    #[test]
    fn the_best_route_wins_whatever_order_the_leads_came_in() {
        let r = report(ReportState::Open);
        let leads = vec![lead(RouteKind::Queue, "q"), lead(RouteKind::Run, "run-1"), lead(RouteKind::Pr, "#9")];
        let t = decide(&r, &Evidence { leads, ended: vec![Ended::Merged(3)] });
        assert_eq!((t.disposition, t.reason), (Disposition::Routed, TriageReason::Pr));
        assert_eq!(t.route.unwrap().label, "#9");
        assert_eq!(t.why, "#9 has it.");
        for (kind, reason) in [
            (RouteKind::Worker, TriageReason::Worker),
            (RouteKind::Ticket, TriageReason::Ticket),
            (RouteKind::Card, TriageReason::Card),
            (RouteKind::Run, TriageReason::Run),
            (RouteKind::Queue, TriageReason::Queued),
        ] {
            assert_eq!(of(&report(ReportState::Unknown), vec![lead(kind, "x")], vec![]), (Disposition::Routed, reason));
        }
    }

    #[test]
    fn a_merged_pr_alone_does_not_close_the_report() {
        let r = report(ReportState::Open);
        let t = decide(&r, &Evidence { leads: vec![], ended: vec![Ended::Closed(4), Ended::Merged(5)] });
        assert_eq!((t.disposition, t.reason), (Disposition::Triage, TriageReason::CoverageEnded));
        assert_eq!(
            t.why,
            "PR #5 merged (and 1 more), but GitHub still shows the issue open, and nothing else covers it."
        );
        let t = decide(&report(ReportState::Unknown), &Evidence { leads: vec![], ended: vec![Ended::Merged(5)] });
        assert_eq!(t.why, "PR #5 merged, but GitHub has not confirmed the issue closed, and nothing else covers it.");
        let t = decide(&r, &Evidence { leads: vec![], ended: vec![Ended::Worker("#5 PR 1/2".into())] });
        assert_eq!(
            t.why,
            "Worker #5 PR 1/2 finished with no pull request, but GitHub still shows the issue open, and nothing else covers it."
        );
        let mut r = report(ReportState::Open);
        stale(&mut r, StaleReason::Identity);
        let t = decide(&r, &Evidence { leads: vec![], ended: vec![Ended::Merged(5)] });
        assert_eq!(
            t.why,
            "PR #5 merged, but GitHub showed the issue open at the last check; its repo#number names another issue since, and nothing else covers it."
        );
        let mut r = report(ReportState::Unknown);
        stale(&mut r, StaleReason::Failed);
        let t = decide(&r, &Evidence { leads: vec![], ended: vec![Ended::Gone(5)] });
        assert_eq!(
            t.why,
            "PR #5 is no longer tracked as open, but GitHub has not confirmed the issue closed; reads of it have failed, and nothing else covers it."
        );
    }

    #[test]
    fn a_reopened_issue_returns_to_triage() {
        let mut r = report(ReportState::Open);
        r.github.history = vec![
            ReportChange { state: ReportState::Open, seen_at: "2026-11-17T12:30:00Z".into() },
            ReportChange { state: ReportState::Closed, seen_at: "2026-11-17T13:00:00Z".into() },
            ReportChange { state: ReportState::Open, seen_at: "2026-11-17T19:00:00Z".into() },
        ];
        assert_eq!(of(&r, vec![], vec![Ended::Merged(5)]), (Disposition::Triage, TriageReason::Reopened));
        assert_eq!(of(&r, vec![lead(RouteKind::Worker, "w")], vec![]), (Disposition::Routed, TriageReason::Worker));
        stale(&mut r, StaleReason::Failed);
        assert_eq!(
            decide(&r, &Evidence::default()).why,
            "Reopened on GitHub after a close at the last check; reads of it have failed since, and nothing on the board covers it."
        );
    }

    #[test]
    fn an_unverifiable_report_stays_in_triage_with_its_doubt_named() {
        let mut r = report(ReportState::Open);
        stale(&mut r, StaleReason::Identity);
        let t = decide(&r, &Evidence::default());
        assert_eq!((t.disposition, t.reason), (Disposition::Triage, TriageReason::Unverified));
        assert!(t.why.contains("names another issue"), "{}", t.why);
        let mut r = report(ReportState::Unknown);
        stale(&mut r, StaleReason::NotFound);
        assert!(decide(&r, &Evidence::default()).why.starts_with("GitHub could not find the issue"));
        let mut r = report(ReportState::Unknown);
        stale(&mut r, StaleReason::Failed);
        assert_eq!(of(&r, vec![], vec![]), (Disposition::Triage, TriageReason::Unverified));
    }

    #[test]
    fn open_and_unchecked_reports_wait_in_triage() {
        assert_eq!(of(&report(ReportState::Open), vec![], vec![]), (Disposition::Triage, TriageReason::Open));
        let mut r = report(ReportState::Open);
        stale(&mut r, StaleReason::Failed);
        let t = decide(&r, &Evidence::default());
        assert_eq!((t.disposition, t.reason), (Disposition::Triage, TriageReason::Open));
        assert_eq!(
            t.why,
            "Open on GitHub at the last check; reads of it have failed since, and nothing on the board covers it."
        );
        let t = decide(&report(ReportState::Unknown), &Evidence::default());
        assert_eq!((t.disposition, t.reason), (Disposition::Triage, TriageReason::Unchecked));
        assert_eq!(t.why, "Not checked on GitHub yet, and nothing on the board covers it.");
    }
}
