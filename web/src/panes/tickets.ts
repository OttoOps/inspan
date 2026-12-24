import { cardThread } from "../api/board";
import type { GraphNode } from "../api/generated/GraphNode";
import type { InitiativeRollup } from "../api/generated/InitiativeRollup";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { attentionOf, type Attention } from "./attention";
import { rawLabel } from "../store/plainFields";
import { FAIL_KINDS, refKey, shortRef, sortCards, ticketTitle, type FlowIndex } from "./needs";

export interface PrReadiness {
  isDraft?: boolean;
  checks?: string | null;
  reviewDecision?: string | null;
  mergeStateStatus?: string | null;
}

export interface TreePr {
  url?: string | null;
  number?: number | null;
  head?: string | null;
  state?: string | null;
  verdict?: string | null;
  repository?: string | null;
  readiness?: PrReadiness | null;
  title?: string | null;
}

export interface Step {
  n?: number;
  of?: number;
}

export interface LastMessage {
  handle?: string | null;
  kind?: string | null;
  head?: string | null;
  activity?: string | null;
  dismissed?: boolean;
  answered?: boolean;
  at?: string | null;
  iso?: string | null;
}

export interface LatestActivity extends LastMessage {
  role?: string | null;
  label?: string | null;
  thread?: string | null;
}

export interface StatusStale {
  since: string;
  error: string;
}

export interface ReadyWait {
  pr: string;
  head: string;
  since: string | null;
}

export interface InferredWait {
  reason?: string | null;
  provider?: string | null;
}

export interface TreeWorker {
  thread?: string | null;
  link?: string | null;
  joined?: boolean;
  label?: string;
  status?: string;
  gate?: string | null;
  done?: boolean;
  paused?: boolean;
  pr?: TreePr | null;
  otherPrs?: TreePr[];
  prTracked?: boolean;
  title?: string | null;
  humanTitle?: string | null;
  issueTitle?: string | null;
  step?: Step | null;
  upAt?: string | null;
  lastUp?: string | null;
  busySince?: string | null;
  statusAt?: string | null;
  statusStale?: StatusStale | null;
  readyWait?: ReadyWait | null;
  inferredWait?: InferredWait | null;
}

export interface Ticket extends TreeWorker {
  label: string;
  loose?: boolean;
  issue?: string | null;
  parentIssue?: string | null;
  liveIssue?: string | null;
  liveParentIssue?: string | null;
  repo?: string | null;
  project?: { id?: string | null; title?: string | null } | null;
  workers?: TreeWorker[];
  progress?: { step?: number; of?: number; merged?: number } | null;
  isEpicWatcher?: boolean;
  activeSlots?: number;
  lastProgressAt?: string | null;
  tracker?: string | null;
  launch?: string | null;
  launchId?: string | null;
  last?: LastMessage | null;
  latest?: LatestActivity | null;
  plan?: PlanBrief | null;
}

export const prsOf = (t: Ticket): TreePr[] => [t, ...(t.workers ?? [])].flatMap((w) => [w.pr, ...(w.otherPrs ?? [])]).filter((p): p is TreePr => !!p);

export interface PlanBrief {
  id: string;
  at?: string | null;
  prs?: number;
  launches?: number;
  rev?: number;
}

export type OwnState = "fail" | "run" | "launch" | "wait" | "pause" | "done" | "idle";
export type TicketState = OwnState | "need";
export type RowState = TicketState | "blocked";

export const AD_HOC = "ad_hoc";

export function ticketsOf(tree: readonly JsonValue[]): Ticket[] {
  return tree.filter((v): v is JsonValue & object => v !== null && typeof v === "object" && !Array.isArray(v)).map((v) => {
    const t = v as unknown as Ticket;
    return typeof t.label === "string" ? t : { ...t, label: String(t.label ?? "") };
  });
}

export function ownState(s: string | undefined): OwnState {
  if (s === "failed" || s === "gone" || s === "stuck") return "fail";
  if (s === "running") return "run";
  if (s === "launching") return "launch";
  if (s === "waiting") return "wait";
  if (s === "paused") return "pause";
  return s === "done" ? "done" : "idle";
}

export function workerState(w: TreeWorker, cards: readonly PlacedCard[]): TicketState {
  if (w.done) return "done";
  if (w.thread && cards.some((c) => !c.resolved && c.exception?.thread === w.thread)) return "need";
  const s = ownState(w.status);
  if (s === "idle" && w.gate && cards.some((c) => c.kind === "gate")) return "need";
  return s;
}

export const hasFailed = (t: Ticket): boolean => ticketState(t, []) === "fail";

const LIVE = ["run", "launch", "wait"] as const;

export function ticketState(t: Ticket, cards: readonly PlacedCard[]): TicketState {
  if (t.status === "stuck") return "fail";
  if (cards.length) return "need";
  if (t.done) return "done";
  const all = [ownState(t.status), ...(t.workers ?? []).filter((w) => !w.done).map((w) => workerState(w, cards))];
  for (const k of ["fail", ...LIVE] as const) if (all.includes(k)) return k;
  return all[0] === "pause" ? "pause" : "idle";
}

export function ticketLive(t: Ticket): boolean {
  const own = [t.status, ...(t.workers ?? []).filter((w) => !w.done).map((w) => w.status)].map(ownState);
  return own.some((s) => (LIVE as readonly string[]).includes(s));
}

export function rowState(t: Ticket, cards: readonly PlacedCard[]): RowState {
  const st = ticketState(t, cards);
  return st === "need" && cards.some((c) => FAIL_KINDS.has(c.kind)) ? "blocked" : st;
}

export function isWatcher(t: Ticket): boolean {
  return t.isEpicWatcher === true;
}

export function titleOf(t: Ticket): string {
  return ticketTitle({
    label: t.label,
    title: t.title ?? undefined,
    humanTitle: t.humanTitle ?? undefined,
    gate: t.gate ?? undefined,
  });
}

export function activeSlotsOf(t: Ticket): number {
  if (typeof t.activeSlots === "number") return t.activeSlots;
  if (t.done || t.isEpicWatcher || t.paused) return 0;
  return Math.max(1, (t.workers ?? []).filter((w) => !w.done && !w.paused).length);
}

export function sinceMins(t: Ticket, now: number): number | null {
  const at = Date.parse(t.lastProgressAt ?? t.upAt ?? "");
  return at ? Math.floor((now - at) / 60000) : null;
}

export function minsText(m: number): string {
  return m >= 60 ? `${Math.floor(m / 60)}h` : `${Math.max(0, m)}m`;
}

export function cardsByThread(cards: readonly PlacedCard[]): Map<string, PlacedCard[]> {
  const m = new Map<string, PlacedCard[]>();
  for (const c of cards) {
    const thread = cardThread(c);
    if (!thread) continue;
    const list = m.get(thread) ?? [];
    list.push(c);
    m.set(thread, list);
  }
  return m;
}

export function needsOf(cards: readonly PlacedCard[], fx: FlowIndex, tree: readonly JsonValue[]): Map<string, PlacedCard[]> {
  const m = cardsByThread(cards);
  for (const [k, v] of m) m.set(k, sortCards(v, fx, tree));
  return m;
}

const ORDER: readonly TicketState[] = ["need", "fail", "run", "launch", "wait", "idle", "pause", "done"];

export function openByRank(tickets: readonly Ticket[], needs: Map<string, PlacedCard[]>, cardRank: Map<string, number>): Ticket[] {
  const rank = (t: Ticket): [number, number] => {
    const cs = (t.thread && needs.get(t.thread)) || [];
    return [ORDER.indexOf(ticketState(t, cs)), cs.length ? Math.min(...cs.map((c) => cardRank.get(c.id) ?? 0)) : 0];
  };
  return tickets
    .filter((t) => !t.done)
    .map((t, i) => ({ t, i, r: rank(t) }))
    .sort((a, b) => a.r[0] - b.r[0] || a.r[1] - b.r[1] || a.i - b.i)
    .map((x) => x.t);
}

export interface TicketRow {
  t: Ticket;
  i: number;
  key: string;
  cards: PlacedCard[];
  pending: PlacedCard[];
  snoozed: PlacedCard[];
  open: PlacedCard[];
  n: GraphNode | null;
  st: RowState;
  watcher: boolean;
}

export interface QueuedIssue {
  id: string;
  n: GraphNode | null;
  phase: string[];
}

export interface TicketGroup {
  id: string;
  name: string;
  kind: string;
  sub: string;
  init: InitiativeRollup | null;
  rows: TicketRow[];
  all: TicketRow[];
  attention: boolean;
  stall: number | null;
  queued?: QueuedIssue[];
}

export interface Dispatch {
  tickets: Ticket[];
  every: Ticket[];
  open: Ticket[];
  needs: Map<string, PlacedCard[]>;
  groups: TicketGroup[];
  ticketless: TicketGroup[];
  groupOf: Map<string, string>;
  held: Set<string>;
  attention: Attention;
  waits: Map<string, PlacedCard[]>;
  pends: Map<string, PlacedCard[]>;
}

export const pendingKey = (t: Pick<Ticket, "label">) => `pending:${rawLabel(t)}`;

export const tixKey = (t: Ticket) => t.thread || pendingKey(t);
export const issueRef = (t: Ticket) => t.liveIssue || t.issue;
export const parentRef = (t: Ticket) => t.liveParentIssue || t.parentIssue;
const nodeByRefs = (fx: FlowIndex, ...refs: (string | null | undefined)[]) => {
  for (const r of refs) {
    const n = r ? fx.nodes.get(refKey(r)) : undefined;
    if (n) return n;
  }
  return undefined;
};

function initiativeOf(t: Ticket, fx: FlowIndex, n: GraphNode | null, parents: Set<string>, rootOf: (p: string) => string, epicInit: Map<string, string>): string {
  if (fx.rollups.size) {
    const own = t.thread ? fx.initOfThread.get(t.thread) : undefined;
    const pr = parentRef(t);
    const ownRun = own?.startsWith("epic:") ? epicInit.get(refKey(own.slice(5))) : undefined;
    const ran = ownRun && pr && epicInit.get(refKey(rootOf(pr))) === ownRun ? ownRun : undefined;
    if (ran) return ran;
    if (own && own !== AD_HOC && (n || !own.startsWith("epic:") || !t.tracker || t.tracker === "github")) return own;
    if (n?.initiativeId && fx.rollups.has(n.initiativeId)) return n.initiativeId;
    const p = nodeByRefs(fx, t.parentIssue, t.liveParentIssue);
    if (p?.initiativeId && fx.rollups.has(p.initiativeId)) return p.initiativeId;
    const e = pr ? epicInit.get(refKey(rootOf(pr))) : undefined;
    if (e) return e;
  }
  const parent = parentRef(t);
  if (parent) return `epic:${refKey(rootOf(parent))}`;
  const issue = issueRef(t);
  if (issue && (isWatcher(t) || parents.has(refKey(issue)))) return `epic:${refKey(issue)}`;
  const place = t.repo || t.project?.title;
  return place ? `repo:${place}` : AD_HOC;
}

export function groupInfo(id: string, fx: FlowIndex, open: readonly Ticket[], names: Map<string, string>): Pick<TicketGroup, "name" | "kind" | "sub" | "init"> {
  const i = fx.rollups.get(id);
  if (i) {
    const sub: string[] = [];
    if (i.runId) sub.push(i.runId);
    const epic = i.epicId && i.name !== shortRef(i.epicId) ? `epic ${shortRef(i.epicId)}` : "epic";
    if (i.kind === "epic_run" && i.epicId) sub.push(epic);
    if (i.kind === "epic" && i.epicId) sub.push(`${epic} · no run`);
    if (i.kind === "lane_run") sub.push(`lane ${(i.runId && fx.lanes.get(i.runId)) || i.name}`);
    if (i.kind === "track") sub.push(`track ${id.replace(/^track:/, "")}`);
    if (i.kind === "milestone") sub.push(`milestone${i.dueOn ? ` · due ${i.dueOn}` : ""}`);
    return { name: i.name, kind: i.kind, sub: sub.join(" · "), init: i };
  }
  if (id === AD_HOC) return { name: "Standalone", kind: AD_HOC, sub: "", init: null };
  if (id.startsWith("epic:")) {
    const ref = names.get(id.slice(5)) ?? id.slice(5);
    const e = open.find((t) => refKey(issueRef(t)) === refKey(ref));
    const name = (e && titleOf(e)) || shortRef(ref);
    return { name, kind: "epic", sub: name === shortRef(ref) ? "epic" : `epic ${shortRef(ref)}`, init: null };
  }
  return { name: id.slice(5), kind: "repo", sub: "repo", init: null };
}

export interface HealthContext {
  fx: FlowIndex;
  cards: readonly PlacedCard[];
  snoozed?: readonly PlacedCard[];
  stallThresholdMins: number;
  now: number;
}

export function healthCtx(d: Pick<Dispatch, "attention">, fx: FlowIndex, stallThresholdMins: number, now: number): HealthContext {
  return { fx, cards: d.attention.due, snoozed: d.attention.snoozed, stallThresholdMins, now };
}

export function liveRow(r: TicketRow, waiting?: (node: TreeWorker) => boolean): boolean {
  const workers = (r.t.workers ?? []).filter((w) => !w.done);
  const owner = (c: PlacedCard) => workers.find((w) => !!w.thread && w.thread === (c.worker?.thread ?? c.exception?.thread))?.thread ?? r.t.thread;
  const owners = new Set(r.open.map(owner));
  return [r.t, ...workers].some(node => {
    const s = ownState(node.status);
    return s === "run" || s === "launch" || (s === "wait" && !owners.has(node.thread) && (!waiting || waiting(node)));
  });
}

export interface Health {
  state: string;
  mins: number | null;
}

export function offersOf(g: TicketGroup, ctx: HealthContext, cards: readonly PlacedCard[] = ctx.cards): PlacedCard[] {
  if (!ctx.fx.enabled) return [];
  return cards.filter((c) => !!c.flow?.repo && ctx.fx.nodes.get(refKey(`${c.flow.repo}#${c.flow.number}`))?.initiativeId === g.id);
}

export function looseReports(t: Ticket, cards: readonly PlacedCard[]): PlacedCard[] {
  return t.status !== "stuck" ? [] : cards.filter((c) => c.kind === "report" && !c.resolved && !c.ticket && !c.flow && rawLabel(c) === rawLabel(t));
}

export function healthOf(g: TicketGroup, ctx: HealthContext): Health {
  const held = g.rows.map((r) => (r.cards.length ? r.cards : looseReports(r.t, ctx.cards)));
  if (held.some((cs) => cs.some((c) => FAIL_KINDS.has(c.kind)))) return { state: "blocked_on_operator", mins: null };
  if (held.some((cs) => cs.length)) return { state: "needs_you", mins: null };
  if (offersOf(g, ctx).length) return { state: "needs_you", mins: null };
  const work = g.rows.filter((r) => !r.watcher);
  if (work.some(r => liveRow(r))) return { state: "advancing", mins: null };
  const lim = ctx.stallThresholdMins || 120;
  const ms = work.filter((r) => !r.snoozed.length && !r.pending.length).map((r) => sinceMins(r.t, ctx.now)).filter((m): m is number => m !== null);
  const m = ms.length ? Math.min(...ms) : null;
  if (m !== null && m >= lim) return { state: "stalled", mins: m };
  const waits = g.rows.some((r) => r.snoozed.length) || offersOf(g, ctx, ctx.snoozed ?? []).length > 0;
  return waits ? { state: "snoozed", mins: null } : { state: "idle", mins: null };
}

function groupStall(g: TicketGroup, ctx: HealthContext): number | null {
  const h = healthOf(g, ctx);
  return h.state === "stalled" ? h.mins : null;
}

const holdsOf = (r: TicketRow) => r.n?.transitiveUnlocksCount ?? 0;
const failing = (r: TicketRow) => r.st === "blocked" || r.st === "fail";

export function dispatchOf(
  tree: readonly JsonValue[],
  cards: readonly PlacedCard[],
  fx: FlowIndex,
  opts: { stallThresholdMins: number; now: number; keep?: (t: Ticket) => boolean; held?: ReadonlySet<string>; attention?: Attention },
): Dispatch {
  const tickets = ticketsOf(tree);
  const attention = opts.attention ?? attentionOf(cards, opts.now, opts.held);
  const owed = attention.due;
  const needs = needsOf(owed, fx, tree);
  const waits = cardsByThread(attention.snoozed);
  const pends = cardsByThread(attention.pending);
  const opens = cardsByThread(attention.open);
  const cardRank = new Map(sortCards(owed, fx, tree).map((c, i) => [c.id, i]));
  const every = tickets.filter((t) => !t.done);
  const keep = opts.keep;
  const open = openByRank(keep ? tickets.filter(keep) : tickets, needs, cardRank);
  const parents = new Set(every.map((t) => refKey(parentRef(t))).filter(Boolean));
  const names = new Map<string, string>();
  for (const t of every) for (const r of [issueRef(t), parentRef(t)]) if (r && !names.has(refKey(r))) names.set(refKey(r), r);
  const up = new Map(every.filter((t) => issueRef(t) && parentRef(t)).map((t) => [refKey(issueRef(t)), parentRef(t) as string]));
  const rootOf = (start: string) => {
    let p = start;
    const seen = new Set<string>();
    while (up.has(refKey(p)) && !seen.has(refKey(p))) {
      seen.add(refKey(p));
      p = up.get(refKey(p)) ?? p;
    }
    return p;
  };
  const epicInit = new Map<string, string>();
  for (const t of every.filter(isWatcher)) {
    const refs = [t.issue, t.liveIssue].filter((r): r is string => !!r).map(refKey);
    const n = (t.thread ? fx.byThread.get(t.thread) : undefined) ?? nodeByRefs(fx, t.issue, t.liveIssue);
    const own = [t.thread ? fx.initOfThread.get(t.thread) : undefined, n?.initiativeId].find((id) => {
      const epic = id ? fx.rollups.get(id)?.epicId : undefined;
      return !!epic && refs.includes(refKey(epic));
    });
    if (own) for (const r of refs) epicInit.set(r, own);
  }
  const byId = new Map<string, TicketGroup>();
  const groupOf = new Map<string, string>();
  const placed = (t: Ticket, i: number): [string, TicketRow] => {
    const cs = (t.thread && needs.get(t.thread)) || [];
    const n = (t.thread ? fx.byThread.get(t.thread) : undefined) ?? nodeByRefs(fx, t.issue, t.liveIssue) ?? null;
    const zs = (t.thread && waits.get(t.thread)) || [];
    const ps = (t.thread && pends.get(t.thread)) || [];
    const os = (t.thread && opens.get(t.thread)) || [];
    return [initiativeOf(t, fx, n, parents, rootOf, epicInit), { t, i, key: tixKey(t), cards: cs, pending: ps, snoozed: zs, open: os, n, st: rowState(t, cs), watcher: isWatcher(t) }];
  };
  open.forEach((t, i) => {
    const [id, row] = placed(t, i);
    let g = byId.get(id);
    if (!g) {
      g = { id, ...groupInfo(id, fx, every, names), rows: [], all: [], attention: false, stall: null };
      byId.set(id, g);
    }
    g.rows.push(row);
    groupOf.set(row.key, id);
  });
  const groups = [...byId.values()];
  const full = new Map<string, TicketRow[]>();
  if (keep) {
    every.forEach((t, i) => {
      const [id, row] = placed(t, i);
      full.set(id, [...(full.get(id) ?? []), row]);
    });
  }
  for (const g of groups) {
    g.all = full.get(g.id) ?? g.rows;
    g.attention = g.rows.some((r) => failing(r) || r.st === "need");
    g.stall = g.attention || g.all.some((r) => failing(r) || r.st === "need") ? null : groupStall({ ...g, rows: g.all }, healthCtx({ attention }, fx, opts.stallThresholdMins, opts.now));
  }
  const tier = (g: TicketGroup) =>
    g.kind === AD_HOC
      ? 5
      : g.rows.some(failing)
        ? 0
        : g.attention
          ? 1
          : g.stall !== null
            ? 2
            : g.rows.some((r) => r.st === "run" || r.st === "launch" || r.st === "wait")
              ? 3
              : 4;
  const most = (g: TicketGroup) => Math.max(0, ...g.rows.filter(failing).map(holdsOf));
  const slots = (g: TicketGroup) => g.rows.reduce((n, r) => n + activeSlotsOf(r.t), 0);
  const due = (g: TicketGroup) => g.init?.dueOn || "9999";
  groups.sort(
    (a, b) =>
      tier(a) - tier(b) ||
      (tier(a) === 0 ? most(b) - most(a) : 0) ||
      (tier(a) === 3 ? slots(b) - slots(a) || due(a).localeCompare(due(b)) : 0) ||
      a.name.localeCompare(b.name),
  );
  const held = new Set<string>();
  for (const t of every) for (const k of [t.issue, t.liveIssue, t.thread ? fx.byThread.get(t.thread)?.id : null]) if (k) held.add(refKey(k));
  const ticketless = queuedGroups(fx, every, names, held, (id) => byId.has(id) || full.has(id));
  return { tickets, every, open, needs, groups, ticketless, groupOf, held, attention, waits, pends };
}

export function stalledMembers(fx: FlowIndex, i: InitiativeRollup): Set<string> {
  const run = i.runId ? fx.view?.runs?.find((r) => r.id === i.runId) : undefined;
  return new Set((run?.members ?? []).filter((e) => e.status === "stalled").map((e) => refKey(`${e.repo}#${e.number}`)));
}

function queuedGroups(fx: FlowIndex, every: readonly Ticket[], names: Map<string, string>, held: ReadonlySet<string>, grouped: (id: string) => boolean): TicketGroup[] {
  if (!fx.enabled) return [];
  const live = new Set(every.map((t) => t.thread).filter(Boolean));
  return [...fx.rollups.values()].flatMap((i): TicketGroup[] => {
    if (i.id === AD_HOC || i.completed || grouped(i.id) || (i.ticketThreads ?? []).some((th) => live.has(th))) return [];
    const p = i.progress;
    const node = (id: string) => fx.nodes.get(refKey(id)) ?? null;
    const listed = new Set([...p.graphReady, ...p.graphWaiting, ...p.graphSkipped, ...p.graphDone].map(refKey));
    const root = i.epicId ? node(i.epicId) : null;
    const rootQueued = root && root.initiativeId === i.id && root.state !== "closed" && !listed.has(refKey(root.id)) && (root.flowList === "queue" || root.flowList === "blocked") ? [root.id] : [];
    const inQueue = (id: string) => node(id)?.flowList === "queue";
    const progress = { ...p, graphReady: [...p.graphReady, ...rootQueued.filter(inQueue)], graphWaiting: [...p.graphWaiting, ...rootQueued.filter((id) => !inQueue(id))] };
    const ready = new Set(progress.graphReady.map(refKey));
    const stalled = stalledMembers(fx, i);
    const seen = new Set<string>();
    const queued = [...progress.graphReady, ...progress.graphWaiting, ...p.graphSkipped]
      .filter((id) => !held.has(refKey(id)) && !seen.has(refKey(id)) && !!seen.add(refKey(id)))
      .map((id): QueuedIssue => {
        const n = node(id);
        const stall = stalled.has(refKey(id));
        const phase = [!stall && (ready.has(refKey(id)) || n?.ready) ? "ready" : "", stall || n?.flowList === "blocked" ? "blocked" : "", n?.external ? "external" : ""].filter(Boolean);
        return { id, n, phase };
      });
    if (!queued.some((q) => q.phase.includes("ready") || q.phase.includes("blocked"))) return [];
    return [{ id: i.id, ...groupInfo(i.id, fx, every, names), init: { ...i, progress }, rows: [], all: [], attention: false, stall: null, queued }];
  });
}
