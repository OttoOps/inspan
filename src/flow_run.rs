use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{BOARD, Card, EPIC_PREVIEW, card_text, parse_github_issue_only};
use crate::config::{FlowConfig, Launch};
use crate::flow::{
    FlowIssue, FlowView, Fresh, Graph, GraphNode, OPT_IN_EXTERNAL, OPT_IN_RUNNING, OPT_IN_UNCOVERED, OPT_IN_UNREAD,
    ReadScope, WARN_CYCLE, canonicalize_repo, conflicts_with_any, node_key,
};
use crate::jira::JiraRef;
use crate::map_preview::{MapPreview, Snapshot, is_jira_map, ticket_ref};
use crate::map_run::{
    MapMember, MapOfferRead, MapOutcome, MapReportHandle, RunMap, map_incomplete_why, map_spent, map_started_body,
};
use crate::store::{Link, Tell};
use crate::wf::Wf;

pub const RUN_RUNNING: &str = "running";
pub const RUN_START: &str = "start";
pub const RUN_READY: &str = "ready";
pub const RUN_WAITING: &str = "waiting";
pub const RUN_SKIPPED: &str = "skipped";
pub const RUN_DONE: &str = "done";
pub const RUN_STALLED: &str = "stalled";
pub(crate) const RUN_CONFLICT_WHY: &str = "Waits for a launch that changes the same files";
pub(crate) const STALLED_WHY: &str = "Its ticket closed while the issue is still open";
const FLOW_OFF: &str = "the flow is off: the config sets no flow.maxTickets";
const KEEP_FINISHED: usize = 10;
const NOTICE_TRIES: usize = 3;
pub const START_RUN: &str = "start run";
pub const SPLIT_SERIALLY: &str = "split serially";
const NESTED_EPIC: &str = "Its own sub-issues run in this run";
const RUN_WATCHER: &str = "flow_run_watcher:";
const NODE_RECHECK: jiff::SignedDuration = jiff::SignedDuration::from_mins(10);
const NODE_READS_PER_TICK: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    Active,
    Paused,
    Cancelled,
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum RunTarget {
    Lane { lane: String },
    Epic { epic: String },
    Map { site: String, key: String },
}

impl std::fmt::Display for RunTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunTarget::Lane { lane } => write!(f, "lane {lane}"),
            RunTarget::Epic { epic } => write!(f, "epic {epic}"),
            RunTarget::Map { site, key } => write!(f, "Jira map {key} on {site}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunIssue {
    pub id: String,
    pub repo: String,
    pub number: u64,
    pub label: String,
    pub url: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}

impl RunIssue {
    fn of(n: &GraphNode) -> Self {
        RunIssue {
            id: n.id.clone(),
            repo: n.repo.clone(),
            number: n.number,
            label: n.label.clone(),
            url: n.url.clone(),
            title: n.title.clone().unwrap_or_default(),
            node: n.node.clone(),
        }
    }

    pub(crate) fn renamed_from(&self) -> Option<&str> {
        let (old, n) = self.id.rsplit_once('#')?;
        (n.parse() == Ok(self.number) && old.contains('/') && !old.eq_ignore_ascii_case(&self.repo)).then_some(old)
    }

    pub fn key(&self) -> String {
        node_key(&self.repo, self.number)
    }
}

fn never_approved(n: &u32) -> bool {
    *n == 0
}

fn zero_u64(n: &u64) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowRun {
    #[serde(skip)]
    pub seq: i64,
    pub target: RunTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epic_node: Option<String>,
    #[serde(skip)]
    pub live: Option<String>,
    pub members: Vec<RunIssue>,
    #[serde(default)]
    pub opted_in: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nested: Vec<RunIssue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub within: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub told: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warned: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub running: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tracked: BTreeMap<String, String>,
    #[serde(skip)]
    pub unplaced: HashSet<String>,
    #[serde(skip)]
    pub unsure: HashSet<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unheard: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jira: Vec<MapMember>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub membership: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "never_approved")]
    pub approvals: u32,
    #[serde(default, skip_serializing_if = "zero_u64")]
    pub control_epoch: u64,
    #[serde(default, skip_serializing_if = "zero_u64")]
    pub ticket_epoch: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub map_notices: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub map_outcomes: Vec<MapOutcome>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub map_excluded: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub map_removed: Vec<MapOutcome>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub map_report_handles: Vec<MapReportHandle>,
    pub slots: usize,
    pub state: RunState,
    pub started_at: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

pub(crate) fn visible_runs(runs: &[FlowRun]) -> impl Iterator<Item = &FlowRun> {
    let mut github = BTreeSet::new();
    let mut maps = BTreeSet::new();
    for run in runs.iter().filter(|r| !r.holds()) {
        let recent = if matches!(run.target, RunTarget::Map { .. }) { &mut maps } else { &mut github };
        let finish = run.finished_at.as_deref().unwrap_or(&run.updated_at);
        recent.insert((crate::clock::parse_ts(finish), run.seq));
        if recent.len() > KEEP_FINISHED {
            recent.pop_first();
        }
    }
    let recent: HashSet<_> = github.into_iter().chain(maps).map(|(_, seq)| seq).collect();
    runs.iter().filter(move |r| {
        r.holds() || recent.contains(&r.seq) || (r.state == RunState::Cancelled && !r.opted_in.is_empty())
    })
}

impl FlowRun {
    pub fn id(&self) -> String {
        format!("run-{}", self.seq)
    }

    pub fn holds(&self) -> bool {
        matches!(self.state, RunState::Active | RunState::Paused)
    }

    pub(crate) fn touch(&mut self, now: String) {
        if !self.holds() && self.finished_at.is_none() {
            self.finished_at = Some(self.updated_at.clone());
        }
        self.updated_at = now;
    }

    pub(crate) fn set_state(&mut self, state: RunState, at: jiff::Timestamp) {
        self.touch(crate::clock::iso(at));
        self.state = state;
        if !self.holds() {
            self.finished_at.get_or_insert_with(|| at.to_string());
        }
    }

    pub(crate) fn held(&self) -> Vec<&RunIssue> {
        let pending =
            |m: &&RunIssue| self.holds() || (self.state == RunState::Cancelled && self.opted_in.contains(&m.id));
        let nested = self.nested.iter().filter(|_| self.holds());
        self.members.iter().filter(pending).chain(nested).collect()
    }

    pub(crate) fn held_keys(&self) -> Vec<String> {
        self.held().into_iter().map(RunIssue::key).collect()
    }

    pub(crate) fn owes_notices(&self) -> bool {
        self.warned.iter().any(|n| !self.told.contains(n))
    }

    fn epic_number(&self) -> Option<u64> {
        self.epic()?.rsplit_once('#')?.1.parse().ok()
    }

    pub fn epic(&self) -> Option<&str> {
        match &self.target {
            RunTarget::Epic { epic } => Some(epic),
            RunTarget::Lane { .. } | RunTarget::Map { .. } => None,
        }
    }

    pub(crate) fn live_epic(&self, renames: &HashMap<String, String>) -> Option<String> {
        if let Some(live) = &self.live {
            return Some(canon_key(renames, live));
        }
        let key = epic_key(self.epic()?).ok()?;
        let (repo, n) = key.rsplit_once('#')?;
        let n: u64 = n.parse().ok()?;
        let issues = || self.members.iter().chain(&self.nested);
        let moved = issues().find(|i| i.renamed_from().is_some_and(|o| o.eq_ignore_ascii_case(repo)));
        Some(match moved {
            Some(m) if !issues().any(|i| i.repo.eq_ignore_ascii_case(repo)) => {
                node_key(&canonicalize_repo(renames, &m.repo), n)
            }
            _ => canon_key(renames, &key),
        })
    }

    fn shifted(&self, before: &FlowRun, entries: &[RunEntry]) -> bool {
        let keys: HashSet<String> = self.members.iter().map(RunIssue::key).collect();
        let moved = entries.iter().any(|e| !keys.contains(&e.issue.key()))
            || self.running != before.running
            || self.within != before.within;
        let issues = self.members.iter().chain(&self.nested).map(RunIssue::key);
        let tracked =
            self.running.iter().chain(self.within.values().flatten()).cloned().chain(self.tracked.keys().cloned());
        moved || issues.chain(tracked).any(|k| self.unsure.contains(&k))
    }

    fn placed(&self) -> bool {
        self.epic_node.as_ref().is_none_or(|id| self.live.is_some() && !self.unplaced.contains(id))
    }

    fn node_ids(&self) -> Vec<(String, String, u64)> {
        let split = |k: &str| k.rsplit_once('#').and_then(|(r, n)| Some((r.to_string(), n.parse::<u64>().ok()?)));
        let issues =
            self.members.iter().chain(&self.nested).filter_map(|i| Some((i.node.clone()?, i.repo.clone(), i.number)));
        let tracked = self.tracked.iter().filter_map(|(k, id)| split(k).map(|(r, n)| (id.clone(), r, n)));
        let at = self.live.clone().or_else(|| self.epic().and_then(|e| epic_key(e).ok()));
        let epic = self.epic_node.clone().zip(at.as_deref().and_then(split)).map(|(id, (r, n))| (id, r, n));
        issues.chain(tracked).chain(epic).collect()
    }

    pub(crate) fn summary(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() {
            o.remove("finishedAt");
            o.remove("within");
            o.remove("tracked");
            o.remove("told");
            o.remove("warned");
            o.remove("running");
            o.remove("unheard");
            o.remove("skipped");
            o.remove("controlEpoch");
            o.remove("ticketEpoch");
            o.remove("mapNotices");
            o.remove("mapOutcomes");
            o.remove("mapExcluded");
            o.remove("mapRemoved");
            o.remove("mapReportHandles");
        }
        v["id"] = json!(self.id());
        v
    }
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunEntry {
    #[serde(flatten)]
    pub issue: RunIssue,
    pub status: &'static str,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<String>,
    pub why: String,
}

impl RunEntry {
    fn new(issue: RunIssue, status: &'static str, why: impl Into<String>) -> Self {
        RunEntry { issue, status, reason: None, on: Vec::new(), why: why.into() }
    }

    fn skipped(issue: RunIssue, reason: &'static str, why: impl Into<String>) -> Self {
        RunEntry { reason: Some(reason), ..RunEntry::new(issue, RUN_SKIPPED, why) }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunProgress {
    pub total: usize,
    pub running: usize,
    pub blocked: usize,
    pub ready: usize,
    pub waiting: usize,
    pub skipped: usize,
    pub stalled: usize,
    pub done: usize,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunView {
    pub id: String,
    pub target: RunTarget,
    pub slots: usize,
    pub state: RunState,
    pub started_at: String,
    pub updated_at: String,
    pub progress: RunProgress,
    pub members: Vec<RunEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nested: Vec<RunIssue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub epic_node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub map: Option<RunMap>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunPreview {
    pub target: RunTarget,
    pub slots: usize,
    pub free: usize,
    pub opt_in: Vec<RunIssue>,
    pub start: Vec<RunEntry>,
    pub wait: Vec<RunEntry>,
    pub skipped: Vec<RunEntry>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(untagged)]
pub enum Preview {
    Run(RunPreview),
    Map(Box<MapPreview>),
}

pub(crate) struct RunViews {
    pub members: Vec<RunIssue>,
    pub pre: Vec<RunEntry>,
    pub forced: FlowView,
    pub conflicts: Option<BTreeMap<String, HashSet<String>>>,
}

pub(crate) struct RunPlanInputs<'a> {
    pub view: &'a FlowView,
    pub graph: Option<&'a Graph>,
    pub slots: usize,
    pub cap_free: usize,
    pub most: usize,
    pub conflicts: Option<&'a BTreeMap<String, HashSet<String>>>,
    pub elsewhere: &'a HashSet<String>,
}

pub(crate) struct RunPlan {
    pub entries: Vec<RunEntry>,
    pub start: Vec<FlowIssue>,
}

pub(crate) struct ActiveRuns<'a> {
    pub plans: Vec<(&'a FlowRun, RunPlan)>,
    pub cap_free: usize,
    pub most: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunCard {
    pub epic: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub site: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub membership: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub project: Option<String>,
}

#[derive(Default)]
pub(crate) struct RunMembers {
    nodes: HashSet<String>,
    keys: HashMap<String, Vec<Option<String>>>,
}

impl RunMembers {
    pub(crate) fn of(runs: &[FlowRun]) -> Self {
        let mut out = RunMembers::default();
        for m in runs.iter().filter(|r| r.holds()).flat_map(|r| &r.members) {
            out.nodes.extend(m.node.clone());
            out.keys.entry(m.key()).or_default().push(m.node.clone());
        }
        out
    }

    pub(crate) fn has(&self, key: &str, node: Option<&str>) -> bool {
        node.is_some_and(|n| self.nodes.contains(n))
            || self
                .keys
                .get(key)
                .is_some_and(|ns| ns.iter().any(|n| n.is_none() || node.is_none() || n.as_deref() == node))
    }
}

#[derive(Default)]
pub(crate) struct RunWatch {
    epics: HashSet<String>,
    bare: HashSet<String>,
    nodes: HashMap<String, u64>,
    carded: HashSet<String>,
    threads: HashMap<String, Vec<Option<HashSet<String>>>>,
    renames: HashMap<String, String>,
    pub(crate) maps: HashSet<JiraRef>,
}

impl RunWatch {
    pub(crate) fn live(&self, id: Option<&str>) -> Option<String> {
        let (repo, n) = id?.rsplit_once('#')?;
        n.parse::<u64>().ok().filter(|_| repo.contains('/'))?;
        let live = canonicalize_repo(&self.renames, repo);
        (!live.eq_ignore_ascii_case(repo)).then(|| format!("{live}#{n}"))
    }
}

const EPIC_OFFER: &str = "flow_epic_offer:";
pub(crate) const EPIC_GATE: &str = "epic_run";

#[derive(Serialize, Deserialize)]
struct EpicOffer {
    epic: String,
    body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    site: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    membership: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    options: Option<Vec<String>>,
}

pub(crate) fn epic_run_offer(label: &str, url: &str, p: &RunPreview) -> Result<Value> {
    let RunTarget::Epic { epic } = &p.target else { bail!("a run card needs an epic") };
    let total = p.start.len() + p.wait.len();
    let body = format!(
        "**ACTION NEEDED:** start a flow run over the {total} open sub-issues of {label} ({} start now, {} wait, \
         {} skipped), or split it into serial PRs, here: {url}",
        p.start.len(),
        p.wait.len(),
        p.skipped.len()
    );
    Ok(serde_json::to_value(EpicOffer {
        epic: epic.clone(),
        body,
        site: None,
        key: None,
        membership: None,
        project: None,
        options: None,
    })?)
}

pub(crate) fn map_run_offer(label: &str, p: &MapPreview, complete: bool, project: Option<String>) -> Result<Value> {
    let url = p.target.url.clone();
    let (body, membership, options) = if complete {
        let total = p.start.len() + p.wait.len();
        let word = if total == 1 { "child" } else { "children" };
        let body = format!(
            "**ACTION NEEDED:** start a flow run over the {total} {word} of {label} ({} start now, {} wait, \
             {} skipped), or split it into serial PRs, here: {url}",
            p.start.len(),
            p.wait.len(),
            p.skipped.len()
        );
        if card_text(&body).contains(label) {
            (body, Some(p.membership.clone()), None)
        } else {
            let body = format!(
                "**ACTION NEEDED:** Open Preview run to check the full Jira site and T3 project before starting \
                 the run for {}, or split it into serial PRs, here: {url}",
                p.target.key
            );
            (body, None, Some(vec![SPLIT_SERIALLY.to_string()]))
        }
    } else {
        let why = map_incomplete_why(p);
        let body = if p.missing.len() == 1 && p.missing[0].contains("live board capacity") {
            format!(
                "**ACTION NEEDED:** {label}'s preview timed out before checking live board capacity ({why}); \
                 preview and retry the run, or split it into serial PRs, here: {url}"
            )
        } else {
            format!(
                "**ACTION NEEDED:** Jira map {label} was read only in part ({why}); preview and retry the run once Jira \
                 answers in full, or split it into serial PRs, here: {url}"
            )
        };
        (body, None, Some(vec![SPLIT_SERIALLY.to_string()]))
    };
    Ok(serde_json::to_value(EpicOffer {
        epic: url,
        body,
        site: Some(p.target.site.clone()),
        key: Some(p.target.key.clone()),
        membership,
        project,
        options,
    })?)
}

pub(crate) enum EpicLaunch {
    Offer(Box<RunPreview>),
    MapOffer { preview: Box<MapPreview>, complete: bool },
    MapUnread(String),
    Running(String),
}

fn key_done(k: &str, entries: &[RunEntry], closed: &HashSet<String>, read_ok: &impl Fn(&str) -> bool) -> bool {
    match entries.iter().find(|e| e.issue.key() == k) {
        Some(e) => e.status == RUN_DONE && read_ok(&e.issue.repo),
        None => closed.contains(k),
    }
}

fn settled(e: &RunEntry, read_ok: &impl Fn(&str) -> bool) -> bool {
    matches!(e.status, RUN_DONE | RUN_SKIPPED) && read_ok(&e.issue.repo)
}

fn key_settled(k: &str, entries: &[RunEntry], closed: &HashSet<String>, read_ok: &impl Fn(&str) -> bool) -> bool {
    match entries.iter().find(|e| e.issue.key() == k) {
        Some(e) => settled(e, read_ok),
        None => closed.contains(k),
    }
}

fn nested_ready<'a>(
    run: &'a FlowRun,
    entries: &[RunEntry],
    closed: &HashSet<String>,
    read_ok: impl Fn(&str) -> bool,
) -> Vec<(&'a RunIssue, bool)> {
    let under = |n: &RunIssue, f: &dyn Fn(&String) -> bool| run.within.get(&n.key()).is_some_and(|ks| ks.iter().all(f));
    let done = |k: &String| !run.unsure.contains(k) && key_done(k, entries, closed, &read_ok);
    let settled = |k: &String| !run.unsure.contains(k) && key_settled(k, entries, closed, &read_ok);
    let mut ready: Vec<(usize, &RunIssue)> = run
        .nested
        .iter()
        .enumerate()
        .filter(|(_, n)| !run.told.contains(&n.key()))
        .filter(|(_, n)| run.holds() || run.warned.contains(&n.key()))
        .filter(|(_, n)| under(n, &done) || (!run.warned.contains(&n.key()) && under(n, &settled)))
        .collect();
    ready.sort_by_key(|(i, _)| std::cmp::Reverse(*i));
    ready.into_iter().map(|(_, n)| (n, under(n, &done))).collect()
}

fn skipped_keys<'a>(entries: impl IntoIterator<Item = &'a RunEntry>) -> Vec<String> {
    entries
        .into_iter()
        .filter(|e| e.status == RUN_SKIPPED)
        .map(|e| format!("{}#{}", e.issue.repo, e.issue.number))
        .collect()
}

fn skipped_clause(skipped: &[String]) -> String {
    match skipped {
        [] => String::new(),
        [one] => format!(
            " Sub-issue {one} was skipped and is still open: bring it to the user to rule on, as the inspan-ticket \
             skill's \"Epic runs\" section says."
        ),
        many => format!(
            " Sub-issues {} were skipped and are still open: bring each to the user to rule on, as the \
             inspan-ticket skill's \"Epic runs\" section says.",
            many.join(", ")
        ),
    }
}

fn finished_body(run: &FlowRun, epic: &str, skipped: &[String]) -> String {
    format!(
        "Flow run {} finished: nothing in epic {epic} is left to launch.{} As its watcher, close each nested epic \
         and then the epic once every sub-issue is closed, as the inspan-ticket skill's \"Epic runs\" section says.",
        run.id(),
        skipped_clause(skipped)
    )
}

fn cancelled_body(run: &FlowRun, epic: &str) -> String {
    format!(
        "Flow run {} for epic {epic} was cancelled: its waiting sub-issues left the flow, and running tickets go \
         on. Ask the user how to go on with the epic's open sub-issues.",
        run.id()
    )
}

const REDIRECT_HOPS: usize = 4;

pub(crate) enum EpicHolding {
    Run(String),
    Free,
    Unknown,
}

struct PublishRepoChanges<'a> {
    wf: &'a Wf,
    before: (HashMap<String, String>, HashSet<String>),
}

impl<'a> PublishRepoChanges<'a> {
    fn new(wf: &'a Wf) -> Self {
        PublishRepoChanges { wf, before: (wf.repo_identities(), wf.unchecked_github_repos()) }
    }
}

impl Drop for PublishRepoChanges<'_> {
    fn drop(&mut self) {
        if (self.wf.repo_identities(), self.wf.unchecked_github_repos()) != self.before {
            self.wf.changed();
        }
    }
}

fn ticket_issue(ln: &Link) -> Option<(String, String, u64)> {
    let parsed = parse_github_issue_only(ln.identity.issue.as_deref()?.trim())?;
    let (owner, repo, number) = parsed.github_parts()?;
    Some((owner.to_string(), repo.to_string(), number))
}

fn node_try_key(ln: &Link) -> String {
    format!("{} {}", ln.child, ln.identity.issue.as_deref().unwrap_or_default().to_ascii_lowercase())
}

fn canon_key(aliases: &HashMap<String, String>, k: &str) -> String {
    match k.rsplit_once('#').and_then(|(r, n)| Some((r, n.parse().ok()?))) {
        Some((r, n)) => node_key(&canonicalize_repo(aliases, r), n),
        None => k.to_string(),
    }
}

type IssueNodes = HashMap<String, (String, u64)>;

fn node_repo(nodes: &IssueNodes, node: Option<&String>, number: u64) -> Option<String> {
    node.and_then(|id| nodes.get(id)).filter(|(_, n)| *n == number).map(|(repo, _)| repo.clone())
}

fn resolve_run(run: &mut FlowRun, aliases: &HashMap<String, String>, nodes: &IssueNodes, misses: &HashSet<String>) {
    let unknown = |id: &Option<String>| id.as_ref().is_some_and(|id| !nodes.contains_key(id) && !misses.contains(id));
    let mut unsure: Vec<String> = Vec::new();
    let mut moved = HashMap::new();
    for m in run.members.iter_mut().chain(run.nested.iter_mut()) {
        let before = m.key();
        match node_repo(nodes, m.node.as_ref(), m.number) {
            Some(repo) => {
                let repo = canonicalize_repo(aliases, &repo);
                if !repo.eq_ignore_ascii_case(&m.repo) {
                    m.url = format!("https://github.com/{repo}/issues/{}", m.number);
                    m.label = crate::flow::label_of(&repo, m.number);
                }
                m.repo = repo;
                moved.insert(before, m.key());
            }
            None => m.repo = canonicalize_repo(aliases, &m.repo),
        }
        if unknown(&m.node) {
            unsure.push(m.key());
        }
    }
    let mut tracked = BTreeMap::new();
    for (k, id) in std::mem::take(&mut run.tracked) {
        let number = k.rsplit_once('#').and_then(|(_, n)| n.parse::<u64>().ok());
        let found =
            number.and_then(|n| Some(node_key(&canonicalize_repo(aliases, &node_repo(nodes, Some(&id), n)?), n)));
        let now = match found {
            Some(now) => {
                moved.insert(k, now.clone());
                now
            }
            None => canon_key(aliases, &k),
        };
        if unknown(&Some(id.clone())) {
            unsure.push(now.clone());
        }
        tracked.insert(now, id);
    }
    run.tracked = tracked;
    run.unsure = unsure.into_iter().collect();
    let canon = |k: &String| moved.get(k).cloned().unwrap_or_else(|| canon_key(aliases, k));
    run.within = run.within.iter().map(|(k, v)| (canon(k), v.iter().map(canon).collect())).collect();
    run.told = run.told.iter().map(canon).collect();
    run.warned = run.warned.iter().map(canon).collect();
    run.running = run.running.iter().map(canon).collect();
    run.skipped = run.skipped.iter().map(canon).collect();
    let number = run.epic().and_then(|e| epic_key(e).ok()).and_then(|k| k.rsplit_once('#')?.1.parse().ok());
    run.live = number.and_then(|n| {
        let repo = node_repo(nodes, run.epic_node.as_ref(), n)?;
        Some(format!("{}#{n}", canonicalize_repo(aliases, &repo)))
    });
}

fn epic_node(g: &Graph, epic: &str) -> Option<String> {
    let key = epic_key(epic).ok()?;
    g.nodes.iter().find(|n| node_key(&n.repo, n.number) == key).and_then(|n| n.node.clone())
}

const ISSUE_NODES_QUERY: &str =
    "query IssueNodes($ids: [ID!]!) { nodes(ids: $ids) { ... on Issue { id number repository { nameWithOwner } } } }";

fn key_forms(renames: &HashMap<String, String>, k: &str) -> Vec<String> {
    let live = canon_key(renames, k);
    let mut out = vec![k.to_string(), live.clone()];
    if let Some((repo, n)) = live.rsplit_once('#').and_then(|(r, n)| Some((r, n.parse().ok()?))) {
        let olds = renames.keys().filter(|old| canonicalize_repo(renames, old).eq_ignore_ascii_case(repo));
        out.extend(olds.map(|old| node_key(old, n)));
    }
    out
}

pub(crate) fn confirm_keys(runs: &[FlowRun]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for run in runs.iter().filter(|r| r.holds() && r.epic().is_some()) {
        let members: HashSet<String> = run.members.iter().map(RunIssue::key).collect();
        let untold = run.within.iter().filter(|(n, _)| !run.told.contains(n)).flat_map(|(_, ks)| ks);
        for k in untold.chain(&run.running) {
            if !members.contains(k) && !out.contains(k) {
                out.push(k.clone());
            }
        }
    }
    for run in runs.iter().filter(|r| r.state == RunState::Done) {
        for (_, ks) in run.within.iter().filter(|(n, _)| run.warned.contains(n) && !run.told.contains(n)) {
            out.extend(ks.iter().filter(|k| !out.contains(k)).cloned().collect::<Vec<_>>());
        }
    }
    out
}

fn under_key(child: &str, parent: &str) -> String {
    format!("{child}^{parent}")
}

pub(crate) fn unheld_under(unheld: &HashSet<String>, child: &str, parent: &str) -> bool {
    unheld.contains(child) || unheld.contains(&under_key(child, parent))
}

fn started_body(run: &FlowRun) -> String {
    let labels: Vec<&str> = run.members.iter().map(|m| m.label.as_str()).collect();
    format!(
        "Flow run {} started for epic {} over {} sub-issues: {}. Each one launches as its own board ticket once \
         its blockers close, so take none of them yourself. Stay on as the epic's watcher, as the inspan-ticket \
         skill's \"Epic runs\" section says: post the split, pick up rulings, and close the epic once its last \
         sub-issue closes.",
        run.id(),
        run.epic().unwrap_or_default(),
        run.members.len(),
        labels.join(", ")
    )
}

pub(crate) fn plan_active_runs<'a>(
    runs: &'a [FlowRun],
    view: &FlowView,
    mut cap_free: usize,
    mut most: usize,
    conflicts: Option<&BTreeMap<String, HashSet<String>>>,
    chosen: &mut HashSet<String>,
) -> ActiveRuns<'a> {
    let none = HashSet::new();
    let mut plans = Vec::new();
    for run in runs.iter().filter(|r| r.state == RunState::Active && r.map().is_none()) {
        let plan = plan_run(
            &run.members,
            RunPlanInputs { view, graph: None, slots: run.slots, cap_free, most, conflicts, elsewhere: &none },
            chosen,
        );
        cap_free = cap_free.saturating_sub(plan.start.len());
        most = most.saturating_sub(plan.start.len());
        plans.push((run, plan));
    }
    ActiveRuns { plans, cap_free, most }
}

fn nothing_left(skipped: &[RunEntry]) -> String {
    let open: Vec<String> = skipped
        .iter()
        .filter(|e| !matches!(e.reason, Some("epic" | "closed")))
        .map(|e| format!("{}: {}", e.issue.label, e.why))
        .collect();
    if open.is_empty() { "every sub-issue is closed".to_string() } else { open.join("; ") }
}

fn read_all(skipped: &[RunEntry]) -> bool {
    !skipped.iter().any(|e| e.reason == Some("unread"))
}

fn subs_read(g: &Graph, epic: &str) -> bool {
    let nodes: HashMap<String, &GraphNode> = g.nodes.iter().map(|n| (node_key(&n.repo, n.number), n)).collect();
    let Ok(key) = epic_key(epic) else { return false };
    let Some(root) = nodes.get(&key).copied() else { return false };
    if root.sub_issues.is_empty() {
        return false;
    }
    let (mut seen, mut stack) = (HashSet::from([key]), vec![root]);
    while let Some(n) = stack.pop() {
        if n.more_sub_issues {
            return false;
        }
        for s in &n.sub_issues {
            let Some(sub) = nodes.get(&s.to_ascii_lowercase()).copied() else { return false };
            if sub.more_sub_issues || (!sub.tracked && sub.state != Some("closed")) {
                return false;
            }
            if seen.insert(node_key(&sub.repo, sub.number)) && is_epic(sub, &nodes) {
                stack.push(sub);
            }
        }
    }
    true
}

fn spent(p: &RunPreview, view: &FlowView) -> Option<String> {
    let RunTarget::Epic { epic } = &p.target else { return None };
    let g = view.graph.as_ref()?;
    let empty = p.start.is_empty() && p.wait.is_empty();
    (empty && read_all(&p.skipped) && subs_read(g, epic)).then(|| nothing_left(&p.skipped))
}

fn no_run_body(target: &str, section: &str, why: &str) -> String {
    format!(
        "No flow run for {target}: nothing is left for a run to start ({why}), so its run card is closed. \
         Clear the epic_run gate and go on as the inspan-ticket skill's \"{section}\" section says for no run."
    )
}

fn is_epic(n: &GraphNode, nodes: &HashMap<String, &GraphNode>) -> bool {
    n.sub_issues.iter().any(|s| nodes.get(&s.to_ascii_lowercase()).is_some_and(|sub| sub.state != Some("closed")))
}

fn lane_of(n: &GraphNode) -> &str {
    let t = n.track.trim();
    if t.is_empty() { &n.label } else { t }
}

pub(crate) fn target_members(g: &Graph, target: &RunTarget) -> Result<(Vec<RunIssue>, Vec<RunEntry>)> {
    let nodes: HashMap<String, &GraphNode> = g.nodes.iter().map(|n| (node_key(&n.repo, n.number), n)).collect();
    let (mut members, mut pre) = (Vec::new(), Vec::new());
    match target {
        RunTarget::Lane { lane } => {
            let want = lane.trim();
            let found: Vec<&GraphNode> = g.nodes.iter().filter(|n| lane_of(n) == want).collect();
            if found.is_empty() {
                bail!("no lane named {want:?} in the flow graph");
            }
            for n in found {
                if is_epic(n, &nodes) {
                    pre.push(RunEntry::skipped(RunIssue::of(n), "epic", "An epic runs through its sub-issues"));
                } else {
                    members.push(RunIssue::of(n));
                }
            }
        }
        RunTarget::Epic { epic } => {
            let key = epic_key(epic)?;
            let node = nodes.get(&key).ok_or_else(|| anyhow!("{epic} is not in the flow graph"))?;
            if node.sub_issues.is_empty() {
                bail!("{} has no sub-issues to run", node.label);
            }
            let mut seen = HashSet::from([key]);
            let mut stack = vec![*node];
            while let Some(n) = stack.pop() {
                if n.more_sub_issues {
                    bail!("{} has more sub-issues than one GitHub read returns, so a run would miss some", n.label);
                }
                let subs: Vec<&GraphNode> =
                    n.sub_issues.iter().filter_map(|s| nodes.get(&s.to_ascii_lowercase()).copied()).collect();
                for sub in subs.into_iter().rev() {
                    if !seen.insert(node_key(&sub.repo, sub.number)) {
                        continue;
                    }
                    if is_epic(sub, &nodes) {
                        pre.push(RunEntry::skipped(RunIssue::of(sub), "epic", NESTED_EPIC));
                        stack.push(sub);
                    } else {
                        members.push(RunIssue::of(sub));
                    }
                }
            }
        }
        RunTarget::Map { key, .. } => bail!("Jira map {key} has no members in the GitHub flow graph"),
    }
    Ok((members, pre))
}

fn nested_within(g: &Graph, nested: &[RunIssue], members: &[RunIssue]) -> BTreeMap<String, Vec<String>> {
    let nodes: HashMap<String, &GraphNode> = g.nodes.iter().map(|n| (node_key(&n.repo, n.number), n)).collect();
    let keys: HashSet<String> = members.iter().map(RunIssue::key).collect();
    let mut out = BTreeMap::new();
    for epic in nested.iter().map(RunIssue::key) {
        let (mut seen, mut stack, mut found) = (HashSet::from([epic.clone()]), vec![epic.clone()], Vec::new());
        while let Some(k) = stack.pop() {
            for s in nodes.get(&k).map(|n| n.sub_issues.as_slice()).unwrap_or_default() {
                let s = s.to_ascii_lowercase();
                if seen.insert(s.clone()) {
                    if keys.contains(&s) {
                        found.push(s.clone());
                    }
                    stack.push(s);
                }
            }
        }
        if !found.is_empty() {
            found.sort();
            out.insert(epic, found);
        }
    }
    out
}

fn epic_key(epic: &str) -> Result<String> {
    let parsed = parse_github_issue_only(epic.trim())
        .ok_or_else(|| anyhow!("epic {epic:?} is not a GitHub issue; use <owner>/<repo>#<n> or a GitHub issue URL"))?;
    let (owner, repo, number) = parsed.github_parts().ok_or_else(|| anyhow!("epic {epic:?} is not a GitHub issue"))?;
    Ok(node_key(&format!("{owner}/{repo}"), number))
}

fn not_listed(
    issue: RunIssue,
    view: &FlowView,
    graph: Option<&Graph>,
    nodes: &HashMap<String, &GraphNode>,
) -> RunEntry {
    if graph.is_none() {
        return RunEntry::new(issue, RUN_DONE, "No open ticket and no longer open in the flow");
    }
    let Some(n) = nodes.get(&issue.key()) else {
        return RunEntry::skipped(issue, "unread", OPT_IN_UNREAD);
    };
    let parent_ticket = n
        .parent
        .as_ref()
        .and_then(|p| nodes.get(&p.to_ascii_lowercase()))
        .filter(|p| p.ticket.is_some() && view.parent_held.contains_key(&issue.key()));
    let locked = n.opt_in.as_ref().and_then(|o| o.locked);
    if n.state == Some("closed") {
        RunEntry::skipped(issue, "closed", "Closed")
    } else if n.ticket.is_some() {
        RunEntry::skipped(issue, "running", OPT_IN_RUNNING)
    } else if n.external {
        RunEntry::skipped(issue, "external", OPT_IN_EXTERNAL)
    } else if let Some(p) = parent_ticket {
        let why = format!("Its epic {} has a ticket running", p.label);
        RunEntry::skipped(issue, "parentTicket", why)
    } else if locked == Some(OPT_IN_UNCOVERED) {
        RunEntry::skipped(issue, "uncovered", OPT_IN_UNCOVERED)
    } else {
        RunEntry::skipped(issue, "outside", "Outside the flow.optIn filter")
    }
}

pub(crate) fn cycle_keys(view: &FlowView) -> HashSet<String> {
    let edges: Vec<(String, String)> = view
        .blocked
        .iter()
        .flat_map(|b| {
            let from = node_key(&b.issue.repo, b.issue.number);
            b.blockers.iter().map(move |r| (from.clone(), node_key(&r.repo, r.number)))
        })
        .chain(view.held_blockers.iter().cloned())
        .collect();
    let mut keys: Vec<String> = edges.iter().flat_map(|(a, b)| [a.clone(), b.clone()]).collect();
    keys.sort();
    keys.dedup();
    crate::flow_body::find_cycles(&keys, &edges).into_iter().flat_map(|c| c.all_nodes).collect()
}

pub(crate) fn plan_run(members: &[RunIssue], inputs: RunPlanInputs<'_>, chosen: &mut HashSet<String>) -> RunPlan {
    let RunPlanInputs { view, graph, slots, cap_free, most, conflicts, elsewhere } = inputs;
    let preview = graph.is_some();
    let nodes: HashMap<String, &GraphNode> =
        graph.map(|g| g.nodes.iter().map(|n| (node_key(&n.repo, n.number), n)).collect()).unwrap_or_default();
    let mut running: HashMap<String, Vec<Option<&str>>> = HashMap::new();
    for t in &view.running {
        running.entry(node_key(&t.repo, t.number)).or_default().push(t.node.as_deref());
    }
    let ticket_nodes: HashSet<&str> = view.running.iter().filter_map(|t| t.node.as_deref()).collect();
    let runs = |m: &RunIssue| {
        m.node.as_deref().is_some_and(|n| ticket_nodes.contains(n))
            || running
                .get(&m.key())
                .is_some_and(|ns| ns.iter().any(|n| n.is_none() || m.node.is_none() || *n == m.node.as_deref()))
    };
    let stalled_nodes: HashSet<&str> = view.stalled.values().filter_map(|n| n.as_deref()).collect();
    let stalled = |m: &RunIssue| {
        !preview
            && (m.node.as_deref().is_some_and(|n| stalled_nodes.contains(n))
                || view.stalled.get(&m.key()).is_some_and(|n| m.node.is_none() || n.is_none() || m.node == *n))
    };
    let busy = if preview { 0 } else { members.iter().filter(|m| runs(m)).count() };
    let room = slots.saturating_sub(busy).min(cap_free).min(most);
    let cycles = cycle_keys(view);
    let mut status: HashMap<String, RunEntry> = HashMap::new();
    let mut start = Vec::new();
    let by_key: HashMap<String, &RunIssue> = members.iter().map(|m| (m.key(), m)).collect();
    let member = |k: &str, i: &FlowIssue| {
        by_key.get(k).filter(|m| m.node.is_none() || i.node.is_none() || m.node == i.node).copied()
    };
    for i in &view.queue {
        let k = node_key(&i.repo, i.number);
        let Some(m) = member(&k, i) else { continue };
        if elsewhere.contains(&k) {
            continue;
        }
        let entry = if stalled(m) {
            RunEntry::new((*m).clone(), RUN_STALLED, STALLED_WHY)
        } else if start.len() >= room {
            RunEntry::new((*m).clone(), RUN_READY, "Waits for a free run slot")
        } else if conflicts_with_any(&k, chosen, conflicts) {
            RunEntry::new((*m).clone(), RUN_READY, RUN_CONFLICT_WHY)
        } else {
            chosen.insert(k.clone());
            start.push(i.clone());
            RunEntry::new((*m).clone(), RUN_START, "Starts now")
        };
        status.insert(k, entry);
    }
    for b in &view.blocked {
        let k = node_key(&b.issue.repo, b.issue.number);
        let Some(m) = member(&k, &b.issue) else { continue };
        let node = nodes.get(&k);
        let entry = if stalled(m) {
            RunEntry::new((*m).clone(), RUN_STALLED, STALLED_WHY)
        } else if b.external || node.is_some_and(|n| n.external) {
            RunEntry::skipped((*m).clone(), "external", OPT_IN_EXTERNAL)
        } else if cycles.contains(&k) || node.is_some_and(|n| n.warnings.iter().any(|w| w.kind == WARN_CYCLE)) {
            RunEntry::skipped((*m).clone(), "cycle", "In a dependency cycle")
        } else {
            let mut on: Vec<String> = b.blockers.iter().map(|r| r.label.clone()).collect();
            for p in &b.pr_stack {
                if !on.contains(&p.label) {
                    on.push(p.label.clone());
                }
            }
            for c in &b.file_conflicts {
                if !on.contains(&c.label) {
                    on.push(c.label.clone());
                }
            }
            on.extend(b.unresolved.iter().cloned());
            let why = if !on.is_empty() {
                let inside = on.iter().filter(|l| members.iter().any(|m| &m.label == *l)).count();
                let scope = if inside == on.len() { "" } else { " (some outside this run)" };
                format!("Waits on {}{scope}", on.join(", "))
            } else if !b.open_prs.is_empty() {
                format!("Held by {}", crate::flow::format_open_pr_list(&b.issue.repo, &b.open_prs, false))
            } else if b.blocked_label {
                "Labelled blocked".to_string()
            } else {
                "Waits on a blocker".to_string()
            };
            RunEntry { on, ..RunEntry::new((*m).clone(), RUN_WAITING, why) }
        };
        status.insert(k, entry);
    }
    for i in &view.skipped {
        let k = node_key(&i.repo, i.number);
        if let Some(m) = member(&k, i) {
            let entry = if stalled(m) {
                RunEntry::new(m.clone(), RUN_STALLED, STALLED_WHY)
            } else {
                RunEntry::skipped(m.clone(), "skipped", "Skipped on a launch card")
            };
            status.insert(k, entry);
        }
    }
    let entries = members
        .iter()
        .map(|m| {
            let k = m.key();
            if preview && elsewhere.contains(&k) {
                RunEntry::skipped(m.clone(), "inRun", "Already in another open run")
            } else if runs(m) {
                if preview {
                    RunEntry::skipped(m.clone(), "running", OPT_IN_RUNNING)
                } else {
                    RunEntry::new(m.clone(), RUN_RUNNING, "A ticket is running")
                }
            } else if let Some(e) = status.remove(&k) {
                e
            } else if stalled(m) {
                RunEntry::new(m.clone(), RUN_STALLED, STALLED_WHY)
            } else if !preview && view.parent_held.contains_key(&k) && cycles.contains(&k) {
                RunEntry::skipped(m.clone(), "cycle", "In a dependency cycle")
            } else if !preview && view.parent_held.contains_key(&k) {
                RunEntry::new(m.clone(), RUN_WAITING, "Waits for its parent's ticket to finish")
            } else {
                not_listed(m.clone(), view, graph, &nodes)
            }
        })
        .collect();
    RunPlan { entries, start }
}

pub(crate) fn held_run_keys(view: &FlowView, held_tickets: &HashSet<String>) -> HashSet<String> {
    view.running
        .iter()
        .filter(|t| t.thread.as_ref().is_some_and(|th| held_tickets.contains(th)))
        .map(|t| node_key(&t.repo, t.number))
        .collect()
}

fn progress(entries: &[RunEntry], held: &HashSet<String>) -> RunProgress {
    tally(entries.iter().map(|e| (e.status, held.contains(&e.issue.key()))))
}

pub(crate) fn tally(statuses: impl ExactSizeIterator<Item = (&'static str, bool)>) -> RunProgress {
    let mut p = RunProgress { total: statuses.len(), ..RunProgress::default() };
    for (status, held) in statuses {
        match status {
            RUN_RUNNING if held => p.blocked += 1,
            RUN_RUNNING => p.running += 1,
            RUN_START | RUN_READY => p.ready += 1,
            RUN_WAITING => p.waiting += 1,
            RUN_SKIPPED => p.skipped += 1,
            RUN_STALLED => p.stalled += 1,
            _ => p.done += 1,
        }
    }
    p
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunArgs {
    #[serde(default)]
    pub lane: Option<String>,
    #[serde(default)]
    pub epic: Option<String>,
    #[serde(default)]
    pub slots: Option<usize>,
    #[serde(default)]
    pub membership: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub allow_open_prs: Vec<String>,
}

impl RunArgs {
    pub fn target(&self) -> Result<RunTarget> {
        let lane = self.lane.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let epic = self.epic.as_deref().map(str::trim).filter(|s| !s.is_empty());
        match (lane, epic) {
            (Some(lane), None) => Ok(RunTarget::Lane { lane: lane.to_string() }),
            (None, Some(epic)) => Ok(RunTarget::Epic { epic: epic.to_string() }),
            _ => bail!("a flow run takes exactly one of lane or epic"),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunIdArgs {
    pub run: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunChildArgs {
    pub run: String,
    pub child: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunChildAction {
    Retry,
    Drop,
}

impl RunChildAction {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "retry" => Some(RunChildAction::Retry),
            "drop" => Some(RunChildAction::Drop),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunAction {
    Pause,
    Resume,
    Cancel,
}

impl RunAction {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "pause" => Some(RunAction::Pause),
            "resume" => Some(RunAction::Resume),
            "cancel" => Some(RunAction::Cancel),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct NoticeRead {
    row: String,
    placed: Placement,
    basis: RenameBasis,
    fresh: FlowRun,
    renames: HashMap<String, String>,
}

type Placement = (String, Option<String>, BTreeSet<String>);
type RenameBasis = (HashMap<String, String>, HashSet<String>);

fn placement(run: &FlowRun) -> Placement {
    (serde_json::to_string(run).unwrap_or_default(), run.live.clone(), run.unsure.iter().cloned().collect())
}

pub(crate) type NoticeReads = HashMap<i64, NoticeRead>;

enum Late {
    Heard,
    Wait,
    Tell(String),
    TellMap(JiraRef),
}

#[derive(Clone, Debug)]
pub(crate) struct RunCardClaim {
    pub seq: i64,
    pub project_id: Option<String>,
    pub map_url: Option<String>,
}

type Watcher = (String, Option<crate::store::Stamp>);

impl Wf {
    pub(crate) fn flow_runs(&self) -> Result<Vec<FlowRun>> {
        Ok(self.run_rows()?.into_iter().map(|(run, _)| run).collect())
    }

    fn run_rows(&self) -> Result<Vec<(FlowRun, String)>> {
        let aliases = self.repo_aliases_snapshot();
        let stored = self.store.flow_runs()?;
        let nodes = self.issue_nodes.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let misses = self.node_misses.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut out = Vec::new();
        for (seq, data) in stored {
            match serde_json::from_str::<FlowRun>(&data) {
                Ok(mut run) => {
                    run.seq = seq;
                    resolve_run(&mut run, &aliases, &nodes, &misses);
                    out.push((run, data));
                }
                Err(e) => tracing::warn!("flow: run-{seq} is unreadable: {e:#}"),
            }
        }
        Ok(out)
    }

    pub(crate) async fn notice_reads(&self, want: &HashSet<i64>) -> Result<NoticeReads> {
        let mut out = HashMap::new();
        for (run, row) in self.run_rows()?.into_iter().filter(|(r, _)| want.contains(&r.seq)) {
            let fresh = self.fresh_nodes(&run).await;
            let renames = match fresh.epic() {
                Some(_) => self.verified_notice_renames(&fresh).await?,
                None => HashMap::new(),
            };
            let (placed, basis) = (placement(&run), self.rename_basis());
            out.insert(run.seq, NoticeRead { row, placed, basis, fresh, renames });
        }
        Ok(out)
    }

    fn rename_basis(&self) -> RenameBasis {
        (self.repo_identities(), self.unchecked_github_repos())
    }

    async fn notice_read(&self, seq: i64) -> Result<Option<NoticeRead>> {
        Ok(self.notice_reads(&HashSet::from([seq])).await?.remove(&seq))
    }

    fn still_current(&self, seq: i64, read: &NoticeRead) -> Result<bool> {
        let same_row = self.store.flow_runs()?.iter().any(|(s, row)| *s == seq && *row == read.row);
        Ok(same_row && self.rename_basis() == read.basis)
    }

    fn current_notice_read(&self, run: &FlowRun, reads: &NoticeReads) -> Result<Option<NoticeRead>> {
        let why = match reads.get(&run.seq) {
            Some(read) if !self.still_current(run.seq, read)? => "it changed while its notice was read from GitHub",
            Some(read) if placement(run) != read.placed => "GitHub moved its issues while its notice was read",
            Some(read) => return Ok(Some(read.clone())),
            None => "its notice was not read from GitHub before the pass",
        };
        tracing::info!("flow: run {} waits a pass to send its notice: {why}", run.id());
        self.flow_soon();
        Ok(None)
    }

    pub(crate) fn save_run(&self, run: &FlowRun) -> Result<()> {
        self.store.flow_run_update(run.seq, &serde_json::to_string(run)?)?;
        self.changed();
        Ok(())
    }

    pub(crate) fn find_run(&self, id: &str) -> Result<FlowRun> {
        let want = id.trim();
        self.flow_runs()?.into_iter().find(|r| r.id() == want).ok_or_else(|| anyhow!("no flow run {want:?}"))
    }

    pub(crate) fn run_views(&self, view: &FlowView) -> Result<Vec<RunView>> {
        let runs = self.flow_runs()?;
        let none = HashSet::new();
        let held_threads = self.held_tickets()?;
        let held = held_run_keys(view, &held_threads);
        let mapped = runs.iter().any(|r| r.map().is_some());
        let (links, pending) = if mapped { self.store.open_links_and_pending()? } else { (Vec::new(), Vec::new()) };
        let maps = if mapped { Some(self.map_board(&runs, view, &links, &pending, &held_threads)?) } else { None };
        let mut out = Vec::new();
        for run in visible_runs(&runs) {
            let still_held = if run.holds() { Vec::new() } else { run.held_keys() };
            if let Some(v) = maps.as_ref().and_then(|board| self.map_run_view(run, board)) {
                out.push(v);
                continue;
            }
            let plan = plan_run(
                &run.members,
                RunPlanInputs {
                    view,
                    graph: None,
                    slots: run.slots,
                    cap_free: 0,
                    most: 0,
                    conflicts: None,
                    elsewhere: &none,
                },
                &mut HashSet::new(),
            );
            let target = match (&run.target, &run.live) {
                (RunTarget::Epic { .. }, Some(live)) => RunTarget::Epic { epic: live.clone() },
                _ => run.target.clone(),
            };
            out.push(RunView {
                id: run.id(),
                target,
                slots: run.slots,
                state: run.state,
                started_at: run.started_at.clone(),
                updated_at: run.updated_at.clone(),
                progress: progress(&plan.entries, &held),
                members: plan.entries,
                nested: run.nested.clone(),
                held: still_held,
                epic_node: run.epic_node.clone(),
                map: None,
            });
        }
        Ok(out)
    }

    pub(crate) fn run_finished(
        run: &FlowRun,
        entries: &[RunEntry],
        closed: &HashSet<String>,
        read_ok: impl Fn(&str) -> bool,
    ) -> bool {
        let sure = |k: &String| !run.unsure.contains(k);
        entries.iter().all(|e| settled(e, &read_ok) && sure(&e.issue.key()))
            && run.running.iter().all(|k| sure(k) && key_done(k, entries, closed, &read_ok))
    }

    pub(crate) async fn finish_run(
        &self,
        run: &FlowRun,
        entries: &[RunEntry],
        closed: &HashSet<String>,
        read_ok: impl Fn(&str) -> bool,
        reads: &NoticeReads,
    ) -> Result<()> {
        let before = run;
        let Some(NoticeRead { fresh: mut run, renames, .. }) = self.current_notice_read(run, reads)? else {
            return Ok(());
        };
        if run.shifted(before, entries) {
            tracing::info!("flow: run {} waits a pass to finish: GitHub moved or could not place its issues", run.id());
            return Ok(());
        }
        run.set_state(RunState::Done, self.clock.now());
        let open = |k: &String| !key_done(k, entries, closed, &read_ok);
        let warn: Vec<String> = run
            .nested
            .iter()
            .map(RunIssue::key)
            .filter(|k| !run.told.contains(k) && !run.warned.contains(k))
            .filter(|k| run.within.get(k).is_some_and(|ks| ks.iter().any(open)))
            .collect();
        run.warned.extend(warn);
        let notice = self.run_epic_ref(&run)?.map(|epic| (epic, renames));
        run.unheard = notice.is_some();
        run.skipped = match notice {
            Some(_) => entries.iter().filter(|e| e.status == RUN_SKIPPED).map(|e| e.issue.key()).collect(),
            None => Vec::new(),
        };
        self.save_run(&run)?;
        let skipped = skipped_keys(entries);
        let left = match skipped.as_slice() {
            [] => String::new(),
            s => format!("; skipped and still open: {}", s.join(", ")),
        };
        self.flow_event(&format!("Flow run {} finished: nothing in {} is left to launch{left}", run.id(), run.target));
        if let Some((epic, renames)) = notice {
            let body = finished_body(&run, &epic, &skipped);
            if !self.tell_watchers(&run, &renames, &body, Some("the run finished")).await?.is_empty() {
                self.save_heard(&run)?;
            }
        }
        Ok(())
    }

    pub(crate) async fn late_skipped_reads(&self) -> Result<(HashSet<i64>, HashSet<String>)> {
        let (mut read, mut keys) = (HashSet::new(), Vec::new());
        for run in self.flow_runs()?.into_iter().filter(|r| r.unheard && r.state == RunState::Done && r.map().is_none())
        {
            if !self.epic_watchers(&run, &self.notice_renames(&run)?)?.0.is_empty() {
                read.insert(run.seq);
                keys.extend(run.skipped);
            }
        }
        Ok((read, self.closed_keys(&keys).await))
    }

    pub(crate) async fn tell_late_watchers(
        &self,
        runs: &[FlowRun],
        reads: &(HashSet<i64>, HashSet<String>),
        notices: &NoticeReads,
    ) -> Result<()> {
        for run in runs.iter().filter(|r| r.unheard) {
            Box::pin(self.late_notice(run, runs, reads, notices)).await?;
        }
        Ok(())
    }

    pub(crate) fn late_notices_due(
        &self,
        runs: &[FlowRun],
        reads: &(HashSet<i64>, HashSet<String>),
    ) -> Result<Vec<i64>> {
        let mut due = Vec::new();
        for run in runs.iter().filter(|r| r.unheard) {
            if let Late::Tell(_) = self.late(run, runs, reads)? {
                due.push(run.seq);
            }
        }
        Ok(due)
    }

    fn late(&self, run: &FlowRun, runs: &[FlowRun], reads: &(HashSet<i64>, HashSet<String>)) -> Result<Late> {
        let finished = matches!(run.state, RunState::Done | RunState::Cancelled);
        if let Some(map) = run.map() {
            if !finished {
                return Ok(Late::Heard);
            }
            if self.epic_watchers(run, &HashMap::new())?.0.is_empty() {
                return Ok(Late::Wait);
            }
            return Ok(Late::TellMap(map));
        }
        let rerun =
            |e: &String| runs.iter().any(|r| r.seq > run.seq && !r.members.is_empty() && self.run_on_epic(r, e));
        let Some(epic) = self.run_epic_ref(run)?.filter(|e| finished && !rerun(e)) else {
            return Ok(Late::Heard);
        };
        let unread = run.state == RunState::Done && !reads.0.contains(&run.seq);
        if unread || self.epic_watchers(run, &self.notice_renames(run)?)?.0.is_empty() {
            return Ok(Late::Wait);
        }
        Ok(Late::Tell(epic))
    }

    async fn late_notice(
        &self,
        run: &FlowRun,
        runs: &[FlowRun],
        reads: &(HashSet<i64>, HashSet<String>),
        notices: &NoticeReads,
    ) -> Result<()> {
        let epic = match self.late(run, runs, reads)? {
            Late::Heard => return self.save_heard(run),
            Late::Wait => return Ok(()),
            Late::TellMap(map) => {
                self.deliver_map_unheard(run.seq, &map).await?;
                return Ok(());
            }
            Late::Tell(epic) => epic,
        };
        let closed = &reads.1;
        let Some(NoticeRead { fresh, renames, .. }) = self.current_notice_read(run, notices)? else {
            return Ok(());
        };
        let epic = self.run_epic_ref(&fresh)?.unwrap_or(epic);
        let body = if run.state == RunState::Done {
            let open = fresh.members.iter().filter(|m| run.skipped.contains(&m.key()) && !closed.contains(&m.key()));
            finished_body(run, &epic, &open.map(|m| format!("{}#{}", m.repo, m.number)).collect::<Vec<_>>())
        } else {
            cancelled_body(run, &epic)
        };
        if self.tell_watchers(&fresh, &renames, &body, None).await?.is_empty() {
            return Ok(());
        }
        self.save_heard(run)
    }

    async fn save_run_keeping_notice(&self, run: &mut FlowRun, unheard: bool) -> Result<()> {
        let _g = self.lock.lock().await;
        run.unheard = unheard || self.find_run(&run.id())?.unheard;
        self.save_run(run)
    }

    pub(crate) fn save_heard(&self, run: &FlowRun) -> Result<()> {
        self.store.flow_run_edit(run.seq, false, |raw| {
            let mut heard: FlowRun = serde_json::from_str(raw)?;
            if !heard.unheard && heard.skipped.is_empty() {
                return Ok(None);
            }
            heard.unheard = false;
            heard.skipped.clear();
            Ok(Some(serde_json::to_string(&heard)?))
        })?;
        Ok(())
    }

    pub(crate) fn late_notice_on_join(&self, ln: &Link) -> Result<()> {
        if !ln.closed && ln.parent == BOARD {
            let runs = self.flow_runs()?;
            let map = self.jira_ticket(ln.identity.issue.as_deref().unwrap_or(&ln.label));
            let due = runs.iter().any(|r| {
                r.unheard || (r.state == RunState::Active && map.is_some() && r.map().as_ref() == map.as_ref())
            });
            if due {
                self.flow_soon();
            }
        }
        Ok(())
    }

    pub(crate) fn nested_due(
        &self,
        run: &FlowRun,
        entries: &[RunEntry],
        closed: &HashSet<String>,
        read_ok: impl Fn(&str) -> bool,
    ) -> Result<bool> {
        Ok(self.run_epic_ref(run)?.is_some() && !nested_ready(run, entries, closed, read_ok).is_empty())
    }

    pub(crate) async fn nested_done(
        &self,
        run: &FlowRun,
        entries: &[RunEntry],
        closed: &HashSet<String>,
        read_ok: impl Fn(&str) -> bool,
        reads: &NoticeReads,
    ) -> Result<()> {
        let Some(epic) = self.run_epic_ref(run)? else { return Ok(()) };
        let ready = nested_ready(run, entries, closed, read_ok);
        if ready.is_empty() {
            return Ok(());
        }
        let Some(NoticeRead { fresh, renames, .. }) = self.current_notice_read(run, reads)? else {
            return Ok(());
        };
        if fresh.shifted(run, entries) {
            return Ok(());
        }
        let epic = self.run_epic_ref(&fresh)?.unwrap_or(epic);
        if self.epic_watchers(&fresh, &renames)?.0.is_empty() {
            return Ok(());
        }
        let labels: Vec<&str> = ready.iter().map(|(n, _)| n.label.as_str()).collect();
        let below: HashSet<&String> = ready.iter().filter_map(|(n, _)| run.within.get(&n.key())).flatten().collect();
        let skipped = skipped_keys(entries.iter().filter(|e| below.contains(&e.issue.key())));
        let state = if skipped.is_empty() { "done" } else { "done or skipped" };
        let mut body = match labels.as_slice() {
            [one] => format!(
                "Every sub-issue of nested epic {one} in flow run {} is {state}. As the watcher of epic {epic}, \
                 close {one} once all its sub-issues are closed, so the issues it blocks can launch.",
                run.id()
            ),
            many => format!(
                "Every sub-issue of nested epics {} in flow run {} is {state}. As the watcher of epic {epic}, \
                 close them in that order, each once all its sub-issues are closed, so the issues they block can \
                 launch.",
                many.join(", then "),
                run.id()
            ),
        };
        body.push_str(&skipped_clause(&skipped));
        self.tell_watchers(&fresh, &renames, &body, None).await?;
        let mut saved = run.clone();
        for (n, done) in &ready {
            if *done {
                saved.told.push(n.key());
            } else {
                saved.warned.push(n.key());
            }
        }
        saved.touch(self.now());
        self.save_run(&saved)
    }

    async fn look_up_nodes(&self, ids: &[(String, String)], what: &str) -> HashSet<String> {
        let mut by_owner: BTreeMap<String, Vec<&(String, String)>> = BTreeMap::new();
        for id in ids {
            let owner = id.1.split_once('/').map_or("", |(o, _)| o).to_ascii_lowercase();
            by_owner.entry(owner).or_default().push(id);
        }
        let mut placed = HashSet::new();
        for chunk in by_owner.values().flat_map(|ids| ids.chunks(100)) {
            let owner = chunk.first().and_then(|(_, r)| r.split_once('/')).map_or("", |(o, _)| o);
            let ids: Vec<&String> = chunk.iter().map(|(id, _)| id).collect();
            let (mut found, mut gone) = match self.ask_nodes(&ids, owner, what).await {
                Some(answer) => answer,
                None if owner.is_empty() => continue,
                None => (IssueNodes::new(), false),
            };
            let rest: Vec<&String> = ids.iter().copied().filter(|id| !found.contains_key(*id)).collect();
            if !rest.is_empty() && !owner.is_empty() {
                match self.ask_nodes(&rest, "", what).await {
                    Some((more, still)) => {
                        found.extend(more);
                        gone = still;
                    }
                    None => gone = false,
                }
            }
            let mut nodes = self.issue_nodes.lock().unwrap_or_else(|e| e.into_inner());
            let mut misses = self.node_misses.lock().unwrap_or_else(|e| e.into_inner());
            for id in ids {
                match found.get(id) {
                    Some((repo, number)) => {
                        let number = *number;
                        nodes.retain(|other, (r, k)| other == id || *k != number || !r.eq_ignore_ascii_case(repo));
                        nodes.insert(id.clone(), (repo.clone(), number));
                        misses.remove(id);
                        placed.insert(id.clone());
                    }
                    None if gone => {
                        nodes.remove(id);
                        misses.insert(id.clone());
                    }
                    None => {}
                }
            }
        }
        placed
    }

    async fn ask_nodes(&self, ids: &[&String], owner: &str, what: &str) -> Option<(IssueNodes, bool)> {
        let vars = json!({ "ids": ids });
        let resp = match crate::github::as_owner(owner, self.github.graphql(ISSUE_NODES_QUERY, vars)).await {
            Ok(resp) => resp,
            Err(e) => {
                tracing::warn!("flow: looking up {what} by node id failed: {e:#}");
                return None;
            }
        };
        let Some(listed) = resp["data"]["nodes"].as_array() else {
            let why = crate::github::errors(&resp).unwrap_or_default();
            tracing::warn!("flow: looking up {what} by node id failed: {why}");
            return None;
        };
        let gone = resp["errors"].as_array().is_none_or(|es| es.iter().all(|e| e["type"] == "NOT_FOUND"));
        let found = ids
            .iter()
            .zip(listed.iter().chain(std::iter::repeat(&Value::Null)))
            .filter_map(|(id, n)| {
                let repo = n["repository"]["nameWithOwner"].as_str().filter(|r| r.contains('/'))?;
                (n["id"] == id.as_str()).then(|| Some(((*id).clone(), (repo.to_string(), n["number"].as_u64()?))))?
            })
            .collect();
        Some((found, gone))
    }

    pub(crate) async fn refresh_run_nodes(&self) {
        let runs = match self.flow_runs() {
            Ok(runs) => runs,
            Err(e) => {
                tracing::warn!("flow: reading the runs to look up their issues failed: {e:#}");
                return;
            }
        };
        let now = self.clock.now();
        let due = {
            let mut at = self.nodes_checked.lock().unwrap_or_else(|e| e.into_inner());
            let due = at.is_none_or(|t| now.duration_since(t) >= NODE_RECHECK);
            if due {
                *at = Some(now);
            }
            due
        };
        let mut ids: Vec<(String, String)> = {
            let nodes = self.issue_nodes.lock().unwrap_or_else(|e| e.into_inner());
            let misses = self.node_misses.lock().unwrap_or_else(|e| e.into_inner());
            let unknown = |(id, _, _): &(String, String, u64)| due || (!nodes.contains_key(id) && !misses.contains(id));
            let held = runs.iter().filter(|r| r.holds() || r.owes_notices()).flat_map(FlowRun::node_ids);
            held.filter(unknown).map(|(id, repo, _)| (id, repo)).collect()
        };
        ids.sort();
        ids.dedup_by(|a, b| a.0 == b.0);
        if !ids.is_empty() {
            self.look_up_nodes(&ids, "flow run issues").await;
            self.changed();
        }
    }

    async fn fresh_nodes(&self, run: &FlowRun) -> FlowRun {
        let ids = run.node_ids();
        let asks: Vec<(String, String)> = ids.iter().map(|(id, repo, _)| (id.clone(), repo.clone())).collect();
        let placed = self.look_up_nodes(&asks, &format!("run {}'s issues", run.id())).await;
        let mut fresh = run.clone();
        let aliases = self.repo_aliases_snapshot();
        let nodes = self.issue_nodes.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let misses = self.node_misses.lock().unwrap_or_else(|e| e.into_inner()).clone();
        resolve_run(&mut fresh, &aliases, &nodes, &misses);
        let here = |id: &String, number: u64| placed.contains(id) && nodes.get(id).is_some_and(|(_, n)| *n == number);
        fresh.unplaced = ids.into_iter().filter(|(id, _, n)| !here(id, *n)).map(|(id, _, _)| id).collect();
        let open = |id: &String| !placed.contains(id) && !misses.contains(id);
        let issues = fresh.members.iter().chain(&fresh.nested).filter_map(|i| Some((i.key(), i.node.clone()?)));
        let tracked = fresh.tracked.iter().map(|(k, id)| (k.clone(), id.clone()));
        let unconfirmed: Vec<String> = issues.chain(tracked).filter(|(_, id)| open(id)).map(|(k, _)| k).collect();
        fresh.unsure.extend(unconfirmed);
        fresh
    }

    pub(crate) fn run_watchers(&self, run: &FlowRun) -> Vec<String> {
        let prefix = format!("{RUN_WATCHER}{}:", run.seq);
        match self.store.meta_prefixed(&prefix) {
            Ok(rows) => rows.into_iter().filter_map(|(k, _)| k.strip_prefix(&prefix).map(String::from)).collect(),
            Err(e) => {
                tracing::warn!("flow: reading {}'s watchers failed: {e:#}", run.id());
                Vec::new()
            }
        }
    }

    pub(crate) fn add_run_watchers(&self, run: &str, threads: &[String]) {
        let Some(seq) = run.strip_prefix("run-") else { return };
        for t in threads {
            if let Err(e) = self.store.meta_set(&format!("{RUN_WATCHER}{seq}:{t}"), "1") {
                tracing::warn!("flow: recording {t} as {run}'s watcher failed: {e:#}");
            }
        }
    }

    async fn verified_notice_renames(&self, run: &FlowRun) -> Result<HashMap<String, String>> {
        let known = self.repo_identities();
        let mine = |k: &String| known.get(k).is_some_and(|r| r.eq_ignore_ascii_case(k));
        let current = self.cached_notice_renames(run)?;
        let live = run.live_epic(&current).and_then(|e| e.rsplit_once('#').map(|(r, _)| r.to_string()));
        let moved = |k: &String| {
            run.members.iter().chain(&run.nested).any(|i| i.renamed_from().is_some_and(|o| o.eq_ignore_ascii_case(k)))
        };
        let names_epic =
            |k: &String| live.as_deref().is_some_and(|l| canonicalize_repo(&current, k).eq_ignore_ascii_case(l));
        let unchecked = self.unchecked_github_repos();
        let named = self.watcher_slugs();
        let short = |u: &String| u.rsplit_once('/').map(|(_, name)| name.to_string());
        let watched = |u: &&String| {
            named.iter().any(|s| s.eq_ignore_ascii_case(u) || short(u).is_some_and(|n| n.eq_ignore_ascii_case(s)))
        };
        let mut evidence: Vec<&String> = current.keys().filter(|k| moved(k) || (!mine(k) && names_epic(k))).collect();
        evidence.extend(unchecked.iter().filter(watched));
        evidence.sort();
        evidence.dedup();
        let deadline = tokio::time::Instant::now() + EPIC_PREVIEW;
        let checks = futures_util::future::join_all(evidence.iter().map(|old| async move {
            tokio::time::timeout_at(deadline, self.verify_github_repo_canonical(old))
                .await
                .unwrap_or_else(|_| Err(anyhow!("GitHub took over {EPIC_PREVIEW:?}")))
        }))
        .await;
        let mut unverified = Vec::new();
        for (old, check) in evidence.into_iter().zip(checks) {
            match check {
                Ok(Some(_)) => {}
                Ok(None) => {
                    self.mark_github_repo_unchecked(old);
                    unverified.push(old.clone());
                }
                Err(e) => {
                    tracing::warn!("flow: checking {old} before telling run {}'s watchers failed: {e:#}", run.id());
                    self.mark_github_repo_unchecked(old);
                    unverified.push(old.clone());
                }
            }
        }
        let mut renames = self.notice_renames(run)?;
        for old in unverified {
            renames.insert(old.clone(), old);
        }
        Ok(renames)
    }

    fn cached_notice_renames(&self, run: &FlowRun) -> Result<HashMap<String, String>> {
        let held: Vec<FlowRun> = self.flow_runs()?.into_iter().rev().filter(FlowRun::holds).collect();
        Ok(self.cached_run_renames(std::iter::once(run).chain(&held)))
    }

    fn notice_renames(&self, run: &FlowRun) -> Result<HashMap<String, String>> {
        let held: Vec<FlowRun> = self.flow_runs()?.into_iter().rev().filter(FlowRun::holds).collect();
        Ok(self.run_renames(std::iter::once(run).chain(&held)))
    }

    fn run_epic_ref(&self, run: &FlowRun) -> Result<Option<String>> {
        Ok(run.live_epic(&self.notice_renames(run)?))
    }

    pub(crate) fn epic_watchers(
        &self,
        run: &FlowRun,
        renames: &HashMap<String, String>,
    ) -> Result<(Vec<Watcher>, Vec<Card>)> {
        let bound = |t: String| -> Result<Watcher> {
            let binding = self.store.link_get(&t)?.map(|l| l.stamp());
            Ok((t, binding))
        };
        if let Some(map) = run.map() {
            let cards: Vec<Card> = self
                .cards()?
                .into_iter()
                .filter(|c| c.run.as_ref().is_some_and(|rc| self.run_card_is_map(rc, &map)))
                .collect();
            let mut tickets: Vec<Watcher> = Vec::new();
            for l in self.store.children(BOARD, true)? {
                if !l.closed
                    && self.jira_ticket(l.identity.issue.as_deref().unwrap_or(&l.label)).as_ref() == Some(&map)
                    && !tickets.iter().any(|(t, _)| *t == l.child)
                {
                    tickets.push((l.child.clone(), Some(l.stamp())));
                }
            }
            return Ok((tickets, cards));
        }
        let Some(epic) = run.live_epic(renames) else { return Ok((Vec::new(), Vec::new())) };
        let same = |e: &str| run.placed() && epic_key(e).is_ok_and(|k| canon_key(renames, &k) == epic);
        let cards: Vec<Card> =
            self.cards()?.into_iter().filter(|c| c.run.as_ref().is_some_and(|r| same(&r.epic))).collect();
        let mut tickets: Vec<Watcher> =
            cards.iter().filter_map(|c| c.ticket.clone()).map(bound).collect::<Result<_>>()?;
        for t in self.run_watchers(run) {
            let open = self.store.link_get(&t)?.filter(|l| !l.closed && l.parent == BOARD);
            if let Some(l) = open
                && !tickets.iter().any(|(have, _)| *have == t)
            {
                tickets.push((t, Some(l.stamp())));
            }
        }
        let parsed = epic.rsplit_once('#').and_then(|(r, n)| Some((r.to_string(), n.parse::<u64>().ok()?)));
        if let Some((repo, n)) = parsed.filter(|_| run.placed()) {
            for (t, binding) in self.epic_ticket_threads(renames, &repo, n)? {
                if !tickets.iter().any(|(have, _)| *have == t) {
                    tickets.push((t, binding));
                }
            }
        }
        Ok((tickets, cards))
    }

    async fn keep_confirmed_watchers(&self, run: &FlowRun, read: &NoticeRead) -> Result<()> {
        let _g = self.lock.lock().await;
        if self.rename_basis() == read.basis {
            let (watchers, _) = self.epic_watchers(run, &read.renames)?;
            self.add_run_watchers(&run.id(), &watchers.into_iter().map(|(t, _)| t).collect::<Vec<_>>());
        }
        Ok(())
    }

    async fn locked_notice_read(&self, seq: i64) -> Result<(tokio::sync::MutexGuard<'_, ()>, Option<NoticeRead>)> {
        for _ in 1..NOTICE_TRIES {
            let early = self.notice_read(seq).await?;
            let g = self.lock.lock().await;
            if let Some(read) = early
                && self.still_current(seq, &read)?
            {
                return Ok((g, Some(read)));
            }
        }
        let g = self.lock.lock().await;
        Ok((g, self.notice_read(seq).await?))
    }

    async fn tell_started(&self, run: &FlowRun) -> Result<Vec<String>> {
        let (_g, read) = self.locked_notice_read(run.seq).await?;
        let Some(NoticeRead { fresh, renames, .. }) = read.filter(|r| r.fresh.holds()) else {
            return Ok(Vec::new());
        };
        let note = format!("answered: {START_RUN} ({})", run.id());
        self.tell_watchers(&fresh, &renames, &started_body(run), Some(&note)).await
    }

    pub(crate) async fn tell_watchers(
        &self,
        run: &FlowRun,
        renames: &HashMap<String, String>,
        body: &str,
        note: Option<&str>,
    ) -> Result<Vec<String>> {
        let target = run.epic().map(String::from).unwrap_or_else(|| run.target.to_string());
        let (routed, cards) = self.epic_watchers(run, renames)?;
        for c in cards.iter().filter(|_| note.is_some()) {
            self.store.waiting_resolve_seq(BOARD, c.seq, note, &self.now())?;
        }
        for (t, binding) in &routed {
            let handle = self.store.msg_new(BOARD, t, "reply", body, &self.now())?;
            let msg = format!(
                "{}\n{}",
                crate::wf::header("reply", BOARD, &handle, None),
                crate::wf::capped(body, &handle, self.config().reply_cap)
            );
            if let Err(e) = self.send_wake_bound(t, *binding, &msg, &handle).await {
                tracing::warn!("flow: telling {t} about {target}'s run failed: {e:#}");
            }
        }
        let tickets: Vec<String> = routed.into_iter().map(|(t, _)| t).collect();
        if run.epic().is_some() {
            self.add_run_watchers(&run.id(), &tickets);
        }
        if !cards.is_empty() || !tickets.is_empty() {
            self.changed();
        }
        Ok(tickets)
    }

    pub(crate) async fn offer_epic_run(&self, thread: &str, offer: &Value) -> Result<Option<String>> {
        let offer: EpicOffer = serde_json::from_value(offer.clone())?;
        let (card, queued) = {
            let (_g, _dispatch) = self.lock_recipient(thread).await?;
            self.store.meta_set(&format!("{EPIC_OFFER}{thread}"), &serde_json::to_string(&offer)?)?;
            match self.store.link_get(thread)?.filter(|l| !l.closed && l.parent == BOARD) {
                Some(ln) => {
                    let queued = self.epic_offer_on_join(&ln)?;
                    let card = self
                        .cards()?
                        .into_iter()
                        .find(|c| c.run.is_some() && c.ticket.as_deref() == Some(thread))
                        .map(|c| c.id);
                    (card, queued)
                }
                None => (None, None),
            }
        };
        if let Some(handle) = queued
            && let Err(e) = self.deliver_queued(thread, &handle).await
        {
            tracing::warn!("flow: telling {thread} about its running Jira map failed, so the watcher retries: {e:#}");
        }
        Ok(card)
    }

    pub(crate) fn unheld_keys(&self) -> Result<HashSet<String>> {
        let mut out = HashSet::new();
        for r in self.flow_runs()? {
            let Some(epic) = r.epic() else { continue };
            if r.holds() {
                out.extend(r.members.iter().map(RunIssue::key));
            } else if r.state == RunState::Done {
                let live = r.live_epic(&self.run_renames(std::iter::once(&r)));
                let parents: Vec<String> = self
                    .epic_canon_key(epic)
                    .ok()
                    .into_iter()
                    .chain(live)
                    .chain(r.nested.iter().map(RunIssue::key))
                    .collect();
                for m in &r.members {
                    out.extend(parents.iter().map(|p| under_key(&m.key(), p)));
                }
            }
        }
        Ok(out)
    }

    pub(crate) fn epic_canon_key(&self, epic: &str) -> Result<String> {
        Ok(canon_key(&self.run_aliases(), &epic_key(epic)?))
    }

    pub(crate) fn run_aliases(&self) -> HashMap<String, String> {
        let mut aliases = self.repo_aliases_snapshot();
        for k in self.unchecked_github_repos() {
            aliases.remove(&k);
        }
        aliases
    }

    fn run_on_epic(&self, run: &FlowRun, key: &str) -> bool {
        if !run.placed() {
            return false;
        }
        let renames = self.run_renames(std::iter::once(run));
        run.live_epic(&renames).is_some_and(|e| e == canon_key(&renames, key))
    }

    fn run_renames<'a>(&self, runs: impl IntoIterator<Item = &'a FlowRun>) -> HashMap<String, String> {
        let mut renames = self.cached_run_renames(runs);
        for k in self.unchecked_github_repos() {
            renames.insert(k.clone(), k);
        }
        renames
    }

    fn cached_run_renames<'a>(&self, runs: impl IntoIterator<Item = &'a FlowRun>) -> HashMap<String, String> {
        let mut renames = self.repo_identities();
        for i in runs.into_iter().flat_map(|r| r.members.iter().chain(&r.nested)) {
            if let Some(old) = i.renamed_from() {
                renames.entry(old.to_ascii_lowercase()).or_insert_with(|| i.repo.clone());
            }
        }
        renames
    }

    fn moved_run_slugs(&self, slugs: &[String]) -> Result<Vec<String>> {
        let held: Vec<FlowRun> = self.flow_runs()?.into_iter().filter(FlowRun::holds).collect();
        if held.is_empty() {
            return Ok(Vec::new());
        }
        let unchecked = self.unchecked_github_repos();
        let lost = self.lost_github_redirects();
        let mut with_lost = lost.clone();
        with_lost.extend(self.cached_run_renames(&held));
        let maps: Vec<HashMap<String, String>> =
            [self.cached_run_renames(&held), self.cached_run_renames(held.iter().rev()), with_lost]
                .into_iter()
                .chain(held.iter().map(|r| self.cached_run_renames(std::iter::once(r))))
                .collect();
        let mut live: HashSet<String> = HashSet::new();
        for renames in &maps {
            let keys =
                held.iter().flat_map(|r| r.live_epic(renames).into_iter().chain(r.nested.iter().map(RunIssue::key)));
            live.extend(
                keys.filter_map(|k| {
                    k.rsplit_once('#').map(|(r, _)| canonicalize_repo(renames, r).to_ascii_lowercase())
                }),
            );
        }
        let named = |slug: &String| -> Vec<String> {
            let k = slug.to_ascii_lowercase();
            if k.contains('/') {
                return vec![k];
            }
            let name_is = |r: &&String| r.rsplit_once('/').is_some_and(|(_, name)| name == k);
            let mut out: Vec<String> =
                maps.iter().flat_map(|m| m.keys()).chain(&unchecked).filter(name_is).cloned().collect();
            out.sort();
            out.dedup();
            out
        };
        let path = |renames: &HashMap<String, String>, k: &str| {
            let mut hops: Vec<String> = Vec::new();
            let mut cur = k.to_string();
            while hops.len() < 2 * REDIRECT_HOPS && !hops.contains(&cur) {
                match renames.get(&cur) {
                    Some(to) if !to.eq_ignore_ascii_case(&cur) => {
                        hops.push(cur);
                        cur = to.to_ascii_lowercase();
                    }
                    _ => break,
                }
            }
            let reaches = live.contains(&cur) || hops.iter().any(|h| live.contains(h) || lost.contains_key(h));
            if reaches { hops } else { Vec::new() }
        };
        let moved_away: HashSet<String> = held
            .iter()
            .flat_map(|r| r.members.iter().chain(&r.nested))
            .filter_map(|i| i.renamed_from().map(str::to_ascii_lowercase))
            .collect();
        let mut out: Vec<String> = Vec::new();
        for k in slugs.iter().flat_map(named) {
            let retry = (unchecked.contains(&k) || moved_away.contains(&k)).then(|| k.clone());
            for slug in retry.into_iter().chain(maps.iter().flat_map(|m| path(m, &k))) {
                if !out.contains(&slug) {
                    out.push(slug);
                }
            }
        }
        Ok(out)
    }

    pub(crate) async fn recheck_run_slugs(&self, slugs: &[String]) {
        let _publish = PublishRepoChanges::new(self);
        self.recheck_run_chain(slugs).await;
    }

    pub(crate) fn rechecks_launches(&self) -> Result<bool> {
        Ok(self.epic_preview_on() && self.flow_runs()?.iter().any(FlowRun::holds))
    }

    async fn recheck_run_chain(&self, slugs: &[String]) {
        let deadline = tokio::time::Instant::now() + EPIC_PREVIEW;
        let mut asked: Vec<String> = Vec::new();
        let mut next = slugs.to_vec();
        for hop in 0..=REDIRECT_HOPS {
            let due: Vec<String> = match self.moved_run_slugs(&next) {
                Ok(due) => due.into_iter().filter(|s| !asked.contains(s)).collect(),
                Err(e) => {
                    tracing::warn!("flow: reading the runs to recheck {next:?} failed: {e:#}");
                    return;
                }
            };
            if due.is_empty() {
                return;
            }
            if hop == REDIRECT_HOPS {
                for slug in &due {
                    tracing::warn!(
                        "flow: {slug} still redirects after {REDIRECT_HOPS} rechecked hops, so it stays unmatched"
                    );
                    self.mark_github_repo_unchecked(slug);
                }
                return;
            }
            let checks = futures_util::future::join_all(due.iter().map(|slug| async move {
                let check = tokio::time::timeout_at(deadline, self.verify_github_repo_canonical(slug))
                    .await
                    .unwrap_or_else(|_| Err(anyhow!("GitHub took over {EPIC_PREVIEW:?}")));
                match check {
                    Ok(Some(fresh)) if !fresh.eq_ignore_ascii_case(slug) => Some(fresh),
                    Ok(Some(_)) => None,
                    Ok(None) => {
                        self.mark_github_repo_unchecked(slug);
                        None
                    }
                    Err(e) => {
                        tracing::warn!("flow: rechecking {slug}, an old slug of a held run's repo, failed: {e:#}");
                        self.mark_github_repo_unchecked(slug);
                        None
                    }
                }
            }))
            .await;
            next = checks.into_iter().flatten().collect();
            asked.extend(due);
        }
    }

    pub(crate) async fn recheck_watcher_slugs(&self) {
        let slugs = self.watcher_slugs();
        self.recheck_run_slugs(&slugs).await;
    }

    fn watcher_slugs(&self) -> Vec<String> {
        let links = match self.store.children(BOARD, true) {
            Ok(links) => links,
            Err(e) => {
                tracing::warn!("flow: reading the board's tickets to recheck their repos failed: {e:#}");
                return Vec::new();
            }
        };
        let mut slugs: Vec<String> = Vec::new();
        for ln in links.iter().filter(|l| !l.closed) {
            match ln.identity.issue.as_deref().and_then(parse_github_issue_only) {
                Some(issue) => slugs.push(issue.scope),
                None => {
                    slugs.extend(self.label_slugs(&ln.child, &ln.label, ln.project.as_deref()));
                }
            }
        }
        slugs
    }

    pub(crate) fn label_slugs(&self, thread: &str, label: &str, project: Option<&str>) -> Vec<String> {
        let live = self.live_of(thread).unwrap_or(Value::Null);
        let repo = self.place(project, &live).0.as_str().map(String::from);
        let full = parse_github_issue_only(label).map(|i| i.scope);
        let short = label.split_once('#').map(|(name, _)| name.to_string());
        repo.into_iter().chain(full).chain(short).collect()
    }

    pub(crate) fn run_watch(&self) -> Result<RunWatch> {
        let mut watch = RunWatch::default();
        let runs: Vec<FlowRun> = self.flow_runs()?.into_iter().rev().filter(|r| r.holds()).collect();
        watch.renames = self.run_renames(&runs);
        watch.maps = runs.iter().filter_map(FlowRun::map).collect();
        for run in runs.iter().filter(|r| r.epic().is_some()) {
            let nested_nodes = || run.nested.iter().map(|i| i.node.clone());
            let ids: Option<HashSet<String>> = run
                .epic_node
                .clone()
                .filter(|_| nested_nodes().all(|n| n.is_some()))
                .map(|e| std::iter::once(e).chain(nested_nodes().flatten()).collect());
            for t in self.run_watchers(run) {
                watch.threads.entry(t).or_default().push(ids.clone());
            }
            let epic_node = run.epic_node.clone().zip(run.epic_number());
            let nested = run.nested.iter().filter_map(|i| Some((i.node.clone()?, i.number)));
            watch.nodes.extend(epic_node.into_iter().chain(nested));
            let Some(epic) = run.live_epic(&watch.renames).filter(|_| run.placed()) else { continue };
            let nested = run.nested.iter().map(|i| (i.key(), i.node.is_none()));
            for (k, bare) in std::iter::once((epic, run.epic_node.is_none())).chain(nested) {
                let forms = key_forms(&watch.renames, &k);
                if bare {
                    watch.bare.extend(forms.iter().cloned());
                }
                watch.epics.extend(forms);
            }
        }
        watch.carded = self.cards()?.into_iter().filter(|c| c.run.is_some()).filter_map(|c| c.ticket).collect();
        Ok(watch)
    }

    pub(crate) fn watches_run(&self, ln: &Link, watch: &RunWatch) -> bool {
        let on_run = || match ln.identity.issue.as_deref() {
            Some(issue) if ln.identity.issue_node.is_some() => {
                let number = parse_github_issue_only(issue).and_then(|i| i.github_parts().map(|(_, _, n)| n));
                let id = ln.identity.issue_node.as_deref().unwrap_or_default();
                (number.is_some() && watch.nodes.get(id).copied() == number)
                    || self.epic_canon_key(issue).is_ok_and(|k| watch.bare.contains(&k))
            }
            Some(issue) => self.epic_canon_key(issue).is_ok_and(|k| watch.epics.contains(&k)),
            None => {
                let (repo, _) = self.place(ln.project.as_deref(), &self.live_of(&ln.child).unwrap_or(Value::Null));
                let split = |k: &String| k.rsplit_once('#').and_then(|(r, n)| Some((r.to_string(), n.parse().ok()?)));
                watch
                    .epics
                    .iter()
                    .filter_map(split)
                    .any(|(r, n)| self.labels_issue(&watch.renames, &ln.label, repo.as_str(), &r, n))
            }
        };
        let carded = ln.gate.as_deref() == Some(EPIC_GATE) && watch.carded.contains(&ln.child);
        let held_by = |ids: &Option<HashSet<String>>| match (ids, ln.identity.issue_node.as_deref()) {
            (Some(ids), Some(node)) => ids.contains(node),
            _ => true,
        };
        let known = watch.threads.get(&ln.child).is_some_and(|runs| runs.iter().any(held_by));
        let any = !watch.epics.is_empty() || !watch.nodes.is_empty();
        let on_map = || {
            !watch.maps.is_empty()
                && self
                    .jira_ticket(ln.identity.issue.as_deref().unwrap_or(&ln.label))
                    .is_some_and(|m| watch.maps.contains(&m))
        };
        !ln.closed && ln.parent == BOARD && (carded || known || (any && on_run()) || on_map())
    }

    pub(crate) fn epic_offer_on_join(&self, ln: &Link) -> Result<Option<String>> {
        let key = format!("{EPIC_OFFER}{}", ln.child);
        let Some(raw) = self.store.meta_get(&key)? else { return Ok(None) };
        if ln.parent != BOARD || ln.closed {
            self.store.meta_del(&key)?;
            return Ok(None);
        }
        let offer: EpicOffer = serde_json::from_str(&raw)?;
        if let (Some(site), Some(k)) = (&offer.site, &offer.key) {
            let map = ticket_ref(&JiraRef { site: site.clone(), key: k.clone() });
            let now = self.now();
            let reply_cap = self.config().reply_cap;
            let options =
                offer.options.clone().unwrap_or_else(|| vec![START_RUN.to_string(), SPLIT_SERIALLY.to_string()]);
            let run_card = RunCard {
                epic: offer.epic.clone(),
                site: offer.site.clone(),
                key: offer.key.clone(),
                membership: offer.membership.clone(),
                project: offer.project.clone(),
            };
            let card_data = json!({"kind": "gate", "ticket": ln.child, "handle": null, "options": options,
                                   "pr": null, "run": run_card});
            let text = card_text(&offer.body);
            match self.store.consume_map_offer_and_tell(
                &ln.child,
                ln.binding,
                &key,
                &map,
                &now,
                &text,
                &card_data,
                EPIC_GATE,
                |live| self.jira_ticket(live.identity.issue.as_deref().unwrap_or(&live.label)).as_ref() == Some(&map),
                |run| map_started_body(run, &map.key),
                |body, handle| {
                    format!(
                        "{}\n{}",
                        crate::wf::header("reply", BOARD, handle, None),
                        crate::wf::capped(body, handle, reply_cap)
                    )
                },
            )? {
                crate::store::MapOfferConsume::Queued(handle) => {
                    self.changed();
                    return Ok(Some(handle));
                }
                crate::store::MapOfferConsume::CardRaised => {
                    self.changed();
                    return Ok(None);
                }
                crate::store::MapOfferConsume::Missing | crate::store::MapOfferConsume::Stale => {
                    return Ok(None);
                }
            }
        }
        let want = self.epic_canon_key(&offer.epic)?;
        let open_run = self.flow_runs()?.into_iter().find(|r| r.holds() && self.run_on_epic(r, &want));
        let raised = self.cards()?.iter().any(|c| c.run.is_some() && c.ticket.as_deref() == Some(ln.child.as_str()));
        if open_run.is_none() && !raised {
            self.raise_epic_card(ln.clone(), &offer)?;
        } else if open_run.is_none() && ln.gate.is_none() {
            let mut gated = ln.clone();
            gated.gate = Some(EPIC_GATE.to_string());
            gated.gate_since = Some(self.now());
            self.store.link_save(&gated)?;
        }
        self.store.meta_del(&key)?;
        Ok(None)
    }

    pub(crate) async fn close_spent_run_card(&self, seq: i64, expected_at: Option<&str>, why: &str) -> Result<bool> {
        let Some(card) = self.cards()?.into_iter().find(|c| c.seq == seq && c.run.is_some()) else { return Ok(false) };
        if expected_at.is_some_and(|at| card.at != at) {
            return Ok(false);
        }
        let rc = card.run.as_ref();
        let card_map = rc
            .and_then(|r| r.site.as_ref().zip(r.key.as_ref()))
            .map(|(site, key)| ticket_ref(&JiraRef { site: site.clone(), key: key.clone() }));
        let (target, section) = match rc.and_then(|r| r.key.as_deref()) {
            Some(key) => (format!("Jira map {key}"), "Jira map runs"),
            None => (format!("epic {}", rc.map(|r| r.epic.as_str()).unwrap_or_default()), "Epic runs"),
        };
        let note = format!("closed: nothing to run ({why})");
        let body = no_run_body(&target, section, why);
        let cap = self.config().reply_cap;
        let text =
            |h: &str| format!("{}\n{}", crate::wf::header("reply", BOARD, h, None), crate::wf::capped(&body, h, cap));
        let delivered: Option<(String, String)> = if let Some(map) = &card_map {
            let Some(queued) = self.store.waiting_resolve_telling_bound(
                BOARD,
                card.seq,
                expected_at,
                map,
                &note,
                &self.now(),
                BOARD,
                &body,
                |live| self.jira_ticket(live.identity.issue.as_deref().unwrap_or(&live.label)).as_ref() == Some(map),
                text,
            )?
            else {
                return Ok(false);
            };
            queued
        } else {
            let ticket = match card.ticket.as_deref() {
                Some(t) => self.store.link_get(t)?.filter(|l| !l.closed && l.parent == BOARD).map(|l| (t, l.stamp())),
                None => None,
            };
            let tell = ticket.map(|(to, b)| Tell { from: BOARD, to, stamp: Some(b), kind: "reply", body: &body });
            let Some(handle) = self.store.waiting_resolve_telling(BOARD, card.seq, &note, &self.now(), tell, text)?
            else {
                return Ok(false);
            };
            ticket.zip(handle).map(|((t, _), h)| (t.to_string(), h))
        };
        self.changed();
        tracing::info!("flow: closed run card {} for {target}: {why}", card.id);
        if let Some((t, h)) = delivered
            && let Err(e) = self.deliver_queued(&t, &h).await
        {
            tracing::warn!("flow: telling {t} that {target} has nothing to run failed, so the watcher retries: {e:#}");
        }
        Ok(true)
    }

    pub(crate) async fn spent_run_cards(
        &self,
        cfg: &FlowConfig,
        offers: &[MapOfferRead],
        projects: &[Value],
    ) -> Vec<(i64, Option<String>, String)> {
        let cards = match self.cards() {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("flow: reading the run cards failed: {e:#}");
                return Vec::new();
            }
        };
        let mut out = Vec::new();
        let runs = self.flow_runs().unwrap_or_default();
        let links_and_pending = self.store.open_links_and_pending().ok();
        let slots = self.run_slots(cfg, None).unwrap_or(1);
        for offer in offers {
            if !cards.iter().any(|c| c.seq == offer.seq && c.at == offer.at && c.run.is_some()) {
                continue;
            }
            if runs.iter().any(|r| r.holds() && r.map().as_ref() == Some(&offer.map)) {
                continue;
            }
            let Some((open_links, pending)) = links_and_pending.as_ref() else { continue };
            let unrouted = self.map_unrouted_in(&offer.graph, &offer.map, offer.project.as_deref(), projects);
            let snapshot = Snapshot { runs: &runs, open_links, pending, unrouted: Some(&unrouted) };
            let (plan, _) = self.plan_map_in(&offer.graph, None, slots, slots, &snapshot, cfg.serialize_file_conflicts);
            if let Some(why) = map_spent(&offer.graph, &plan) {
                out.push((offer.seq, Some(offer.at.clone()), why));
            }
        }
        for card in cards {
            let Some(rc) = card.run.clone() else { continue };
            if rc.site.is_some() && rc.key.is_some() {
                continue;
            }
            let Some((repo, n)) = rc.epic.rsplit_once('#').and_then(|(r, n)| Some((r.to_string(), n.parse().ok()?)))
            else {
                continue;
            };
            let head = match self.epic_head(&repo, n).await {
                Ok(h) => h,
                Err(e) => {
                    tracing::warn!("flow: reading {}'s sub-issues for its run card failed: {e:#}", rc.epic);
                    continue;
                }
            };
            if !head.read() {
                tracing::warn!(
                    "flow: {}'s issue did not come back in its sub-issue read, so its run card stays",
                    rc.epic
                );
                continue;
            }
            let scope = ReadScope::epic(head, &self.flow_runs().unwrap_or_default()).uncached();
            let target = RunTarget::Epic { epic: rc.epic.clone() };
            match self.run_preview_locked(cfg, target, None, Some(&scope), Fresh::Join).await {
                Ok((p, view)) => out.extend(spent(&p, &view).map(|why| (card.seq, None, why))),
                Err(e) => tracing::warn!("flow: previewing {}'s run for its run card failed: {e:#}", rc.epic),
            }
        }
        out
    }

    pub(crate) async fn close_spent_run_cards(&self, spent: &[(i64, Option<String>, String)]) -> Result<()> {
        for (seq, expected_at, why) in spent {
            self.close_spent_run_card(*seq, expected_at.as_deref(), why).await?;
        }
        Ok(())
    }

    fn raise_epic_card(&self, mut ln: Link, offer: &EpicOffer) -> Result<String> {
        let options = offer.options.clone().unwrap_or_else(|| vec![START_RUN.to_string(), SPLIT_SERIALLY.to_string()]);
        let run = RunCard {
            epic: offer.epic.clone(),
            site: offer.site.clone(),
            key: offer.key.clone(),
            membership: offer.membership.clone(),
            project: offer.project.clone(),
        };
        let data = json!({"kind": "gate", "ticket": ln.child, "handle": null, "options": options,
                          "pr": null, "run": run});
        let id =
            self.alloc_waiting(BOARD, &card_text(&offer.body), Some(ln.label.clone()), ln.link.clone(), Some(&data))?;
        ln.gate = Some(EPIC_GATE.to_string());
        ln.gate_since = Some(self.now());
        self.store.link_save(&ln)?;
        self.changed();
        Ok(id)
    }

    pub(crate) fn epic_flow(&self) -> Option<FlowConfig> {
        self.config().flow.clone().filter(|c| c.queue_enabled() && c.launch != Launch::Off)
    }

    pub(crate) fn epic_preview_on(&self) -> bool {
        self.epic_flow().is_some()
    }

    pub(crate) async fn epic_run_verified(&self, repo: &str, number: u64) -> EpicHolding {
        if self.epic_flow().is_none() {
            return EpicHolding::Free;
        }
        self.recheck_run_slugs(&[repo.to_string()]).await;
        let runs: Vec<FlowRun> = match self.flow_runs() {
            Ok(runs) => runs.into_iter().filter(|r| r.holds()).collect(),
            Err(e) => {
                tracing::warn!("flow: reading the runs for {repo}#{number} failed: {e:#}");
                return EpicHolding::Free;
            }
        };
        let key = canon_key(&self.run_aliases(), &node_key(repo, number));
        if let Some(run) = runs.iter().find(|r| r.epic_node.is_none() && self.run_on_epic(r, &key)) {
            return EpicHolding::Run(run.id());
        }
        let unchecked = self.path_unchecked(&runs, repo) && runs.iter().any(|r| r.epic_node.is_none());
        let unmatched = if unchecked { EpicHolding::Unknown } else { EpicHolding::Free };
        if runs.iter().all(|r| r.epic_node.is_none()) {
            return unmatched;
        }
        let Some((owner, name)) = repo.split_once('/') else { return unmatched };
        let node = match crate::github::read_issue_node(&*self.github, owner, name, number).await {
            Ok(node) => node.id,
            Err(e) => {
                tracing::warn!("flow: reading {repo}#{number} to match it to a run failed: {}", e.message);
                return EpicHolding::Unknown;
            }
        };
        let epic = |r: &&FlowRun| r.epic_node.as_deref() == Some(node.as_str()) && r.epic_number() == Some(number);
        match runs.iter().find(epic) {
            Some(run) => EpicHolding::Run(run.id()),
            None => unmatched,
        }
    }

    fn path_unchecked(&self, runs: &[FlowRun], repo: &str) -> bool {
        let unchecked = self.unchecked_github_repos();
        let walk = |renames: HashMap<String, String>| {
            let mut at = repo.to_ascii_lowercase();
            for _ in 0..=2 * REDIRECT_HOPS {
                if unchecked.contains(&at) {
                    return true;
                }
                match renames.get(&at).map(|next| next.to_ascii_lowercase()) {
                    Some(next) if next != at => at = next,
                    _ => return false,
                }
            }
            false
        };
        walk(self.cached_run_renames(runs)) || walk(self.cached_run_renames(runs.iter().rev()))
    }

    pub(crate) async fn note_run_watcher(&self, ln: &Link) {
        if ln.closed || ln.parent != BOARD {
            return;
        }
        let Some(runs) = self.node_runs() else { return };
        if let Ok(Some((node, number))) = self.ticket_node(ln).await {
            self.note_watcher_on(&ln.child, &node, number, &runs);
            self.changed();
        }
    }

    pub(crate) async fn fill_ticket_nodes(&self) {
        let Some(runs) = self.node_runs() else { return };
        let links = match self.store.children(BOARD, true) {
            Ok(links) => links,
            Err(e) => {
                tracing::warn!("flow: reading the board's tickets to place their issues failed: {e:#}");
                return;
            }
        };
        let mut changed = false;
        for ln in links.iter().filter(|l| l.identity.issue_node.is_some()) {
            if let (Some(node), Some((_, _, number))) = (&ln.identity.issue_node, ticket_issue(ln)) {
                changed |= self.note_watcher_on(&ln.child, node, number, &runs);
            }
        }
        let now = self.clock.now();
        let tries = self.ticket_node_tries.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let last = |l: &Link| tries.get(&node_try_key(l)).copied();
        let mut due: Vec<&Link> = links
            .iter()
            .filter(|l| l.identity.issue_node.is_none() && ticket_issue(l).is_some())
            .filter(|l| !last(l).is_some_and(|(at, gone)| gone && now.duration_since(at) < NODE_RECHECK))
            .collect();
        due.sort_by_key(|l| last(l).map(|(at, _)| at));
        for ln in due.into_iter().take(NODE_READS_PER_TICK) {
            match self.ticket_node(ln).await {
                Ok(Some((node, number))) => {
                    self.note_watcher_on(&ln.child, &node, number, &runs);
                    changed = true;
                }
                Ok(None) => {}
                Err(gone) if gone => {}
                Err(_) => break,
            }
        }
        if changed {
            self.changed();
        }
    }

    fn node_runs(&self) -> Option<Vec<FlowRun>> {
        let noded = |r: &FlowRun| {
            r.epic_node.is_some()
                || !r.tracked.is_empty()
                || r.members.iter().chain(&r.nested).any(|i| i.node.is_some())
        };
        match self.flow_runs() {
            Ok(runs) => {
                let held: Vec<FlowRun> = runs.into_iter().filter(|r| r.holds() && noded(r)).collect();
                (!held.is_empty()).then_some(held)
            }
            Err(e) => {
                tracing::warn!("flow: reading the runs to match tickets to them failed: {e:#}");
                None
            }
        }
    }

    fn slug_taken_from_watched_run(&self, thread: &str, issue: &str, node: &str) -> bool {
        let Ok(key) = epic_key(issue) else { return false };
        let runs = match self.flow_runs() {
            Ok(runs) => runs,
            Err(e) => {
                tracing::warn!("flow: reading the runs {thread} watches failed: {e:#}");
                return true;
            }
        };
        runs.iter().filter(|r| r.holds() && r.epic().is_some()).any(|run| {
            if !self.run_watchers(run).iter().any(|t| t == thread) {
                return false;
            }
            let renames = self.run_renames(std::iter::once(run));
            let own = run.epic().and_then(|e| epic_key(e).ok()).into_iter().chain(run.live_epic(&renames));
            let mut slugs = own.chain(run.nested.iter().map(|i| i.key())).flat_map(|k| key_forms(&renames, &k));
            let at_slug =
                slugs.any(|s| s.eq_ignore_ascii_case(&key) || s.eq_ignore_ascii_case(&canon_key(&renames, &key)));
            let mut ids = run.epic_node.iter().chain(run.nested.iter().filter_map(|i| i.node.as_ref()));
            let complete = run.epic_node.is_some() && run.nested.iter().all(|i| i.node.is_some());
            at_slug && complete && !ids.any(|id| id == node)
        })
    }

    pub(crate) fn save_ticket_node(&self, thread: &str, issue: &str, node: &str) -> bool {
        if self.slug_taken_from_watched_run(thread, issue, node) {
            return false;
        }
        match self.store.link_set_issue_node(thread, BOARD, issue, node) {
            Ok(saved) => saved,
            Err(e) => {
                tracing::warn!("flow: storing {thread}'s issue node id failed: {e:#}");
                false
            }
        }
    }

    async fn ticket_node(&self, ln: &Link) -> std::result::Result<Option<(String, u64)>, bool> {
        let (Some(issue), Some((owner, repo, number))) = (ln.identity.issue.as_deref(), ticket_issue(ln)) else {
            return Ok(None);
        };
        if let Some(id) = &ln.identity.issue_node {
            return Ok(Some((id.clone(), number)));
        }
        let key = node_try_key(ln);
        let node = match crate::github::read_issue_node(&*self.github, &owner, &repo, number).await {
            Ok(node) => node.id,
            Err(e) => {
                let gone = !e.permission && crate::board::not_found(&e);
                let now = self.clock.now();
                self.ticket_node_tries.lock().unwrap_or_else(|e| e.into_inner()).insert(key, (now, gone));
                tracing::warn!("flow: reading {}'s issue to match it to a run failed: {}", ln.label, e.message);
                return Err(gone);
            }
        };
        let saved = self.save_ticket_node(&ln.child, issue, &node);
        let mut tries = self.ticket_node_tries.lock().unwrap_or_else(|e| e.into_inner());
        if saved {
            tries.remove(&key);
        } else {
            tries.insert(key, (self.clock.now(), true));
        }
        Ok(saved.then_some((node, number)))
    }

    fn note_watcher_on(&self, thread: &str, node: &str, number: u64, runs: &[FlowRun]) -> bool {
        let epic = |r: &&FlowRun| r.epic_node.as_deref() == Some(node) && r.epic_number() == Some(number);
        let mut added = false;
        for r in runs.iter().filter(epic) {
            if !self.run_watchers(r).iter().any(|t| t == thread) {
                self.add_run_watchers(&r.id(), &[thread.to_string()]);
                added = true;
            }
        }
        added
    }

    pub(crate) async fn epic_launch(&self, repo: &str, number: u64) -> Option<EpicLaunch> {
        let cfg = self.epic_flow()?;
        let epic = format!("{repo}#{number}");
        match self.epic_run_verified(repo, number).await {
            EpicHolding::Run(run) => return Some(EpicLaunch::Running(run)),
            EpicHolding::Unknown => return None,
            EpicHolding::Free => {}
        }
        let head = match self.epic_head(repo, number).await {
            Ok(h) if h.open() == 0 => return None,
            Ok(h) => h,
            Err(e) => {
                tracing::warn!("flow: reading {epic}'s sub-issues failed, so it launches as a plain ticket: {e:#}");
                return None;
            }
        };
        let scope = ReadScope::epic(head, &self.flow_runs().unwrap_or_default());
        match self
            .run_preview_locked(&cfg, RunTarget::Epic { epic: epic.clone() }, None, Some(&scope), Fresh::Join)
            .await
        {
            Ok((p, _)) if !p.start.is_empty() || !p.wait.is_empty() => Some(EpicLaunch::Offer(Box::new(p))),
            Ok(_) => None,
            Err(e) => {
                tracing::warn!("flow: previewing a run for {epic} failed, so it launches as a plain ticket: {e:#}");
                None
            }
        }
    }

    async fn run_preview_locked(
        &self,
        cfg: &FlowConfig,
        target: RunTarget,
        slots: Option<usize>,
        scope: Option<&ReadScope>,
        fresh: Fresh,
    ) -> Result<(RunPreview, FlowView)> {
        let slots = slots.or(cfg.max_tickets).unwrap_or(1);
        if slots == 0 {
            bail!("a flow run needs at least 1 slot");
        }
        let active_cap = self.config().active_work_cap();
        if slots > active_cap {
            bail!("a flow run's slots ({slots}) must not exceed maxActiveWork ({active_cap})");
        }
        let (view, rv) = self.flow_run_views(&target, scope, fresh).await?;
        let graph = view.graph.as_ref().ok_or_else(|| anyhow!("flow graph unavailable"))?;
        let runs = self.flow_runs()?;
        let elsewhere: HashSet<String> = runs.iter().flat_map(FlowRun::held_keys).collect();
        let mut watch = self.run_watch()?;
        if let RunTarget::Epic { epic } = &target {
            let own: Vec<String> = self
                .epic_canon_key(epic)
                .ok()
                .into_iter()
                .chain(rv.pre.iter().filter(|e| e.reason == Some("epic")).map(|e| e.issue.key()))
                .collect();
            for k in &own {
                let at = graph.nodes.iter().find(|n| node_key(&n.repo, n.number).eq_ignore_ascii_case(k));
                match at.and_then(|n| Some((n.node.clone()?, n.number))) {
                    Some((id, number)) => {
                        watch.nodes.insert(id, number);
                    }
                    None => {
                        watch.bare.insert(k.clone());
                    }
                }
            }
            watch.epics.extend(own);
        }
        let cap_free = self.flow_room_with(&watch)?;
        let mut chosen = HashSet::new();
        let older = plan_active_runs(&runs, &view, cap_free, usize::MAX, rv.conflicts.as_ref(), &mut chosen);
        let cap_free = older.cap_free;
        let plan = plan_run(
            &rv.members,
            RunPlanInputs {
                view: &rv.forced,
                graph: Some(graph),
                slots,
                cap_free,
                most: usize::MAX,
                conflicts: rv.conflicts.as_ref(),
                elsewhere: &elsewhere,
            },
            &mut chosen,
        );
        let nodes: HashMap<String, &GraphNode> = graph.nodes.iter().map(|n| (node_key(&n.repo, n.number), n)).collect();
        let mut by_key: HashMap<String, RunEntry> = HashMap::new();
        let (mut wait, mut skipped) = (Vec::new(), Vec::new());
        for e in plan.entries {
            match e.status {
                RUN_START => {
                    by_key.insert(e.issue.key(), e);
                }
                RUN_READY | RUN_WAITING => wait.push(e),
                _ => skipped.push(e),
            }
        }
        skipped.extend(rv.pre);
        let start: Vec<RunEntry> =
            plan.start.iter().filter_map(|i| by_key.remove(&node_key(&i.repo, i.number))).collect();
        let labelled = cfg.opt_in.as_ref().is_some_and(|o| o.label.is_some());
        let opt_in = start
            .iter()
            .chain(&wait)
            .filter(|e| labelled && nodes.get(&e.issue.key()).is_some_and(|n| n.opt_in.as_ref().is_some_and(|o| !o.on)))
            .map(|e| e.issue.clone())
            .collect();
        let preview = RunPreview { target, slots, free: slots.min(cap_free), opt_in, start, wait, skipped };
        Ok((preview, view))
    }

    pub(crate) fn run_config(&self) -> Result<FlowConfig> {
        self.config().flow.clone().filter(FlowConfig::queue_enabled).ok_or_else(|| anyhow!(FLOW_OFF))
    }

    pub async fn run_preview(&self, args: RunArgs) -> Result<Preview> {
        self.run_preview_with_project(args, None).await
    }

    pub(crate) async fn run_preview_with_project(
        &self,
        args: RunArgs,
        exact_project_id: Option<&str>,
    ) -> Result<Preview> {
        let cfg = self.run_config()?;
        let target = args.target()?;
        if args.membership.is_some() {
            bail!("membership is for wf.flow.start; a preview returns it");
        }
        if let RunTarget::Epic { epic } = &target
            && is_jira_map(epic)
        {
            let (project, exact) = match exact_project_id {
                Some(id) => (Some(id), true),
                None => (args.project.as_deref(), false),
            };
            return Ok(Preview::Map(Box::new(self.map_preview(epic, args.slots, project, exact).await?)));
        }
        if args.project.is_some() {
            bail!("project applies only to a Jira map run");
        }
        let _pick = self.flow_lock.lock().await;
        Ok(Preview::Run(self.run_preview_locked(&cfg, target, args.slots, None, Fresh::Cached).await?.0))
    }

    pub async fn run_start(&self, args: RunArgs) -> Result<Value> {
        self.run_start_claiming(args, None).await
    }

    pub(crate) async fn run_start_claiming(&self, args: RunArgs, card: Option<RunCardClaim>) -> Result<Value> {
        self.detached("flow run start", move |me| async move { me.run_start_claiming_inline(args, card).await }).await
    }

    async fn run_start_claiming_inline(&self, args: RunArgs, card: Option<RunCardClaim>) -> Result<Value> {
        let started = std::time::Instant::now();
        tracing::info!("flow run start for {:?} starting", args.lane.as_deref().or(args.epic.as_deref()));
        let cfg = self.run_config()?;
        if cfg.launch == Launch::Off {
            bail!("flow.launch is off, so a run would launch nothing");
        }
        let target = args.target()?;
        if let RunTarget::Epic { epic } = &target
            && is_jira_map(epic)
        {
            return self.map_start(epic, args.slots, args.membership.as_deref(), args.project.as_deref(), card).await;
        }
        if args.membership.is_some() {
            bail!("membership applies only to a Jira map run");
        }
        if args.project.is_some() {
            bail!("project applies only to a Jira map run");
        }
        let card = card.map(|c| c.seq);
        let held = self.flow_lock.lock().await;
        let (preview, view) = self.run_preview_locked(&cfg, target.clone(), args.slots, None, Fresh::New).await?;
        let mut members: Vec<RunIssue> = preview.start.iter().chain(&preview.wait).map(|e| e.issue.clone()).collect();
        if members.is_empty() {
            let why = nothing_left(&preview.skipped);
            let mut closed = false;
            if let (Some(seq), Some(spent)) = (card, spent(&preview, &view)) {
                let _g = self.lock.lock().await;
                closed = self.close_spent_run_card(seq, None, &spent).await?;
            }
            let tail = if closed { "; its run card is closed" } else { "" };
            bail!("nothing to run: every issue in {target} is skipped ({why}){tail}");
        }
        members.sort_by(|a, b| {
            a.repo.to_ascii_lowercase().cmp(&b.repo.to_ascii_lowercase()).then(a.number.cmp(&b.number))
        });
        let label = cfg.opt_in.as_ref().and_then(|o| o.label.as_deref()).map(str::trim).map(String::from);
        let nested = match target {
            RunTarget::Epic { .. } => {
                preview.skipped.iter().filter(|e| e.reason == Some("epic")).map(|e| e.issue.clone()).collect()
            }
            RunTarget::Lane { .. } | RunTarget::Map { .. } => Vec::new(),
        };
        let open_skips = |e: &&RunEntry| !matches!(e.reason, Some("epic" | "closed"));
        let tracked: Vec<RunIssue> =
            members.iter().cloned().chain(preview.skipped.iter().filter(open_skips).map(|e| e.issue.clone())).collect();
        let ticketed: HashSet<String> = view.running.iter().map(|t| node_key(&t.repo, t.number)).collect();
        let had_ticket = |e: &&RunEntry| match e.reason {
            Some("running") => true,
            Some("inRun") => ticketed.contains(&e.issue.key()),
            _ => false,
        };
        let running: Vec<String> = match &target {
            RunTarget::Epic { .. } => preview.skipped.iter().filter(had_ticket).map(|e| e.issue.key()).collect(),
            RunTarget::Lane { .. } | RunTarget::Map { .. } => Vec::new(),
        };
        let within = view.graph.as_ref().map(|g| nested_within(g, &nested, &tracked)).unwrap_or_default();
        let tracked_nodes: BTreeMap<String, String> = preview
            .skipped
            .iter()
            .filter(|e| e.reason != Some("epic"))
            .filter_map(|e| Some((e.issue.key(), e.issue.node.clone()?)))
            .collect();
        let epic_node = match (&target, view.graph.as_ref()) {
            (RunTarget::Epic { epic }, Some(g)) => epic_node(g, epic),
            _ => None,
        };
        if let RunTarget::Epic { epic } = &target
            && let Some(parsed) = crate::board::parse_github_issue_only(epic)
            && let Some((owner, repo, number)) = parsed.github_parts()
            && let Some(block) = self
                .check_flow_open_prs_at_reservation(
                    &format!("{owner}/{repo}"),
                    number,
                    None,
                    epic_node.as_deref(),
                    None,
                    &args.allow_open_prs,
                )
                .await?
        {
            let why = match block {
                crate::flow::OpenPrReserveBlock::Held(why)
                | crate::flow::OpenPrReserveBlock::Retryable(why)
                | crate::flow::OpenPrReserveBlock::TargetChanged { why, .. } => why,
            };
            bail!("cannot start flow run for {epic}: {why}");
        }
        if let Some(seq) = card {
            let _g = self.lock.lock().await;
            if !self.store.waiting_resolve_seq(BOARD, seq, Some(&format!("answered: {START_RUN}")), &self.now())? {
                bail!("the run card was already answered, so no run started");
            }
            self.changed();
        }
        let now = self.now();
        let mut run = FlowRun {
            seq: 0,
            target,
            epic_node,
            live: None,
            members,
            opted_in: Vec::new(),
            label: label.clone(),
            nested,
            within,
            told: Vec::new(),
            warned: Vec::new(),
            running,
            tracked: tracked_nodes,
            unplaced: HashSet::new(),
            unsure: HashSet::new(),
            unheard: false,
            skipped: Vec::new(),
            jira: Vec::new(),
            membership: None,
            project: None,
            approvals: 0,
            control_epoch: 0,
            ticket_epoch: 0,
            map_notices: BTreeMap::new(),
            map_outcomes: Vec::new(),
            map_excluded: Vec::new(),
            map_removed: Vec::new(),
            map_report_handles: Vec::new(),
            slots: preview.slots,
            state: RunState::Paused,
            started_at: now.clone(),
            updated_at: now,
            finished_at: None,
        };
        run.seq = self.store.flow_run_add(&serde_json::to_string(&run)?)?;
        tracing::info!(
            run = %run.id(),
            target = %run.target,
            opt_in = preview.opt_in.len(),
            prelaunch_ms = started.elapsed().as_millis() as u64,
            "flow run {} for {} saved paused, opting in {} issues",
            run.id(),
            run.target,
            preview.opt_in.len()
        );
        let (mut outcomes, mut failed) = (Vec::new(), HashSet::new());
        if let Some(label) = &label {
            for i in &preview.opt_in {
                let _edit = self.issue_edit_lock(&i.repo, i.number).lock_owned().await;
                run.opted_in.push(i.id.clone());
                self.save_run(&run)?;
                let (issue, mut status, error, unknown) = match self
                    .toggle_opt_in_label(&i.repo, i.number, label, true, Some(&view), i.node.as_deref(), false)
                    .await
                {
                    Ok(o) => {
                        let unknown = o.errors.iter().any(|e| e.op != crate::issues::OPT_IN_MOVED);
                        let error = o.errors.first().map(|e| e.message.clone()).or(o.refused.map(String::from));
                        (o.issue, o.status, error, unknown)
                    }
                    Err(e) => (i.id.clone(), "error", Some(format!("{e:#}")), true),
                };
                if unknown && self.issue_has_label(&i.repo, i.number, label).await.unwrap_or(true) {
                    status = "added";
                }
                outcomes.push(json!({"issue": issue, "status": status, "error": error}));
                if status != "added" {
                    failed.insert(i.key());
                    run.opted_in.retain(|id| id != &i.id);
                }
            }
        }
        run.members.retain(|m| !failed.contains(&m.key()));
        if run.members.is_empty() {
            run.set_state(RunState::Cancelled, self.clock.now());
        } else {
            run.state = RunState::Active;
        }
        self.save_run(&run)?;
        if !failed.is_empty() {
            tracing::warn!(run = %run.id(), "flow run {}: {} issues could not be opted in: {}", run.id(), failed.len(), json!(outcomes));
        }
        if run.members.is_empty() {
            bail!("nothing to run: no issue in {} could be opted in: {}", run.target, json!(outcomes));
        }
        drop(held);
        tracing::info!(
            run = %run.id(),
            members = run.members.len(),
            ms = started.elapsed().as_millis() as u64,
            "flow run {} for {} is active",
            run.id(),
            run.target
        );
        self.flow_event(&format!("Flow run {} started for {}: {} issues", run.id(), run.target, run.members.len()));
        let mut told = Vec::new();
        if run.epic().is_some() {
            told = self.tell_started(&run).await?;
        }
        let pick = match Box::pin(self.flow_pick(None)).await {
            Ok(v) => v,
            Err(e) => json!({"error": format!("{e:#}")}),
        };
        let mut out = json!({"run": run.summary(), "preview": preview, "optIn": outcomes, "pick": pick});
        if !told.is_empty() {
            out["watchers"] = json!(told);
        }
        Ok(out)
    }

    pub async fn run_set(&self, id: &str, action: RunAction) -> Result<Value> {
        let (from, to, word) = match action {
            RunAction::Pause => (&[RunState::Active][..], RunState::Paused, "paused"),
            RunAction::Resume => (&[RunState::Paused][..], RunState::Active, "resumed"),
            RunAction::Cancel => (&[RunState::Active, RunState::Paused][..], RunState::Cancelled, "cancelled"),
        };
        let allowed = |run: &FlowRun| -> Result<bool> {
            let retry = action == RunAction::Cancel && run.state == RunState::Cancelled && !run.opted_in.is_empty();
            if !from.contains(&run.state) && !retry {
                bail!("flow run {} is {}, so it cannot be {word}", run.id(), json!(run.state).as_str().unwrap_or("?"));
            }
            Ok(retry)
        };
        let mut tries = 1;
        let (held, mut run, retry, read) = loop {
            let cancel = action == RunAction::Cancel;
            let early = match cancel && tries < NOTICE_TRIES {
                true => {
                    let run = self.find_run(id)?;
                    allowed(&run)?;
                    if run.map().is_some() { None } else { self.notice_read(run.seq).await? }
                }
                false => None,
            };
            let held = self.flow_lock.lock().await;
            let run = self.find_run(id)?;
            let retry = allowed(&run)?;
            let read = match early {
                Some(read) if self.still_current(run.seq, &read)? => Some(read),
                Some(_) => {
                    tries += 1;
                    continue;
                }
                None if cancel && run.map().is_none() => self.notice_read(run.seq).await?,
                None => None,
            };
            break (held, run, retry, read);
        };
        let notice = match read {
            Some(read) => {
                run = read.fresh.clone();
                self.run_epic_ref(&run)?.map(|epic| (epic, read))
            }
            None => None,
        };
        let map_cancel = (action == RunAction::Cancel).then(|| run.map()).flatten();
        if let Some(map) = run.map() {
            let at = self.clock.now();
            let now = crate::clock::iso(at);
            let mut saved = None;
            if action == RunAction::Cancel {
                let cancel_fresh = self
                    .refreshed_maps()
                    .into_iter()
                    .find(|r| r.seq == run.seq && r.control_epoch == run.control_epoch);
                let cancel_display = self.last_map_graph(&run);
                let all_runs = self.flow_runs().unwrap_or_default();
                self.store.flow_run_cancel_map(
                    run.seq,
                    &now,
                    |rc| self.run_card_is_map(rc, &map),
                    |raw, refresh_raw, open_links, pending| {
                        let mut latest: FlowRun = serde_json::from_str(raw)?;
                        latest.seq = run.seq;
                        allowed(&latest)?;
                        let refresh_matches = |r: &crate::map_refresh::MapRead| {
                            let Some(raw) = refresh_raw else { return false };
                            let Ok(v) = serde_json::from_str::<Value>(raw) else { return false };
                            r.generation > 0
                                && v["controlEpoch"].as_u64() == Some(latest.control_epoch)
                                && v["generation"].as_u64() == Some(r.generation)
                                && v.get("graph").is_some_and(|g| {
                                    !g.is_null()
                                        && g["ticketEpoch"].as_u64() == Some(latest.ticket_epoch)
                                        && g["approvals"].as_u64() == Some(u64::from(latest.approvals))
                                })
                        };
                        let verified_fresh = cancel_fresh.as_ref().filter(|r| {
                            latest.state == RunState::Active
                                && r.control_epoch == latest.control_epoch
                                && r.ticket_epoch == latest.ticket_epoch
                                && r.approvals == Some(latest.approvals)
                                && refresh_matches(r)
                        });
                        latest.unheard = true;
                        latest.map_outcomes = self.map_cancel_outcomes(
                            &latest,
                            &map,
                            verified_fresh,
                            cancel_display.as_ref(),
                            open_links,
                            pending,
                        );
                        latest.map_excluded = self.map_cancel_exclusions(
                            &latest,
                            &map,
                            verified_fresh,
                            cancel_display.as_ref(),
                            &all_runs,
                            open_links,
                            pending,
                        );
                        latest.set_state(to, at);
                        latest.control_epoch = latest.control_epoch.saturating_add(1);
                        let data = serde_json::to_string(&latest)?;
                        saved = Some(latest);
                        Ok(Some(data))
                    },
                )?;
            } else {
                self.store.flow_run_edit(run.seq, true, |raw| {
                    let mut latest: FlowRun = serde_json::from_str(raw)?;
                    latest.seq = run.seq;
                    allowed(&latest)?;
                    latest.set_state(to, at);
                    latest.control_epoch = latest.control_epoch.saturating_add(1);
                    let data = serde_json::to_string(&latest)?;
                    saved = Some(latest);
                    Ok(Some(data))
                })?;
            }
            if let Some(latest) = saved {
                run = latest;
            }
            self.map_refresh.forget(run.seq);
            self.changed();
        } else {
            run.set_state(to, self.clock.now());
            self.save_run_keeping_notice(&mut run, notice.is_some() && !retry).await?;
        }
        let mut opt_out = None;
        let cleaned = action == RunAction::Cancel && !run.opted_in.is_empty();
        if cleaned {
            if let Some((_, read)) = &notice {
                self.keep_confirmed_watchers(&run, read).await?;
            }
            let (outcomes, pending) = self.run_opt_out(&run).await?;
            run.opted_in = pending;
            self.save_run_keeping_notice(&mut run, false).await?;
            opt_out = Some(outcomes);
        }
        let mut out = json!({"run": run.summary()});
        if let Some(outcomes) = opt_out {
            out["optOut"] = json!(outcomes);
        }
        drop(held);
        self.flow_event(&format!("Flow run {} {word} for {}", run.id(), run.target));
        if let Some((epic, read)) = notice
            && self.find_run(&run.id())?.unheard
        {
            let (_g, read) = match cleaned {
                true => self.locked_notice_read(run.seq).await?,
                false => (self.lock.lock().await, Some(read)),
            };
            if let Some(NoticeRead { fresh, renames, .. }) = read
                && self.find_run(&run.id())?.unheard
            {
                let epic = self.run_epic_ref(&fresh)?.unwrap_or(epic);
                let body = cancelled_body(&run, &epic);
                if !self.tell_watchers(&fresh, &renames, &body, Some("the run was cancelled")).await?.is_empty() {
                    self.save_heard(&run)?;
                }
            }
        } else if let Some(map) = map_cancel {
            self.deliver_map_unheard(run.seq, &map).await?;
        }
        if action == RunAction::Resume {
            if run.map().is_some() {
                self.refresh_map_run(run.seq).await;
            }
            out["pick"] = match Box::pin(self.flow_pick(None)).await {
                Ok(v) => v,
                Err(e) => json!({"error": format!("{e:#}")}),
            };
        }
        Ok(out)
    }

    async fn run_opt_out(&self, run: &FlowRun) -> Result<(Vec<Value>, Vec<String>)> {
        let configured = || self.config().flow.as_ref().and_then(|f| f.opt_in.as_ref()).and_then(|o| o.label.clone());
        let Some(label) = run.label.clone().or_else(configured) else {
            return Ok((Vec::new(), Vec::new()));
        };
        let view = self.flow_view(true).await?;
        let (mut out, mut pending) = (Vec::new(), Vec::new());
        for m in run.members.iter().filter(|m| run.opted_in.contains(&m.id)) {
            if m.node.as_ref().is_some_and(|id| run.unplaced.contains(id)) {
                pending.push(m.id.clone());
                let error = "GitHub could not place this issue, so its label stays until a retry";
                out.push(json!({"issue": m.id, "status": "error", "error": error}));
                continue;
            }
            let _edit = self.issue_edit_lock(&m.repo, m.number).lock_owned().await;
            let o = self
                .toggle_opt_in_label(&m.repo, m.number, label.trim(), false, Some(&view), m.node.as_deref(), false)
                .await?;
            let error = o.errors.first().map(|e| e.message.clone()).or(o.refused.map(String::from));
            let settled = o.refused == Some(OPT_IN_RUNNING);
            if !o.errors.is_empty() || (o.refused.is_some() && !settled) {
                pending.push(m.id.clone());
            }
            out.push(json!({"issue": o.issue, "status": o.status, "error": error}));
        }
        Ok((out, pending))
    }

    pub async fn run_list(&self) -> Result<Vec<RunView>> {
        Ok(self.flow_view(false).await?.runs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_runs_keys_match_a_watcher_on_any_known_old_slug() {
        let renames = HashMap::from([
            ("acme/gadgets".to_string(), "acme/widgets".to_string()),
            ("acme/tools".to_string(), "acme/tools".to_string()),
        ]);
        let mut forms = key_forms(&renames, "acme/widgets#545");
        forms.sort();
        forms.dedup();
        assert_eq!(forms, ["acme/gadgets#545", "acme/widgets#545"]);
        let mut old = key_forms(&renames, "acme/gadgets#540");
        old.sort();
        old.dedup();
        assert_eq!(old, ["acme/gadgets#540", "acme/widgets#540"]);
    }

    fn skip(n: u64, reason: &'static str, why: &str) -> RunEntry {
        let issue = RunIssue {
            id: format!("acme/widgets#{n}"),
            repo: "acme/widgets".into(),
            number: n,
            label: format!("widgets#{n}"),
            url: String::new(),
            title: String::new(),
            node: None,
        };
        RunEntry::skipped(issue, reason, why)
    }

    #[test]
    fn nothing_left_names_each_open_skip_and_leaves_out_closed_and_epics() {
        let skipped = [skip(1, "closed", "Closed"), skip(2, "running", OPT_IN_RUNNING), skip(3, "epic", NESTED_EPIC)];
        assert_eq!(nothing_left(&skipped), format!("widgets#2: {OPT_IN_RUNNING}"));
        assert_eq!(nothing_left(&skipped[..1]), "every sub-issue is closed");
    }

    fn gnode(id: &str, state: &'static str, tracked: bool, subs: &[&str]) -> GraphNode {
        let (repo, n) = id.rsplit_once('#').unwrap();
        GraphNode {
            id: id.into(),
            repo: repo.into(),
            number: n.parse().unwrap(),
            label: id.into(),
            url: String::new(),
            title: None,
            state: Some(state),
            tracked,
            labels: Vec::new(),
            priority: None,
            profile: None,
            milestone: None,
            track: String::new(),
            track_by: "",
            parent: None,
            sub_issues: subs.iter().map(|s| s.to_string()).collect(),
            more_sub_issues: false,
            blocked_by: Vec::new(),
            more_blockers: false,
            unlocks: Vec::new(),
            flow_list: None,
            ready: false,
            external: false,
            ticket: None,
            warnings: Vec::new(),
            opt_in: None,
            reach: Default::default(),
            created_at: None,
            node: None,
        }
    }

    #[test]
    fn an_open_sub_issue_that_only_an_edge_named_keeps_a_run_card_open() {
        let graph = |sub: GraphNode| Graph {
            nodes: vec![
                gnode("acme/widgets#10", "open", true, &["acme/widgets#11", "acme/tools#20"]),
                gnode("acme/widgets#11", "closed", false, &[]),
                sub,
            ],
            edges: Vec::new(),
            warnings: Vec::new(),
            dismissed_edges: Vec::new(),
        };
        assert!(subs_read(&graph(gnode("acme/tools#20", "open", true, &[])), "acme/widgets#10"));
        assert!(subs_read(&graph(gnode("acme/tools#20", "closed", false, &[])), "acme/widgets#10"));
        assert!(!subs_read(&graph(gnode("acme/tools#20", "open", false, &[])), "acme/widgets#10"));
    }

    #[test]
    fn a_nested_epic_with_unread_children_keeps_a_run_card_open() {
        let mut nested = gnode("acme/widgets#11", "open", true, &["acme/widgets#12"]);
        nested.more_sub_issues = true;
        let g = Graph {
            nodes: vec![
                gnode("acme/widgets#10", "open", true, &["acme/widgets#11"]),
                nested,
                gnode("acme/widgets#12", "closed", true, &[]),
            ],
            edges: Vec::new(),
            warnings: Vec::new(),
            dismissed_edges: Vec::new(),
        };
        assert!(!subs_read(&g, "acme/widgets#10"));
    }

    #[test]
    fn a_sub_issue_that_was_not_read_keeps_a_run_card_open() {
        assert!(read_all(&[skip(1, "closed", "Closed"), skip(2, "running", OPT_IN_RUNNING)]));
        assert!(!read_all(&[skip(2, "running", OPT_IN_RUNNING), skip(3, "unread", OPT_IN_UNREAD)]));
    }

    #[test]
    fn a_run_keeps_its_members_repo_when_its_old_slug_now_redirects_elsewhere() {
        let run: FlowRun = serde_json::from_value(json!({
            "target": {"kind": "epic", "epic": "acme/widgets#10"},
            "members": [{"id": "acme/widgets#11", "repo": "acme/gizmos", "number": 11, "label": "gizmos#11",
                         "url": "", "title": ""}],
            "slots": 1, "state": "active", "startedAt": "", "updatedAt": "",
        }))
        .unwrap();
        let renames = HashMap::from([
            ("acme/widgets".to_string(), "acme/sprockets".to_string()),
            ("acme/sprockets".to_string(), "acme/sprockets".to_string()),
        ]);

        assert_eq!(run.live_epic(&renames).as_deref(), Some("acme/gizmos#10"));
    }

    #[test]
    fn a_run_saved_before_node_ids_still_follows_its_repo_by_slug() {
        let mut run: FlowRun = serde_json::from_value(json!({
            "target": {"kind": "epic", "epic": "acme/widgets#10"},
            "members": [{"id": "acme/widgets#11", "repo": "acme/widgets", "number": 11, "label": "widgets#11",
                         "url": "", "title": ""}],
            "running": ["acme/widgets#11"],
            "slots": 1, "state": "active", "startedAt": "", "updatedAt": "",
        }))
        .unwrap();
        let aliases = HashMap::from([("acme/widgets".to_string(), "acme/gizmos".to_string())]);

        resolve_run(&mut run, &aliases, &HashMap::new(), &HashSet::new());

        assert_eq!(
            (run.members[0].repo.as_str(), &run.running[..]),
            ("acme/gizmos", &["acme/gizmos#11".to_string()][..])
        );
        assert_eq!(run.live_epic(&aliases).as_deref(), Some("acme/gizmos#10"));
    }

    #[test]
    fn a_run_follows_its_node_ids_past_a_middle_slug_another_repo_reused() {
        let mut run: FlowRun = serde_json::from_value(json!({
            "target": {"kind": "epic", "epic": "acme/a#10"},
            "epicNode": "I_epic",
            "members": [{"id": "acme/a#11", "repo": "acme/b", "number": 11, "label": "b#11", "url": "", "title": "",
                         "node": "I_member"}],
            "nested": [{"id": "acme/a#12", "repo": "acme/b", "number": 12, "label": "b#12", "url": "", "title": ""}],
            "within": {"acme/b#12": ["acme/b#11"]},
            "told": ["acme/b#11"],
            "slots": 1, "state": "active", "startedAt": "", "updatedAt": "",
        }))
        .unwrap();
        let aliases = HashMap::from([("acme/b".to_string(), "acme/b".to_string())]);
        let nodes = HashMap::from([
            ("I_epic".to_string(), ("acme/c".to_string(), 10)),
            ("I_member".to_string(), ("acme/c".to_string(), 11)),
        ]);

        resolve_run(&mut run, &aliases, &nodes, &HashSet::new());

        assert_eq!((run.members[0].repo.as_str(), run.nested[0].repo.as_str()), ("acme/c", "acme/b"));
        assert_eq!(run.told, ["acme/c#11"]);
        assert_eq!(run.within["acme/b#12"], ["acme/c#11"]);
        assert_eq!(run.live_epic(&aliases).as_deref(), Some("acme/c#10"));
    }

    #[test]
    fn a_node_id_now_on_another_issue_number_is_not_followed() {
        let mut run: FlowRun = serde_json::from_value(json!({
            "target": {"kind": "epic", "epic": "acme/a#10"},
            "epicNode": "I_epic",
            "members": [{"id": "acme/a#11", "repo": "acme/a", "number": 11, "label": "a#11", "url": "", "title": "",
                         "node": "I_member"}],
            "slots": 1, "state": "active", "startedAt": "", "updatedAt": "",
        }))
        .unwrap();
        let nodes = HashMap::from([
            ("I_epic".to_string(), ("acme/z".to_string(), 3)),
            ("I_member".to_string(), ("acme/z".to_string(), 4)),
        ]);

        resolve_run(&mut run, &HashMap::new(), &nodes, &HashSet::new());

        assert_eq!(run.members[0].repo, "acme/a");
        assert_eq!(run.live_epic(&HashMap::new()).as_deref(), Some("acme/a#10"));
        assert!(run.unsure.is_empty(), "{:?}", run.unsure);
    }

    #[test]
    fn a_member_github_has_not_placed_yet_holds_the_run_open() {
        let mut run: FlowRun = serde_json::from_value(json!({
            "target": {"kind": "epic", "epic": "acme/a#10"},
            "members": [{"id": "acme/a#11", "repo": "acme/a", "number": 11, "label": "a#11", "url": "", "title": "",
                         "node": "I_member"}],
            "tracked": {"acme/a#12": "I_tracked"},
            "running": ["acme/a#12"],
            "slots": 1, "state": "active", "startedAt": "", "updatedAt": "",
        }))
        .unwrap();

        resolve_run(&mut run, &HashMap::new(), &HashMap::new(), &HashSet::from(["I_tracked".to_string()]));
        let entries = [RunEntry::new(run.members[0].clone(), RUN_DONE, "")];

        assert_eq!(run.unsure, HashSet::from(["acme/a#11".to_string()]));
        assert!(!Wf::run_finished(&run, &entries, &HashSet::from(["acme/a#12".to_string()]), |_| true));
    }
}
