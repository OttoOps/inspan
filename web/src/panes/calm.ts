import type { BoardState } from "../api/generated/BoardState";
import type { FlowIssue } from "../api/generated/FlowIssue";
import type { FlowView } from "../api/generated/FlowView";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import { changeNum } from "../forge";
import { hmAt } from "../shell/time";
import { doneTickets, feedOf, settledItems } from "./activity";
import type { Attention } from "./attention";
import { brokenWord } from "./issues";
import { mergesSince } from "./lanes";
import { livePr, prVerdict } from "./prs";
import { issueId, WAIT_WORD, waitSentence } from "./queue";
import { nextUp, runHeld, startOrder } from "./queueLead";
import { wakeTime } from "./snooze";
import { taskTitle } from "./glanceBrief";
import { ticketLive, ticketsOf, type Ticket } from "./tickets";

export type CalmKind = "loading" | "offline" | "filtered" | "clear" | "empty";

export interface AwayMark {
  kind: "merge" | "start";
  frac: number;
}

export interface AwaySummary {
  merges: number;
  starts: number;
  doneToSettle: number;
  windowMins: number;
  events: readonly AwayMark[];
  landed: readonly string[];
}

export interface NextWake {
  at: number;
  label: string;
  count: number;
}

export interface MovingSummary {
  workers: number;
  openTickets: number;
  ciRunning: number;
  prsReady: number;
  prsPassed: boolean;
  prsFailing: number;
  broken: string;
  nextWake: NextWake | null;
}

export interface QueueWaitStatus {
  text: string;
  tone: "ready" | "hold";
  detail?: string;
}

export interface QueuedItem {
  id: string;
  ref: string;
  title: string;
  url: string;
  status: QueueWaitStatus;
  gone?: boolean;
}

export interface QueuePreview {
  next: QueuedItem;
  following: readonly QueuedItem[];
  sharedStatus: QueueWaitStatus | null;
  split: boolean;
}

export const LEFT_QUEUE = "Left the queue";
const UNREAD: QueueWaitStatus = { text: "Not confirmed", tone: "hold" };

const READY_KINDS: ReadonlySet<string> = new Set(["starts", "offerNext", "runStarts"]);

function queueItemStatus({ wait: w }: FlowIssue): QueueWaitStatus {
  if (!w) return { text: "", tone: "hold" };
  const ready = READY_KINDS.has(w.kind);
  if (ready && w.hold === "enforced") return { text: "Waits on GitHub", tone: "hold", detail: waitSentence(w) };
  return { text: WAIT_WORD[w.kind], tone: ready ? "ready" : "hold", detail: waitSentence(w) };
}

const readable = (flow: FlowView | null): flow is FlowView => !!flow && flow.enabled && !flow.stale;

const queuedItem = (i: FlowIssue): QueuedItem => ({ id: issueId(i), ref: i.label, title: taskTitle(i.title), url: i.url, status: queueItemStatus(i) });

function commonStatus(items: readonly QueuedItem[]): QueueWaitStatus | null {
  const first = items[0]?.status;
  return first && items.every((x) => x.status.text === first.text && x.status.detail === first.detail) ? first : null;
}

function previewOf(items: readonly QueuedItem[]): QueuePreview | null {
  const named = items.map((x) => (items.some((y) => y !== x && y.ref === x.ref) ? { ...x, ref: x.id } : x));
  const [next, ...following] = named;
  if (!next) return null;
  const sharedStatus = following.length > 0 ? commonStatus(named) : null;
  return { next, following, sharedStatus, split: !sharedStatus };
}

function queuePreviewOf(flow: FlowView | null): QueuePreview | null {
  if (!readable(flow)) return null;
  const first = nextUp(flow);
  if (!first) return null;
  const rest = startOrder(flow.queue).filter((i) => i !== first && !runHeld(i));
  return previewOf([first, ...rest.slice(0, 2)].map(queuedItem));
}

export function heldQueue(was: QueuePreview, flow: FlowView | null): QueuePreview {
  const read = readable(flow);
  const hold = (x: QueuedItem): QueuedItem => {
    const live = read ? flow.queue.find((i) => issueId(i) === x.id) : undefined;
    const gone = read && !live;
    if (!x.status.text) return { ...x, gone };
    const now = live ? queueItemStatus(live) : gone ? { ...UNREAD, text: LEFT_QUEUE } : UNREAD;
    return { ...x, gone, status: now.text ? now : UNREAD };
  };
  const next = hold(was.next);
  const following = was.following.map(hold);
  return { next, following, sharedStatus: was.split ? null : commonStatus([next, ...following].filter((x) => !x.gone)), split: was.split };
}

const triageSays = (n: number) => (n === 1 ? "Triage 1 report" : `Triage ${n} reports`);
const settleSays = (n: number) => (n === 1 ? "Settle 1 finished" : `Settle ${n} finished`);
const queueSays = (n: number) => `${n} ready in Queue`;

function heldAction(was: NextAction | null, live: CalmSummary, flow: FlowView | null): NextAction | null {
  if (was?.kind === "triage") return { ...was, count: live.triageCount, label: triageSays(live.triageCount) };
  if (was?.kind === "settle") return { ...was, count: live.away.doneToSettle, label: settleSays(live.away.doneToSettle) };
  if (was?.kind === "queue") return readable(flow) ? { ...was, count: flow.queue.length, label: queueSays(flow.queue.length) } : { ...was, count: 0, label: "Open Queue" };
  return was && live.nextAction?.kind === was.kind ? live.nextAction : was;
}

export function heldSummary(was: CalmSummary, live: CalmSummary, flow: FlowView | null): CalmSummary {
  return {
    ...live,
    virgin: was.virgin,
    flowReady: was.flowReady && heldQueue(was.flowReady, flow),
    nextAction: heldAction(was.nextAction, live, flow),
  };
}

export interface SlotSummary {
  used: number;
  cap: number;
  free: number;
}

export type NextAction =
  | { kind: "triage"; label: string; count: number; pane: "newIssues" }
  | { kind: "settle"; label: string; count: number; pane: "finished" }
  | { kind: "launch"; label: string; detail: string | null }
  | { kind: "queue"; label: string; count: number; pane: "flow" }
  | { kind: "dispatch"; label: string; count: number; pane: "issues" };

export interface CalmSummary {
  virgin: boolean;
  away: AwaySummary;
  moving: MovingSummary;
  slots: SlotSummary;
  flowReady: QueuePreview | null;
  triageCount: number;
  settledCount: number;
  nextAction: NextAction | null;
}

function shortPrRef(ref: string): string {
  const parts = ref.split("/");
  return parts[parts.length - 1] ?? ref;
}

function historyMarks(events: readonly Pick<HistoryEvent, "kind" | "observedAt">[], asOf: number, windowMins: number): AwayMark[] {
  const span = Math.max(1, windowMins) * 60_000;
  const start = asOf - span;
  const out: AwayMark[] = [];
  for (const e of events) {
    const t = Date.parse(e.observedAt ?? "");
    if (!Number.isFinite(t)) continue;
    const frac = Math.max(0.02, Math.min(0.98, (t - start) / span));
    out.push({ kind: e.kind, frac });
  }
  return out.sort((a, b) => a.frac - b.frac);
}

const BROKEN: Readonly<Record<string, string>> = { failing: "failing", checksFailing: "CI failing", conflict: "conflict", changes: "changes requested" };

function collectOpenPrs(open: readonly Ticket[]) {
  const seen = new Map<string, string>();
  const names = new Map<string, string>();
  const passing = new Set<string>();
  const rank = (v: string) =>
    v === "failing" || v === "checksFailing" || v === "conflict" || v === "changes"
      ? 3
      : v === "checksPending"
        ? 2
        : v === "ready" || v === "queued"
          ? 1
          : 0;
  const record = (url: string, verdict: string) => {
    const prev = seen.get(url);
    if (!prev || rank(verdict) > rank(prev)) seen.set(url, verdict);
  };
  for (const t of open) {
    const prs = [t, ...(t.workers ?? [])].flatMap((w) => [w.pr, ...(w.otherPrs ?? [])]);
    for (const raw of prs) {
      const pr = livePr(raw);
      if (!pr) continue;
      const st = (pr.state || "open").toLowerCase();
      if (st === "merged" || st === "closed") continue;
      const verdict = prVerdict(pr);
      if (pr.readiness?.checks === "passing") passing.add(pr.url);
      record(pr.url, !BROKEN[verdict] && brokenWord(pr) ? "checksFailing" : verdict);
      const repo = /([^/]+)\/(?:-\/)?(?:pull|merge_requests|pull-requests)\/\d/.exec(pr.url)?.[1] ?? (t.repo ?? "").split("/").at(-1) ?? "";
      names.set(pr.url, `${repo}${changeNum(pr)}`);
    }
  }
  let ciRunning = 0;
  let prsReady = 0;
  let prsFailing = 0;
  let broken = "";
  for (const [url, v] of seen) {
    if (BROKEN[v]) {
      prsFailing += 1;
      broken = prsFailing === 1 ? `${names.get(url) ?? ""} ${BROKEN[v]}` : `${prsFailing} PRs broken`;
    }
    else if (v === "checksPending") ciRunning += 1;
    else if (v === "ready" || v === "queued") prsReady += 1;
  }
  const prsPassed = [...seen].every(([url, v]) => (v !== "ready" && v !== "queued") || passing.has(url));
  return { ciRunning, prsReady, prsPassed, prsFailing, broken };
}

export function isBoardVirgin(board: BoardState | null, flow: FlowView | null = null): boolean {
  if (!board) return false;
  const tickets = ticketsOf(board.tree);
  const settled = settledItems(board, "").length;
  const flowHasWork =
    !!flow &&
    ((flow.queue?.length ?? 0) > 0 ||
      (flow.blocked?.length ?? 0) > 0 ||
      (flow.running?.length ?? 0) > 0 ||
      (flow.runs?.length ?? 0) > 0);
  return (
    tickets.length === 0 &&
    (board.openTickets ?? 0) === 0 &&
    (board.counts?.tickets ?? 0) === 0 &&
    (board.counts?.running ?? 0) === 0 &&
    (board.capacity?.activeRunningWorkers ?? 0) === 0 &&
    (board.cards?.length ?? 0) === 0 &&
    settled === 0 &&
    (board.counts?.settled ?? 0) === 0 &&
    (board.newIssues?.length ?? 0) === 0 &&
    (board.counts?.newIssues ?? 0) === 0 &&
    (board.dismissedIssues?.length ?? 0) === 0 &&
    feedOf(board).length === 0 &&
    !flowHasWork
  );
}

export function calmSummary(
  board: BoardState,
  flow: FlowView | null,
  attention: Attention | null,
  now: number,
): CalmSummary {
  const virgin = isBoardVirgin(board, flow);
  const allTickets = ticketsOf(board.tree);
  const open = allTickets.filter((t) => !t.done);
  const done = doneTickets(board);
  const settledCount = Math.max(board.counts.settled, settledItems(board, "").length);
  const triageCount = board.counts.newIssues;

  const h = board.history;
  const historyOk = !!h && h.status !== "unavailable";
  const windowMins = h?.windowMins || 60;
  const asOf = Date.parse(h?.asOf ?? "") || now;
  const landings = mergesSince({ events: historyOk ? h.events : [], feed: feedOf(board), tickets: allTickets, from: asOf - windowMins * 60_000, now: asOf });
  const merges = Math.max(historyOk ? h.merges.total : 0, landings.length);
  const starts = historyOk ? h.starts.total : 0;
  const noted = landings.flatMap((m) => (m.e ? [] : [{ kind: "merge" as const, observedAt: new Date(m.at).toISOString() }]));
  const events = historyMarks([...(historyOk ? h.events : []), ...noted], asOf, windowMins);

  const landedSet = new Set(landings.map((m) => shortPrRef(m.e ? (m.e.pr?.reference ?? m.e.tickets[0]?.label ?? "") : m.said)).filter(Boolean));
  const landed = [...landedSet].slice(0, 3);

  const liveWorkers = open.filter(ticketLive).length;
  const workers = board.capacity?.activeRunningWorkers ?? Math.max(board.counts.running, liveWorkers);
  const openTickets = Math.max(open.length, board.openTickets);
  const prCounts = collectOpenPrs(open);

  const nextWake: NextWake | null =
    attention && attention.nextWake !== null && attention.waits.length > 0
      ? { at: attention.nextWake, label: wakeTime(attention.nextWake, now), count: attention.waits.length }
      : null;

  const cap = board.capacity?.activeWorkCap ?? board.maxActiveWork ?? 0;
  const used = board.capacity?.activeWorkUsed ?? 0;
  const free = board.capacity?.activeWorkFree ?? Math.max(0, cap - used);
  const slots: SlotSummary = { used, cap, free };

  const flowReadyCount = board.flow && readable(flow) ? flow.queue.length : 0;
  const flowReady = board.flow ? queuePreviewOf(flow) : null;

  let nextAction: NextAction | null = null;
  if (virgin) {
    nextAction = {
      kind: "launch",
      label: "Launch an issue",
      detail: cap > 0 ? `${free}/${cap} slots free` : null,
    };
  } else if (triageCount > 0) {
    nextAction = {
      kind: "triage",
      label: triageSays(triageCount),
      count: triageCount,
      pane: "newIssues",
    };
  } else if (done.length > 0) {
    nextAction = {
      kind: "settle",
      label: settleSays(done.length),
      count: done.length,
      pane: "finished",
    };
  } else if (flowReadyCount > 0) {
    nextAction = {
      kind: "queue",
      label: queueSays(flowReadyCount),
      count: flowReadyCount,
      pane: "flow",
    };
  } else if (openTickets === 0 && free > 0) {
    nextAction = {
      kind: "launch",
      label: "Launch an issue",
      detail: cap > 0 ? `${free} free` : null,
    };
  }

  return {
    virgin,
    away: { merges, starts, doneToSettle: done.length, windowMins, events, landed },
    moving: {
      workers,
      openTickets,
      ...prCounts,
      nextWake,
    },
    slots,
    flowReady,
    triageCount,
    settledCount,
    nextAction,
  };
}

export function offlineStamp(at: number | null): string | null {
  return at !== null && Number.isFinite(at) ? `Last live ${hmAt(at)}` : null;
}

export function slotCellCount(used: number, cap: number): { total: number; filled: number } {
  if (cap <= 0) return { total: 0, filled: 0 };
  if (cap <= 12) return { total: cap, filled: Math.min(cap, Math.max(0, used)) };
  const total = 10;
  const filled = used <= 0 ? 0 : Math.min(total, Math.max(1, Math.round((used / cap) * total)));
  return { total, filled };
}
