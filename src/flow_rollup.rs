use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use anyhow::Result;
use jiff::Timestamp;
use serde::Serialize;
use serde_json::Value;

use crate::board::{Card, STALL_THRESHOLD_MINS, parse_github_issue_only};
use crate::clock::parse_ts;
use crate::flow::{BlockedIssue, FlowView, Fresh, GraphNode, canonicalize_repo, node_key};
use crate::flow_run::{
    RUN_READY, RUN_RUNNING, RUN_SKIPPED, RUN_STALLED, RUN_START, RUN_WAITING, RunState, RunTarget, RunView,
};
use crate::wf::Wf;

pub const AD_HOC: &str = "ad_hoc";

#[derive(Clone, Debug, Default, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NodeReach {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_epic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initiative_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direct_unlocks_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitive_unlocks_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transitive_unlocks: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_scope_unlocks: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_parent: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FlowRollups {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initiatives: Option<Vec<InitiativeRollup>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_bottleneck: Option<TopBottleneck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_by_cause: Option<WaitingByCause>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InitiativeRollup {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub repo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epic_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_on: Option<String>,
    pub progress: InitiativeProgress,
    pub slots: InitiativeSlots,
    pub health: InitiativeHealth,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nested_epics: Option<Vec<NestedEpic>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_bottleneck_issue_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cross_group_edges_out: Option<Vec<CrossGroupEdge>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket_threads: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InitiativeProgress {
    pub done: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<usize>,
    pub running: usize,
    pub blocked: usize,
    pub failed: usize,
    pub needs_you: usize,
    pub idle: usize,
    pub paused: usize,
    pub waiting: usize,
    pub ready: usize,
    pub skipped: usize,
    pub graph_waiting: Vec<String>,
    pub graph_ready: Vec<String>,
    pub graph_done: Vec<String>,
    pub graph_skipped: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_sub_issues: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InitiativeSlots {
    pub used: usize,
    pub active_work: usize,
    pub active_workers: usize,
    pub includes_watcher: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InitiativeHealth {
    pub state: &'static str,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stalled_mins: Option<u64>,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct NestedEpic {
    pub id: String,
    pub title: String,
    pub parent_id: String,
    pub open_child_tickets: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrossGroupEdge {
    pub to_initiative_id: String,
    pub from_issue: String,
    pub to_issue: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TopBottleneck {
    pub issue_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_id: Option<String>,
    pub initiative_id: String,
    pub direct_count: usize,
    pub direct_issues: Vec<String>,
    pub transitive_count: usize,
    pub transitive_issues: Vec<String>,
    pub cross_scope_issues: Vec<CrossScopeIssue>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrossScopeIssue {
    pub issue_id: String,
    pub repo: String,
    pub initiative_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WaitingByCause {
    pub person_open_tickets: usize,
    pub person_launch_offers: usize,
    pub dependency: usize,
    pub slot: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TicketState {
    Blocked,
    NeedsYou,
    Failed,
    Running,
    Waiting,
    Paused,
    Idle,
}

struct OpenTicket {
    thread: Option<String>,
    label: String,
    issue: Option<String>,
    node: Option<String>,
    parent_issue: Option<String>,
    repo: Option<String>,
    state: TicketState,
    card: CardRank,
    live: Option<TicketState>,
    working: bool,
    watcher: bool,
    active: usize,
    last: Option<Timestamp>,
}

impl OpenTicket {
    fn id(&self) -> String {
        self.issue.clone().unwrap_or_else(|| self.label.clone())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CardRank {
    Blocker,
    Other,
    None,
}

struct CardsOn<'a> {
    by_thread: HashMap<&'a str, Vec<&'a Card>>,
    by_label: HashMap<&'a str, Vec<&'a Card>>,
    offers: Vec<(&'a Card, String)>,
    person: usize,
}

impl<'a> CardsOn<'a> {
    fn of(cards: &'a [Card], renames: &Renames) -> Self {
        let mut by_thread: HashMap<&str, Vec<&Card>> = HashMap::new();
        let mut by_label: HashMap<&str, Vec<&Card>> = HashMap::new();
        let mut offers = Vec::new();
        let mut person = 0;
        for c in cards.iter().filter(|c| c.resolved.is_none()) {
            match &c.flow {
                Some(pick) => offers.push((c, renames.key(&pick.repo, pick.number))),
                None => {
                    person += 1;
                    match (c.waiting_thread(), c.label.as_deref()) {
                        (Some(t), _) => by_thread.entry(t).or_default().push(c),
                        (None, Some(l)) if c.kind == "report" => by_label.entry(l).or_default().push(c),
                        _ => {}
                    }
                }
            }
        }
        for list in by_thread.values_mut().chain(by_label.values_mut()) {
            list.sort_by_key(|c| (c.kind != "blocker", parse_ts(&c.at), c.id.clone()));
        }
        CardsOn { by_thread, by_label, offers, person }
    }

    fn label_rank(&self, label: &str) -> CardRank {
        if self.by_label.contains_key(label) { CardRank::Other } else { CardRank::None }
    }

    fn first(&self, thread: Option<&str>) -> Option<&'a Card> {
        thread.and_then(|t| self.by_thread.get(t)).and_then(|l| l.first().copied())
    }

    fn rank(&self, thread: Option<&str>) -> (CardRank, Option<&'a Card>) {
        match self.first(thread) {
            Some(c) if c.kind == "blocker" => (CardRank::Blocker, Some(c)),
            Some(c) => (CardRank::Other, Some(c)),
            None => (CardRank::None, None),
        }
    }
}

fn humanize(slug: &str) -> String {
    let words = slug.replace(['-', '_'], " ");
    let mut chars = words.trim().chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => slug.to_string(),
    }
}

fn short(id: &str) -> &str {
    id.rsplit_once('/').map_or(id, |(_, rest)| rest)
}

fn span(mins: u64) -> String {
    if mins >= 60 { format!("{}h", mins / 60) } else { format!("{mins}m") }
}

fn epic_ref(epic: &str) -> String {
    parse_github_issue_only(epic.trim())
        .and_then(|i| i.github_parts().map(|(owner, repo, n)| format!("{owner}/{repo}#{n}")))
        .unwrap_or_else(|| epic.to_string())
}

fn issue_key(issue: &str) -> Option<String> {
    let (repo, n) = issue.rsplit_once('#')?;
    repo.contains('/').then_some(())?;
    Some(node_key(repo, n.parse().ok()?))
}

fn statuses(t: &Value) -> Vec<&str> {
    let workers = t["workers"].as_array().into_iter().flatten().filter(|w| w["done"] != true);
    std::iter::once(&t["status"]).chain(workers.map(|w| &w["status"])).filter_map(Value::as_str).collect()
}

fn failed(t: &Value) -> bool {
    statuses(t).iter().any(|s| matches!(*s, "failed" | "gone" | "stuck"))
}

fn live_of(t: &Value) -> Option<TicketState> {
    let statuses = statuses(t);
    if statuses.iter().any(|s| matches!(*s, "running" | "launching")) {
        Some(TicketState::Running)
    } else if statuses.contains(&"waiting") {
        Some(TicketState::Waiting)
    } else {
        None
    }
}

#[derive(Default)]
struct Renames(HashMap<String, String>);

impl Renames {
    fn of(aliases: &HashMap<String, String>, runs: &[RunView], nodes: &[GraphNode]) -> Self {
        let mut map = aliases.clone();
        let live: HashSet<String> =
            nodes.iter().filter(|n| n.state.is_some()).map(|n| n.repo.to_ascii_lowercase()).collect();
        for i in runs.iter().rev().flat_map(|r| r.members.iter().map(|e| &e.issue).chain(&r.nested)) {
            if let Some(old) = i.renamed_from().map(str::to_ascii_lowercase).filter(|o| !live.contains(o)) {
                map.entry(old).or_insert_with(|| i.repo.clone());
            }
        }
        Renames(map)
    }

    fn repo(&self, repo: &str) -> String {
        canonicalize_repo(&self.0, repo)
    }

    fn issue(&self, id: &str) -> String {
        match id.rsplit_once('#') {
            Some((repo, n)) if repo.contains('/') && n.parse::<u64>().is_ok() => format!("{}#{n}", self.repo(repo)),
            _ => id.to_string(),
        }
    }

    fn key(&self, repo: &str, number: u64) -> String {
        node_key(&self.repo(repo), number)
    }
}

fn open_tickets(
    tree: &[Value],
    cards: &CardsOn<'_>,
    by_thread: &HashMap<String, String>,
    renames: &Renames,
) -> Vec<OpenTicket> {
    let s = |v: &Value| v.as_str().map(String::from);
    tree.iter()
        .filter(|t| t["done"] == false)
        .map(|t| {
            let thread = s(&t["ticket"]);
            let live = live_of(t);
            let card = cards.rank(thread.as_deref()).0;
            let label = s(&t["label"]).unwrap_or_default();
            let health_card =
                if card == CardRank::None && t["status"] == "stuck" { cards.label_rank(&label) } else { card };
            let state = match (card, live) {
                _ if t["status"] == "stuck" => TicketState::Failed,
                (CardRank::Blocker, _) => TicketState::Blocked,
                (CardRank::Other, _) => TicketState::NeedsYou,
                _ if failed(t) => TicketState::Failed,
                (CardRank::None, Some(live)) => live,
                (CardRank::None, None) if t["paused"] == true => TicketState::Paused,
                (CardRank::None, None) => TicketState::Idle,
            };
            let issue = s(&t["issue"]).map(|i| renames.issue(&i));
            let node = thread
                .as_ref()
                .and_then(|th| by_thread.get(th).cloned())
                .or_else(|| issue.as_deref().and_then(issue_key));
            OpenTicket {
                label,
                node,
                parent_issue: s(&t["parentIssue"]).map(|p| renames.issue(&p)),
                repo: s(&t["repo"]).map(|r| renames.repo(&r)).or_else(|| s(&t["project"])),
                state,
                card: health_card,
                live,
                working: t["workers"].as_array().is_some_and(|w| w.iter().any(|w| w["status"] == "running")),
                watcher: t["isEpicWatcher"] == true,
                active: t["activeSlots"].as_u64().map_or(0, |n| n as usize),
                last: t["lastProgressAt"].as_str().or(t["upAt"].as_str()).and_then(parse_ts),
                issue,
                thread,
            }
        })
        .collect()
}

struct Graphed<'a> {
    nodes: BTreeMap<String, &'a GraphNode>,
    by_id: HashMap<&'a str, String>,
    by_node: HashMap<&'a str, String>,
    renames: Renames,
}

impl<'a> Graphed<'a> {
    fn of(nodes: &'a [GraphNode], renames: Renames) -> Self {
        let mut map = BTreeMap::new();
        let mut by_id = HashMap::new();
        let mut by_node = HashMap::new();
        for n in nodes {
            let k = renames.key(&n.repo, n.number);
            by_id.insert(n.id.as_str(), k.clone());
            if let Some(node) = &n.node {
                by_node.insert(node.as_str(), k.clone());
            }
            match map.entry(k) {
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(n);
                }
                std::collections::btree_map::Entry::Occupied(mut e) if e.get().state.is_none() => {
                    e.insert(n);
                }
                std::collections::btree_map::Entry::Occupied(_) => {}
            }
        }
        Graphed { nodes: map, by_id, by_node, renames }
    }

    fn key(&self, id: &str) -> Option<String> {
        self.by_id
            .get(id)
            .cloned()
            .or_else(|| issue_key(&self.renames.issue(id)).filter(|k| self.nodes.contains_key(k)))
    }

    fn key_or_own(&self, id: &str) -> String {
        self.key(id)
            .or_else(|| issue_key(&self.renames.issue(id)))
            .unwrap_or_else(|| self.renames.issue(id).to_ascii_lowercase())
    }

    fn open(&self, k: &str) -> bool {
        self.nodes.get(k).is_some_and(|n| n.state != Some("closed"))
    }

    fn run_epic(&self, run: &RunView, epic: &str) -> (Option<String>, String) {
        let number = epic_ref(epic).rsplit_once('#').and_then(|(_, n)| n.parse::<u64>().ok());
        let by_node = run.epic_node.as_deref().and_then(|n| self.by_node.get(n));
        let found = by_node.and_then(|k| Some((k, self.nodes.get(k)?))).filter(|(_, n)| Some(n.number) == number);
        if let Some((k, n)) = found {
            return (Some(k.clone()), format!("{}#{}", self.renames.repo(&n.repo), n.number));
        }
        let id = epic_ref(epic);
        let k = self.key(&id).filter(|k| !self.foreign(run, k));
        match self.moved_epic(run, &id, k.as_deref()) {
            Some(moved) => (issue_key(&moved).filter(|m| self.nodes.contains_key(m)), moved),
            None => (k, self.renames.issue(&id)),
        }
    }

    fn foreign(&self, run: &RunView, k: &str) -> bool {
        self.nodes.get(k).is_some_and(|n| n.node.is_some() && run.epic_node.is_some() && n.node != run.epic_node)
    }

    fn moved_epic(&self, run: &RunView, id: &str, k: Option<&str>) -> Option<String> {
        let (repo, number) = match k.and_then(|k| self.nodes.get(k)) {
            Some(n) => (n.repo.clone(), n.number),
            None => id.rsplit_once('#').and_then(|(r, n)| Some((r.to_string(), n.parse().ok()?)))?,
        };
        let issues = || run.members.iter().map(|e| &e.issue).chain(&run.nested);
        let moved = issues().find(|i| i.renamed_from().is_some_and(|o| o.eq_ignore_ascii_case(&repo)))?;
        let held = match k {
            Some(k) => issues().any(|i| self.under(&self.renames.key(&i.repo, i.number), k)),
            None => issues().any(|i| self.renames.repo(&i.repo).eq_ignore_ascii_case(&repo)),
        };
        (!held).then(|| format!("{}#{number}", self.renames.repo(&moved.repo)))
    }

    fn under(&self, k: &str, top: &str) -> bool {
        let mut seen = HashSet::from([k.to_string()]);
        let mut cur = k.to_string();
        while let Some(p) = self.nodes.get(&cur).and_then(|n| n.parent.as_deref()).and_then(|p| self.key(p)) {
            if p == top {
                return true;
            }
            if !seen.insert(p.clone()) {
                return false;
            }
            cur = p;
        }
        false
    }

    fn root_epic(&self, k: &str) -> Option<String> {
        let n = self.nodes.get(k)?;
        if n.parent.is_none() {
            return (!n.sub_issues.is_empty()).then(|| k.to_string());
        }
        let mut seen = HashSet::from([k.to_string()]);
        let mut cur = k.to_string();
        while let Some(p) = self.nodes.get(&cur).and_then(|n| n.parent.as_deref()).and_then(|p| self.key(p)) {
            if !seen.insert(p.clone()) {
                break;
            }
            cur = p;
        }
        Some(cur)
    }

    fn descendants(&self, root: &str) -> Vec<String> {
        let mut seen = HashSet::from([root.to_string()]);
        let mut out = Vec::new();
        let mut q = VecDeque::from([root.to_string()]);
        while let Some(k) = q.pop_front() {
            let Some(n) = self.nodes.get(&k) else { continue };
            for s in &n.sub_issues {
                if let Some(sk) = self.key(s)
                    && seen.insert(sk.clone())
                {
                    out.push(sk.clone());
                    q.push_back(sk);
                }
            }
        }
        out
    }

    fn reachable(&self, k: &str) -> BTreeSet<String> {
        self.walk(k, |_| true)
    }

    fn open_reachable(&self, k: &str) -> BTreeSet<String> {
        self.walk(k, |uk| self.open(uk))
    }

    fn walk(&self, k: &str, enter: impl Fn(&str) -> bool) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut q = VecDeque::from([k.to_string()]);
        while let Some(cur) = q.pop_front() {
            let Some(n) = self.nodes.get(&cur) else { continue };
            for u in &n.unlocks {
                let uk = self.key(u).unwrap_or_else(|| u.to_ascii_lowercase());
                if uk != k && enter(&uk) && seen.insert(uk.clone()) {
                    q.push_back(uk);
                }
            }
        }
        seen
    }

    fn id_of(&self, k: &str) -> String {
        self.nodes.get(k).map_or_else(|| k.to_string(), |n| n.id.clone())
    }

    fn repo_of(&self, k: &str) -> String {
        self.nodes.get(k).map_or_else(|| k.rsplit_once('#').map_or("", |(r, _)| r).to_string(), |n| n.repo.clone())
    }
}

struct Membership {
    runs: Vec<usize>,
    run_of: HashMap<String, usize>,
    run_epic: HashMap<String, usize>,
    track_alias: HashMap<String, String>,
}

impl Membership {
    fn of(runs: &[RunView], g: &Graphed<'_>) -> Self {
        let active: Vec<usize> =
            (0..runs.len()).filter(|&i| matches!(runs[i].state, RunState::Active | RunState::Paused)).collect();
        let mut run_of = HashMap::new();
        let mut run_epic = HashMap::new();
        let mut track_alias: HashMap<String, String> = HashMap::new();
        for &i in &active {
            let run = &runs[i];
            let id = format!("run:{}", run.id);
            for m in run.members.iter().map(|e| &e.issue).chain(run.nested.iter()) {
                run_of.entry(g.renames.key(&m.repo, m.number)).or_insert(i);
            }
            match &run.target {
                RunTarget::Epic { epic } => {
                    let (k, live) = g.run_epic(run, epic);
                    let k = k.or_else(|| issue_key(&live)).unwrap_or_else(|| live.to_ascii_lowercase());
                    let k = if g.foreign(run, &k) { id.clone() } else { k };
                    if let Some(n) = g.nodes.get(&k).filter(|n| n.track_by == "label") {
                        track_alias.entry(n.track.clone()).or_insert_with(|| id.clone());
                    }
                    run_of.entry(k.clone()).or_insert(i);
                    run_epic.entry(k).or_insert(i);
                }
                RunTarget::Lane { lane } => {
                    track_alias.entry(lane.clone()).or_insert(id);
                }
                RunTarget::Map { .. } => {}
            }
        }
        let mut epic_tracks: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (k, n) in &g.nodes {
            if n.parent.is_none() && !n.sub_issues.is_empty() && n.track_by == "label" && !run_epic.contains_key(k) {
                epic_tracks.entry(n.track.as_str()).or_default().push(n.id.as_str());
            }
        }
        for (track, epics) in epic_tracks {
            if let [only] = epics.as_slice() {
                track_alias.entry(track.to_string()).or_insert_with(|| format!("epic:{only}"));
            }
        }
        Membership { runs: active, run_of, run_epic, track_alias }
    }

    fn node_initiative(&self, runs: &[RunView], g: &Graphed<'_>, k: &str) -> String {
        if let Some(&i) = self.run_of.get(k) {
            return format!("run:{}", runs[i].id);
        }
        if let Some(root) = g.root_epic(k) {
            return match self.run_epic.get(&root) {
                Some(&i) => format!("run:{}", runs[i].id),
                None => format!("epic:{}", g.id_of(&root)),
            };
        }
        let Some(n) = g.nodes.get(k) else { return AD_HOC.to_string() };
        if n.track_by == "label" {
            return self.track_alias.get(&n.track).cloned().unwrap_or_else(|| format!("track:{}", n.track));
        }
        match &n.milestone {
            Some(m) => format!("milestone:{}", m.title),
            None => AD_HOC.to_string(),
        }
    }
}

fn ticket_initiative(
    t: &OpenTicket,
    node_init: &HashMap<String, String>,
    g: &Graphed<'_>,
    m: &Membership,
    runs: &[RunView],
    epic_issues: &HashSet<String>,
    up: &HashMap<String, String>,
) -> String {
    if let Some(i) = t.node.as_ref().and_then(|k| node_init.get(k)) {
        return i.clone();
    }
    if let Some(&i) = t.node.as_ref().and_then(|k| m.run_of.get(k)) {
        return format!("run:{}", runs[i].id);
    }
    if let Some(mut p) = t.parent_issue.as_deref() {
        let mut seen = HashSet::new();
        loop {
            if let Some(i) = g.key(p).and_then(|k| node_init.get(&k)) {
                return i.clone();
            }
            match up.get(&p.to_ascii_lowercase()) {
                Some(next) if seen.insert(p.to_ascii_lowercase()) => p = next,
                _ => return format!("epic:{p}"),
            }
        }
    }
    match t.issue.as_deref() {
        Some(i) if epic_issues.contains(i) => format!("epic:{i}"),
        _ => AD_HOC.to_string(),
    }
}

fn kind_rank<'a>(id: &'a str, runs: &[RunView]) -> (u8, &'a str) {
    let rank = match id.split_once(':').map(|(p, _)| p) {
        Some("run") => match runs.iter().find(|r| format!("run:{}", r.id) == id).map(|r| &r.target) {
            Some(RunTarget::Lane { .. }) => 1,
            _ => 0,
        },
        Some("epic") => 2,
        Some("track") => 3,
        Some("milestone") => 4,
        _ => 5,
    };
    (rank, id)
}

struct Ctx<'a> {
    runs: &'a [RunView],
    g: &'a Graphed<'a>,
    m: &'a Membership,
    cards: &'a CardsOn<'a>,
    node_init: &'a HashMap<String, String>,
    reach: &'a HashMap<String, BTreeSet<String>>,
    live_threads: &'a HashMap<String, String>,
    ticketed: &'a HashSet<String>,
    active: &'a HashSet<String>,
    now: Timestamp,
}

type BottleneckRank = (bool, CardRank, Reverse<usize>, Reverse<usize>, Option<Timestamp>, String);

impl Ctx<'_> {
    fn thread_of(&self, k: &str) -> Option<&str> {
        self.live_threads
            .get(k)
            .map(String::as_str)
            .or_else(|| self.g.nodes.get(k).and_then(|n| n.ticket.as_ref()).and_then(|t| t.thread.as_deref()))
    }

    fn holds_active(&self, k: &str) -> bool {
        let active = |k: &str| {
            self.ticketed.contains(k)
                || self.g.nodes.get(k).is_some_and(|n| n.flow_list == Some("queue") && n.state != Some("closed"))
                || self.cards.offers.iter().any(|(_, o)| o == k)
                || self.node_init.get(k).is_some_and(|i| i != AD_HOC && self.active.contains(i))
        };
        let held = self.g.open_reachable(k);
        !held.is_empty() && (active(k) || held.iter().any(|v| active(v)))
    }

    fn bottleneck_rank(&self, k: &str) -> BottleneckRank {
        let (rank, card) = self.cards.rank(self.thread_of(k));
        let direct = self.g.nodes.get(k).map_or(0, |n| n.unlocks.len());
        let trans = self.reach.get(k).map_or(0, BTreeSet::len);
        let idle = !self.holds_active(k);
        (idle, rank, Reverse(trans), Reverse(direct), card.and_then(|c| parse_ts(&c.at)), k.to_string())
    }

    fn top_of<'k>(&self, keys: impl Iterator<Item = &'k String>) -> Option<String> {
        keys.filter(|k| self.g.open(k) && !self.g.open_reachable(k).is_empty())
            .min_by_key(|k| self.bottleneck_rank(k))
            .cloned()
    }

    fn owns(&self, id: &str, k: &str) -> bool {
        self.node_init.get(k).is_some_and(|i| i == id)
    }

    fn count(&self, p: &mut InitiativeProgress, k: &str) {
        let Some(n) = self.g.nodes.get(k) else { return };
        if self.ticketed.contains(k) {
            return;
        }
        if n.state == Some("closed") {
            p.graph_done.push(n.id.clone());
        } else if n.flow_list == Some("queue") {
            p.graph_ready.push(n.id.clone());
        } else if n.flow_list == Some("skipped") {
            p.graph_skipped.push(n.id.clone());
        } else {
            p.graph_waiting.push(n.id.clone());
        }
    }

    fn rollup(&self, id: &str, tickets: &[&OpenTicket]) -> InitiativeRollup {
        let g = self.g;
        let mut p = InitiativeProgress::default();
        let mut members: Vec<String> =
            self.node_init.iter().filter(|(_, i)| *i == id).map(|(k, _)| k.clone()).collect();
        members.sort();
        let mut repos: BTreeSet<String> = tickets.iter().filter_map(|t| t.repo.clone()).collect();
        let (prefix, rest) = id.split_once(':').unwrap_or((id, ""));
        let mut finished = false;
        let mut r = InitiativeRollup {
            id: id.to_string(),
            name: "Standalone".to_string(),
            kind: AD_HOC,
            repo: String::new(),
            run_id: None,
            epic_id: None,
            due_on: None,
            progress: InitiativeProgress::default(),
            slots: InitiativeSlots {
                used: tickets.iter().filter(|t| !t.watcher).count(),
                active_work: tickets.iter().map(|t| t.active).sum(),
                active_workers: tickets.iter().filter(|t| t.working).count(),
                includes_watcher: tickets.iter().any(|t| t.watcher),
            },
            health: self.health(id, tickets),
            nested_epics: None,
            top_bottleneck_issue_id: None,
            cross_group_edges_out: None,
            ticket_threads: None,
            completed: None,
        };
        let mut nested: Vec<NestedEpic> = Vec::new();
        let nested_of = |nk: &str| {
            let node = g.nodes.get(nk);
            let nid = g.id_of(nk);
            NestedEpic {
                id: nid.clone(),
                title: node.and_then(|n| n.title.clone()).unwrap_or_else(|| short(&nid).to_string()),
                parent_id: node.and_then(|n| n.parent.clone()).unwrap_or_default(),
                open_child_tickets: tickets
                    .iter()
                    .filter(|t| {
                        t.node
                            .as_deref()
                            .and_then(|k| g.nodes.get(k))
                            .and_then(|n| n.parent.as_deref())
                            .map(|p| g.key_or_own(p))
                            .as_deref()
                            == Some(nk)
                    })
                    .map(|t| t.id())
                    .collect(),
            }
        };
        match prefix {
            "run" => {
                if let Some(run) = self.m.runs.iter().map(|&i| &self.runs[i]).find(|r| r.id == rest) {
                    r.run_id = Some(run.id.clone());
                    p.total = Some(0);
                    let mut seen = HashSet::new();
                    for e in &run.members {
                        let k = g.renames.key(&e.issue.repo, e.issue.number);
                        repos.insert(g.renames.repo(&e.issue.repo));
                        if !seen.insert(k.clone()) {
                            continue;
                        }
                        match e.status {
                            _ if self.ticketed.contains(&k) => {}
                            RUN_RUNNING | RUN_WAITING | RUN_STALLED => p.graph_waiting.push(g.id_of(&k)),
                            RUN_START | RUN_READY => p.graph_ready.push(g.id_of(&k)),
                            RUN_SKIPPED => p.graph_skipped.push(g.id_of(&k)),
                            _ => p.graph_done.push(g.id_of(&k)),
                        }
                    }
                    match &run.target {
                        RunTarget::Epic { epic } => {
                            r.kind = "epic_run";
                            let (k, live) = g.run_epic(run, epic);
                            r.name = k
                                .as_deref()
                                .and_then(|k| g.nodes.get(k))
                                .and_then(|n| n.title.clone())
                                .unwrap_or_else(|| short(&live).to_string());
                            r.epic_id = Some(k.as_deref().map_or(live, |k| g.id_of(k)));
                            let nested_keys = run.nested.iter().map(|n| g.renames.key(&n.repo, n.number));
                            let more = k
                                .iter()
                                .cloned()
                                .chain(nested_keys)
                                .any(|k| g.nodes.get(&k).is_some_and(|n| n.more_sub_issues));
                            p.more_sub_issues = more.then_some(true);
                            if let Some(root) = k {
                                for d in g.descendants(&root).iter().filter(|d| self.owns(id, d)) {
                                    if seen.insert(d.clone()) {
                                        self.count(&mut p, d);
                                    }
                                }
                                seen.insert(root);
                            }
                        }
                        RunTarget::Lane { lane } => {
                            r.kind = "lane_run";
                            r.name = humanize(lane);
                        }
                        RunTarget::Map { .. } => {}
                    }
                    for n in &run.nested {
                        nested.push(nested_of(&g.renames.key(&n.repo, n.number)));
                    }
                    for k in members.iter().filter(|k| g.open(k)) {
                        if seen.insert(k.clone()) {
                            self.count(&mut p, k);
                        }
                    }
                }
            }
            "epic" => {
                r.kind = "epic";
                r.epic_id = Some(rest.to_string());
                match g.key(rest) {
                    Some(root) => {
                        let root_node = g.nodes[&root];
                        r.name = root_node.title.clone().unwrap_or_else(|| short(rest).to_string());
                        repos.insert(root_node.repo.clone());
                        let desc = g.descendants(&root);
                        p.total = Some(0);
                        let more = root_node.more_sub_issues
                            || desc.iter().any(|k| g.nodes.get(k).is_some_and(|n| n.more_sub_issues));
                        p.more_sub_issues = more.then_some(true);
                        for k in &desc {
                            if self.owns(id, k) {
                                self.count(&mut p, k);
                            }
                            if g.nodes.get(k).is_some_and(|n| !n.sub_issues.is_empty()) {
                                nested.push(nested_of(k));
                            }
                        }
                        finished = !more
                            && root_node.flow_list != Some("queue")
                            && desc.iter().all(|k| g.nodes.get(k).is_some_and(|n| n.state == Some("closed")));
                        let tree: HashSet<&String> = desc.iter().chain([&root]).collect();
                        for k in members.iter().filter(|k| g.open(k) && !tree.contains(k)) {
                            self.count(&mut p, k);
                        }
                    }
                    None => r.name = short(rest).to_string(),
                }
            }
            "track" | "milestone" => {
                r.kind = if prefix == "track" { "track" } else { "milestone" };
                r.name = if prefix == "track" { humanize(rest) } else { format!("Milestone {rest}") };
                for k in &members {
                    if let Some(n) = g.nodes.get(k) {
                        repos.insert(n.repo.clone());
                        let due =
                            n.milestone.as_ref().and_then(|m| m.due_on.as_deref()).map(|d| d.get(..10).unwrap_or(d));
                        if let Some(d) = due
                            && r.due_on.as_deref().is_none_or(|cur| d < cur)
                        {
                            r.due_on = Some(d.to_string());
                        }
                    }
                    if g.open(k) {
                        self.count(&mut p, k);
                    }
                }
            }
            _ => {
                for k in members.iter().filter(|k| g.open(k)) {
                    self.count(&mut p, k);
                }
            }
        }
        let work = tickets.iter().filter(|t| !t.watcher);
        for t in work.clone() {
            tally(&mut p, t.state);
        }
        if let Some(total) = p.total.as_mut() {
            *total =
                work.count() + p.graph_done.len() + p.graph_ready.len() + p.graph_waiting.len() + p.graph_skipped.len();
        }
        p.waiting += p.graph_waiting.len();
        p.ready = p.graph_ready.len();
        p.done = p.graph_done.len();
        p.skipped = p.graph_skipped.len();
        if finished && tickets.is_empty() && r.health.state == "idle" && p.total.is_some_and(|t| t > 0 && t == p.done) {
            r.completed = Some(true);
            r.health = InitiativeHealth {
                state: "done",
                stalled_mins: None,
                reason: format!("All {} done · no open ticket", p.done),
            };
        }
        r.repo = repos.into_iter().collect::<Vec<_>>().join(", ");
        r.progress = p;
        r.nested_epics = (!nested.is_empty()).then_some(nested);
        r.top_bottleneck_issue_id = self.top_of(members.iter()).map(|k| g.id_of(&k));
        let mut edges = Vec::new();
        for k in members.iter().filter(|k| g.open(k)) {
            for u in &g.nodes[k.as_str()].unlocks {
                let uk = g.key(u).unwrap_or_else(|| u.to_ascii_lowercase());
                let to = self.node_init.get(&uk).cloned().unwrap_or_else(|| AD_HOC.to_string());
                if to != id {
                    edges.push(CrossGroupEdge { to_initiative_id: to, from_issue: g.id_of(k), to_issue: g.id_of(&uk) });
                }
            }
        }
        edges.sort_by(|a, b| (&a.from_issue, &a.to_issue).cmp(&(&b.from_issue, &b.to_issue)));
        r.cross_group_edges_out = (!edges.is_empty()).then_some(edges);
        let threads: Vec<String> = tickets.iter().filter_map(|t| t.thread.clone()).collect();
        r.ticket_threads = (!threads.is_empty()).then_some(threads);
        r
    }

    fn health(&self, id: &str, tickets: &[&OpenTicket]) -> InitiativeHealth {
        let blocker = tickets.iter().find(|t| t.card == CardRank::Blocker);
        let needs = tickets.iter().find(|t| t.card == CardRank::Other);
        let offer = self.cards.offers.iter().find(|(_, k)| self.node_init.get(k).is_some_and(|i| i == id));
        let work = || tickets.iter().filter(|t| !t.watcher);
        let count = |s| work().filter(|t| t.live == Some(s)).count();
        let (running, waiting) = (count(TicketState::Running), count(TicketState::Waiting));
        let silent =
            work().filter_map(|t| t.last).map(|at| self.now.duration_since(at).as_secs().max(0) as u64 / 60).min();
        let h = |state, reason: String| InitiativeHealth { state, stalled_mins: None, reason };
        if let Some(t) = blocker {
            return h("blocked_on_operator", format!("Blocker card on {}", t.label));
        }
        if let Some(t) = needs {
            return h("needs_you", format!("Card on {} waits for you", t.label));
        }
        if let Some((c, _)) = offer {
            return h("needs_you", format!("Launch offer for {}", c.label.as_deref().unwrap_or("an issue")));
        }
        match (running, waiting) {
            (0, 0) => {}
            (r, 0) => return h("advancing", format!("{r} running")),
            (0, w) => return h("advancing", format!("{w} waiting")),
            (r, w) => return h("advancing", format!("{r} running · {w} waiting")),
        }
        match silent {
            Some(m) if m >= STALL_THRESHOLD_MINS => InitiativeHealth {
                state: "stalled",
                stalled_mins: Some(m),
                reason: format!("Silent {} · no open card", span(m)),
            },
            Some(m) => h("idle", format!("Idle {}", span(m))),
            None => h("idle", "No open ticket".to_string()),
        }
    }
}

fn holds_on_work(b: &BlockedIssue) -> bool {
    b.external
        || b.more_blockers
        || !b.blockers.is_empty()
        || !b.unresolved.is_empty()
        || !b.pr_stack.is_empty()
        || !b.file_conflicts.is_empty()
        || !b.open_prs.is_empty()
}

fn tally(p: &mut InitiativeProgress, s: TicketState) {
    match s {
        TicketState::Blocked => p.blocked += 1,
        TicketState::NeedsYou => p.needs_you += 1,
        TicketState::Failed => p.failed += 1,
        TicketState::Running => p.running += 1,
        TicketState::Waiting => p.waiting += 1,
        TicketState::Paused => p.paused += 1,
        TicketState::Idle => p.idle += 1,
    }
}

pub(crate) fn annotate(
    view: &mut FlowView,
    tree: &[Value],
    cards: &[Card],
    aliases: &HashMap<String, String>,
    now: Timestamp,
) {
    let mut graph = view.graph.take();
    let empty = Vec::new();
    let nodes = graph.as_ref().map_or(&empty, |g| &g.nodes);
    let g = Graphed::of(nodes, Renames::of(aliases, &view.runs, nodes));
    let cards = CardsOn::of(cards, &g.renames);
    let m = Membership::of(&view.runs, &g);
    let by_thread: HashMap<String, String> =
        g.nodes.iter().filter_map(|(k, n)| Some((n.ticket.as_ref()?.thread.clone()?, k.clone()))).collect();
    let tickets = open_tickets(tree, &cards, &by_thread, &g.renames);
    let node_init: HashMap<String, String> =
        g.nodes.keys().map(|k| (k.clone(), m.node_initiative(&view.runs, &g, k))).collect();
    let reach: HashMap<String, BTreeSet<String>> = g.nodes.keys().map(|k| (k.clone(), g.reachable(k))).collect();
    let epic_issues: HashSet<String> = tickets.iter().filter_map(|t| t.parent_issue.clone()).collect();
    let up: HashMap<String, String> = tickets
        .iter()
        .filter_map(|t| Some((t.issue.as_deref()?.to_ascii_lowercase(), t.parent_issue.clone()?)))
        .collect();
    let mut groups: BTreeMap<String, Vec<&OpenTicket>> = BTreeMap::new();
    for t in &tickets {
        groups.entry(ticket_initiative(t, &node_init, &g, &m, &view.runs, &epic_issues, &up)).or_default().push(t);
    }
    let queued = g
        .nodes
        .iter()
        .filter(|(k, n)| g.open(k) && n.flow_list == Some("queue"))
        .map(|(k, _)| k)
        .chain(cards.offers.iter().map(|(_, k)| k))
        .filter_map(|k| node_init.get(k).cloned());
    let active: HashSet<String> = groups
        .iter()
        .filter(|(_, ts)| ts.iter().any(|t| !t.watcher))
        .map(|(id, _)| id.clone())
        .chain(view.runs.iter().filter(|r| matches!(r.state, RunState::Active)).map(|r| format!("run:{}", r.id)))
        .chain(queued)
        .collect();
    let live_threads: HashMap<String, String> =
        tickets.iter().filter_map(|t| Some((t.node.clone()?, t.thread.clone()?))).collect();
    let ticketed: HashSet<String> = tickets.iter().filter_map(|t| t.node.clone()).collect();
    let ctx = Ctx {
        runs: &view.runs,
        g: &g,
        m: &m,
        cards: &cards,
        node_init: &node_init,
        reach: &reach,
        live_threads: &live_threads,
        ticketed: &ticketed,
        active: &active,
        now,
    };
    for (k, i) in &node_init {
        if g.open(k) {
            groups.entry(i.clone()).or_default();
        }
    }
    let mut ids: Vec<&String> = groups.keys().collect();
    ids.sort_by(|a, b| kind_rank(a, &view.runs).cmp(&kind_rank(b, &view.runs)));
    let mut initiatives: Vec<InitiativeRollup> = ids.into_iter().map(|id| ctx.rollup(id, &groups[id])).collect();
    initiatives.sort_by_key(|i| (i.id == AD_HOC, i.completed.is_some()));
    if !view.enabled {
        for i in &mut initiatives {
            i.progress.total = None;
        }
    }
    let cross_scope = |k: &str| -> Vec<String> {
        let repo = g.repo_of(k);
        let init = node_init.get(k);
        reach[k]
            .iter()
            .filter(|v| !g.repo_of(v).eq_ignore_ascii_case(&repo) || node_init.get(*v) != init)
            .cloned()
            .collect()
    };
    let top = ctx.top_of(g.nodes.keys().filter(|_| view.enabled)).map(|k| {
        let n = g.nodes[&k];
        let thread = ctx.thread_of(&k);
        let trans: Vec<String> = reach[&k].iter().map(|v| g.id_of(v)).collect();
        TopBottleneck {
            issue_id: n.id.clone(),
            card_id: cards.first(thread).map(|c| c.id.clone()),
            initiative_id: node_init[&k].clone(),
            direct_count: n.unlocks.len(),
            direct_issues: n.unlocks.clone(),
            transitive_count: trans.len(),
            transitive_issues: trans,
            cross_scope_issues: cross_scope(&k)
                .iter()
                .map(|v| CrossScopeIssue {
                    issue_id: g.id_of(v),
                    repo: g.repo_of(v),
                    initiative_id: node_init.get(v).cloned().unwrap_or_else(|| AD_HOC.to_string()),
                })
                .collect(),
        }
    });
    let reaches: HashMap<String, NodeReach> = g
        .by_id
        .iter()
        .map(|(id, k)| {
            let n = g.nodes[k];
            let trans: Vec<String> = reach[k].iter().map(|v| g.id_of(v)).collect();
            let cross: Vec<String> = cross_scope(k).iter().map(|v| g.id_of(v)).collect();
            let r = NodeReach {
                root_epic: g.root_epic(k).map(|r| g.id_of(&r)),
                initiative_id: Some(node_init[k].clone()),
                direct_unlocks_count: Some(n.unlocks.len()),
                transitive_unlocks_count: Some(trans.len()),
                transitive_unlocks: (!trans.is_empty()).then_some(trans),
                cross_scope_unlocks: (!cross.is_empty()).then_some(cross),
                live_parent: (n.id != *id && n.state.is_some()).then(|| n.parent.clone()).flatten(),
            };
            (id.to_string(), r)
        })
        .collect();
    if let Some(graph) = graph.as_mut() {
        for n in &mut graph.nodes {
            if let Some(r) = reaches.get(&n.id) {
                n.reach = r.clone();
            }
        }
    }
    view.graph = graph;
    view.rollups.initiatives = Some(initiatives);
    view.rollups.top_bottleneck = top;
    view.rollups.waiting_by_cause = view.enabled.then(|| WaitingByCause {
        person_open_tickets: cards.person,
        person_launch_offers: cards.offers.len(),
        dependency: view.blocked.iter().filter(|b| holds_on_work(b)).count(),
        slot: view.queue.len().saturating_sub(cards.offers.len()),
    });
}

#[derive(Clone)]
pub(crate) struct FlowLast {
    view: FlowView,
    at: String,
    writes: u64,
    scan: u64,
}

impl Wf {
    pub(crate) async fn fresh_flow_view(&self) -> Result<FlowView> {
        Ok(self.read_flow_view(Fresh::Join).await?.0)
    }

    async fn read_flow_view(&self, fresh: Fresh) -> Result<(FlowView, String)> {
        let before = self.store.flow_writes().ok();
        let (mut view, at, writes, scan) = self.flow_view_at(fresh).await?;
        self.explain_flow(&mut view)?;
        let writes = writes.or(before);
        let mut last = self.flow_last.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(writes) = writes
            && last.as_ref().is_none_or(|l| (l.writes, l.scan) <= (writes, scan))
        {
            *last = Some(FlowLast { view: view.clone(), at: at.clone(), writes, scan });
        }
        Ok((view, at))
    }

    fn last_flow_view(&self) -> Option<FlowLast> {
        let mut last = self.flow_last.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref().is_some_and(|l| self.store.flow_writes().ok() != Some(l.writes)) {
            *last = None;
        }
        last.clone()
    }

    pub async fn flow_board(&self, refresh: bool) -> Result<Value> {
        let fresh = if refresh { Fresh::New } else { Fresh::Cached };
        let (mut view, synced_at, stale) = match self.read_flow_view(fresh).await {
            Ok((view, at)) => (view, at, false),
            Err(e) => match self.last_flow_view() {
                Some(FlowLast { view, at, .. }) => {
                    tracing::warn!("flow: serving the last good view from {at}: {e:#}");
                    (view, at, true)
                }
                None => return Err(e),
            },
        };
        let tree = self.tree()?;
        let cards = self.cards()?;
        annotate(&mut view, &tree, &cards, &self.repo_identities(), self.clock.now());
        self.note_flow_titles(&view);
        view.rollups.synced_at = Some(synced_at);
        view.rollups.stale = Some(stale);
        Ok(serde_json::to_value(view)?)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::flow::{FlowPick, GraphTicket};
    use crate::flow_run::{RUN_DONE, RunEntry, RunIssue, RunProgress};

    const NOW: &str = "2026-11-25T18:00:00Z";

    fn node(id: &str) -> GraphNode {
        let (repo, n) = id.rsplit_once('#').unwrap();
        let number: u64 = n.parse().unwrap();
        GraphNode {
            id: id.to_string(),
            repo: repo.to_string(),
            number,
            label: short(id).to_string(),
            url: format!("https://github.com/{repo}/issues/{number}"),
            title: Some(format!("Title {id}")),
            state: Some("open"),
            tracked: true,
            labels: Vec::new(),
            priority: None,
            profile: None,
            milestone: None,
            track: String::new(),
            track_by: "independent",
            parent: None,
            sub_issues: Vec::new(),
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
            reach: NodeReach::default(),
            created_at: None,
            node: None,
        }
    }

    fn unlocks(mut n: GraphNode, to: &[&str]) -> GraphNode {
        n.unlocks = to.iter().map(|s| s.to_string()).collect();
        n
    }

    fn ticketed(mut n: GraphNode, thread: &str) -> GraphNode {
        n.ticket = Some(GraphTicket { thread: Some(thread.into()), link: None, status: "idle".into() });
        n
    }

    fn view(enabled: bool, nodes: Option<Vec<GraphNode>>) -> FlowView {
        FlowView {
            enabled,
            launch: None,
            max_tickets: 4,
            max_tickets_total: 4,
            active: 0,
            free: 0,
            running: Vec::new(),
            queue: Vec::new(),
            blocked: Vec::new(),
            skipped: Vec::new(),
            runs: Vec::new(),
            parent_held: HashMap::new(),
            held_blockers: Vec::new(),
            stalled: HashMap::new(),
            conflicts: None,
            planning: None,
            capacity: None,
            graph: nodes.map(|nodes| crate::flow::Graph {
                nodes,
                edges: Vec::new(),
                warnings: Vec::new(),
                dismissed_edges: Vec::new(),
            }),
            rollups: FlowRollups::default(),
        }
    }

    fn ticket(thread: &str, issue: Option<&str>, parent: Option<&str>, worker: &str, last: &str) -> Value {
        json!({
            "ticket": thread, "label": issue.map_or(thread, short), "issue": issue, "parentIssue": parent,
            "repo": issue.and_then(|i| i.rsplit_once('#')).map(|(r, _)| r), "done": false, "paused": false,
            "lastProgressAt": last, "workers": [{"status": worker}],
        })
    }

    fn card(id: &str, kind: &str, thread: Option<&str>, flow: Option<(&str, u64)>) -> Card {
        Card {
            id: id.into(),
            kind: kind.into(),
            label: thread.map(String::from),
            ticket: thread.map(String::from),
            link: None,
            text: String::new(),
            handle: None,
            options: Vec::new(),
            at: NOW.into(),
            at_local: String::new(),
            resolved: None,
            resolution: None,
            token: String::new(),
            approval: None,
            seq: 0,
            pr: None,
            pr_url: None,
            offer: None,
            move_offer: false,
            flow: flow.map(|(repo, number)| FlowPick {
                repo: repo.into(),
                number,
                label: short(repo).to_string(),
                url: String::new(),
                title: String::new(),
                key: String::new(),
                node: None,
            }),
            run: None,
            worker: None,
            asked: Vec::new(),
            escalation: None,
            ask: None,
            cause: None,
            watch: None,
            open_issue: None,
            loose_pr: None,
            exception: None,
            snoozed_until: None,
            ready_when: None,
            plan_id: None,
            plan: None,
        }
    }

    fn now() -> Timestamp {
        NOW.parse().unwrap()
    }

    fn init<'a>(v: &'a FlowView, id: &str) -> &'a InitiativeRollup {
        v.rollups.initiatives.as_ref().unwrap().iter().find(|i| i.id == id).unwrap()
    }

    fn reach_of<'a>(v: &'a FlowView, id: &str) -> &'a NodeReach {
        &v.graph.as_ref().unwrap().nodes.iter().find(|n| n.id == id).unwrap().reach
    }

    #[test]
    fn transitive_walks_stop_on_unlock_and_parent_cycles() {
        let mut a = unlocks(node("acme/w#1"), &["acme/w#2"]);
        let mut b = unlocks(node("acme/w#2"), &["acme/w#3"]);
        let c = unlocks(node("acme/w#3"), &["acme/w#1", "acme/w#2"]);
        a.parent = Some("acme/w#2".into());
        b.parent = Some("acme/w#1".into());
        let mut v = view(true, Some(vec![a, b, c]));
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        for id in ["acme/w#1", "acme/w#2", "acme/w#3"] {
            let r = reach_of(&v, id);
            assert_eq!(r.transitive_unlocks_count, Some(2), "{id}: {r:?}");
            assert!(!r.transitive_unlocks.as_ref().unwrap().contains(&id.to_string()), "{id}: {r:?}");
        }
        assert_eq!(reach_of(&v, "acme/w#3").direct_unlocks_count, Some(2));
        assert!(reach_of(&v, "acme/w#1").root_epic.is_some());
    }

    #[test]
    fn the_top_bottleneck_ranks_a_blocker_card_first_and_tags_cross_scope_unlocks() {
        let mut epic = node("acme/w#100");
        epic.sub_issues = vec!["acme/w#1".into(), "acme/w#2".into(), "acme/w#3".into()];
        let child = |id: &str| {
            let mut n = node(id);
            n.parent = Some("acme/w#100".into());
            n
        };
        let blocker = ticketed(unlocks(child("acme/w#1"), &["acme/w#2", "acme/l#9"]), "t1");
        let wide = unlocks(child("acme/w#3"), &["acme/w#4", "acme/w#5", "acme/w#6"]);
        let mut v = view(
            true,
            Some(vec![
                epic,
                blocker,
                unlocks(child("acme/w#2"), &["acme/w#7"]),
                wide,
                node("acme/w#4"),
                node("acme/w#5"),
                node("acme/w#6"),
                node("acme/w#7"),
                node("acme/l#9"),
            ]),
        );
        let tree = [ticket("t1", Some("acme/w#1"), Some("acme/w#100"), "idle", NOW)];
        annotate(&mut v, &tree, &[card("c1", "blocker", Some("t1"), None)], &HashMap::new(), now());
        let top = v.rollups.top_bottleneck.as_ref().unwrap();
        assert_eq!(top.issue_id, "acme/w#1");
        assert_eq!(top.card_id.as_deref(), Some("c1"));
        assert_eq!((top.direct_count, top.transitive_count), (2, 3));
        assert_eq!(
            top.cross_scope_issues.iter().map(|c| c.issue_id.as_str()).collect::<Vec<_>>(),
            ["acme/l#9", "acme/w#7"]
        );
        let epic = init(&v, "epic:acme/w#100");
        assert_eq!(epic.health.state, "blocked_on_operator");
        assert_eq!(epic.progress.blocked, 1);
        assert_eq!(epic.progress.total, Some(3));
        assert_eq!(reach_of(&v, "acme/w#2").root_epic.as_deref(), Some("acme/w#100"));
        let rows: Vec<&str> = v.rollups.initiatives.as_ref().unwrap().iter().map(|i| i.id.as_str()).collect();
        for n in &v.graph.as_ref().unwrap().nodes {
            assert!(rows.contains(&n.reach.initiative_id.as_deref().unwrap()), "{n:?} not in {rows:?}");
        }
        assert_eq!(init(&v, AD_HOC).slots, InitiativeSlots::default());
    }

    fn backlog_and_active_epics() -> Vec<GraphNode> {
        let mut nodes = epic_of("acme/w#100", &["acme/w#1", "acme/w#3"]);
        nodes[1].unlocks = vec!["acme/w#2".into()];
        nodes.push(node("acme/w#2"));
        let mut backlog = epic_of("acme/b#200", &["acme/b#201"]);
        backlog[1].unlocks = (202..=206).map(|n| format!("acme/b#{n}")).collect();
        nodes.extend(backlog);
        nodes.extend((202..=206).map(|n| node(&format!("acme/b#{n}"))));
        nodes
    }

    #[test]
    fn an_idle_backlog_epic_does_not_win_the_top_bottleneck_over_an_active_initiative() {
        let mut v = view(true, Some(backlog_and_active_epics()));
        let tree = [ticket("t3", Some("acme/w#3"), Some("acme/w#100"), "running", NOW)];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let top = v.rollups.top_bottleneck.as_ref().unwrap();
        assert_eq!((top.issue_id.as_str(), top.initiative_id.as_str()), ("acme/w#1", "epic:acme/w#100"));
        assert_eq!(init(&v, "epic:acme/b#200").top_bottleneck_issue_id.as_deref(), Some("acme/b#201"));
    }

    #[test]
    fn the_top_bottleneck_falls_back_to_the_backlog_with_no_active_work() {
        let mut v = view(true, Some(backlog_and_active_epics()));
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        assert_eq!(v.rollups.top_bottleneck.as_ref().unwrap().issue_id, "acme/b#201");
    }

    #[test]
    fn an_active_run_or_a_queued_issue_marks_its_initiative_active_for_the_top_bottleneck() {
        let mut v = view(true, Some(backlog_and_active_epics()));
        v.runs.push(run_on("run-1", RunTarget::Epic { epic: "acme/w#100".into() }, &[("acme/w#3", RUN_START)]));
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        assert_eq!(v.rollups.top_bottleneck.as_ref().unwrap().issue_id, "acme/w#1");

        let mut nodes = backlog_and_active_epics();
        nodes.iter_mut().find(|n| n.id == "acme/w#3").unwrap().flow_list = Some("queue");
        let mut v = view(true, Some(nodes));
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        assert_eq!(v.rollups.top_bottleneck.as_ref().unwrap().issue_id, "acme/w#1");
    }

    #[test]
    fn a_backlog_bottleneck_holding_active_work_downstream_stays_in_the_active_tier() {
        let mut nodes = backlog_and_active_epics();
        nodes.iter_mut().find(|n| n.id == "acme/b#201").unwrap().unlocks.push("acme/w#3".into());
        let mut v = view(true, Some(nodes));
        let tree = [ticket("t3", Some("acme/w#3"), Some("acme/w#100"), "running", NOW)];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        assert_eq!(v.rollups.top_bottleneck.as_ref().unwrap().issue_id, "acme/b#201");
    }

    #[test]
    fn a_finished_epic_with_no_open_ticket_is_flagged_done_and_listed_after_active_work() {
        let mut nodes = epic_of("acme/d#300", &["acme/d#301", "acme/d#302"]);
        for n in &mut nodes[1..] {
            n.state = Some("closed");
        }
        nodes.extend(epic_of("acme/w#100", &["acme/w#1", "acme/w#3"]));
        nodes.push(node("acme/s#1"));
        let mut v = view(true, Some(nodes));
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        let done = init(&v, "epic:acme/d#300");
        assert_eq!(done.completed, Some(true));
        assert_eq!((done.progress.done, done.progress.total), (2, Some(2)));
        assert_eq!(done.health.state, "done");
        assert_eq!(done.health.reason, "All 2 done · no open ticket");
        assert_eq!(init(&v, "epic:acme/w#100").completed, None);
        let rows: Vec<&str> = v.rollups.initiatives.as_ref().unwrap().iter().map(|i| i.id.as_str()).collect();
        assert_eq!(rows, ["epic:acme/w#100", "epic:acme/d#300", AD_HOC]);

        let mut nodes = epic_of("acme/d#300", &["acme/d#301"]);
        nodes[1].state = Some("closed");
        let mut v = view(true, Some(nodes));
        let tree = [ticket("t300", Some("acme/d#300"), None, "running", NOW)];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let live = init(&v, "epic:acme/d#300");
        assert_eq!((live.completed, live.health.state), (None, "advancing"));
    }

    fn finished_epic() -> Vec<GraphNode> {
        let mut nodes = epic_of("acme/d#300", &["acme/d#301", "acme/d#302"]);
        for n in &mut nodes[1..] {
            n.state = Some("closed");
        }
        nodes
    }

    #[test]
    fn an_epic_is_not_done_while_any_sub_issue_may_still_be_open() {
        let mut nodes = finished_epic();
        let mut lane = node("acme/d#303");
        lane.parent = Some("acme/d#300".into());
        nodes[0].sub_issues.push(lane.id.clone());
        nodes.push(lane);
        let mut v = view(true, Some(nodes));
        v.runs.push(run_on("lane-1", RunTarget::Lane { lane: "ops".into() }, &[("acme/d#303", RUN_START)]));
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        let held = init(&v, "epic:acme/d#300");
        assert_eq!((held.progress.done, held.progress.total), (2, Some(2)));
        assert_eq!(held.completed, None);

        let mut nodes = finished_epic();
        nodes[0].more_sub_issues = true;
        let mut v = view(true, Some(nodes));
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        assert_eq!(init(&v, "epic:acme/d#300").completed, None);
    }

    #[test]
    fn a_finished_epic_with_its_root_queued_or_offered_is_not_done() {
        let mut nodes = finished_epic();
        nodes[0].flow_list = Some("queue");
        let mut v = view(true, Some(nodes));
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        assert_eq!(init(&v, "epic:acme/d#300").completed, None);

        let mut v = view(true, Some(finished_epic()));
        annotate(&mut v, &[], &[card("o1", "launch", None, Some(("acme/d", 300)))], &HashMap::new(), now());
        let offered = init(&v, "epic:acme/d#300");
        assert_eq!((offered.completed, offered.health.state), (None, "needs_you"));
    }

    #[test]
    fn a_closed_dependent_does_not_lift_a_backlog_bottleneck_into_the_active_tier() {
        let mut nodes = backlog_and_active_epics();
        let mut closed = node("acme/w#4");
        closed.parent = Some("acme/w#100".into());
        closed.state = Some("closed");
        nodes[0].sub_issues.push(closed.id.clone());
        nodes.push(closed);
        nodes.iter_mut().find(|n| n.id == "acme/b#201").unwrap().unlocks.push("acme/w#4".into());
        let mut v = view(true, Some(nodes));
        let tree = [ticket("t3", Some("acme/w#3"), Some("acme/w#100"), "running", NOW)];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        assert_eq!(v.rollups.top_bottleneck.as_ref().unwrap().issue_id, "acme/w#1");

        let mut nodes = backlog_and_active_epics();
        let mut closed = node("acme/x#9");
        closed.state = Some("closed");
        closed.unlocks = vec!["acme/w#3".into()];
        nodes.push(closed);
        nodes.iter_mut().find(|n| n.id == "acme/b#201").unwrap().unlocks.push("acme/x#9".into());
        let mut v = view(true, Some(nodes));
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        assert_eq!(v.rollups.top_bottleneck.as_ref().unwrap().issue_id, "acme/w#1");
    }

    #[test]
    fn an_active_issue_holding_only_closed_work_does_not_outrank_open_backlog_work() {
        let mut nodes = backlog_and_active_epics();
        nodes.iter_mut().find(|n| n.id == "acme/w#2").unwrap().state = Some("closed");
        let mut gone = node("acme/w#5");
        gone.state = Some("closed");
        nodes.push(gone);
        nodes.iter_mut().find(|n| n.id == "acme/w#1").unwrap().unlocks.push("acme/w#5".into());
        nodes.iter_mut().find(|n| n.id == "acme/b#201").unwrap().unlocks.truncate(1);
        let mut v = view(true, Some(nodes));
        let tree = [ticket("t3", Some("acme/w#3"), Some("acme/w#100"), "running", NOW)];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        assert_eq!(v.rollups.top_bottleneck.as_ref().unwrap().issue_id, "acme/b#201");
    }

    #[test]
    fn an_open_grandchild_under_a_closed_sub_issue_keeps_its_epic_open() {
        let mut nodes = finished_epic();
        let mut grandchild = node("acme/d#310");
        grandchild.parent = Some("acme/d#301".into());
        nodes.push(grandchild);
        let mut v = view(true, Some(nodes));
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        let epic = init(&v, "epic:acme/d#300");
        assert_eq!((epic.progress.done, epic.progress.total, epic.completed), (2, Some(3), None));
    }

    #[test]
    fn the_top_bottleneck_sees_a_ticket_the_cached_graph_does_not_know() {
        let mut v = view(true, Some(vec![unlocks(node("acme/w#1"), &["acme/w#2"]), node("acme/w#2")]));
        let tree = [ticket("t9", Some("acme/w#1"), None, "idle", NOW)];
        annotate(&mut v, &tree, &[card("c9", "blocker", Some("t9"), None)], &HashMap::new(), now());
        let top = v.rollups.top_bottleneck.as_ref().unwrap();
        assert_eq!((top.issue_id.as_str(), top.card_id.as_deref()), ("acme/w#1", Some("c9")));
    }

    #[test]
    fn flow_off_with_a_graph_hides_the_bottleneck_and_github_totals() {
        let mut epic = node("acme/w#100");
        epic.sub_issues = vec!["acme/w#1".into()];
        let mut child = ticketed(unlocks(node("acme/w#1"), &["acme/w#2"]), "t1");
        child.parent = Some("acme/w#100".into());
        let mut v = view(false, Some(vec![epic, child, node("acme/w#2")]));
        let tree = [ticket("t1", Some("acme/w#1"), Some("acme/w#100"), "running", NOW)];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        assert!(v.rollups.top_bottleneck.is_none());
        assert!(v.rollups.waiting_by_cause.is_none());
        let epic = init(&v, "epic:acme/w#100");
        assert_eq!((epic.progress.total, epic.progress.running, epic.slots.used), (None, 1, 1));
        assert_eq!(reach_of(&v, "acme/w#1").transitive_unlocks_count, Some(1));
    }

    #[test]
    fn dependency_waits_leave_out_label_only_holds() {
        let held = |n: u64, label_only: bool| {
            let blockers = if label_only {
                Vec::new()
            } else {
                vec![crate::flow::IssueRef {
                    repo: "acme/w".into(),
                    number: 1,
                    label: "w#1".into(),
                    url: String::new(),
                    title: None,
                }]
            };
            BlockedIssue {
                issue: crate::flow::FlowIssue {
                    repo: "acme/w".into(),
                    number: n,
                    label: format!("w#{n}"),
                    url: String::new(),
                    title: String::new(),
                    priority: None,
                    profile: None,
                    milestone: None,
                    created_at: NOW.into(),
                    parent: None,
                    unblocked_by: Vec::new(),
                    wait: None,
                    key: String::new(),
                    node: None,
                },
                blockers,
                more_blockers: false,
                external: false,
                blocked_label: label_only,
                unresolved: Vec::new(),
                pr_stack: Vec::new(),
                file_conflicts: Vec::new(),
                open_prs: Vec::new(),
                stacked: Vec::new(),
            }
        };
        let mut v = view(true, None);
        v.blocked = vec![held(2, false), held(3, true)];
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        assert_eq!(v.rollups.waiting_by_cause.as_ref().unwrap().dependency, 1);
    }

    #[test]
    fn flow_off_still_groups_tickets_and_derives_stalled_health() {
        let mut v = view(false, None);
        let old = "2026-11-25T14:00:00Z";
        let tree = [
            ticket("t1", Some("acme/g#21"), Some("acme/g#20"), "idle", old),
            ticket("t2", Some("acme/g#22"), Some("acme/g#20"), "idle", "2026-11-25T15:00:00Z"),
            ticket("t3", Some("acme/g#20"), None, "idle", old),
            ticket("t4", Some("acme/w#9"), None, "running", NOW),
        ];
        annotate(&mut v, &tree, &[card("f1", "flow", None, Some(("acme/w", 12)))], &HashMap::new(), now());
        let epic = init(&v, "epic:acme/g#20");
        assert_eq!(epic.slots.used, 3);
        assert_eq!(epic.progress.total, None);
        assert_eq!(epic.health.state, "stalled");
        assert_eq!(epic.health.stalled_mins, Some(180));
        assert_eq!(init(&v, AD_HOC).health.state, "advancing");
        let used: usize = v.rollups.initiatives.as_ref().unwrap().iter().map(|i| i.slots.used).sum();
        assert_eq!(used, 4);
        assert!(v.rollups.waiting_by_cause.is_none());
        assert!(v.rollups.top_bottleneck.is_none());
        let json = serde_json::to_value(&v).unwrap();
        assert!(json.get("waitingByCause").is_none() && json.get("graph").is_none(), "{json}");
    }

    #[test]
    fn an_uncovered_grandchild_groups_under_its_root_epic() {
        let mut v = view(true, Some(vec![]));
        let mut jira = ticket("t4", Some("PROJ-9"), Some("PROJ-8"), "idle", NOW);
        jira["repo"] = json!(null);
        let mut jira_parent = ticket("t5", Some("PROJ-8"), Some("PROJ-1"), "idle", NOW);
        jira_parent["repo"] = json!(null);
        let tree = [
            ticket("t1", Some("acme/w#1"), None, "idle", NOW),
            ticket("t2", Some("acme/w#2"), Some("acme/w#1"), "idle", NOW),
            ticket("t3", Some("acme/w#3"), Some("acme/w#2"), "idle", NOW),
            jira,
            jira_parent,
        ];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let ids: Vec<&str> = v.rollups.initiatives.as_ref().unwrap().iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["epic:PROJ-1", "epic:acme/w#1"]);
        assert_eq!(init(&v, "epic:acme/w#1").slots.used, 3);
        assert_eq!(init(&v, "epic:PROJ-1").slots.used, 2);
    }

    #[test]
    fn a_ticket_waiting_for_an_exception_counts_as_needing_the_owner() {
        let mut v = view(true, Some(vec![ticketed(node("acme/w#1"), "t1")]));
        let tree = [ticket("t1", Some("acme/w#1"), None, "running", NOW)];
        let mut ask = card("x1", "exception", None, None);
        ask.exception = Some(
            serde_json::from_value(json!({
                "thread": "worker", "ticket": "t1", "request": "one", "expiresAt": NOW,
                "scope": {"kind":"process", "action":"Run early", "target":"Staging", "reason":"Window closing"}
            }))
            .unwrap(),
        );
        let cards = [ask];
        annotate(&mut v, &tree, &cards, &HashMap::new(), now());
        let initiative = init(&v, AD_HOC);
        assert_eq!(initiative.health.state, "needs_you");
        assert_eq!(initiative.progress.needs_you, 1);
        assert!(crate::board::carded_tickets(&cards).contains("t1"));
        assert!(crate::board::held_by(&cards).contains("t1"));
    }

    #[test]
    fn jira_and_gitlab_tickets_keep_slots_without_github_totals() {
        let mut v = view(true, Some(vec![ticketed(node("acme/w#1"), "t3")]));
        let mut jira = ticket("t1", Some("PROJ-123"), Some("PROJ-10"), "running", NOW);
        jira["repo"] = json!(null);
        jira["project"] = json!("payments");
        let tree = [
            jira,
            ticket("t2", Some("gitlab.example/grp/proj#42"), None, "idle", NOW),
            ticket("t3", Some("acme/w#1"), None, "idle", NOW),
        ];
        annotate(&mut v, &tree, &[card("c1", "gate", Some("t2"), None)], &HashMap::new(), now());
        let proj = init(&v, "epic:PROJ-10");
        assert_eq!((proj.kind, proj.name.as_str(), proj.repo.as_str()), ("epic", "PROJ-10", "payments"));
        assert_eq!(proj.progress.total, None);
        assert_eq!(proj.progress.running, 1);
        assert_eq!(proj.slots.active_workers, 1);
        let adhoc = init(&v, AD_HOC);
        assert_eq!(adhoc.slots.used, 2);
        assert_eq!(adhoc.health.state, "needs_you");
        assert_eq!(adhoc.progress.needs_you, 1);
        let w = v.rollups.waiting_by_cause.as_ref().unwrap();
        assert_eq!((w.person_open_tickets, w.person_launch_offers), (1, 0));
    }

    #[test]
    fn run_rollups_mirror_run_members_and_fold_the_lane_track() {
        let issue = |id: &str| {
            let n = node(id);
            RunIssue {
                id: n.id.clone(),
                repo: n.repo.clone(),
                number: n.number,
                label: n.label.clone(),
                url: n.url.clone(),
                title: String::new(),
                node: None,
            }
        };
        let entry = |id: &str, status: &'static str| RunEntry {
            issue: issue(id),
            status,
            reason: None,
            on: Vec::new(),
            why: String::new(),
        };
        let mut a = ticketed(unlocks(node("acme/l#1"), &["acme/l#2"]), "t1");
        a.track = "billing".into();
        a.track_by = "label";
        let mut extra = node("acme/l#3");
        extra.track = "billing".into();
        extra.track_by = "label";
        extra.flow_list = Some("queue");
        let mut v = view(true, Some(vec![a, node("acme/l#2"), extra]));
        v.runs.push(RunView {
            id: "run-2".into(),
            target: RunTarget::Lane { lane: "billing".into() },
            slots: 2,
            state: RunState::Active,
            started_at: NOW.into(),
            updated_at: NOW.into(),
            progress: RunProgress::default(),
            members: vec![
                entry("acme/l#0", RUN_DONE),
                entry("acme/l#1", RUN_RUNNING),
                entry("acme/l#2", RUN_WAITING),
                entry("acme/l#4", RUN_RUNNING),
                entry("acme/l#5", RUN_SKIPPED),
                entry("acme/l#6", RUN_STALLED),
            ],
            nested: Vec::new(),
            held: Vec::new(),
            epic_node: None,
            map: None,
        });
        let tree = [
            ticket("t1", Some("acme/l#1"), None, "running", NOW),
            ticket("t3", Some("acme/l#3"), None, "running", NOW),
        ];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let run = init(&v, "run:run-2");
        assert_eq!((run.slots.used, run.slots.active_workers), (2, 2));
        assert_eq!((run.kind, run.name.as_str()), ("lane_run", "Billing"));
        assert_eq!(
            run.progress,
            InitiativeProgress {
                done: 1,
                total: Some(7),
                running: 2,
                waiting: 3,
                skipped: 1,
                graph_waiting: vec!["acme/l#2".into(), "acme/l#4".into(), "acme/l#6".into()],
                graph_done: vec!["acme/l#0".into()],
                graph_skipped: vec!["acme/l#5".into()],
                ..InitiativeProgress::default()
            }
        );
        assert_eq!(reach_of(&v, "acme/l#3").initiative_id.as_deref(), Some("run:run-2"));
        assert_eq!(run.top_bottleneck_issue_id.as_deref(), Some("acme/l#1"));
        assert!(run.cross_group_edges_out.is_none());
    }
    #[test]
    fn an_epic_runs_rollup_marks_its_flagged_watcher_once_the_gate_clears() {
        let issue = |id: &str| {
            let n = node(id);
            RunIssue {
                id: n.id.clone(),
                repo: n.repo.clone(),
                number: n.number,
                label: n.label.clone(),
                url: n.url.clone(),
                title: String::new(),
                node: None,
            }
        };
        let mut sub = ticketed(node("acme/w#11"), "t11");
        sub.parent = Some("acme/w#10".into());
        let mut epic = ticketed(node("acme/w#10"), "t10");
        epic.sub_issues = vec!["acme/w#11".into()];
        let mut v = view(true, Some(vec![epic, sub]));
        v.runs.push(RunView {
            id: "run-1".into(),
            target: RunTarget::Epic { epic: "acme/w#10".into() },
            slots: 2,
            state: RunState::Active,
            started_at: NOW.into(),
            updated_at: NOW.into(),
            progress: RunProgress::default(),
            members: vec![RunEntry {
                issue: issue("acme/w#11"),
                status: RUN_RUNNING,
                reason: None,
                on: Vec::new(),
                why: String::new(),
            }],
            nested: Vec::new(),
            held: Vec::new(),
            epic_node: None,
            map: None,
        });
        let mut watcher = ticket("t10", Some("acme/w#10"), None, "idle", NOW);
        watcher["isEpicWatcher"] = json!(true);
        let tree = [watcher, ticket("t11", Some("acme/w#11"), Some("acme/w#10"), "running", NOW)];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let run = init(&v, "run:run-1");
        assert!(run.slots.includes_watcher, "{:?}", run.slots);
        assert_eq!(run.slots.used, 1, "the watcher holds no slot");
    }

    fn renamed_split(member_id: &str, aliases: &[(&str, &str)]) -> FlowView {
        renamed_split_on("acme/gadgets#540", member_id, aliases, Vec::new(), Vec::new())
    }

    fn renamed_split_on(
        target: &str,
        member_id: &str,
        aliases: &[(&str, &str)],
        extra_nodes: Vec<GraphNode>,
        extra_tickets: Vec<Value>,
    ) -> FlowView {
        let mut epic = ticketed(node("acme/widgets#540"), "t540");
        epic.sub_issues = vec!["acme/widgets#545".into()];
        let mut sub = ticketed(node("acme/widgets#545"), "t545");
        sub.parent = Some("acme/widgets#540".into());
        let mut v = view(true, Some([vec![epic, sub], extra_nodes].concat()));
        let live = node("acme/widgets#545");
        v.runs.push(RunView {
            id: "run-7".into(),
            target: RunTarget::Epic { epic: target.into() },
            slots: 2,
            state: RunState::Active,
            started_at: NOW.into(),
            updated_at: NOW.into(),
            progress: RunProgress::default(),
            members: vec![RunEntry {
                issue: RunIssue {
                    id: member_id.into(),
                    repo: live.repo.clone(),
                    number: live.number,
                    label: live.label.clone(),
                    url: live.url.clone(),
                    title: String::new(),
                    node: None,
                },
                status: RUN_RUNNING,
                reason: None,
                on: Vec::new(),
                why: String::new(),
            }],
            nested: Vec::new(),
            held: Vec::new(),
            epic_node: None,
            map: None,
        });
        let mut watcher = ticket("t540-old", Some("acme/gadgets#540"), None, "idle", "2026-11-23T23:00:00Z");
        watcher["isEpicWatcher"] = json!(true);
        let tree = [
            vec![watcher, ticket("t545", Some("acme/widgets#545"), Some("acme/widgets#540"), "running", NOW)],
            extra_tickets,
        ]
        .concat();
        let aliases = aliases.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        annotate(&mut v, &tree, &[], &aliases, now());
        v
    }

    fn assert_one_initiative(v: &FlowView) {
        let rows = v.rollups.initiatives.as_ref().unwrap();
        assert_eq!(rows.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["run:run-7"], "{rows:#?}");
        let run = &rows[0];
        assert_eq!((run.kind, run.name.as_str()), ("epic_run", "Title acme/widgets#540"));
        assert_eq!(run.epic_id.as_deref(), Some("acme/widgets#540"));
        assert_eq!(run.repo, "acme/widgets");
        assert!(run.slots.includes_watcher, "{:?}", run.slots);
        assert_eq!((run.slots.used, run.progress.running), (1, 1));
        assert_eq!(reach_of(v, "acme/widgets#540").initiative_id.as_deref(), Some("run:run-7"));
        assert_eq!(run.ticket_threads.as_deref(), Some(&["t540-old".to_string(), "t545".to_string()][..]));
    }

    #[test]
    fn a_renamed_repos_epic_watcher_and_run_stay_one_initiative_from_run_member_evidence() {
        assert_one_initiative(&renamed_split("acme/gadgets#545", &[]));
    }

    #[test]
    fn a_renamed_repos_epic_watcher_and_run_stay_one_initiative_from_github_redirects() {
        assert_one_initiative(&renamed_split("acme/widgets#545", &[("acme/gadgets", "acme/widgets")]));
    }

    #[test]
    fn a_run_on_an_old_slug_issue_url_stays_one_initiative() {
        let url = "https://github.com/acme/gadgets/issues/540";
        assert_one_initiative(&renamed_split_on(url, "acme/gadgets#545", &[], Vec::new(), Vec::new()));
    }

    #[test]
    fn a_ticket_placeholder_on_the_old_slug_does_not_block_member_evidence() {
        let mut placeholder = ticketed(node("acme/gadgets#540"), "t540-old");
        placeholder.title = None;
        placeholder.state = None;
        assert_one_initiative(&renamed_split_on(
            "acme/gadgets#540",
            "acme/gadgets#545",
            &[],
            vec![placeholder],
            Vec::new(),
        ));
    }

    #[test]
    fn a_slug_github_confirmed_as_its_own_repo_is_not_aliased_from_members() {
        let other = ticket("tg", Some("acme/gadgets#545"), None, "running", NOW);
        let v = renamed_split_on(
            "acme/gadgets#540",
            "acme/gadgets#545",
            &[("acme/gadgets", "acme/gadgets")],
            Vec::new(),
            vec![other],
        );
        let run = init(&v, "run:run-7");
        assert!(!run.ticket_threads.iter().flatten().any(|t| t == "tg"), "{run:#?}");
    }

    #[test]
    fn an_old_slug_the_graph_still_lists_as_its_own_repo_is_not_aliased() {
        let mut v = renamed_split("acme/gadgets#545", &[]);
        let mut nodes = v.graph.take().unwrap().nodes;
        nodes.push(ticketed(node("acme/gadgets#545"), "tg545"));
        let mut v2 = view(true, Some(nodes));
        v2.runs = std::mem::take(&mut v.runs);
        let tree = [
            ticket("t545", Some("acme/widgets#545"), Some("acme/widgets#540"), "running", NOW),
            ticket("tg545", Some("acme/gadgets#545"), None, "running", NOW),
        ];
        annotate(&mut v2, &tree, &[], &HashMap::new(), now());
        assert_ne!(reach_of(&v2, "acme/gadgets#545").initiative_id.as_deref(), Some("run:run-7"));
        let run = init(&v2, "run:run-7");
        assert_eq!(run.ticket_threads.as_deref(), Some(&["t545".to_string()][..]));
    }

    #[test]
    fn a_run_keeps_its_epic_when_a_new_repo_takes_the_old_slug() {
        let mut squatter = ticketed(node("acme/gadgets#540"), "tg540");
        squatter.sub_issues = vec!["acme/gadgets#541".into()];
        let mut stray = ticketed(node("acme/gadgets#541"), "tg541");
        stray.parent = Some("acme/gadgets#540".into());
        let v = renamed_split_on(
            "acme/gadgets#540",
            "acme/gadgets#545",
            &[("acme/gadgets", "acme/gadgets")],
            vec![squatter, stray],
            vec![ticket("tg541", Some("acme/gadgets#541"), Some("acme/gadgets#540"), "running", NOW)],
        );
        let run = init(&v, "run:run-7");
        assert_eq!((run.name.as_str(), run.epic_id.as_deref()), ("Title acme/widgets#540", Some("acme/widgets#540")));
        assert_eq!(run.ticket_threads.as_deref(), Some(&["t545".to_string()][..]), "{run:#?}");
        assert_eq!((run.slots.used, run.progress.total), (1, Some(1)));
        assert_eq!(reach_of(&v, "acme/widgets#540").initiative_id.as_deref(), Some("run:run-7"));
        assert_eq!(reach_of(&v, "acme/gadgets#541").initiative_id.as_deref(), Some("epic:acme/gadgets#540"));
    }

    #[test]
    fn a_run_keeps_its_epic_when_the_old_slug_is_taken_and_its_issue_is_not_in_the_graph() {
        let v = renamed_split_on(
            "acme/gadgets#540",
            "acme/gadgets#545",
            &[("acme/gadgets", "acme/gadgets")],
            Vec::new(),
            Vec::new(),
        );
        let run = init(&v, "run:run-7");
        assert_eq!((run.name.as_str(), run.epic_id.as_deref()), ("Title acme/widgets#540", Some("acme/widgets#540")));
    }

    #[test]
    fn an_old_slug_placeholder_names_its_live_nodes_parent() {
        let mut v = renamed_split("acme/gadgets#545", &[]);
        let mut nodes = v.graph.take().unwrap().nodes;
        nodes.iter_mut().find(|n| n.id == "acme/widgets#545").unwrap().ticket = None;
        let mut placeholder = ticketed(node("acme/gadgets#545"), "t545");
        placeholder.title = None;
        placeholder.state = None;
        nodes.push(placeholder);
        let mut v2 = view(true, Some(nodes));
        v2.runs = std::mem::take(&mut v.runs);
        let tree = [ticket("t545", Some("acme/gadgets#545"), Some("acme/gadgets#540"), "running", NOW)];
        annotate(&mut v2, &tree, &[], &HashMap::new(), now());
        let nodes = &v2.graph.as_ref().unwrap().nodes;
        let old = nodes.iter().find(|n| n.id == "acme/gadgets#545").unwrap();
        assert_eq!(old.reach.live_parent.as_deref(), Some("acme/widgets#540"));
        assert_eq!(old.parent, None, "the placeholder keeps its own dependency data");
        assert_eq!(old.ticket.as_ref().and_then(|t| t.thread.as_deref()), Some("t545"));
        let live = nodes.iter().find(|n| n.id == "acme/widgets#545").unwrap();
        assert_eq!(live.reach.live_parent, None);
    }

    #[test]
    fn a_renamed_epic_outside_the_graph_still_shows_its_live_ref() {
        let mut v = view(true, Some(Vec::new()));
        v.runs = renamed_split("acme/gadgets#545", &[]).runs;
        let tree = [ticket("t545", Some("acme/gadgets#545"), None, "running", NOW)];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let run = init(&v, "run:run-7");
        assert_eq!(run.slots.used, 1);
        assert_eq!((run.name.as_str(), run.epic_id.as_deref()), ("widgets#540", Some("acme/widgets#540")));
    }

    #[test]
    fn an_initiative_sums_its_tickets_execution_slots() {
        let mut v = view(false, None);
        let slotted = |id: &str, issue: &str, slots: u64| {
            let status = if slots > 0 { "running" } else { "idle" };
            let mut t = ticket(id, Some(issue), Some("acme/g#20"), status, NOW);
            t["activeSlots"] = json!(slots);
            t
        };
        let mut watcher = slotted("t0", "acme/g#20", 0);
        watcher["isEpicWatcher"] = json!(true);
        watcher["parentIssue"] = json!(null);
        let tree =
            [watcher, slotted("t1", "acme/g#21", 3), slotted("t2", "acme/g#22", 0), slotted("t3", "acme/g#23", 1)];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let epic = init(&v, "epic:acme/g#20");
        assert_eq!(
            epic.slots,
            InitiativeSlots { used: 3, active_work: 4, active_workers: 2, includes_watcher: true },
            "a fan-out holds 3, a paused ticket none, the watcher none"
        );
        let json = serde_json::to_value(&epic.slots).unwrap();
        assert_eq!(json["activeWork"], 4, "{json}");
    }

    #[test]
    fn a_waiting_worker_or_thread_keeps_its_initiative_advancing() {
        let old = "2026-11-25T14:00:00Z";
        let cases = [
            ("worker waits", ticket("t1", Some("acme/g#21"), Some("acme/g#20"), "waiting", old), "1 waiting"),
            (
                "thread waits",
                {
                    let mut t = ticket("t1", Some("acme/g#21"), Some("acme/g#20"), "idle", old);
                    t["status"] = json!("waiting");
                    t
                },
                "1 waiting",
            ),
            (
                "thread launching",
                {
                    let mut t = ticket("t1", Some("acme/g#21"), Some("acme/g#20"), "idle", old);
                    t["status"] = json!("launching");
                    t["workers"] = json!([]);
                    t
                },
                "1 running",
            ),
        ];
        for (why, t, reason) in cases {
            let mut v = view(false, None);
            annotate(&mut v, &[t], &[], &HashMap::new(), now());
            let epic = init(&v, "epic:acme/g#20");
            assert_eq!((epic.health.state, epic.health.reason.as_str()), ("advancing", reason), "{why}");
            assert_eq!((epic.progress.idle, epic.slots.active_workers), (0, 0), "{why}");
        }
    }

    #[test]
    fn a_waiting_ticket_counts_as_waiting_and_a_done_worker_counts_for_nothing() {
        let mut v = view(false, None);
        let mut done = ticket("t3", Some("acme/g#23"), Some("acme/g#20"), "running", "2026-11-25T14:00:00Z");
        done["workers"][0]["done"] = json!(true);
        let tree = [
            ticket("t1", Some("acme/g#21"), Some("acme/g#20"), "running", NOW),
            ticket("t2", Some("acme/g#22"), Some("acme/g#20"), "waiting", NOW),
            done,
        ];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let epic = init(&v, "epic:acme/g#20");
        assert_eq!((epic.progress.running, epic.progress.waiting, epic.progress.idle), (1, 1, 1));
        assert_eq!(epic.health.reason, "1 running · 1 waiting");
    }

    #[test]
    fn a_failed_worker_beside_a_live_one_counts_as_failed_and_keeps_its_initiative_advancing() {
        let mut v = view(false, None);
        let mut t = ticket("t1", Some("acme/g#21"), Some("acme/g#20"), "running", "2026-11-25T14:00:00Z");
        t["workers"] = json!([{"status": "failed"}, {"status": "running"}]);
        annotate(&mut v, &[t], &[], &HashMap::new(), now());
        let epic = init(&v, "epic:acme/g#20");
        assert_eq!((epic.progress.failed, epic.progress.running, epic.progress.blocked), (1, 0, 0));
        assert_eq!((epic.health.state, epic.health.reason.as_str()), ("advancing", "1 running"));
        let json = serde_json::to_value(&epic.progress).unwrap();
        assert_eq!(json["failed"], 1, "{json}");
    }

    #[test]
    fn a_stuck_launch_counts_as_failed_even_with_a_card_and_ages_from_its_launch() {
        let mut v = view(false, None);
        let mut t = ticket("t1", Some("acme/g#21"), Some("acme/g#20"), "idle", NOW);
        t["status"] = json!("stuck");
        t["workers"] = json!([]);
        t.as_object_mut().unwrap().remove("lastProgressAt");
        t["upAt"] = json!("2026-11-25T13:00:00Z");
        annotate(&mut v, std::slice::from_ref(&t), &[card("c1", "report", Some("t1"), None)], &HashMap::new(), now());
        let epic = init(&v, "epic:acme/g#20");
        assert_eq!((epic.progress.failed, epic.progress.needs_you), (1, 0));
        assert_eq!(epic.health.state, "needs_you", "its open card still sets health");
        let mut v = view(false, None);
        annotate(&mut v, &[t], &[], &HashMap::new(), now());
        let epic = init(&v, "epic:acme/g#20");
        assert_eq!((epic.health.state, epic.health.stalled_mins), ("stalled", Some(300)));
    }

    #[test]
    fn a_threadless_stuck_launch_takes_health_from_its_report() {
        let mut v = view(false, None);
        let mut t = ticket("t1", Some("acme/g#21"), Some("acme/g#20"), "idle", "2026-11-25T13:00:00Z");
        t["ticket"] = json!(null);
        t["status"] = json!("stuck");
        t["workers"] = json!([]);
        let mut report = card("r1", "report", None, None);
        report.label = Some("g#21".into());
        annotate(&mut v, std::slice::from_ref(&t), std::slice::from_ref(&report), &HashMap::new(), now());
        let epic = init(&v, "epic:acme/g#20");
        assert_eq!((epic.health.state, epic.progress.failed), ("needs_you", 1));
        let mut bound = t.clone();
        bound["ticket"] = json!("t1");
        let mut v = view(false, None);
        annotate(&mut v, &[bound], std::slice::from_ref(&report), &HashMap::new(), now());
        assert_eq!(init(&v, "epic:acme/g#20").health.state, "needs_you", "a thread bound after the report");
        let mut retry = t;
        retry["status"] = json!("launching");
        let mut error = report.clone();
        error.kind = "error".into();
        let mut v = view(false, None);
        annotate(&mut v, &[retry], &[report, error], &HashMap::new(), now());
        assert_eq!(
            init(&v, "epic:acme/g#20").health.state,
            "advancing",
            "an earlier attempt's cards stay off a new launch"
        );
    }

    #[test]
    fn a_closed_member_with_a_ticket_counts_by_its_ticket_and_lists_the_rest_as_done() {
        let mut epic = node("acme/w#100");
        epic.sub_issues = vec!["acme/w#1".into(), "acme/w#2".into()];
        let child = |id: &str| {
            let mut n = node(id);
            n.parent = Some("acme/w#100".into());
            n.state = Some("closed");
            n
        };
        let mut v = view(true, Some(vec![epic, ticketed(child("acme/w#1"), "t1"), child("acme/w#2")]));
        annotate(
            &mut v,
            &[ticket("t1", Some("acme/w#1"), Some("acme/w#100"), "running", NOW)],
            &[],
            &HashMap::new(),
            now(),
        );
        let p = &init(&v, "epic:acme/w#100").progress;
        assert_eq!((p.done, &p.graph_done[..], p.running), (1, &["acme/w#2".to_string()][..], 1));
    }

    #[test]
    fn a_run_names_its_graph_members_by_their_canonical_repo() {
        let mut v = view(true, Some(vec![node("acme/new#2")]));
        v.runs.push(RunView {
            id: "run-4".into(),
            target: RunTarget::Lane { lane: "ops".into() },
            slots: 1,
            state: RunState::Active,
            started_at: NOW.into(),
            updated_at: NOW.into(),
            progress: RunProgress::default(),
            members: [(2, RUN_WAITING), (3, RUN_READY)]
                .into_iter()
                .map(|(number, status)| RunEntry {
                    issue: RunIssue {
                        id: format!("acme/old#{number}"),
                        repo: "acme/new".into(),
                        number,
                        label: format!("new#{number}"),
                        url: String::new(),
                        title: String::new(),
                        node: None,
                    },
                    status,
                    reason: None,
                    on: Vec::new(),
                    why: String::new(),
                })
                .collect(),
            nested: Vec::new(),
            held: Vec::new(),
            epic_node: None,
            map: None,
        });
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        let p = &init(&v, "run:run-4").progress;
        assert_eq!(
            (&p.graph_waiting[..], &p.graph_ready[..]),
            (&["acme/new#2".to_string()][..], &["acme/new#3".to_string()][..])
        );
    }

    #[test]
    fn an_epic_run_finds_its_epic_by_node_id_once_its_old_slug_is_reused() {
        let mut moved = node("acme/c#10");
        moved.node = Some("I_epic".into());
        moved.title = Some("Moved epic".into());
        let mut taken = node("acme/b#10");
        taken.title = Some("Unrelated".into());
        let mut v = view(true, Some(vec![moved, taken]));
        v.runs.push(RunView {
            id: "run-5".into(),
            target: RunTarget::Epic { epic: "acme/b#10".into() },
            slots: 1,
            state: RunState::Active,
            started_at: NOW.into(),
            updated_at: NOW.into(),
            progress: RunProgress::default(),
            members: Vec::new(),
            nested: Vec::new(),
            held: Vec::new(),
            epic_node: Some("I_epic".into()),
            map: None,
        });
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        let r = init(&v, "run:run-5");
        assert_eq!((r.name.as_str(), r.epic_id.as_deref()), ("Moved epic", Some("acme/c#10")));
    }

    #[test]
    fn an_epic_run_does_not_take_the_issue_another_node_holds_at_its_old_slug() {
        let mut taken = node("acme/b#10");
        taken.node = Some("I_other".into());
        taken.title = Some("Unrelated".into());
        let mut v = view(true, Some(vec![taken, node("acme/c#11")]));
        v.runs.push(RunView {
            id: "run-7".into(),
            target: RunTarget::Epic { epic: "acme/b#10".into() },
            slots: 1,
            state: RunState::Active,
            started_at: NOW.into(),
            updated_at: NOW.into(),
            progress: RunProgress::default(),
            members: vec![RunEntry {
                issue: RunIssue {
                    id: "acme/b#11".into(),
                    repo: "acme/c".into(),
                    number: 11,
                    label: "c#11".into(),
                    url: String::new(),
                    title: String::new(),
                    node: None,
                },
                status: RUN_WAITING,
                reason: None,
                on: Vec::new(),
                why: String::new(),
            }],
            nested: Vec::new(),
            held: Vec::new(),
            epic_node: Some("I_epic".into()),
            map: None,
        });
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        assert_ne!(init(&v, "run:run-7").name, "Unrelated");
        assert_ne!(reach_of(&v, "acme/b#10").initiative_id.as_deref(), Some("run:run-7"));
    }

    #[test]
    fn an_epic_run_ignores_its_node_id_on_another_issue_number() {
        let mut transferred = node("acme/c#30");
        transferred.node = Some("I_epic".into());
        let mut v = view(true, Some(vec![transferred, node("acme/b#10")]));
        v.runs.push(RunView {
            id: "run-6".into(),
            target: RunTarget::Epic { epic: "acme/b#10".into() },
            slots: 1,
            state: RunState::Active,
            started_at: NOW.into(),
            updated_at: NOW.into(),
            progress: RunProgress::default(),
            members: Vec::new(),
            nested: Vec::new(),
            held: Vec::new(),
            epic_node: Some("I_epic".into()),
            map: None,
        });
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        assert_eq!(init(&v, "run:run-6").epic_id.as_deref(), Some("acme/b#10"));
    }

    #[test]
    fn an_epic_leaves_out_a_child_whose_ticket_counts_in_a_lane_run() {
        let mut epic = node("acme/w#100");
        epic.sub_issues = vec!["acme/w#1".into(), "acme/w#2".into()];
        let mut a = ticketed(node("acme/w#1"), "t1");
        a.parent = Some("acme/w#100".into());
        let mut b = node("acme/w#2");
        b.parent = Some("acme/w#100".into());
        let mut v = view(true, Some(vec![epic, a, b]));
        v.runs.push(RunView {
            id: "run-3".into(),
            target: RunTarget::Lane { lane: "ops".into() },
            slots: 1,
            state: RunState::Active,
            started_at: NOW.into(),
            updated_at: NOW.into(),
            progress: RunProgress::default(),
            members: vec![RunEntry {
                issue: RunIssue {
                    id: "acme/w#1".into(),
                    repo: "acme/w".into(),
                    number: 1,
                    label: "w#1".into(),
                    url: String::new(),
                    title: String::new(),
                    node: None,
                },
                status: RUN_RUNNING,
                reason: None,
                on: Vec::new(),
                why: String::new(),
            }],
            nested: Vec::new(),
            held: Vec::new(),
            epic_node: None,
            map: None,
        });
        annotate(
            &mut v,
            &[ticket("t1", Some("acme/w#1"), Some("acme/w#100"), "running", NOW)],
            &[],
            &HashMap::new(),
            now(),
        );
        assert_eq!(init(&v, "run:run-3").progress.running, 1);
        let p = &init(&v, "epic:acme/w#100").progress;
        assert_eq!((p.running, &p.graph_waiting[..]), (0, &["acme/w#2".to_string()][..]), "{p:?}");
    }

    #[test]
    fn a_live_epic_watcher_counts_for_neither_liveness_nor_work() {
        let old = "2026-11-25T14:00:00Z";
        let mut watcher = ticket("t0", Some("acme/g#20"), None, "running", NOW);
        watcher["isEpicWatcher"] = json!(true);
        let tree = [watcher.clone(), ticket("t1", Some("acme/g#21"), Some("acme/g#20"), "idle", old)];
        let mut v = view(false, None);
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let epic = init(&v, "epic:acme/g#20");
        assert_eq!((epic.health.state, epic.health.stalled_mins), ("stalled", Some(240)));
        assert_eq!((epic.progress.running, epic.progress.idle), (0, 1));
        let mut v = view(false, None);
        annotate(&mut v, &tree, &[card("c1", "blocker", Some("t0"), None)], &HashMap::new(), now());
        assert_eq!(init(&v, "epic:acme/g#20").health.state, "blocked_on_operator", "a watcher's card still ranks");
        let mut v = view(false, None);
        annotate(&mut v, &[watcher], &[], &HashMap::new(), now());
        let alone = init(&v, AD_HOC);
        assert_eq!((alone.health.state, alone.progress.running), ("idle", 0));
    }

    #[test]
    fn graph_waiting_counts_only_open_members_without_a_ticket() {
        let mut epic = node("acme/w#100");
        epic.sub_issues = vec!["acme/w#1".into(), "acme/w#2".into(), "acme/w#3".into(), "acme/w#4".into()];
        let child = |id: &str| {
            let mut n = node(id);
            n.parent = Some("acme/w#100".into());
            n
        };
        let mut closed = ticketed(child("acme/w#1"), "t1");
        closed.state = Some("closed");
        let mut queued = child("acme/w#3");
        queued.flow_list = Some("queue");
        let mut done = child("acme/w#4");
        done.state = Some("closed");
        let mut v = view(true, Some(vec![epic, closed, child("acme/w#2"), queued, done]));
        let tree = [ticket("t1", Some("acme/w#1"), Some("acme/w#100"), "waiting", NOW)];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let p = &init(&v, "epic:acme/w#100").progress;
        assert_eq!(
            (p.done, p.total, p.ready, p.waiting, &p.graph_waiting[..], &p.graph_ready[..]),
            (1, Some(4), 1, 2, &["acme/w#2".to_string()][..], &["acme/w#3".to_string()][..]),
            "a closed issue with an open ticket counts by its ticket: {p:?}"
        );
    }

    fn run_issue(id: &str) -> RunIssue {
        let n = node(id);
        RunIssue {
            id: n.id,
            repo: n.repo,
            number: n.number,
            label: n.label,
            url: n.url,
            title: String::new(),
            node: None,
        }
    }

    fn run_on(id: &str, target: RunTarget, members: &[(&str, &'static str)]) -> RunView {
        RunView {
            id: id.into(),
            target,
            slots: 2,
            state: RunState::Active,
            started_at: NOW.into(),
            updated_at: NOW.into(),
            progress: RunProgress::default(),
            members: members
                .iter()
                .map(|(m, status)| RunEntry {
                    issue: run_issue(m),
                    status,
                    reason: None,
                    on: Vec::new(),
                    why: String::new(),
                })
                .collect(),
            nested: Vec::new(),
            held: Vec::new(),
            epic_node: None,
            map: None,
        }
    }

    fn sum(p: &InitiativeProgress) -> usize {
        p.done + p.running + p.blocked + p.failed + p.needs_you + p.idle + p.paused + p.waiting + p.ready + p.skipped
    }

    fn epic_of(root: &str, children: &[&str]) -> Vec<GraphNode> {
        let mut epic = node(root);
        epic.sub_issues = children.iter().map(|c| c.to_string()).collect();
        let mut out = vec![epic];
        out.extend(children.iter().map(|c| {
            let mut n = node(c);
            n.parent = Some(root.into());
            n
        }));
        out
    }

    #[test]
    fn an_epic_runs_progress_covers_every_ticket_and_descendant_it_groups() {
        let mut nodes = epic_of("acme/w#10", &["acme/w#11", "acme/w#12", "acme/w#13", "acme/w#14"]);
        nodes[4].state = Some("closed");
        let mut v = view(true, Some(nodes));
        v.runs.push(run_on("run-8", RunTarget::Epic { epic: "acme/w#10".into() }, &[("acme/w#11", RUN_RUNNING)]));
        let mut watcher = ticket("t10", Some("acme/w#10"), None, "idle", NOW);
        watcher["isEpicWatcher"] = json!(true);
        let tree = [
            watcher,
            ticket("t11", Some("acme/w#11"), Some("acme/w#10"), "running", NOW),
            ticket("t12", Some("acme/w#12"), Some("acme/w#10"), "running", NOW),
        ];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let run = init(&v, "run:run-8");
        let p = &run.progress;
        assert_eq!(run.slots.used, 2);
        assert_eq!((p.done, p.total, p.running, p.waiting), (1, Some(4), 2, 1), "{p:?}");
        assert_eq!(
            (&p.graph_waiting[..], &p.graph_done[..]),
            (&["acme/w#13".to_string()][..], &["acme/w#14".to_string()][..])
        );
        assert_eq!(Some(sum(p)), p.total);
    }

    #[test]
    fn a_live_ticket_on_an_epic_root_counts_in_its_progress_and_its_watcher_does_not() {
        let mut nodes = epic_of("acme/w#20", &["acme/w#21"]);
        nodes[1].state = Some("closed");
        let worker = ticket("t20", Some("acme/w#20"), None, "running", NOW);
        let mut v = view(true, Some(nodes.clone()));
        annotate(&mut v, std::slice::from_ref(&worker), &[], &HashMap::new(), now());
        let epic = init(&v, "epic:acme/w#20");
        let p = &epic.progress;
        assert_eq!((epic.health.state, epic.slots.used), ("advancing", 1));
        assert_eq!((p.done, p.total, p.running), (1, Some(2), 1), "{p:?}");
        let mut watcher = worker;
        watcher["isEpicWatcher"] = json!(true);
        let mut v = view(true, Some(nodes));
        annotate(&mut v, &[watcher], &[], &HashMap::new(), now());
        let p = &init(&v, "epic:acme/w#20").progress;
        assert_eq!((p.done, p.total, p.running), (1, Some(1), 0), "{p:?}");
    }

    #[test]
    fn an_epic_leaves_descendants_another_run_holds_to_that_run() {
        let mut nodes = epic_of("acme/w#30", &["acme/w#31", "acme/w#32", "acme/w#33"]);
        nodes[2].state = Some("closed");
        let mut v = view(true, Some(nodes));
        v.runs.push(run_on(
            "run-9",
            RunTarget::Lane { lane: "ops".into() },
            &[("acme/w#31", RUN_RUNNING), ("acme/w#32", RUN_DONE)],
        ));
        let old = "2026-11-25T12:00:00Z";
        let tree = [ticket("t31", Some("acme/w#31"), Some("acme/w#30"), "running", old)];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let run = &init(&v, "run:run-9").progress;
        assert_eq!((run.running, run.done, run.total), (1, 1, Some(2)), "{run:?}");
        let epic = init(&v, "epic:acme/w#30");
        let p = &epic.progress;
        assert_eq!((p.running, p.done, p.waiting, p.total), (0, 0, 1, Some(1)), "{p:?}");
        assert_eq!(&p.graph_waiting[..], &["acme/w#33".to_string()][..]);
        assert_ne!(epic.health.state, "stalled");
    }

    #[test]
    fn standalone_counts_its_open_unticketed_nodes() {
        let mut queued = node("acme/w#3");
        queued.flow_list = Some("queue");
        let mut closed = node("acme/w#4");
        closed.state = Some("closed");
        let mut v = view(true, Some(vec![ticketed(node("acme/w#1"), "t1"), node("acme/w#2"), queued, closed]));
        let tree = [ticket("t1", Some("acme/w#1"), None, "running", NOW)];
        annotate(&mut v, &tree, &[], &HashMap::new(), now());
        let p = &init(&v, AD_HOC).progress;
        assert_eq!((p.running, p.waiting, p.ready, p.done, p.total), (1, 1, 1, 0, None), "{p:?}");
        assert_eq!(
            (&p.graph_waiting[..], &p.graph_ready[..]),
            (&["acme/w#2".to_string()][..], &["acme/w#3".to_string()][..])
        );
    }

    #[test]
    fn an_epic_counts_an_open_issue_its_track_folds_in() {
        let mut nodes = epic_of("acme/w#40", &["acme/w#41"]);
        for n in &mut nodes {
            n.track = "ops".into();
            n.track_by = "label";
        }
        let mut loose = node("acme/w#42");
        loose.track = "ops".into();
        loose.track_by = "label";
        nodes.push(loose);
        let mut v = view(true, Some(nodes));
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        assert_eq!(reach_of(&v, "acme/w#42").initiative_id.as_deref(), Some("epic:acme/w#40"));
        let p = &init(&v, "epic:acme/w#40").progress;
        assert_eq!((p.waiting, p.total), (2, Some(2)), "{p:?}");
    }

    #[test]
    fn an_epic_runs_skipped_descendant_stays_skipped() {
        let mut nodes = epic_of("acme/w#50", &["acme/w#51", "acme/w#52"]);
        nodes[2].flow_list = Some("skipped");
        let mut v = view(true, Some(nodes));
        v.runs.push(run_on("run-10", RunTarget::Epic { epic: "acme/w#50".into() }, &[("acme/w#51", RUN_WAITING)]));
        annotate(&mut v, &[], &[], &HashMap::new(), now());
        let p = &init(&v, "run:run-10").progress;
        assert_eq!((p.waiting, p.skipped, p.total), (1, 1, Some(2)), "{p:?}");
        assert_eq!(&p.graph_skipped[..], &["acme/w#52".to_string()][..]);
    }
}
