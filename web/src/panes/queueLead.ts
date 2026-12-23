import type { BlockedIssue } from "../api/generated/BlockedIssue";
import type { FlowIssue } from "../api/generated/FlowIssue";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { WaitKind } from "../api/generated/WaitKind";
import type { WaitReason } from "../api/generated/WaitReason";
import type { WaitTarget } from "../api/generated/WaitTarget";
import { FLOW_FORGE } from "../forge";
import { refKey, shortRef } from "./needs";
import { capacityOf, closureOnly, flowPhase, issueId, nodeById, runOpen, slotsLine, waitSentence } from "./queue";

export type LeadKind = "loading" | "off" | "disabled" | "error" | "next" | "manual" | "paused" | "held" | "nomatch" | "blocked" | "skipped" | "runs" | "empty";

export interface Lead {
  kind: LeadKind;
  line: string;
  next: FlowIssue | null;
  card: string | null;
  bottleneck: GraphNode | null;
  holds: string;
  blockers: number | null;
  ready: number;
  readyShown: number | string | null;
  waiting: number | null;
  waitingShown: number | string | null;
  skipped: number;
  openRuns: number | null;
  runs: number;
  slots: { label: string; mode: FlowView["launch"]; used: number; limit: number; free: number } | null;
  stale: string | null;
  fresh: string | null;
}

export interface LeadInput {
  read: boolean;
  flowOn: boolean;
  v: FlowView | null;
  error: string | null;
  at?: string | null;
  refreshing?: boolean;
  filtering: boolean;
  match: (i: FlowIssue | BlockedIssue, phase: readonly string[]) => boolean;
  count: (n: number, total: number) => number | string;
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

const BLANK: Omit<Lead, "kind" | "line"> = {
  next: null,
  card: null,
  bottleneck: null,
  holds: "",
  blockers: null,
  ready: 0,
  readyShown: null,
  waiting: null,
  waitingShown: null,
  skipped: 0,
  openRuns: null,
  runs: 0,
  slots: null,
  stale: null,
  fresh: null,
};

export const LEAD_OFF = "Flow is off";

function waitLine(blocked: number, runs: number): string {
  const held = `${plural(blocked, "issue waits", "issues wait")} on other work`;
  return runs ? `No issues ready: ${held}, and ${plural(runs, "run is", "runs are")} open.` : `No issues ready: ${held}.`;
}

const OTHER_ISSUE: ReadonlySet<WaitKind> = new Set(["blocker", "moreBlockers", "unresolved", "cycle", "parentHeld"]);
const OPEN_PR: ReadonlySet<WaitKind> = new Set(["prStack", "openPr", "fileConflict"]);

export function holdLine(blocked: readonly BlockedIssue[]): string {
  const n = { outside: 0, issue: 0, pr: 0, other: 0 };
  let many = false;
  for (const b of blocked) {
    const kind = b.wait?.kind;
    if (b.external || kind === "external") n.outside += 1;
    else if (kind && OPEN_PR.has(kind)) n.pr += 1;
    else if (kind && OTHER_ISSUE.has(kind)) {
      n.issue += 1;
      many ||= b.blockers.length > 1 || b.moreBlockers;
    } else n.other += 1;
  }
  const parts = [
    n.outside ? [n.outside, "on outside work"] as const : null,
    n.issue ? [n.issue, `on ${n.issue === 1 && !many ? "another issue" : "other issues"}`] as const : null,
    n.pr ? [n.pr, `on ${n.pr === 1 ? "an open PR" : "open PRs"}`] as const : null,
    n.other ? [n.other, "on something else"] as const : null,
  ].filter((x) => x !== null);
  if (parts.length > 1) return `${parts.map(([k, on], i) => (i ? `${k} ${on}` : `${k} ${k === 1 ? "waits" : "wait"} ${on}`)).join(", ")}.`;
  return n.outside ? "All of them wait on outside work." : "";
}

export function splitLine(line: string): readonly [string, string, string] {
  const m = /^(.+?)(: |\. )(.+)$/s.exec(line);
  return m ? [m[1]!, m[2]!, m[3]!] : [line, "", ""];
}

const RANK: Partial<Readonly<Record<WaitKind, number>>> = { offered: 0, runStarts: 1, starts: 2, offerNext: 2, launching: 3 };

const rankOf = (i: FlowIssue) => (i.wait ? (RANK[i.wait.kind] ?? 4) : 4);

export function startOrder(queue: readonly FlowIssue[]): FlowIssue[] {
  return queue.map((i, n) => ({ i, n })).sort((a, b) => rankOf(a.i) - rankOf(b.i) || a.n - b.n).map((x) => x.i);
}

const runOf = (w: WaitReason | null | undefined) => w?.targets.find((t): t is Extract<WaitTarget, { kind: "run" }> => t.kind === "run") ?? null;

export const cardOf = (w: WaitReason | null | undefined) => w?.targets.find((t): t is Extract<WaitTarget, { kind: "card" }> => t.kind === "card")?.id ?? null;

export function runStarts(v: FlowView): Map<string, FlowIssue[]> {
  const out = new Map<string, FlowIssue[]>();
  for (const i of v.queue) {
    const run = i.wait?.kind === "runStarts" ? runOf(i.wait) : null;
    if (run) out.set(run.id, [...(out.get(run.id) ?? []), i]);
  }
  return out;
}

function staleLine(v: FlowView, error: string | null, at: string | null): string | null {
  const from = at ? `Last read ${at}` : "Showing the last queue";
  if (error) return `Refresh failed (${error}). ${from}.`;
  return v.stale ? `${FLOW_FORGE.name} read failed. ${from}.` : null;
}

export const LEAD_UNCONFIRMED = "Order unconfirmed. Retry before launching.";
const QUEUE_UNCONFIRMED = "Queue unconfirmed.";

const RUN_HOLDS: ReadonlySet<WaitKind> = new Set(["runPaused", "runHeld", "runStalled"]);

export const runHeld = (i: FlowIssue) => !!i.wait && RUN_HOLDS.has(i.wait.kind);

export function nextUp(v: Pick<FlowView, "queue" | "launch">): FlowIssue | null {
  return v.launch === "off" ? null : startOrder(v.queue).find((i) => !runHeld(i)) ?? null;
}

function nextLine(i: FlowIssue): string {
  const w = i.wait;
  if (!w) return "Ready. Wait reason unknown.";
  if (w.kind === "manual") return "Auto-launch off. Start from Plan work.";
  if (w.kind === "offered") return "Offered a free slot. Answer its launch card in Needs you.";
  return `Ready. ${waitSentence(w)}`;
}

export function leadOf({ read, flowOn, v, error, at = null, refreshing = false, filtering, match, count }: LeadInput): Lead {
  if (!read) return { ...BLANK, kind: "loading", line: "Reading the flow queue." };
  if (!flowOn) return { ...BLANK, kind: "off", line: LEAD_OFF };
  if (!v) {
    if (error) return { ...BLANK, kind: "error", line: `Could not read the flow queue from ${FLOW_FORGE.name}.` };
    return { ...BLANK, kind: "loading", line: "Reading the flow queue." };
  }
  if (!v.enabled) return { ...BLANK, kind: "disabled", line: "The flow queue is not enabled, so nothing starts on its own." };

  const runs = v.runs ?? [];
  const openRuns = runs.filter(runOpen).length;
  const { flow, free } = capacityOf(v);
  const shown = (i: FlowIssue) => match(i, flowPhase(v, i, ["ready"]));
  const shownBlocked = v.blocked.filter((b) => match(b, flowPhase(v, b, ["blocked"]))).length;
  const base: Omit<Lead, "kind" | "line"> = {
    ...BLANK,
    ready: v.queue.length,
    readyShown: count(filtering ? v.queue.filter(shown).length : v.queue.length, v.queue.length),
    waiting: v.blocked.length,
    waitingShown: count(shownBlocked, v.blocked.length),
    skipped: v.skipped.length,
    openRuns,
    runs: runs.length,
    slots: { label: slotsLine(v), mode: v.launch, used: flow.used, limit: flow.cap, free },
    stale: staleLine(v, error, at),
  };
  const current = !base.stale;
  base.fresh = current && at ? (refreshing ? `Refreshing. Read at ${at}.` : `Read at ${at}.`) : current && refreshing ? "Refreshing." : null;
  if (!current) base.slots = null;

  if (v.queue.length) {
    const order = startOrder(v.queue);
    const hit = order.find((i) => shown(i) && !runHeld(i));
    if (!hit) {
      if (filtering && !v.queue.some(shown)) {
        return { ...base, kind: "nomatch", line: `No ready issues match the filter. ${plural(v.queue.length, "issue is", "issues are")} ready in all.` };
      }
      const held = v.queue.filter((i) => !filtering || shown(i));
      const states = held.map((i) => runOf(i.wait)?.state ?? null);
      const paused = states.every((s) => s === "paused");
      const cancelled = states.every((s) => s === "cancelled");
      const state = paused ? "paused " : cancelled ? "cancelled " : "";
      const whose = new Set(held.map((i) => runOf(i.wait)?.id)).size > 1 ? `${state}flow runs` : `a ${state}flow run`;
      const line = filtering
        ? `Nothing can start yet: the ready issues that match the filter are held by ${whose}.`
        : `Nothing can start yet: ${v.queue.length === 1 ? "the ready issue is" : `all ${v.queue.length} ready issues are`} held by ${whose}.`;
      return { ...base, kind: paused ? "paused" : "held", line };
    }
    const off = hit.wait?.kind === "manual";
    const manual = off || v.launch === "off";
    const card = hit.wait?.kind === "offered" ? cardOf(hit.wait) : null;
    const line = current || off ? nextLine(hit) : LEAD_UNCONFIRMED;
    const said = filtering && hit !== order[0] ? `${line} First ready issue that matches the filter.` : line;
    return { ...base, kind: manual ? "manual" : "next", line: said, next: hit, card: current ? card : null };
  }

  if (v.blocked.length) {
    const bottleneck = nodeById(v, v.topBottleneck?.issueId);
    const held = v.topBottleneck?.transitiveIssues ?? [];
    const n = Math.max(held.length, v.topBottleneck?.transitiveCount ?? 0);
    const holds = n === 1 && held[0] ? shortRef(held[0]) : n ? plural(n, "issue") : "";
    const single = n === 1 && held[0] ? v.blocked.find(row => refKey(issueId(row)) === refKey(held[0])) : null;
    const blockers = current && single && bottleneck && closureOnly(single) && single.blockers.some(ref => refKey(issueId(ref)) === refKey(bottleneck.id))
      ? single.blockers.length
      : null;
    return { ...base, kind: "blocked", line: waitLine(v.blocked.length, openRuns), bottleneck, holds, blockers };
  }
  if (v.skipped.length) {
    if (filtering && !v.skipped.some((i) => match(i, flowPhase(v, i, [])))) {
      return { ...base, kind: "nomatch", line: `Nothing is ready, and the filter hides the ${plural(v.skipped.length, "issue")} the flow skipped.` };
    }
    return { ...base, kind: "skipped", line: `Nothing is ready. The flow skipped ${plural(v.skipped.length, "issue")}.` };
  }
  if (!current) return { ...base, kind: "error", line: `${QUEUE_UNCONFIRMED} It was empty at the last read${openRuns ? `, with ${plural(openRuns, "run")} open` : ""}.` };
  if (openRuns) return { ...base, kind: "runs", line: `Nothing is queued, and ${plural(openRuns, "run is", "runs are")} open.` };
  return {
    ...base,
    kind: "empty",
    line: `The queue is empty. Matching open issues in covered repositories join automatically.${v.launch === "off" ? " Auto-launch is off." : ""}`,
  };
}

export function lastRead(held: Lead, now: Lead, cards: readonly PlacedCard[]): Lead {
  if (held === now) return held;
  const card = held.card !== null && cards.some((c) => c.id === held.card) ? held.card : null;
  const read = { slots: now.slots, fresh: now.fresh, stale: now.stale };
  if ((held.kind === "empty" || held.kind === "runs") && now.stale !== null) return { ...held, ...read, card, kind: "error", line: now.kind === "error" ? now.line : QUEUE_UNCONFIRMED };
  if (held.kind === "error" && now.kind !== "error") return now;
  if (held.kind !== "next") return held.stale === null && now.stale !== null ? { ...held, ...read, card } : held;
  const same = now.stale === null && now.kind === "next" && now.next !== null && held.next !== null && issueId(now.next) === issueId(held.next);
  if (same) return { ...held, ...read, line: now.line, card: now.card };
  return { ...held, ...read, card, line: card ? held.line : LEAD_UNCONFIRMED };
}
