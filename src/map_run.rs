use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

use anyhow::{Result, bail};
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{
    BOARD, CONFIG_MOVED, CardRef, EPIC_PREVIEW, LaunchArgs, LaunchSteps, Own, Prelaunch, ProjectMatch, ProjectPick,
    RunCap, ambiguous_project_error, bind_card_token, chip, parse_issue, pick_project_id, pick_project_strict,
    random_id, same_card,
};
use crate::clock::{parse_ts, plus_minutes};
use crate::config::{FlowConfig, Launch, Outcome, TrackersConfig};
use crate::flow::FlowView;
use crate::flow_run::{
    EpicLaunch, FlowRun, RUN_CONFLICT_WHY, RUN_DONE, RUN_READY, RUN_RUNNING, RUN_SKIPPED, RUN_STALLED, RUN_START,
    RUN_WAITING, RunCard, RunCardClaim, RunChildAction, RunState, RunTarget, RunView, START_RUN, plan_active_runs,
    tally, visible_runs,
};
use crate::harness::{HarnessError, LaunchStatus, Launched, ListThreads};
use crate::jira::{JiraRead, JiraRef, Reason, Resolved, Verdict};
use crate::jira_connector::Asker;
use crate::jira_map::{
    Blocked, CandidateRead, Diagnostic, EdgeVia, Evidence, ExternalBlocker, JiraMapGraph, MapChild, Problem, Reading,
    blocks_on_links, hides_links, named_blockers, names_only_parent,
};
use crate::map_preview::{
    MapEntry, MapInputs, MapPlan, MapPreview, Snapshot, browse, map_missing, map_preview_of, map_read_in_full,
    membership, outcome as map_child_outcome, plan_map, ticket_ref,
};
use crate::map_refresh::{MapRead, hold_on, root_stale};
use crate::store::{Identity, JiraKind, LaunchStage, Link, MapLaunchGuard, MapTell, Pending, PendingLaunch};
use crate::wf::Wf;

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Default)]
pub(crate) struct IntentScan {
    cursor: Option<String>,
    seen_cursors: HashSet<String>,
    checked_threads: HashSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapIntent {
    pub launch_id: String,
    pub client_request_id: String,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_epoch: Option<u64>,
    #[serde(default = "default_true")]
    pub dispatched: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_namespace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_thread: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapMember {
    pub site: String,
    pub key: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub launched: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<MapIntent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dropped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<String>,
}

impl MapMember {
    pub(crate) fn of(c: &MapChild) -> Self {
        MapMember {
            site: c.site.clone(),
            key: c.key.clone(),
            url: c.url.clone(),
            title: c.summary.clone(),
            launched: false,
            failed: None,
            intent: None,
            thread: None,
            dropped: false,
            closed_at: None,
        }
    }

    pub(crate) fn id(&self) -> JiraRef {
        ticket_ref(&JiraRef { site: self.site.clone(), key: self.key.clone() })
    }
}

impl FlowRun {
    pub(crate) fn map(&self) -> Option<JiraRef> {
        match &self.target {
            RunTarget::Map { site, key } => Some(ticket_ref(&JiraRef { site: site.clone(), key: key.clone() })),
            _ => None,
        }
    }

    fn held_jira(&self) -> impl Iterator<Item = JiraRef> + '_ {
        self.jira.iter().filter(|m| self.holds() || m.intent.is_some()).map(MapMember::id)
    }

    fn approve(&mut self, graph: &JiraMapGraph, fingerprint: String, others: &HashSet<JiraRef>) -> bool {
        let before = std::mem::take(&mut self.jira);
        let before_removed = self.map_removed.clone();
        let mut jira: Vec<MapMember> = graph
            .children
            .iter()
            .map(MapMember::of)
            .filter_map(|fresh| match before.iter().find(|m| m.id() == fresh.id()) {
                Some(kept) => Some(kept.clone()),
                None => (!others.contains(&fresh.id())).then_some(fresh),
            })
            .collect();
        let mut removed = std::mem::take(&mut self.map_removed);
        removed.retain(|r| {
            let rid = ticket_ref(&JiraRef { site: r.site.clone(), key: r.key.clone() });
            !jira.iter().any(|j| j.id() == rid)
        });
        let mut gone: Vec<MapMember> = Vec::new();
        for m in &before {
            if jira.iter().any(|j| j.id() == m.id()) {
                continue;
            }
            if m.launched || m.failed.is_some() || m.intent.is_some() || m.dropped {
                gone.push(m.clone());
            } else {
                let id = m.id();
                if !removed.iter().any(|r| ticket_ref(&JiraRef { site: r.site.clone(), key: r.key.clone() }) == id) {
                    removed.push(MapOutcome {
                        site: id.site,
                        key: id.key,
                        outcome: "left the map in Jira before launch (removed on re-approval)".to_string(),
                    });
                }
            }
        }
        jira.extend(gone);
        let changed =
            jira != before || removed != before_removed || self.membership.as_deref() != Some(fingerprint.as_str());
        if changed {
            self.approvals += 1;
        }
        self.jira = jira;
        self.map_removed = removed;
        self.membership = Some(fingerprint);
        changed
    }
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunMap {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub title: Option<String>,
    pub watchers: Vec<RunTicket>,
    pub children: Vec<RunChild>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunChild {
    pub site: String,
    pub key: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub title: Option<String>,
    pub status: &'static str,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub reason: Option<&'static str>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<String>,
    pub why: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub ticket: Option<RunTicket>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunTicket {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub link: Option<String>,
    pub status: &'static str,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocked: bool,
}

pub(crate) struct MapBoard<'a> {
    runs: &'a [FlowRun],
    open_links: &'a [Link],
    pending: &'a [Pending],
    tickets: Vec<(JiraRef, RunTicket)>,
    serialize: bool,
    launching: bool,
    cap_full: Option<String>,
    room: Cell<usize>,
}

impl MapBoard<'_> {
    fn ticket(&self, id: &JiraRef) -> Option<RunTicket> {
        self.tickets.iter().find(|(t, _)| t == id).map(|(_, t)| t.clone())
    }

    fn held_elsewhere(&self, run: &FlowRun, id: &JiraRef) -> bool {
        self.runs.iter().any(|r| r.seq != run.seq && r.holds() && r.jira.iter().any(|m| m.id() == *id))
    }
}

enum IntentCheck {
    Found(Launched),
    Absent,
    Pending,
}

#[derive(Clone, Copy)]
struct Pick<'a> {
    starts: bool,
    now: bool,
    stale: bool,
    unread: bool,
    failure: Option<&'a str>,
}

const NOT_READ: &str = "Not read from Jira since inspan started";
const MISSING_NAMED: usize = 3;

fn entry_id(e: &MapEntry) -> JiraRef {
    ticket_ref(&JiraRef { site: e.site.clone(), key: e.key.clone() })
}

fn running_why(ticket: &RunTicket) -> String {
    match ticket.status {
        "launching" => "Its launch is under way".to_string(),
        _ => "A ticket is running".to_string(),
    }
}

fn queued(run: &FlowRun, pick: Pick<'_>, why: String, at: &MapBoard<'_>) -> (&'static str, String) {
    match run.state {
        RunState::Paused => (RUN_READY, "Ready, but the run is paused, so it launches nothing until it resumes".into()),
        RunState::Cancelled => (RUN_READY, "Ready, but the run is cancelled, so it launches nothing".into()),
        RunState::Active if pick.starts && !at.launching => {
            (RUN_READY, "Ready, but flow.launch is off, so nothing launches until it is on again".into())
        }
        RunState::Active if pick.starts && pick.stale => (
            RUN_READY,
            format!(
                "Ready, but {}, so the run waits for a fresh read of it",
                pick.failure.unwrap_or("Jira answered the map from its cache")
            ),
        ),
        RunState::Active if pick.now => (RUN_START, "Launches at the next pick".into()),
        RunState::Active if pick.starts => match &at.cap_full {
            Some(full) => (RUN_READY, format!("Ready, but no ticket slot is free: {full}")),
            None => (RUN_READY, "Ready, but the next pick has no ticket slot left for it".into()),
        },
        _ => (RUN_READY, why),
    }
}

pub(crate) fn map_rows_from(view: &mut FlowView, plan: &FlowView) {
    let planned: Vec<&RunView> = plan.runs.iter().filter(|r| r.map.is_some()).collect();
    let mut used = HashSet::new();
    view.runs.retain_mut(|r| {
        if r.map.is_none() {
            return true;
        }
        let Some(p) = planned.iter().find(|p| p.id == r.id) else { return false };
        used.insert(p.id.clone());
        r.clone_from(p);
        true
    });
    view.runs.extend(planned.into_iter().filter(|p| !used.contains(&p.id)).cloned());
}

fn steady(g: &JiraMapGraph) -> JiraMapGraph {
    let quiet = |r: &mut Reading| {
        r.fetched_at = None;
        r.age_secs = None;
        r.request = None;
    };
    let mut g = g.clone();
    quiet(&mut g.read);
    if let Some(s) = g.search.as_mut() {
        quiet(s);
    }
    for c in &mut g.children {
        quiet(&mut c.read);
    }
    g.reads.clear();
    g
}

struct Unready {
    why: String,
    hidden: Option<JiraRef>,
}

impl From<String> for Unready {
    fn from(why: String) -> Self {
        Unready { why, hidden: None }
    }
}

impl From<&str> for Unready {
    fn from(why: &str) -> Self {
        Unready { why: why.to_string(), hidden: None }
    }
}

pub(crate) struct MapPass {
    seq: i64,
    control_epoch: u64,
    refresh_generation: Option<u64>,
    map_url: String,
    start: Vec<MapEntry>,
    graph: JiraMapGraph,
    serialize: bool,
    unrouted: HashMap<JiraRef, String>,
}

pub(crate) struct MapOfferRead {
    pub seq: i64,
    pub at: String,
    pub project: Option<String>,
    pub graph: JiraMapGraph,
    pub map: JiraRef,
}

#[derive(Default)]
pub(crate) struct MapReads {
    pub reads: Vec<MapRead>,
    pub projects: Vec<Value>,
    pub offers: Vec<MapOfferRead>,
}

const MAP_READS_PER_PICK: std::time::Duration = std::time::Duration::from_secs(20);
const MAPS_AT_ONCE: usize = 4;
const FINISHED: [&str; 2] = ["closed", "dropped"];

fn finished(e: &MapEntry) -> bool {
    e.reason.is_some_and(|r| FINISHED.contains(&r))
}

fn settled(run: &FlowRun, plan: &MapPlan, graph: &JiraMapGraph) -> bool {
    let closed: HashSet<JiraRef> = plan
        .skipped
        .iter()
        .filter(|e| finished(e))
        .map(|e| ticket_ref(&JiraRef { site: e.site.clone(), key: e.key.clone() }))
        .collect();
    let children: HashSet<JiraRef> = graph.children.iter().map(|c| MapMember::of(c).id()).collect();
    run.jira.iter().map(MapMember::id).filter(|id| children.contains(id)).all(|id| closed.contains(&id))
}

pub(crate) fn map_incomplete_why(p: &MapPreview) -> String {
    if !p.missing.is_empty() {
        return p.missing.iter().map(|s| s.trim_end_matches('.')).collect::<Vec<_>>().join("; ");
    }
    format!(
        "Jira returned a {} answer",
        match p.verdict {
            Verdict::Partial => "partial",
            Verdict::Stale => "stale",
            Verdict::Inaccessible => "failed",
            Verdict::Complete => "complete",
        }
    )
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapOutcome {
    pub site: String,
    pub key: String,
    pub outcome: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MapDecision {
    pub notice_key: String,
    pub display_key: String,
    pub signature: String,
    pub kind: &'static str,
    pub why: String,
    pub hint: Option<&'static str>,
}

fn notice_key(id: &JiraRef) -> String {
    format!("{}|{}", id.site, id.key)
}

fn display_key(map: &JiraRef, id: &JiraRef) -> String {
    if id.site == map.site { id.key.clone() } else { browse(id) }
}

fn outcome_line(map_site: Option<&str>, o: &MapOutcome) -> String {
    let url = browse(&JiraRef { site: o.site.clone(), key: o.key.clone() });
    if map_site == Some(o.site.as_str()) {
        if url.is_empty() {
            format!("- {}: {}", o.key, o.outcome)
        } else {
            format!("- {}: {} - {url}", o.key, o.outcome)
        }
    } else if url.is_empty() {
        format!("- {}: {}", o.key, o.outcome)
    } else {
        format!("- {url}: {}", o.outcome)
    }
}

fn child_status_name(c: Option<&MapChild>) -> Option<&str> {
    c.and_then(|c| c.status.as_ref()).map(|s| s.name.as_str()).filter(|s| !s.is_empty())
}

fn excluded_reason_label(reason: Option<&str>) -> &'static str {
    match reason {
        Some("unconfirmed") => "unconfirmed",
        Some("parents") => "contradictory parents",
        Some("inRun") => "in another run",
        Some("unapproved") => "unapproved",
        Some("running") => "running outside the run",
        Some("closed") => "delivered in Jira",
        Some("dropped") => "dropped in Jira",
        Some("unread") => "unreadable",
        Some("unresolved") => "unresolved",
        Some("external") => "external blocker",
        Some("blockerUnread") => "unreadable blocker",
        Some("blockerDropped") => "blocker dropped",
        Some("cycle") => "dependency cycle",
        Some("unrouted") => "unrouted",
        _ => "outside the run",
    }
}

fn map_finish_outcomes(
    run: &FlowRun,
    map: &JiraRef,
    graph: &JiraMapGraph,
    plan: &MapPlan,
    trackers: &TrackersConfig,
) -> (Vec<MapOutcome>, Vec<String>) {
    let by_id: HashMap<JiraRef, &MapChild> = graph.children.iter().map(|c| (MapMember::of(c).id(), c)).collect();
    let member_ids: HashSet<JiraRef> = run.jira.iter().map(MapMember::id).collect();
    let mut outcomes = Vec::with_capacity(run.jira.len() + run.map_removed.len());
    for m in &run.jira {
        let id = m.id();
        let outcome = match by_id.get(&id).copied() {
            Some(c) => match map_child_outcome(c, trackers) {
                Outcome::Delivered => match child_status_name(Some(c)) {
                    Some(st) => format!("delivered in Jira ({st})"),
                    None => "delivered in Jira".to_string(),
                },
                Outcome::Dropped => match child_status_name(Some(c)) {
                    Some(st) => format!("dropped in Jira ({st})"),
                    None => "dropped in Jira".to_string(),
                },
                Outcome::Open if m.dropped => match child_status_name(Some(c)) {
                    Some(st) => format!("dropped from the run by hand (still open in Jira: {st})"),
                    None => "dropped from the run by hand (still open in Jira)".to_string(),
                },
                Outcome::Open => "still open in Jira".to_string(),
            },
            None if m.dropped => "dropped from the run by hand (no longer in the map)".to_string(),
            None if m.failed.is_some() => {
                format!("left the map in Jira after launch failed ({})", m.failed.as_deref().unwrap_or_default())
            }
            None => "left the map in Jira".to_string(),
        };
        outcomes.push(MapOutcome { site: id.site, key: id.key, outcome });
    }
    for removed in &run.map_removed {
        let rid = ticket_ref(&JiraRef { site: removed.site.clone(), key: removed.key.clone() });
        if !member_ids.contains(&rid) {
            outcomes.push(removed.clone());
        }
    }
    let mut excluded: Vec<String> = plan
        .skipped
        .iter()
        .filter_map(|e| {
            let id = entry_id(e);
            if member_ids.contains(&id) {
                return None;
            }
            let kind = excluded_reason_label(e.reason);
            Some(format!("{} ({kind}): {}", display_key(map, &id), e.why))
        })
        .collect();
    for d in &graph.diagnostics {
        if d.kind == Problem::Ambiguous && d.issue.as_ref().is_some_and(|i| ticket_ref(i) == *map) {
            excluded.push(format!("{} (ambiguous reference): {}", map.key, d.detail));
        }
    }
    (outcomes, excluded)
}

pub(crate) fn map_decisions_body(run: &FlowRun, key: &str, decisions: &[MapDecision]) -> String {
    let heading = match decisions.len() {
        1 => format!("Flow run {} for Jira map {key} has 1 child that needs a decision:", run.id()),
        n => format!("Flow run {} for Jira map {key} has {n} children that need a decision:", run.id()),
    };
    let mut lines = vec![heading];
    for d in decisions {
        match d.hint {
            Some(hint) => {
                lines.push(format!("- {} ({}): {}. {hint}", d.display_key, d.kind, d.why.trim_end_matches('.')))
            }
            None => lines.push(format!("- {} ({}): {}", d.display_key, d.kind, d.why)),
        }
    }
    lines.push(
        "As the map's watcher, bring each decision to the user as the inspan-ticket skill's \"Jira map runs\" section \
         says. Keep the map open until every child has an accounted-for outcome."
            .to_string(),
    );
    lines.join("\n")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MapReplacement {
    Open { id: String },
    Ended { id: String, state: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapReportHandle {
    pub handle: String,
    pub to: String,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement: Option<MapReplacement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

fn replacement_note(key: &str, replacement: Option<&MapReplacement>) -> Option<String> {
    match replacement? {
        MapReplacement::Open { id: next } => Some(format!(
            "Note: a later flow run ({next}) is currently open for Jira map {key}; check wf.flow.runs() and keep \
             watching {next} instead of closing the map from this earlier report."
        )),
        MapReplacement::Ended { id, state } => Some(format!(
            "Note: a later flow run ({id}) for Jira map {key} has already ended ({state}); check wf.flow.runs() and \
             account for its outcomes before closing the map."
        )),
    }
}

pub(crate) fn map_finished_body(
    run: &FlowRun,
    key: &str,
    outcomes: &[MapOutcome],
    excluded: &[String],
    replacement: Option<&MapReplacement>,
) -> String {
    let map_site = match &run.target {
        RunTarget::Map { site, .. } => Some(site.as_str()),
        _ => None,
    };
    let mut lines = if outcomes.is_empty() {
        vec![format!("Flow run {} finished for Jira map {key}: no approved children remain in the map.", run.id())]
    } else if excluded.is_empty() {
        let mut out =
            vec![format!("Flow run {} finished for Jira map {key}: every approved child has an outcome.", run.id())];
        for o in outcomes {
            out.push(outcome_line(map_site, o));
        }
        out
    } else {
        let mut out = vec![format!(
            "Flow run {} finished for Jira map {key}: every approved child in the run has an outcome, and other map \
             entries were left outside the run.",
            run.id()
        )];
        for o in outcomes {
            out.push(outcome_line(map_site, o));
        }
        out
    };
    if !excluded.is_empty() {
        lines.push(format!("Other candidates left outside the run: {}.", excluded.join("; ")));
    }
    if let Some(note) = replacement_note(key, replacement) {
        lines.push(note);
    }
    lines.push(
        "As the map's watcher, check wf.flow.runs() first (in case a later run started while this notice waited) and \
         follow the inspan-ticket skill's \"Jira map runs\" section: keep the map open until every child has an \
         outcome someone accounted for, follow the tracker's approvals for any Jira comment, transition or close \
         (never substitute a GitHub close for a Jira transition), and hand off once done."
            .to_string(),
    );
    lines.join("\n")
}

pub(crate) fn map_cancelled_body(
    run: &FlowRun,
    key: &str,
    outcomes: &[MapOutcome],
    excluded: &[String],
    replacement: Option<&MapReplacement>,
) -> String {
    let map_site = match &run.target {
        RunTarget::Map { site, .. } => Some(site.as_str()),
        _ => None,
    };
    let mut lines = vec![format!(
        "Flow run {} for Jira map {key} was cancelled: waiting children left the flow, and running tickets go on.",
        run.id()
    )];
    for o in outcomes {
        lines.push(outcome_line(map_site, o));
    }
    if !excluded.is_empty() {
        lines.push(format!("Other candidates left outside the run: {}.", excluded.join("; ")));
    }
    if let Some(note) = replacement_note(key, replacement) {
        lines.push(note);
    }
    lines.push(
        "As the map's watcher, check wf.flow.runs() first (in case a later run started while this notice waited), \
         then ask the user how to go on with the map's remaining children as the inspan-ticket skill's \"Jira map \
         runs\" section says. Keep the map open until every child has an accounted-for outcome, and follow the \
         tracker's approvals for any Jira writes."
            .to_string(),
    );
    lines.join("\n")
}

pub(crate) fn map_started_body(run: &FlowRun, key: &str) -> String {
    let keys: Vec<&str> = run.jira.iter().map(|m| m.key.as_str()).collect();
    let word = if run.jira.len() == 1 { "child" } else { "children" };
    format!(
        "Flow run {} started for Jira map {key} over {} {word}: {}. Each one launches as its own board ticket once \
         its blockers are done in Jira, so take none of them yourself. Stay on as the map's watcher, as the \
         inspan-ticket skill's \"Jira map runs\" section says.",
        run.id(),
        run.jira.len(),
        keys.join(", ")
    )
}

fn is_connector_request_pending(why: &str) -> bool {
    why.contains("through its approved Jira connector (request ")
}

fn member_fresh_for_stall(m: &MapMember, child: Option<&MapChild>) -> bool {
    let Some(c) = child else { return false };
    if c.read.verdict != Verdict::Complete || !c.read.gaps.is_empty() {
        return false;
    }
    let Some(closed_at) = m.closed_at.as_deref() else {
        return true;
    };
    let Some(closed_ts) = parse_ts(closed_at) else {
        return true;
    };
    c.read.fetched_at.as_deref().and_then(parse_ts).is_some_and(|fetched| fetched >= closed_ts)
}

fn collect_map_decisions(
    run: &FlowRun,
    map: &JiraRef,
    graph: &JiraMapGraph,
    plan: &MapPlan,
    ticketed: &HashSet<JiraRef>,
    open_jira_reqs: &HashSet<JiraRef>,
    fresh_for_stall: impl Fn(&JiraRef) -> bool,
) -> (Vec<MapDecision>, Vec<String>) {
    let mut decisions = Vec::new();
    let mut resolved = Vec::new();
    let mut active_keys = HashSet::new();
    let by_id: HashMap<JiraRef, &MapChild> = graph.children.iter().map(|c| (MapMember::of(c).id(), c)).collect();
    let members_by_id: HashMap<JiraRef, &MapMember> = run.jira.iter().map(|m| (m.id(), m)).collect();

    for e in plan.start.iter().chain(&plan.wait) {
        let k = notice_key(&entry_id(e));
        active_keys.insert(k.clone());
        resolved.push(k);
    }

    for e in &plan.skipped {
        let id = entry_id(e);
        let k = notice_key(&id);
        active_keys.insert(k.clone());
        if e.status == RUN_STALLED {
            let member_fresh =
                members_by_id.get(&id).is_some_and(|m| member_fresh_for_stall(m, by_id.get(&id).copied()));
            if !fresh_for_stall(&id) || !member_fresh {
                continue;
            }
            decisions.push(MapDecision {
                notice_key: k,
                display_key: display_key(map, &id),
                signature: "stalled".to_string(),
                kind: "stalled",
                why: e.why.clone(),
                hint: Some(
                    "Ask the user whether to retry (wf.flow.retry) or drop (wf.flow.drop) it, or settle it in Jira.",
                ),
            });
            continue;
        }
        match e.reason {
            Some("running" | "closed" | "dropped") => {
                resolved.push(k);
            }
            Some("launchFailed") => {
                decisions.push(MapDecision {
                    notice_key: k,
                    display_key: display_key(map, &id),
                    signature: "launchFailed".to_string(),
                    kind: "launch failed",
                    why: e.why.clone(),
                    hint: Some("Ask the user whether to retry (wf.flow.retry) or drop (wf.flow.drop) it."),
                });
            }
            Some("blockerDropped") => {
                let mut on = e.on.clone();
                on.sort();
                decisions.push(MapDecision {
                    notice_key: k,
                    display_key: display_key(map, &id),
                    signature: format!("blockerDropped:{}", on.join(",")),
                    kind: "blocker dropped",
                    why: e.why.clone(),
                    hint: None,
                });
            }
            Some("unapproved") => {
                decisions.push(MapDecision {
                    notice_key: k,
                    display_key: display_key(map, &id),
                    signature: "unapproved".to_string(),
                    kind: "unapproved",
                    why: e.why.clone(),
                    hint: None,
                });
            }
            Some("unresolved") => {
                decisions.push(MapDecision {
                    notice_key: k,
                    display_key: display_key(map, &id),
                    signature: "unresolved".to_string(),
                    kind: "unresolved",
                    why: e.why.clone(),
                    hint: None,
                });
            }
            Some("unconfirmed") => {
                decisions.push(MapDecision {
                    notice_key: k,
                    display_key: display_key(map, &id),
                    signature: "unconfirmed".to_string(),
                    kind: "unconfirmed",
                    why: e.why.clone(),
                    hint: None,
                });
            }
            Some("parents") => {
                decisions.push(MapDecision {
                    notice_key: k,
                    display_key: display_key(map, &id),
                    signature: "parents".to_string(),
                    kind: "contradictory parents",
                    why: e.why.clone(),
                    hint: None,
                });
            }
            Some("cycle") => {
                decisions.push(MapDecision {
                    notice_key: k,
                    display_key: display_key(map, &id),
                    signature: "cycle".to_string(),
                    kind: "dependency cycle",
                    why: e.why.clone(),
                    hint: None,
                });
            }
            Some("external") => {
                let mut on = e.on.clone();
                on.sort();
                decisions.push(MapDecision {
                    notice_key: k,
                    display_key: display_key(map, &id),
                    signature: format!("external:{}", on.join(",")),
                    kind: "external blocker",
                    why: e.why.clone(),
                    hint: None,
                });
            }
            Some("blockerUnread") => {
                let waiting_req = is_connector_request_pending(&e.why)
                    || graph.external.iter().any(|x| {
                        let bid = ticket_ref(&JiraRef { site: x.site.clone(), key: x.key.clone() });
                        x.blocks.iter().any(|b| ticket_ref(&b.child) == id) && open_jira_reqs.contains(&bid)
                    });
                if waiting_req {
                    continue;
                }
                let mut on = e.on.clone();
                on.sort();
                decisions.push(MapDecision {
                    notice_key: k,
                    display_key: display_key(map, &id),
                    signature: format!("blockerUnread:{}", on.join(",")),
                    kind: "unreadable blocker",
                    why: e.why.clone(),
                    hint: None,
                });
            }
            Some("unread") => {
                let waiting_req = by_id.get(&id).is_some_and(|c| c.read.reason == Some(Reason::Requested))
                    || open_jira_reqs.contains(&id)
                    || is_connector_request_pending(&e.why);
                if waiting_req {
                    continue;
                }
                decisions.push(MapDecision {
                    notice_key: k,
                    display_key: display_key(map, &id),
                    signature: "unread".to_string(),
                    kind: "unreadable",
                    why: e.why.clone(),
                    hint: None,
                });
            }
            Some("unrouted") => {
                decisions.push(MapDecision {
                    notice_key: k,
                    display_key: display_key(map, &id),
                    signature: "unrouted".to_string(),
                    kind: "unrouted",
                    why: e.why.clone(),
                    hint: None,
                });
            }
            Some("inRun") => {
                decisions.push(MapDecision {
                    notice_key: k,
                    display_key: display_key(map, &id),
                    signature: "inRun".to_string(),
                    kind: "in another run",
                    why: e.why.clone(),
                    hint: None,
                });
            }
            _ => {}
        }
    }

    for d in &graph.diagnostics {
        if d.kind == Problem::Ambiguous && d.issue.as_ref().is_some_and(|i| ticket_ref(i) == *map) {
            let tag = d.text.as_deref().unwrap_or(&d.detail);
            let k = format!("{}|{}|ambiguous|{tag}", map.site, map.key);
            active_keys.insert(k.clone());
            decisions.push(MapDecision {
                notice_key: k,
                display_key: map.key.clone(),
                signature: "mapAmbiguous".to_string(),
                kind: "ambiguous reference",
                why: d.detail.clone(),
                hint: None,
            });
        }
    }

    if map_read_in_full(graph) {
        let membership_approved = run.membership.as_deref() == Some(membership(map, &graph.children).as_str());
        for m in &run.jira {
            let id = m.id();
            if by_id.contains_key(&id) {
                continue;
            }
            let k = notice_key(&id);
            active_keys.insert(k.clone());
            if membership_approved || ticketed.contains(&id) || m.intent.is_some() {
                resolved.push(k);
                continue;
            }
            let why = if m.dropped {
                format!(
                    "Dropped from the run by hand and no longer a child of {} in Jira; preview {} again and start \
                     with the new membership to confirm, or restore it to {}",
                    map.key, map.key, map.key
                )
            } else if let Some(failed) = &m.failed {
                format!(
                    "No longer a child of {} in Jira (its earlier launch failed: {failed}); preview {} again and start \
                     with the new membership to confirm, drop it (wf.flow.drop), or restore it to {}",
                    map.key, map.key, map.key
                )
            } else {
                format!(
                    "No longer a child of {} in Jira; preview {} again and start with the new membership to confirm, \
                     or restore it to {}",
                    map.key, map.key, map.key
                )
            };
            decisions.push(MapDecision {
                notice_key: k,
                display_key: display_key(map, &id),
                signature: "left".to_string(),
                kind: "left the map",
                why,
                hint: None,
            });
        }
        for existing in run.map_notices.values().flat_map(|by_child| by_child.keys()) {
            if !active_keys.contains(existing) {
                resolved.push(existing.clone());
            }
        }
    }

    resolved.sort();
    resolved.dedup();
    (decisions, resolved)
}

fn jira_project_key(key: &str) -> Option<&str> {
    key.split_once('-').map(|(p, _)| p).filter(|p| !p.is_empty())
}

fn same_jira_project(map: &JiraRef, site: &str, key: &str) -> bool {
    map.site == site
        && jira_project_key(&map.key).zip(jira_project_key(key)).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
}

fn missing_map_reader(site: &str, key: &str) -> String {
    format!(
        "Inspan has no access to {site} for {key}. Configure a signed-in Jira CLI for that site under trackers.sites, \
         or name an entry of upstreams and its adapter there. \
         Launch and preview ask no agent to read Jira. Direct connector reads do not populate Inspan's cache. \
         Preview can reuse answers to Inspan's own reads and searches for five minutes. With an approved Jira \
         connector, the map's open board ticket can ask for them with wf.flow.discover."
    )
}

fn map_launch_failure(map: &JiraRef, read: &Reading, trackers: &TrackersConfig) -> String {
    let (site, key) = (&map.site, &map.key);
    if let Some(why) = trackers.bound(site).and(read.detail.as_deref()) {
        return format!("The Jira read for {key} on {site} failed: {why}.");
    }
    match read.reason {
        Some(Reason::NoAccess) if trackers.site_access(site).is_none() => missing_map_reader(site, key),
        Some(Reason::NoAccess | Reason::WrongSite) => {
            format!(
                "Inspan could not use the Jira CLI for {key} on {site}. Check that its config names this site \
                 and the CLI is signed in. Every site under trackers.sites needs a readable config and a distinct login."
            )
        }
        Some(Reason::Denied) => format!("Jira denied access to {key} on {site}. Check the reader's permissions."),
        Some(Reason::Missing) => format!("Jira could not find {key} on {site}. Check the key and browse permissions."),
        Some(Reason::Moved) => format!("Jira returned a different key for {key} on {site}. Verify its browse URL."),
        _ if read.verdict == Verdict::Partial => {
            format!("Jira cut the answer for {key} on {site} short. Retry the read.")
        }
        _ => format!("The Jira read for {key} on {site} failed. Check the reader and retry."),
    }
}

fn map_nothing_left_why(skipped: &[MapEntry]) -> String {
    let open: Vec<String> = skipped.iter().filter(|e| !finished(e)).map(|e| format!("{}: {}", e.key, e.why)).collect();
    if open.is_empty() { "every child is delivered or dropped in Jira".to_string() } else { open.join("; ") }
}

pub(crate) fn map_spent(graph: &JiraMapGraph, plan: &MapPlan) -> Option<String> {
    let empty = plan.start.is_empty() && plan.wait.is_empty();
    let settled = plan.skipped.iter().all(|e| matches!(e.reason, Some("closed" | "dropped" | "running" | "inRun")));
    (empty && graph.verdict == Verdict::Complete && map_read_in_full(graph) && settled)
        .then(|| map_nothing_left_why(&plan.skipped))
}

pub(crate) fn is_routing_error(msg: &str) -> bool {
    msg.contains("matches several T3 projects")
        || msg.contains("no T3 project is mapped")
        || msg.contains("no T3 project with id or title")
        || msg.contains("no T3 project with id ")
        || (msg.contains("maps to T3 project") && msg.contains("was not found"))
}

fn read_in_full(graph: &JiraMapGraph, map: &JiraRef, trackers: &TrackersConfig) -> Result<()> {
    if map_read_in_full(graph) {
        return Ok(());
    }
    let refused = format!(
        "Jira map {} was not read in full, so its membership can't be confirmed and no run started; start it again \
         once Jira answers in full",
        map.key
    );
    let bound = |site: &str| trackers.bound(site).is_some();
    if !bound(&map.site) && !graph.reads.iter().any(|c| !c.read.whole() && bound(&c.id.site)) {
        bail!(refused);
    }
    let missing = map_missing(graph, map, &[]);
    let more = missing.len().saturating_sub(MISSING_NAMED);
    let named = missing[..missing.len() - more].join(" ");
    match more {
        0 => bail!("{refused}. {named}"),
        _ => bail!("{refused}. {named} Its preview names {more} more."),
    }
}

pub(crate) fn launching(cfg: Option<&FlowConfig>) -> bool {
    cfg.is_some_and(|c| c.queue_enabled() && c.launch != Launch::Off)
}

fn child_of(m: &MapMember, status: &'static str, reason: Option<&'static str>, why: String) -> RunChild {
    RunChild {
        site: m.site.clone(),
        key: m.key.clone(),
        url: m.url.clone(),
        title: m.title.clone(),
        status,
        reason,
        on: Vec::new(),
        why,
        ticket: None,
    }
}

fn planned_child(run: &FlowRun, e: MapEntry, pick: Pick<'_>, ticket: Option<RunTicket>, at: &MapBoard<'_>) -> RunChild {
    let id = entry_id(&e);
    let approved = run.jira.iter().any(|m| m.id() == id);
    let (status, reason, why) = match (e.status, e.reason) {
        (_, Some("closed")) => (RUN_DONE, None, e.why),
        (_, Some("running")) if !approved && at.held_elsewhere(run, &id) => {
            (RUN_SKIPPED, Some("inRun"), "Already in another open run".to_string())
        }
        (_, Some("running")) if !approved => (
            RUN_SKIPPED,
            Some("unapproved"),
            "A ticket is running for it, but the run has not approved it, so it takes none of the run's slots".into(),
        ),
        (_, Some("running")) => (RUN_RUNNING, None, ticket.as_ref().map_or(e.why, running_why)),
        (RUN_START | RUN_READY, _) => {
            let (status, why) = queued(run, pick, e.why, at);
            let reason = (why == RUN_CONFLICT_WHY).then_some("fileConflict");
            (status, reason, why)
        }
        (RUN_SKIPPED, Some(reason @ ("unread" | "blockerUnread")))
            if let Some(failure) = pick.failure.filter(|_| pick.unread) =>
        {
            (RUN_SKIPPED, Some(reason), format!("Held because {failure}"))
        }
        (RUN_WAITING, reason) if let Some(failure) = pick.failure => {
            (RUN_WAITING, reason, format!("{}; {failure}", e.why))
        }
        (status, reason) => (status, reason, e.why),
    };
    RunChild { site: e.site, key: e.key, url: e.url, title: e.title, status, reason, on: e.on, why, ticket }
}

fn running_child(m: &MapMember, t: RunTicket) -> RunChild {
    let why = running_why(&t);
    RunChild { ticket: Some(t), ..child_of(m, RUN_RUNNING, None, why) }
}

fn held_child(m: &MapMember, ticket: Option<RunTicket>) -> Option<RunChild> {
    if let Some(t) = ticket {
        return Some(running_child(m, t));
    }
    if m.intent.is_some() {
        return Some(child_of(m, RUN_RUNNING, None, "Its launch is under way".into()));
    }
    if m.dropped {
        return Some(child_of(m, RUN_SKIPPED, Some("dropped"), "Dropped from the run by hand".into()));
    }
    let failed = m.failed.as_deref()?;
    let why = format!("Its launch failed, so the run leaves it out: {failed}");
    Some(child_of(m, RUN_SKIPPED, Some("launchFailed"), why))
}

fn left_child(m: &MapMember, map: &JiraRef, whole: bool, ticket: Option<RunTicket>, failure: Option<&str>) -> RunChild {
    held_child(m, ticket).unwrap_or_else(|| match whole {
        true => {
            let why = format!("No longer a child of {} in Jira, so the run plans it no more", map.key);
            child_of(m, RUN_SKIPPED, Some("left"), why)
        }
        false => {
            let why = format!(
                "Missing from the last read of {}, which was not complete, so the run can't tell whether it is still \
                 a child",
                map.key
            );
            let why = match failure {
                Some(failure) => format!("{why}; {failure}"),
                None => why,
            };
            child_of(m, RUN_SKIPPED, Some("unread"), why)
        }
    })
}

fn unread_child(
    run: &FlowRun,
    m: &MapMember,
    ticket: Option<RunTicket>,
    holds: &[JiraRef],
    failure: Option<&str>,
) -> RunChild {
    held_child(m, ticket).unwrap_or_else(|| match run.state {
        RunState::Done => child_of(m, RUN_DONE, None, "Done in Jira".into()),
        RunState::Cancelled => {
            child_of(m, RUN_SKIPPED, Some("unread"), format!("{NOT_READ}, and a cancelled run is not read again"))
        }
        _ if let Some(failure) = failure => child_of(m, RUN_SKIPPED, Some("unread"), format!("{NOT_READ}: {failure}")),
        _ if !holds.is_empty() => {
            let on: Vec<String> = holds.iter().map(|h| h.key.clone()).collect();
            let why = format!(
                "{NOT_READ}, and no child of {} starts until Jira reads {} in full: a launch found a link it \
                 could not read",
                run.map().map(|r| r.key).unwrap_or_default(),
                on.join(", ")
            );
            RunChild { on, ..child_of(m, RUN_WAITING, None, why) }
        }
        _ => child_of(
            m,
            RUN_SKIPPED,
            Some("unread"),
            format!("{NOT_READ}; the service reads its map in the background while flow.launch is on"),
        ),
    })
}

fn block_from_outside(graph: &mut JiraMapGraph, id: &JiraRef, read: &JiraRead) {
    for key in blocks_on_links(read) {
        let target = ticket_ref(&JiraRef { site: id.site.clone(), key });
        let Some(child) = graph
            .children
            .iter()
            .find(|c| MapMember::of(c).id() == target)
            .map(|c| JiraRef { site: c.site.clone(), key: c.key.clone() })
        else {
            continue;
        };
        let at = match graph
            .external
            .iter()
            .position(|x| ticket_ref(&JiraRef { site: x.site.clone(), key: x.key.clone() }) == *id)
        {
            Some(at) => at,
            None => {
                let url = read.url.clone().unwrap_or_else(|| browse(id));
                graph.external.push(ExternalBlocker {
                    site: id.site.clone(),
                    key: read.key.clone(),
                    url,
                    blocks: Vec::new(),
                });
                graph.external.len() - 1
            }
        };
        let blocks = &mut graph.external[at].blocks;
        match blocks.iter_mut().find(|b| b.child == child) {
            Some(b) if !b.via.contains(&EdgeVia::Link) => b.via.push(EdgeVia::Link),
            Some(_) => {}
            None => blocks.push(Blocked { child, via: vec![EdgeVia::Link] }),
        }
    }
}

impl Wf {
    pub(crate) fn remember_map(&self, seq: i64, graph: &JiraMapGraph, read_at: Instant) {
        let mut reads = self.map_reads.lock().unwrap_or_else(|e| e.into_inner());
        if reads.get(&seq).is_some_and(|(at, _)| *at > read_at) {
            return;
        }
        let moved = reads.get(&seq).is_none_or(|(_, old)| steady(old) != steady(graph));
        reads.insert(seq, (read_at, graph.clone()));
        drop(reads);
        if moved {
            self.changed();
        }
    }

    pub(crate) fn note_map_failure(&self, seq: i64, map: &JiraRef, failure: Option<String>, read_at: Instant) {
        let failure = failure.filter(|_| self.config().trackers.bound(&map.site).is_some());
        let mut failures = self.map_failures.lock().unwrap_or_else(|e| e.into_inner());
        if failures.get(&seq).is_some_and(|(at, _)| *at > read_at) {
            return;
        }
        let old = failures.insert(seq, (read_at, failure.clone())).and_then(|(_, old)| old);
        drop(failures);
        if old != failure {
            self.changed();
        }
    }

    pub(crate) fn forget_map_reads(&self, runs: &[FlowRun]) {
        let kept: HashSet<_> =
            visible_runs(runs).filter(|r| matches!(r.target, RunTarget::Map { .. })).map(|r| r.seq).collect();
        self.map_reads.lock().unwrap_or_else(|e| e.into_inner()).retain(|seq, _| kept.contains(seq));
        self.map_failures.lock().unwrap_or_else(|e| e.into_inner()).retain(|seq, _| kept.contains(seq));
    }

    pub(crate) fn map_board<'a>(
        &self,
        runs: &'a [FlowRun],
        view: &FlowView,
        open_links: &'a [Link],
        pending: &'a [Pending],
        held: &HashSet<String>,
    ) -> Result<MapBoard<'a>> {
        let mut tickets = Vec::new();
        for l in open_links.iter().filter(|l| l.parent == BOARD && !l.closed) {
            let Some(id) = self.jira_ticket(l.identity.issue.as_deref().unwrap_or(&l.label)) else { continue };
            let live = self.live_of(&l.child);
            let link = l.link.clone().or_else(|| live.as_ref()?["link"].as_str().map(String::from));
            let status = if l.paused_at.is_some() { "paused" } else { chip(live.as_ref()) };
            let blocked = held.contains(&l.child);
            tickets
                .push((id, RunTicket { label: l.label.clone(), thread: Some(l.child.clone()), link, status, blocked }));
        }
        let seen: HashSet<String> = tickets.iter().map(|(_, t)| t.label.to_ascii_lowercase()).collect();
        for p in pending.iter().filter(|p| p.parent == BOARD && !seen.contains(&p.label.to_ascii_lowercase())) {
            let Some(id) = self.jira_ticket(p.identity.issue.as_deref().unwrap_or(&p.label)) else { continue };
            let status = match p.thread.as_deref() {
                Some(thread) => chip(self.live_of(thread).as_ref()),
                None => "launching",
            };
            let blocked = p.thread.as_ref().is_some_and(|t| held.contains(t));
            let ticket =
                RunTicket { label: p.label.clone(), thread: p.thread.clone(), link: p.link.clone(), status, blocked };
            tickets.push((id, ticket));
        }
        let config = self.config();
        let launching = launching(config.flow.as_ref());
        let planning = launching && runs.iter().any(|r| r.state == RunState::Active && r.map().is_some());
        let room = match planning {
            true => {
                let mut chosen = HashSet::new();
                plan_active_runs(runs, view, self.flow_room()?, usize::MAX, view.conflicts.as_ref(), &mut chosen)
                    .cap_free
            }
            false => 0,
        };
        Ok(MapBoard {
            runs,
            open_links,
            pending,
            tickets,
            serialize: config.flow.as_ref().is_some_and(|f| f.serialize_file_conflicts),
            launching,
            cap_full: if launching { self.flow_cap_full()? } else { None },
            room: Cell::new(room),
        })
    }

    pub(crate) fn map_run_view(&self, run: &FlowRun, at: &MapBoard<'_>) -> Option<RunView> {
        let map = run.map()?;
        let holds = self.map_holds(run);
        let graph = self
            .map_reads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&run.seq)
            .map(|(_, g)| g.clone())
            .or_else(|| self.persisted_map_graph(run))
            .map(|mut g| {
                hold_on(&mut g.blind, &holds);
                g
            });
        let failures = self.map_failures.lock().unwrap_or_else(|e| e.into_inner());
        let failure = failures.get(&run.seq).and_then(|(_, failure)| failure.clone());
        drop(failures);
        let children = match &graph {
            Some(g) => self.map_children(run, &map, g, at, failure.as_deref()),
            None => {
                let unread = |m| unread_child(run, m, at.ticket(&MapMember::id(m)), &holds, failure.as_deref());
                run.jira.iter().map(unread).collect()
            }
        };
        let watchers = at.tickets.iter().filter(|(id, _)| *id == map).map(|(_, t)| t.clone()).collect();
        let held = |c: &RunChild| c.ticket.as_ref().is_some_and(|t| t.blocked);
        let url = graph.as_ref().and_then(|g| g.url.clone()).unwrap_or_else(|| browse(&map));
        Some(RunView {
            id: run.id(),
            target: run.target.clone(),
            slots: run.slots,
            state: run.state,
            started_at: run.started_at.clone(),
            updated_at: run.updated_at.clone(),
            progress: tally(children.iter().map(|c| (c.status, held(c)))),
            members: Vec::new(),
            nested: Vec::new(),
            held: Vec::new(),
            epic_node: None,
            map: Some(RunMap { url, title: graph.and_then(|g| g.summary), watchers, children }),
        })
    }

    fn map_children(
        &self,
        run: &FlowRun,
        map: &JiraRef,
        graph: &JiraMapGraph,
        at: &MapBoard<'_>,
        failure: Option<&str>,
    ) -> Vec<RunChild> {
        let snapshot = Snapshot { runs: at.runs, open_links: at.open_links, pending: at.pending, unrouted: None };
        let unread = failure.is_some();
        let stale = root_stale(graph) || unread;
        let cached =
            graph.read.detail.as_deref().filter(|_| stale && self.config().trackers.bound(&map.site).is_some());
        let cached = cached.map(|why| format!("Jira answered the map from its cache ({why})"));
        let failure = failure.or(cached.as_deref());
        let shared = run.state == RunState::Active && at.launching && !stale;
        let room = if shared { at.room.get() } else { 0 };
        let (plan, _) = self.plan_map_in(graph, Some(run), run.slots, room, &snapshot, at.serialize);
        let now: HashSet<JiraRef> = plan.start.iter().map(entry_id).collect();
        let starts: HashSet<JiraRef> = if run.state == RunState::Active {
            let (open, _) = self.plan_map_in(graph, Some(run), run.slots, usize::MAX, &snapshot, at.serialize);
            open.start.iter().map(entry_id).collect()
        } else {
            HashSet::new()
        };
        if shared {
            at.room.set(room.saturating_sub(now.len()));
        }
        let whole = map_read_in_full(graph);
        let mut planned: HashMap<JiraRef, MapEntry> =
            plan.start.into_iter().chain(plan.wait).chain(plan.skipped).map(|e| (entry_id(&e), e)).collect();
        let order = run.jira.iter().map(MapMember::id).chain(graph.children.iter().map(|c| MapMember::of(c).id()));
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for id in order {
            if !seen.insert(id.clone()) {
                continue;
            }
            let ticket = at.ticket(&id);
            let member = run.jira.iter().find(|m| m.id() == id);
            let child = match (member, ticket, planned.remove(&id)) {
                (Some(m), Some(t), e) => {
                    RunChild { title: e.and_then(|e| e.title).or_else(|| m.title.clone()), ..running_child(m, t) }
                }
                (_, ticket, Some(e)) => {
                    let pick = Pick { starts: starts.contains(&id), now: now.contains(&id), stale, unread, failure };
                    planned_child(run, e, pick, ticket, at)
                }
                (Some(m), ticket, None) => {
                    let own = graph.reads.iter().find(|c| ticket_ref(&c.id) == id && !c.read.whole());
                    let own = own.filter(|_| self.config().trackers.bound(&id.site).is_some());
                    left_child(m, map, whole, ticket, failure.or(own.and_then(|c| c.read.detail.as_deref())))
                }
                (None, _, None) => continue,
            };
            out.push(child);
        }
        out
    }

    pub(crate) fn run_slots(&self, cfg: &FlowConfig, slots: Option<usize>) -> Result<usize> {
        let slots = slots.or(cfg.max_tickets).unwrap_or(1);
        if slots == 0 {
            bail!("a flow run needs at least 1 slot");
        }
        let active_cap = self.config().active_work_cap();
        if slots > active_cap {
            bail!("a flow run's slots ({slots}) must not exceed maxActiveWork ({active_cap})");
        }
        Ok(slots)
    }

    pub(crate) async fn recheck_missing(
        &self,
        graph: &mut JiraMapGraph,
        map: &JiraRef,
        approved: &[JiraRef],
        asker: Option<Asker<'_>>,
        deadline: Option<tokio::time::Instant>,
    ) {
        let seen: HashSet<JiraRef> = graph
            .children
            .iter()
            .map(|c| MapMember::of(c).id())
            .chain(graph.diagnostics.iter().filter_map(|d| d.issue.as_ref().map(ticket_ref)))
            .chain(graph.unsure.iter().map(ticket_ref))
            .collect();
        let missing: Vec<(usize, JiraRef)> =
            approved.iter().filter(|id| !seen.contains(*id)).cloned().enumerate().collect();
        let mut reads: Vec<(usize, JiraRef, Option<JiraRead>, Option<String>)> = stream::iter(missing)
            .map(|(at, id)| async move {
                let url = browse(&id);
                let read = self.read_jira_for(&url, asker);
                let read = match deadline {
                    Some(by) => match tokio::time::timeout_at(by, read).await {
                        Ok(read) => read.ok(),
                        Err(_) => {
                            let late = self.upstream_wait(&id.site).map(|wait| format!("it timed out{wait}"));
                            return (at, id, None, late);
                        }
                    },
                    None => read.await.ok(),
                };
                let held = read.as_ref().filter(|_| self.config().trackers.bound(&id.site).is_some());
                let why = held.and_then(|r| r.detail.clone());
                (at, id, read, why)
            })
            .buffer_unordered(MAPS_AT_ONCE * 2)
            .collect()
            .await;
        reads.sort_by_key(|(at, ..)| *at);
        for (_, id, read, why) in reads {
            if let Some(read) = &read {
                graph.reads.retain(|r| r.id != id);
                graph.reads.push(CandidateRead { id: id.clone(), url: browse(&id), read: Reading::of_read(read) });
            }
            let whole = read
                .as_ref()
                .is_some_and(|r| r.verdict == Verdict::Complete && r.gaps.is_empty() && r.ticket.is_some());
            if let Some(read) = read.as_ref().filter(|_| whole) {
                block_from_outside(graph, &id, read);
                continue;
            }
            let why = why.map_or_else(String::new, |why| format!(" ({why})"));
            let detail =
                format!("{} could not be read in full{why}, and this read of {} did not find it", id.key, map.key);
            graph.diagnostics.push(Diagnostic {
                kind: Problem::Unreadable,
                issue: Some(id.clone()),
                refs: Vec::new(),
                text: None,
                detail,
            });
            graph.unsure.push(id.clone());
            graph.blind.push(id.clone());
            if graph.verdict == Verdict::Complete {
                graph.verdict = Verdict::Partial;
            }
        }
    }

    pub(crate) fn hold_open_run(&self, graph: &mut JiraMapGraph, map: &JiraRef) -> Result<()> {
        let runs = self.flow_runs()?;
        if let Some(run) = runs.iter().find(|r| r.holds() && r.map().as_ref() == Some(map)) {
            hold_on(&mut graph.blind, &self.map_holds(run));
        }
        Ok(())
    }

    pub(crate) fn approved_jira(&self, map: &JiraRef) -> Result<Vec<JiraRef>> {
        let runs = self.flow_runs()?;
        let run = runs.iter().find(|r| r.holds() && r.map().as_ref() == Some(map));
        Ok(run.map(|r| r.jira.iter().filter(|m| !m.dropped).map(MapMember::id).collect()).unwrap_or_default())
    }

    pub(crate) async fn read_map(&self, raw: &str) -> Result<(JiraMapGraph, JiraRef)> {
        self.read_map_for(raw, None).await
    }

    pub(crate) async fn read_map_for(&self, raw: &str, asker: Option<Asker<'_>>) -> Result<(JiraMapGraph, JiraRef)> {
        let graph = self.jira_map_graph(raw, asker).await?;
        let Some(site) = graph.site.clone().filter(|_| graph.verdict != Verdict::Inaccessible) else {
            if asker.is_none()
                && graph.read.reason == Some(Reason::NoAccess)
                && let Some(site) = &graph.site
                && self.config().trackers.site_access(site).is_none()
            {
                bail!("the Jira map {raw:?} could not be read: {}", missing_map_reader(site, &graph.key));
            }
            let why = graph.read.detail.as_deref().unwrap_or("Jira gave no answer");
            bail!("the Jira map {raw:?} could not be read: {why}");
        };
        let map = ticket_ref(&JiraRef { site, key: graph.key.clone() });
        Ok((graph, map))
    }

    pub(crate) fn map_report_by_handle(&self, handle: &str) -> Result<Option<crate::store::Message>> {
        for run in self.flow_runs()? {
            let Some(map) = run.map() else { continue };
            let Some(rec) = run.map_report_handles.iter().find(|r| r.handle == handle) else { continue };
            let body = if let Some(saved) = rec.body.as_ref() {
                saved.clone()
            } else {
                match run.state {
                    RunState::Done => map_finished_body(
                        &run,
                        &map.key,
                        &run.map_outcomes,
                        &run.map_excluded,
                        rec.replacement.as_ref(),
                    ),
                    RunState::Cancelled => map_cancelled_body(
                        &run,
                        &map.key,
                        &run.map_outcomes,
                        &run.map_excluded,
                        rec.replacement.as_ref(),
                    ),
                    _ => continue,
                }
            };
            return Ok(Some(crate::store::Message {
                handle: rec.handle.clone(),
                from: BOARD.to_string(),
                to: rec.to.clone(),
                kind: "reply".to_string(),
                body,
                at: rec.at.clone(),
            }));
        }
        Ok(None)
    }

    pub(crate) fn open_map_run(&self, map: &JiraRef) -> Result<Option<String>> {
        let runs = self.flow_runs()?;
        Ok(runs.into_iter().find(|r| r.holds() && r.map().as_ref() == Some(map)).map(|r| r.id()))
    }

    pub(crate) async fn resolve_map_project(&self, wanted: Option<&str>) -> Result<Option<(String, Vec<Value>)>> {
        let Some(w) = wanted.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(None) };
        let projects = self.projects().await?;
        match pick_project_strict(projects.clone(), w) {
            ProjectPick::One(p) => Ok(Some((p["id"].as_str().unwrap_or_default().to_string(), projects))),
            ProjectPick::Ambiguous(projects) => {
                bail!("{}", ambiguous_project_error("Jira map", w, None, &projects))
            }
            ProjectPick::Missing => bail!("no T3 project with id or title {w:?}"),
        }
    }

    pub(crate) async fn resolve_map_project_id(&self, id: &str) -> Result<(String, Vec<Value>)> {
        let projects = self.projects().await?;
        match pick_project_id(&projects, id) {
            Some(p) => Ok((p["id"].as_str().unwrap_or_default().to_string(), projects)),
            None => bail!("no T3 project with id {id:?}"),
        }
    }

    pub(crate) fn map_unrouted_in(
        &self,
        graph: &JiraMapGraph,
        map: &JiraRef,
        selected_project: Option<&str>,
        projects: &[Value],
    ) -> HashMap<JiraRef, String> {
        let mut out = HashMap::new();
        if projects.is_empty() {
            return out;
        }
        for c in &graph.children {
            let Some(issue) = parse_issue(&c.url) else { continue };
            let wanted = selected_project.filter(|_| same_jira_project(map, &c.site, &c.key));
            let why = match self.find_jira_project_in(&issue, wanted, wanted.is_some(), projects) {
                Ok(ProjectMatch::Found(_)) | Ok(ProjectMatch::OriginUnavailable) => continue,
                Ok(ProjectMatch::Ambiguous { wanted, source, projects }) => {
                    ambiguous_project_error(&c.key, &wanted, source.as_deref(), &projects)
                }
                Ok(ProjectMatch::MappedMissing { source, wanted }) => {
                    format!("{source} maps to T3 project {wanted:?}, which was not found")
                }
                Ok(ProjectMatch::Missing) => {
                    let mut why = format!(
                        "Cannot launch {} because no T3 project is mapped for it on {}. Check trackers.jira.{} \
                         and trackers.hosts. Confirm the destination before changing a shared route.",
                        c.key, c.site, issue.scope
                    );
                    if same_jira_project(map, &c.site, &c.key) {
                        why.push_str(
                            " Use one explicit project only if all children on the map's site with its key prefix belong there.",
                        );
                    }
                    why
                }
                Err(e) => format!("{e:#}"),
            };
            out.insert(MapMember::of(c).id(), why);
        }
        out
    }

    pub(crate) async fn map_launch(
        &self,
        raw: &str,
        project: Option<&str>,
        projects: &[Value],
        own: Own<'_>,
        deadline: Option<tokio::time::Instant>,
    ) -> Option<EpicLaunch> {
        let cfg = self.epic_flow()?;
        let target = match crate::jira::resolve(raw, &self.config().trackers) {
            Ok(Resolved::Found(t)) => t,
            Ok(Resolved::Unmapped { detail, .. }) => return Some(EpicLaunch::MapUnread(detail)),
            Err(_) => {
                return Some(EpicLaunch::MapUnread(
                    "Verify the Jira key and site using the ticket's browse URL.".into(),
                ));
            }
        };
        let map = ticket_ref(&target.id);
        match self.open_map_run(&map) {
            Ok(Some(run)) => return Some(EpicLaunch::Running(run)),
            Ok(None) => {}
            Err(e) => {
                tracing::warn!("flow: reading the runs for Jira map {} failed: {e:#}", map.key);
                return None;
            }
        }
        let graph = match self.jira_map_graph_until(&target.url, None, deadline).await {
            Ok(graph) if graph.verdict == Verdict::Inaccessible || graph.site.is_none() => {
                return Some(EpicLaunch::MapUnread(map_launch_failure(&map, &graph.read, &self.config().trackers)));
            }
            Ok(graph) => graph,
            Err(_) => {
                return Some(EpicLaunch::MapUnread(format!(
                    "The Jira read for {} on {} failed. Check the reader and retry.",
                    map.key, map.site
                )));
            }
        };
        let unrouted = self.map_unrouted_in(&graph, &map, project, projects);
        let plan_work = async {
            let _pick = self.flow_lock.lock().await;
            let runs = match self.flow_runs() {
                Ok(runs) => runs,
                Err(e) => {
                    tracing::warn!("flow: reading the runs for Jira map {} failed: {e:#}", map.key);
                    return None;
                }
            };
            if let Some(run) = runs.iter().find(|r| r.holds() && r.map().as_ref() == Some(&map)) {
                return Some(EpicLaunch::Running(run.id()));
            }
            let slots = match self.run_slots(&cfg, None) {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!("flow: sizing slots for Jira map {} failed: {e:#}", map.key);
                    return None;
                }
            };
            let (open_links, pending) = match self.store.open_links_and_pending() {
                Ok(pair) => pair,
                Err(e) => {
                    tracing::warn!("flow: reading board links for Jira map {} failed: {e:#}", map.key);
                    return None;
                }
            };
            let cap_free = match self.map_cap_free(&map, &runs, &open_links, &pending, own).await {
                Ok(n) => n,
                Err(e) => {
                    tracing::warn!("flow: checking free slots for Jira map {} failed: {e:#}", map.key);
                    return None;
                }
            };
            let snapshot =
                Snapshot { runs: &runs, open_links: &open_links, pending: &pending, unrouted: Some(&unrouted) };
            let (plan, free) = self.plan_map_in(&graph, None, slots, cap_free, &snapshot, cfg.serialize_file_conflicts);
            let complete = map_read_in_full(&graph);
            let preview = map_preview_of(graph.clone(), map.clone(), slots, free, plan);
            if !complete
                || !preview.start.is_empty()
                || !preview.wait.is_empty()
                || preview.skipped.iter().any(|e| e.reason == Some("unrouted"))
            {
                Some(EpicLaunch::MapOffer { preview: Box::new(preview), complete })
            } else {
                None
            }
        };
        match deadline {
            Some(at) => match tokio::time::timeout_at(at, plan_work).await {
                Ok(res) => res,
                Err(_) => {
                    if graph.children.is_empty() && map_read_in_full(&graph) {
                        return None;
                    }
                    tracing::warn!("flow: planning Jira map {} ran past the preview budget", map.key);
                    let slots = self.run_slots(&cfg, None).unwrap_or(1);
                    let mut preview = map_preview_of(
                        graph,
                        map,
                        slots,
                        0,
                        MapPlan { start: Vec::new(), wait: Vec::new(), skipped: Vec::new() },
                    );
                    preview.membership_confirmed = false;
                    if preview.verdict == Verdict::Complete {
                        preview.verdict = Verdict::Partial;
                    }
                    let msg = "Checking live board capacity timed out; preview and retry before starting.".to_string();
                    if !preview.missing.contains(&msg) {
                        preview.missing.push(msg);
                    }
                    Some(EpicLaunch::MapOffer { preview: Box::new(preview), complete: false })
                }
            },
            None => plan_work.await,
        }
    }

    pub(crate) async fn map_cap_free(
        &self,
        map: &JiraRef,
        runs: &[FlowRun],
        open_links: &[Link],
        pending: &[Pending],
        own: Own<'_>,
    ) -> Result<usize> {
        let mut watch = self.run_watch()?;
        watch.maps.insert(map.clone());
        let cfg = self.config();
        let idle = self.idle_tickets(&cfg, open_links, pending);
        let counts = self.slot_counts_in(own, &watch, open_links, pending, &idle)?;
        let mut cap_free = Self::room_left(&cfg, &counts);
        if runs.iter().any(|r| r.state == RunState::Active && r.map().is_none()) {
            let view = self.flow_view_on(open_links, pending).await?;
            let mut chosen = HashSet::new();
            cap_free =
                plan_active_runs(runs, &view, cap_free, usize::MAX, view.conflicts.as_ref(), &mut chosen).cap_free;
        }
        Ok(cap_free)
    }

    pub(crate) fn plan_map_in(
        &self,
        graph: &JiraMapGraph,
        run: Option<&FlowRun>,
        slots: usize,
        cap_free: usize,
        at: &Snapshot<'_>,
        serialize: bool,
    ) -> (MapPlan, usize) {
        let ticketed = self.ticketed_jira(at.open_links, at.pending);
        let others = at.runs.iter().filter(|r| run.is_none_or(|own| own.seq != r.seq));
        let in_run: HashSet<JiraRef> = others.flat_map(FlowRun::held_jira).collect();
        let members = run.map(|r| r.jira.as_slice());
        let busy = match members {
            Some(members) => members.iter().filter(|m| ticketed.contains(&m.id()) || m.intent.is_some()).count(),
            None => graph.children.iter().filter(|c| ticketed.contains(&MapMember::of(c).id())).count(),
        };
        let room = slots.saturating_sub(busy).min(cap_free);
        let config = self.config();
        let trackers = &config.trackers;
        let inputs = MapInputs {
            ticketed: &ticketed,
            in_run: &in_run,
            members,
            unrouted: at.unrouted,
            room,
            serialize,
            trackers,
        };
        (plan_map(graph, inputs), room)
    }

    pub(crate) fn run_card_is_map(&self, rc: &RunCard, map: &JiraRef) -> bool {
        match (&rc.site, &rc.key) {
            (Some(site), Some(key)) => ticket_ref(&JiraRef { site: site.clone(), key: key.clone() }) == *map,
            _ => self.jira_ticket(&rc.epic).as_ref() == Some(map),
        }
    }

    pub(crate) fn last_map_graph(&self, run: &FlowRun) -> Option<JiraMapGraph> {
        self.map_reads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&run.seq)
            .map(|(_, g)| g.clone())
            .or_else(|| self.persisted_map_graph(run))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn map_cancel_outcomes(
        &self,
        run: &FlowRun,
        _map: &JiraRef,
        fresh_read: Option<&MapRead>,
        display_graph: Option<&JiraMapGraph>,
        open_links: &[Link],
        pending: &[Pending],
    ) -> Vec<MapOutcome> {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum CancelLive {
            None,
            ConfirmedOpen,
            UnsentReservation,
            DispatchUnconfirmed,
        }
        let config = self.config();
        let trackers = &config.trackers;
        let fresh_by_id: HashMap<JiraRef, &MapChild> = fresh_read
            .map(|r| r.graph.children.iter().map(|c| (MapMember::of(c).id(), c)).collect())
            .unwrap_or_default();
        let display_by_id: HashMap<JiraRef, &MapChild> =
            display_graph.map(|g| g.children.iter().map(|c| (MapMember::of(c).id(), c)).collect()).unwrap_or_default();
        let fresh_full = fresh_read.is_some_and(|r| map_read_in_full(&r.graph));
        let open_link_ids: HashSet<JiraRef> = open_links
            .iter()
            .filter(|l| !l.closed && l.parent == BOARD)
            .filter_map(|l| self.jira_ticket(l.identity.issue.as_deref().unwrap_or(&l.label)))
            .collect();
        let mut pending_by_id: HashMap<JiraRef, Vec<&Pending>> = HashMap::new();
        for p in pending.iter().filter(|p| p.parent == BOARD) {
            if let Some(id) = self.jira_ticket(p.identity.issue.as_deref().unwrap_or(&p.label)) {
                pending_by_id.entry(id).or_default().push(p);
            }
        }
        let live_state = |m: &MapMember, id: &JiraRef| -> CancelLive {
            if open_link_ids.contains(id) {
                return CancelLive::ConfirmedOpen;
            }
            let rows = pending_by_id.get(id).map(Vec::as_slice).unwrap_or_default();
            if rows.iter().any(|p| p.thread.is_some()) {
                return CancelLive::ConfirmedOpen;
            }
            if m.intent.as_ref().is_some_and(|i| i.dispatched)
                || rows.iter().any(|p| !p.launch.awaiting_post && p.launch.stage != Some(LaunchStage::Preparing))
            {
                return CancelLive::DispatchUnconfirmed;
            }
            if m.intent.is_some() || !rows.is_empty() {
                return CancelLive::UnsentReservation;
            }
            CancelLive::None
        };
        let last_obs = |c: Option<&MapChild>, graph: Option<&JiraMapGraph>| -> Option<String> {
            let st = child_status_name(c)?;
            let at = c
                .and_then(|c| c.read.fetched_at.as_deref())
                .or_else(|| graph.and_then(|g| g.read.fetched_at.as_deref()));
            Some(match at {
                Some(ts) => format!("{st} at {ts}"),
                None => st.to_string(),
            })
        };
        let live_tail = |live: CancelLive| -> Option<&'static str> {
            match live {
                CancelLive::ConfirmedOpen => Some("ticket still running (left open)"),
                CancelLive::DispatchUnconfirmed => Some("launch outcome unconfirmed (dispatch was in flight)"),
                CancelLive::UnsentReservation => Some("unsent launch reservation cancelled before dispatch"),
                CancelLive::None => None,
            }
        };
        let mut out: Vec<MapOutcome> = run
            .jira
            .iter()
            .map(|m| {
                let id = m.id();
                let live = live_state(m, &id);
                let fresh_child = fresh_by_id
                    .get(&id)
                    .copied()
                    .filter(|c| c.read.verdict == Verdict::Complete && c.read.gaps.is_empty());
                let outcome = if let (Some(read), Some(c)) = (fresh_read, fresh_child) {
                    let obs = last_obs(Some(c), Some(&read.graph));
                    let post_close_fresh = !m.launched || live != CancelLive::None || member_fresh_for_stall(m, Some(c));
                    if !post_close_fresh {
                        match obs {
                            Some(o) => {
                                format!("ticket closed (Jira status unverified after close; last observed: {o})")
                            }
                            None => "ticket closed (Jira status unverified after close)".to_string(),
                        }
                    } else {
                        match map_child_outcome(c, trackers) {
                            Outcome::Delivered => {
                                let base = match obs {
                                    Some(o) => format!("delivered in Jira (last observed: {o})"),
                                    None => "delivered in Jira".to_string(),
                                };
                                match live_tail(live) {
                                    Some(t) => format!("{base}; {t}"),
                                    None => base,
                                }
                            }
                            Outcome::Dropped => {
                                let base = match obs {
                                    Some(o) => format!("dropped in Jira (last observed: {o})"),
                                    None => "dropped in Jira".to_string(),
                                };
                                match live_tail(live) {
                                    Some(t) => format!("{base}; {t}"),
                                    None => base,
                                }
                            }
                            Outcome::Open if live == CancelLive::ConfirmedOpen => match obs {
                                Some(o) => format!("ticket still running (left open; Jira last observed: {o})"),
                                None => "ticket still running (left open)".to_string(),
                            },
                            Outcome::Open if live == CancelLive::DispatchUnconfirmed => match obs {
                                Some(o) => format!(
                                    "launch outcome unconfirmed (dispatch was in flight; Jira last observed: {o})"
                                ),
                                None => "launch outcome unconfirmed (dispatch was in flight)".to_string(),
                            },
                            Outcome::Open if live == CancelLive::UnsentReservation => match obs {
                                Some(o) => format!(
                                    "not launched (unsent reservation cancelled before dispatch; Jira last observed: {o})"
                                ),
                                None => "not launched (unsent reservation cancelled before dispatch)".to_string(),
                            },
                            Outcome::Open if m.dropped => match obs {
                                Some(o) => format!("dropped from the run by hand (Jira last observed: {o})"),
                                None => "dropped from the run by hand".to_string(),
                            },
                            Outcome::Open if m.failed.is_some() => {
                                format!("launch failed: {}", m.failed.as_deref().unwrap_or_default())
                            }
                            Outcome::Open if m.launched => {
                                if read.fresh_for_stall(run, &id) {
                                    match obs {
                                        Some(o) => format!("stalled (ticket closed; Jira last observed: {o})"),
                                        None => "stalled (ticket closed while still open in Jira)".to_string(),
                                    }
                                } else {
                                    match obs {
                                        Some(o) => {
                                            format!(
                                                "ticket closed (Jira status unverified after close; last observed: {o})"
                                            )
                                        }
                                        None => "ticket closed (Jira status unverified after close)".to_string(),
                                    }
                                }
                            }
                            Outcome::Open => match obs {
                                Some(o) => format!("not launched (left the flow; Jira last observed: {o})"),
                                None => "not launched (left the flow)".to_string(),
                            },
                        }
                    }
                } else if fresh_full && !fresh_by_id.contains_key(&id) {
                    if live == CancelLive::ConfirmedOpen {
                        "ticket still running (left open; no longer in the map in Jira)".to_string()
                    } else if live == CancelLive::DispatchUnconfirmed {
                        "launch outcome unconfirmed (dispatch was in flight; no longer in the map in Jira)".to_string()
                    } else if live == CancelLive::UnsentReservation {
                        "not launched (unsent reservation cancelled before dispatch; no longer in the map in Jira)"
                            .to_string()
                    } else if m.dropped {
                        "dropped from the run by hand (no longer in the map in Jira)".to_string()
                    } else if let Some(failed) = &m.failed {
                        format!("left the map in Jira after launch failed ({failed})")
                    } else {
                        "left the map in Jira".to_string()
                    }
                } else {
                    let display_child = display_by_id.get(&id).copied();
                    let obs = last_obs(display_child, display_graph);
                    if live == CancelLive::ConfirmedOpen {
                        match obs {
                            Some(o) => {
                                format!("ticket still running (left open; Jira unverified; last observed: {o})")
                            }
                            None => "ticket still running (left open; Jira status unknown)".to_string(),
                        }
                    } else if live == CancelLive::DispatchUnconfirmed {
                        match obs {
                            Some(o) => format!(
                                "launch outcome unconfirmed (dispatch was in flight; Jira unverified; last observed: {o})"
                            ),
                            None => {
                                "launch outcome unconfirmed (dispatch was in flight; Jira status unknown)".to_string()
                            }
                        }
                    } else if live == CancelLive::UnsentReservation {
                        match obs {
                            Some(o) => format!(
                                "not launched (unsent reservation cancelled before dispatch; Jira unverified; last observed: {o})"
                            ),
                            None => {
                                "not launched (unsent reservation cancelled before dispatch; Jira status unknown)"
                                    .to_string()
                            }
                        }
                    } else if m.dropped {
                        match obs {
                            Some(o) => format!("dropped from the run by hand (Jira unverified; last observed: {o})"),
                            None => "dropped from the run by hand (Jira status unknown)".to_string(),
                        }
                    } else if let Some(failed) = &m.failed {
                        format!("launch failed: {failed}")
                    } else if m.launched {
                        match obs {
                            Some(o) => format!("ticket closed (Jira status unverified; last observed: {o})"),
                            None => "ticket closed (Jira status unknown)".to_string(),
                        }
                    } else {
                        match obs {
                            Some(o) => format!("not launched (left the flow; Jira unverified; last observed: {o})"),
                            None => "not launched (left the flow; Jira status unknown)".to_string(),
                        }
                    }
                };
                MapOutcome { site: id.site, key: id.key, outcome }
            })
            .collect();
        for removed in &run.map_removed {
            let rid = ticket_ref(&JiraRef { site: removed.site.clone(), key: removed.key.clone() });
            if !out.iter().any(|o| ticket_ref(&JiraRef { site: o.site.clone(), key: o.key.clone() }) == rid) {
                out.push(removed.clone());
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn map_cancel_exclusions(
        &self,
        run: &FlowRun,
        map: &JiraRef,
        fresh_read: Option<&MapRead>,
        display_graph: Option<&JiraMapGraph>,
        all_runs: &[FlowRun],
        open_links: &[Link],
        pending: &[Pending],
    ) -> Vec<String> {
        let member_ids: HashSet<JiraRef> = run.jira.iter().map(MapMember::id).collect();
        let snapshot = Snapshot { runs: all_runs, open_links, pending, unrouted: None };
        let collect_from = |graph: &JiraMapGraph, unverified: bool| -> Vec<String> {
            let (plan, _) = self.plan_map_in(graph, Some(run), run.slots, 0, &snapshot, false);
            let tag = if unverified { "; unverified last-observed" } else { "" };
            let mut out: Vec<String> = plan
                .skipped
                .iter()
                .filter_map(|e| {
                    let id = entry_id(e);
                    if member_ids.contains(&id) {
                        return None;
                    }
                    let kind = excluded_reason_label(e.reason);
                    Some(format!("{} ({kind}{tag}): {}", display_key(map, &id), e.why))
                })
                .collect();
            for d in &graph.diagnostics {
                if d.kind == Problem::Ambiguous && d.issue.as_ref().is_some_and(|i| ticket_ref(i) == *map) {
                    out.push(format!("{} (ambiguous reference{tag}): {}", map.key, d.detail));
                }
            }
            out
        };
        if let Some(read) = fresh_read
            && map_read_in_full(&read.graph)
        {
            return collect_from(&read.graph, false);
        }
        let mut out = match fresh_read.map(|r| &r.graph).or(display_graph) {
            Some(graph) => collect_from(graph, true),
            None => Vec::new(),
        };
        out.push(format!(
            "map {} membership was not freshly read in full at cancel time; preview {} in Jira to verify all outside \
             or unconfirmed children before closing",
            map.key, map.key
        ));
        out
    }

    fn open_jira_read_requests(&self) -> HashSet<JiraRef> {
        self.store
            .jira_requests()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.kind() == JiraKind::Read)
            .map(|r| ticket_ref(&JiraRef { site: r.site, key: r.key }))
            .collect()
    }

    fn watcher_binding_key(l: &Link) -> String {
        format!("{}#{}", l.child, l.binding)
    }

    pub(crate) fn watches_map(&self, l: &Link, map: &JiraRef) -> bool {
        !l.closed
            && l.parent == BOARD
            && self.jira_ticket(l.identity.issue.as_deref().unwrap_or(&l.label)).as_ref() == Some(map)
    }

    fn live_map_watchers<'a>(&self, open_links: &'a [Link], map: &JiraRef) -> Vec<&'a Link> {
        let mut out: Vec<&Link> = open_links.iter().filter(|l| self.watches_map(l, map)).collect();
        out.sort_by(|a, b| a.child.cmp(&b.child));
        out
    }

    #[allow(clippy::too_many_arguments)]
    async fn deliver_map_decisions(
        &self,
        seq: i64,
        map: &JiraRef,
        decisions: &[MapDecision],
        resolved: &[String],
        expected_control: u64,
        expected_approvals: u32,
        expected_ticket: u64,
        expected_generation: Option<u64>,
        require_still_failed: bool,
    ) -> Result<()> {
        let now = self.now();
        let reply_cap = self.config().reply_cap;
        let target_map = crate::store::map_target_id(map);
        let (queued, changed) = self.store.flow_run_tell_map(
            seq,
            &now,
            |body, handle| {
                format!(
                    "{}\n{}",
                    crate::wf::header("reply", BOARD, handle, None),
                    crate::wf::capped(body, handle, reply_cap)
                )
            },
            |ctx| {
                let mut latest: FlowRun = serde_json::from_str(ctx.run_raw)?;
                latest.seq = seq;
                if latest.state != RunState::Active
                    || latest.control_epoch != expected_control
                    || latest.approvals != expected_approvals
                {
                    return Ok(None);
                }
                if let Some(want_gen) = expected_generation {
                    if ctx.refresh_gen != Some(want_gen) || latest.ticket_epoch != expected_ticket {
                        return Ok(None);
                    }
                } else if !require_still_failed && (latest.ticket_epoch != expected_ticket || ctx.refresh_gen.is_some())
                {
                    return Ok(None);
                }
                let watchers = self.live_map_watchers(ctx.open_links, map);
                let live_keys: HashSet<String> = watchers.iter().map(|l| Self::watcher_binding_key(l)).collect();
                let mut mutated = false;
                let before_len = latest.map_notices.len();
                latest.map_notices.retain(|wk, _| live_keys.contains(wk));
                if latest.map_notices.len() != before_len {
                    mutated = true;
                }
                for by_child in latest.map_notices.values_mut() {
                    for k in resolved {
                        if by_child.remove(k).is_some() {
                            mutated = true;
                        }
                    }
                }
                let still_failed: HashSet<String> = if require_still_failed {
                    latest
                        .jira
                        .iter()
                        .filter(|m| m.failed.is_some() && !m.dropped && !m.launched)
                        .map(|m| notice_key(&m.id()))
                        .collect()
                } else {
                    HashSet::new()
                };
                let mut tells: Vec<MapTell> = Vec::new();
                for l in &watchers {
                    let wk = Self::watcher_binding_key(l);
                    let mut per_watcher: Vec<MapDecision> = Vec::new();
                    for d in decisions {
                        if d.signature == "stalled" && latest.ticket_epoch != expected_ticket {
                            continue;
                        }
                        if require_still_failed && !still_failed.contains(&d.notice_key) {
                            continue;
                        }
                        let already = latest
                            .map_notices
                            .get(&wk)
                            .and_then(|by_child| by_child.get(&d.notice_key))
                            .is_some_and(|sigs| sigs.contains(&d.signature));
                        if !already {
                            per_watcher.push(d.clone());
                        }
                    }
                    if per_watcher.is_empty() {
                        continue;
                    }
                    let body = map_decisions_body(&latest, &map.key, &per_watcher);
                    let sigs: Vec<(&str, &str)> =
                        per_watcher.iter().map(|d| (d.notice_key.as_str(), d.signature.as_str())).collect();
                    let decision_meta =
                        Some(json!({ "seq": seq, "watcher": wk, "sigs": sigs, "cloudChecked": true }).to_string());
                    tells.push(MapTell {
                        to: l.child.clone(),
                        binding: l.binding,
                        target_map: target_map.clone(),
                        body,
                        map_terminal_seq: None,
                        map_report_replacement: None,
                        decision_meta,
                    });
                    let by_child = latest.map_notices.entry(wk).or_default();
                    for d in &per_watcher {
                        let sigs = by_child.entry(d.notice_key.clone()).or_default();
                        if !sigs.contains(&d.signature) {
                            sigs.push(d.signature.clone());
                            mutated = true;
                        }
                    }
                }
                latest.map_notices.retain(|_, by_child| !by_child.is_empty());
                if !mutated && tells.is_empty() {
                    return Ok(None);
                }
                let next_data = mutated.then(|| serde_json::to_string(&latest)).transpose()?;
                Ok(Some((next_data, tells)))
            },
        )?;
        if changed {
            self.changed();
        }
        for (to, handle) in queued {
            if let Err(e) = self.deliver_queued(&to, &handle).await {
                tracing::warn!("flow: delivering map decision to {to} failed (kept in outbox): {e:#}");
            }
        }
        Ok(())
    }

    pub(crate) async fn deliver_map_unheard(&self, seq: i64, map: &JiraRef) -> Result<Vec<String>> {
        let now = self.now();
        let reply_cap = self.config().reply_cap;
        let target_map = crate::store::map_target_id(map);
        let (queued, changed) = self.store.flow_run_tell_map(
            seq,
            &now,
            |body, handle| {
                format!(
                    "{}\n{}",
                    crate::wf::header("reply", BOARD, handle, None),
                    crate::wf::capped(body, handle, reply_cap)
                )
            },
            |ctx| {
                let mut latest: FlowRun = serde_json::from_str(ctx.run_raw)?;
                latest.seq = seq;
                if !latest.unheard || !matches!(latest.state, RunState::Done | RunState::Cancelled) {
                    return Ok(None);
                }
                let pending_keys: HashSet<String> = ctx
                    .pending_terminal
                    .iter()
                    .filter_map(|(to, b)| b.map(|binding| format!("{to}#{binding}")))
                    .collect();
                let watchers = self.live_map_watchers(ctx.open_links, map);
                let replacement: Option<MapReplacement> = ctx.later_runs.iter().find_map(|(lseq, lraw)| {
                    let mut r: FlowRun = serde_json::from_str(lraw).ok()?;
                    r.seq = *lseq;
                    if r.map().as_ref() != Some(map) {
                        return None;
                    }
                    if r.holds() {
                        Some(MapReplacement::Open { id: r.id() })
                    } else {
                        let state = match r.state {
                            RunState::Done => "done",
                            RunState::Cancelled => "cancelled",
                            _ => "ended",
                        }
                        .to_string();
                        Some(MapReplacement::Ended { id: r.id(), state })
                    }
                });
                let body = match latest.state {
                    RunState::Done => map_finished_body(
                        &latest,
                        &map.key,
                        &latest.map_outcomes,
                        &latest.map_excluded,
                        replacement.as_ref(),
                    ),
                    RunState::Cancelled => map_cancelled_body(
                        &latest,
                        &map.key,
                        &latest.map_outcomes,
                        &latest.map_excluded,
                        replacement.as_ref(),
                    ),
                    _ => return Ok(None),
                };
                let mut tells: Vec<MapTell> = Vec::new();
                for l in watchers {
                    let wk = Self::watcher_binding_key(l);
                    if pending_keys.contains(&wk) {
                        continue;
                    }
                    tells.push(MapTell {
                        to: l.child.clone(),
                        binding: l.binding,
                        target_map: target_map.clone(),
                        body: body.clone(),
                        map_terminal_seq: Some(seq),
                        map_report_replacement: replacement.clone(),
                        decision_meta: None,
                    });
                }
                if tells.is_empty() {
                    return Ok(None);
                }
                Ok(Some((None, tells)))
            },
        )?;
        if changed {
            self.changed();
        }
        let mut told = Vec::new();
        for (to, handle) in queued {
            told.push(to.clone());
            if let Err(e) = self.deliver_queued(&to, &handle).await {
                tracing::warn!("flow: delivering map report to {to} failed (kept in outbox): {e:#}");
            }
        }
        Ok(told)
    }

    pub(crate) async fn deliver_unheard_map_runs(&self) -> Result<()> {
        let runs = self.flow_runs()?;
        for run in runs {
            if !run.unheard || !matches!(run.state, RunState::Done | RunState::Cancelled) {
                continue;
            }
            let Some(map) = run.map() else { continue };
            self.deliver_map_unheard(run.seq, &map).await?;
        }
        Ok(())
    }

    pub(crate) async fn tell_map_launch_failures(&self, run_seqs: &[i64]) -> Result<()> {
        if run_seqs.is_empty() {
            return Ok(());
        }
        let mut seqs: Vec<i64> = run_seqs.to_vec();
        seqs.sort_unstable();
        seqs.dedup();
        for seq in seqs {
            let Ok(run) = self.find_run(&format!("run-{seq}")) else { continue };
            if run.state != RunState::Active {
                continue;
            }
            let Some(map) = run.map() else { continue };
            let decisions: Vec<MapDecision> = run
                .jira
                .iter()
                .filter_map(|m| {
                    let failed = m.failed.as_deref()?;
                    let id = m.id();
                    Some(MapDecision {
                        notice_key: notice_key(&id),
                        display_key: display_key(&map, &id),
                        signature: "launchFailed".to_string(),
                        kind: "launch failed",
                        why: format!("Its launch failed, so the run leaves it out: {failed}"),
                        hint: Some("Ask the user whether to retry (wf.flow.retry) or drop (wf.flow.drop) it."),
                    })
                })
                .collect();
            self.deliver_map_decisions(
                run.seq,
                &map,
                &decisions,
                &[],
                run.control_epoch,
                run.approvals,
                run.ticket_epoch,
                None,
                true,
            )
            .await?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn tell_map_start_decisions(
        &self,
        run_id: &str,
        graph: &JiraMapGraph,
        unrouted: &HashMap<JiraRef, String>,
        serialize: bool,
        expected_control: u64,
        expected_approvals: u32,
        expected_ticket: u64,
        expected_generation: Option<u64>,
    ) -> Result<()> {
        let run = self.find_run(run_id)?;
        if run.state != RunState::Active
            || run.control_epoch != expected_control
            || run.approvals != expected_approvals
            || run.ticket_epoch != expected_ticket
        {
            return Ok(());
        }
        let Some(map) = run.map() else { return Ok(()) };
        let runs = self.flow_runs()?;
        let (open_links, pending) = self.store.open_links_and_pending()?;
        let ticketed = self.ticketed_jira(&open_links, &pending);
        let open_jira_reqs = self.open_jira_read_requests();
        let snapshot = Snapshot { runs: &runs, open_links: &open_links, pending: &pending, unrouted: Some(unrouted) };
        let (plan, _) = self.plan_map_in(graph, Some(&run), run.slots, 0, &snapshot, serialize);
        let (decisions, resolved) =
            collect_map_decisions(&run, &map, graph, &plan, &ticketed, &open_jira_reqs, |_| false);
        self.deliver_map_decisions(
            run.seq,
            &map,
            &decisions,
            &resolved,
            expected_control,
            expected_approvals,
            expected_ticket,
            expected_generation,
            false,
        )
        .await
    }

    pub(crate) async fn map_start(
        &self,
        raw: &str,
        slots: Option<usize>,
        approved: Option<&str>,
        project: Option<&str>,
        card: Option<RunCardClaim>,
    ) -> Result<Value> {
        let cfg = self.run_config()?;
        let slots = self.run_slots(&cfg, slots)?;
        let Some(approved) = approved.map(str::trim).filter(|m| !m.is_empty()) else {
            bail!(
                "a Jira map run starts only from its preview: pass the membership wf.flow.preview returned for \
                 {raw:?}"
            );
        };
        let card_seq = card.as_ref().map(|c| c.seq);
        let (selected_project, projects) = match card.as_ref().and_then(|c| c.project_id.as_deref()) {
            Some(id) => {
                let (id, projects) = self.resolve_map_project_id(id).await?;
                (Some(id), projects)
            }
            None => match self.resolve_map_project(project).await? {
                Some((id, projects)) => (Some(id), projects),
                None => (None, self.projects().await.unwrap_or_default()),
            },
        };
        let before_runs = self.flow_runs()?;
        let max_seq_before = before_runs.iter().map(|r| r.seq).max().unwrap_or(0);
        let before: HashMap<JiraRef, (i64, RunState, u64, u32, u64)> = before_runs
            .into_iter()
            .filter(FlowRun::holds)
            .filter_map(|r| r.map().map(|m| (m, (r.seq, r.state, r.control_epoch, r.approvals, r.ticket_epoch))))
            .collect();
        let epoch = self.map_refresh.epoch();
        let generation = self.store.next_map_refresh_gen().ok().filter(|g| *g > 0);
        let read_at = tokio::time::Instant::now();
        let read_at_secs = self.clock.now().as_second();
        let open = self.ticketed_now()?;
        let (mut graph, map) = self.read_map(raw).await?;
        let approved_jira = self.approved_jira(&map)?;
        self.recheck_missing(&mut graph, &map, &approved_jira, None, None).await;
        read_in_full(&graph, &map, &self.config().trackers)?;
        let held = self.flow_lock.lock().await;
        self.hold_open_run(&mut graph, &map)?;
        let fingerprint = membership(&map, &graph.children);
        if fingerprint != approved {
            bail!(
                "Jira map {} gained or lost children since its preview, so no run started; preview it again and \
                 start it with the new membership",
                map.key
            );
        }
        let runs = self.flow_runs()?;
        let target = RunTarget::Map { site: map.site.clone(), key: map.key.clone() };
        let existing = runs.iter().find(|r| r.holds() && r.map().as_ref() == Some(&map)).cloned();
        let prev = before.get(&map).copied();
        if let Some((prev_seq, prev_state, prev_control, prev_approvals, _)) = prev {
            let Some(run) = &existing else {
                bail!(
                    "flow run run-{prev_seq} for {target} was cancelled or finished while reading Jira; preview and \
                     start it again"
                );
            };
            if run.seq != prev_seq {
                bail!(
                    "flow run run-{prev_seq} for {target} was replaced by {} while reading Jira; preview and start it \
                     again",
                    run.id()
                );
            }
            if prev_state != run.state || prev_control != run.control_epoch {
                bail!(
                    "flow run {} for {target} was paused, resumed, or changed while reading Jira; preview and start it \
                     again",
                    run.id()
                );
            }
            if prev_approvals != run.approvals && run.membership.as_deref() != Some(fingerprint.as_str()) {
                bail!(
                    "another start approved a different membership for {target} while this one read Jira, so no run \
                     started; preview it again and start it with that preview's membership"
                );
            }
        } else if let Some(run) = &existing {
            if run.control_epoch > 0 {
                bail!("flow run {} for {target} changed while reading Jira; preview and start it again", run.id());
            }
            if run.membership.as_deref() != Some(fingerprint.as_str()) {
                bail!(
                    "another start approved a different membership for {target} while this one read Jira, so no run \
                     started; preview it again and start it with that preview's membership"
                );
            }
        } else if runs.iter().any(|r| r.map().as_ref() == Some(&map) && r.seq > max_seq_before) {
            bail!(
                "flow run for {target} was started and cancelled or finished while reading Jira; preview and start it \
                 again"
            );
        }
        if let Some(run) = &existing
            && let (Some(run_proj), Some(req_proj)) = (run.project.as_deref(), selected_project.as_deref())
            && run_proj != req_proj
        {
            bail!(
                "flow run {} for {} is already pinned to T3 project {run_proj:?}, not {req_proj:?}",
                run.id(),
                map.key
            );
        }
        let reused = existing.is_some();
        let observed = existing.as_ref().map(|r| (r.state, r.control_epoch, r.approvals, r.membership.clone()));
        let now = self.now();
        let mut run = existing.unwrap_or_else(|| FlowRun {
            seq: 0,
            target: target.clone(),
            epic_node: None,
            live: None,
            members: Vec::new(),
            opted_in: Vec::new(),
            label: None,
            nested: Vec::new(),
            within: Default::default(),
            told: Vec::new(),
            warned: Vec::new(),
            running: Vec::new(),
            tracked: Default::default(),
            unplaced: HashSet::new(),
            unsure: HashSet::new(),
            unheard: false,
            skipped: Vec::new(),
            jira: Vec::new(),
            membership: None,
            project: selected_project.clone(),
            approvals: 0,
            control_epoch: 0,
            ticket_epoch: 0,
            map_notices: BTreeMap::new(),
            map_outcomes: Vec::new(),
            map_excluded: Vec::new(),
            map_removed: Vec::new(),
            map_report_handles: Vec::new(),
            slots,
            state: RunState::Active,
            started_at: now.clone(),
            updated_at: now.clone(),
            finished_at: None,
        });
        let mut changed = false;
        if run.project.is_none() && selected_project.is_some() {
            run.project = selected_project.clone();
            changed = true;
        }
        let others: HashSet<JiraRef> = runs.iter().filter(|r| r.seq != run.seq).flat_map(FlowRun::held_jira).collect();
        changed |= run.approve(&graph, fingerprint.clone(), &others);
        let unrouted = self.map_unrouted_in(&graph, &map, run.project.as_deref(), &projects);
        let (open_links, pending) = self.store.open_links_and_pending()?;
        let open_threads = self.open_board_jira_threads(&open_links, &pending);
        for m in &mut run.jira {
            if m.intent.is_none()
                && let Some(thread) = open_threads.get(&m.id())
                && (!m.launched
                    || m.thread.as_deref() != Some(thread.as_str())
                    || m.failed.is_some()
                    || m.dropped
                    || m.closed_at.is_some())
            {
                m.launched = true;
                m.thread = Some(thread.clone());
                m.failed = None;
                m.dropped = false;
                m.closed_at = None;
                changed = true;
            }
        }
        if changed {
            run.touch(now);
        }
        let cap_free = self.map_cap_free(&map, &runs, &open_links, &pending, Own::default()).await?;
        let snapshot = Snapshot { runs: &runs, open_links: &open_links, pending: &pending, unrouted: Some(&unrouted) };
        let (plan, free) =
            self.plan_map_in(&graph, Some(&run), run.slots, cap_free, &snapshot, cfg.serialize_file_conflicts);
        if !reused && plan.start.is_empty() && plan.wait.is_empty() {
            let why = map_nothing_left_why(&plan.skipped);
            let mut closed = false;
            if let (Some(seq), Some(spent)) = (card_seq, map_spent(&graph, &plan)) {
                let _g = self.lock.lock().await;
                closed = self.close_spent_run_card(seq, None, &spent).await?;
            }
            let tail = if closed { "; its run card is closed" } else { "" };
            bail!("nothing to run: every child of {target} is skipped ({why}){tail}");
        }
        let card_answer_prefix = format!("answered: {START_RUN}");
        let card_answer_now = self.now();
        let reply_cap = self.config().reply_cap;
        let format_wake = |body: &str, handle: &str| {
            format!(
                "{}\n{}",
                crate::wf::header("reply", BOARD, handle, None),
                crate::wf::capped(body, handle, reply_cap)
            )
        };
        let matches_watcher = |l: &Link| self.watches_map(l, &map);
        let start_queued: Vec<(String, String)>;
        if !reused {
            let saved = self.store.flow_run_add_map(
                &serde_json::to_string(&run)?,
                &map,
                max_seq_before,
                card_seq,
                &card_answer_prefix,
                &card_answer_now,
                |rc| self.run_card_is_map(rc, &map),
                matches_watcher,
                |seq| {
                    let mut started = run.clone();
                    started.seq = seq;
                    map_started_body(&started, &map.key)
                },
                format_wake,
            )?;
            match saved {
                crate::store::MapStartSave::Saved { seq, queued, cards_resolved } => {
                    run.seq = seq;
                    start_queued = queued;
                    if card_seq.is_some() || cards_resolved || !start_queued.is_empty() {
                        self.changed();
                    }
                    self.flow_event(&format!(
                        "Flow run {} started for {target}: {} children",
                        run.id(),
                        run.jira.len()
                    ));
                }
                crate::store::MapStartSave::CardAnswered => {
                    bail!("the run card was already answered, so no run started");
                }
                crate::store::MapStartSave::Stale => {
                    bail!(
                        "flow run for {target} was started, cancelled, or changed while starting; preview and start it \
                         again"
                    );
                }
            }
        } else {
            let Some((obs_state, obs_control, obs_approvals, obs_membership)) = observed else {
                unreachable!("reused implies observed")
            };
            let edit_now = self.now();
            let reuse_note = format!("answered: {START_RUN} ({})", run.id());
            let mut updated: Option<FlowRun> = None;
            let mut skipped_by_peer: Option<String> = None;
            let saved = self.store.flow_run_edit_map_with_card(
                run.seq,
                &map,
                card_seq,
                &reuse_note,
                &card_answer_now,
                |rc| self.run_card_is_map(rc, &map),
                matches_watcher,
                |latest_raw| {
                    let mut latest: FlowRun = serde_json::from_str(latest_raw)?;
                    latest.seq = run.seq;
                    Ok(map_started_body(&latest, &map.key))
                },
                format_wake,
                |raw| {
                    let mut latest: FlowRun = serde_json::from_str(raw)?;
                    latest.seq = run.seq;
                    if !latest.holds() {
                        skipped_by_peer = Some(format!(
                            "flow run {} for {target} was cancelled or finished while starting",
                            latest.id()
                        ));
                        return Ok(crate::store::MapEditDecision::Reject);
                    }
                    if latest.control_epoch != obs_control || latest.state != obs_state {
                        skipped_by_peer = Some(format!(
                            "flow run {} for {target} was paused, resumed, or changed while starting",
                            latest.id()
                        ));
                        return Ok(crate::store::MapEditDecision::Reject);
                    }
                    if latest.approvals != obs_approvals && latest.membership != obs_membership {
                        skipped_by_peer = Some(format!(
                            "another start approved a different membership for {target} while this one started; preview it again"
                        ));
                        return Ok(crate::store::MapEditDecision::Reject);
                    }
                    if let (Some(run_proj), Some(req_proj)) = (latest.project.as_deref(), selected_project.as_deref())
                        && run_proj != req_proj
                    {
                        skipped_by_peer = Some(format!(
                            "flow run {} for {} is already pinned to T3 project {run_proj:?}, not {req_proj:?}",
                            latest.id(),
                            map.key
                        ));
                        return Ok(crate::store::MapEditDecision::Reject);
                    }
                    let mut mutated = false;
                    if latest.project.is_none() && selected_project.is_some() {
                        latest.project = selected_project.clone();
                        mutated = true;
                    }
                    mutated |= latest.approve(&graph, fingerprint.clone(), &others);
                    for m in &mut latest.jira {
                        if m.intent.is_none()
                            && let Some(thread) = open_threads.get(&m.id())
                            && (!m.launched
                                || m.thread.as_deref() != Some(thread.as_str())
                                || m.failed.is_some()
                                || m.dropped
                                || m.closed_at.is_some())
                        {
                            m.launched = true;
                            m.thread = Some(thread.clone());
                            m.failed = None;
                            m.dropped = false;
                            m.closed_at = None;
                            mutated = true;
                        }
                    }
                    if !mutated {
                        updated = Some(latest);
                        return Ok(crate::store::MapEditDecision::Keep);
                    }
                    latest.touch(edit_now.clone());
                    let serialized = serde_json::to_string(&latest)?;
                    updated = Some(latest);
                    Ok(crate::store::MapEditDecision::Update(serialized))
                },
            )?;
            match saved {
                crate::store::MapEditSave::CardAnswered => {
                    bail!("the run card was already answered, so no run started");
                }
                crate::store::MapEditSave::Rejected => {
                    if let Some(why) = skipped_by_peer {
                        bail!("{why}");
                    }
                    bail!("flow run {} for {target} changed while starting; preview and start it again", run.id());
                }
                crate::store::MapEditSave::Updated { queued, cards_resolved }
                | crate::store::MapEditSave::Kept { queued, cards_resolved } => {
                    start_queued = queued;
                    if card_seq.is_some() || cards_resolved || !start_queued.is_empty() {
                        self.changed();
                    }
                    if let Some(latest) = updated {
                        run = latest;
                    }
                }
            }
        }
        let saved_control_epoch = run.control_epoch;
        let saved_approvals = run.approvals;
        self.note_map_failure(run.seq, &map, None, read_at.into_std());
        self.remember_map(run.seq, &graph, read_at.into_std());
        let pre_read_ticket_epoch = prev.map(|(_, _, _, _, te)| te).unwrap_or(0);
        let kept_generation = if run.state == RunState::Active
            && (!reused || run.ticket_epoch == pre_read_ticket_epoch)
            && let Some(generation) = generation
        {
            self.keep_map_read(
                run.seq,
                epoch,
                run.control_epoch,
                pre_read_ticket_epoch,
                Some(saved_approvals),
                generation,
                read_at,
                read_at_secs,
                Some((graph.clone(), open)),
                &[],
            );
            Some(generation)
        } else {
            None
        };
        let map_url = graph.url.clone().unwrap_or_else(|| browse(&map));
        let pass = MapPass {
            seq: run.seq,
            control_epoch: run.control_epoch,
            refresh_generation: generation,
            map_url,
            start: plan.start.clone(),
            graph: graph.clone(),
            serialize: cfg.serialize_file_conflicts,
            unrouted,
        };
        let map_key = map.key.clone();
        let preview = map_preview_of(graph, map, run.slots, free, plan);
        let (mut picked, mut steps) = (Vec::new(), Vec::new());
        if run.state == RunState::Active {
            Box::pin(self.dispatch_map(&pass, &mut picked, &mut steps)).await?;
        }
        let post_dispatch = self.find_run(&run.id())?;
        drop(held);
        for (at, launched, moved) in steps {
            self.move_launched_status(&mut picked[at]["launched"], moved).await;
            if picked[at]["launched"]["issueStatus"]["set"] == false
                && let Some(m) = picked[at]["launched"]["issueStatus"]["message"].as_str()
            {
                self.flow_event(&format!("{launched}, but its Status did not move: {m}"));
            }
        }
        let mut told = Vec::new();
        for (to, handle) in start_queued {
            told.push(to.clone());
            if let Err(e) = self.deliver_queued(&to, &handle).await {
                tracing::warn!("flow: telling {to} about Jira map {map_key}'s run failed: {e:#}");
            }
        }
        if post_dispatch.control_epoch == saved_control_epoch
            && post_dispatch.approvals == saved_approvals
            && (kept_generation.is_some() || !reused)
        {
            self.tell_map_start_decisions(
                &post_dispatch.id(),
                &pass.graph,
                &pass.unrouted,
                pass.serialize,
                saved_control_epoch,
                saved_approvals,
                post_dispatch.ticket_epoch,
                kept_generation,
            )
            .await?;
        } else {
            self.tell_map_launch_failures(&[post_dispatch.seq]).await?;
        }
        let run = self.find_run(&post_dispatch.id())?;
        let mut out = json!({"run": run.summary(), "preview": preview, "optIn": [], "pick": {"picked": picked}});
        if !told.is_empty() {
            out["watchers"] = json!(told);
        }
        if reused {
            out["reused"] = json!(true);
        }
        Ok(out)
    }

    pub(crate) async fn close_empty_map_offer(&self, id: &str, want: &CardRef<'_>, seen: &str) -> Result<()> {
        let current = || {
            let mut card = self
                .cards()?
                .into_iter()
                .find(|c| c.id == id)
                .ok_or_else(|| anyhow::anyhow!("no open board card {id:?}"))?;
            bind_card_token(&mut card, &self.redactor());
            same_card(&card, id, want)?;
            Ok::<_, anyhow::Error>(card)
        };
        let cfg = self.run_config()?;
        let card = current()?;
        let Some(rc) = card.run.filter(|r| r.site.is_some() && r.key.is_some()) else {
            bail!("board card {id:?} is not a Jira map offer");
        };
        let (graph, map) = self.read_map(&rc.epic).await?;
        if !self.run_card_is_map(&rc, &map) || membership(&map, &graph.children) != seen {
            bail!("Jira map membership changed. Preview the offer again.");
        }
        let projects = self.projects().await?;
        let _pick = self.flow_lock.lock().await;
        let _guard = self.lock.lock().await;
        let live = current()?;
        if live.seq != card.seq {
            bail!("no open board card {id:?} as you saw it");
        }
        let runs = self.flow_runs()?;
        if runs.iter().any(|r| r.holds() && r.map().as_ref() == Some(&map)) {
            bail!("a run already holds this Jira map");
        }
        let (open_links, pending) = self.store.open_links_and_pending()?;
        let unrouted = self.map_unrouted_in(&graph, &map, rc.project.as_deref(), &projects);
        let snapshot = Snapshot { runs: &runs, open_links: &open_links, pending: &pending, unrouted: Some(&unrouted) };
        let slots = self.run_slots(&cfg, None)?;
        let (plan, _) = self.plan_map_in(&graph, None, slots, slots, &snapshot, cfg.serialize_file_conflicts);
        let Some(why) = map_spent(&graph, &plan) else {
            bail!("Jira could not confirm that every child is finished or already covered. Preview the offer again.");
        };
        if !self.close_spent_run_card(card.seq, Some(&card.at), &why).await? {
            bail!("no open board card {id:?} as you saw it");
        }
        Ok(())
    }

    pub(crate) async fn read_map_offers(&self) -> MapReads {
        let runs = match self.flow_runs() {
            Ok(runs) => runs,
            Err(e) => {
                tracing::warn!("flow: listing runs for their Jira maps failed: {e:#}");
                return MapReads::default();
            }
        };
        let deadline = tokio::time::Instant::now() + MAP_READS_PER_PICK;
        let maps = runs.iter().any(|r| r.state == RunState::Active && r.map().is_some());
        let offer_cards: Vec<(i64, String, String, Option<String>)> = self
            .cards()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|c| {
                let rc = c.run?;
                (rc.site.is_some() && rc.key.is_some()).then_some((c.seq, c.at, rc.epic, rc.project))
            })
            .collect();
        if !maps && offer_cards.is_empty() {
            return MapReads::default();
        }
        let projects_fut = async {
            match tokio::time::timeout_at(deadline, self.projects()).await {
                Ok(Ok(projects)) => projects,
                Ok(Err(e)) => {
                    tracing::warn!("flow: listing T3 projects for Jira map reads failed: {e:#}");
                    Vec::new()
                }
                Err(_) => {
                    tracing::warn!("flow: listing T3 projects for Jira map reads ran past the pick's deadline");
                    Vec::new()
                }
            }
        };
        let offer_reads_fut = stream::iter(offer_cards.into_iter().enumerate())
            .map(|(idx, (seq, at, epic, project))| async move {
                let read = tokio::time::timeout_at(deadline, self.read_map(&epic)).await;
                (idx, seq, at, epic, project, read)
            })
            .buffer_unordered(MAPS_AT_ONCE)
            .collect::<Vec<_>>();
        let (projects, mut offer_done) = tokio::join!(projects_fut, offer_reads_fut);
        offer_done.sort_by_key(|(idx, ..)| *idx);
        let mut offers = Vec::new();
        for (_, seq, at, epic, project, read) in offer_done {
            match read {
                Ok(Ok((graph, map))) => offers.push(MapOfferRead { seq, at, project, graph, map }),
                Ok(Err(e)) => tracing::warn!("flow: reading Jira map {epic} for its run card failed: {e:#}"),
                Err(_) => tracing::warn!("flow: reading Jira map {epic} for its run card ran past the pick's deadline"),
            }
        }
        MapReads { reads: Vec::new(), projects, offers }
    }

    pub(crate) async fn plan_map_runs(
        &self,
        reads: &MapReads,
        mut room: usize,
        serialize: bool,
    ) -> Result<(Vec<MapPass>, usize)> {
        if reads.reads.is_empty() {
            return Ok((Vec::new(), 0));
        }
        let runs = self.flow_runs()?;
        let (open_links, pending) = self.store.open_links_and_pending()?;
        let ticketed = self.ticketed_jira(&open_links, &pending);
        let open_jira_reqs = self.open_jira_read_requests();
        let trackers = self.config().trackers.clone();
        let (mut out, mut used) = (Vec::new(), 0);
        for read in &reads.reads {
            let (seq, graph) = (&read.seq, &read.graph);
            let Some(run) = runs
                .iter()
                .find(|r| r.seq == *seq && r.state == RunState::Active && r.control_epoch == read.control_epoch)
            else {
                continue;
            };
            let Some(map) = run.map() else { continue };
            let unrouted = self.map_unrouted_in(graph, &map, run.project.as_deref(), &reads.projects);
            let snapshot =
                Snapshot { runs: &runs, open_links: &open_links, pending: &pending, unrouted: Some(&unrouted) };
            let (plan, _) = self.plan_map_in(graph, Some(run), run.slots, room, &snapshot, serialize);
            let approved = run.membership.as_deref() == Some(membership(&map, &graph.children).as_str());
            if read.last(run) && approved && map_read_in_full(graph) && settled(run, &plan, graph) {
                let jira_finished: HashSet<JiraRef> = graph
                    .children
                    .iter()
                    .filter(|c| map_child_outcome(c, &trackers) != Outcome::Open)
                    .map(|c| MapMember::of(c).id())
                    .collect();
                let graph_children: HashSet<JiraRef> = graph.children.iter().map(|c| MapMember::of(c).id()).collect();
                let at = self.clock.now();
                let now = crate::clock::iso(at);
                let mut finished_run: Option<FlowRun> = None;
                self.store.flow_run_finish_map(
                    run.seq,
                    read.control_epoch,
                    read.generation,
                    &now,
                    |rc| self.run_card_is_map(rc, &map),
                    |raw| {
                        let mut latest: FlowRun = serde_json::from_str(raw)?;
                        latest.seq = run.seq;
                        let latest_settled = latest
                            .jira
                            .iter()
                            .filter(|m| graph_children.contains(&m.id()))
                            .all(|m| m.intent.is_none() && (m.dropped || jira_finished.contains(&m.id())));
                        if latest.state != RunState::Active
                            || latest.control_epoch != read.control_epoch
                            || latest.ticket_epoch != read.ticket_epoch
                            || read.approvals != Some(latest.approvals)
                            || latest.membership != run.membership
                            || latest.jira.iter().any(|m| m.intent.is_some())
                            || !latest_settled
                        {
                            return Ok(None);
                        }
                        let (outcomes, excluded) = map_finish_outcomes(&latest, &map, graph, &plan, &trackers);
                        latest.set_state(RunState::Done, at);
                        latest.unheard = true;
                        latest.map_outcomes = outcomes;
                        latest.map_excluded = excluded;
                        let serialized = serde_json::to_string(&latest)?;
                        finished_run = Some(latest);
                        Ok(Some(serialized))
                    },
                )?;
                if let Some(done_run) = finished_run {
                    self.map_refresh.forget(run.seq);
                    self.changed();
                    self.flow_event(&format!(
                        "Flow run {} for {} is done: every child is delivered or dropped in Jira",
                        done_run.id(),
                        done_run.target
                    ));
                    self.deliver_map_unheard(done_run.seq, &map).await?;
                }
                continue;
            }
            if read.approvals == Some(run.approvals) && read.ticket_epoch == run.ticket_epoch {
                let (decisions, resolved) =
                    collect_map_decisions(run, &map, graph, &plan, &ticketed, &open_jira_reqs, |id| {
                        read.fresh_for_stall(run, id)
                    });
                let expected_gen = (read.generation > 0).then_some(read.generation);
                self.deliver_map_decisions(
                    run.seq,
                    &map,
                    &decisions,
                    &resolved,
                    read.control_epoch,
                    run.approvals,
                    read.ticket_epoch,
                    expected_gen,
                    false,
                )
                .await?;
            }
            room = room.saturating_sub(plan.start.len());
            used += plan.start.len();
            if !plan.start.is_empty() {
                let map_url = graph.url.clone().unwrap_or_else(|| browse(&map));
                out.push(MapPass {
                    seq: *seq,
                    control_epoch: run.control_epoch,
                    refresh_generation: (read.generation > 0).then_some(read.generation),
                    map_url,
                    start: plan.start,
                    graph: graph.clone(),
                    serialize,
                    unrouted,
                });
            }
        }
        Ok((out, used))
    }

    fn jira_outcome(&self, read: &JiraRead) -> Outcome {
        let (Some(site), Some(ticket)) = (read.site.as_deref(), read.ticket.as_ref()) else { return Outcome::Open };
        if read.verdict != Verdict::Complete || !read.gaps.is_empty() {
            return Outcome::Open;
        }
        self.config().trackers.outcome(site, &read.key, ticket.status.as_ref())
    }

    async fn still_ready(&self, pass: &MapPass, e: &MapEntry, map: &JiraRef) -> Result<Vec<JiraRef>, Unready> {
        let read = match self.read_jira_for(&e.url, None).await {
            Ok(read) => read,
            Err(err) => return Err(format!("reading it from Jira before its launch failed: {err:#}").into()),
        };
        if hides_links(&read) {
            return Err(Unready {
                why: format!(
                    "Jira did not read {} in full before its launch, so no child of {} starts until a refresh reads \
                     it in full",
                    e.key, map.key
                ),
                hidden: Some(JiraRef { site: e.site.clone(), key: e.key.clone() }),
            });
        }
        if read.verdict != Verdict::Complete {
            return Err("Jira gave no complete answer for it before its launch, so a later pick retries".into());
        }
        match self.jira_outcome(&read) {
            Outcome::Delivered => return Err("Done in Jira since the run planned it".into()),
            Outcome::Dropped => return Err("Dropped in Jira since the run planned it".into()),
            Outcome::Open => {}
        }
        let subtask = pass
            .graph
            .children
            .iter()
            .find(|c| c.site == e.site && c.key == e.key)
            .is_some_and(|c| c.found.contains(&Evidence::Subtask));
        if !names_only_parent(&read, map, subtask) {
            return Err(format!(
                "{} no longer names {} as its only parent, so a later pick plans it again",
                e.key, map.key
            )
            .into());
        }
        let Some(mut blockers) = named_blockers(&read) else {
            return Err(format!(
                "{} names a blocker it can't resolve to one Jira issue, so a later pick plans it again",
                e.key
            )
            .into());
        };
        let own = ticket_ref(&JiraRef { site: e.site.clone(), key: e.key.clone() });
        for edge in pass.graph.edges.iter().filter(|x| ticket_ref(&x.child) == own) {
            let blocker = ticket_ref(&edge.blocker);
            if !blockers.contains(&blocker) {
                blockers.push(blocker);
            }
        }
        let inside: HashSet<JiraRef> = pass.graph.children.iter().map(|c| MapMember::of(c).id()).collect();
        let mut delivered = Vec::new();
        for blocker in blockers {
            if !inside.contains(&blocker) {
                return Err(format!(
                    "{} names {}, which is outside {}, so a later pick plans it again",
                    e.key, blocker.key, map.key
                )
                .into());
            }
            let subtask = pass
                .graph
                .children
                .iter()
                .find(|c| MapMember::of(c).id() == blocker)
                .is_some_and(|c| c.found.contains(&Evidence::Subtask));
            let settled = match self.read_jira_for(&browse(&blocker), None).await {
                Ok(b) if hides_links(&b) => {
                    return Err(Unready {
                        why: format!(
                            "Jira did not read {} in full before {}'s launch, so no child of {} starts until a \
                             refresh reads it in full",
                            blocker.key, e.key, map.key
                        ),
                        hidden: Some(blocker.clone()),
                    });
                }
                Ok(b) => self.jira_outcome(&b) == Outcome::Delivered && names_only_parent(&b, map, subtask),
                Err(_) => false,
            };
            if !settled {
                return Err(format!("{} waits on {}, so a later pick plans it again", e.key, blocker.key).into());
            }
            delivered.push(ticket_ref(&blocker));
        }
        let ticketed = match self.store.open_links_and_pending() {
            Ok((open_links, pending)) => self.ticketed_jira(&open_links, &pending),
            Err(err) => return Err(format!("listing open tickets before its launch failed: {err:#}").into()),
        };
        if let Some(b) = delivered.iter().find(|b| ticketed.contains(b)) {
            return Err(format!(
                "{} waits on {} (done in Jira, its ticket still open), so a later pick plans it again",
                e.key, b.key
            )
            .into());
        }
        Ok(delivered)
    }

    pub(crate) async fn dispatch_maps<'a>(
        &'a self,
        passes: &[MapPass],
        picked: &mut Vec<Value>,
        steps: &mut Vec<(usize, String, Option<LaunchSteps<'a>>)>,
    ) -> Result<Vec<i64>> {
        let mut failed_runs = Vec::new();
        for pass in passes {
            if Box::pin(self.dispatch_map(pass, picked, steps)).await? {
                failed_runs.push(pass.seq);
            }
        }
        Ok(failed_runs)
    }

    async fn dispatch_map<'a>(
        &'a self,
        pass: &MapPass,
        picked: &mut Vec<Value>,
        steps: &mut Vec<(usize, String, Option<LaunchSteps<'a>>)>,
    ) -> Result<bool> {
        let mut any_failed = false;
        for e in &pass.start {
            let Some(run) = self.flow_runs()?.into_iter().find(|r| r.seq == pass.seq) else { return Ok(any_failed) };
            let by = format!("Flow run {}", run.id());
            let priority = pass
                .graph
                .children
                .iter()
                .find(|c| c.site == e.site && c.key == e.key)
                .and_then(|c| c.priority.as_deref())
                .map(str::to_ascii_lowercase)
                .filter(|p| matches!(p.as_str(), "high" | "medium" | "low"));
            let mut v = json!({"label": e.key, "site": e.site, "url": e.url, "run": run.id(),
                               "title": e.title.clone().unwrap_or_default(), "priority": priority, "why": e.why});
            if run.state != RunState::Active || run.control_epoch != pass.control_epoch {
                v["reason"] = json!(format!("flow run {} is no longer active", run.id()));
                picked.push(v);
                return Ok(any_failed);
            }
            let Some(map) = run.map() else { return Ok(any_failed) };
            let id = ticket_ref(&JiraRef { site: e.site.clone(), key: e.key.clone() });
            let Some(at) = run.jira.iter().position(|m| m.id() == id) else {
                v["reason"] = json!(format!("{} is no longer in the run", e.key));
                picked.push(v);
                continue;
            };
            if run.jira[at].launched
                || run.jira[at].failed.is_some()
                || run.jira[at].intent.is_some()
                || run.jira[at].dropped
            {
                v["reason"] = json!("the run launched it already");
                picked.push(v);
                continue;
            }
            let blockers = match self.still_ready(pass, e, &map).await {
                Ok(blockers) => blockers,
                Err(Unready { why, hidden }) => {
                    v["reason"] = json!(why);
                    picked.push(v);
                    if let Some(hidden) = hidden {
                        self.hold_map(pass.seq, pass.control_epoch, &hidden);
                        return Ok(any_failed);
                    }
                    continue;
                }
            };
            let runs = self.flow_runs()?;
            let (open_links, pending) = self.store.open_links_and_pending()?;
            let ticketed = self.ticketed_jira(&open_links, &pending);
            if ticketed.contains(&id) || self.launch_taken(&e.url, None) {
                v["reason"] = json!("another launch of it is under way");
                picked.push(v);
                continue;
            }
            let snapshot =
                Snapshot { runs: &runs, open_links: &open_links, pending: &pending, unrouted: Some(&pass.unrouted) };
            let (now, _) = self.plan_map_in(&pass.graph, Some(&run), usize::MAX, usize::MAX, &snapshot, pass.serialize);
            if !now.start.iter().any(|s| s.site == e.site && s.key == e.key) {
                let held = now.wait.iter().chain(&now.skipped).find(|s| s.site == e.site && s.key == e.key);
                v["reason"] = json!(held.map_or_else(|| "it is no longer ready".to_string(), |s| s.why.clone()));
                picked.push(v);
                continue;
            }
            if run.jira.iter().filter(|m| ticketed.contains(&m.id()) || m.intent.is_some()).count() >= run.slots {
                v["reason"] = json!("every slot of the run is in use");
                picked.push(v);
                return Ok(any_failed);
            }
            if let Some(full) = self.flow_cap_full()? {
                v["reason"] = json!(format!("no free ticket slot: {full}"));
                picked.push(v);
                return Ok(any_failed);
            }
            if !launching(self.config().flow.as_ref()) {
                v["reason"] = json!("flow.launch is off, so nothing launches");
                picked.push(v);
                return Ok(any_failed);
            }
            let members = run.jira.iter().map(MapMember::id).collect();
            let cap = RunCap { run: run.id(), members, slots: run.slots, blockers };
            let child_project = run.project.as_ref().filter(|_| same_jira_project(&map, &e.site, &e.key)).cloned();
            let pinned_project = child_project.clone();
            let exact_project = child_project.is_some();
            let launch_id = random_id();
            let client_request_id = format!("inspan-board-{}", random_id());
            let guard = MapLaunchGuard {
                run_seq: run.seq,
                control_epoch: pass.control_epoch,
                child_site: id.site.clone(),
                child_key: id.key.clone(),
                intent_launch_id: launch_id.clone(),
                refresh_generation: pass.refresh_generation,
                cloud_checked: true,
            };
            let args = LaunchArgs {
                issue: e.url.clone(),
                parent_issue: Some(pass.map_url.clone()),
                part: None,
                project: child_project,
                title: e.title.clone().filter(|t| !t.trim().is_empty()),
                model: None,
                effort: None,
                profile: None,
                node: None,
                note: None,
            };
            let prelaunch = Prelaunch::flow(None, None)
                .within(cap)
                .exact_project_id(exact_project)
                .with_map_guard(guard, client_request_id);
            enum OutcomeAfter {
                None,
                PendingUnconfirmed,
                Failed(String),
            }
            let mut stop_pass = false;
            let outcome = match Box::pin(self.launch_unlocked(args, prelaunch)).await {
                Ok((r, moved)) if r["ok"] == true => {
                    let launched = format!("{by} launched {}", e.key);
                    self.flow_event(&launched);
                    v["launched"] = r;
                    steps.push((picked.len(), launched, moved));
                    OutcomeAfter::None
                }
                Ok((r, _)) if r["pending"] == true => {
                    self.flow_event(&format!(
                        "{by} sent {} to T3, which has not confirmed it yet, so the run counts it as launched",
                        e.key
                    ));
                    v["launched"] = r;
                    OutcomeAfter::PendingUnconfirmed
                }
                Ok((r, _)) if r["mapRunMoved"] == true => {
                    let why = r["error"].as_str().unwrap_or("flow run changed before launch");
                    v["reason"] = json!(why);
                    v["launched"] = r;
                    stop_pass = true;
                    OutcomeAfter::None
                }
                Ok((r, _)) if r["retryable"] == true || r["atCap"] == true => {
                    let why = r["error"].as_str().unwrap_or("transient launch failure").to_string();
                    self.flow_event(&format!("{by} deferred {} for retry: {why}", e.key));
                    v["launched"] = r;
                    OutcomeAfter::None
                }
                _ if self.launch_taken(&e.url, None) => {
                    v["reason"] = json!("another launch of it is under way");
                    OutcomeAfter::None
                }
                Ok((r, _)) if r["error"].as_str().is_some_and(|m| m.contains(CONFIG_MOVED)) => {
                    self.flow_event(&format!("{by} deferred {}: the config changed while it launched", e.key));
                    v["launched"] = r;
                    OutcomeAfter::None
                }
                Ok((r, _)) if r["error"].as_str().is_some_and(is_routing_error) => {
                    let why = r["error"].as_str().unwrap_or("project routing failed");
                    self.flow_event(&format!("{by} deferred {} until its project routing resolves: {why}", e.key));
                    v["launched"] = r;
                    OutcomeAfter::None
                }
                Ok((r, _)) => {
                    let why = r["error"].as_str().unwrap_or("launch failed").to_string();
                    v["launched"] = r;
                    if self.map_child_project_gone(&e.url, pinned_project.as_deref()).await {
                        self.flow_event(&format!("{by} deferred {} until its project routing resolves: {why}", e.key));
                        OutcomeAfter::None
                    } else {
                        OutcomeAfter::Failed(why)
                    }
                }
                Err(err) => {
                    let why = format!("{err:#}");
                    v["error"] = json!(why);
                    if self.map_child_project_gone(&e.url, pinned_project.as_deref()).await {
                        self.flow_event(&format!("{by} deferred {} until its project routing resolves: {why}", e.key));
                        OutcomeAfter::None
                    } else {
                        OutcomeAfter::Failed(why)
                    }
                }
            };
            match outcome {
                OutcomeAfter::None => {}
                OutcomeAfter::PendingUnconfirmed => {
                    let now_ts = self.now();
                    self.store.flow_run_edit(run.seq, false, |raw| {
                        let mut latest: FlowRun = serde_json::from_str(raw)?;
                        let Some(m) = latest.jira.iter_mut().find(|m| m.id() == id) else { return Ok(None) };
                        if m.intent.as_ref().is_some_and(|i| i.launch_id == launch_id) {
                            m.launched = true;
                            m.failed = None;
                            m.dropped = false;
                            latest.touch(now_ts.clone());
                            return Ok(Some(serde_json::to_string(&latest)?));
                        }
                        Ok(None)
                    })?;
                    self.changed();
                }
                OutcomeAfter::Failed(why) => {
                    let now_ts = self.now();
                    let mut recorded = false;
                    self.store.flow_run_edit(run.seq, false, |raw| {
                        let mut latest: FlowRun = serde_json::from_str(raw)?;
                        latest.seq = run.seq;
                        if latest.state != RunState::Active || latest.control_epoch != pass.control_epoch {
                            return Ok(None);
                        }
                        let Some(m) = latest.jira.iter_mut().find(|m| m.id() == id) else { return Ok(None) };
                        if m.launched {
                            return Ok(None);
                        }
                        if m.intent.as_ref().is_some_and(|i| i.launch_id != launch_id) {
                            return Ok(None);
                        }
                        if m.intent.as_ref().is_some_and(|i| i.launch_id == launch_id && i.dispatched) {
                            return Ok(None);
                        }
                        m.intent = None;
                        if m.failed.as_deref() != Some(why.as_str()) {
                            m.failed = Some(why.clone());
                            latest.touch(now_ts.clone());
                            recorded = true;
                            return Ok(Some(serde_json::to_string(&latest)?));
                        }
                        Ok(None)
                    })?;
                    if recorded {
                        any_failed = true;
                        self.changed();
                    }
                    self.flow_event(&format!("{by} could not launch {}, so the run leaves it out: {why}", e.key));
                }
            }
            picked.push(v);
            if stop_pass {
                return Ok(any_failed);
            }
        }
        Ok(any_failed)
    }

    fn open_board_jira_threads(&self, open_links: &[Link], pending: &[Pending]) -> HashMap<JiraRef, String> {
        let mut out = HashMap::new();
        for l in open_links.iter().filter(|l| l.parent == BOARD && !l.closed) {
            if let Some(id) = self.jira_ticket(l.identity.issue.as_deref().unwrap_or(&l.label)) {
                out.insert(id, l.child.clone());
            }
        }
        for p in pending.iter().filter(|p| p.parent == BOARD) {
            if let Some(thread) = &p.thread
                && let Some(id) = self.jira_ticket(p.identity.issue.as_deref().unwrap_or(&p.label))
            {
                out.entry(id).or_insert_with(|| thread.clone());
            }
        }
        out
    }

    pub async fn reconcile_map_runs(&self) -> Result<()> {
        let _held = self.flow_lock.lock().await;
        self.reconcile_map_runs_locked().await
    }

    pub(crate) async fn reconcile_map_runs_locked(&self) -> Result<()> {
        let runs = self.flow_runs()?;
        let relevant: Vec<FlowRun> = runs
            .into_iter()
            .filter(|r| r.map().is_some() && (r.holds() || r.jira.iter().any(|m| m.intent.is_some())))
            .collect();
        if relevant.is_empty() {
            self.intent_scans.lock().unwrap_or_else(|e| e.into_inner()).clear();
            return Ok(());
        }
        let has_intents = relevant.iter().any(|r| r.jira.iter().any(|m| m.intent.is_some()));
        if has_intents {
            let needs_resume = self.store.pending_all()?.iter().any(|p| {
                p.parent == BOARD
                    && p.thread.is_none()
                    && matches!(p.launch.stage, Some(LaunchStage::Preparing | LaunchStage::Dispatching))
            });
            if needs_resume && let Err(e) = self.resume_launches().await {
                tracing::warn!("flow: resuming pending launches before map recovery failed: {e:#}");
            }
        }
        let relevant: Vec<FlowRun> = self
            .flow_runs()?
            .into_iter()
            .filter(|r| r.map().is_some() && (r.holds() || r.jira.iter().any(|m| m.intent.is_some())))
            .collect();
        let live_intent_ids: HashSet<String> = relevant
            .iter()
            .flat_map(|r| r.jira.iter())
            .filter_map(|m| m.intent.as_ref().map(|i| i.launch_id.clone()))
            .collect();
        self.intent_scans.lock().unwrap_or_else(|e| e.into_inner()).retain(|k, _| live_intent_ids.contains(k));
        let links = self.store.links_all()?;
        let pending = self.store.pending_all()?;
        let open_links: Vec<Link> = links.iter().filter(|l| l.parent == BOARD && !l.closed).cloned().collect();
        let open_threads = self.open_board_jira_threads(&open_links, &pending);
        let mut link_by_launch_id: HashMap<String, &Link> = HashMap::new();
        let mut link_by_child: HashMap<String, &Link> = HashMap::new();
        let mut closed_unlabeled_by_jira: HashMap<JiraRef, Vec<&Link>> = HashMap::new();
        for l in links.iter().filter(|l| l.parent == BOARD) {
            if let Some(lid) = &l.launch_id {
                link_by_launch_id.insert(lid.clone(), l);
            }
            link_by_child.insert(l.child.clone(), l);
            if l.closed
                && l.launch_id.is_none()
                && let Some(id) = self.jira_ticket(l.identity.issue.as_deref().unwrap_or(&l.label))
            {
                closed_unlabeled_by_jira.entry(id).or_default().push(l);
            }
        }
        let mut pending_by_launch_id: HashMap<String, &Pending> = HashMap::new();
        let mut pending_by_request_id: HashMap<String, &Pending> = HashMap::new();
        for p in pending.iter().filter(|p| p.parent == BOARD) {
            if let Some(lid) = &p.launch_id {
                pending_by_launch_id.insert(lid.clone(), p);
            }
            if let Some(rid) = &p.launch.client_request_id {
                pending_by_request_id.insert(rid.clone(), p);
            }
        }

        enum Resolution {
            Matched(String),
            MatchedOrphan(Launched),
            Cleared,
            Keep,
        }

        let mut any_changed = false;
        let mut kick_flow = false;
        for run in &relevant {
            let mut adopt: Vec<(JiraRef, String)> = Vec::new();
            let mut intents: Vec<(MapMember, MapIntent, Resolution)> = Vec::new();
            for m in &run.jira {
                let id = m.id();
                if let Some(intent) = &m.intent {
                    let res = if let Some(ln) = link_by_launch_id.get(&intent.launch_id) {
                        Resolution::Matched(ln.child.clone())
                    } else if let Some(p) = pending_by_launch_id
                        .get(&intent.launch_id)
                        .or_else(|| pending_by_request_id.get(&intent.client_request_id))
                    {
                        match &p.thread {
                            Some(t) => Resolution::Matched(t.clone()),
                            None => Resolution::Keep,
                        }
                    } else if let Some(t) = open_threads.get(&id) {
                        Resolution::Matched(t.clone())
                    } else if let Some(expected) = intent.expected_thread.as_deref()
                        && let Some(ln) = link_by_child.get(expected)
                    {
                        Resolution::Matched(ln.child.clone())
                    } else if !intent.dispatched {
                        Resolution::Cleared
                    } else {
                        let mut proven_closed: Option<String> = None;
                        let mut check_inconclusive = false;
                        if let Some(ls) = closed_unlabeled_by_jira.get(&id) {
                            for ln in ls {
                                if m.thread.as_deref() == Some(ln.child.as_str()) {
                                    continue;
                                }
                                match self.thread_has_launch_id(&ln.child, &intent.launch_id).await {
                                    Ok(Some(found)) => {
                                        proven_closed = Some(found.thread_id);
                                        break;
                                    }
                                    Ok(None) => {}
                                    Err(e) if e.is_not_found() => {}
                                    Err(_) => {
                                        check_inconclusive = true;
                                        break;
                                    }
                                }
                            }
                        }
                        if let Some(thread) = proven_closed {
                            Resolution::Matched(thread)
                        } else if check_inconclusive {
                            Resolution::Keep
                        } else {
                            match self.find_map_intent_in_t3(m, intent, &links, &pending).await {
                                IntentCheck::Found(found) => {
                                    if link_by_child.contains_key(&found.thread_id) {
                                        Resolution::Matched(found.thread_id)
                                    } else {
                                        Resolution::MatchedOrphan(found)
                                    }
                                }
                                IntentCheck::Absent => Resolution::Cleared,
                                IntentCheck::Pending => Resolution::Keep,
                            }
                        }
                    };
                    if !matches!(res, Resolution::Keep) {
                        intents.push((m.clone(), intent.clone(), res));
                    }
                } else if run.holds()
                    && let Some(t) = open_threads.get(&id)
                    && (!m.launched
                        || m.thread.as_deref() != Some(t.as_str())
                        || m.failed.is_some()
                        || m.dropped
                        || m.closed_at.is_some())
                {
                    adopt.push((id, t.clone()));
                }
            }
            if adopt.is_empty() && intents.is_empty() {
                continue;
            }
            let mut resolved_intents: Vec<(JiraRef, String, Option<String>)> = Vec::new();
            for (member, intent, res) in intents {
                let id = member.id();
                match res {
                    Resolution::Matched(thread) => {
                        self.intent_scans.lock().unwrap_or_else(|e| e.into_inner()).remove(&intent.launch_id);
                        resolved_intents.push((id, intent.launch_id, Some(thread)));
                    }
                    Resolution::MatchedOrphan(found) => {
                        self.restore_orphan_board_pending(run.seq, &member, &intent, &found).await?;
                        self.intent_scans.lock().unwrap_or_else(|e| e.into_inner()).remove(&intent.launch_id);
                        resolved_intents.push((id, intent.launch_id, Some(found.thread_id)));
                    }
                    Resolution::Cleared => {
                        self.intent_scans.lock().unwrap_or_else(|e| e.into_inner()).remove(&intent.launch_id);
                        resolved_intents.push((id, intent.launch_id, None));
                    }
                    Resolution::Keep => {}
                }
            }
            let now = self.now();
            let mut cleared_active = false;
            let edited = self.store.flow_run_edit(run.seq, false, |raw| {
                let mut latest: FlowRun = serde_json::from_str(raw)?;
                latest.seq = run.seq;
                let mut changed = false;
                for (id, thread) in &adopt {
                    if latest.holds()
                        && let Some(m) = latest.jira.iter_mut().find(|m| m.id() == *id)
                        && m.intent.is_none()
                        && (!m.launched
                            || m.thread.as_deref() != Some(thread.as_str())
                            || m.failed.is_some()
                            || m.dropped
                            || m.closed_at.is_some())
                    {
                        m.launched = true;
                        m.thread = Some(thread.clone());
                        m.failed = None;
                        m.dropped = false;
                        m.closed_at = None;
                        changed = true;
                    }
                }
                for (id, launch_id, matched_thread) in &resolved_intents {
                    let Some(m) = latest.jira.iter_mut().find(|m| m.id() == *id) else { continue };
                    if !m.intent.as_ref().is_some_and(|i| i.launch_id == *launch_id) {
                        continue;
                    }
                    match matched_thread {
                        Some(thread) => {
                            m.launched = true;
                            m.intent = None;
                            m.failed = None;
                            m.dropped = false;
                            m.closed_at = None;
                            m.thread = Some(thread.clone());
                            changed = true;
                        }
                        None => {
                            m.intent = None;
                            if m.thread.is_none() {
                                m.launched = false;
                            }
                            if latest.state == RunState::Active {
                                cleared_active = true;
                            }
                            changed = true;
                        }
                    }
                }
                if !changed {
                    return Ok(None);
                }
                latest.touch(now.clone());
                Ok(Some(serde_json::to_string(&latest)?))
            })?;
            if edited {
                any_changed = true;
                if cleared_active {
                    kick_flow = true;
                }
            }
        }
        if any_changed {
            self.changed();
        }
        if kick_flow {
            self.flow_soon();
        }
        Ok(())
    }

    async fn restore_orphan_board_pending(
        &self,
        run_seq: i64,
        member: &MapMember,
        intent: &MapIntent,
        found: &Launched,
    ) -> Result<()> {
        let _g = self.lock.lock().await;
        let params = self.config().link_params("overseer", "ticket")?;
        let wanted = intent.label.clone().unwrap_or_else(|| member.key.clone());
        let row = Pending {
            parent: BOARD.into(),
            label: wanted,
            role: "ticket".into(),
            params,
            at: intent.at.clone(),
            reported: false,
            thread: Some(found.thread_id.clone()),
            link: found.link.clone(),
            project: intent.project.clone(),
            identity: Identity { issue: Some(member.url.clone()), ..Default::default() },
            brief: None,
            nudged: None,
            unlinked: false,
            launch: PendingLaunch {
                stage: Some(LaunchStage::AwaitingJoin),
                client_request_id: Some(intent.client_request_id.clone()),
                launch_namespace: intent.launch_namespace.clone(),
                expected_thread: intent.expected_thread.clone(),
                ..Default::default()
            },
            launch_id: Some(intent.launch_id.clone()),
            profile: None,
        };
        self.store.pending_restore_orphan(run_seq, &member.id(), &intent.launch_id, row)?;
        Ok(())
    }

    async fn find_map_intent_in_t3(
        &self,
        member: &MapMember,
        intent: &MapIntent,
        links: &[Link],
        pending: &[Pending],
    ) -> IntentCheck {
        if let Some(expected) = intent.expected_thread.as_deref() {
            match self.thread_has_launch_id(expected, &intent.launch_id).await {
                Ok(Some(found)) => return IntentCheck::Found(found),
                Ok(None) => {}
                Err(e) if e.is_not_found() => {}
                Err(e) => {
                    tracing::warn!(
                        key = %member.key,
                        thread = %expected,
                        "flow: reading expected thread {expected} while recovering {} failed, holding intent: {e}",
                        member.key
                    );
                    return IntentCheck::Pending;
                }
            }
        }
        match self.harness().launch_status_with_namespace(&intent.client_request_id).await {
            Ok((LaunchStatus::Found(found), _)) => return IntentCheck::Found(found),
            Ok((LaunchStatus::InFlight, _)) => return IntentCheck::Pending,
            Ok((LaunchStatus::NotFound | LaunchStatus::Rejected(_), req_ns)) => {
                let same_namespace = intent
                    .launch_namespace
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .is_some_and(|orig| req_ns.as_deref() == Some(orig));
                if same_namespace {
                    self.intent_scans.lock().unwrap_or_else(|e| e.into_inner()).remove(&intent.launch_id);
                    return IntentCheck::Absent;
                }
            }
            Err(HarnessError::Unsupported(_)) => {}
            Err(e) => {
                tracing::warn!(
                    key = %member.key,
                    "flow: checking T3 launch status for {} failed, holding intent: {e}",
                    member.key
                );
                return IntentCheck::Pending;
            }
        }
        let known_other: HashSet<String> = links
            .iter()
            .filter(|l| l.launch_id.as_deref() != Some(intent.launch_id.as_str()))
            .map(|l| l.child.clone())
            .chain(
                pending
                    .iter()
                    .filter(|p| p.launch_id.as_deref() != Some(intent.launch_id.as_str()))
                    .filter_map(|p| p.thread.clone()),
            )
            .collect();
        let since = parse_ts(&intent.at).map(|t| plus_minutes(t, -1.0));
        let key_upper = member.key.to_ascii_uppercase();
        let mut scan =
            self.intent_scans.lock().unwrap_or_else(|e| e.into_inner()).remove(&intent.launch_id).unwrap_or_default();
        for _ in 0..10 {
            let query = ListThreads {
                project_id: intent.project.clone(),
                statuses: Vec::new(),
                limit: Some(100),
                cursor: scan.cursor.clone(),
                include_subagents: false,
            };
            let page = match self.harness().list_threads(&query).await {
                Ok(page) => page,
                Err(HarnessError::Tool(m)) if scan.cursor.is_some() => {
                    tracing::warn!(
                        key = %member.key,
                        "flow: T3 rejected scan cursor while recovering {}, restarting next pass: {m}",
                        member.key
                    );
                    return IntentCheck::Pending;
                }
                Err(e) => {
                    tracing::warn!(
                        key = %member.key,
                        "flow: listing T3 threads while recovering {} failed, holding intent: {e}",
                        member.key
                    );
                    if scan.cursor.is_some() || !scan.checked_threads.is_empty() {
                        self.intent_scans
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(intent.launch_id.clone(), scan);
                    }
                    return IntentCheck::Pending;
                }
            };
            for th in &page.items {
                if known_other.contains(&th.id) || scan.checked_threads.contains(&th.id) {
                    continue;
                }
                if let Some(pid) = intent.project.as_deref()
                    && th.project_id.as_deref().is_some_and(|got| got != pid)
                {
                    continue;
                }
                let title_matches = th.title.as_deref().is_some_and(|t| {
                    let up = t.trim().to_ascii_uppercase();
                    up == key_upper
                        || up.starts_with(&format!("{key_upper}:"))
                        || up.starts_with(&format!("{key_upper} "))
                });
                let recent = match (since, th.created_at.as_deref().and_then(parse_ts)) {
                    (Some(at), Some(c)) => c >= at,
                    (_, None) => true,
                    (None, _) => true,
                };
                if !title_matches && !recent {
                    continue;
                }
                match self.thread_has_launch_id(&th.id, &intent.launch_id).await {
                    Ok(Some(found)) => return IntentCheck::Found(found),
                    Ok(None) => {
                        scan.checked_threads.insert(th.id.clone());
                    }
                    Err(e) if e.is_not_found() => {
                        scan.checked_threads.insert(th.id.clone());
                    }
                    Err(e) => {
                        tracing::warn!(
                            key = %member.key,
                            thread = %th.id,
                            "flow: reading candidate thread {} while recovering {} failed, holding intent: {e}",
                            th.id,
                            member.key
                        );
                    }
                }
            }
            match page.next_cursor {
                Some(next) => {
                    let non_advancing = scan
                        .cursor
                        .as_deref()
                        .and_then(|cur| cur.parse::<u64>().ok())
                        .zip(next.parse::<u64>().ok())
                        .is_some_and(|(cur, nxt)| nxt <= cur);
                    if non_advancing || !scan.seen_cursors.insert(next.clone()) {
                        return IntentCheck::Pending;
                    }
                    scan.cursor = Some(next);
                }
                None => {
                    self.intent_scans.lock().unwrap_or_else(|e| e.into_inner()).remove(&intent.launch_id);
                    return IntentCheck::Pending;
                }
            }
        }
        self.intent_scans.lock().unwrap_or_else(|e| e.into_inner()).insert(intent.launch_id.clone(), scan);
        IntentCheck::Pending
    }

    pub async fn run_child_action(&self, id: &str, child_raw: &str, action: RunChildAction) -> Result<Value> {
        let word = match action {
            RunChildAction::Retry => "retried",
            RunChildAction::Drop => "dropped",
        };
        let raw = child_raw.trim();
        if raw.is_empty() {
            bail!("child must not be empty");
        }
        let held = self.flow_lock.lock().await;
        self.reconcile_map_runs_locked().await?;
        let run = self.find_run(id)?;
        if run.map().is_none() {
            bail!("flow run {} is not a Jira map run, so its children cannot be {word}", run.id());
        }
        if !run.holds() {
            bail!(
                "flow run {} is {}, so its children cannot be {word}",
                run.id(),
                json!(run.state).as_str().unwrap_or("?")
            );
        }
        let qualified = raw.contains("://") || raw.contains('/');
        let matches: Vec<&MapMember> = if qualified {
            match self.jira_ticket(raw) {
                Some(wanted) => run.jira.iter().filter(|m| m.id() == wanted).collect(),
                None => Vec::new(),
            }
        } else {
            run.jira.iter().filter(|m| m.key.eq_ignore_ascii_case(raw)).collect()
        };
        let member = match matches.as_slice() {
            [one] => (*one).clone(),
            [] => bail!("{raw:?} is not an approved child of flow run {}", run.id()),
            _ => bail!("{raw:?} matches more than one child of flow run {}; pass its browse URL", run.id()),
        };
        let member_id = member.id();
        let (open_links, pending) = self.store.open_links_and_pending()?;
        let ticketed = self.ticketed_jira(&open_links, &pending);
        if ticketed.contains(&member_id) || member.intent.is_some() || self.launch_taken(&member.url, None) {
            bail!("{} has an open ticket or launch under way, so it cannot be {word}", member.key);
        }
        match action {
            RunChildAction::Retry => {
                if !member.launched && member.failed.is_none() && !member.dropped {
                    bail!("{} has not failed to launch, stalled, or been dropped in flow run {}", member.key, run.id());
                }
            }
            RunChildAction::Drop => {
                if member.dropped {
                    bail!("{} is already dropped from flow run {}", member.key, run.id());
                }
                if !member.launched && member.failed.is_none() {
                    bail!("{} has neither failed to launch nor stalled in flow run {}", member.key, run.id());
                }
            }
        }
        if member.failed.is_none() {
            let live_outcome = match self.read_jira_for(&member.url, None).await {
                Ok(read) => self.jira_outcome(&read),
                Err(_) => Outcome::Open,
            };
            let graph_outcome = if live_outcome == Outcome::Open {
                self.refreshed_maps()
                    .into_iter()
                    .find(|r| r.seq == run.seq && r.control_epoch == run.control_epoch)
                    .and_then(|r| {
                        r.graph
                            .children
                            .iter()
                            .find(|c| MapMember::of(c).id() == member_id)
                            .map(|c| self.config().trackers.outcome(&c.site, &c.key, c.status.as_ref()))
                    })
                    .unwrap_or(Outcome::Open)
            } else {
                live_outcome
            };
            match graph_outcome {
                Outcome::Delivered => {
                    bail!("{} is already delivered in Jira, so it cannot be {word}", member.key);
                }
                Outcome::Dropped => {
                    bail!("{} is already dropped in Jira, so it cannot be {word}", member.key);
                }
                Outcome::Open => {}
            }
        }
        let now = self.now();
        let mut updated: Option<FlowRun> = None;
        let forget_jira = (action == RunChildAction::Retry).then_some(&member_id);
        self.store.flow_run_edit_with_board(run.seq, forget_jira, |raw_run, open_links, pending| {
            let ticketed = self.ticketed_jira(open_links, pending);
            if ticketed.contains(&member_id) {
                bail!("{} has an open ticket or launch under way, so it cannot be {word}", member.key);
            }
            let mut latest: FlowRun = serde_json::from_str(raw_run)?;
            latest.seq = run.seq;
            let run_id = latest.id();
            if !latest.holds() {
                bail!(
                    "flow run {run_id} is {}, so its children cannot be {word}",
                    json!(latest.state).as_str().unwrap_or("?")
                );
            }
            let Some(m) = latest.jira.iter_mut().find(|m| m.id() == member_id) else {
                bail!("{} is no longer in flow run {run_id}", member.key);
            };
            if m.intent.is_some() {
                bail!("{} has a launch under way, so it cannot be {word}", member.key);
            }
            match action {
                RunChildAction::Retry => {
                    if !m.launched && m.failed.is_none() && !m.dropped {
                        bail!("{} has not failed to launch, stalled, or been dropped in flow run {run_id}", m.key);
                    }
                    m.launched = false;
                    m.failed = None;
                    m.dropped = false;
                    m.closed_at = None;
                    m.thread = None;
                    latest.ticket_epoch = latest.ticket_epoch.saturating_add(1);
                    let nk = notice_key(&member_id);
                    for by_child in latest.map_notices.values_mut() {
                        by_child.remove(&nk);
                    }
                    latest.map_notices.retain(|_, by_child| !by_child.is_empty());
                }
                RunChildAction::Drop => {
                    if m.dropped {
                        bail!("{} is already dropped from flow run {run_id}", m.key);
                    }
                    if !m.launched && m.failed.is_none() {
                        bail!("{} has neither failed to launch nor stalled in flow run {run_id}", m.key);
                    }
                    m.dropped = true;
                    m.failed = None;
                    latest.ticket_epoch = latest.ticket_epoch.saturating_add(1);
                    let nk = notice_key(&member_id);
                    for by_child in latest.map_notices.values_mut() {
                        by_child.remove(&nk);
                    }
                    latest.map_notices.retain(|_, by_child| !by_child.is_empty());
                }
            }
            latest.touch(now.clone());
            let serialized = serde_json::to_string(&latest)?;
            updated = Some(latest);
            Ok(Some(serialized))
        })?;
        if action == RunChildAction::Retry {
            self.drop_cached(&member_id);
        }
        drop(held);
        let run = updated.unwrap_or(run);
        self.changed();
        self.flow_event(&format!("Flow run {} {word} {}", run.id(), member.key));
        let mut out = json!({"run": run.summary(), "child": member.key});
        if run.state == RunState::Active {
            if self.refreshed_maps().iter().all(|r| r.seq != run.seq || r.ticket_epoch != run.ticket_epoch) {
                self.refresh_map_run(run.seq).await;
            }
            let pick = match Box::pin(self.flow_pick(None)).await {
                Ok(v) => v,
                Err(e) => json!({"error": format!("{e:#}")}),
            };
            let fresh = self.find_run(&run.id()).unwrap_or(run);
            out["run"] = fresh.summary();
            out["pick"] = pick;
        }
        Ok(out)
    }

    async fn map_child_project_gone(&self, child_url: &str, pinned_project: Option<&str>) -> bool {
        let ps = match tokio::time::timeout(EPIC_PREVIEW, self.projects()).await {
            Ok(Ok(ps)) => ps,
            Ok(Err(_)) | Err(_) => return true,
        };
        match pinned_project {
            Some(id) => pick_project_id(&ps, id).is_none(),
            None => parse_issue(child_url).is_some_and(|issue| {
                matches!(
                    self.find_jira_project_in(&issue, None, false, &ps),
                    Ok(ProjectMatch::Ambiguous { .. } | ProjectMatch::MappedMissing { .. } | ProjectMatch::Missing)
                )
            }),
        }
    }
}
