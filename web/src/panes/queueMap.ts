import type { FlowIssue } from "../api/generated/FlowIssue";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { factsOf, type Verdict } from "./decisionFacts";
import { lastAt, ticketPill } from "./issues";
import { minsSince } from "./initiatives";
import type { MarkState } from "./Mark";
import { decisionOf, FAIL_KINDS, isMergeGate, knownCardWord, refKey, tilePr, type Decision } from "./needs";
import { boardPrUrl } from "./NeedsYou";
import { capacityOf, closureOnly, issueId } from "./queue";
import { sinceMins, ticketState, titleOf } from "./tickets";
import type { ProjectSource } from "./projects";

export const MAP_FOCUS = "queue:focus";

export interface Occupant {
  key: string;
  id: string;
  label: string;
  title: string;
  thread: string | null;
  state: MarkState;
  markState: MarkState;
  word: string;
  shortState: string;
  mins: number | null;
  age: string;
  staleIdle: boolean;
  card?: PlacedCard;
  decision: Decision | null;
  verdict: Verdict | null;
}

export function ageLabel(mins: number | null): string {
  if (mins == null || !Number.isFinite(mins) || mins < 1) return "";
  const m = Math.floor(mins);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  if (h < 48) return `${h}h`;
  return `${Math.floor(h / 24)}d`;
}

function shortWord(state: MarkState, word: string, age: string, decision: Decision | null, verdict: Verdict | null): string {
  if (state === "idle") return word === "Idle" && age ? `Idle ${age}` : word;
  if (state === "run") return "Run";
  if (state === "launch") return "Launch";
  if (state === "pr-green") return "PR ready";
  if (state === "need") {
    if (!decision) return "Needs you";
    const change = decision.change ? /[#!]\d+/.exec(decision.target ?? "")?.[0] : null;
    if (!change) return "Merge";
    if (verdict?.ready) return `Ready ${change}`;
    if (verdict?.ci === "pending") return `In CI ${change}`;
    if (verdict?.ci === "failing") return `CI fail ${change}`;
    return `${change.startsWith("!") ? "MR" : "PR"} ${change}`;
  }
  return word;
}

export function occupants(view: ProjectSource, v: FlowView, snapshotAt: string | null | undefined): Occupant[] {
  const { fx, d, board } = view;
  const stallMins = board.stallThresholdMins || 120;
  const live = new Map(d.every.filter(t => t.thread).map(t => [t.thread, t]));
  const rows: Occupant[] = [];
  for (const flow of v.running) {
    if (flow.uncounted) continue;
    const id = issueId(flow);
    const node = fx.nodes.get(refKey(id));
    const t = flow.thread ? live.get(flow.thread) : undefined;
    if (t?.paused || t?.status === "paused" || (!t && node?.ticket?.status === "paused")) continue;
    const cards = (t?.thread && d.needs.get(t.thread)) || [];
    const card = cards.find(c => FAIL_KINDS.has(c.kind)) ?? cards.find(isMergeGate) ?? cards[0];
    const [state, word] = t
      ? ticketPill(t, cards, ticketState(t, cards), (t.thread && d.waits.get(t.thread)) || [])
      : ["idle", "In use"] as const;
    const mins = !t ? null : state === "idle" ? sinceMins(t, view.read) : minsSince(lastAt(t, []).iso, view.read);
    const age = ageLabel(mins);
    const staleIdle = state === "idle" && mins != null && mins >= stallMins;
    const pill = card && isMergeGate(card) ? tilePr(card) : null;
    const decision = card && isMergeGate(card)
      ? decisionOf(card, pill, board.tree, pill?.tok && !pill.url ? boardPrUrl(board, { ...pill, tok: pill.tok }) : null)
      : null;
    const verdict = card && decision?.change ? factsOf(card, decision.url, board.tree, snapshotAt).verdict : null;
    const shownWord = verdict?.word ?? (card ? knownCardWord(card) ?? word : word);
    const markState = staleIdle ? "pause" : verdict?.ci && verdict.mark !== "unknown" ? verdict.mark : state;
    rows.push({
      key: flow.thread ? `ticket:${flow.thread}` : id, id, label: flow.label, title: t ? titleOf(t) : node?.title || flow.label,
      thread: t?.thread ?? null, state, markState, word: shownWord,
      shortState: shortWord(state, shownWord, age, decision, verdict), mins, age, staleIdle, card, decision, verdict,
    });
  }
  return rows.length > capacityOf(v).flow.used ? [] : sortSlots(rows);
}

function slotRank(r: Occupant): number {
  if (r.state === "fail" || r.state === "alert") return 0;
  if (r.state === "need") return 1;
  if (r.staleIdle) return 2;
  if (r.state === "pr-green") return 3;
  if (r.state === "run") return 4;
  if (r.state === "launch") return 5;
  return 6;
}

export function sortSlots(rows: readonly Occupant[]): Occupant[] {
  return [...rows].sort((a, b) => {
    const rank = slotRank(a) - slotRank(b);
    if (rank) return rank;
    if (a.staleIdle || a.state === "idle" || a.state === "run") {
      const wait = (b.mins ?? -1) - (a.mins ?? -1);
      if (wait) return wait;
    }
    return a.key.localeCompare(b.key);
  });
}

export interface SlotCount {
  state: MarkState;
  text: string;
}

const COUNTS: Readonly<Partial<Record<MarkState, readonly [string, string]>>> = {
  need: ["needs you", "need you"],
  alert: ["needs attention", "need attention"],
  "pr-green": ["PR ready", "PRs ready"],
  run: ["running", "running"],
  launch: ["launching", "launching"],
};

export function slotCounts(rows: readonly Occupant[]): SlotCount[] {
  const groups = new Map<string, Occupant[]>();
  for (const r of rows) {
    const key = COUNTS[r.state] ? r.state : r.word.toLowerCase();
    groups.set(key, [...(groups.get(key) ?? []), r]);
  }
  return [...groups].map(([key, list]) => {
    const [first] = list;
    const n = list.length;
    const state = first!.state;
    const stale = list.filter((r) => r.staleIdle);
    if (stale.length) return { state: "pause", text: `${n} idle (oldest ${stale[0]!.age})` };
    const words = COUNTS[state];
    return { state, text: `${n} ${words ? words[n === 1 ? 0 : 1] : key}` };
  });
}

export function firstSlot(rows: Occupant[]): Occupant | undefined {
  return rows.find(s => s.card && isMergeGate(s.card)) ?? rows.find(s => s.state === "pr-green") ??
    rows.find(s => s.card) ?? rows.find(s => s.state === "fail") ??
    rows.find(s => s.state !== "idle") ?? rows[0];
}

type Links = Map<string, Set<string>>;

function connect(map: Links, from: string, to: string) {
  const list = map.get(from) ?? new Set();
  list.add(to);
  map.set(from, list);
}

export function releases(v: FlowView) {
  const nodes = new Map(v.graph?.nodes.map(n => [refKey(n.id), n]));
  const issues = new Map<string, FlowIssue>();
  const closures = new Set<string>();
  const stacked = new Set<string>();
  const single: Links = new Map();
  const up: Links = new Map();
  const down: Links = new Map();
  const link = (source: string, target: string) => {
    const a = refKey(source);
    const b = refKey(target);
    if (a === b || nodes.get(a)?.state === "closed" || nodes.get(b)?.state === "closed") return;
    connect(up, b, a);
    connect(down, a, b);
  };
  for (const n of nodes.values()) {
    for (const id of n.unlocks ?? []) link(n.id, id);
    for (const id of n.blockedBy ?? []) link(id, n.id);
  }
  for (const edge of v.graph?.edges ?? []) {
    if (edge.kind === "prStack") stacked.add(refKey(edge.from));
    if (edge.kind === "blockedBy" || edge.kind === "prStack") link(edge.to, edge.from);
  }
  for (const i of [...v.queue, ...v.blocked, ...v.skipped]) issues.set(refKey(issueId(i)), i);
  for (const b of v.blocked) {
    const id = refKey(issueId(b));
    for (const ref of b.blockers) link(issueId(ref), id);
    for (const base of b.prStack ?? []) link(issueId(base), id);
    if (stacked.has(id) || !closureOnly(b)) continue;
    closures.add(id);
    const only = b.blockers.length === 1 && b.blockers[0] ? refKey(issueId(b.blockers[0])) : null;
    if (only && up.get(id)?.size === 1 && up.get(id)?.has(only) && !nodes.get(id)?.moreBlockers) connect(single, only, id);
  }
  const top = refKey(v.topBottleneck?.issueId);
  let best: GraphNode | undefined;
  let largest = 0;
  let widest = 0;
  for (const [key, ids] of down) {
    const n = nodes.get(key);
    if (!n) continue;
    const size = single.get(key)?.size ?? 0;
    const tie = size === largest && top !== refKey(best?.id) && (top === key || ids.size > widest);
    if (!best || size > largest || tie) {
      best = n;
      largest = size;
      widest = ids.size;
    }
  }
  return { nodes, issues, single, closures, up, down, best };
}

export type Releases = ReturnType<typeof releases>;

export function pathOf(map: Releases, id: string) {
  const key = refKey(id);
  const direct = [...(map.down.get(key) ?? [])];
  const free = map.single.get(key) ?? new Set<string>();
  const seen = new Set([key, ...direct]);
  const later: string[] = [];
  const children = (parent: string) => {
    for (const child of map.down.get(parent) ?? []) {
      if (seen.has(child)) continue;
      seen.add(child);
      later.push(child);
    }
  };
  direct.forEach(children);
  for (const child of later) children(child);
  return { direct, free, later, upstream: [...(map.up.get(key) ?? [])] };
}
