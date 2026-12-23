use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::flow_run::{FlowRun, RunState};
use crate::jira::{JiraRef, Verdict};
use crate::jira_connector::Asker;
use crate::jira_map::{JiraMapGraph, MapChild};
use crate::map_preview::{browse, map_read_in_full, ticket_ref};
use crate::map_run::{MapMember, launching};
use crate::store::JiraKind;
use crate::wf::Wf;

const REFRESH_GAP: Duration = Duration::from_secs(60);
const READ_LIMIT: Duration = Duration::from_secs(10 * 60);
const MAX_AGE: Duration = Duration::from_secs(30 * 60);
const MAPS_AT_ONCE: usize = 4;

fn took_too_long(map: &JiraRef) -> String {
    format!("the Jira map {:?} took over {READ_LIMIT:?} to read", browse(map))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedRefresh {
    control_epoch: u64,
    #[serde(default)]
    generation: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    graph: Option<PersistedGraph>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    closed: Option<PersistedClosed>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    held: Vec<Hold>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hold {
    issue: JiraRef,
    at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedGraph {
    graph: JiraMapGraph,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unsure: Vec<JiraRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blind: Option<Vec<JiraRef>>,
    started_at: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    open: Vec<JiraRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    covered: Option<Vec<JiraRef>>,
    #[serde(default)]
    ticket_epoch: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approvals: Option<u32>,
    #[serde(default)]
    cloud_checked: bool,
}

impl PersistedGraph {
    fn trusted(&self) -> bool {
        self.cloud_checked
    }

    fn from_refreshed(r: &Refreshed) -> Self {
        let mut graph = r.graph.clone();
        let unsure = std::mem::take(&mut graph.unsure);
        let blind = Some(std::mem::take(&mut graph.blind));
        PersistedGraph {
            graph,
            unsure,
            blind,
            started_at: r.started_at,
            open: sorted_refs(&r.open),
            covered: r.covered.as_ref().map(sorted_refs),
            ticket_epoch: r.ticket_epoch,
            approvals: r.approvals,
            cloud_checked: true,
        }
    }

    fn into_graph(self) -> JiraMapGraph {
        let mut graph = self.graph;
        graph.blind = self.blind.unwrap_or_else(|| {
            let links = |c: &&MapChild| c.read.gaps.iter().any(|g| g.field == "links" || g.field == "response");
            let cut = graph.children.iter().filter(links).map(|c| JiraRef { site: c.site.clone(), key: c.key.clone() });
            self.unsure.iter().cloned().chain(cut).collect()
        });
        graph.unsure = self.unsure;
        graph
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedClosed {
    at: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    covered: Vec<JiraRef>,
    #[serde(default)]
    ticket_epoch: u64,
}

pub(crate) fn hold_on(held: &mut Vec<JiraRef>, issues: &[JiraRef]) {
    for issue in issues {
        if !held.iter().any(|h| ticket_ref(h) == ticket_ref(issue)) {
            held.push(issue.clone());
        }
    }
}

fn hold_at(held: &mut Vec<Hold>, issue: &JiraRef, at: u64) {
    match held.iter_mut().find(|h| ticket_ref(&h.issue) == ticket_ref(issue)) {
        Some(h) => h.at = h.at.max(at),
        None => held.push(Hold { issue: issue.clone(), at }),
    }
}

fn merge_holds(held: &mut Vec<Hold>, more: &[Hold]) {
    for h in more {
        hold_at(held, &h.issue, h.at);
    }
}

fn lift_holds(held: &mut Vec<Hold>, read_in_full: &[JiraRef], generation: u64) {
    held.retain(|h| h.at >= generation || !read_in_full.iter().any(|r| ticket_ref(r) == ticket_ref(&h.issue)));
}

fn drop_lifted(held: &mut Vec<Hold>, saved: &PersistedRefresh) {
    held.retain(|h| {
        h.at >= saved.generation || saved.held.iter().any(|s| ticket_ref(&s.issue) == ticket_ref(&h.issue))
    });
}

fn held_issues(held: &[Hold]) -> Vec<JiraRef> {
    held.iter().map(|h| h.issue.clone()).collect()
}

fn hold_saved_graph(saved: &mut PersistedRefresh) {
    if saved.held.is_empty() {
        return;
    }
    let Some(graph) = saved.graph.as_mut() else { return };
    let mut blind = graph.clone().into_graph().blind;
    hold_on(&mut blind, &held_issues(&saved.held));
    graph.blind = Some(blind);
}

fn sorted_refs(set: &HashSet<JiraRef>) -> Vec<JiraRef> {
    let mut out: Vec<JiraRef> = set.iter().cloned().collect();
    out.sort();
    out
}

struct Refreshed {
    graph: JiraMapGraph,
    started: Instant,
    started_at: i64,
    control_epoch: u64,
    ticket_epoch: u64,
    approvals: Option<u32>,
    generation: u64,
    open: HashSet<JiraRef>,
    covered: Option<HashSet<JiraRef>>,
}

struct ClosedCoverage {
    at: Instant,
    at_secs: i64,
    control_epoch: u64,
    ticket_epoch: u64,
    covered: HashSet<JiraRef>,
}

pub(crate) struct MapRead {
    pub(crate) seq: i64,
    pub(crate) graph: JiraMapGraph,
    pub(crate) control_epoch: u64,
    pub(crate) ticket_epoch: u64,
    pub(crate) approvals: Option<u32>,
    pub(crate) generation: u64,
    open: HashSet<JiraRef>,
    covered: Option<HashSet<JiraRef>>,
}

impl MapRead {
    pub(crate) fn last(&self, run: &FlowRun) -> bool {
        if self.control_epoch != run.control_epoch
            || self.ticket_epoch != run.ticket_epoch
            || self.approvals != Some(run.approvals)
        {
            return false;
        }
        let Some(covered) = &self.covered else { return false };
        let children: HashSet<JiraRef> = self.graph.children.iter().map(|c| MapMember::of(c).id()).collect();
        run.jira
            .iter()
            .filter(|m| children.contains(&m.id()))
            .all(|m| m.intent.is_none() && !self.open.contains(&m.id()) && covered.contains(&m.id()))
    }

    pub(crate) fn fresh_for_stall(&self, run: &FlowRun, id: &JiraRef) -> bool {
        self.control_epoch == run.control_epoch
            && self.ticket_epoch == run.ticket_epoch
            && self.approvals == Some(run.approvals)
            && !self.open.contains(id)
    }
}

#[derive(Default)]
struct State {
    graphs: HashMap<i64, Refreshed>,
    busy: HashMap<i64, Vec<u64>>,
    finished: HashMap<i64, Instant>,
    floor: HashMap<i64, Instant>,
    epoch: u64,
    reset: HashMap<i64, u64>,
    seen_control: HashMap<i64, u64>,
    generation: HashMap<i64, u64>,
    closed: HashMap<i64, ClosedCoverage>,
    showing: HashSet<i64>,
    shown: HashMap<i64, Instant>,
    held: HashMap<i64, Vec<Hold>>,
}

impl State {
    fn superseded(&self, seq: i64, epoch: u64) -> bool {
        self.reset.get(&seq).is_some_and(|at| *at > epoch)
    }

    fn stop(&mut self, seq: i64) {
        self.epoch += 1;
        self.reset.insert(seq, self.epoch);
    }

    fn reset_run(&mut self, seq: i64, control_epoch: Option<u64>) {
        self.graphs.remove(&seq);
        self.closed.remove(&seq);
        self.finished.remove(&seq);
        self.floor.remove(&seq);
        self.generation.remove(&seq);
        self.held.remove(&seq);
        self.stop(seq);
        if let Some(control) = control_epoch {
            self.seen_control.insert(seq, control);
        } else {
            self.seen_control.remove(&seq);
        }
    }

    fn sync_control(&mut self, seq: i64, control_epoch: u64) -> bool {
        match self.seen_control.get(&seq).copied() {
            Some(prev) if prev != control_epoch => {
                self.reset_run(seq, Some(control_epoch));
                true
            }
            None => {
                self.seen_control.insert(seq, control_epoch);
                false
            }
            Some(_) => false,
        }
    }

    fn persisted(&self, seq: i64, control_epoch: u64) -> PersistedRefresh {
        let graph =
            self.graphs.get(&seq).filter(|g| g.control_epoch == control_epoch).map(PersistedGraph::from_refreshed);
        let closed = self.closed.get(&seq).filter(|c| c.control_epoch == control_epoch).map(|c| PersistedClosed {
            at: c.at_secs,
            covered: sorted_refs(&c.covered),
            ticket_epoch: c.ticket_epoch,
        });
        let generation = self.generation.get(&seq).copied().unwrap_or(0);
        let held = self.held.get(&seq).cloned().unwrap_or_default();
        PersistedRefresh { control_epoch, generation, graph, closed, held }
    }
}

pub(crate) struct MapRefresh {
    state: Mutex<State>,
    permits: tokio::sync::Semaphore,
}

impl Default for MapRefresh {
    fn default() -> Self {
        MapRefresh { state: Mutex::default(), permits: tokio::sync::Semaphore::new(MAPS_AT_ONCE) }
    }
}

struct Due {
    seq: i64,
    map: JiraRef,
    members: Vec<JiraRef>,
    epoch: u64,
    control_epoch: u64,
    plan: bool,
}

struct Showing<'a> {
    refresh: &'a MapRefresh,
    seq: i64,
}

impl Drop for Showing<'_> {
    fn drop(&mut self) {
        let mut st = self.refresh.state.lock().unwrap();
        st.showing.remove(&self.seq);
        st.shown.insert(self.seq, Instant::now());
    }
}

struct Busy<'a> {
    refresh: &'a MapRefresh,
    seq: i64,
    epoch: u64,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        let mut st = self.refresh.state.lock().unwrap();
        let idle = st.busy.get_mut(&self.seq).is_some_and(|reads| {
            if let Some(at) = reads.iter().position(|e| *e == self.epoch) {
                reads.swap_remove(at);
            }
            reads.is_empty()
        });
        if idle {
            st.busy.remove(&self.seq);
        }
        if !st.superseded(self.seq, self.epoch) {
            st.finished.insert(self.seq, Instant::now());
        }
    }
}

fn plan_view(g: &JiraMapGraph) -> impl PartialEq + '_ {
    let children: Vec<_> = g
        .children
        .iter()
        .map(|c| {
            let read = (c.read.verdict, &c.read.gaps);
            (&c.site, &c.key, &c.summary, &c.status, read, &c.found, &c.confirmed, &c.priority, &c.touches)
        })
        .collect();
    let problems: Vec<_> = g.diagnostics.iter().map(|d| (d.kind, &d.issue, &d.refs)).collect();
    let reads = (g.verdict, g.read.verdict, g.search.as_ref().map(|s| (s.verdict, &s.gaps)), &g.gaps);
    (reads, &g.url, children, &g.edges, &g.external, problems, &g.unsure, &g.blind)
}

pub(crate) fn root_stale(g: &JiraMapGraph) -> bool {
    g.read.verdict == Verdict::Stale
}

fn fresh_secs(now_secs: i64, started_at: i64) -> bool {
    let age = now_secs - started_at;
    (0..=MAX_AGE.as_secs() as i64).contains(&age)
}

impl MapRefresh {
    pub(crate) fn epoch(&self) -> u64 {
        self.state.lock().unwrap().epoch
    }

    fn hydrate(&self, runs: &[FlowRun], rows: &[(i64, String)], now_secs: i64) {
        let persisted: HashMap<i64, PersistedRefresh> =
            rows.iter().filter_map(|(seq, raw)| serde_json::from_str(raw).ok().map(|p| (*seq, p))).collect();
        let mut st = self.state.lock().unwrap();
        let now = Instant::now();
        for run in runs.iter().filter(|r| r.state == RunState::Active && r.map().is_some()) {
            st.sync_control(run.seq, run.control_epoch);
            let Some(saved) = persisted.get(&run.seq) else { continue };
            if saved.control_epoch != run.control_epoch {
                continue;
            }
            let seen_gen = st.generation.get(&run.seq).copied().unwrap_or(0);
            if let Some(c) = &saved.closed {
                let replace = st.closed.get(&run.seq).is_none_or(|cur| {
                    cur.control_epoch != run.control_epoch || cur.ticket_epoch != c.ticket_epoch || c.at > cur.at_secs
                });
                if replace && c.ticket_epoch == run.ticket_epoch {
                    st.closed.insert(
                        run.seq,
                        ClosedCoverage {
                            at: now,
                            at_secs: c.at,
                            control_epoch: run.control_epoch,
                            ticket_epoch: c.ticket_epoch,
                            covered: c.covered.iter().cloned().collect(),
                        },
                    );
                }
            }
            let cur_gen = st.generation.get(&run.seq).copied().unwrap_or(0);
            let newer = saved.generation > cur_gen
                || (saved.generation == 0
                    && cur_gen == 0
                    && saved.graph.as_ref().is_some_and(|g| {
                        st.graphs
                            .get(&run.seq)
                            .is_none_or(|cur| cur.control_epoch != run.control_epoch || g.started_at > cur.started_at)
                    }));
            if newer {
                if saved.generation > cur_gen {
                    st.generation.insert(run.seq, saved.generation);
                }
                match &saved.graph {
                    Some(g) if fresh_secs(now_secs, g.started_at) && !root_stale(&g.graph) && g.trusted() => {
                        st.floor.remove(&run.seq);
                        st.graphs.insert(
                            run.seq,
                            Refreshed {
                                graph: g.clone().into_graph(),
                                started: now,
                                started_at: g.started_at,
                                control_epoch: run.control_epoch,
                                ticket_epoch: g.ticket_epoch,
                                approvals: g.approvals,
                                generation: saved.generation,
                                open: g.open.iter().cloned().collect(),
                                covered: g.covered.as_ref().map(|v| v.iter().cloned().collect()),
                            },
                        );
                    }
                    Some(_) => {
                        st.graphs.remove(&run.seq);
                    }
                    None if saved.generation > cur_gen => {
                        st.graphs.remove(&run.seq);
                    }
                    None => {}
                }
            }
            let mut held = st.held.remove(&run.seq).unwrap_or_default();
            if saved.generation > seen_gen {
                drop_lifted(&mut held, saved);
                merge_holds(&mut held, &saved.held);
            } else {
                merge_holds(&mut held, &saved.held.iter().filter(|h| h.at > seen_gen).cloned().collect::<Vec<_>>());
            }
            if let Some(kept) = st.graphs.get_mut(&run.seq).filter(|r| r.control_epoch == run.control_epoch) {
                hold_on(&mut kept.graph.blind, &held_issues(&held));
            }
            if !held.is_empty() {
                st.held.insert(run.seq, held);
            }
        }
    }

    fn reject_stale_control(&self, seq: i64, control_epoch: Option<u64>) {
        let mut st = self.state.lock().unwrap();
        st.reset_run(seq, control_epoch);
    }

    #[allow(clippy::too_many_arguments)]
    fn keep_memory(
        &self,
        seq: i64,
        epoch: u64,
        control_epoch: u64,
        ticket_epoch: u64,
        approvals: Option<u32>,
        generation: u64,
        started: Instant,
        started_at: i64,
        read: Option<(JiraMapGraph, HashSet<JiraRef>)>,
        cleared: &[JiraRef],
    ) -> Option<(bool, PersistedRefresh)> {
        let mut st = self.state.lock().unwrap();
        if st.sync_control(seq, control_epoch) {
            return None;
        }
        if generation == 0 {
            return None;
        }
        let prev_gen = st.generation.get(&seq).copied().unwrap_or(0);
        let older_gen = prev_gen > 0 && prev_gen > generation;
        let older_unversioned = prev_gen == 0 && st.graphs.get(&seq).is_some_and(|old| old.started > started);
        let older_floor = prev_gen == 0 && st.floor.get(&seq).is_some_and(|at| *at > started);
        if st.superseded(seq, epoch) || older_gen || older_unversioned || older_floor {
            return None;
        }
        st.generation.insert(seq, generation);
        let Some((mut graph, mut open)) = read.filter(|(g, _)| !root_stale(g)) else {
            st.graphs.remove(&seq);
            st.floor.insert(seq, started);
            return Some((false, st.persisted(seq, control_epoch)));
        };
        if let Some(held) = st.held.get_mut(&seq) {
            lift_holds(held, cleared, generation);
            if held.is_empty() {
                st.held.remove(&seq);
            }
        }
        if let Some(held) = st.held.get(&seq) {
            hold_on(&mut graph.blind, &held_issues(held));
        }
        let children: HashSet<JiraRef> = graph.children.iter().map(|c| MapMember::of(c).id()).collect();
        open.retain(|r| children.contains(r));
        if st.closed.get(&seq).is_some_and(|c| {
            c.control_epoch != control_epoch
                || c.ticket_epoch != ticket_epoch
                || open.iter().any(|r| c.covered.contains(r))
        }) {
            st.closed.remove(&seq);
        } else if map_read_in_full(&graph)
            && let Some(c) = st.closed.get_mut(&seq)
        {
            c.covered.retain(|m| children.contains(m));
        }
        let covered = st
            .closed
            .get(&seq)
            .filter(|c| c.control_epoch == control_epoch && c.ticket_epoch == ticket_epoch && c.at <= started)
            .map(|c| c.covered.clone());
        let changed = st.graphs.get(&seq).is_none_or(|old| {
            old.control_epoch != control_epoch
                || old.ticket_epoch != ticket_epoch
                || old.approvals != approvals
                || old.open != open
                || old.covered != covered
                || plan_view(&old.graph) != plan_view(&graph)
        });
        st.graphs.insert(
            seq,
            Refreshed { graph, started, started_at, control_epoch, ticket_epoch, approvals, generation, open, covered },
        );
        Some((changed, st.persisted(seq, control_epoch)))
    }

    fn closing(
        &self,
        seq: i64,
        epoch: u64,
        control_epoch: u64,
        ticket_epoch: u64,
        members: &[JiraRef],
        open: &HashSet<JiraRef>,
    ) -> (bool, bool) {
        let mut st = self.state.lock().unwrap();
        if st.superseded(seq, epoch) || st.seen_control.get(&seq).is_some_and(|c| *c != control_epoch) {
            return (false, false);
        }
        if members.iter().any(|m| open.contains(m)) {
            let cleared = st.closed.remove(&seq).is_some();
            return (false, cleared);
        }
        let need = st.closed.get(&seq).is_none_or(|c| {
            c.control_epoch != control_epoch
                || c.ticket_epoch != ticket_epoch
                || members.iter().any(|m| !c.covered.contains(m))
        });
        (need, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn closed(
        &self,
        seq: i64,
        epoch: u64,
        control_epoch: u64,
        ticket_epoch: u64,
        at: Instant,
        at_secs: i64,
        members: &[JiraRef],
    ) -> Option<PersistedRefresh> {
        let mut st = self.state.lock().unwrap();
        if st.superseded(seq, epoch) || st.seen_control.get(&seq).is_some_and(|c| *c != control_epoch) {
            return None;
        }
        st.closed.insert(
            seq,
            ClosedCoverage { at, at_secs, control_epoch, ticket_epoch, covered: members.iter().cloned().collect() },
        );
        Some(st.persisted(seq, control_epoch))
    }

    fn superseded(&self, seq: i64, epoch: u64) -> bool {
        self.state.lock().unwrap().superseded(seq, epoch)
    }

    fn hold(&self, seq: i64, control_epoch: u64, hidden: &JiraRef, at: u64) -> bool {
        let mut guard = self.state.lock().unwrap();
        let st = &mut *guard;
        if st.seen_control.get(&seq).is_some_and(|c| *c != control_epoch) {
            return false;
        }
        hold_at(st.held.entry(seq).or_default(), hidden, at);
        if let Some(kept) = st.graphs.get_mut(&seq).filter(|r| r.control_epoch == control_epoch) {
            hold_on(&mut kept.graph.blind, std::slice::from_ref(hidden));
        }
        true
    }

    fn held(&self, seq: i64) -> Vec<JiraRef> {
        held_issues(&self.holds(seq))
    }

    fn holds(&self, seq: i64) -> Vec<Hold> {
        self.state.lock().unwrap().held.get(&seq).cloned().unwrap_or_default()
    }

    pub(crate) fn forget(&self, seq: i64) {
        let mut st = self.state.lock().unwrap();
        st.reset_run(seq, None);
    }

    fn reads(&self, runs: &[FlowRun], now_secs: i64) -> Vec<MapRead> {
        let mut st = self.state.lock().unwrap();
        let now = Instant::now();
        let active: HashMap<i64, u64> = runs
            .iter()
            .filter(|r| r.state == RunState::Active && r.map().is_some())
            .map(|r| (r.seq, r.control_epoch))
            .collect();
        let moved: Vec<(i64, u64)> = active
            .iter()
            .filter(|(seq, control)| st.seen_control.get(seq).is_some_and(|prev| prev != *control))
            .map(|(seq, control)| (*seq, *control))
            .collect();
        for (seq, control) in moved {
            st.reset_run(seq, Some(control));
        }
        let mut out: Vec<MapRead> = st
            .graphs
            .iter()
            .filter(|(seq, r)| {
                active.get(seq).is_some_and(|c| *c == r.control_epoch)
                    && now.duration_since(r.started) <= MAX_AGE
                    && fresh_secs(now_secs, r.started_at)
            })
            .map(|(seq, r)| MapRead {
                seq: *seq,
                graph: r.graph.clone(),
                control_epoch: r.control_epoch,
                ticket_epoch: r.ticket_epoch,
                approvals: r.approvals,
                generation: r.generation,
                open: r.open.clone(),
                covered: r.covered.clone(),
            })
            .collect();
        out.sort_by_key(|r| r.seq);
        out
    }

    fn due(&self, runs: &[FlowRun], gap: Duration, only: Option<i64>) -> Vec<Due> {
        let mut st = self.state.lock().unwrap();
        let now = Instant::now();
        let held: HashSet<i64> = runs.iter().filter(|r| r.holds() && r.map().is_some()).map(|r| r.seq).collect();
        let active: HashMap<i64, u64> =
            runs.iter().filter(|r| r.state == RunState::Active).map(|r| (r.seq, r.control_epoch)).collect();
        let stopped: Vec<i64> =
            held.iter().chain(st.busy.keys()).filter(|seq| !active.contains_key(seq)).copied().collect();
        for seq in stopped {
            st.stop(seq);
        }
        for (&seq, &control) in &active {
            st.sync_control(seq, control);
        }
        let State { graphs, busy, finished, floor, reset, seen_control, closed, shown, .. } = &mut *st;
        graphs.retain(|seq, _| active.contains_key(seq));
        shown.retain(|seq, _| held.contains(seq));
        finished.retain(|seq, _| held.contains(seq));
        floor.retain(|seq, _| held.contains(seq) || busy.contains_key(seq));
        reset.retain(|seq, _| held.contains(seq) || busy.contains_key(seq));
        seen_control.retain(|seq, _| active.contains_key(seq));
        closed.retain(|seq, _| active.contains_key(seq));
        let mut due = Vec::new();
        for run in runs.iter().filter(|r| r.state == RunState::Active && only.is_none_or(|seq| seq == r.seq)) {
            let Some(map) = run.map() else { continue };
            let recent = st.finished.get(&run.seq).is_some_and(|at| now.duration_since(*at) < gap);
            let reading = st.busy.get(&run.seq).is_some_and(|reads| reads.iter().any(|e| !st.superseded(run.seq, *e)));
            if only.is_none() && (recent || reading) {
                continue;
            }
            let epoch = st.epoch;
            st.busy.entry(run.seq).or_default().push(epoch);
            let kept: Option<HashSet<JiraRef>> = st
                .graphs
                .get(&run.seq)
                .filter(|r| r.control_epoch == run.control_epoch && map_read_in_full(&r.graph))
                .map(|r| r.graph.children.iter().map(|c| MapMember::of(c).id()).collect());
            let members =
                run.jira.iter().map(MapMember::id).filter(|id| kept.as_ref().is_none_or(|k| k.contains(id))).collect();
            due.push(Due { seq: run.seq, map, members, epoch, control_epoch: run.control_epoch, plan: true });
        }
        for run in runs.iter().filter(|r| r.state == RunState::Paused && only.is_none()) {
            let Some(map) = run.map() else { continue };
            let recent = st.shown.get(&run.seq).is_some_and(|at| now.duration_since(*at) < gap);
            if recent || !st.showing.insert(run.seq) {
                continue;
            }
            due.push(Due {
                seq: run.seq,
                map,
                members: Vec::new(),
                epoch: st.epoch,
                control_epoch: run.control_epoch,
                plan: false,
            });
        }
        due
    }
}

impl Wf {
    pub(crate) fn refreshed_maps(&self) -> Vec<MapRead> {
        let runs = match self.flow_runs() {
            Ok(runs) => runs,
            Err(e) => {
                tracing::warn!("flow: listing runs for refreshed Jira maps failed: {e:#}");
                return Vec::new();
            }
        };
        let now_secs = self.clock.now().as_second();
        if let Ok(rows) = self.store.map_refresh_all() {
            self.map_refresh.hydrate(&runs, &rows, now_secs);
        }
        self.map_refresh.reads(&runs, now_secs)
    }

    pub(crate) fn persisted_map_graph(&self, run: &FlowRun) -> Option<JiraMapGraph> {
        if run.state != RunState::Active || run.map().is_none() {
            return None;
        }
        let raw = self.store.map_refresh_get(run.seq).ok().flatten()?;
        let saved: PersistedRefresh = serde_json::from_str(&raw).ok()?;
        if saved.control_epoch != run.control_epoch {
            return None;
        }
        saved.graph.filter(PersistedGraph::trusted).map(PersistedGraph::into_graph)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn keep_map_read(
        &self,
        seq: i64,
        epoch: u64,
        control_epoch: u64,
        ticket_epoch: u64,
        approvals: Option<u32>,
        generation: u64,
        started: Instant,
        started_at: i64,
        read: Option<(JiraMapGraph, HashSet<JiraRef>)>,
        cleared: &[JiraRef],
    ) -> bool {
        if generation == 0 {
            return false;
        }
        let mut stale_control: Option<Option<u64>> = None;
        let mut newer_in_store = false;
        let check = self.store.map_refresh_edit_checked(seq, |run_raw, existing_raw| {
            let latest: FlowRun = serde_json::from_str(run_raw)?;
            if latest.state != RunState::Active || latest.control_epoch != control_epoch {
                stale_control = Some((latest.state == RunState::Active).then_some(latest.control_epoch));
                return Ok(None);
            }
            if let Some(raw) = existing_raw
                && let Ok(existing) = serde_json::from_str::<PersistedRefresh>(raw)
                && existing.control_epoch == control_epoch
                && existing.generation > generation
            {
                newer_in_store = true;
                return Ok(None);
            }
            Ok(None)
        });
        if let Err(e) = check {
            tracing::warn!("flow: checking run-{seq} before saving Jira map read failed: {e:#}");
        }
        if let Some(control) = stale_control {
            self.map_refresh.reject_stale_control(seq, control);
            return false;
        }
        if newer_in_store {
            return false;
        }
        let Some((changed, persisted)) = self.map_refresh.keep_memory(
            seq,
            epoch,
            control_epoch,
            ticket_epoch,
            approvals,
            generation,
            started,
            started_at,
            read,
            cleared,
        ) else {
            return false;
        };
        let mut rejected_control: Option<Option<u64>> = None;
        let saved = self.store.map_refresh_edit_checked(seq, |run_raw, existing_raw| {
            let latest: FlowRun = serde_json::from_str(run_raw)?;
            if latest.state != RunState::Active || latest.control_epoch != control_epoch {
                rejected_control = Some((latest.state == RunState::Active).then_some(latest.control_epoch));
                return Ok(None);
            }
            if let Some(raw) = existing_raw
                && let Ok(existing) = serde_json::from_str::<PersistedRefresh>(raw)
                && existing.control_epoch == control_epoch
                && existing.generation > generation
            {
                return Ok(None);
            }
            let mut next = persisted.clone();
            if let Some(existing) = existing_raw
                .and_then(|raw| serde_json::from_str::<PersistedRefresh>(raw).ok())
                .filter(|e| e.control_epoch == control_epoch)
            {
                let mut kept = existing.held;
                lift_holds(&mut kept, cleared, generation);
                merge_holds(&mut next.held, &kept);
            }
            hold_saved_graph(&mut next);
            next.generation = next.generation.max(generation);
            if next.closed.as_ref().is_some_and(|c| c.ticket_epoch != latest.ticket_epoch) {
                next.closed = None;
            }
            Ok(Some(Some(serde_json::to_string(&next)?)))
        });
        match saved {
            Ok(true) => changed,
            Ok(false) => {
                if let Some(control) = rejected_control {
                    self.map_refresh.reject_stale_control(seq, control);
                }
                false
            }
            Err(e) => {
                tracing::warn!("flow: persisting run-{seq}'s Jira map refresh failed: {e:#}");
                changed
            }
        }
    }

    pub(crate) fn hold_map(&self, seq: i64, control_epoch: u64, hidden: &JiraRef) {
        let at = self.store.next_map_refresh_gen().unwrap_or_else(|e| {
            tracing::warn!("flow: numbering run-{seq}'s Jira map hold failed: {e:#}");
            0
        });
        let saved = self.store.map_refresh_edit_checked(seq, |run_raw, existing_raw| {
            let latest: FlowRun = serde_json::from_str(run_raw)?;
            if latest.state != RunState::Active || latest.control_epoch != control_epoch {
                return Ok(None);
            }
            let Some(mut next) = existing_raw
                .and_then(|raw| serde_json::from_str::<PersistedRefresh>(raw).ok())
                .filter(|e| e.control_epoch == control_epoch)
            else {
                return Ok(None);
            };
            hold_at(&mut next.held, hidden, at);
            hold_saved_graph(&mut next);
            Ok(Some(Some(serde_json::to_string(&next)?)))
        });
        if let Err(e) = saved {
            tracing::warn!("flow: saving run-{seq}'s Jira map hold failed: {e:#}");
        }
        if self.map_refresh.hold(seq, control_epoch, hidden, at) {
            self.changed();
        }
    }

    pub(crate) fn map_holds(&self, run: &FlowRun) -> Vec<JiraRef> {
        let mut held = self.map_refresh.holds(run.seq);
        let saved = self
            .store
            .map_refresh_get(run.seq)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<PersistedRefresh>(&raw).ok())
            .filter(|s| s.control_epoch == run.control_epoch);
        if let Some(saved) = saved {
            drop_lifted(&mut held, &saved);
            merge_holds(&mut held, &saved.held);
        }
        held_issues(&held)
    }

    fn persist_map_closed(&self, seq: i64, control_epoch: u64, ticket_epoch: u64, persisted: &PersistedRefresh) {
        let saved = self.store.map_refresh_edit_checked(seq, |run_raw, existing_raw| {
            let latest: FlowRun = serde_json::from_str(run_raw)?;
            if latest.state != RunState::Active
                || latest.control_epoch != control_epoch
                || latest.ticket_epoch != ticket_epoch
            {
                return Ok(None);
            }
            let mut next = existing_raw
                .and_then(|raw| serde_json::from_str::<PersistedRefresh>(raw).ok())
                .filter(|e| e.control_epoch == control_epoch)
                .unwrap_or(PersistedRefresh {
                    control_epoch,
                    generation: persisted.generation,
                    graph: None,
                    closed: None,
                    held: Vec::new(),
                });
            next.generation = next.generation.max(persisted.generation);
            next.closed = persisted.closed.clone();
            Ok(Some(Some(serde_json::to_string(&next)?)))
        });
        if let Err(e) = saved {
            tracing::warn!("flow: persisting run-{seq}'s Jira closed coverage failed: {e:#}");
        }
    }

    fn clear_persisted_closed(&self, seq: i64, control_epoch: u64) {
        let saved = self.store.map_refresh_edit_checked(seq, |run_raw, existing_raw| {
            let latest: FlowRun = serde_json::from_str(run_raw)?;
            if latest.state != RunState::Active || latest.control_epoch != control_epoch {
                return Ok(None);
            }
            let Some(mut next) = existing_raw
                .and_then(|raw| serde_json::from_str::<PersistedRefresh>(raw).ok())
                .filter(|e| e.control_epoch == control_epoch)
            else {
                return Ok(None);
            };
            if next.closed.is_none() {
                return Ok(None);
            }
            next.closed = None;
            Ok(Some(Some(serde_json::to_string(&next)?)))
        });
        if let Err(e) = saved {
            tracing::warn!("flow: clearing run-{seq}'s persisted closed coverage failed: {e:#}");
        }
    }

    pub(crate) fn ticketed_now(&self) -> anyhow::Result<HashSet<JiraRef>> {
        let (open_links, pending) = self.store.open_links_and_pending()?;
        Ok(self.ticketed_jira(&open_links, &pending))
    }

    pub fn spawn_map_refreshes(&self) {
        let Some(me) = self.me.upgrade() else { return };
        for due in self.maps_due(REFRESH_GAP, None) {
            let me = me.clone();
            tokio::spawn(async move { me.refresh_map(due).await });
        }
    }

    pub async fn refresh_map_runs(&self) {
        let due = self.maps_due(Duration::ZERO, None);
        futures_util::future::join_all(due.into_iter().map(|due| self.refresh_map(due))).await;
    }

    pub(crate) async fn refresh_map_run(&self, seq: i64) {
        for due in self.maps_due(Duration::ZERO, Some(seq)) {
            self.refresh_map(due).await;
        }
    }

    fn maps_due(&self, gap: Duration, only: Option<i64>) -> Vec<Due> {
        if !launching(self.config().flow.as_ref()) {
            return Vec::new();
        }
        match self.flow_runs() {
            Ok(runs) => {
                self.forget_map_reads(&runs);
                let _ = self.store.map_refresh_prune_inactive();
                if let Ok(rows) = self.store.map_refresh_all() {
                    self.map_refresh.hydrate(&runs, &rows, self.clock.now().as_second());
                }
                self.map_refresh.due(&runs, gap, only)
            }
            Err(e) => {
                tracing::warn!("flow: listing runs for their Jira maps failed: {e:#}");
                Vec::new()
            }
        }
    }

    fn map_watcher(&self, map: &JiraRef) -> Option<(String, i64)> {
        let links = match self.store.links_open() {
            Ok(links) => links,
            Err(e) => {
                tracing::warn!("flow: finding the board ticket on Jira map {} failed: {e:#}", map.key);
                return None;
            }
        };
        links.into_iter().find(|l| self.watches_map(l, map)).map(|l| (l.child, l.binding))
    }

    async fn show_map(&self, seq: i64, map: JiraRef) {
        let _showing = Showing { refresh: &self.map_refresh, seq };
        let Ok(_permit) = self.map_refresh.permits.acquire().await else { return };
        let started = Instant::now();
        match tokio::time::timeout(READ_LIMIT, self.read_map(&browse(&map))).await {
            Ok(Ok((graph, read))) if read == map => {
                self.note_map_failure(seq, &map, None, started.into_std());
                self.remember_map(seq, &graph, started.into_std());
            }
            Ok(Ok(_)) => tracing::warn!("flow: paused run-{seq}'s Jira map {} now reads as another issue", map.key),
            Ok(Err(e)) => {
                self.note_map_failure(seq, &map, Some(format!("{e:#}")), started.into_std());
                tracing::warn!("flow: reading paused run-{seq}'s Jira map {} failed: {e:#}", map.key);
            }
            Err(_) => {
                self.note_map_failure(seq, &map, Some(took_too_long(&map)), started.into_std());
                tracing::warn!("flow: paused run-{seq}'s Jira map {} took over {READ_LIMIT:?} to read", map.key);
            }
        }
    }

    async fn refresh_map(&self, due: Due) {
        let Due { seq, map, members, epoch, control_epoch, plan } = due;
        if !plan {
            return self.show_map(seq, map).await;
        }
        let _busy = Busy { refresh: &self.map_refresh, seq, epoch };
        let Ok(_permit) = self.map_refresh.permits.acquire().await else { return };
        if self.map_refresh.superseded(seq, epoch) {
            return;
        }
        let started = Instant::now();
        let started_at = self.clock.now().as_second();
        let generation = match self.store.next_map_refresh_gen() {
            Ok(g) if g > 0 => g,
            Ok(_) => return,
            Err(e) => {
                tracing::warn!("flow: allocating refresh generation for run-{seq} failed, skipping refresh: {e:#}");
                return;
            }
        };
        let (ticket_epoch, approvals, members, ticket_epoch_moved, approved) =
            match self.flow_runs().ok().and_then(|rs| rs.into_iter().find(|r| r.seq == seq)) {
                Some(run) if run.state == RunState::Active && run.control_epoch == control_epoch => {
                    let st = self.map_refresh.state.lock().unwrap();
                    let prev_graph = st.graphs.get(&seq).filter(|r| r.control_epoch == control_epoch);
                    let ticket_epoch_moved = prev_graph.is_none_or(|r| r.ticket_epoch != run.ticket_epoch);
                    let kept: Option<HashSet<JiraRef>> = prev_graph
                        .filter(|r| map_read_in_full(&r.graph))
                        .map(|r| r.graph.children.iter().map(|c| MapMember::of(c).id()).collect());
                    drop(st);
                    let current: Vec<JiraRef> = run
                        .jira
                        .iter()
                        .map(MapMember::id)
                        .filter(|id| kept.as_ref().is_none_or(|k| k.contains(id)))
                        .collect();
                    let members = if current.is_empty() { members } else { current };
                    let approved: Vec<JiraRef> = run.jira.iter().filter(|m| !m.dropped).map(MapMember::id).collect();
                    (run.ticket_epoch, run.approvals, members, ticket_epoch_moved, approved)
                }
                Some(run) => {
                    let next = (run.state == RunState::Active).then_some(run.control_epoch);
                    self.map_refresh.reject_stale_control(seq, next);
                    return;
                }
                None => {
                    self.map_refresh.forget(seq);
                    return;
                }
            };
        let open = match self.ticketed_now() {
            Ok(open) => open,
            Err(e) => {
                tracing::warn!(
                    "flow: listing open tickets before reading run-{seq}'s Jira map {} failed: {e:#}",
                    map.key
                );
                self.keep_map_read(
                    seq,
                    epoch,
                    control_epoch,
                    ticket_epoch,
                    Some(approvals),
                    generation,
                    started,
                    started_at,
                    None,
                    &[],
                );
                return;
            }
        };
        let (need_drop, cleared_closed) =
            self.map_refresh.closing(seq, epoch, control_epoch, ticket_epoch, &members, &open);
        if cleared_closed {
            self.clear_persisted_closed(seq, control_epoch);
        }
        if ticket_epoch_moved {
            for m in members.iter().filter(|m| !open.contains(*m)) {
                self.drop_cached(m);
            }
        }
        if need_drop {
            match members.iter().try_for_each(|m| self.forget_connector(JiraKind::Read, m)) {
                Ok(()) => {
                    if let Some(persisted) =
                        self.map_refresh.closed(seq, epoch, control_epoch, ticket_epoch, started, started_at, &members)
                    {
                        self.persist_map_closed(seq, control_epoch, ticket_epoch, &persisted);
                    }
                }
                Err(e) => tracing::warn!("flow: dropping run-{seq}'s stored Jira answers failed: {e:#}"),
            }
        }
        let held = self.map_refresh.held(seq);
        let mut rechecked = approved;
        hold_on(&mut rechecked, &held);
        let watcher = self.map_watcher(&map);
        let asker = watcher.as_ref().map(|(thread, binding)| Asker { thread, binding: Some(*binding) });
        let read = tokio::time::timeout(READ_LIMIT, self.read_map_for(&browse(&map), asker)).await;
        let mut cleared = Vec::new();
        let graph = match read {
            Ok(Ok((mut graph, read))) if read == map => {
                self.recheck_missing(&mut graph, &map, &rechecked, asker, Some(started + READ_LIMIT)).await;
                cleared =
                    held.into_iter().filter(|h| !graph.blind.iter().any(|b| ticket_ref(b) == ticket_ref(h))).collect();
                self.note_map_failure(seq, &map, None, started.into_std());
                self.remember_map(seq, &graph, started.into_std());
                if root_stale(&graph) {
                    tracing::warn!("flow: run-{seq} waits for a fresh read of its Jira map {}", map.key);
                }
                Some((graph, open))
            }
            Ok(Ok(_)) => {
                tracing::warn!("flow: run-{seq}'s Jira map {} now reads as another issue", map.key);
                None
            }
            Ok(Err(e)) => {
                self.note_map_failure(seq, &map, Some(format!("{e:#}")), started.into_std());
                tracing::warn!("flow: run-{seq} waits for its Jira map {} to read again: {e:#}", map.key);
                None
            }
            Err(_) => {
                self.note_map_failure(seq, &map, Some(took_too_long(&map)), started.into_std());
                tracing::warn!("flow: run-{seq}'s Jira map {} took over {READ_LIMIT:?} to read", map.key);
                None
            }
        };
        if self.keep_map_read(
            seq,
            epoch,
            control_epoch,
            ticket_epoch,
            Some(approvals),
            generation,
            started,
            started_at,
            graph,
            &cleared,
        ) {
            self.flow_soon();
            self.kick_watcher();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jira::Gap;
    use crate::jira_map::Reading;

    fn reading(verdict: Verdict) -> Reading {
        Reading {
            verdict,
            reason: None,
            detail: None,
            gaps: Vec::new(),
            fetched_at: None,
            age_secs: None,
            request: None,
        }
    }

    fn graph(root: Verdict, aggregate: Verdict) -> JiraMapGraph {
        JiraMapGraph {
            site: Some("acme.atlassian.net".into()),
            key: "PROJ-1".into(),
            url: Some("https://acme.atlassian.net/browse/PROJ-1".into()),
            summary: Some("Map".into()),
            verdict: aggregate,
            detail: None,
            gaps: Vec::<Gap>::new(),
            read: reading(root),
            search: Some(reading(Verdict::Complete)),
            children: Vec::new(),
            edges: Vec::new(),
            external: Vec::new(),
            diagnostics: Vec::new(),
            unsure: Vec::new(),
            blind: Vec::new(),
            reads: Vec::new(),
        }
    }

    fn keep(refresh: &MapRefresh, generation: u64, g: JiraMapGraph) -> Option<(bool, PersistedRefresh)> {
        let read = Some((g, HashSet::new()));
        refresh.keep_memory(7, 0, 1, 1, Some(1), generation, Instant::now(), 1_700_000_000, read, &[])
    }

    #[test]
    fn a_stale_root_read_drops_the_planning_graph_and_a_stale_child_keeps_it() {
        let refresh = MapRefresh::default();
        let (_, saved) = keep(&refresh, 1, graph(Verdict::Complete, Verdict::Complete)).unwrap();
        assert!(saved.graph.is_some());

        let (changed, saved) = keep(&refresh, 2, graph(Verdict::Stale, Verdict::Stale)).unwrap();
        assert!(!changed);
        assert!(saved.graph.is_none(), "a stale root read must not be saved for planning");
        assert!(!refresh.state.lock().unwrap().graphs.contains_key(&7), "nor kept in memory");

        let (_, saved) = keep(&refresh, 3, graph(Verdict::Complete, Verdict::Stale)).unwrap();
        assert!(saved.graph.is_some(), "a stale child leaves the root read usable");
        assert!(refresh.state.lock().unwrap().graphs.contains_key(&7));
    }

    #[test]
    fn persisted_graph_preserves_unsure_candidates_across_round_trip() {
        let mut graph = graph(Verdict::Complete, Verdict::Complete);
        graph.unsure = vec![JiraRef { site: "acme.atlassian.net".into(), key: "PROJ-9".into() }];
        graph.blind = graph.unsure.clone();
        assert!(!map_read_in_full(&graph));
        let refreshed = Refreshed {
            graph: graph.clone(),
            started: Instant::now(),
            started_at: 1_700_000_000,
            control_epoch: 1,
            ticket_epoch: 2,
            approvals: Some(1),
            generation: 1,
            open: HashSet::new(),
            covered: None,
        };
        let wire = serde_json::to_string(&PersistedGraph::from_refreshed(&refreshed)).unwrap();
        let restored: PersistedGraph = serde_json::from_str(&wire).unwrap();
        assert_eq!(restored.approvals, Some(1));
        let hydrated = restored.into_graph();
        assert_eq!(hydrated.unsure, graph.unsure);
        assert_eq!(hydrated.blind, graph.blind);
        assert!(!map_read_in_full(&hydrated));

        let mut older = serde_json::to_value(PersistedGraph::from_refreshed(&refreshed)).unwrap();
        older.as_object_mut().unwrap().remove("blind");
        let older: PersistedGraph = serde_json::from_value(older).unwrap();
        assert_eq!(
            older.into_graph().blind,
            graph.unsure,
            "a graph saved before blind existed holds on its unsure reads"
        );
    }

    #[test]
    fn a_launch_hold_lands_in_the_kept_graph_and_lasts_until_a_refresh_reads_its_issue_in_full() {
        let reading = Reading {
            verdict: Verdict::Complete,
            reason: None,
            detail: None,
            gaps: Vec::new(),
            fetched_at: None,
            age_secs: None,
            request: None,
        };
        let graph = JiraMapGraph {
            site: Some("acme.atlassian.net".into()),
            key: "PROJ-1".into(),
            url: Some("https://acme.atlassian.net/browse/PROJ-1".into()),
            summary: Some("Map".into()),
            verdict: Verdict::Complete,
            detail: None,
            gaps: Vec::<Gap>::new(),
            read: reading.clone(),
            search: Some(reading),
            children: Vec::new(),
            edges: Vec::new(),
            external: Vec::new(),
            diagnostics: Vec::new(),
            unsure: Vec::new(),
            blind: Vec::new(),
            reads: Vec::new(),
        };
        let denied = JiraRef { site: "acme.atlassian.net".into(), key: "PROJ-2".into() };
        let refresh = MapRefresh::default();
        let keep = |generation: u64, cleared: &[JiraRef]| {
            refresh
                .keep_memory(
                    1,
                    0,
                    1,
                    1,
                    Some(1),
                    generation,
                    Instant::now(),
                    1_700_000_000,
                    Some((graph.clone(), HashSet::new())),
                    cleared,
                )
                .map(|(changed, saved)| (changed, saved.graph.and_then(|g| g.blind).unwrap_or_default(), saved.held))
        };
        let at = |at: u64| vec![Hold { issue: denied.clone(), at }];
        assert_eq!(keep(1, &[]), Some((true, Vec::new(), Vec::new())));
        assert!(refresh.hold(1, 1, &denied, 2));
        let saved = refresh.state.lock().unwrap().persisted(1, 1);
        assert_eq!(saved.graph.and_then(|g| g.blind), Some(vec![denied.clone()]));
        assert_eq!(saved.held, at(2));
        assert_eq!(
            keep(3, &[]),
            Some((false, vec![denied.clone()], at(2))),
            "a refresh that did not read the held issue keeps the hold"
        );
        assert_eq!(
            keep(4, std::slice::from_ref(&denied)),
            Some((true, Vec::new(), Vec::new())),
            "a refresh that read it in full lifts the hold and wakes a pick"
        );
        assert!(refresh.hold(1, 1, &denied, 5));
        assert!(refresh.hold(1, 1, &denied, 7));
        assert_eq!(
            keep(6, std::slice::from_ref(&denied)),
            Some((false, vec![denied.clone()], at(7))),
            "a refresh that started before the issue was denied again keeps the later hold"
        );
        assert_eq!(keep(8, std::slice::from_ref(&denied)), Some((true, Vec::new(), Vec::new())));
        assert!(!refresh.hold(1, 2, &denied, 9), "a hold from an older control epoch is dropped");
    }

    #[test]
    fn a_saved_hold_comes_back_only_when_no_newer_refresh_has_seen_it() {
        let run: FlowRun = serde_json::from_value(serde_json::json!({
            "target": {"kind": "map", "site": "acme.atlassian.net", "key": "PROJ-1"},
            "members": [], "controlEpoch": 1, "ticketEpoch": 1,
            "slots": 1, "state": "active", "startedAt": "", "updatedAt": "",
        }))
        .unwrap();
        let runs = [FlowRun { seq: 1, ..run }];
        let denied = JiraRef { site: "acme.atlassian.net".into(), key: "PROJ-2".into() };
        let row = |at: u64| {
            let saved = PersistedRefresh {
                control_epoch: 1,
                generation: 3,
                graph: None,
                closed: None,
                held: vec![Hold { issue: denied.clone(), at }],
            };
            vec![(1, serde_json::to_string(&saved).unwrap())]
        };
        let refresh = MapRefresh::default();
        refresh.hydrate(&runs, &row(2), 1_700_000_000);
        assert_eq!(refresh.held(1), vec![denied.clone()], "a restart brings the saved hold back");
        refresh.state.lock().unwrap().held.clear();
        refresh.state.lock().unwrap().generation.insert(1, 4);
        refresh.hydrate(&runs, &row(2), 1_700_000_000);
        assert_eq!(refresh.held(1), Vec::new(), "a stale row does not undo a newer refresh's lift");
        refresh.hydrate(&runs, &row(5), 1_700_000_000);
        assert_eq!(refresh.held(1), vec![denied.clone()], "a hold placed after that refresh comes back");

        let lifted = |generation: u64| {
            let saved = PersistedRefresh { control_epoch: 1, generation, graph: None, closed: None, held: Vec::new() };
            vec![(1, serde_json::to_string(&saved).unwrap())]
        };
        refresh.hydrate(&runs, &lifted(6), 1_700_000_000);
        assert_eq!(refresh.held(1), Vec::new(), "another process's newer refresh lifted the hold");
        assert!(refresh.hold(1, 1, &denied, 8));
        refresh.hydrate(&runs, &lifted(7), 1_700_000_000);
        assert_eq!(refresh.held(1), vec![denied.clone()], "a denial after that refresh stays held");
    }

    #[test]
    fn a_plan_view_changes_with_what_the_map_hold_reads() {
        let reading = |gaps: Vec<Gap>| Reading {
            verdict: if gaps.is_empty() { Verdict::Complete } else { Verdict::Partial },
            reason: None,
            detail: None,
            gaps,
            fetched_at: None,
            age_secs: None,
            request: None,
        };
        let child = |gaps: Vec<Gap>| crate::jira_map::MapChild {
            site: "acme.atlassian.net".into(),
            key: "PROJ-2".into(),
            url: "https://acme.atlassian.net/browse/PROJ-2".into(),
            summary: None,
            status: None,
            found: Vec::new(),
            confirmed: Vec::new(),
            read: reading(gaps),
            track: None,
            priority: None,
            touches: Vec::new(),
        };
        let blind = JiraMapGraph {
            site: Some("acme.atlassian.net".into()),
            key: "PROJ-1".into(),
            url: None,
            summary: None,
            verdict: Verdict::Partial,
            detail: None,
            gaps: Vec::new(),
            read: reading(Vec::new()),
            search: Some(reading(Vec::new())),
            children: vec![child(vec![Gap::truncated("description"), Gap::absent("links")])],
            edges: Vec::new(),
            external: Vec::new(),
            diagnostics: Vec::new(),
            unsure: Vec::new(),
            blind: vec![JiraRef { site: "acme.atlassian.net".into(), key: "PROJ-2".into() }],
            reads: Vec::new(),
        };
        let mut links_back = blind.clone();
        links_back.children = vec![child(vec![Gap::truncated("description")])];
        assert!(plan_view(&links_back) != plan_view(&blind), "links coming back with the description still cut");
        links_back.blind.clear();
        assert!(plan_view(&links_back) != plan_view(&blind));
        let mut cut = blind.clone();
        cut.search = Some(reading(vec![Gap::truncated("candidates")]));
        assert!(plan_view(&cut) != plan_view(&blind), "a cut backlink search");
    }

    #[test]
    fn a_graph_kept_before_cloud_ids_were_checked_is_not_trusted() {
        let reading = Reading {
            verdict: Verdict::Complete,
            reason: None,
            detail: None,
            gaps: Vec::new(),
            fetched_at: None,
            age_secs: None,
            request: None,
        };
        let graph = JiraMapGraph {
            site: Some("jira.acme.example/jira".into()),
            key: "PROJ-1".into(),
            url: None,
            summary: None,
            verdict: Verdict::Complete,
            detail: None,
            gaps: Vec::<Gap>::new(),
            read: reading,
            search: None,
            children: Vec::new(),
            edges: Vec::new(),
            external: Vec::new(),
            blind: Vec::new(),
            diagnostics: Vec::new(),
            unsure: Vec::new(),
            reads: Vec::new(),
        };
        let refreshed = Refreshed {
            graph,
            started: Instant::now(),
            started_at: 1_700_000_000,
            control_epoch: 1,
            ticket_epoch: 1,
            approvals: None,
            generation: 1,
            open: HashSet::new(),
            covered: None,
        };
        let mut wire = serde_json::to_value(PersistedGraph::from_refreshed(&refreshed)).unwrap();
        assert!(serde_json::from_value::<PersistedGraph>(wire.clone()).unwrap().trusted());
        wire.as_object_mut().unwrap().remove("cloudChecked");
        assert!(!serde_json::from_value::<PersistedGraph>(wire).unwrap().trusted());
    }
}
