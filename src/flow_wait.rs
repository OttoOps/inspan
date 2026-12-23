use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use serde::Serialize;

use crate::board::{SlotCounts, capacity_of};
use crate::config::{FlowConfig, Launch};
use crate::flow::{
    BlockedIssue, CODE_DEP, FILE_CONFLICT, FlowIssue, FlowPick, FlowView, Graph, IssueRef, OpenPrBlock,
    format_open_pr_list, node_key, plan_picks,
};
use crate::flow_run::{
    FlowRun, RUN_CONFLICT_WHY, RUN_READY, RUN_RUNNING, RUN_STALLED, RUN_START, RunIssue, RunState, cycle_keys,
    plan_active_runs,
};
use crate::wf::Wf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum WaitKind {
    Starts,
    OfferNext,
    Offered,
    Manual,
    FlowFull,
    CapFull,
    Queued,
    Conflict,
    RunStarts,
    RunSlot,
    RunPaused,
    RunHeld,
    RunStalled,
    Blocker,
    PrStack,
    OpenPr,
    FileConflict,
    MoreBlockers,
    Unresolved,
    BlockedLabel,
    External,
    Cycle,
    Skipped,
    Launching,
    ParentHeld,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum WaitActor {
    Person,
    Planner,
    Work,
    Nobody,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum WaitHold {
    Enforced,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum WaitSetting {
    #[serde(rename = "flow.launch")]
    FlowLaunch,
    #[serde(rename = "flow.maxTickets")]
    FlowMaxTickets,
    #[serde(rename = "maxTicketsTotal")]
    MaxTicketsTotal,
    #[serde(rename = "maxActiveWork")]
    MaxActiveWork,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum WaitTarget {
    Card {
        id: String,
    },
    Issue {
        repo: String,
        number: u64,
        label: String,
        url: String,
    },
    Pr {
        repo: String,
        number: u64,
        url: String,
        draft: bool,
        author: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(test, ts(optional))]
        title: Option<String>,
    },
    Run {
        id: String,
        state: RunState,
    },
    Setting {
        key: WaitSetting,
    },
}

impl WaitTarget {
    fn issue(r: &IssueRef) -> Self {
        WaitTarget::Issue { repo: r.repo.clone(), number: r.number, label: r.label.clone(), url: r.url.clone() }
    }

    fn pr(p: &OpenPrBlock) -> Self {
        WaitTarget::Pr {
            repo: p.repo.clone(),
            number: p.number,
            url: p.url.clone(),
            draft: p.draft,
            author: p.author.clone(),
            title: p.title.clone(),
        }
    }

    fn of(i: &FlowIssue) -> Self {
        WaitTarget::Issue { repo: i.repo.clone(), number: i.number, label: i.label.clone(), url: i.url.clone() }
    }

    fn run(r: &FlowRun) -> Self {
        WaitTarget::Run { id: r.id(), state: r.state }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WaitReason {
    pub kind: WaitKind,
    pub actor: WaitActor,
    pub hold: WaitHold,
    pub next: String,
    pub targets: Vec<WaitTarget>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub advisory: Vec<WaitTarget>,
}

impl WaitReason {
    fn new(kind: WaitKind, actor: WaitActor, hold: WaitHold, next: impl Into<String>) -> Self {
        WaitReason { kind, actor, hold, next: next.into(), targets: Vec::new(), advisory: Vec::new() }
    }

    fn at(mut self, t: WaitTarget) -> Self {
        self.targets.push(t);
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SlotBudget {
    pub used: usize,
    pub cap: usize,
    pub free: usize,
}

impl SlotBudget {
    fn of(used: usize, cap: usize) -> Self {
        SlotBudget { used, cap, free: cap.saturating_sub(used) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CapacityHold {
    Flow,
    Tickets,
    Execution,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunBudget {
    pub id: String,
    pub state: RunState,
    pub slots: usize,
    pub busy: usize,
    pub free: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FlowCapacity {
    pub flow: SlotBudget,
    pub tickets: SlotBudget,
    pub execution: SlotBudget,
    pub room: usize,
    pub free: usize,
    pub held_by: Option<CapacityHold>,
    pub running_workers: usize,
    pub pending_launches: usize,
    pub watchers: usize,
    pub offers: usize,
    pub eligible: usize,
    pub runs: Vec<RunBudget>,
    #[cfg_attr(test, ts(type = "number"))]
    pub idle_release_minutes: u64,
}

pub(crate) struct WaitInputs<'a> {
    pub launch: Launch,
    pub runs: &'a [FlowRun],
    pub cards: &'a [(String, FlowPick)],
    pub room: usize,
    pub tickets_free: usize,
    pub binding: WaitSetting,
    pub idle_release: u64,
}

fn binding(tickets: SlotBudget, execution: SlotBudget) -> WaitSetting {
    if execution.free < tickets.free { WaitSetting::MaxActiveWork } else { WaitSetting::MaxTicketsTotal }
}

fn flow_free(view: &FlowView, room: usize) -> usize {
    view.max_tickets.saturating_sub(view.active).min(room)
}

fn capacity_hold(view: &FlowView, tickets: SlotBudget, execution: SlotBudget) -> Option<CapacityHold> {
    if !view.enabled {
        return None;
    }
    if view.active >= view.max_tickets {
        return Some(CapacityHold::Flow);
    }
    let room = tickets.free.min(execution.free);
    (room < view.max_tickets - view.active).then(|| match binding(tickets, execution) {
        WaitSetting::MaxActiveWork => CapacityHold::Execution,
        _ => CapacityHold::Tickets,
    })
}

fn idle_long_enough(idle_release: u64) -> Option<String> {
    let unit = if idle_release == 1 { "minute" } else { "minutes" };
    (idle_release > 0).then(|| format!("idle for {idle_release} {unit}"))
}

fn cap_full(key: WaitSetting, idle_release: u64) -> WaitReason {
    let next = match key {
        WaitSetting::MaxActiveWork => {
            let idle =
                idle_long_enough(idle_release).map(|idle| format!(", or a ticket stays {idle}")).unwrap_or_default();
            format!(
                "a worker or ticket anywhere on the board finishes or is paused{idle}: the execution slots (maxActiveWork) are full"
            )
        }
        _ => "a ticket anywhere on the board closes: the open ticket slots (maxTicketsTotal) are full".into(),
    };
    WaitReason::new(WaitKind::CapFull, WaitActor::Work, WaitHold::Enforced, next).at(WaitTarget::Setting { key })
}

fn no_room(view: &FlowView, w: &WaitInputs<'_>) -> Option<WaitReason> {
    if view.active >= view.max_tickets {
        let over = view.active - view.max_tickets;
        let idle = idle_long_enough(w.idle_release);
        let frees = match (over, idle) {
            (0, Some(idle)) => format!("a flow ticket finishes, is paused or stays {idle}"),
            (0, None) => "a flow ticket finishes or is paused".into(),
            (_, Some(idle)) => format!("{} flow tickets finish, are paused or stay {idle}", over + 1),
            (_, None) => format!("{} flow tickets finish or are paused", over + 1),
        };
        return Some(
            WaitReason::new(
                WaitKind::FlowFull,
                WaitActor::Work,
                WaitHold::Enforced,
                format!("{frees}: {} of {} flow slots are in use", view.active, view.max_tickets),
            )
            .at(WaitTarget::Setting { key: WaitSetting::FlowMaxTickets }),
        );
    }
    (w.room == 0).then(|| cap_full(w.binding, w.idle_release))
}

fn conflict_peer<'a>(
    k: &str,
    chosen: &'a HashSet<String>,
    adj: Option<&BTreeMap<String, HashSet<String>>>,
) -> Option<&'a String> {
    let peers = adj?.get(k)?;
    chosen.iter().filter(|c| peers.contains(*c)).min()
}

fn conflict(view: &FlowView, peer: &str, offers: &HashMap<String, String>) -> WaitReason {
    if let Some(id) = offers.get(peer) {
        return WaitReason::new(
            WaitKind::Conflict,
            WaitActor::Person,
            WaitHold::Enforced,
            format!("a person answers launch card {id}, whose issue changes the same files"),
        )
        .at(WaitTarget::Card { id: id.clone() });
    }
    let r = WaitReason::new(
        WaitKind::Conflict,
        WaitActor::Planner,
        WaitHold::Enforced,
        "the planner launches it after the issue that changes the same files",
    );
    match view.queue.iter().find(|i| node_key(&i.repo, i.number) == peer) {
        Some(i) => r.at(WaitTarget::of(i)),
        None => r,
    }
}

#[derive(Default)]
struct MapAhead {
    children: usize,
    runs: Vec<WaitTarget>,
}

impl MapAhead {
    fn of(view: &FlowView) -> Self {
        let mut out = MapAhead { children: 0, runs: Vec::new() };
        for r in &view.runs {
            let n = r.map.iter().flat_map(|m| &m.children).filter(|c| c.status == RUN_START).count();
            if n > 0 {
                out.children += n;
                out.runs.push(WaitTarget::Run { id: r.id.clone(), state: r.state });
            }
        }
        out
    }
}

fn queued_behind(ahead: &[WaitTarget], maps: &MapAhead) -> WaitReason {
    let n = ahead.len();
    let m = maps.children;
    let who = match (n, m) {
        (_, 0) => format!(
            "the {n} {} ahead of it take{}",
            if n == 1 { "issue" } else { "issues" },
            if n == 1 { "s" } else { "" }
        ),
        (0, _) => format!(
            "the {m} Jira map {} the next pass starts take{}",
            if m == 1 { "child" } else { "children" },
            if m == 1 { "s" } else { "" }
        ),
        _ => format!(
            "the {n} {} ahead of it and the {m} Jira map {} the next pass starts take",
            if n == 1 { "issue" } else { "issues" },
            if m == 1 { "child" } else { "children" }
        ),
    };
    WaitReason {
        targets: ahead.iter().chain(&maps.runs).cloned().collect(),
        ..WaitReason::new(
            WaitKind::Queued,
            WaitActor::Work,
            WaitHold::Enforced,
            format!("{who} the free slots first, then the next slot that opens"),
        )
    }
}

fn run_slot(run: &FlowRun, busy: usize, starts: &[WaitTarget]) -> WaitReason {
    let more = match starts.len() {
        0 => String::new(),
        n => format!(" and the next pass launches {n} more into it"),
    };
    let mut targets = vec![WaitTarget::run(run)];
    targets.extend_from_slice(starts);
    WaitReason {
        targets,
        ..WaitReason::new(
            WaitKind::RunSlot,
            WaitActor::Work,
            WaitHold::Enforced,
            format!("one of the run's tickets finishes: run {} uses {busy} of its {} slots{more}", run.id(), run.slots),
        )
    }
}

fn issue_of(m: &RunIssue) -> WaitTarget {
    WaitTarget::Issue { repo: m.repo.clone(), number: m.number, label: m.label.clone(), url: m.url.clone() }
}

fn held_by_run(run: &FlowRun) -> WaitReason {
    let r = match run.state {
        RunState::Paused => WaitReason::new(
            WaitKind::RunPaused,
            WaitActor::Person,
            WaitHold::Enforced,
            format!("a person resumes run {}, which holds it", run.id()),
        ),
        RunState::Cancelled => WaitReason::new(
            WaitKind::RunHeld,
            WaitActor::Person,
            WaitHold::Enforced,
            format!("a person cancels run {} again, so it takes off the flow opt-in it could not remove", run.id()),
        ),
        _ => WaitReason::new(
            WaitKind::RunHeld,
            WaitActor::Work,
            WaitHold::Enforced,
            format!("run {} ends: it holds this epic for as long as it runs", run.id()),
        ),
    };
    r.at(WaitTarget::run(run))
}

fn ready_waits(view: &FlowView, w: &WaitInputs<'_>) -> HashMap<String, WaitReason> {
    let maps = MapAhead::of(view);
    let mapped = maps.children;
    let mut out = HashMap::new();
    let adj = view.conflicts.as_ref();
    let queued: HashSet<String> = view.queue.iter().map(|i| node_key(&i.repo, i.number)).collect();
    if w.launch == Launch::Off {
        for k in queued {
            let r = if w.tickets_free == 0 {
                WaitReason::new(
                    WaitKind::CapFull,
                    WaitActor::Work,
                    WaitHold::Enforced,
                    "a ticket anywhere on the board closes, then a person can launch it from Plan work: the open ticket slots (maxTicketsTotal) are full",
                )
                .at(WaitTarget::Setting { key: WaitSetting::MaxTicketsTotal })
            } else {
                WaitReason::new(
                    WaitKind::Manual,
                    WaitActor::Person,
                    WaitHold::Enforced,
                    "a person launches it from Plan work: flow.launch is off, so nothing starts on its own",
                )
                .at(WaitTarget::Setting { key: WaitSetting::FlowLaunch })
            };
            out.insert(k, r);
        }
        return out;
    }
    let mut holder: HashMap<String, &FlowRun> = HashMap::new();
    for run in w.runs.iter().filter(|r| r.holds()).chain(w.runs.iter().filter(|r| !r.holds())) {
        for k in run.held_keys() {
            holder.entry(k).or_insert(run);
        }
    }
    let none = HashMap::new();
    let mut chosen = HashSet::new();
    let active = plan_active_runs(w.runs, view, w.room, usize::MAX, adj, &mut chosen);
    let run_ahead: Vec<WaitTarget> =
        active.plans.iter().flat_map(|(_, p)| p.start.iter().map(WaitTarget::of)).collect();
    for (run, plan) in &active.plans {
        let busy = plan.entries.iter().filter(|e| e.status == RUN_RUNNING).count();
        let starts: Vec<WaitTarget> = plan.start.iter().map(WaitTarget::of).collect();
        for e in &plan.entries {
            let k = e.issue.key();
            if !queued.contains(&k) {
                continue;
            }
            let reason = match e.status {
                RUN_START => WaitReason::new(
                    WaitKind::RunStarts,
                    WaitActor::Planner,
                    WaitHold::None,
                    format!("the next flow pass launches it in run {} while a slot stays free", run.id()),
                )
                .at(WaitTarget::run(run)),
                RUN_READY if e.why == RUN_CONFLICT_WHY => {
                    conflict(view, conflict_peer(&k, &chosen, adj).map_or("", String::as_str), &none)
                        .at(WaitTarget::run(run))
                }
                RUN_READY if busy + plan.start.len() < run.slots => if w.room == 0 {
                    cap_full(w.binding, w.idle_release)
                } else {
                    queued_behind(&run_ahead, &MapAhead::default())
                }
                .at(WaitTarget::run(run)),
                RUN_READY => run_slot(run, busy, &starts),
                _ => continue,
            };
            out.insert(k, reason);
        }
    }
    for i in &view.queue {
        let k = node_key(&i.repo, i.number);
        if out.contains_key(&k) {
            continue;
        }
        if let Some(run) = holder.get(&k) {
            out.insert(k, held_by_run(run));
        }
    }
    let mut queue = Vec::new();
    for i in &view.queue {
        let k = node_key(&i.repo, i.number);
        if holder.contains_key(&k) {
            continue;
        }
        if let Some(peer) = conflict_peer(&k, &chosen, adj) {
            out.insert(k, conflict(view, peer, &none));
            continue;
        }
        queue.push(i.clone());
    }
    let free =
        flow_free(view, w.room).saturating_sub(run_ahead.len() + mapped).min(active.cap_free.saturating_sub(mapped));
    let plan = plan_picks(w.launch, &queue, w.cards, free, None, adj);
    let offers: HashMap<String, String> =
        plan.offered.iter().map(|(p, id)| (node_key(&p.repo, p.number), id.clone())).collect();
    let mut taken: HashSet<String> = HashSet::new();
    let mut held_cards: Vec<WaitTarget> = Vec::new();
    let mut ahead = run_ahead;
    for (p, id) in &plan.offered {
        let k = node_key(&p.repo, p.number);
        taken.insert(k.clone());
        held_cards.push(WaitTarget::Card { id: id.clone() });
        out.insert(
            k,
            WaitReason::new(
                WaitKind::Offered,
                WaitActor::Person,
                WaitHold::Enforced,
                format!("a person answers launch card {id}: it holds a free flow slot"),
            )
            .at(WaitTarget::Card { id: id.clone() }),
        );
    }
    for i in &plan.picks {
        let k = node_key(&i.repo, i.number);
        taken.insert(k.clone());
        ahead.push(WaitTarget::of(i));
        let reason = match w.launch {
            Launch::Auto => WaitReason::new(
                WaitKind::Starts,
                WaitActor::Planner,
                WaitHold::None,
                "the next flow pass launches it while a slot stays free",
            ),
            _ => WaitReason::new(
                WaitKind::OfferNext,
                WaitActor::Planner,
                WaitHold::None,
                "the next flow pass offers it on a launch card while a slot stays free",
            ),
        };
        out.insert(k, reason.at(WaitTarget::of(i)));
    }
    for i in &queue {
        let k = node_key(&i.repo, i.number);
        if out.contains_key(&k) {
            continue;
        }
        if let Some(peer) = conflict_peer(&k, &taken, adj) {
            out.insert(k, conflict(view, peer, &offers));
            continue;
        }
        let reason = no_room(view, w).unwrap_or_else(|| {
            if held_cards.is_empty() {
                queued_behind(&ahead, &maps)
            } else {
                let ids = plan.offered.iter().map(|(_, id)| id.as_str()).collect::<Vec<_>>().join(", ");
                let issues = |n: usize| if n == 1 { "issue" } else { "issues" };
                let children = |m: usize| if m == 1 { "child" } else { "children" };
                let others = match (ahead.len(), maps.children) {
                    (0, 0) => None,
                    (n, 0) => Some(format!("one of the {n} {} ahead of it launches and finishes", issues(n))),
                    (0, m) => Some(format!("one of the {m} Jira map {} the next pass starts finishes", children(m))),
                    (n, m) => Some(format!(
                        "one of the {n} {} ahead of it or the {m} Jira map {} the next pass starts launches and finishes",
                        issues(n),
                        children(m)
                    )),
                };
                let skip = match plan.offered.len() {
                    1 => format!("a person skips launch card {ids}, or the ticket it launches finishes"),
                    _ => format!("a person skips one of launch cards {ids}, or a ticket one of them launches finishes"),
                };
                let next = match others {
                    None if plan.offered.len() == 1 => format!("{skip}: the card holds the free flow slots"),
                    None => format!("{skip}: the cards hold the free flow slots"),
                    Some(o) => format!("{skip}, or {o}: together they hold the free flow slots"),
                };
                WaitReason {
                    targets: held_cards.iter().chain(&ahead).chain(&maps.runs).cloned().collect(),
                    ..WaitReason::new(WaitKind::Queued, WaitActor::Person, WaitHold::Enforced, next)
                }
            }
        });
        out.insert(k, reason);
    }
    out
}

fn stalled_waits(view: &FlowView) -> HashMap<String, WaitReason> {
    let mut out = HashMap::new();
    for r in view.runs.iter().filter(|r| matches!(r.state, RunState::Active | RunState::Paused)) {
        for e in r.members.iter().filter(|e| e.status == RUN_STALLED) {
            out.entry(e.issue.key()).or_insert_with(|| {
                WaitReason::new(
                    WaitKind::RunStalled,
                    WaitActor::Person,
                    WaitHold::Enforced,
                    "a person closes the issue or launches it again: its ticket closed while the issue is still open",
                )
                .at(issue_of(&e.issue))
                .at(WaitTarget::Run { id: r.id.clone(), state: r.state })
            });
        }
    }
    out
}

fn blocked_wait(b: &BlockedIssue, cycles: &HashSet<String>) -> WaitReason {
    let key = node_key(&b.issue.repo, b.issue.number);
    let native: Vec<&IssueRef> =
        b.blockers.iter().filter(|r| !b.stacked.contains(&node_key(&r.repo, r.number))).collect();
    let mut targets: Vec<WaitTarget> = b.blockers.iter().map(WaitTarget::issue).collect();
    for c in &b.file_conflicts {
        targets.push(WaitTarget::Issue {
            repo: c.repo.clone(),
            number: c.number,
            label: c.label.clone(),
            url: c.url.clone(),
        });
    }
    let own = WaitTarget::of(&b.issue);
    if b.external {
        WaitReason::new(
            WaitKind::External,
            WaitActor::Person,
            WaitHold::Enforced,
            "the outside work finishes, then a person removes the blocked: external label",
        )
        .at(own)
    } else if cycles.contains(&key) {
        WaitReason {
            targets,
            ..WaitReason::new(
                WaitKind::Cycle,
                WaitActor::Person,
                WaitHold::Enforced,
                "a person breaks the dependency cycle it is in",
            )
        }
    } else if !native.is_empty() {
        let labels: Vec<&str> = native.iter().map(|r| r.label.as_str()).collect();
        WaitReason {
            targets,
            ..WaitReason::new(
                WaitKind::Blocker,
                WaitActor::Work,
                WaitHold::Enforced,
                format!("{} close{}", labels.join(", "), if labels.len() == 1 { "s" } else { "" }),
            )
        }
    } else if !b.pr_stack.is_empty() {
        let labels: Vec<&str> = b.pr_stack.iter().map(|p| p.label.as_str()).collect();
        WaitReason {
            targets,
            ..WaitReason::new(
                WaitKind::PrStack,
                WaitActor::Work,
                WaitHold::Enforced,
                format!("the pull request or part it stacks on lands: {}", labels.join(", ")),
            )
        }
    } else if !b.open_prs.is_empty() {
        let verb = if b.open_prs.len() == 1 { "is" } else { "are" };
        let pr_targets: Vec<WaitTarget> = b.open_prs.iter().map(WaitTarget::pr).collect();
        WaitReason {
            targets: pr_targets,
            ..WaitReason::new(
                WaitKind::OpenPr,
                WaitActor::Person,
                WaitHold::Enforced,
                format!("{} {verb} merged or closed", format_open_pr_list(&b.issue.repo, &b.open_prs, false)),
            )
        }
    } else if !b.file_conflicts.is_empty() {
        let labels: Vec<&str> = b.file_conflicts.iter().map(|c| c.label.as_str()).collect();
        WaitReason {
            targets,
            ..WaitReason::new(
                WaitKind::FileConflict,
                WaitActor::Work,
                WaitHold::Enforced,
                format!("the running ticket that changes the same files finishes: {}", labels.join(", ")),
            )
        }
    } else if b.more_blockers {
        WaitReason::new(
            WaitKind::MoreBlockers,
            WaitActor::Work,
            WaitHold::Enforced,
            "the blockers past the first 100 close",
        )
        .at(own)
    } else if !b.unresolved.is_empty() {
        WaitReason::new(
            WaitKind::Unresolved,
            WaitActor::Person,
            WaitHold::Enforced,
            format!("a person fixes the blocker reference it cannot resolve: {}", b.unresolved.join(", ")),
        )
        .at(own)
    } else {
        WaitReason::new(
            WaitKind::BlockedLabel,
            WaitActor::Person,
            WaitHold::Enforced,
            "a person removes the blocked label",
        )
        .at(own)
    }
}

fn skipped_wait(i: &FlowIssue) -> WaitReason {
    WaitReason::new(
        WaitKind::Skipped,
        WaitActor::Person,
        WaitHold::Enforced,
        "its labels or blockers change, or a person launches it from Plan work",
    )
    .at(WaitTarget::of(i))
}

fn advisory_of(g: &Graph, serialize: bool) -> HashMap<String, Vec<WaitTarget>> {
    let nodes: HashMap<&str, &crate::flow::GraphNode> = g.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut out: HashMap<String, Vec<WaitTarget>> = HashMap::new();
    let target = |id: &str| {
        nodes.get(id).map(|n| WaitTarget::Issue {
            repo: n.repo.clone(),
            number: n.number,
            label: n.label.clone(),
            url: n.url.clone(),
        })
    };
    for e in &g.edges {
        let advisory = e.kind == CODE_DEP || (e.kind == FILE_CONFLICT && !serialize);
        if !advisory {
            continue;
        }
        let ends = [(&e.from, &e.to), (&e.to, &e.from)];
        let ends = if e.kind == FILE_CONFLICT { &ends[..] } else { &ends[..1] };
        for (me, peer) in ends {
            let (Some(n), Some(t)) = (nodes.get(me.as_str()), target(peer)) else { continue };
            let list = out.entry(node_key(&n.repo, n.number)).or_default();
            if !list.contains(&t) {
                list.push(t);
            }
        }
    }
    out
}

fn launching_wait(i: &FlowIssue) -> WaitReason {
    WaitReason::new(WaitKind::Launching, WaitActor::Nobody, WaitHold::None, "its launch is under way")
        .at(WaitTarget::of(i))
}

fn parent_held(i: &FlowIssue) -> WaitReason {
    let r = WaitReason::new(
        WaitKind::ParentHeld,
        WaitActor::Work,
        WaitHold::Enforced,
        format!(
            "the ticket for its parent {} closes: the flow holds sub-issues while their parent has a ticket or a launch under way",
            i.parent.as_ref().map_or("issue", |p| p.label.as_str())
        ),
    );
    match &i.parent {
        Some(p) => r.at(WaitTarget::issue(p)),
        None => r,
    }
}

pub(crate) struct Waits {
    ready: HashMap<String, WaitReason>,
    stalled: HashMap<String, WaitReason>,
    moved: HashMap<String, WaitReason>,
}

impl Waits {
    pub(crate) fn of(view: &FlowView, plan: &FlowView, w: &WaitInputs<'_>) -> Self {
        let planned: HashSet<String> = plan.queue.iter().map(|i| node_key(&i.repo, i.number)).collect();
        let cycles = cycle_keys(plan);
        let mut moved = HashMap::new();
        for i in view.queue.iter().filter(|i| !planned.contains(&node_key(&i.repo, i.number))) {
            let k = node_key(&i.repo, i.number);
            let same = |j: &FlowIssue| node_key(&j.repo, j.number) == k;
            let r = if let Some(b) = plan.blocked.iter().find(|b| same(&b.issue)) {
                blocked_wait(b, &cycles)
            } else if let Some(j) = plan.skipped.iter().find(|j| same(j)) {
                skipped_wait(j)
            } else if plan.parent_held.contains_key(&k) {
                parent_held(i)
            } else {
                continue;
            };
            moved.insert(k, r);
        }
        Waits { ready: ready_waits(plan, w), stalled: stalled_waits(plan), moved }
    }
}

pub(crate) fn explain(view: &mut FlowView, waits: Waits, launching: &HashSet<String>, serialize: bool) {
    if !view.enabled {
        return;
    }
    let Waits { mut ready, mut stalled, mut moved } = waits;
    let cycles = cycle_keys(view);
    let mut advisory = view.graph.as_ref().map(|g| advisory_of(g, serialize)).unwrap_or_default();
    let mut with = |i: &mut FlowIssue, r: WaitReason| {
        let mut r = r;
        r.advisory = advisory.remove(&node_key(&i.repo, i.number)).unwrap_or_default();
        r.advisory.retain(|t| !r.targets.contains(t));
        i.wait = Some(r);
    };
    for b in &mut view.blocked {
        let r = stalled.remove(&node_key(&b.issue.repo, b.issue.number)).unwrap_or_else(|| blocked_wait(b, &cycles));
        with(&mut b.issue, r);
    }
    for i in &mut view.skipped {
        let r = stalled.remove(&node_key(&i.repo, i.number)).unwrap_or_else(|| skipped_wait(i));
        with(i, r);
    }
    for i in &mut view.queue {
        let k = node_key(&i.repo, i.number);
        let r = if launching.contains(&k) {
            launching_wait(i)
        } else {
            stalled.remove(&k).or_else(|| ready.remove(&k)).or_else(|| moved.remove(&k)).unwrap_or_else(|| {
                WaitReason::new(WaitKind::Queued, WaitActor::Work, WaitHold::Enforced, "a flow slot opens")
            })
        };
        with(i, r);
    }
}

fn run_budgets(view: &FlowView, runs: &[FlowRun]) -> Vec<RunBudget> {
    let busy_of =
        |id: &str| view.runs.iter().find(|r| r.id == id).map_or(0, |r| r.progress.running + r.progress.blocked);
    runs.iter()
        .filter(|r| r.holds())
        .map(|r| {
            let busy = busy_of(&r.id());
            RunBudget { id: r.id(), state: r.state, slots: r.slots, busy, free: r.slots.saturating_sub(busy) }
        })
        .collect()
}

pub(crate) struct Counts {
    pub slots: SlotCounts,
    pub tickets_cap: usize,
    pub execution_cap: usize,
    pub running_workers: usize,
    pub idle_release: u64,
}

pub(crate) fn capacity(view: &FlowView, c: &Counts, runs: &[FlowRun], offers: usize) -> FlowCapacity {
    let tickets = SlotBudget::of(c.slots.open, c.tickets_cap);
    let execution = SlotBudget::of(c.slots.active, c.execution_cap);
    let held: HashSet<String> = runs.iter().flat_map(FlowRun::held_keys).collect();
    let eligible = match view.launch {
        Some(Launch::Off) | None => 0,
        Some(_) => view.queue.iter().filter(|i| !held.contains(&node_key(&i.repo, i.number))).count(),
    };
    FlowCapacity {
        flow: SlotBudget::of(view.active, view.max_tickets),
        tickets,
        execution,
        room: tickets.free.min(execution.free),
        free: flow_free(view, tickets.free.min(execution.free)),
        held_by: capacity_hold(view, tickets, execution),
        running_workers: c.running_workers,
        pending_launches: c.slots.launching,
        watchers: c.slots.watchers,
        offers,
        eligible,
        runs: if view.enabled { run_budgets(view, runs) } else { Vec::new() },
        idle_release_minutes: c.idle_release,
    }
}

impl Wf {
    pub(crate) fn explain_flow(&self, view: &mut FlowView) -> Result<()> {
        let config = self.config();
        let runs = self.flow_runs()?;
        let mut launching = HashSet::new();
        let mut unconfirmed = HashSet::new();
        let mut cards: Vec<(String, FlowPick)> = Vec::new();
        for (c, p) in self.flow_cards()? {
            if self.flow_card_claim(c.seq).is_some() {
                launching.insert(node_key(&p.repo, p.number));
            } else {
                cards.push((c.id, p));
            }
        }
        for i in &view.queue {
            match self.launch_deferral(&i.url, i.node.as_deref()) {
                Some(crate::board::UNCONFIRMED_HOLD) => unconfirmed.insert(node_key(&i.repo, i.number)),
                Some(_) => launching.insert(node_key(&i.repo, i.number)),
                None => false,
            };
        }
        let slots = self.slot_counts()?;
        let tree = self.tree()?;
        let board = capacity_of(slots, config.max_tickets_total, config.active_work_cap(), &tree, &self.cards()?);
        let counts = Counts {
            slots,
            tickets_cap: config.max_tickets_total,
            execution_cap: config.active_work_cap(),
            running_workers: board.active_running_workers,
            idle_release: config.idle_release_minutes(),
        };
        let offers = match view.launch {
            Some(Launch::Ask) => cards.len(),
            _ => 0,
        };
        let planning = view.planning.take();
        let plan: &FlowView = planning.as_deref().unwrap_or(view);
        let cap = capacity(plan, &counts, &runs, offers);
        let waits = plan.launch.map(|launch| {
            let inputs = WaitInputs {
                launch,
                runs: &runs,
                cards: &cards,
                room: cap.room,
                tickets_free: cap.tickets.free,
                binding: binding(cap.tickets, cap.execution),
                idle_release: counts.idle_release,
            };
            Waits::of(view, plan, &inputs)
        });
        if let Some(waits) = waits {
            let serialize = config.flow.as_ref().is_some_and(|f: &FlowConfig| f.serialize_file_conflicts);
            explain(view, waits, &launching, serialize);
        }
        for i in view.queue.iter_mut().filter(|i| unconfirmed.contains(&node_key(&i.repo, i.number))) {
            if let Some(w) = i.wait.as_mut().filter(|w| w.hold == WaitHold::None) {
                w.hold = WaitHold::Enforced;
                w.next = "GitHub confirms that the board does not already hold it".into();
            }
        }
        view.capacity = Some(cap);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::PrStackBlock;
    use serde_json::json;

    const W: &str = "acme/widgets";

    fn view(launch: Launch, max: usize, numbers: &[u64]) -> FlowView {
        FlowView {
            enabled: true,
            launch: Some(launch),
            max_tickets: max,
            max_tickets_total: 8,
            active: 0,
            free: max,
            running: Vec::new(),
            queue: numbers.iter().map(|n| issue(W, *n)).collect(),
            blocked: Vec::new(),
            skipped: Vec::new(),
            runs: Vec::new(),
            parent_held: HashMap::new(),
            held_blockers: Vec::new(),
            stalled: HashMap::new(),
            conflicts: None,
            planning: None,
            capacity: None,
            graph: None,
            rollups: crate::flow_rollup::FlowRollups::default(),
        }
    }

    fn lane_run(members: &[u64], slots: usize) -> FlowRun {
        let members: Vec<_> = members
            .iter()
            .map(|n| {
                let i = issue(W, *n);
                json!({"id": format!("I_{n}"), "repo": W, "number": n, "label": i.label, "url": i.url, "title": ""})
            })
            .collect();
        let mut run: FlowRun = serde_json::from_value(json!({
            "target": {"kind": "lane", "lane": "alpha"}, "members": members, "slots": slots,
            "state": "active", "startedAt": "", "updatedAt": "",
        }))
        .unwrap();
        run.seq = 1;
        run
    }

    fn inputs<'a>(launch: Launch, runs: &'a [FlowRun], cards: &'a [(String, FlowPick)], room: usize) -> WaitInputs<'a> {
        let binding = WaitSetting::MaxTicketsTotal;
        WaitInputs { launch, runs, cards, room, tickets_free: room, binding, idle_release: 0 }
    }

    fn waits_of(view: &mut FlowView, w: &WaitInputs<'_>, launching: &HashSet<String>) -> HashMap<u64, WaitReason> {
        let planning = view.planning.take();
        let waits = Waits::of(view, planning.as_deref().unwrap_or(view), w);
        explain(view, waits, launching, false);
        view.queue.iter().map(|i| (i.number, i.wait.clone().unwrap())).collect()
    }

    fn with_claim(v: &mut FlowView, n: u64) {
        let mut plan = v.clone();
        plan.queue.retain(|i| i.number != n);
        plan.blocked.retain(|b| b.issue.number != n);
        let i = issue(W, n);
        plan.running.push(crate::flow::FlowTicket {
            label: i.label,
            repo: i.repo,
            number: n,
            url: i.url,
            thread: None,
            link: None,
            node: None,
            uncounted: None,
        });
        plan.active += 1;
        v.planning = Some(Box::new(plan));
    }

    fn run_target(run: &FlowRun) -> WaitTarget {
        WaitTarget::run(run)
    }

    #[test]
    fn run_starts_that_take_the_free_room_are_named_by_the_work_queued_behind_them() {
        let mut v = view(Launch::Auto, 2, &[1, 2, 3]);
        let runs = [lane_run(&[1, 2], 2)];

        let w = waits_of(&mut v, &inputs(Launch::Auto, &runs, &[], 1), &HashSet::new());

        assert_eq!(w[&1].kind, WaitKind::RunStarts);
        assert_eq!((w[&2].kind, w[&2].actor), (WaitKind::Queued, WaitActor::Work), "{:?}", w[&2]);
        assert_eq!(w[&2].targets, [WaitTarget::of(&issue(W, 1)), run_target(&runs[0])]);
        assert_eq!((w[&3].kind, &w[&3].targets), (WaitKind::Queued, &vec![WaitTarget::of(&issue(W, 1))]));
    }

    fn map_starting(id: &str) -> crate::flow_run::RunView {
        let child = crate::map_run::RunChild {
            site: "jira.acme.example".into(),
            key: "PROJ-2".into(),
            url: "https://jira.acme.example/browse/PROJ-2".into(),
            title: None,
            status: RUN_START,
            reason: None,
            on: Vec::new(),
            why: "Launches at the next pick".into(),
            ticket: None,
        };
        crate::flow_run::RunView {
            id: id.into(),
            target: crate::flow_run::RunTarget::Map { site: "jira.acme.example".into(), key: "PROJ-1".into() },
            slots: 1,
            state: RunState::Active,
            started_at: String::new(),
            updated_at: String::new(),
            progress: Default::default(),
            members: Vec::new(),
            nested: Vec::new(),
            held: Vec::new(),
            epic_node: None,
            map: Some(crate::map_run::RunMap {
                url: "https://jira.acme.example/browse/PROJ-1".into(),
                title: None,
                watchers: Vec::new(),
                children: vec![child],
            }),
        }
    }

    #[test]
    fn a_map_child_the_next_pass_starts_takes_its_free_room_from_the_queue() {
        let mut v = view(Launch::Auto, 2, &[1]);
        v.runs.push(map_starting("run-1"));

        let w = waits_of(&mut v, &inputs(Launch::Auto, &[], &[], 1), &HashSet::new());

        assert_eq!(w[&1].kind, WaitKind::Queued, "{:?}", w[&1]);
        assert_eq!(w[&1].targets, [WaitTarget::Run { id: "run-1".into(), state: RunState::Active }]);
        assert!(
            w[&1].next.starts_with("the 1 Jira map child the next pass starts takes the free slots first"),
            "{}",
            w[&1].next
        );
    }

    #[test]
    fn the_map_children_that_take_free_room_come_from_the_view_that_counts_launches() {
        let mut v = view(Launch::Auto, 2, &[1]);
        let mut plan = v.clone();
        plan.runs.push(map_starting("run-1"));
        v.planning = Some(Box::new(plan));

        let w = waits_of(&mut v, &inputs(Launch::Auto, &[], &[], 1), &HashSet::new());

        assert_eq!(w[&1].kind, WaitKind::Queued, "{:?}", w[&1]);
    }

    #[test]
    fn a_map_run_shows_the_children_the_view_that_counts_launches_starts() {
        let mut v = view(Launch::Auto, 2, &[1]);
        let mut shown = map_starting("run-1");
        let child = &mut shown.map.as_mut().unwrap().children[0];
        child.status = RUN_READY;
        child.why = "Ready, but the next pick has no ticket slot left for it".into();
        v.runs.push(shown);
        let mut plan = v.clone();
        plan.runs = vec![map_starting("run-1")];

        crate::map_run::map_rows_from(&mut v, &plan);

        assert_eq!(v.runs[0].map.as_ref().unwrap().children[0].status, RUN_START);
    }

    #[test]
    fn every_map_row_comes_from_the_view_that_counts_launches_so_one_slot_is_promised_once() {
        let mut v = view(Launch::Auto, 2, &[1]);
        let mut older = map_starting("run-1");
        older.updated_at = "2026-12-01T00:00:02Z".into();
        let mut younger = map_starting("run-2");
        younger.map.as_mut().unwrap().children[0].status = RUN_READY;
        v.runs = vec![older, younger];
        let mut plan = v.clone();
        let mut paused = map_starting("run-1");
        paused.state = RunState::Paused;
        paused.map.as_mut().unwrap().children[0].status = RUN_READY;
        let mut created = map_starting("run-3");
        created.map.as_mut().unwrap().children[0].status = RUN_READY;
        plan.runs = vec![paused, map_starting("run-2"), created];

        crate::map_run::map_rows_from(&mut v, &plan);

        let rows: Vec<(&str, RunState, &str)> =
            v.runs.iter().map(|r| (r.id.as_str(), r.state, r.map.as_ref().unwrap().children[0].status)).collect();
        assert_eq!(
            rows,
            [
                ("run-1", RunState::Paused, RUN_READY),
                ("run-2", RunState::Active, RUN_START),
                ("run-3", RunState::Active, RUN_READY)
            ]
        );
    }

    #[test]
    fn a_run_whose_slots_the_next_pass_fills_names_the_members_it_launches() {
        let mut v = view(Launch::Auto, 2, &[1, 2]);
        let runs = [lane_run(&[1, 2], 1)];

        let w = waits_of(&mut v, &inputs(Launch::Auto, &runs, &[], 5), &HashSet::new());

        assert_eq!(w[&2].kind, WaitKind::RunSlot);
        assert_eq!(w[&2].targets, [run_target(&runs[0]), WaitTarget::of(&issue(W, 1))]);
        assert!(w[&2].next.contains("uses 0 of its 1 slots and the next pass launches 1 more"), "{}", w[&2].next);
    }

    #[test]
    fn a_launch_under_way_holds_its_flow_slot_once() {
        let mut v = view(Launch::Auto, 2, &[1, 2, 3]);
        let claimed = HashSet::from([node_key(W, 1)]);
        with_claim(&mut v, 1);

        let w = waits_of(&mut v, &inputs(Launch::Auto, &[], &[], 7), &claimed);

        assert_eq!((w[&1].kind, w[&1].actor), (WaitKind::Launching, WaitActor::Nobody));
        assert_eq!(w[&2].kind, WaitKind::Starts);
        assert_eq!((w[&3].kind, &w[&3].targets), (WaitKind::Queued, &vec![WaitTarget::of(&issue(W, 2))]));
    }

    #[test]
    fn with_launch_off_a_launch_under_way_is_not_waiting_on_a_person() {
        let mut v = view(Launch::Off, 2, &[1, 2]);
        let claimed = HashSet::from([node_key(W, 1)]);
        with_claim(&mut v, 1);

        let w = waits_of(&mut v, &inputs(Launch::Off, &[], &[], 7), &claimed);

        assert_eq!(w[&1].kind, WaitKind::Launching);
        assert_eq!(w[&2].kind, WaitKind::Manual);
    }

    #[test]
    fn a_flow_over_its_limit_says_how_many_tickets_have_to_go() {
        let next = |active, idle_release| {
            let mut v = view(Launch::Auto, 2, &[1]);
            v.active = active;
            let w = WaitInputs { idle_release, ..inputs(Launch::Auto, &[], &[], 7) };
            waits_of(&mut v, &w, &HashSet::new())[&1].next.clone()
        };

        assert_eq!(next(2, 0), "a flow ticket finishes or is paused: 2 of 2 flow slots are in use");
        assert_eq!(next(3, 0), "2 flow tickets finish or are paused: 3 of 2 flow slots are in use");
        assert_eq!(
            next(4, 90),
            "3 flow tickets finish, are paused or stay idle for 90 minutes: 4 of 2 flow slots are in use"
        );
    }

    #[test]
    fn a_claim_on_an_issue_outside_the_queue_still_fills_its_flow_slot() {
        let mut v = view(Launch::Auto, 1, &[2]);
        v.blocked.push(stacked_on(9, true));
        v.blocked[0].issue = issue(W, 1);
        with_claim(&mut v, 1);

        let w = waits_of(&mut v, &inputs(Launch::Auto, &[], &[], 7), &HashSet::new());

        assert_eq!(w[&2].kind, WaitKind::FlowFull, "{:?}", w[&2]);
    }

    #[test]
    fn a_sub_issue_waits_on_its_parent_while_the_parent_launches() {
        let mut v = view(Launch::Auto, 3, &[1, 2]);
        v.queue[1].parent = Some(iref(W, 1));
        with_claim(&mut v, 1);
        let plan = v.planning.as_mut().unwrap();
        plan.queue.retain(|i| i.number != 2);
        plan.parent_held.insert(node_key(W, 2), crate::flow::ParentHold { parent: node_key(W, 1), node: None });
        let claimed = HashSet::from([node_key(W, 1)]);

        let w = waits_of(&mut v, &inputs(Launch::Auto, &[], &[], 7), &claimed);

        assert_eq!(w[&1].kind, WaitKind::Launching);
        assert_eq!((w[&2].kind, w[&2].actor), (WaitKind::ParentHeld, WaitActor::Work), "{:?}", w[&2]);
        assert_eq!(w[&2].targets, [WaitTarget::issue(&iref(W, 1))]);
    }

    fn pick(n: u64) -> FlowPick {
        let i = issue(W, n);
        FlowPick {
            repo: W.into(),
            number: n,
            label: i.label,
            url: i.url,
            title: String::new(),
            key: String::new(),
            node: None,
        }
    }

    #[test]
    fn work_queued_behind_a_run_start_and_an_offer_names_both() {
        let mut v = view(Launch::Ask, 2, &[1, 2, 3]);
        let runs = [lane_run(&[1], 1)];
        let cards = [("c2".to_string(), pick(2))];

        let w = waits_of(&mut v, &inputs(Launch::Ask, &runs, &cards, 2), &HashSet::new());

        assert_eq!((w[&1].kind, w[&2].kind), (WaitKind::RunStarts, WaitKind::Offered));
        assert_eq!((w[&3].kind, w[&3].actor), (WaitKind::Queued, WaitActor::Person), "{:?}", w[&3]);
        assert_eq!(w[&3].targets, [WaitTarget::Card { id: "c2".into() }, WaitTarget::of(&issue(W, 1))]);
        assert!(
            w[&3].next.starts_with(
                "a person skips launch card c2, or the ticket it launches finishes, or one of the 1 issue ahead of it"
            ),
            "{}",
            w[&3].next
        );
    }

    #[test]
    fn work_queued_behind_an_offer_and_a_map_child_names_both() {
        let mut v = view(Launch::Ask, 2, &[2, 3]);
        v.runs.push(map_starting("run-1"));
        let cards = [("c2".to_string(), pick(2))];

        let w = waits_of(&mut v, &inputs(Launch::Ask, &[], &cards, 2), &HashSet::new());

        assert_eq!(w[&2].kind, WaitKind::Offered, "{:?}", w[&2]);
        assert_eq!((w[&3].kind, w[&3].actor), (WaitKind::Queued, WaitActor::Person), "{:?}", w[&3]);
        assert_eq!(
            w[&3].targets,
            [WaitTarget::Card { id: "c2".into() }, WaitTarget::Run { id: "run-1".into(), state: RunState::Active }]
        );
        assert_eq!(
            w[&3].next,
            "a person skips launch card c2, or the ticket it launches finishes, or one of the 1 Jira map child the next \
             pass starts finishes: together they hold the free flow slots"
        );
    }

    #[test]
    fn work_queued_behind_two_offers_says_skipping_either_frees_a_slot() {
        let mut v = view(Launch::Ask, 2, &[2, 3, 4]);
        let cards = [("c2".to_string(), pick(2)), ("c3".to_string(), pick(3))];

        let w = waits_of(&mut v, &inputs(Launch::Ask, &[], &cards, 2), &HashSet::new());

        assert_eq!(
            w[&4].next,
            "a person skips one of launch cards c2, c3, or a ticket one of them launches finishes: the cards hold the \
             free flow slots"
        );
    }

    #[test]
    fn under_auto_launch_a_conflict_names_the_issue_not_a_card_the_pass_retires() {
        let mut v = view(Launch::Auto, 2, &[1, 2]);
        v.conflicts = Some(BTreeMap::from([
            (node_key(W, 1), HashSet::from([node_key(W, 2)])),
            (node_key(W, 2), HashSet::from([node_key(W, 1)])),
        ]));
        let one = issue(W, 1);
        let card = FlowPick {
            repo: W.into(),
            number: 1,
            label: one.label.clone(),
            url: one.url.clone(),
            title: String::new(),
            key: String::new(),
            node: None,
        };
        let cards = [("c1".to_string(), card)];

        let w = waits_of(&mut v, &inputs(Launch::Auto, &[], &cards, 7), &HashSet::new());

        assert_eq!((w[&2].kind, w[&2].actor), (WaitKind::Conflict, WaitActor::Planner), "{:?}", w[&2]);
        assert_eq!(w[&2].targets, [WaitTarget::of(&one)]);
    }

    fn issue(repo: &str, number: u64) -> FlowIssue {
        FlowIssue {
            repo: repo.into(),
            number,
            label: crate::flow::label_of(repo, number),
            url: format!("https://github.com/{repo}/issues/{number}"),
            title: String::new(),
            priority: None,
            profile: None,
            milestone: None,
            created_at: String::new(),
            parent: None,
            unblocked_by: Vec::new(),
            wait: None,
            key: String::new(),
            node: None,
        }
    }

    fn iref(repo: &str, number: u64) -> IssueRef {
        let i = issue(repo, number);
        IssueRef { repo: i.repo, number, label: i.label, url: i.url, title: None }
    }

    fn stacked_on(base: u64, native: bool) -> BlockedIssue {
        BlockedIssue {
            issue: issue("acme/widgets", 2),
            blockers: vec![iref("acme/widgets", base)],
            more_blockers: false,
            external: false,
            blocked_label: false,
            unresolved: Vec::new(),
            pr_stack: vec![PrStackBlock {
                repo: "acme/widgets".into(),
                number: base,
                label: format!("widgets#{base}"),
                url: String::new(),
                branch: None,
                base_branch: None,
                pr: None,
                base_pr: None,
                part: None,
            }],
            file_conflicts: Vec::new(),
            open_prs: Vec::new(),
            stacked: if native { Vec::new() } else { vec![node_key("acme/widgets", base)] },
        }
    }

    #[test]
    fn a_native_dependency_on_the_stack_base_is_not_masked_by_the_stack() {
        assert_eq!(blocked_wait(&stacked_on(1, false), &HashSet::new()).kind, WaitKind::PrStack);
        assert_eq!(blocked_wait(&stacked_on(1, true), &HashSet::new()).kind, WaitKind::Blocker);
    }
}
