use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use tokio::time::Instant;

use crate::board::BOARD;
use crate::flow_run::{FlowRun, RunState};
use crate::jira::JiraRef;
use crate::jira_connector::Asker;
use crate::jira_map::JiraMapGraph;
use crate::map_preview::{browse, map_read_in_full};
use crate::map_run::{MapMember, launching};
use crate::store::JiraKind;
use crate::wf::Wf;

const REFRESH_GAP: Duration = Duration::from_secs(60);
const READ_LIMIT: Duration = Duration::from_secs(10 * 60);
const MAX_AGE: Duration = Duration::from_secs(30 * 60);
const MAPS_AT_ONCE: usize = 4;

struct Refreshed {
    graph: JiraMapGraph,
    started: Instant,
    open: HashSet<JiraRef>,
    covered: Option<HashSet<JiraRef>>,
}

pub(crate) struct MapRead {
    pub(crate) seq: i64,
    pub(crate) graph: JiraMapGraph,
    open: HashSet<JiraRef>,
    covered: Option<HashSet<JiraRef>>,
}

impl MapRead {
    pub(crate) fn last(&self, run: &FlowRun) -> bool {
        let Some(covered) = &self.covered else { return false };
        let children: HashSet<JiraRef> = self.graph.children.iter().map(|c| MapMember::of(c).id()).collect();
        run.jira
            .iter()
            .map(MapMember::id)
            .filter(|id| children.contains(id))
            .all(|id| !self.open.contains(&id) && covered.contains(&id))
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
    closed: HashMap<i64, (Instant, HashSet<JiraRef>)>,
    showing: HashSet<i64>,
    shown: HashMap<i64, Instant>,
}

impl State {
    fn superseded(&self, seq: i64, epoch: u64) -> bool {
        self.reset.get(&seq).is_some_and(|at| *at > epoch)
    }

    fn stop(&mut self, seq: i64) {
        self.epoch += 1;
        self.reset.insert(seq, self.epoch);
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
            let read = (c.read.verdict, c.read.gaps.is_empty());
            (&c.site, &c.key, &c.summary, &c.status, read, &c.found, &c.confirmed, &c.priority, &c.touches)
        })
        .collect();
    let problems: Vec<_> = g.diagnostics.iter().map(|d| (d.kind, &d.issue, &d.refs)).collect();
    let reads = (g.verdict, g.read.verdict, g.search.as_ref().map(|s| s.verdict));
    (reads, &g.url, children, &g.edges, &g.external, problems, &g.unsure)
}

impl MapRefresh {
    pub(crate) fn epoch(&self) -> u64 {
        self.state.lock().unwrap().epoch
    }

    pub(crate) fn keep(
        &self,
        seq: i64,
        epoch: u64,
        started: Instant,
        read: Option<(JiraMapGraph, HashSet<JiraRef>)>,
    ) -> bool {
        let mut st = self.state.lock().unwrap();
        let older = |at: Option<&Instant>| at.is_some_and(|at| *at > started);
        if st.superseded(seq, epoch) || older(st.graphs.get(&seq).map(|old| &old.started)) || older(st.floor.get(&seq))
        {
            return false;
        }
        let Some((graph, mut open)) = read else {
            st.graphs.remove(&seq);
            st.floor.insert(seq, started);
            return false;
        };
        let children: HashSet<JiraRef> = graph.children.iter().map(|c| MapMember::of(c).id()).collect();
        open.retain(|r| children.contains(r));
        if st.closed.get(&seq).is_some_and(|(_, covered)| open.iter().any(|r| covered.contains(r))) {
            st.closed.remove(&seq);
        } else if map_read_in_full(&graph)
            && let Some((_, covered)) = st.closed.get_mut(&seq)
        {
            covered.retain(|m| children.contains(m));
        }
        let covered = st.closed.get(&seq).filter(|(at, _)| *at <= started).map(|(_, covered)| covered.clone());
        let changed = st
            .graphs
            .get(&seq)
            .is_none_or(|old| old.open != open || old.covered != covered || plan_view(&old.graph) != plan_view(&graph));
        st.graphs.insert(seq, Refreshed { graph, started, open, covered });
        changed
    }

    fn closing(&self, seq: i64, epoch: u64, members: &[JiraRef], open: &HashSet<JiraRef>) -> bool {
        let mut st = self.state.lock().unwrap();
        if st.superseded(seq, epoch) {
            return false;
        }
        if members.iter().any(|m| open.contains(m)) {
            st.closed.remove(&seq);
            return false;
        }
        st.closed.get(&seq).is_none_or(|(_, covered)| members.iter().any(|m| !covered.contains(m)))
    }

    fn closed(&self, seq: i64, epoch: u64, at: Instant, members: &[JiraRef]) {
        let mut st = self.state.lock().unwrap();
        if !st.superseded(seq, epoch) {
            st.closed.insert(seq, (at, members.iter().cloned().collect()));
        }
    }

    fn superseded(&self, seq: i64, epoch: u64) -> bool {
        self.state.lock().unwrap().superseded(seq, epoch)
    }

    pub(crate) fn forget(&self, seq: i64) {
        let mut st = self.state.lock().unwrap();
        st.graphs.remove(&seq);
        st.closed.remove(&seq);
        st.stop(seq);
    }

    fn reads(&self) -> Vec<MapRead> {
        let st = self.state.lock().unwrap();
        let now = Instant::now();
        let mut out: Vec<MapRead> = st
            .graphs
            .iter()
            .filter(|(_, r)| now.duration_since(r.started) <= MAX_AGE)
            .map(|(seq, r)| MapRead {
                seq: *seq,
                graph: r.graph.clone(),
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
        let active: HashSet<i64> = runs.iter().filter(|r| r.state == RunState::Active).map(|r| r.seq).collect();
        let stopped: Vec<i64> =
            held.iter().chain(st.busy.keys()).filter(|seq| !active.contains(seq)).copied().collect();
        for seq in stopped {
            st.stop(seq);
        }
        let State { graphs, busy, finished, floor, reset, closed, shown, .. } = &mut *st;
        graphs.retain(|seq, _| active.contains(seq));
        shown.retain(|seq, _| held.contains(seq));
        finished.retain(|seq, _| held.contains(seq));
        floor.retain(|seq, _| held.contains(seq) || busy.contains_key(seq));
        reset.retain(|seq, _| held.contains(seq) || busy.contains_key(seq));
        closed.retain(|seq, _| active.contains(seq));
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
                .filter(|r| map_read_in_full(&r.graph))
                .map(|r| r.graph.children.iter().map(|c| MapMember::of(c).id()).collect());
            let members =
                run.jira.iter().map(MapMember::id).filter(|id| kept.as_ref().is_none_or(|k| k.contains(id))).collect();
            due.push(Due { seq: run.seq, map, members, epoch, plan: true });
        }
        for run in runs.iter().filter(|r| r.state == RunState::Paused && only.is_none()) {
            let Some(map) = run.map() else { continue };
            let recent = st.shown.get(&run.seq).is_some_and(|at| now.duration_since(*at) < gap);
            if recent || !st.showing.insert(run.seq) {
                continue;
            }
            due.push(Due { seq: run.seq, map, members: Vec::new(), epoch: st.epoch, plan: false });
        }
        due
    }
}

impl Wf {
    pub(crate) fn refreshed_maps(&self) -> Vec<MapRead> {
        self.map_refresh.reads()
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
        links
            .into_iter()
            .filter(|l| l.parent == BOARD)
            .find(|l| self.jira_ticket(l.identity.issue.as_deref().unwrap_or(&l.label)).as_ref() == Some(map))
            .map(|l| (l.child, l.binding))
    }

    async fn show_map(&self, seq: i64, map: JiraRef) {
        let _showing = Showing { refresh: &self.map_refresh, seq };
        let Ok(_permit) = self.map_refresh.permits.acquire().await else { return };
        let started = Instant::now();
        match tokio::time::timeout(READ_LIMIT, self.read_map(&browse(&map))).await {
            Ok(Ok((graph, read))) if read == map => self.remember_map(seq, &graph, started.into_std()),
            Ok(Ok(_)) => tracing::warn!("flow: paused run-{seq}'s Jira map {} now reads as another issue", map.key),
            Ok(Err(e)) => tracing::warn!("flow: reading paused run-{seq}'s Jira map {} failed: {e:#}", map.key),
            Err(_) => tracing::warn!("flow: paused run-{seq}'s Jira map {} took over {READ_LIMIT:?} to read", map.key),
        }
    }

    async fn refresh_map(&self, due: Due) {
        let Due { seq, map, members, epoch, plan } = due;
        if !plan {
            return self.show_map(seq, map).await;
        }
        let _busy = Busy { refresh: &self.map_refresh, seq, epoch };
        let Ok(_permit) = self.map_refresh.permits.acquire().await else { return };
        if self.map_refresh.superseded(seq, epoch) {
            return;
        }
        let started = Instant::now();
        let open = match self.ticketed_now() {
            Ok(open) => open,
            Err(e) => {
                tracing::warn!(
                    "flow: listing open tickets before reading run-{seq}'s Jira map {} failed: {e:#}",
                    map.key
                );
                self.map_refresh.keep(seq, epoch, started, None);
                return;
            }
        };
        if self.map_refresh.closing(seq, epoch, &members, &open) {
            match members.iter().try_for_each(|m| self.forget_connector(JiraKind::Read, m)) {
                Ok(()) => self.map_refresh.closed(seq, epoch, started, &members),
                Err(e) => tracing::warn!("flow: dropping run-{seq}'s stored Jira answers failed: {e:#}"),
            }
        }
        let watcher = self.map_watcher(&map);
        let asker = watcher.as_ref().map(|(thread, binding)| Asker { thread, binding: Some(*binding) });
        let read = tokio::time::timeout(READ_LIMIT, self.read_map_for(&browse(&map), asker)).await;
        let graph = match read {
            Ok(Ok((graph, read))) if read == map => {
                self.remember_map(seq, &graph, started.into_std());
                Some((graph, open))
            }
            Ok(Ok(_)) => {
                tracing::warn!("flow: run-{seq}'s Jira map {} now reads as another issue", map.key);
                None
            }
            Ok(Err(e)) => {
                tracing::warn!("flow: run-{seq} waits for its Jira map {} to read again: {e:#}", map.key);
                None
            }
            Err(_) => {
                tracing::warn!("flow: run-{seq}'s Jira map {} took over {READ_LIMIT:?} to read", map.key);
                None
            }
        };
        if self.map_refresh.keep(seq, epoch, started, graph) {
            self.flow_soon();
            self.kick_watcher();
        }
    }
}
