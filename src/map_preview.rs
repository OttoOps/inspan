use std::collections::{BTreeMap, BTreeSet, HashSet};

use anyhow::{Result, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::board::{BOARD, Own, Tracker, jira_origin, parse_launch_issue};
use crate::flow::{Fresh, OPT_IN_RUNNING};
use crate::flow_git::{TargetPath, clean_exact_repo_path, normalize_repo_path, overlap_paths};
use crate::flow_run::{RUN_CONFLICT_WHY, RUN_READY, RUN_SKIPPED, RUN_START, RUN_WAITING, RunState, plan_active_runs};
use crate::jira::{JiraRef, Resolved, Verdict, browse_url, resolve};
use crate::jira_map::{Diagnostic, JiraMapGraph, MapChild, Problem, Reading};
use crate::store::{Link, Pending};
use crate::wf::Wf;

const DONE: &str = "done";

pub fn is_jira_map(raw: &str) -> bool {
    parse_launch_issue(raw.trim()).is_some_and(|i| i.tracker == Tracker::Jira)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename = "jiraMap")]
pub struct MapTarget {
    pub site: String,
    pub key: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MapEntry {
    pub site: String,
    pub key: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<String>,
    pub why: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MapPreview {
    pub target: MapTarget,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub membership: String,
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub read: Reading,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<Reading>,
    pub slots: usize,
    pub free: usize,
    pub start: Vec<MapEntry>,
    pub wait: Vec<MapEntry>,
    pub skipped: Vec<MapEntry>,
    pub problems: Vec<Diagnostic>,
}

pub(crate) struct MapPlan {
    pub start: Vec<MapEntry>,
    pub wait: Vec<MapEntry>,
    pub skipped: Vec<MapEntry>,
}

pub(crate) struct MapInputs<'a> {
    pub ticketed: &'a HashSet<JiraRef>,
    pub room: usize,
    pub serialize: bool,
}

fn id_of(c: &MapChild) -> JiraRef {
    JiraRef { site: c.site.clone(), key: c.key.clone() }
}

fn browse(id: &JiraRef) -> String {
    jira_origin(&id.site).map(|origin| browse_url(&origin, &id.key)).unwrap_or_default()
}

fn ticket_ref(id: &JiraRef) -> JiraRef {
    JiraRef { site: id.site.clone(), key: id.key.to_ascii_uppercase() }
}

pub fn membership(map: &JiraRef, children: &[MapChild]) -> String {
    let mut members: Vec<String> = children.iter().map(|c| format!("{}\n{}\n", c.site, c.key)).collect();
    members.sort();
    members.dedup();
    let mut hasher = Sha256::new();
    hasher.update(format!("{}\n{}\n", map.site, map.key).as_bytes());
    hasher.update(members.concat().as_bytes());
    let hex: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

fn priority_rank(c: &MapChild) -> u8 {
    match c.priority.as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("high") => 0,
        Some("medium") => 1,
        Some("low") => 2,
        _ => 3,
    }
}

fn whole(c: &MapChild) -> bool {
    c.read.verdict == Verdict::Complete && c.read.gaps.is_empty()
}

fn done(c: &MapChild) -> bool {
    whole(c) && c.status.as_ref().and_then(|s| s.category.as_deref()).is_some_and(|cat| cat.eq_ignore_ascii_case(DONE))
}

struct Index<'a> {
    graph: &'a JiraMapGraph,
    members: BTreeMap<JiraRef, &'a MapChild>,
    blockers: BTreeMap<JiraRef, Vec<JiraRef>>,
    outside: BTreeMap<JiraRef, Vec<JiraRef>>,
    cycles: BTreeMap<JiraRef, &'a Diagnostic>,
}

impl<'a> Index<'a> {
    fn new(graph: &'a JiraMapGraph) -> Self {
        let members = graph.children.iter().map(|c| (id_of(c), c)).collect();
        let mut blockers: BTreeMap<JiraRef, Vec<JiraRef>> = BTreeMap::new();
        for e in &graph.edges {
            blockers.entry(e.child.clone()).or_default().push(e.blocker.clone());
        }
        let mut outside: BTreeMap<JiraRef, Vec<JiraRef>> = BTreeMap::new();
        for x in &graph.external {
            let id = JiraRef { site: x.site.clone(), key: x.key.clone() };
            for b in &x.blocks {
                outside.entry(b.child.clone()).or_default().push(id.clone());
            }
        }
        let mut cycles = BTreeMap::new();
        for d in graph.diagnostics.iter().filter(|d| d.kind == Problem::Cycle) {
            for r in &d.refs {
                cycles.entry(r.clone()).or_insert(d);
            }
        }
        Index { graph, members, blockers, outside, cycles }
    }

    fn problem(&self, id: &JiraRef, kind: Problem) -> Option<&'a Diagnostic> {
        self.graph.diagnostics.iter().find(|d| d.kind == kind && d.issue.as_ref() == Some(id))
    }

    fn unread(&self, id: &JiraRef) -> bool {
        self.problem(id, Problem::Unreadable).is_some()
    }

    fn named(&self, id: &JiraRef) -> String {
        if self.graph.site.as_deref() == Some(id.site.as_str()) { id.key.clone() } else { browse(id) }
    }

    fn names<'r>(&self, refs: impl IntoIterator<Item = &'r JiraRef>) -> Vec<String> {
        refs.into_iter().map(|r| self.named(r)).collect()
    }

    fn map_for(&self, id: &JiraRef) -> String {
        match &self.graph.site {
            Some(site) if *site != id.site => browse(&JiraRef { site: site.clone(), key: self.graph.key.clone() }),
            _ => self.graph.key.clone(),
        }
    }

    fn is_map(&self, id: &JiraRef) -> bool {
        self.graph.site.as_deref() == Some(id.site.as_str()) && id.key == self.graph.key
    }

    fn held(&self, c: &MapChild, ticketed: &HashSet<JiraRef>) -> Option<MapEntry> {
        let id = id_of(c);
        let map = &self.map_for(&id);
        let skip = |reason, why: String| Some(entry(c, RUN_SKIPPED, Some(reason), Vec::new(), why));
        if ticketed.contains(&ticket_ref(&id)) {
            return skip("running", OPT_IN_RUNNING.to_string());
        }
        if let Some(d) = self.problem(&id, Problem::Unreadable) {
            return skip("unread", format!("{}; preview again once Jira answers for it in full", d.detail));
        }
        if !whole(c) {
            let how = match c.read.verdict {
                Verdict::Stale => "an older answer Jira could not refresh",
                _ => "not complete",
            };
            let why = format!(
                "Its read is {how}, so the preview can't trust its status or blockers; preview again once Jira answers"
            );
            return skip("unread", why);
        }
        if done(c) {
            return skip("closed", "Done in Jira".to_string());
        }
        if let Some(d) = self.problem(&id, Problem::ContradictoryParents) {
            return skip("parents", format!("{}; leave {map} as its only parent, then preview again", d.detail));
        }
        if let Some(d) = self.problem(&id, Problem::Ambiguous) {
            return skip("unresolved", format!("{}; name one Jira issue there, then preview again", d.detail));
        }
        if let Some(d) = self.cycles.get(&id) {
            return skip("cycle", format!("In a {}; drop one of its links, then preview again", d.detail));
        }
        let outside = self.outside.get(&id).map(Vec::as_slice).unwrap_or_default();
        if !outside.is_empty() {
            let (unread, away): (Vec<&JiraRef>, Vec<&JiraRef>) = outside.iter().partition(|b| self.unread(b));
            let mut parts = Vec::new();
            if !unread.is_empty() {
                parts.push(format!(
                    "{} could not be read, so the preview can't tell whether it is done or in {map}; \
                     preview again once Jira can read it",
                    self.names(unread.iter().copied()).join(", ")
                ));
            }
            if !away.is_empty() {
                parts.push(format!(
                    "{} is outside {map}, so its run never waits for it; bring it into {map} or drop the \
                     link, then preview again",
                    self.names(away.iter().copied()).join(", ")
                ));
            }
            let reason = if unread.is_empty() { "external" } else { "blockerUnread" };
            let why = format!("Held by its blockers: {}", parts.join("; "));
            return Some(entry(c, RUN_SKIPPED, Some(reason), self.names(outside), why));
        }
        let open: Vec<&JiraRef> = self
            .blockers
            .get(&id)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter(|b| !self.members.get(*b).is_some_and(|m| done(m)))
            .collect();
        if !open.is_empty() {
            let on = self.names(open.iter().copied());
            let why = format!("Waits on {}", on.join(", "));
            return Some(entry(c, RUN_WAITING, None, on, why));
        }
        None
    }

    fn excluded(&self) -> Vec<MapEntry> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for d in &self.graph.diagnostics {
            let Some(id) = d.issue.as_ref() else { continue };
            if self.members.contains_key(id) || self.is_map(id) || seen.contains(id) {
                continue;
            }
            let map = &self.map_for(id);
            let (reason, why) = match d.kind {
                Problem::Unconfirmed => (
                    "unconfirmed",
                    format!("{}; add \"Part of {map}\" to its description, then preview again", d.detail),
                ),
                Problem::ContradictoryParents => {
                    ("parents", format!("{}; leave {map} as its only parent, then preview again", d.detail))
                }
                Problem::Unreadable => (
                    "unread",
                    format!(
                        "{}, so the preview can't tell whether it belongs to {map}; preview again once Jira answers for it in full",
                        d.detail
                    ),
                ),
                _ => continue,
            };
            seen.insert(id.clone());
            out.push(MapEntry {
                site: id.site.clone(),
                key: id.key.clone(),
                url: browse(id),
                title: None,
                status: RUN_SKIPPED,
                reason: Some(reason),
                on: Vec::new(),
                why,
            });
        }
        out
    }
}

fn entry(c: &MapChild, status: &'static str, reason: Option<&'static str>, on: Vec<String>, why: String) -> MapEntry {
    MapEntry {
        site: c.site.clone(),
        key: c.key.clone(),
        url: c.url.clone(),
        title: c.summary.clone(),
        status,
        reason,
        on,
        why,
    }
}

fn touched(c: &MapChild) -> BTreeSet<TargetPath> {
    let path = |(p, dir): (String, bool)| if dir { TargetPath::Dir(p) } else { TargetPath::File(p) };
    let exact = |raw: &str| clean_exact_repo_path(raw.trim()).map(|p| (p, raw.trim().ends_with('/')));
    c.touches.iter().filter_map(|raw| normalize_repo_path(raw).or_else(|| exact(raw))).map(path).collect()
}

pub(crate) fn plan_map(graph: &JiraMapGraph, inputs: MapInputs<'_>) -> MapPlan {
    let MapInputs { ticketed, room, serialize } = inputs;
    let index = Index::new(graph);
    let (mut wait, mut skipped, mut ready) = (Vec::new(), Vec::new(), Vec::new());
    for c in &graph.children {
        match index.held(c, ticketed) {
            Some(e) if e.status == RUN_WAITING => wait.push(e),
            Some(e) => skipped.push(e),
            None => ready.push(c),
        }
    }
    ready.sort_by_key(|c| priority_rank(c));
    let mut start = Vec::new();
    let mut chosen: Vec<BTreeSet<TargetPath>> = if serialize {
        let busy = |c: &&MapChild| ticketed.contains(&ticket_ref(&id_of(c)));
        graph.children.iter().filter(busy).map(touched).collect()
    } else {
        Vec::new()
    };
    let mut queued = Vec::new();
    for c in ready {
        let paths = if serialize { touched(c) } else { BTreeSet::new() };
        if start.len() >= room {
            queued.push(entry(c, RUN_READY, None, Vec::new(), "Waits for a free run slot".to_string()));
        } else if chosen.iter().any(|p| !overlap_paths(p, &paths).is_empty()) {
            queued.push(entry(c, RUN_READY, None, Vec::new(), RUN_CONFLICT_WHY.to_string()));
        } else {
            chosen.push(paths);
            start.push(entry(c, RUN_START, None, Vec::new(), "Starts now".to_string()));
        }
    }
    queued.extend(wait);
    skipped.extend(index.excluded());
    MapPlan { start, wait: queued, skipped }
}

impl Wf {
    fn ticketed_jira(&self, open_links: &[Link], pending: &[Pending]) -> HashSet<JiraRef> {
        let trackers = self.config().trackers.clone();
        let on = |raw: &str| match resolve(raw, &trackers) {
            Ok(Resolved::Found(t)) => Some(ticket_ref(&t.id)),
            _ => None,
        };
        let named = open_links
            .iter()
            .filter(|l| l.parent == BOARD)
            .map(|l| (l.identity.issue.as_deref(), l.label.as_str()))
            .chain(
                pending.iter().filter(|p| p.parent == BOARD).map(|p| (p.identity.issue.as_deref(), p.label.as_str())),
            );
        named.filter_map(|(issue, label)| on(issue.unwrap_or(label))).collect()
    }

    pub(crate) async fn map_preview(&self, raw: &str, slots: Option<usize>) -> Result<MapPreview> {
        let cfg = self.run_config()?;
        let slots = slots.or(cfg.max_tickets).unwrap_or(1);
        if slots == 0 {
            bail!("a flow run needs at least 1 slot");
        }
        let active_cap = self.config().active_work_cap();
        if slots > active_cap {
            bail!("a flow run's slots ({slots}) must not exceed maxActiveWork ({active_cap})");
        }
        let graph = self.jira_map_graph(raw, None).await?;
        let Some(site) = graph.site.clone().filter(|_| graph.verdict != Verdict::Inaccessible) else {
            let why = graph.read.detail.as_deref().unwrap_or("Jira gave no answer");
            bail!("the Jira map {raw:?} could not be read: {why}");
        };
        let map = JiraRef { site, key: graph.key.clone() };
        let _pick = self.flow_lock.lock().await;
        let runs = self.flow_runs()?;
        let (open_links, pending) = self.store.open_links_and_pending()?;
        let counts = self.slot_counts_in(Own::default(), &self.run_watch()?, &open_links, &pending)?;
        let mut cap_free = Self::room_left(&self.config(), &counts);
        if runs.iter().any(|r| r.state == RunState::Active) {
            let (view, ..) = self.flow_view_at(Fresh::Cached).await?;
            let mut chosen = HashSet::new();
            cap_free =
                plan_active_runs(&runs, &view, cap_free, usize::MAX, view.conflicts.as_ref(), &mut chosen).cap_free;
        }
        let ticketed = self.ticketed_jira(&open_links, &pending);
        let room = slots.min(cap_free);
        let plan = plan_map(&graph, MapInputs { ticketed: &ticketed, room, serialize: cfg.serialize_file_conflicts });
        let url = graph.url.clone().unwrap_or_else(|| browse(&map));
        Ok(MapPreview {
            membership: membership(&map, &graph.children),
            target: MapTarget { site: map.site, key: map.key, url },
            summary: graph.summary.clone(),
            verdict: graph.verdict,
            detail: graph.detail.clone(),
            read: graph.read.clone(),
            search: graph.search.clone(),
            slots,
            free: room,
            start: plan.start,
            wait: plan.wait,
            skipped: plan.skipped,
            problems: graph.diagnostics,
        })
    }
}
