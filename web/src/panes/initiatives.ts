import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import { cardKey } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { WaitKind } from "../api/generated/WaitKind";
import type { WaitReason } from "../api/generated/WaitReason";
import type { WaitSetting } from "../api/generated/WaitSetting";
import type { WaitTarget } from "../api/generated/WaitTarget";
import { activityOf, type ActivityKind } from "./activity";
import type { InspectTarget } from "./inspect";
import type { Milestone, Placer } from "./movement";
import { FAIL_KINDS, knownCardWord, plain, refKey, rootTail, shortRef, type FlowIndex } from "./needs";
import { taskTitle } from "./glanceBrief";
import type { LastNote } from "./issues";
import { prRepoName, routeOf, shortLabel } from "./prs";
import { wakeText, wakeTime } from "./snooze";
import { issueId, WAIT_WORD } from "./queue";
import { runHeld, startOrder } from "./queueLead";
import {
  activeSlotsOf,
  AD_HOC,
  groupInfo,
  healthOf,
  looseReports,
  liveRow,
  offersOf,
  minsText,
  ownState,
  pendingKey,
  rowState,
  sinceMins,
  stalledMembers,
  titleOf,
  tixKey,
  type Dispatch,
  type Health,
  type HealthContext,
  type Ticket,
  type TicketGroup,
  type TicketRow,
  type TreeWorker,
} from "./tickets";

export type Mark = "fail" | "need" | "pause" | "adv" | "idle";

const HEALTH: Record<string, [Mark, string]> = {
  blocked_on_operator: ["fail", "Blocked on you"],
  needs_you: ["need", "Needs you"],
  stalled: ["pause", "Stalled"],
  snoozed: ["idle", "Snoozed"],
  advancing: ["adv", "Advancing"],
  idle: ["idle", "Idle"],
  done: ["idle", "Done"],
};

const UNCONFIRMED = "Status unconfirmed";

const TALLY: Record<string, string> = { idle: "idle", pause: "paused" };

export interface Counts {
  done: number;
  total: number | null;
  running: number;
  blocked: number;
  failed: number;
  needs: number;
  idle: number;
  paused: number;
  waiting: number;
  ready: number;
  readyIds: string[];
  skipped: number;
}

export type Seg = "g-done" | "g-run" | "g-blk" | "g-need" | "g-stall" | "g-wait" | "g-skip";

export interface Progress {
  lead: string;
  rest: string;
  segs: [Seg, number][];
  sum: number;
}

export interface Phase {
  fact: string;
  ref: string;
  code: ActivityKind;
  label: string;
}

export type WaitCode = "external_approval" | "missing_input" | "ci" | "review";

export const WAIT_LABELS: Readonly<Record<WaitCode, string>> = {
  external_approval: "Waiting for approval",
  missing_input: "Waiting for input",
  ci: "Waiting for CI",
  review: "Waiting for review",
};

const PROVIDER_WORD: Readonly<Record<string, string>> = { typesafe: "TypeSafe Jev", unridden: "the local model" };

const PR_WAITS = {
  ci: { chip: WAIT_LABELS.ci, label: WAIT_LABELS.ci, source: "pull request checks" },
  queue: { chip: "Merge queue", label: "In the merge queue", source: "merge queue status" },
  readiness: { chip: "PR readiness", label: "Waiting for PR readiness", source: "pull request readiness" },
};

interface PrWait {
  code: keyof typeof PR_WAITS;
  ref: string;
  lastKnown?: string;
}

function prWaits(node: TreeWorker): PrWait[] {
  const { pr: target, head } = node.readyWait ?? {};
  const waits: PrWait[] = target ? [{ code: "readiness", ref: target }] : [];
  for (const pr of [node.pr, ...node.otherPrs ?? []]) {
    const code = pr?.state === "queued" ? "queue" : pr?.state === "open" && pr.readiness?.checks === "pending" ? "ci" : null;
    if (!pr || !code) continue;
    const host = pr.url?.match(/^https?:\/\/([^/@]+)\/[^?#]+\/-\/merge_requests\//i)?.[1];
    const repo = prRepoName(pr);
    const ref = pr.number ? `${host ? host + "/" : ""}${repo}#${pr.number}` : "";
    if (target && refKey(ref) === refKey(target)) {
      if (head && pr.head && (head.startsWith(pr.head) || pr.head.startsWith(head))) {
        waits[0] = { code: "readiness", ref: target, lastKnown: code === "ci" ? "CI pending" : "Queued for merge" };
      }
    } else waits.push({ code, ref });
  }
  return waits;
}

export interface Wait {
  fact: string;
  ref: string;
  code: WaitCode | keyof typeof PR_WAITS;
  label: string;
  inferred: boolean;
  source: string;
}

interface Prerequisite {
  id: string;
  title: string | null;
  basePr?: number;
}

export interface DependencyBlock {
  issue: GraphNode;
  unlisted: boolean;
  confirmed: boolean;
  requirements: Prerequisite[];
}

export function requirementLabel({ id, title, basePr }: Prerequisite) {
  return [id, title, basePr && `Stacked on PR #${basePr}`].filter(Boolean).join(" · ");
}

export function dependencyRemainder({ unlisted, requirements }: DependencyBlock, shown: number) {
  if (unlisted) return " + more";
  return requirements.length > shown ? ` +${requirements.length - shown} more` : "";
}

interface GroupStatus {
  dependency?: DependencyBlock;
  mark: Mark;
  word: string;
  silent?: number | null;
  blocker?: string;
  queuedIssue?: GraphNode;
}

export interface InitRow extends GroupStatus {
  silent: number | null;
  id: string;
  name: string;
  meta: string;
  tag: string | null;
  current: boolean;
  motion: string;
  motionSource: "worker" | "ticket" | null;
  idleTask?: { title: string; minutes: number | null };
  delay?: string;
  briefDelay?: string;
  checksOnly?: boolean;
  nextWake?: string;
  firstWait?: string;
  progress: Progress;
  keys: string[];
  slots: number;
  watchers: number;
  attention: Attention;
  aside: Attention;
  asks: InitAsk[];
  offers: InitAsk[];
  foot: boolean;
  open: number;
  done: number;
  total: number | null;
  more: boolean;
  ready: number;
  readyIds: string[];
  workers: WorkLink[];
  tickets: WorkLink[];
  stale: boolean;
  launching: number;
  runId: string | null;
  phases: Phase[];
  waits: Wait[];
  queued: number | null;
  blockedIds: string[];
}

export interface Attention {
  text: string;
  tone: "" | "a-blk" | "a-stall";
  facts: string[];
}

export interface InitAsk {
  card: PlacedCard;
  target: string;
  nth: number;
}

export type InitContext = HealthContext;

export function trackerOf(g: TicketGroup): string | null {
  if (g.init) return null;
  const ts = new Set(g.rows.map((r) => r.t.tracker || "github"));
  if (ts.size !== 1) return null;
  const t = [...ts][0];
  return t === "jira" ? "Jira" : t === "gitlab" ? "GitLab" : null;
}

export function countsOf(g: TicketGroup, tag: string | null, held: ReadonlySet<string> = new Set()): Counts {
  const p = tag ? undefined : g.init?.progress;
  const live = new Set([...held, ...g.rows.map((r) => refKey(r.n?.id ?? r.t.issue))]);
  const graphOnly = (ids: readonly string[] | undefined) => (ids ?? []).filter((id) => !live.has(refKey(id))).length;
  const reopened = (p?.graphDone?.length ?? 0) - graphOnly(p?.graphDone);
  const readyIds = (p?.graphReady ?? []).filter((id) => !live.has(refKey(id))).map(refKey);
  const c: Counts = {
    done: (p?.done || 0) - reopened,
    total: typeof p?.total === "number" ? p.total : null,
    running: 0,
    blocked: 0,
    failed: 0,
    needs: 0,
    idle: 0,
    paused: 0,
    waiting: graphOnly(p?.graphWaiting),
    ready: readyIds.length,
    readyIds,
    skipped: graphOnly(p?.graphSkipped),
  };
  const key: Record<string, keyof Omit<Counts, "total">> = {
    run: "running",
    launch: "running",
    blocked: "blocked",
    fail: "failed",
    need: "needs",
    idle: "idle",
    pause: "paused",
    wait: "waiting",
  };
  for (const r of g.rows) if (!r.watcher) c[key[r.st] ?? "idle"]++;
  return c;
}

export function progressOf(g: TicketGroup, c: Counts, asks = true): Progress {
  const open = g.rows.filter((r) => !r.watcher);
  const only = open.length === 1 ? open[0] : undefined;
  const route = only && !trackerOf(g) ? routeOf(only.t) : null;
  const parts: [number, string][] = [
    [route && c.total === null ? route.merged : 0, "merged"],
    [c.running, "running"],
    [c.blocked, "blocked"],
    [c.failed, "failed"],
    [asks ? c.needs : 0, "needs you"],
    [c.idle, "idle"],
    [c.paused, "paused"],
    [route && c.total === null ? Math.max(0, route.of - route.step) : 0, "to go"],
    [c.waiting, "waiting"],
    [c.ready, "ready"],
    [c.skipped, "skipped"],
  ];
  const rest = parts.filter(([n]) => n > 0).map(([n, w]) => `${n} ${w}`);
  const due = g.kind === "milestone" && g.init?.dueOn ? g.init.dueOn.slice(0, 10) : "";
  if (due) rest.push(`due ${due}`);
  const segs: [Seg, number][] = [
    ["g-done", c.done],
    ["g-run", c.running],
    ["g-blk", c.blocked + c.failed],
    ["g-need", c.needs],
    ["g-stall", c.idle + c.paused],
    ["g-wait", c.waiting + c.ready],
    ["g-skip", c.skipped],
  ];
  const sum = segs.reduce((a, [, n]) => a + n, 0);
  const lead = c.total !== null
    ? `${c.done}/${Math.max(c.total, sum)}${g.init?.progress.moreSubIssues ? "+" : ""} done`
    : route ? `Step ${route.step}/${route.of}` : !g.rows.length ? `${queuedCount(c)} open · ? total` : `${open.length} open`;
  return { lead, rest: rest.join(" · "), segs: segs.filter(([, n]) => n > 0), sum };
}

const queuedCount = (c: Counts) => c.waiting + c.ready + c.skipped;

function joinRefs(refs: string[]): string {
  return refs.map((x, i) => (i ? rootTail(refs[i - 1] ?? "", x) : shortRef(x))).join("/");
}

function asksOf(g: TicketGroup): InitAsk[] {
  const carded = g.rows.filter((r) => r.cards.length).sort((a, b) => Number(b.st === "blocked") - Number(a.st === "blocked"));
  const seen = new Set<string>();
  return carded.flatMap((r) => r.cards.flatMap((card, i) => (seen.has(cardKey(card)) || !seen.add(cardKey(card)) ? [] : [{ card, target: r.t.label, nth: r.cards.length > 1 ? i + 1 : 0 }])));
}

export function snoozedOf(g: TicketGroup): PlacedCard[] {
  const seen = new Set<string>();
  return g.rows.flatMap((r) => r.snoozed).filter((c) => !seen.has(cardKey(c)) && !!seen.add(cardKey(c)));
}

const runFact = (r: TicketRow) => `${r.t.label} running`;

function parked(t: Ticket): boolean {
  const from = t.latest?.thread;
  return t.paused === true || (t.workers ?? []).some((w) => !w.done && w.paused === true && !!from && w.thread === from);
}

function phasesOf(g: TicketGroup): Phase[] {
  const by = new Map<string, Phase | null>();
  for (const r of g.rows) {
    if (r.watcher || r.st !== "run") continue;
    const fact = runFact(r);
    const act = parked(r.t) ? null : activityOf(r.t);
    by.set(fact, act && !by.has(fact) ? { fact, ref: r.t.label, ...act } : null);
  }
  return [...by.values()].filter((p): p is Phase => p !== null);
}

const quietRow = (r: TicketRow) => !r.watcher && !r.cards.length && !r.pending.length && !r.snoozed.length;

function silentRows(g: TicketGroup): TicketRow[] {
  return g.rows.filter((r) => quietRow(r) && (r.st === "idle" || r.st === "pause"));
}

function silentMembers(g: TicketGroup, now: number): (readonly [TicketRow, number])[] {
  return g.rows
    .filter((r) => quietRow(r) && r.st === "idle" && !unread(r.t) && !expectedWait(r.t))
    .map((r) => [r, sinceMins(r.t, now)] as const)
    .filter((x): x is readonly [TicketRow, number] => x[1] !== null);
}

function silentFact(health: Health, quiet: readonly TicketRow[]): string {
  const refs = quiet.map((r) => r.t.issue || r.t.label);
  return `Silent ${minsText(health.mins ?? 0)}${refs.length ? ` (${joinRefs(refs)})` : ""} · no card`;
}

function idleFact(r: TicketRow, now: number): string {
  const m = sinceMins(r.t, now);
  return `${r.t.label} ${TALLY[r.st] ?? r.st}${m !== null ? ` ${minsText(m)}` : ""}`;
}

const PROTOCOL_GATES = new Set(["merge", "review", "user", "epic_run"]);
const protocolGate = (g: string) => PROTOCOL_GATES.has(g) || g.startsWith("delivery:") || g.startsWith("relay:");
const isWaitCode = (c: unknown): c is WaitCode => typeof c === "string" && Object.hasOwn(WAIT_LABELS, c);

function waitOf(t: Ticket): Omit<Wait, "fact"> | null {
  const nodes = [t, ...(t.workers ?? []).filter((w) => !w.done)];
  if (nodes.some((x) => x.paused === true || x.status === "paused")) return null;
  const ref = t.label;
  for (const node of nodes) {
    const code = prWaits(node)[0]?.code;
    if (code) return { ref, code, label: PR_WAITS[code].chip, inferred: false, source: `Wait of ${ref}, from its ${PR_WAITS[code].source}` };
  }
  if (nodes.some((x) => !!x.gate && protocolGate(x.gate))) return null;
  const gated = nodes.filter((x): x is TreeWorker & { gate: string } => !!x.gate);
  const codes = new Set(gated.map((x) => x.inferredWait?.reason));
  const code = codes.size === 1 ? [...codes][0] : undefined;
  const first = gated[0];
  if (!first || !isWaitCode(code)) return null;
  const by = PROVIDER_WORD[first.inferredWait?.provider ?? ""] ?? "the decision model";
  const label = WAIT_LABELS[code];
  return { ref, code, label: `Likely ${label.charAt(0).toLowerCase()}${label.slice(1)}`, inferred: true, source: `Wait of ${ref}, inferred by ${by} from its open wait "${first.gate.replace(/_+/g, " ").trim()}"` };
}

function waitsOf(g: TicketGroup, health: Health, ctx: InitContext): Wait[] {
  const by = new Map<string, Wait | null>();
  const add = (fact: string, r: TicketRow) => {
    const w = r.st === "idle" || r.st === "wait" ? waitOf(r.t) : null;
    by.set(fact, w && !by.has(fact) ? { fact, ...w } : null);
  };
  const quiet = health.state === "stalled" ? silentRows(g) : [];
  const only = quiet.length === 1 ? quiet[0] : undefined;
  if (only) add(silentFact(health, quiet), only);
  else for (const r of g.rows) if (quietRow(r)) add(idleFact(r, ctx.now), r);
  return [...by.values()].filter((w): w is Wait => w !== null);
}

function attentionOf(g: TicketGroup, health: Health, ctx: InitContext, asks: readonly InitAsk[] | null = null): Attention {
  const facts: string[] = [];
  let tone: Attention["tone"] = "";
  const carded = g.rows.filter((r) => r.cards.length).sort((a, b) => Number(b.st === "blocked") - Number(a.st === "blocked"));
  const seen = new Set<string>();
  if (!asks) {
    for (const r of carded) {
      if (r.cards.every((c) => seen.has(cardKey(c)))) continue;
      for (const c of r.cards) seen.add(cardKey(c));
      const first = r.cards[0];
      facts.push(`${r.t.label} ${(first ? (knownCardWord(first) ?? "card") : "card").toLowerCase()}`);
    }
    if (carded.some((r) => r.st === "blocked")) tone = "a-blk";
  }
  if (health.state === "stalled") {
    facts.push(silentFact(health, silentRows(g)));
    tone = tone || "a-stall";
  }
  for (const i of ctx.fx.rollups.values()) {
    if (i.id === g.id) continue;
    for (const e of i.crossGroupEdgesOut ?? []) if (e.toInitiativeId === g.id) facts.push(`${shortRef(e.toIssue)} held by ${shortRef(e.fromIssue)}`);
  }
  const listed = new Set(snoozedOf(g).map(cardKey));
  const waits = listed.size + offersOf(g, ctx, ctx.snoozed ?? []).filter((c) => !listed.has(cardKey(c))).length;
  if (waits) facts[health.state === "snoozed" ? "unshift" : "push"](`${waits} snoozed`);
  if (health.state !== "stalled") for (const r of silentRows(g)) facts.push(idleFact(r, ctx.now));
  const asked = !!asks?.length;
  if (!facts.length && !asked) for (const r of g.rows) if (!r.watcher && r.st === "run") facts.push(runFact(r));
  const all = [...new Set(facts)];
  return { text: all.slice(0, asked ? 1 : 2).join(" · "), tone, facts: all };
}

function clashes(open: readonly Ticket[]): Set<string> {
  const owners = new Map<string, Set<string>>();
  for (const t of open) {
    const m = /^(.*)\/([^/\s]+)#\d+$/.exec(t.issue ?? "");
    if (!m) continue;
    const k = (m[2] ?? "").toLowerCase();
    const set = owners.get(k) ?? new Set<string>();
    set.add((m[1] ?? "").toLowerCase());
    owners.set(k, set);
  }
  return new Set([...owners].filter(([, o]) => o.size > 1).map(([k]) => k));
}

function keysOf(g: TicketGroup, clash: Set<string>): string[] {
  const at = (x: string): [string, number] => {
    const m = /^(.*)#(\d+)$/.exec(x);
    return m ? [(m[1] ?? "").toLowerCase(), Number(m[2])] : [x.toLowerCase(), 0];
  };
  const refs = g.rows
    .map((r) => r.t.issue || r.t.label || "")
    .filter(Boolean)
    .sort((a, b) => {
      const [ra, na] = at(a);
      const [rb, nb] = at(b);
      return ra < rb ? -1 : ra > rb ? 1 : na - nb;
    });
  const name = (x: string) => {
    const m = /([^/\s]+)#\d+$/.exec(x);
    return m && clash.has((m[1] ?? "").toLowerCase()) ? x : shortRef(x);
  };
  return refs.map((x, i) => {
    const t = i ? rootTail(refs[i - 1] ?? "", x) : "";
    return t.startsWith("#") ? t : name(x);
  });
}

export function rollupGroup(id: string, fx: FlowIndex): TicketGroup | null {
  if (!fx.enabled || id === AD_HOC || !fx.rollups.has(id)) return null;
  return { id, ...groupInfo(id, fx, [], new Map()), rows: [], all: [], attention: false, stall: null };
}

function withRollups(groups: TicketGroup[], fx: FlowIndex): TicketGroup[] {
  const live = new Set(groups.map((g) => g.id));
  const extra = [...fx.rollups.keys()].flatMap((id) => {
    const g = live.has(id) ? null : rollupGroup(id, fx);
    return g ? [g] : [];
  });
  extra.sort((a, b) => Number(!!a.init?.completed) - Number(!!b.init?.completed));
  return [...groups, ...extra];
}

export function graphBlocked(n: GraphNode | null | undefined, fx: FlowIndex): boolean {
  if (!n || n.state === "closed") return false;
  return n.external || n.flowList === "blocked" || fx.stackBases.has(refKey(n.id)) ||
    (n.blockedBy ?? []).some((id) => fx.nodes.get(refKey(id))?.state !== "closed");
}

function confirmedTicket(ticket: Ticket): Ticket {
  if (!unread(ticket)) return ticket;
  const confirmed = <T extends TreeWorker>(node: T) => node.statusStale ? { ...node, status: "unknown" } : node;
  return { ...(ticket.launch === "stuck" ? ticket : confirmed(ticket)), workers: (ticket.workers ?? []).map(confirmed) };
}

function liveHealthGroup(g: TicketGroup): TicketGroup {
  const rows = g.rows.map((r) => {
    const t = confirmedTicket(r.t);
    const cards = r.cards.filter((c) => !c.escalation?.recovered);
    return cards.length === r.cards.length && t === r.t ? r : { ...r, t, cards, st: rowState(t, cards) };
  });
  return { ...g, rows };
}

const blind = (x: TreeWorker) => x.status === "unknown" || !!x.statusStale;
const running = (x: TreeWorker) => !x.done && x.status === "running" && !blind(x);

function busyStall(t: Ticket, asks: readonly PlacedCard[]) {
  const busy = Date.parse(t.busySince ?? "");
  if (!busy) return;
  const spell = Math.max(busy, Date.parse(t.upAt ?? "") || 0);
  return asks.find(c => !c.resolved && !c.escalation?.recovered && c.watch?.cause === "busyStall" && Date.parse(c.watch.since) >= spell);
}

function motionOf(g: TicketGroup): Pick<InitRow, "motion" | "motionSource"> {
  const active = g.rows.filter(({ watcher, t, open }) => !watcher && (t.workers?.some(running) || (running(t) && !busyStall(t, open))));
  const first = active.find(r => r.t.workers?.some(running)) ?? active[0];
  if (!first) return { motion: "", motionSource: null };
  const worker = first.t.workers?.find(running);
  const parent = busyStall(first.t, first.open) ? null : titleOf(first.t) || first.n?.title;
  const task = worker?.humanTitle || worker?.title || parent || worker?.label || first.t.label;
  return {
    motion: [task, active.length > 1 && `+${active.length - 1} more`].filter(Boolean).join(" · "),
    motionSource: worker ? "worker" : "ticket",
  };
}

function knownWaits(t: Ticket) {
  let parent: string | undefined;
  return [t, ...(t.workers ?? [])].flatMap<{ text: string; repeated?: boolean; checking?: boolean }>(node => {
    if (node.done) return [];
    const ref = node === t ? t.label : workLink(t, node).label;
    const name = blind(node) ? ref + " · Last known" : ref;
    if (node.paused || node.status === "paused") return [{ text: name + " · Paused" }];
    if (node.status !== "waiting" && node.status !== "idle") return [];
    if (node.gate === "review") return [{ text: name + " · " + WAIT_LABELS.review }];
    const waits = prWaits(node);
    return waits.map(({ code, ref, lastKnown }, i) => {
      const label = node.readyWait && i > 0 && code === "ci" ? "Checks pending" : PR_WAITS[code].label;
      const text = [name, waits.length > 1 && ref, label, lastKnown && "Last known", lastKnown].filter(Boolean).join(" · ");
      if (waits.length !== 1 || !node.pr?.url || node.otherPrs?.length || node.readyWait || blind(node)) return { text };
      if (node === t) parent = label;
      const repeated = node !== t && label === parent && node.pr.url === t.pr?.url && node.pr.head === t.pr.head && node.label === t.label + " PR 1/1";
      return { text, repeated, checking: code === "ci" };
    });
  });
}

function blockerOf(g: TicketGroup, fx: FlowIndex): string | GraphNode | DependencyBlock {
  const graph = new Set<string>();
  for (const r of g.rows) {
    const failed = failureOf(r.t);
    if (failed) return `${failed.reason} · ${titleOf(r.t) || r.t.label}`;
    const ask = r.cards.find(a => FAIL_KINDS.has(a.kind));
    if (ask) return `${r.t.label} · ${ask.cause || plain(ask.ask ?? "") || "Waiting for your reply"}`;
    if (r.pending.some(a => FAIL_KINDS.has(a.kind))) return `${r.t.label} · Reply pending`;
    if (r.n) graph.add(refKey(r.n.id));
  }
  const i = g.init;
  if (i?.epicId) graph.add(refKey(i.epicId));
  for (const id of i?.progress.graphWaiting ?? []) graph.add(refKey(id));
  const blocked: GraphNode[] = [];
  for (const key of graph) {
    const n = fx.nodes.get(key);
    if (!n || !graphBlocked(n, fx)) continue;
    blocked.push(n);
    const deps = new Map<string, Prerequisite>();
    const add = (id: string, basePr?: number | null) => {
      const ref = refKey(id);
      const node = fx.nodes.get(ref);
      if (!basePr && node?.state === "closed") return;
      if (!deps.has(ref) || basePr) deps.set(ref, { id: node?.id ?? id, title: node?.title ?? null, basePr: basePr ?? undefined });
    };
    for (const id of n.blockedBy ?? []) add(id);
    for (const edge of fx.stackBases.get(key) ?? []) add(edge.to, edge.basePr);
    if (!deps.size) continue;
    const requirements = [...deps.values()];
    const unlisted = n.moreBlockers || !!n.warnings?.some(w => w.kind === "unresolved" && (!w.role || w.role === "blocker"));
    const confirmed = !unlisted && requirements.every(({ id, basePr }) => {
      const state = fx.nodes.get(refKey(id))?.state;
      return state === "open" || (state === "closed" && !!basePr);
    });
    return { issue: n, unlisted, confirmed, requirements };
  }
  if (blocked.length > 1 && blocked.every(n => n.external)) return `${blocked.length} issues have external blockers`;
  const first = blocked[0];
  if (first) return first.external ? `${first.label} · External blocker` : first;
  const stopped = g.rows.find(r => r.t.status === "blocked" || r.st === "blocked");
  if (stopped?.snoozed.some(a => FAIL_KINDS.has(a.kind))) return "Blocker snoozed";
  if (stopped) return i?.health.state === "blocked" && i.health.reason || `${stopped.t.label} blocked · ${titleOf(stopped.t) || "Cause unknown"}`;
  return g.queued?.some((q) => q.phase.includes("blocked")) ? "Blocked in queue" : "";
}

function rollupStatus(g: TicketGroup, fx: FlowIndex, c: Counts, held: ReadonlySet<string>): GroupStatus | null {
  const blocker = blockerOf(g, fx);
  if (blocker || c.blocked || c.failed) {
    const operator = g.rows.some(r => r.cards.some(a => FAIL_KINDS.has(a.kind)));
    const status = { mark: "fail", word: operator ? "Blocked on you" : "Blocked" } as const;
    if (typeof blocker === "string") return { ...status, blocker };
    if (!("requirements" in blocker)) return { ...status, queuedIssue: blocker };
    const { issue, requirements } = blocker;
    const first = requirements[0]!;
    const others = dependencyRemainder(blocker, 1);
    const description = `${issue.label} needs ${shortRef(first.id)}${others}${first.title ? ` · ${first.title}` : ""}`;
    return { ...status, dependency: blocker, blocker: description };
  }
  const i = g.init;
  if (!i) return null;
  if (g.rows.length) {
    const stalled = stalledMembers(fx, i);
    const id = i.progress.graphWaiting?.find(id => stalled.has(refKey(id)) && !held.has(refKey(id)));
    return id ? { mark: "fail", word: "Blocked", blocker: shortRef(id) + " · Stalled in run" } : null;
  }
  if (i.completed === true && c.total && c.done === c.total && !i.progress.moreSubIssues) return { mark: "idle", word: "Completed" };
  if (c.ready) return { mark: "idle", word: "Ready" };
  if (c.waiting) return { mark: "idle", word: "Waiting" };
  return null;
}

interface WorkLink {
  key: string;
  label: string;
  target: InspectTarget;
}

function workLink(t: Ticket, w?: TreeWorker): WorkLink {
  const worker = w?.thread || w?.label || null;
  return {
    key: JSON.stringify([t.launchId ?? tixKey(t), worker]),
    label: w ? `${t.label} · ${w.label || worker || "Worker"}` : t.label,
    target: t.thread ? { kind: "ticket", key: t.thread, worker } : { kind: "issue", key: pendingKey(t) },
  };
}

function healthLabel(health: Health): GroupStatus {
  const [mark, word] = HEALTH[health.state] ?? ["idle", "Idle"];
  return { mark, word, silent: health.mins };
}

export function initRows(d: Dispatch, ctx: InitContext, includeRollups = false): InitRow[] {
  const clash = clashes(d.open);
  const rowOf = (source: TicketGroup): InitRow => {
    const g = liveHealthGroup(source);
    const tag = trackerOf(g);
    const health = healthOf(g, ctx);
    const adHoc = g.kind === AD_HOC;
    const asks = asksOf(source);
    const offers = offersOf(g, ctx);
    const counts = countsOf(g, tag, d.held);
    const status = rollupStatus(g, ctx.fx, counts, d.held);
    let label = status ?? healthLabel(health);
    const progress = progressOf(g, counts, false);
    const n = g.rows.length;
    const work = g.rows.filter((r) => !r.watcher);
    const uncertain = source.rows.find(r => unread(r.t));
    const last = uncertain && failureOf(uncertain.t);
    const snoozes = new Set([...snoozedOf(g), ...offersOf(g, ctx, ctx.snoozed ?? [])].map(cardKey));
    const waits = snoozes.size ? d.attention.waits.filter(w => snoozes.has(w.key)) : [];
    const known = source.rows.flatMap(r => r.watcher ? [] : knownWaits(r.t));
    const delays: { text?: string; repeated?: boolean }[] = [
      { text: uncertain && [uncertain.t.label, UNCONFIRMED, last && `Last known · ${last.reason}`].filter(Boolean).join(" · ") },
      ...known,
      ...waits.map(w => ({ text: [w.target, w.reason, `Wakes ${wakeText(w.wakes, ctx.now)}`].filter(Boolean).join(" · ") })),
    ];
    const describe = (brief: boolean) => delays.flatMap(d => !d.text || (brief && d.repeated) ? [] : [d.text]).join(" · ");
    const delay = describe(false);
    const briefDelay = known.some(w => w.repeated) ? describe(true) : undefined;
    if (!n && label.mark !== "fail") {
      if (offers.length) label = { mark: "need", word: "Needs you" };
      else if (waits.length) label = { mark: "idle", word: "Snoozed" };
    }
    const { motion, motionSource } = motionOf(g);
    const alone = work.length === 1 ? work[0] : null;
    const idleTitle = alone && quietRow(alone) && !motion && !delay && alone.st === "idle" && (titleOf(alone.t) || alone.n?.title);
    const launching = work.filter((r) => (!!r.t.launch && r.t.launch !== "stuck") || ownState(r.t.status) === "launch").length;
    if (!motion && ((label.mark === "adv" && !launching) ||
        (label.mark === "pause" && work.every(r => unread(r.t) || expectedWait(r.t) || !quietRow(r))))) {
      label = { mark: "idle", word: uncertain ? UNCONFIRMED : "Waiting" };
    }
    if (label.mark !== "fail" && !offers.length && g.rows.some(r => busyStall(r.t, r.open)) &&
        g.rows.every(r => r.cards.every(card => card.watch?.cause === "busyStall"))) {
      label = { mark: "pause", word: "Stalled" };
    }
    return {
      id: g.id,
      name: adHoc ? "Standalone" : g.name,
      meta: adHoc ? `non-initiative${progress.lead.endsWith(" open") ? "" : ` · ${n} ${n === 1 ? "ticket" : "tickets"}`}` : g.kind === "milestone" ? "milestone" : g.sub,
      tag,
      ...label,
      silent: label.silent ?? null,
      current: !adHoc && (n > 0 || !!source.queued),
      motion,
      motionSource,
      idleTask: idleTitle && alone ? { title: idleTitle, minutes: sinceMins(alone.t, ctx.now) } : undefined,
      delay,
      briefDelay,
      checksOnly: !uncertain && !waits.length && known.length > 0 && known.every(w => w.checking),
      nextWake: waits.length ? wakeTime(Math.min(...waits.map(w => w.wakes)), ctx.now) : undefined,
      firstWait: known[0]?.text,
      progress,
      keys: keysOf(g, clash),
      slots: g.rows.reduce((s, r) => s + activeSlotsOf(r.t), 0),
      watchers: g.rows.filter((r) => r.watcher).length,
      attention: attentionOf(g, health, ctx),
      aside: attentionOf(g, health, ctx, asks),
      asks,
      offers: offers.map((card) => ({ card, target: card.flow ? shortRef(`${card.flow.repo}#${card.flow.number}`) : card.label || card.id, nth: 0 })),
      foot: adHoc,
      open: work.length,
      done: counts.done,
      total: counts.total === null ? null : Math.max(counts.total, progress.sum),
      more: counts.total !== null && g.init?.progress.moreSubIssues === true,
      ready: counts.ready,
      readyIds: counts.readyIds,
      tickets: g.rows.map(({ t }) => workLink(t)),
      workers: g.rows.flatMap(({ t }) => (t.workers ?? []).filter(running).map((w) => workLink(t, w))),
      stale: !!uncertain,
      launching,
      runId: g.init?.runId ?? null,
      phases: phasesOf(g),
      waits: waitsOf(g, health, ctx),
      queued: n ? null : queuedCount(counts),
      blockedIds: (g.queued ?? []).filter((q) => q.phase.includes("blocked")).map((q) => refKey(q.id)),
    };
  };
  const groups = [...d.groups.filter((g) => g.kind !== AD_HOC), ...d.ticketless, ...d.groups.filter((g) => g.kind === AD_HOC)];
  return (includeRollups ? withRollups(groups, ctx.fx) : groups).map(rowOf);
}

export type InvKind = "failed" | "stuck" | "gone" | "escalated" | "blocker" | "stalled" | "silent";

export interface Investigation {
  stall?: string;
  key: string;
  init: string;
  name: string;
  kind: InvKind;
  reason: string;
  mins: number | null;
  work: string;
  impact: string;
  holds: number;
  ask: string | null;
  thread: string | null;
  worker: string | null;
  pending: string | null;
  trace: string | null;
}

export const INV_SHAPE: Record<InvKind, "pause" | "fail" | "alert"> = {
  silent: "pause",
  stalled: "pause",
  failed: "fail",
  stuck: "fail",
  gone: "fail",
  escalated: "alert",
  blocker: "alert",
};

export function invWord(x: Investigation): string {
  const dur = x.mins !== null ? minsText(x.mins) : "";
  return dur ? `${x.reason} ${dur}` : x.reason;
}

export function invTarget(x: Investigation): InspectTarget {
  if (x.thread) return { kind: "ticket", key: x.thread, worker: x.worker, card: x.ask };
  return x.pending ? { kind: "issue", key: x.pending } : { kind: "init", key: x.init };
}

export interface InvContext extends InitContext {
  graph: FlowIndex;
  graphStale: boolean;
  graphGroups: boolean;
  t3Down: boolean;
}

interface Failure {
  kind: InvKind;
  reason: string;
  w: TreeWorker | null;
}

function failureOf(t: Ticket): Failure | null {
  if (t.status === "stuck") return { kind: "stuck", reason: "Launch stuck", w: null };
  if (t.status === "gone") return { kind: "gone", reason: "Thread gone", w: null };
  if (t.status === "failed") return { kind: "failed", reason: "Failed", w: null };
  const w = (t.workers ?? []).find((x) => !x.done && ownState(x.status) === "fail");
  if (!w) return null;
  if (w.status === "gone") return { kind: "gone", reason: "Worker thread gone", w };
  return { kind: w.status === "stuck" ? "stuck" : "failed", reason: w.status === "stuck" ? "Worker stuck" : "Worker failed", w };
}

export function expectedWait(t: Ticket): boolean {
  const parked = (x: TreeWorker) => x.paused === true || x.status === "paused" || !!x.gate || prWaits(x).length > 0;
  return parked(t) || (!!t.launch && t.launch !== "stuck") || (t.workers ?? []).some((w) => !w.done && parked(w));
}

export function unread(t: Ticket): boolean {
  return blind(t) || (t.workers ?? []).some((w) => !w.done && blind(w));
}

export const minsSince = (iso: string | null | undefined, now: number) => {
  const at = Date.parse(iso ?? "");
  return at ? Math.max(0, Math.floor((now - at) / 60000)) : null;
};

function nodeOf(r: TicketRow, ctx: InvContext): GraphNode | null {
  const g = ctx.graph.nodes;
  return r.n ?? (r.t.thread ? ctx.graph.byThread.get(r.t.thread) : undefined) ?? g.get(refKey(r.t.liveIssue)) ?? g.get(refKey(r.t.issue)) ?? null;
}

function openReach(from: GraphNode, ctx: InvContext): GraphNode[] {
  const seen = new Set([refKey(from.id)]);
  const out: GraphNode[] = [];
  const todo = [from];
  for (let n = todo.pop(); n; n = todo.pop()) {
    for (const u of n.unlocks) {
      const k = refKey(u);
      if (seen.has(k)) continue;
      seen.add(k);
      const m = ctx.graph.nodes.get(k);
      if (!m || m.state === "closed") continue;
      out.push(m);
      todo.push(m);
    }
  }
  return out;
}

function downstream(g: TicketGroup, rows: readonly TicketRow[], ctx: InvContext): { holds: number; impact: string; trace: string | null } {
  const known = rows.flatMap((r) => {
    const n = nodeOf(r, ctx);
    return n ? [n] : [];
  });
  if (!known.length) return { holds: 0, impact: "", trace: null };
  const nodes = known.filter((n) => n.state !== "closed");
  const own = new Set(nodes.map((n) => refKey(n.id)));
  const held = new Map<string, GraphNode>();
  let top: [GraphNode, number] | null = null;
  for (const n of nodes) {
    const reach = openReach(n, ctx).filter((m) => !own.has(refKey(m.id)));
    for (const m of reach) held.set(refKey(m.id), m);
    if (!top || reach.length > top[1]) top = [n, reach.length];
  }
  const reach = new Set<string>();
  for (const m of held.values()) {
    const to = m.initiativeId;
    if (ctx.graphGroups && to && to !== g.id) reach.add(to === AD_HOC ? "Standalone" : (ctx.graph.rollups.get(to)?.name ?? to));
  }
  const holds = held.size;
  const text = holds ? `Holds ${holds} ${holds === 1 ? "issue" : "issues"}${reach.size ? ` · reaches ${[...reach].sort().join(", ")}` : ""}` : "Nothing waits on it";
  return { holds, impact: ctx.graphStale ? `Last known: ${text.charAt(0).toLowerCase()}${text.slice(1)}` : text, trace: (top?.[0] ?? known[0])?.id ?? null };
}

const refOf = (r: TicketRow) => r.t.issue || r.t.label;
const TIER: Record<InvKind, number> = { failed: 0, stuck: 0, gone: 0, escalated: 0, blocker: 0, stalled: 0, silent: 1 };

interface Signal {
  kind: InvKind;
  reason: string;
  mins: number | null;
  ask: PlacedCard | null;
  w: TreeWorker | null;
}

function signalOf(r: TicketRow, down: () => number, ctx: InvContext, open: readonly PlacedCard[]): Signal | null {
  const own = [...r.cards, ...r.pending, ...r.snoozed];
  const asks = (own.length ? own : looseReports(r.t, open)).filter((c) => !c.resolved && !c.escalation?.recovered);
  const f = failureOf(confirmedTicket(r.t));
  if (f) {
    const mine = asks.filter((c) => (f.w ? c.worker?.thread === f.w.thread : true));
    const ask = mine.find((c) => FAIL_KINDS.has(c.kind) || c.kind === "report") ?? mine[0] ?? null;
    return { ...f, mins: f.w ? minsSince(f.w.upAt, ctx.now) : sinceMins(r.t, ctx.now), ask };
  }
  const esc = asks.find((c) => c.escalation);
  if (esc?.escalation) {
    const idle = esc.escalation.reason === "idle";
    return { kind: idle ? "escalated" : "failed", reason: idle ? "Idle, escalated" : "Failed", mins: minsSince(esc.escalation.idleSince, ctx.now), ask: esc, w: null };
  }
  const blocker = asks.find((c) => FAIL_KINDS.has(c.kind));
  if (blocker && down() > 0) return { kind: "blocker", reason: "Blocker", mins: minsSince(blocker.at, ctx.now), ask: blocker, w: null };
  return null;
}

export function investigations(d: Dispatch, ctx: InvContext): Investigation[] {
  const out: Investigation[] = [];
  const lim = ctx.stallThresholdMins || 120;
  for (const g of d.groups) {
    const name = g.kind === AD_HOC ? "Standalone" : g.name;
    const used = new Set<string>();
    for (const r of g.rows) {
      let down: ReturnType<typeof downstream> | null = null;
      const impact = () => (down ??= downstream(g, [r], ctx));
      const watch = busyStall(r.t, r.open);
      const mins = minsSince(watch?.watch?.since, ctx.now);
      const sig: Signal | null = signalOf(r, () => impact().holds, ctx, d.attention.open) ??
        (watch ? { kind: "stalled", reason: "Stalled", mins, ask: watch, w: null } : null);
      if (!sig) continue;
      used.add(r.key);
      out.push({
        key: `${sig.kind}:${r.key}`,
        stall: mins !== null ? `Stalled ${minsText(mins)} · ${joinRefs([refOf(r)])}` : undefined,
        init: g.id,
        name,
        kind: sig.kind,
        reason: sig.reason,
        mins: sig.mins,
        work: joinRefs([sig.w?.label || refOf(r)]),
        impact: impact().impact,
        holds: impact().holds,
        ask: sig.ask?.id ?? null,
        thread: r.t.thread ?? null,
        worker: sig.w ? (sig.w.thread ?? sig.w.label ?? null) : null,
        pending: r.t.thread ? null : pendingKey(r.t),
        trace: impact().trace,
      });
    }
    if (ctx.t3Down || g.rows.some((r) => !r.watcher && liveRow(r, node => !prWaits(node).length))) continue;
    const quiet = silentMembers(g, ctx.now).filter(([r]) => !used.has(r.key));
    if (!quiet.length) continue;
    const m = Math.min(...quiet.map(([, n]) => n));
    if (m < lim) continue;
    const rows = quiet.map(([r]) => r);
    const down = downstream(g, rows, ctx);
    const only = rows.length === 1 ? rows[0] : undefined;
    out.push({
      key: `silent:${g.id}`,
      init: g.id,
      name,
      kind: "silent",
      reason: "Silent",
      mins: m,
      work: joinRefs(rows.map(refOf)),
      impact: down.impact,
      holds: down.holds,
      ask: null,
      thread: only?.t.thread ?? null,
      worker: null,
      pending: only && !only.t.thread ? pendingKey(only.t) : null,
      trace: down.trace,
    });
  }
  return out.sort((a, b) => TIER[a.kind] - TIER[b.kind] || b.holds - a.holds || (b.mins ?? 0) - (a.mins ?? 0) || a.key.localeCompare(b.key));
}

export interface Kept<T> {
  key: string;
  x: T;
  gone: boolean;
}

export function keepSlots<T>(items: readonly T[], frame: readonly string[] | null, keyOf: (x: T) => string, last: ReadonlyMap<string, T>): Kept<T>[] {
  if (!frame) return items.map((x) => ({ key: keyOf(x), x, gone: false }));
  const live = new Set(items.map(keyOf));
  return frame.flatMap((key): Kept<T>[] => {
    const x = last.get(key);
    return x === undefined ? [] : [{ key, x, gone: !live.has(key) }];
  });
}

export interface GlanceRow extends InitRow {
  stall?: string;
  sig: Investigation | null;
  sigs: number;
  launch: string;
  phase: Phase | null;
  wait: Wait | null;
  mile: Milestone | null;
}

function loneFact(x: InitRow, sig: Investigation | null, launch: string): string | undefined {
  const only = x.aside.facts.length === 1 ? x.aside.facts[0] : undefined;
  return sig || launch || x.asks.length || x.offers.length ? undefined : only;
}

function shownPhase(x: InitRow, sig: Investigation | null, launch: string): Phase | null {
  const only = loneFact(x, sig, launch);
  return only === undefined ? null : (x.phases.find((p) => p.fact === only) ?? null);
}

function shownWait(x: InitRow, sig: Investigation | null, launch: string, phase: Phase | null): Wait | null {
  const only = loneFact(x, sig, launch);
  return phase || only === undefined ? null : (x.waits.find((w) => w.fact === only) ?? null);
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

const HOLD_WORD: Partial<Record<WaitKind, string>> = { manual: "launch off", offered: "launch offered", runSlot: "run slots full", blocker: "open blocker" };

const CAP_WORD: Partial<Record<WaitSetting, string>> = { maxActiveWork: "execution slots full", maxTicketsTotal: "ticket cap full" };

const kindWord = (k: WaitKind) => HOLD_WORD[k] ?? WAIT_WORD[k].charAt(0).toLowerCase() + WAIT_WORD[k].slice(1);

function holdWord(w: WaitReason): string {
  const key = w.targets.find((t): t is Extract<WaitTarget, { kind: "setting" }> => t.kind === "setting")?.key;
  const cap = w.kind === "capFull" && key ? CAP_WORD[key] : undefined;
  return cap ?? kindWord(w.kind);
}

export function launchOf(x: Pick<InitRow, "launching" | "ready" | "readyIds" | "queued" | "blockedIds">, live: FlowView | null): string {
  const parts: string[] = [];
  if (x.launching) parts.push(`${x.launching} launching`);
  if (x.ready) {
    const mine = new Set(x.readyIds);
    const order = live ? startOrder(live.queue.filter((i) => mine.has(refKey(issueId(i))))) : [];
    const w = (order.find((i) => !runHeld(i)) ?? order[0])?.wait;
    parts.push(`${x.ready} ready${w ? ` · ${holdWord(w)}` : ""}`);
  }
  if (x.queued !== null && x.blockedIds.length) {
    const mine = new Set(x.blockedIds);
    const w = (live ? [...live.blocked, ...live.queue, ...live.skipped] : []).find((b) => !!b.wait && mine.has(refKey(issueId(b))))?.wait;
    const stalled = live?.runs?.some((r) => r.members.some((e) => e.status === "stalled" && mine.has(refKey(issueId(e)))));
    const hold = w ? holdWord(w) : stalled ? kindWord("runStalled") : "";
    parts.push(`${x.blockedIds.length} blocked${hold ? ` · ${hold}` : ""}`);
  }
  return parts.join(" · ");
}

export function glanceRows(rows: readonly InitRow[], inv: readonly Investigation[], live: FlowView | null, miles: ReadonlyMap<string, Milestone> = new Map()): GlanceRow[] {
  const byInit = new Map<string, Investigation[]>();
  for (const i of inv) byInit.set(i.init, [...(byInit.get(i.init) ?? []), i]);
  return rows.map((x) => {
    const own = byInit.get(x.id) ?? [];
    const sig = own[0] ?? null;
    const launch = launchOf(x, live);
    const phase = shownPhase(x, sig, launch);
    const issue = x.queuedIssue;
    let blocker = x.blocker;
    if (issue) {
      const w = live && [...live.blocked, ...live.queue, ...live.skipped].find(b => refKey(issueId(b)) === refKey(issue.id))?.wait;
      const pr = w?.targets.find(t => t.kind === "pr");
      const reason = w ? holdWord(w) + (pr ? ` ${pr.repo === issue.repo ? "" : pr.repo}#${pr.number}` : "") : "Blocked in queue";
      blocker = `${issue.label} · ${reason}`;
    }
    const stall = own.map(i => i.stall).filter(Boolean).join(" · ") || undefined;
    return { ...x, blocker, sig, stall, sigs: own.length, launch, phase, wait: shownWait(x, sig, launch, phase), mile: miles.get(x.id) ?? null };
  });
}

const NOT_EFFORT = new Set<string | undefined>([undefined, AD_HOC, "repo"]);

export function placerOf(d: Pick<Dispatch, "groups" | "groupOf" | "ticketless">, fx: FlowIndex): Placer {
  const all = [...d.groups, ...d.ticketless];
  const kinds = new Map(all.map((g) => [g.id, g.kind]));
  const effort = (id: string | undefined): string | null => (id !== undefined && !NOT_EFFORT.has(kinds.get(id)) ? id : null);
  const epics = new Map<string, Set<string>>();
  for (const g of all) {
    if (!effort(g.id)) continue;
    const own = !g.init && g.id.startsWith("epic:") ? g.id.slice(5) : null;
    for (const ref of [own, g.init?.epicId]) {
      if (ref) epics.set(refKey(ref), new Set([...(epics.get(refKey(ref)) ?? []), g.id]));
    }
  }
  return (t) => {
    if (d.groupOf.has(t.thread)) return effort(d.groupOf.get(t.thread));
    if (fx.initOfThread.has(t.thread)) return effort(fx.initOfThread.get(t.thread));
    const n = fx.byThread.get(t.thread) ?? (t.issue ? fx.nodes.get(refKey(t.issue)) : undefined);
    if (n?.initiativeId) return effort(n.initiativeId);
    const hit = t.initiative ? [...(epics.get(refKey(t.initiative)) ?? [])] : [];
    return hit.length === 1 ? (hit[0] ?? null) : null;
  };
}

export interface DoneView {
  n: string;
  rest: string;
  word: string;
  label: string;
  bar: boolean;
}

export function doneOf(x: InitRow): DoneView {
  if (x.foot) return { n: String(x.open), rest: " open", word: "", label: `${plural(x.open, "ticket")} open, standalone work has no total`, bar: false };
  if (x.total === null && x.queued !== null) return { n: String(x.queued), rest: " open · ?", word: " total", label: `${plural(x.queued, "issue")} open with no ticket yet, done and total unknown`, bar: false };
  if (x.total === null) return { n: String(x.open), rest: " open · ?", word: " total", label: `${plural(x.open, "ticket")} open, done and total unknown`, bar: false };
  return {
    n: String(x.done),
    rest: `/${x.total}${x.more ? "+" : ""}`,
    word: " done",
    label: x.more ? `${x.done} done of at least ${x.total}` : `${x.done} of ${x.total} done`,
    bar: x.total > 0,
  };
}

export function capacityOf(x: InitRow): { text: string; label: string } {
  const text = [x.workers.length ? plural(x.workers.length, "worker") : "", x.slots ? plural(x.slots, "slot") : ""].filter(Boolean).join(" · ");
  return { text, label: `${plural(x.workers.length, "worker")} running · ${plural(x.slots, "execution slot")} in use` };
}

const KIND_WORD: Record<InvKind, string> = { failed: "failed", stuck: "stuck", gone: "gone", escalated: "escalated", blocker: "blocker", stalled: "stalled", silent: "silent" };

export function invTally(items: readonly Investigation[]): string {
  const n = new Map<InvKind, number>();
  for (const x of items) n.set(x.kind, (n.get(x.kind) ?? 0) + 1);
  return [...n].map(([k, c]) => `${c} ${KIND_WORD[k]}`).join(" · ");
}

export interface StallNote {
  text: string;
  full: string;
}

function cutNote(text: string, maxChars: number): string {
  if (text.length <= maxChars) return text;
  const head = text.slice(0, maxChars);
  const stop = Math.max(head.lastIndexOf(". "), head.lastIndexOf("! "), head.lastIndexOf("? "));
  if (stop >= 20) return head.slice(0, stop + 1).trim();
  const sp = head.lastIndexOf(" ");
  return `${(sp >= 20 ? head.slice(0, sp) : head).trim()}…`;
}

export function stallDetail(group: TicketGroup, latest: (t: Ticket) => LastNote | null, now: number): StallNote | null {
  const silent = silentMembers(group, now)
    .sort((a, b) => a[1] - b[1])
    .map(([r, mins]) => {
      const crew = (r.t.workers ?? []).filter((w) => !w.done);
      return { r, label: r.t.label, age: minsText(mins), note: latest(r.t), idle: !crew.length, crew: crew.map((w) => shortLabel(w, r.t)).filter(Boolean).join(", ") };
    });
  const first = silent[0];
  if (!first) return null;
  const full = [
    "Cause unknown.",
    ...silent.map((x) => {
      const crew = x.idle ? ", no worker" : x.crew ? `, worker ${x.crew}` : "";
      return `${x.label}, silent ${x.age}${crew}. ${x.note ? `Last note${x.note.by ? ` from ${x.note.by}` : ""}: ${x.note.text}` : "No note."}`;
    }),
  ].join("\n");
  if (silent.length === 1) {
    if (first.note) return { text: `${first.label}: ${cutNote(first.note.text, 110)}`, full };
    const title = taskTitle(titleOf(first.r.t) || first.r.n?.title || "");
    const parts = [first.label, title && title.toLowerCase() !== group.name.toLowerCase() ? title : "", first.idle ? "no worker" : ""];
    return { text: parts.filter(Boolean).join(" · "), full };
  }
  const refs = silent.map((x) => `${x.label} (${x.age})`).join(", ");
  const noted = silent.find((x) => x.note);
  const tail = noted?.note ? `${noted.label}: ${cutNote(noted.note.text, 56)}` : silent.every((x) => x.idle) ? "no workers" : "";
  return { text: [refs, tail].filter(Boolean).join(" · "), full };
}
