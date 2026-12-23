use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::Result;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::board::{BOARD, Own, Tracker, jira_origin, parse_launch_issue};
use crate::config::{Outcome, TrackersConfig};
use crate::flow::OPT_IN_RUNNING;
use crate::flow_git::{TargetPath, clean_exact_repo_path, normalize_repo_path, overlap_paths};
use crate::flow_run::{RUN_CONFLICT_WHY, RUN_READY, RUN_SKIPPED, RUN_STALLED, RUN_START, RUN_WAITING, STALLED_WHY};
use crate::jira::{Gap, JiraRef, Resolved, Verdict, browse_url, resolve};
use crate::jira_map::{Diagnostic, JiraMapGraph, MapChild, Problem, Reading};
use crate::map_run::MapMember;
use crate::store::{Link, Pending};
use crate::wf::Wf;

pub fn is_jira_map(raw: &str) -> bool {
    parse_launch_issue(raw.trim()).is_some_and(|i| i.tracker == Tracker::Jira)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename = "jiraMap")]
pub struct MapTarget {
    pub site: String,
    pub key: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MapEntry {
    pub site: String,
    pub key: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub title: Option<String>,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub reason: Option<&'static str>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<String>,
    pub why: String,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MapPreview {
    pub target: MapTarget,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub summary: Option<String>,
    pub children: usize,
    pub membership: String,
    pub membership_confirmed: bool,
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub detail: Option<String>,
    pub read: Reading,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub search: Option<Reading>,
    pub slots: usize,
    pub free: usize,
    pub start: Vec<MapEntry>,
    pub wait: Vec<MapEntry>,
    pub skipped: Vec<MapEntry>,
    pub problems: Vec<Diagnostic>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

pub(crate) struct MapPlan {
    pub start: Vec<MapEntry>,
    pub wait: Vec<MapEntry>,
    pub skipped: Vec<MapEntry>,
}

pub(crate) struct MapInputs<'a> {
    pub ticketed: &'a HashSet<JiraRef>,
    pub in_run: &'a HashSet<JiraRef>,
    pub members: Option<&'a [MapMember]>,
    pub unrouted: Option<&'a HashMap<JiraRef, String>>,
    pub room: usize,
    pub serialize: bool,
    pub trackers: &'a TrackersConfig,
}

fn id_of(c: &MapChild) -> JiraRef {
    JiraRef { site: c.site.clone(), key: c.key.clone() }
}

pub(crate) fn browse(id: &JiraRef) -> String {
    jira_origin(&id.site).map(|origin| browse_url(&origin, &id.key)).unwrap_or_default()
}

pub(crate) fn ticket_ref(id: &JiraRef) -> JiraRef {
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
    c.read.whole()
}

pub(crate) fn outcome(c: &MapChild, trackers: &TrackersConfig) -> Outcome {
    if !whole(c) {
        return Outcome::Open;
    }
    trackers.outcome(&c.site, &c.key, c.status.as_ref())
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

    fn held(&self, c: &MapChild, inputs: &MapInputs<'_>) -> Option<MapEntry> {
        let id = id_of(c);
        let map = &self.map_for(&id);
        let skip = |reason, why: String| Some(entry(c, RUN_SKIPPED, Some(reason), Vec::new(), why));
        let own = ticket_ref(&id);
        if inputs.ticketed.contains(&own) {
            return skip("running", OPT_IN_RUNNING.to_string());
        }
        if inputs.in_run.contains(&own) {
            return skip("inRun", "Already in another open run".to_string());
        }
        let member = match inputs.members {
            Some(members) => match members.iter().find(|m| m.id() == own) {
                Some(m) => Some(m),
                None => {
                    let why = format!(
                        "Not among the children {map}'s run approved, so the run leaves it out; preview {map} \
                         again and start it with that preview's membership to take it in"
                    );
                    return skip("unapproved", why);
                }
            },
            None => None,
        };
        if member.is_some_and(|m| m.intent.is_some()) {
            return skip("running", "Its launch is under way".to_string());
        }
        let held_by = c.read.detail.as_deref().filter(|_| inputs.trackers.bound(&c.site).is_some());
        let stale = held_by.filter(|_| c.read.verdict == Verdict::Stale);
        if let Some(d) = self.problem(&id, Problem::Unreadable).filter(|_| stale.is_none()) {
            return skip("unread", format!("{}; preview again once Jira answers for it in full", d.detail));
        }
        if !whole(c) {
            let how = match c.read.verdict {
                Verdict::Stale => "an older answer Jira could not refresh",
                _ => "not complete",
            };
            let how = match held_by {
                Some(why) => format!("{how} ({why})"),
                None => how.to_string(),
            };
            let why = format!(
                "Its read is {how}, so the preview can't trust its status or blockers; preview again once Jira answers"
            );
            return skip("unread", why);
        }
        match outcome(c, inputs.trackers) {
            Outcome::Delivered => return skip("closed", "Done in Jira".to_string()),
            Outcome::Dropped => {
                let status = c.status.as_ref().map_or("", |s| s.name.as_str());
                return skip("dropped", format!("Dropped in Jira ({status})"));
            }
            Outcome::Open => {}
        }
        if member.is_some_and(|m| m.dropped) {
            return skip("dropped", "Dropped from the run by hand".to_string());
        }
        if let Some(failed) = member.and_then(|m| m.failed.as_deref()) {
            return skip("launchFailed", format!("Its launch failed, so the run leaves it out: {failed}"));
        }
        if member.is_some_and(|m| m.launched) {
            return Some(entry(c, RUN_STALLED, None, Vec::new(), STALLED_WHY.to_string()));
        }
        if let Some(why) = inputs.unrouted.and_then(|u| u.get(&own)) {
            return skip("unrouted", why.clone());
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
        let (mut open, mut closing, mut dropped_jira, mut dropped_hand) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let member_dropped = |b: &JiraRef| {
            let own = ticket_ref(b);
            inputs.members.is_some_and(|ms| ms.iter().any(|m| m.id() == own && m.dropped))
        };
        for b in self.blockers.get(&id).map(Vec::as_slice).unwrap_or_default() {
            match self.members.get(b).map(|m| outcome(m, inputs.trackers)) {
                Some(Outcome::Delivered) if self.problem(b, Problem::ContradictoryParents).is_some() => open.push(b),
                Some(Outcome::Delivered) if !inputs.ticketed.contains(&ticket_ref(b)) => {}
                Some(Outcome::Delivered) => closing.push(b),
                Some(Outcome::Dropped) => dropped_jira.push(b),
                _ if member_dropped(b) => dropped_hand.push(b),
                _ => open.push(b),
            }
        }
        if !dropped_jira.is_empty() || !dropped_hand.is_empty() {
            let on = self.names(dropped_jira.iter().chain(&dropped_hand).copied());
            let why = match (dropped_jira.is_empty(), dropped_hand.is_empty()) {
                (false, true) => format!(
                    "Held by {}, dropped in Jira, so its run never starts it; drop the link to start it without that \
                     work, or move it to a dropped status too",
                    self.names(dropped_jira.iter().copied()).join(", ")
                ),
                (true, false) => format!(
                    "Held by {}, dropped from the run by hand (still open in Jira), so its run never starts it; retry \
                     the dropped blocker (wf.flow.retry), drop the link in Jira, or move this child to a dropped status",
                    self.names(dropped_hand.iter().copied()).join(", ")
                ),
                (false, false) => format!(
                    "Held by {} (dropped in Jira) and {} (dropped from the run by hand, still open in Jira), so its \
                     run never starts it; retry any hand-dropped blocker (wf.flow.retry), drop the links in Jira, or \
                     move this child to a dropped status",
                    self.names(dropped_jira.iter().copied()).join(", "),
                    self.names(dropped_hand.iter().copied()).join(", ")
                ),
                (true, true) => unreachable!(),
            };
            return Some(entry(c, RUN_SKIPPED, Some("blockerDropped"), on, why));
        }
        if open.is_empty() && closing.is_empty() {
            return None;
        }
        let waits: Vec<String> = open
            .iter()
            .map(|b| self.named(b))
            .chain(closing.iter().map(|b| format!("{} (done in Jira, its ticket still open)", self.named(b))))
            .collect();
        let on = self.names(open.iter().chain(&closing).copied());
        Some(entry(c, RUN_WAITING, None, on, format!("Waits on {}", waits.join(", "))))
    }

    fn hold(&self, c: &MapChild, blind: &[JiraRef], unsearched: bool, search_failure: Option<&str>) -> MapEntry {
        let map = &self.map_for(&id_of(c));
        let on = self.names(blind);
        let why = if on.is_empty() && unsearched {
            format!(
                "Waits for Jira to answer the search for issues that link to {map}: an issue only that search finds \
                 could block this child, so no child of {map} starts until it answers"
            )
        } else if on.is_empty() {
            format!(
                "Waits for a full read of {map}: it found more candidate children than it reads, and a link only an \
                 unread one shows could block this child, so no child of {map} starts until Jira answers in full"
            )
        } else {
            let (them, show) = if on.len() == 1 { ("it", "shows") } else { ("one of them", "show") };
            format!(
                "Waits until Jira reads {} in full: a link only {them} {show} could block this child, so no child of \
                 {map} starts before then",
                on.join(", ")
            )
        };
        let why = match search_failure {
            Some(failure) => format!("{why}; the backlink search was not complete: {failure}"),
            None => why,
        };
        entry(c, RUN_WAITING, None, on, why)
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
    let index = Index::new(graph);
    let blind = &graph.blind;
    let cut = Gap::truncated("candidates");
    let unsearched = graph.search.as_ref().is_some_and(|s| s.verdict == Verdict::Inaccessible);
    let hidden = !blind.is_empty()
        || unsearched
        || graph.gaps.contains(&cut)
        || graph.search.as_ref().is_some_and(|s| s.gaps.contains(&cut));
    let bound = graph.site.as_deref().is_some_and(|site| inputs.trackers.bound(site).is_some());
    let search_failure = graph.search.as_ref().filter(|s| bound && !s.whole()).and_then(|s| s.detail.as_deref());
    let (mut wait, mut skipped, mut ready) = (Vec::new(), Vec::new(), Vec::new());
    for c in &graph.children {
        match index.held(c, &inputs) {
            Some(e) if e.status == RUN_WAITING => wait.push(e),
            Some(e) => skipped.push(e),
            None if hidden => wait.push(index.hold(c, blind, unsearched, search_failure)),
            None => ready.push(c),
        }
    }
    let MapInputs { ticketed, members, room, serialize, .. } = inputs;
    ready.sort_by_key(|c| priority_rank(c));
    let mut start = Vec::new();
    let mut chosen: Vec<BTreeSet<TargetPath>> = if serialize {
        let busy = |c: &&MapChild| {
            let id = ticket_ref(&id_of(c));
            ticketed.contains(&id) || members.is_some_and(|ms| ms.iter().any(|m| m.id() == id && m.intent.is_some()))
        };
        graph.children.iter().filter(busy).map(touched).collect()
    } else {
        Vec::new()
    };
    let mut queued = Vec::new();
    for c in ready {
        let paths = if serialize { touched(c) } else { BTreeSet::new() };
        if chosen.iter().any(|p| !overlap_paths(p, &paths).is_empty()) {
            queued.push(entry(c, RUN_READY, None, Vec::new(), RUN_CONFLICT_WHY.to_string()));
        } else if start.len() >= room {
            queued.push(entry(c, RUN_READY, None, Vec::new(), "Waits for a free run slot".to_string()));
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
    pub(crate) fn jira_ticket(&self, raw: &str) -> Option<JiraRef> {
        match resolve(raw, &self.config().trackers) {
            Ok(Resolved::Found(t)) => Some(ticket_ref(&t.id)),
            _ => None,
        }
    }

    pub(crate) fn ticketed_jira(&self, open_links: &[Link], pending: &[Pending]) -> HashSet<JiraRef> {
        let named = open_links
            .iter()
            .filter(|l| l.parent == BOARD)
            .map(|l| (l.identity.issue.as_deref(), l.label.as_str()))
            .chain(
                pending.iter().filter(|p| p.parent == BOARD).map(|p| (p.identity.issue.as_deref(), p.label.as_str())),
            );
        named.filter_map(|(issue, label)| self.jira_ticket(issue.unwrap_or(label))).collect()
    }

    pub(crate) async fn map_preview(
        &self,
        raw: &str,
        slots: Option<usize>,
        project: Option<&str>,
        exact_project_id: bool,
    ) -> Result<MapPreview> {
        let cfg = self.run_config()?;
        let slots = self.run_slots(&cfg, slots)?;
        let (selected_project, projects) = match (project, exact_project_id) {
            (Some(id), true) => {
                let (id, projects) = self.resolve_map_project_id(id).await?;
                (Some(id), projects)
            }
            (p, false) => match self.resolve_map_project(p).await? {
                Some((id, projects)) => (Some(id), projects),
                None => (None, self.projects().await.unwrap_or_default()),
            },
            (None, true) => (None, self.projects().await.unwrap_or_default()),
        };
        let (mut graph, map) = self.read_map(raw).await?;
        let approved = self.approved_jira(&map)?;
        self.recheck_missing(&mut graph, &map, &approved, None, None).await;
        let _pick = self.flow_lock.lock().await;
        self.hold_open_run(&mut graph, &map)?;
        let runs = self.flow_runs()?;
        let own = runs.iter().find(|r| r.holds() && r.map().as_ref() == Some(&map));
        if let (Some(run), Some(req_proj)) = (own, selected_project.as_deref())
            && let Some(own_proj) = run.project.as_deref()
            && own_proj != req_proj
        {
            anyhow::bail!(
                "flow run {} for {} is already pinned to T3 project {own_proj:?}, not {req_proj:?}",
                run.id(),
                map.key
            );
        }
        let effective_project = own.and_then(|r| r.project.as_deref()).or(selected_project.as_deref());
        let unrouted = self.map_unrouted_in(&graph, &map, effective_project, &projects);
        let slots = own.map_or(slots, |r| r.slots);
        let (open_links, pending) = self.store.open_links_and_pending()?;
        let cap_free = self.map_cap_free(&map, &runs, &open_links, &pending, Own::default()).await?;
        let snapshot = Snapshot { runs: &runs, open_links: &open_links, pending: &pending, unrouted: Some(&unrouted) };
        let (plan, free) = self.plan_map_in(&graph, own, slots, cap_free, &snapshot, cfg.serialize_file_conflicts);
        Ok(map_preview_of(graph, map, slots, free, plan))
    }
}

pub(crate) struct Snapshot<'a> {
    pub runs: &'a [crate::flow_run::FlowRun],
    pub open_links: &'a [Link],
    pub pending: &'a [Pending],
    pub unrouted: Option<&'a HashMap<JiraRef, String>>,
}

pub(crate) fn map_read_in_full(graph: &JiraMapGraph) -> bool {
    graph.read.whole()
        && graph.search.as_ref().is_some_and(Reading::whole)
        && graph.gaps.is_empty()
        && graph.unsure.is_empty()
}

fn verdict_word(v: Verdict) -> &'static str {
    match v {
        Verdict::Complete => "complete",
        Verdict::Partial => "partial",
        Verdict::Stale => "stale",
        Verdict::Inaccessible => "inaccessible",
    }
}

fn reading_gaps(r: &Reading) -> String {
    r.gaps.iter().map(|g| format!("{} {}", g.field, g.why.word())).collect::<Vec<_>>().join(", ")
}

pub(crate) fn map_missing(graph: &JiraMapGraph, map: &JiraRef, skipped: &[MapEntry]) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut push = |line: String| {
        let trimmed = line.trim().trim_end_matches('.');
        if trimmed.is_empty() {
            return;
        }
        let s = format!("{trimmed}.");
        if !lines.contains(&s) {
            lines.push(s);
        }
    };
    if !graph.read.whole() {
        let why =
            graph.read.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()).map(String::from).unwrap_or_else(
                || {
                    let gaps = reading_gaps(&graph.read);
                    if gaps.is_empty() {
                        format!("read was {}", verdict_word(graph.read.verdict))
                    } else {
                        format!("Jira left {gaps}")
                    }
                },
            );
        push(format!("{} was not read in full: {why}", map.key));
    }
    if !graph.search.as_ref().is_some_and(Reading::whole) {
        let why = graph
            .search
            .as_ref()
            .and_then(|s| s.detail.as_deref())
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(String::from)
            .unwrap_or_else(|| match &graph.search {
                Some(s) => {
                    let gaps = reading_gaps(s);
                    if gaps.is_empty() {
                        format!("search was {}", verdict_word(s.verdict))
                    } else {
                        format!("Jira left {gaps}")
                    }
                }
                None => "backlink search did not run".to_string(),
            });
        push(format!("Backlink search was not complete: {why}"));
    }
    if !graph.gaps.is_empty() {
        let gaps = graph.gaps.iter().map(|g| format!("{} {}", g.field, g.why.word())).collect::<Vec<_>>().join(", ");
        push(format!("{} was read with gaps: {gaps}", map.key));
    }
    if let Some(detail) = graph.detail.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        push(detail.to_string());
    }
    let mut named: HashSet<String> = HashSet::new();
    for d in graph.diagnostics.iter().filter(|d| d.kind == Problem::Unreadable) {
        push(d.detail.clone());
        if let Some(issue) = &d.issue {
            named.insert(issue.key.to_ascii_uppercase());
        }
    }
    for u in &graph.unsure {
        if named.insert(u.key.to_ascii_uppercase()) {
            push(format!(
                "{} had an incomplete or stale Jira read, so its membership in {} could not be confirmed",
                u.key, map.key
            ));
        }
    }
    for e in skipped.iter().filter(|e| e.reason == Some("unread")) {
        if named.insert(e.key.to_ascii_uppercase()) {
            push(format!("{}: {}", e.key, e.why));
        }
    }
    drop(push);
    if lines.is_empty() && (graph.verdict != Verdict::Complete || !map_read_in_full(graph)) {
        lines.push(format!(
            "Jira returned a {} answer for {}, so some children or fields may be missing.",
            verdict_word(graph.verdict),
            map.key
        ));
    }
    lines
}

pub(crate) fn map_preview_of(
    graph: JiraMapGraph,
    map: JiraRef,
    slots: usize,
    free: usize,
    plan: MapPlan,
) -> MapPreview {
    let url = graph.url.clone().unwrap_or_else(|| browse(&map));
    let children = graph.children.len();
    let membership_confirmed = map_read_in_full(&graph);
    let missing = if graph.verdict == Verdict::Complete && membership_confirmed {
        Vec::new()
    } else {
        map_missing(&graph, &map, &plan.skipped)
    };
    MapPreview {
        children,
        membership: membership(&map, &graph.children),
        membership_confirmed,
        target: MapTarget { site: map.site, key: map.key, url },
        summary: graph.summary.clone(),
        verdict: graph.verdict,
        detail: graph.detail.clone(),
        read: graph.read.clone(),
        search: graph.search.clone(),
        slots,
        free,
        start: plan.start,
        wait: plan.wait,
        skipped: plan.skipped,
        problems: graph.diagnostics,
        missing,
    }
}
