use std::collections::HashSet;

use anyhow::{Result, bail};
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::board::{CONFIG_MOVED, LaunchArgs, LaunchSteps, Own, Prelaunch, RunCap};
use crate::config::{FlowConfig, Launch};
use crate::flow_run::{FlowRun, RunState, RunTarget, plan_active_runs};
use crate::jira::{JiraRef, Verdict};
use crate::jira_map::{Evidence, JiraMapGraph, MapChild, Reading, named_blockers, names_only_parent};
use crate::map_preview::{
    MapEntry, MapInputs, MapPlan, Snapshot, browse, map_preview_of, membership, plan_map, ticket_ref,
};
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
    fn of(c: &MapChild) -> Self {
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

pub(crate) struct MapPass {
    seq: i64,
    map_url: String,
    start: Vec<MapEntry>,
    graph: JiraMapGraph,
    serialize: bool,
}

pub(crate) type MapReads = Vec<(i64, JiraMapGraph)>;

const MAP_READS_PER_PICK: std::time::Duration = std::time::Duration::from_secs(20);
const MAPS_AT_ONCE: usize = 4;

fn settled(run: &FlowRun, plan: &MapPlan, graph: &JiraMapGraph) -> bool {
    let closed: HashSet<JiraRef> = plan
        .skipped
        .iter()
        .filter(|e| e.reason == Some("closed"))
        .map(|e| ticket_ref(&JiraRef { site: e.site.clone(), key: e.key.clone() }))
        .collect();
    let children: HashSet<JiraRef> = graph.children.iter().map(|c| MapMember::of(c).id()).collect();
    run.jira.iter().map(MapMember::id).filter(|id| children.contains(id)).all(|id| closed.contains(&id))
}

fn read_in_full(graph: &JiraMapGraph, map: &JiraRef) -> Result<()> {
    let whole = |r: &Reading| r.verdict == Verdict::Complete && r.gaps.is_empty();
    if whole(&graph.read)
        && graph.search.as_ref().is_some_and(whole)
        && graph.gaps.is_empty()
        && graph.unsure.is_empty()
    {
        return Ok(());
    }
    bail!(
        "Jira map {} was not read in full, so its membership can't be confirmed and no run started; start it again \
         once Jira answers in full",
        map.key
    )
}

fn launching(cfg: Option<&FlowConfig>) -> bool {
    cfg.is_some_and(|c| c.queue_enabled() && c.launch != Launch::Off)
}

impl Wf {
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
        let graph = self.jira_map_graph(raw, None).await?;
        let Some(site) = graph.site.clone().filter(|_| graph.verdict != Verdict::Inaccessible) else {
            let why = graph.read.detail.as_deref().unwrap_or("Jira gave no answer");
            bail!("the Jira map {raw:?} could not be read: {why}");
        };
        let map = ticket_ref(&JiraRef { site, key: graph.key.clone() });
        Ok((graph, map))
    }

    pub(crate) async fn map_cap_free(
        &self,
        map: &JiraRef,
        runs: &[FlowRun],
        open_links: &[Link],
        pending: &[Pending],
    ) -> Result<usize> {
        let mut watch = self.run_watch()?;
        watch.maps.insert(map.clone());
        let counts = self.slot_counts_in(Own::default(), &watch, open_links, pending)?;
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
        let inputs = MapInputs { ticketed: &ticketed, in_run: &in_run, members, room, serialize };
        (plan_map(graph, inputs), room)
    }

    pub(crate) async fn map_start(&self, raw: &str, slots: Option<usize>, approved: Option<&str>) -> Result<Value> {
        let cfg = self.run_config()?;
        let slots = self.run_slots(&cfg, slots)?;
        let Some(approved) = approved.map(str::trim).filter(|m| !m.is_empty()) else {
            bail!(
                "a Jira map run starts only from its preview: pass the membership wf.flow.preview returned for \
                 {raw:?}"
            );
        };
        let before: Vec<(i64, u32)> =
            self.flow_runs()?.into_iter().filter(FlowRun::holds).map(|r| (r.seq, r.approvals)).collect();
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
            approvals: 0,
            slots,
            state: RunState::Active,
            started_at: now.clone(),
            updated_at: now.clone(),
        });
        let others: HashSet<JiraRef> = runs.iter().filter(|r| r.seq != run.seq).flat_map(FlowRun::held_jira).collect();
        let changed = run.approve(&graph, fingerprint, &others);
        if changed {
            run.updated_at = now;
        }
        let (open_links, pending) = self.store.open_links_and_pending()?;
        let cap_free = self.map_cap_free(&map, &runs, &open_links, &pending).await?;
        let snapshot = Snapshot { runs: &runs, open_links: &open_links, pending: &pending };
        let (plan, free) =
            self.plan_map_in(&graph, Some(&run), run.slots, cap_free, &snapshot, cfg.serialize_file_conflicts);
        if !reused && plan.start.is_empty() && plan.wait.is_empty() {
            let open: Vec<String> = plan
                .skipped
                .iter()
                .filter(|e| e.reason != Some("closed"))
                .map(|e| format!("{}: {}", e.key, e.why))
                .collect();
            let why = if open.is_empty() { "every child is done in Jira".to_string() } else { open.join("; ") };
            bail!("nothing to run: every child of {target} is skipped ({why})");
        }
        if !reused {
            run.seq = self.store.flow_run_add(&serde_json::to_string(&run)?)?;
            self.flow_event(&format!("Flow run {} started for {target}: {} children", run.id(), run.jira.len()));
        } else if changed {
            self.save_run(&run)?;
        }
        let map_url = graph.url.clone().unwrap_or_else(|| browse(&map));
        let pass = MapPass {
            seq: run.seq,
            map_url,
            start: plan.start.clone(),
            graph: graph.clone(),
            serialize: cfg.serialize_file_conflicts,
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
        let mut out = json!({"run": run.summary(), "preview": preview, "optIn": [], "pick": {"picked": picked}});
        if reused {
            out["reused"] = json!(true);
        }
        Ok(out)
    }

    pub(crate) async fn read_map_runs(&self) -> MapReads {
        let runs = match self.flow_runs() {
            Ok(runs) => runs,
            Err(e) => {
                tracing::warn!("flow: listing runs for their Jira maps failed: {e:#}");
                return Vec::new();
            }
        };
        let deadline = tokio::time::Instant::now() + MAP_READS_PER_PICK;
        let maps: Vec<(FlowRun, JiraRef)> = runs
            .into_iter()
            .filter(|r| r.state == RunState::Active)
            .filter_map(|r| r.map().map(|map| (r, map)))
            .collect();
        let mut reads: Vec<_> = stream::iter(maps.into_iter().enumerate())
            .map(|(at, (run, map))| async move {
                let read = tokio::time::timeout_at(deadline, self.read_map(&browse(&map))).await;
                (at, run, map, read)
            })
            .buffer_unordered(MAPS_AT_ONCE)
            .collect()
            .await;
        reads.sort_by_key(|(at, ..)| *at);
        let mut out = Vec::new();
        for (_, run, map, read) in reads {
            match read {
                Ok(Ok((graph, read))) if read == map => out.push((run.seq, graph)),
                Ok(Ok(_)) => {
                    tracing::warn!("flow: run {}'s Jira map {} now reads as another issue", run.id(), map.key)
                }
                Ok(Err(e)) => tracing::warn!("flow: run {} waits a pass: {e:#}", run.id()),
                Err(_) => tracing::warn!(
                    "flow: run {} waits a pass: reading its Jira map ran past the pick's deadline",
                    run.id()
                ),
            }
        }
        out
    }

    pub(crate) fn plan_map_runs(
        &self,
        reads: &MapReads,
        mut room: usize,
        serialize: bool,
    ) -> Result<(Vec<MapPass>, usize)> {
        if reads.is_empty() {
            return Ok((Vec::new(), 0));
        }
        let runs = self.flow_runs()?;
        let (open_links, pending) = self.store.open_links_and_pending()?;
        let snapshot = Snapshot { runs: &runs, open_links: &open_links, pending: &pending };
        let (mut out, mut used) = (Vec::new(), 0);
        for (seq, graph) in reads {
            let Some(run) = runs.iter().find(|r| r.seq == *seq && r.state == RunState::Active) else { continue };
            let Some(map) = run.map() else { continue };
            let (plan, _) = self.plan_map_in(graph, Some(run), run.slots, room, &snapshot, serialize);
            let approved = run.membership.as_deref() == Some(membership(&map, &graph.children).as_str());
            if approved && read_in_full(graph, &map).is_ok() && settled(run, &plan, graph) {
                let mut done = run.clone();
                done.state = RunState::Done;
                done.updated_at = self.now();
                self.save_run(&done)?;
                self.flow_event(&format!(
                    "Flow run {} for {} is done: every child is done in Jira",
                    run.id(),
                    run.target
                ));
                continue;
            }
            room = room.saturating_sub(plan.start.len());
            used += plan.start.len();
            if !plan.start.is_empty() {
                let map_url = graph.url.clone().unwrap_or_else(|| browse(&map));
                out.push(MapPass { seq: *seq, map_url, start: plan.start, graph: graph.clone(), serialize });
            }
        }
        Ok((out, used))
    }

    async fn still_ready(&self, pass: &MapPass, e: &MapEntry, map: &JiraRef) -> Option<String> {
        let read = match self.read_jira_for(&e.url, None).await {
            Ok(read) => read,
            Err(err) => return Some(format!("reading it from Jira before its launch failed: {err:#}")),
        };
        if read.verdict != Verdict::Complete {
            return Some("Jira gave no complete answer for it before its launch, so a later pick retries".into());
        }
        if read.done() {
            return Some("Done in Jira since the run planned it".into());
        }
        let subtask = pass
            .graph
            .children
            .iter()
            .find(|c| c.site == e.site && c.key == e.key)
            .is_some_and(|c| c.found.contains(&Evidence::Subtask));
        if !names_only_parent(&read, map, subtask) {
            return Some(format!(
                "{} no longer names {} as its only parent, so a later pick plans it again",
                e.key, map.key
            ));
        }
        let Some(blockers) = named_blockers(&read) else {
            return Some(format!(
                "{} names a blocker it can't resolve to one Jira issue, so a later pick plans it again",
                e.key
            ));
        };
        let inside: HashSet<JiraRef> = pass.graph.children.iter().map(|c| MapMember::of(c).id()).collect();
        for blocker in blockers {
            if !inside.contains(&blocker) {
                return Some(format!(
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
                Ok(b) => b.verdict == Verdict::Complete && b.done() && names_only_parent(&b, map, subtask),
                Err(_) => false,
            };
            if !settled {
                return Some(format!("{} waits on {}, so a later pick plans it again", e.key, blocker.key));
            }
        }
        None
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
            if let Some(why) = self.still_ready(pass, e, &map).await {
                v["reason"] = json!(why);
                picked.push(v);
                continue;
            }
            let runs = self.flow_runs()?;
            let (open_links, pending) = self.store.open_links_and_pending()?;
            let ticketed = self.ticketed_jira(&open_links, &pending);
            if ticketed.contains(&id) || self.launch_taken(&e.url, None) {
                v["reason"] = json!("another launch of it is under way");
                picked.push(v);
                continue;
            }
            let snapshot = Snapshot { runs: &runs, open_links: &open_links, pending: &pending };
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
            let cap = RunCap { run: run.id(), members: run.jira.iter().map(MapMember::id).collect(), slots: run.slots };
            let args = LaunchArgs {
                issue: e.url.clone(),
                parent_issue: Some(pass.map_url.clone()),
                part: None,
                project: None,
                title: e.title.clone().filter(|t| !t.trim().is_empty()),
                model: None,
                effort: None,
                profile: None,
                node: None,
                note: None,
            };
            let failed = match Box::pin(self.launch_unlocked(args, Prelaunch::flow(None, None).within(cap))).await {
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
                Ok((r, _)) => {
                    let why = r["error"].as_str().unwrap_or("launch failed").to_string();
                    v["launched"] = r;
                    Some(why)
                }
                Err(err) => {
                    v["error"] = json!(format!("{err:#}"));
                    Some(format!("{err:#}"))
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
}
