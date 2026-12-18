use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use anyhow::{Result, bail};
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{
    BOARD, CONFIG_MOVED, EPIC_PREVIEW, LaunchArgs, LaunchSteps, Own, Prelaunch, ProjectMatch, ProjectPick, RunCap,
    ambiguous_project_error, chip, parse_issue, pick_project_id, pick_project_strict, unmapped_project_error,
};
use crate::config::{FlowConfig, Launch, Outcome};
use crate::flow::FlowView;
use crate::flow_run::{
    EpicLaunch, FlowRun, KEEP_FINISHED, RUN_CONFLICT_WHY, RUN_DONE, RUN_READY, RUN_RUNNING, RUN_SKIPPED, RUN_START,
    RunCard, RunCardClaim, RunState, RunTarget, RunView, START_RUN, plan_active_runs, tally,
};
use crate::jira::{JiraRead, JiraRef, Resolved, Verdict};
use crate::jira_connector::Asker;
use crate::jira_map::{Evidence, JiraMapGraph, MapChild, Reading, named_blockers, names_only_parent};
use crate::map_preview::{
    MapEntry, MapInputs, MapPlan, MapPreview, Snapshot, browse, map_preview_of, map_read_in_full, membership, plan_map,
    ticket_ref,
};
use crate::map_refresh::MapRead;
use crate::store::{Link, Pending};
use crate::wf::Wf;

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
        self.jira.iter().filter(|_| self.holds()).map(MapMember::id)
    }

    fn approve(&mut self, graph: &JiraMapGraph, fingerprint: String, others: &HashSet<JiraRef>) -> bool {
        let before = std::mem::take(&mut self.jira);
        let mut jira: Vec<MapMember> = graph
            .children
            .iter()
            .map(MapMember::of)
            .filter_map(|fresh| match before.iter().find(|m| m.id() == fresh.id()) {
                Some(kept) => Some(kept.clone()),
                None => (!others.contains(&fresh.id())).then_some(fresh),
            })
            .collect();
        let gone: Vec<MapMember> = before
            .iter()
            .filter(|m| (m.launched || m.failed.is_some()) && !jira.iter().any(|j| j.id() == m.id()))
            .cloned()
            .collect();
        jira.extend(gone);
        let changed = jira != before || self.membership.as_deref() != Some(fingerprint.as_str());
        if changed {
            self.approvals += 1;
        }
        self.jira = jira;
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

#[derive(Clone, Copy)]
struct Pick {
    starts: bool,
    now: bool,
}

const NOT_READ: &str = "Not read from Jira since inspan started";

fn entry_id(e: &MapEntry) -> JiraRef {
    ticket_ref(&JiraRef { site: e.site.clone(), key: e.key.clone() })
}

fn running_why(ticket: &RunTicket) -> String {
    match ticket.status {
        "launching" => "Its launch is under way".to_string(),
        _ => "A ticket is running".to_string(),
    }
}

fn queued(run: &FlowRun, pick: Pick, why: String, at: &MapBoard<'_>) -> (&'static str, String) {
    match run.state {
        RunState::Paused => (RUN_READY, "Ready, but the run is paused, so it launches nothing until it resumes".into()),
        RunState::Cancelled => (RUN_READY, "Ready, but the run is cancelled, so it launches nothing".into()),
        RunState::Active if pick.starts && !at.launching => {
            (RUN_READY, "Ready, but flow.launch is off, so nothing launches until it is on again".into())
        }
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
    g
}

pub(crate) struct MapPass {
    seq: i64,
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

pub(crate) fn map_started_body(run: &FlowRun, key: &str) -> String {
    let keys: Vec<&str> = run.jira.iter().map(|m| m.key.as_str()).collect();
    let word = if run.jira.len() == 1 { "child" } else { "children" };
    format!(
        "Flow run {} started for Jira map {key} over {} {word}: {}. Each one launches as its own board ticket once \
         its blockers are done in Jira, so take none of them yourself. Stay on as the map's watcher.",
        run.id(),
        run.jira.len(),
        keys.join(", ")
    )
}

fn jira_project_key(key: &str) -> Option<&str> {
    key.split_once('-').map(|(p, _)| p).filter(|p| !p.is_empty())
}

fn same_jira_project(map: &JiraRef, site: &str, key: &str) -> bool {
    map.site == site
        && jira_project_key(&map.key).zip(jira_project_key(key)).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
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

fn read_in_full(graph: &JiraMapGraph, map: &JiraRef) -> Result<()> {
    if map_read_in_full(graph) {
        return Ok(());
    }
    bail!(
        "Jira map {} was not read in full, so its membership can't be confirmed and no run started; start it again \
         once Jira answers in full",
        map.key
    )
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

fn planned_child(run: &FlowRun, e: MapEntry, pick: Pick, ticket: Option<RunTicket>, at: &MapBoard<'_>) -> RunChild {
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
    let failed = m.failed.as_deref()?;
    let why = format!("Its launch failed, so the run leaves it out: {failed}");
    Some(child_of(m, RUN_SKIPPED, Some("launchFailed"), why))
}

fn left_child(m: &MapMember, map: &JiraRef, whole: bool, ticket: Option<RunTicket>) -> RunChild {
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
            child_of(m, RUN_SKIPPED, Some("unread"), why)
        }
    })
}

fn unread_child(run: &FlowRun, m: &MapMember, ticket: Option<RunTicket>) -> RunChild {
    held_child(m, ticket).unwrap_or_else(|| match run.state {
        RunState::Done => child_of(m, RUN_DONE, None, "Done in Jira".into()),
        RunState::Cancelled => {
            child_of(m, RUN_SKIPPED, Some("unread"), format!("{NOT_READ}, and a cancelled run is not read again"))
        }
        _ => child_of(
            m,
            RUN_SKIPPED,
            Some("unread"),
            format!("{NOT_READ}; the service reads its map in the background while flow.launch is on"),
        ),
    })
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

    pub(crate) fn forget_map_reads(&self, runs: &[FlowRun]) {
        let maps: Vec<&FlowRun> = runs.iter().filter(|r| r.map().is_some()).collect();
        let finished: Vec<i64> = maps.iter().filter(|r| !r.holds()).map(|r| r.seq).collect();
        let shown = &finished[finished.len().saturating_sub(KEEP_FINISHED)..];
        let kept: HashSet<i64> =
            maps.iter().filter(|r| r.holds()).map(|r| r.seq).chain(shown.iter().copied()).collect();
        self.map_reads.lock().unwrap_or_else(|e| e.into_inner()).retain(|seq, _| kept.contains(seq));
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
        let graph = self.map_reads.lock().unwrap_or_else(|e| e.into_inner()).get(&run.seq).map(|(_, g)| g.clone());
        let children = match &graph {
            Some(g) => self.map_children(run, &map, g, at),
            None => run.jira.iter().map(|m| unread_child(run, m, at.ticket(&m.id()))).collect(),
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

    fn map_children(&self, run: &FlowRun, map: &JiraRef, graph: &JiraMapGraph, at: &MapBoard<'_>) -> Vec<RunChild> {
        let snapshot = Snapshot { runs: at.runs, open_links: at.open_links, pending: at.pending, unrouted: None };
        let shared = run.state == RunState::Active && at.launching;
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
        let whole = read_in_full(graph, map).is_ok();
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
                    let pick = Pick { starts: starts.contains(&id), now: now.contains(&id) };
                    planned_child(run, e, pick, ticket, at)
                }
                (Some(m), ticket, None) => left_child(m, map, whole, ticket),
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

    pub(crate) async fn read_map(&self, raw: &str) -> Result<(JiraMapGraph, JiraRef)> {
        self.read_map_until(raw, None).await
    }

    pub(crate) async fn read_map_until(
        &self,
        raw: &str,
        deadline: Option<tokio::time::Instant>,
    ) -> Result<(JiraMapGraph, JiraRef)> {
        self.read_map_for_until(raw, None, deadline).await
    }

    pub(crate) async fn read_map_for(&self, raw: &str, asker: Option<Asker<'_>>) -> Result<(JiraMapGraph, JiraRef)> {
        self.read_map_for_until(raw, asker, None).await
    }

    async fn read_map_for_until(
        &self,
        raw: &str,
        asker: Option<Asker<'_>>,
        deadline: Option<tokio::time::Instant>,
    ) -> Result<(JiraMapGraph, JiraRef)> {
        let graph = self.jira_map_graph_until(raw, asker, deadline).await?;
        let Some(site) = graph.site.clone().filter(|_| graph.verdict != Verdict::Inaccessible) else {
            let why = graph.read.detail.as_deref().unwrap_or("Jira gave no answer");
            bail!("the Jira map {raw:?} could not be read: {why}");
        };
        let map = ticket_ref(&JiraRef { site, key: graph.key.clone() });
        Ok((graph, map))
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
                Ok(ProjectMatch::Missing) => unmapped_project_error(&c.key, &issue),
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
            Err(e) => return Some(EpicLaunch::MapUnread(format!("{e:#}"))),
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
        let (graph, map) = match self.read_map_until(&target.url, deadline).await {
            Ok(read) => read,
            Err(e) => return Some(EpicLaunch::MapUnread(format!("{e:#}"))),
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
            let complete = read_in_full(&graph, &map).is_ok();
            let preview = map_preview_of(graph.clone(), map.clone(), slots, free, plan);
            if !preview.start.is_empty() || !preview.wait.is_empty() {
                Some(EpicLaunch::MapOffer { preview: Box::new(preview), complete })
            } else if !complete {
                Some(EpicLaunch::MapOffer { preview: Box::new(preview), complete: false })
            } else {
                None
            }
        };
        match deadline {
            Some(at) => match tokio::time::timeout_at(at, plan_work).await {
                Ok(res) => res,
                Err(_) => {
                    if graph.children.is_empty() && read_in_full(&graph, &map).is_ok() {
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
        let counts = self.slot_counts_in(own, &watch, open_links, pending)?;
        let mut cap_free = Self::room_left(&self.config(), &counts);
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
            Some(members) => members.iter().filter(|m| ticketed.contains(&m.id())).count(),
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

    async fn tell_map_started(&self, run: &FlowRun, reused: bool) -> Result<Vec<String>> {
        let Some(map) = run.map() else { return Ok(Vec::new()) };
        let _g = self.lock.lock().await;
        let note = format!("answered: {START_RUN} ({})", run.id());
        let cards: Vec<_> = self
            .cards()?
            .into_iter()
            .filter(|c| c.run.as_ref().is_some_and(|rc| self.run_card_is_map(rc, &map)))
            .collect();
        let mut tickets: Vec<String> = Vec::new();
        for c in &cards {
            self.store.waiting_resolve_seq(BOARD, c.seq, Some(&note), &self.now())?;
            if let Some(t) = &c.ticket
                && self.store.link_get(t)?.is_some_and(|l| !l.closed && l.parent == BOARD)
                && !tickets.contains(t)
            {
                tickets.push(t.clone());
            }
        }
        if !reused {
            for l in self.store.children(BOARD, true)? {
                if !l.closed
                    && self.jira_ticket(l.identity.issue.as_deref().unwrap_or(&l.label)).as_ref() == Some(&map)
                    && !tickets.contains(&l.child)
                {
                    tickets.push(l.child);
                }
            }
        }
        let body = map_started_body(run, &map.key);
        for t in &tickets {
            let handle = self.store.msg_new(BOARD, t, "reply", &body, &self.now())?;
            let msg = format!(
                "{}\n{}",
                crate::wf::header("reply", BOARD, &handle, None),
                crate::wf::capped(&body, &handle, self.config().reply_cap)
            );
            if let Err(e) = self.send_wake(t, &msg, &handle).await {
                tracing::warn!("flow: telling {t} about Jira map {}'s run failed: {e:#}", map.key);
            }
        }
        if !cards.is_empty() || !tickets.is_empty() {
            self.changed();
        }
        Ok(tickets)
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
        let before: Vec<(i64, u32)> =
            self.flow_runs()?.into_iter().filter(FlowRun::holds).map(|r| (r.seq, r.approvals)).collect();
        let epoch = self.map_refresh.epoch();
        let read_at = tokio::time::Instant::now();
        let open = self.ticketed_now()?;
        let (graph, map) = self.read_map(raw).await?;
        read_in_full(&graph, &map)?;
        let held = self.flow_lock.lock().await;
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
        if let Some(run) = &existing {
            if let (Some(run_proj), Some(req_proj)) = (run.project.as_deref(), selected_project.as_deref())
                && run_proj != req_proj
            {
                bail!(
                    "flow run {} for {} is already pinned to T3 project {run_proj:?}, not {req_proj:?}",
                    run.id(),
                    map.key
                );
            }
            let was = before.iter().find(|(seq, _)| *seq == run.seq).map(|(_, n)| *n);
            if was != Some(run.approvals) && run.membership.as_deref() != Some(fingerprint.as_str()) {
                bail!(
                    "another start approved a different membership for {target} while this one read Jira, so no run \
                     started; preview it again and start it with that preview's membership"
                );
            }
        }
        let reused = existing.is_some();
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
            slots,
            state: RunState::Active,
            started_at: now.clone(),
            updated_at: now.clone(),
        });
        let mut changed = false;
        if run.project.is_none() && selected_project.is_some() {
            run.project = selected_project.clone();
            changed = true;
        }
        let others: HashSet<JiraRef> = runs.iter().filter(|r| r.seq != run.seq).flat_map(FlowRun::held_jira).collect();
        changed |= run.approve(&graph, fingerprint, &others);
        if changed {
            run.updated_at = now;
        }
        let unrouted = self.map_unrouted_in(&graph, &map, run.project.as_deref(), &projects);
        let (open_links, pending) = self.store.open_links_and_pending()?;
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
        if let Some(seq) = card_seq {
            let _g = self.lock.lock().await;
            if !self.store.waiting_resolve_seq(BOARD, seq, Some(&format!("answered: {START_RUN}")), &self.now())? {
                bail!("the run card was already answered, so no run started");
            }
            self.changed();
        }
        if !reused {
            run.seq = self.store.flow_run_add(&serde_json::to_string(&run)?)?;
            self.flow_event(&format!("Flow run {} started for {target}: {} children", run.id(), run.jira.len()));
        } else if changed {
            self.save_run(&run)?;
        }
        self.remember_map(run.seq, &graph, read_at.into_std());
        if run.state == RunState::Active {
            self.map_refresh.keep(run.seq, epoch, read_at, Some((graph.clone(), open)));
        }
        let map_url = graph.url.clone().unwrap_or_else(|| browse(&map));
        let pass = MapPass {
            seq: run.seq,
            map_url,
            start: plan.start.clone(),
            graph: graph.clone(),
            serialize: cfg.serialize_file_conflicts,
            unrouted,
        };
        let preview = map_preview_of(graph, map, run.slots, free, plan);
        let (mut picked, mut steps) = (Vec::new(), Vec::new());
        if run.state == RunState::Active {
            Box::pin(self.dispatch_map(&pass, &mut picked, &mut steps)).await?;
        }
        drop(held);
        for (at, launched, moved) in steps {
            self.move_launched_status(&mut picked[at]["launched"], moved).await;
            if picked[at]["launched"]["issueStatus"]["set"] == false
                && let Some(m) = picked[at]["launched"]["issueStatus"]["message"].as_str()
            {
                self.flow_event(&format!("{launched}, but its Status did not move: {m}"));
            }
        }
        let run = self.find_run(&run.id())?;
        let told = self.tell_map_started(&run, reused).await?;
        let mut out = json!({"run": run.summary(), "preview": preview, "optIn": [], "pick": {"picked": picked}});
        if !told.is_empty() {
            out["watchers"] = json!(told);
        }
        if reused {
            out["reused"] = json!(true);
        }
        Ok(out)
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

    pub(crate) fn plan_map_runs(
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
        let (mut out, mut used) = (Vec::new(), 0);
        for read in &reads.reads {
            let (seq, graph) = (&read.seq, &read.graph);
            let Some(run) = runs.iter().find(|r| r.seq == *seq && r.state == RunState::Active) else { continue };
            let Some(map) = run.map() else { continue };
            let unrouted = self.map_unrouted_in(graph, &map, run.project.as_deref(), &reads.projects);
            let snapshot =
                Snapshot { runs: &runs, open_links: &open_links, pending: &pending, unrouted: Some(&unrouted) };
            let (plan, _) = self.plan_map_in(graph, Some(run), run.slots, room, &snapshot, serialize);
            let approved = run.membership.as_deref() == Some(membership(&map, &graph.children).as_str());
            if read.last(run) && approved && read_in_full(graph, &map).is_ok() && settled(run, &plan, graph) {
                let mut done = run.clone();
                done.state = RunState::Done;
                done.updated_at = self.now();
                self.save_run(&done)?;
                self.flow_event(&format!(
                    "Flow run {} for {} is done: every child is delivered or dropped in Jira",
                    run.id(),
                    run.target
                ));
                continue;
            }
            room = room.saturating_sub(plan.start.len());
            used += plan.start.len();
            if !plan.start.is_empty() {
                let map_url = graph.url.clone().unwrap_or_else(|| browse(&map));
                out.push(MapPass { seq: *seq, map_url, start: plan.start, graph: graph.clone(), serialize, unrouted });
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

    async fn still_ready(&self, pass: &MapPass, e: &MapEntry, map: &JiraRef) -> Result<Vec<JiraRef>, String> {
        let read = match self.read_jira_for(&e.url, None).await {
            Ok(read) => read,
            Err(err) => return Err(format!("reading it from Jira before its launch failed: {err:#}")),
        };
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
            ));
        }
        let Some(blockers) = named_blockers(&read) else {
            return Err(format!(
                "{} names a blocker it can't resolve to one Jira issue, so a later pick plans it again",
                e.key
            ));
        };
        let inside: HashSet<JiraRef> = pass.graph.children.iter().map(|c| MapMember::of(c).id()).collect();
        let mut delivered = Vec::new();
        for blocker in blockers {
            if !inside.contains(&blocker) {
                return Err(format!(
                    "{} names {}, which is outside {}, so a later pick plans it again",
                    e.key, blocker.key, map.key
                ));
            }
            let subtask = pass
                .graph
                .children
                .iter()
                .find(|c| MapMember::of(c).id() == blocker)
                .is_some_and(|c| c.found.contains(&Evidence::Subtask));
            let settled = match self.read_jira_for(&browse(&blocker), None).await {
                Ok(b) => self.jira_outcome(&b) == Outcome::Delivered && names_only_parent(&b, map, subtask),
                Err(_) => false,
            };
            if !settled {
                return Err(format!("{} waits on {}, so a later pick plans it again", e.key, blocker.key));
            }
            delivered.push(ticket_ref(&blocker));
        }
        let ticketed = match self.store.open_links_and_pending() {
            Ok((open_links, pending)) => self.ticketed_jira(&open_links, &pending),
            Err(err) => return Err(format!("listing open tickets before its launch failed: {err:#}")),
        };
        if let Some(b) = delivered.iter().find(|b| ticketed.contains(b)) {
            return Err(format!(
                "{} waits on {} (done in Jira, its ticket still open), so a later pick plans it again",
                e.key, b.key
            ));
        }
        Ok(delivered)
    }

    pub(crate) async fn dispatch_maps<'a>(
        &'a self,
        passes: &[MapPass],
        picked: &mut Vec<Value>,
        steps: &mut Vec<(usize, String, Option<LaunchSteps<'a>>)>,
    ) -> Result<()> {
        for pass in passes {
            Box::pin(self.dispatch_map(pass, picked, steps)).await?;
        }
        Ok(())
    }

    async fn dispatch_map<'a>(
        &'a self,
        pass: &MapPass,
        picked: &mut Vec<Value>,
        steps: &mut Vec<(usize, String, Option<LaunchSteps<'a>>)>,
    ) -> Result<()> {
        for e in &pass.start {
            let Some(mut run) = self.flow_runs()?.into_iter().find(|r| r.seq == pass.seq) else { return Ok(()) };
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
            if run.state != RunState::Active {
                v["reason"] = json!(format!("flow run {} is no longer active", run.id()));
                picked.push(v);
                return Ok(());
            }
            let Some(map) = run.map() else { return Ok(()) };
            let id = ticket_ref(&JiraRef { site: e.site.clone(), key: e.key.clone() });
            let Some(at) = run.jira.iter().position(|m| m.id() == id) else {
                v["reason"] = json!(format!("{} is no longer in the run", e.key));
                picked.push(v);
                continue;
            };
            if run.jira[at].launched || run.jira[at].failed.is_some() {
                v["reason"] = json!("the run launched it already");
                picked.push(v);
                continue;
            }
            let blockers = match self.still_ready(pass, e, &map).await {
                Ok(blockers) => blockers,
                Err(why) => {
                    v["reason"] = json!(why);
                    picked.push(v);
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
            if run.jira.iter().filter(|m| ticketed.contains(&m.id())).count() >= run.slots {
                v["reason"] = json!("every slot of the run is in use");
                picked.push(v);
                return Ok(());
            }
            if let Some(full) = self.flow_cap_full()? {
                v["reason"] = json!(format!("no free ticket slot: {full}"));
                picked.push(v);
                return Ok(());
            }
            if !launching(self.config().flow.as_ref()) {
                v["reason"] = json!("flow.launch is off, so nothing launches");
                picked.push(v);
                return Ok(());
            }
            let members = run.jira.iter().map(MapMember::id).collect();
            let cap = RunCap { run: run.id(), members, slots: run.slots, blockers };
            let child_project = run.project.as_ref().filter(|_| same_jira_project(&map, &e.site, &e.key)).cloned();
            let pinned_project = child_project.clone();
            let exact_project = child_project.is_some();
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
            let prelaunch = Prelaunch::flow(None, None).within(cap).exact_project_id(exact_project);
            let failed = match Box::pin(self.launch_unlocked(args, prelaunch)).await {
                Ok((r, moved)) if r["ok"] == true => {
                    run.jira[at].launched = true;
                    run.updated_at = self.now();
                    self.save_run(&run)?;
                    let launched = format!("{by} launched {}", e.key);
                    self.flow_event(&launched);
                    v["launched"] = r;
                    steps.push((picked.len(), launched, moved));
                    None
                }
                Ok((r, _)) if r["pending"] == true => {
                    run.jira[at].launched = true;
                    run.updated_at = self.now();
                    self.save_run(&run)?;
                    self.flow_event(&format!(
                        "{by} sent {} to T3, which has not confirmed it yet, so the run counts it as launched",
                        e.key
                    ));
                    v["launched"] = r;
                    None
                }
                Ok((r, _)) if r["retryable"] == true || r["atCap"] == true => {
                    let why = r["error"].as_str().unwrap_or("transient launch failure").to_string();
                    self.flow_event(&format!("{by} deferred {} for retry: {why}", e.key));
                    v["launched"] = r;
                    None
                }
                _ if self.launch_taken(&e.url, None) => {
                    v["reason"] = json!("another launch of it is under way");
                    None
                }
                Ok((r, _)) if r["error"].as_str().is_some_and(|m| m.contains(CONFIG_MOVED)) => {
                    self.flow_event(&format!("{by} deferred {}: the config changed while it launched", e.key));
                    v["launched"] = r;
                    None
                }
                Ok((r, _)) if r["error"].as_str().is_some_and(is_routing_error) => {
                    let why = r["error"].as_str().unwrap_or("project routing failed");
                    self.flow_event(&format!("{by} deferred {} until its project routing resolves: {why}", e.key));
                    v["launched"] = r;
                    None
                }
                Ok((r, _)) => {
                    let why = r["error"].as_str().unwrap_or("launch failed").to_string();
                    v["launched"] = r;
                    if self.map_child_project_gone(&e.url, pinned_project.as_deref()).await {
                        self.flow_event(&format!("{by} deferred {} until its project routing resolves: {why}", e.key));
                        None
                    } else {
                        Some(why)
                    }
                }
                Err(err) => {
                    let why = format!("{err:#}");
                    v["error"] = json!(why);
                    if self.map_child_project_gone(&e.url, pinned_project.as_deref()).await {
                        self.flow_event(&format!("{by} deferred {} until its project routing resolves: {why}", e.key));
                        None
                    } else {
                        Some(why)
                    }
                }
            };
            if let Some(why) = failed {
                run.jira[at].failed = Some(why.clone());
                run.updated_at = self.now();
                self.save_run(&run)?;
                self.flow_event(&format!("{by} could not launch {}, so the run leaves it out: {why}", e.key));
            }
            picked.push(v);
        }
        Ok(())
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
