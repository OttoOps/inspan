import type { BlockedIssue } from "../api/generated/BlockedIssue";
import type { FlowIssue } from "../api/generated/FlowIssue";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { RunView } from "../api/generated/RunView";
import { FLOW_FORGE } from "../forge";
import { refKey } from "./needs";
import { flowPhase, issueId, nodeById, offersOf, readySlots, runName, runOpen, slotsLine, type Slot } from "./queue";

export type LeadKind = "loading" | "off" | "disabled" | "error" | "next" | "manual" | "paused" | "held" | "nomatch" | "blocked" | "skipped" | "runs" | "empty";

export interface Lead {
  kind: LeadKind;
  line: string;
  next: FlowIssue | null;
  slot: Slot | null;
  card: string | null;
  bottleneck: GraphNode | null;
  ready: number;
  waiting: number | null;
  waitingShown: number | string | null;
  skipped: number;
  openRuns: number | null;
  runs: number;
  slots: string | null;
  stale: string | null;
}

export interface LeadInput {
  read: boolean;
  room?: number | null;
  flowOn: boolean;
  v: FlowView | null;
  error: string | null;
  cards: readonly PlacedCard[];
  filtering: boolean;
  match: (i: FlowIssue | BlockedIssue, phase: readonly string[]) => boolean;
  count: (n: number, total: number) => number | string;
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

const BLANK: Omit<Lead, "kind" | "line"> = {
  next: null,
  slot: null,
  card: null,
  bottleneck: null,
  ready: 0,
  waiting: null,
  waitingShown: null,
  skipped: 0,
  openRuns: null,
  runs: 0,
  slots: null,
  stale: null,
};

export const LEAD_OFF = `The flow queue is off, so nothing starts on its own. Plan work launches an issue now.`;

function waitLine(blocked: number, runs: number): string {
  const held = `${plural(blocked, "issue waits", "issues wait")} on other work`;
  return runs ? `Nothing can start yet: ${held}, and ${plural(runs, "run is", "runs are")} open.` : `Nothing can start yet: ${held}.`;
}

interface Hold {
  run: RunView;
  member: boolean;
  stalled: boolean;
}

interface Pick {
  i: FlowIssue;
  hold: Hold | null;
  starts: boolean;
}

function runHolds(runs: readonly RunView[]): Map<string, Hold> {
  const out = new Map<string, Hold>();
  for (const run of runs.filter(runOpen)) {
    for (const m of run.members) out.set(refKey(issueId(m)), { run, member: true, stalled: m.status === "stalled" });
    for (const m of run.nested ?? []) if (!out.has(refKey(issueId(m)))) out.set(refKey(issueId(m)), { run, member: false, stalled: false });
  }
  for (const run of runs.filter((r) => !runOpen(r))) {
    for (const k of run.held ?? []) if (!out.has(refKey(k))) out.set(refKey(k), { run, member: false, stalled: false });
  }
  return out;
}

const startable = (h: Hold | undefined) => !h || (h.run.state === "active" && h.member && !h.stalled);

function startOrder(v: FlowView, holdOf: (i: FlowIssue) => Hold | undefined, global: number, offered: (i: FlowIssue) => boolean): { picks: Pick[]; room: number } {
  let left = global;
  const first: Pick[] = [];
  for (const run of (v.runs ?? []).filter((r) => r.state === "active")) {
    const busy = run.members.filter((m) => m.status === "running").length;
    let own = Math.min(Math.max(0, run.slots - busy), left);
    for (const i of v.queue) {
      if (own <= 0) break;
      const hold = holdOf(i);
      if (hold?.run !== run || !startable(hold)) continue;
      first.push({ i, hold, starts: true });
      own--;
      left--;
    }
  }
  const free = v.queue.filter((i) => !holdOf(i));
  const ranked = [...free.filter(offered), ...free.filter((i) => !offered(i))];
  const plain = ranked.map((i) => ({ i, hold: null, starts: false }));
  const waits = v.queue.flatMap((i) => {
    const hold = holdOf(i);
    return hold && startable(hold) && !first.some((p) => p.i === i) ? [{ i, hold, starts: false }] : [];
  });
  return { picks: [...first, ...plain, ...waits], room: Math.max(0, Math.min(v.free - first.length, left)) };
}

export function runStarts(v: FlowView, room: number | null): Map<string, FlowIssue[]> {
  const holds = runHolds(v.runs ?? []);
  const { picks } = startOrder(v, (i) => holds.get(refKey(issueId(i))), room ?? v.free, () => false);
  const out = new Map<string, FlowIssue[]>();
  for (const p of picks) if (p.starts && p.hold) out.set(p.hold.run.id, [...(out.get(p.hold.run.id) ?? []), p.i]);
  return out;
}

export function leadOf({ read, room: cap = null, flowOn, v, error, cards, filtering, match, count }: LeadInput): Lead {
  if (!read) return { ...BLANK, kind: "loading", line: "Reading the flow queue." };
  if (!flowOn) return { ...BLANK, kind: "off", line: LEAD_OFF };
  if (!v) {
    if (error) return { ...BLANK, kind: "error", line: `Could not read the flow queue from ${FLOW_FORGE.name}.` };
    return { ...BLANK, kind: "loading", line: "Reading the flow queue." };
  }
  if (!v.enabled) return { ...BLANK, kind: "disabled", line: "The flow queue is not enabled, so nothing starts on its own." };

  const runs = v.runs ?? [];
  const openRuns = runs.filter(runOpen).length;
  const shownBlocked = v.blocked.filter((b) => match(b, flowPhase(v, b, ["blocked"]))).length;
  const base = {
    ...BLANK,
    ready: v.queue.length,
    waiting: v.blocked.length,
    waitingShown: count(shownBlocked, v.blocked.length),
    skipped: v.skipped.length,
    openRuns,
    runs: runs.length,
    slots: slotsLine(v),
    stale: v.stale || error ? `Could not read the flow queue from ${FLOW_FORGE.name}, so this is the last read.` : null,
  };

  if (v.queue.length) {
    const holds = runHolds(runs);
    const holdOf = (i: FlowIssue) => holds.get(refKey(issueId(i)));
    const shown = (i: FlowIssue) => match(i, flowPhase(v, i, ["ready"]));
    const live = v.launch === "auto" ? [] : cards;
    const offers = offersOf(live);
    const { picks, room } = startOrder(v, holdOf, cap ?? v.free, (i) => offers.has(refKey(issueId(i))));
    const hit = picks.find((p) => shown(p.i));
    if (!hit) {
      if (filtering && !v.queue.some(shown)) {
        return { ...base, kind: "nomatch", line: `No ready issues match the filter. ${plural(v.queue.length, "issue is", "issues are")} ready in all.` };
      }
      const held = v.queue.filter((i) => !startable(holdOf(i)) && (!filtering || shown(i)));
      const paused = held.every((i) => holdOf(i)?.run.state === "paused");
      const cancelled = held.every((i) => holdOf(i)?.run.state === "cancelled");
      const state = paused ? "paused " : cancelled ? "cancelled " : "";
      const whose = new Set(held.map((i) => holdOf(i)?.run.id)).size > 1 ? `${state}flow runs` : `a ${state}flow run`;
      const line = filtering
        ? `Nothing can start yet: the ready issues that match the filter are held by ${whose}.`
        : `Nothing can start yet: ${v.queue.length === 1 ? "the ready issue is" : `all ${v.queue.length} ready issues are`} held by ${whose}.`;
      return { ...base, kind: paused ? "paused" : "held", line };
    }
    const next = hit.i;
    const plain = picks.filter((p) => !p.hold).map((p) => p.i);
    const slot = hit.hold ? null : (readySlots(plain, room, live)[plain.indexOf(next)] ?? null);
    const card = slot?.card ?? null;
    const manual = v.launch === "off";
    const name = hit.hold ? runName(hit.hold.run.target, v) : "";
    const line = manual
      ? "Ready, but launch is off, so nothing starts on its own. Plan work launches it now."
      : card
        ? "Offered a free slot. Answer its launch card in Needs you."
        : hit.hold
          ? hit.starts
            ? `Ready, with a slot free in the ${name} run.`
            : `Ready, and waits for a free slot in the ${name} run.`
          : slot?.wait
            ? "Ready, and waits for a flow slot to open."
            : "Ready, with a flow slot free.";
    const said = filtering && hit !== picks[0] ? `${line} First ready issue that matches the filter.` : line;
    return { ...base, kind: manual ? "manual" : "next", line: said, next, slot, card: manual ? null : card };
  }

  if (v.blocked.length) {
    const bottleneck = nodeById(v, v.topBottleneck?.issueId);
    return { ...base, kind: "blocked", line: waitLine(v.blocked.length, openRuns), bottleneck };
  }
  if (v.skipped.length) {
    if (filtering && !v.skipped.some((i) => match(i, flowPhase(v, i, [])))) {
      return { ...base, kind: "nomatch", line: `Nothing is ready, and the filter hides the ${plural(v.skipped.length, "issue")} the flow skipped.` };
    }
    return { ...base, kind: "skipped", line: `Nothing is ready. The flow skipped ${plural(v.skipped.length, "issue")}.` };
  }
  if (openRuns) return { ...base, kind: "runs", line: `Nothing is queued, and ${plural(openRuns, "run is", "runs are")} open.` };
  return {
    ...base,
    kind: "empty",
    line: "The queue is empty. Open issues in the covered repositories join it when they match the flow's opt-in. Plan work launches one now.",
  };
}
