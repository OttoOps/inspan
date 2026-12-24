import type { BlockedIssue } from "../api/generated/BlockedIssue";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowCapacity } from "../api/generated/FlowCapacity";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphEdge } from "../api/generated/GraphEdge";
import type { GraphNode } from "../api/generated/GraphNode";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { OpenPrBlock } from "../api/generated/OpenPrBlock";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { SlotBudget } from "../api/generated/SlotBudget";
import type { WaitReason } from "../api/generated/WaitReason";
import { cardKey, cardThread, decisionOf } from "../api/board";
import { changeNum, forgeLabel, gitlabIssueUrl, onForge } from "../forge";
import { feedHead, feedKey, feedOf, type FeedEntry } from "../panes/activity";
import { wakeAt } from "../panes/attention";
import { feedTime } from "../panes/digest";
import { investigations, rollupGroup, snoozedOf, type InitRow, type Investigation, type Kept } from "../panes/initiatives";
import type { InspectTarget } from "../panes/inspect";
import { issueLayout, lastAt, markOf, noteBy, noteOf as noteText, prChip, runningAt, stateWord, ticketPill, WORDS, type IssueGroup, type PrChip, type RowDeco } from "../panes/issues";
import { LANDED, prChecks, silentAt, STAGES, stageWord, ticketStage } from "../panes/journey";
import type { MarkState } from "../panes/Mark";
import { coversOf, findNew } from "../panes/newIssues";
import { age, FAIL_KINDS, knownCardWord, parseAsk, plain, refKey, safeUrl, shortRef, tidy, type Ask, type FlowIndex } from "../panes/needs";
import { projectsOf, type Project, type ProjectSource } from "../panes/projects";
import { livePr, MERGEABLE, prExec, prNumIn, prRepo, prRepoName, prRows, prState, routeOf, ticketRepo, type LivePr, type PrRow } from "../panes/prs";
import { capacityOf, openPrMeta, prLinkLabel, slotFrees, WAIT_WORD, waitSentence } from "../panes/queue";
import { readSense } from "../panes/sense";
import { entryTone, HOUR_MS, markToTone, stepStage, type StoryStep, type StoryTone } from "../panes/story";
import {
  ageShapeOf,
  clusterSimilar,
  launchRoomOf,
  relatedWorkOf,
  repoPulseOf,
  severityOf,
  type AgeShape,
  type DuplicateCluster,
  type LaunchRoom,
  type RelatedTicket,
  type RepoPulse,
  type SeverityInfo,
} from "../panes/triageJudge";
import {
  AD_HOC,
  offersOf,
  ownState,
  healthCtx,
  looseReports,
  pendingKey,
  ticketsOf,
  ticketState,
  titleOf,
  workerState,
  type Dispatch,
  type LastMessage,
  type Ticket,
  type TicketGroup,
  type TicketRow,
  type TicketState,
  type TreePr,
  type TreeWorker,
} from "../panes/tickets";
import { rawLabel } from "../store/plainFields";

export type Worker = TreeWorker & { part?: string | null; issue?: string | null; parentIssue?: string | null };
export type Last = LastMessage & { handle?: string | null; iso?: string | null; at?: string | null };

export interface Ctx {
  board: BoardState;
  fx: FlowIndex;
  d: Dispatch;
  settled: Ticket[];
  now: number;
  source: ProjectSource;
}

export type Hit =
  | { kind: "init"; g: TicketGroup; includeRollup?: boolean }
  | { kind: "ticket"; t: Ticket; settled: boolean }
  | { kind: "card"; c: PlacedCard }
  | { kind: "issue"; n: GraphNode }
  | { kind: "new"; i: NewIssueView };

export function ctxOf(board: BoardState, fx: FlowIndex, d: Dispatch, now: number, source: ProjectSource = { board, d, fx, graph: fx, graphStale: fx.view?.stale === true, read: now }): Ctx {
  return { board, fx, d, settled: ticketsOf(board.settled.tickets), now, source };
}

export function targetKey(t: InspectTarget): string {
  return [t.kind, t.key, t.kind === "ticket" ? (t.worker ?? "") : "", t.kind === "ticket" ? (t.card ?? "") : ""].join("|");
}

export function subjectKey(t: InspectTarget): string {
  return `${t.kind}|${t.key}`;
}

export function resolve(t: InspectTarget, c: Ctx): InspectTarget {
  if (t.kind !== "card") return t;
  const card = c.board.cards.find((x) => x.id === t.key);
  const thread = card && cardThread(card);
  return card && thread && c.d.tickets.some((x) => x.thread === thread) ? { kind: "ticket", key: thread, worker: null, card: card.id, decision: decisionOf(card.token) } : t;
}

export const graphNode = (c: Ctx, id: string | null | undefined): GraphNode | null => (id ? (c.fx.nodes.get(refKey(id)) ?? null) : null);

function initiativeGroup(c: Ctx, id: string, includeRollup = false): TicketGroup | null {
  return c.d.groups.find((g) => g.id === id) ?? c.d.ticketless.find((g) => g.id === id) ?? (includeRollup ? rollupGroup(id, c.fx) : null);
}

export function find(t: InspectTarget, c: Ctx): Hit | null {
  if (t.kind === "init") {
    const g = initiativeGroup(c, t.key, t.includeRollup);
    return g ? { kind: "init", g, includeRollup: t.includeRollup } : null;
  }
  if (t.kind === "issue") {
    const n = graphNode(c, t.key);
    if (n) return { kind: "issue", n };
    const tk = t.key.startsWith("pending:") ? c.d.tickets.find((x) => !x.thread && !x.done && pendingKey(x) === t.key) : undefined;
    return tk ? { kind: "issue", n: ticketNode(tk) as GraphNode } : null;
  }
  if (t.kind === "new") {
    const i = findNew(c.board, t.key);
    return i ? { kind: "new", i } : null;
  }
  if (t.kind === "ticket") {
    const live = c.d.tickets.find((x) => x.thread === t.key);
    if (live) return { kind: "ticket", t: live, settled: false };
    const st = c.settled.find((x) => x.thread === t.key);
    return st ? { kind: "ticket", t: st, settled: true } : null;
  }
  const card = c.board.cards.find((x) => x.id === t.key);
  return card ? { kind: "card", c: card } : null;
}

export function graphTarget(n: GraphNode, c: Ctx): InspectTarget {
  const th = n.ticket?.thread;
  if (th && (c.d.tickets.some((t) => t.thread === th) || c.settled.some((t) => t.thread === th))) return { kind: "ticket", key: th, worker: null };
  return { kind: "issue", key: n.id };
}

export function goneSaid(t: InspectTarget): string {
  if (t.kind === "init") return "This initiative has no open tickets or queued work now.";
  if (t.kind === "issue") return "This issue is no longer in the graph.";
  if (t.kind === "new") return "This issue is no longer in Triage.";
  if (t.kind === "card") return `Card ${t.key} was resolved.`;
  return "This ticket is no longer on the board.";
}

export const goneText = (t: InspectTarget) => `${goneSaid(t)} Its last known state is below.`;

export const isTargetCard = (t: InspectTarget & { kind: "ticket" }, x: PlacedCard) =>
  t.decision ? decisionOf(x.token) === t.decision : x.id === t.card && cardThread(x) === t.key;

export function cardLeftSaid(t: InspectTarget, h: Hit | null, c: Ctx): string {
  if (t.kind !== "ticket" || !t.card || h?.kind !== "ticket") return "";
  const now = c.board.cards.find((x) => isTargetCard(t, x));
  if (now && cardThread(now) === t.key) return "";
  return `${now ? `Card ${t.card} moved to another ticket.` : goneSaid({ kind: "card", key: t.card })} This ticket's details are below.`;
}

export interface GhIssue {
  ref: string;
  n: string;
  url: string;
}

export function ghIssue(ref: string | null | undefined): GhIssue | null {
  const m = /^([\w.-]+\/[\w.-]+)#(\d+)$/.exec(ref ?? "");
  return m ? { ref: `${m[1]}#${m[2]}`, n: m[2] ?? "", url: `https://github.com/${m[1]}/issues/${m[2]}` } : null;
}

export interface Ids {
  issue: GhIssue | null;
  pr: LivePr | null;
  parent: GhIssue | null;
}

const hasIds = (x: Worker | Ticket) => !!(ghIssue(x.issue) || ghIssue(x.parentIssue));

export function workerIds(w: Worker): Ids | null {
  return hasIds(w) ? { issue: ghIssue(w.issue), pr: livePr(w.pr), parent: ghIssue(w.parentIssue) } : null;
}

export function ticketIds(t: Ticket): Ids | null {
  const ws = ((t.workers ?? []) as Worker[]).filter(hasIds);
  const tpr = livePr(t.pr);
  const w = ws.find((x) => livePr(x.pr) && tpr && x.pr?.url === tpr.url) ?? ws.filter((x) => !x.done).pop() ?? ws[ws.length - 1];
  if (w) return { issue: ghIssue(w.issue), pr: livePr(w.pr), parent: ghIssue(w.parentIssue) ?? (w.issue !== t.issue ? ghIssue(t.issue) : null) };
  return hasIds(t) ? { issue: ghIssue(t.issue), pr: tpr, parent: ghIssue(t.parentIssue) } : null;
}

export function issueUrl(label: string, repo: string | null | undefined): string | null {
  const m = /^(?:([\w.-]+\/[\w.-]+)|([\w.-]+))?#(\d+)$/.exec(label);
  if (!m) return null;
  let r = m[1] ?? "";
  const known = /^[\w.-]+\/[\w.-]+$/.test(repo ?? "") ? (repo ?? "") : "";
  if (!r && known && (!m[2] || m[2].toLowerCase() === (known.split("/")[1] ?? "").toLowerCase())) r = known;
  return r ? `https://github.com/${r}/issues/${m[3]}` : null;
}

export function ticketIssueUrl(t: Pick<Ticket, "issue" | "label" | "repo" | "tracker">): string | null {
  const tracker = (t.tracker ?? "").toLowerCase();
  if (tracker === "gitlab" || (!tracker && gitlabIssueUrl(t.issue))) return gitlabIssueUrl(t.issue);
  return !tracker || tracker === "github" ? issueUrl(t.label, t.repo) : null;
}

export function partTag(t: Ticket, w: Worker | null): string {
  const tagOf = (x: Worker) => {
    const m = /\bPR (\d+)\/(\d+)\b/.exec(x.label ?? "");
    if (m && Number(m[2]) > 1) return m[0];
    const p = /^(\d+)\/(\d+)$/.exec(x.part ?? "");
    return p && Number(p[2]) > 1 ? `PR ${p[0]}` : "";
  };
  const ws = ((t.workers ?? []) as Worker[]).filter(tagOf);
  const pick = w ?? ws.filter((x) => !x.done).pop() ?? ws[ws.length - 1];
  return pick ? tagOf(pick) : "";
}

export interface RcItem {
  id: string | number;
  summary: string;
  url?: string | null;
  path?: string | null;
  line?: number | null;
  author?: string | null;
  outdated?: boolean | null;
  excerpt?: string | null;
  reply?: { author?: string | null; body?: string | null } | null;
}

export interface Rc {
  items: RcItem[];
  total: number | null;
}

interface RcReadiness {
  reviewDecision?: string | null;
  requestedChanges?: { total?: number | null; items?: unknown } | null;
}

export function requestedChanges(raw: TreePr | null | undefined): Rc | null {
  const p = livePr(raw);
  const r = p && prState(p) === "open" ? (p.readiness as RcReadiness | null | undefined) : null;
  const rc = r && r.reviewDecision === "CHANGES_REQUESTED" ? r.requestedChanges : null;
  const list: unknown[] = rc && Array.isArray(rc.items) ? rc.items : [];
  const items = list.filter(
    (x): x is RcItem => !!x && typeof x === "object" && (x as RcItem).id != null && typeof (x as RcItem).summary === "string",
  );
  if (!items.length) return null;
  const total = typeof rc?.total === "number" && Number.isFinite(rc.total) ? Math.max(rc.total, items.length) : null;
  return { items, total };
}

export const rcCount = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export function splitTone(pr: TreePr): MarkState {
  const chip = prChip(pr);
  return chip?.mark ?? prExec(pr) ?? "pr-review";
}

export function workerMins(w: Pick<Worker, "upAt">, state: TicketState, now: number): number | null {
  if (state !== "run" || !w.upAt) return null;
  const t = Date.parse(w.upAt);
  return Number.isFinite(t) ? Math.max(0, Math.round((now - t) / 60_000)) : null;
}

export interface TicketJourney {
  stage: number;
  stageLabel: string;
  tone: MarkState;
  word: string;
  mins: number | null;
  ageIso: string | null;
  ageLocal: string | null;
  silent: boolean;
  checks: [MarkState, string][];
}

export function ticketJourney(t: Ticket, cards: readonly PlacedCard[], settled: boolean, pr: TreePr | null, now: number): TicketJourney {
  const st = settled ? "done" : ticketState(t, cards);
  const stage = settled ? 4 : ticketStage(t);
  const tone: MarkState = settled ? "done" : markOf(st, cards);
  const word = settled ? "settled" : stateWord(t, st);
  const runAt = st === "run" ? runningAt(t) : null;
  const at = lastAt(t, cards);
  const refIso = runAt ?? at.iso;
  const refMs = refIso ? Date.parse(refIso) : NaN;
  const mins = Number.isFinite(refMs) ? Math.max(0, Math.round((now - refMs) / 60_000)) : null;
  const silent = !settled && silentAt(stage, st, mins, cards);
  const checks = pr ? prChecks(pr) : [];
  return {
    stage,
    stageLabel: stageWord(stage),
    tone,
    word,
    mins: st === "run" ? mins : null,
    ageIso: at.iso,
    ageLocal: at.local,
    silent,
    checks,
  };
}

export interface TimelineEntry {
  key: string;
  at: number;
  iso: string | null;
  local: string | null;
  stage: string;
  activity: string | null;
  text: string;
  tone: StoryTone;
  sub: string;
  handle: string | null;
}

export interface TicketStory {
  steps: StoryStep[];
  entries: TimelineEntry[];
  windowStart: number;
  windowEnd: number;
}

export function ticketStory(t: Ticket, cards: readonly PlacedCard[], settled: boolean, c: Ctx): TicketStory {
  const windowEnd = c.now;
  const windowStart = c.now - HOUR_MS;
  const st = settled ? "done" : ticketState(t, cards);
  const headTone = markToTone(settled ? "done" : markOf(st, cards));
  const feed = feedOf(c.board);
  const matched = t.thread ? feed.filter((f) => f.ticket === t.thread) : [];
  const entries: TimelineEntry[] = matched.map((f, idx) => {
    const at = feedTime(f);
    const sub = f.label && f.label !== t.label ? f.label.replace(new RegExp(`^${t.label.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*`), "") : "";
    const tone: StoryTone = idx === 0 && !settled ? headTone : entryTone(f);
    return {
      key: feedKey(f),
      at,
      iso: f.iso ?? null,
      local: f.at ?? null,
      stage: stepStage(f, sub),
      activity: f.activity ?? null,
      text: feedHead(f.head, sub),
      tone,
      sub,
      handle: f.handle ?? null,
    };
  });

  const last = (t.latest ?? t.last) as Last | null | undefined;
  const fallbackLast = t.last && t.last !== last ? (t.last as Last) : null;
  for (const msg of [last, fallbackLast]) {
    if (!msg?.head) continue;
    const msgMs = msg.iso ? Date.parse(msg.iso) : 0;
    const dup = entries.some(
      (e) =>
        (msg.handle && e.handle === msg.handle) ||
        (msgMs > 0 && e.at > 0 && Math.abs(e.at - msgMs) < 90_000 && plain(e.text).slice(0, 28).toLowerCase() === plain(tidy(msg.head ?? "")).slice(0, 28).toLowerCase()),
    );
    if (!dup) {
      const fEntry: FeedEntry = { head: msg.head, kind: msg.kind, iso: msg.iso, at: msg.at, handle: msg.handle };
      entries.push({
        key: msg.handle || `msg:${msg.iso ?? msg.at ?? entries.length}`,
        at: Number.isFinite(msgMs) ? msgMs : 0,
        iso: msg.iso ?? null,
        local: msg.at ?? null,
        stage: LAST_WORD[msg.kind ?? ""] ?? stepStage(fEntry, ""),
        activity: null,
        text: tidy(msg.head),
        tone: entries.length === 0 ? headTone : entryTone(fEntry),
        sub: "",
        handle: msg.handle ?? null,
      });
    }
  }

  if (!entries.length) {
    const upMs = t.upAt ? Date.parse(t.upAt) : NaN;
    const progMs = t.lastProgressAt ? Date.parse(t.lastProgressAt) : NaN;
    const wMs = (t.workers ?? [])
      .map((w) => (w.upAt ? Date.parse(w.upAt) : NaN))
      .filter(Number.isFinite)
      .sort((a, b) => b - a)[0];
    if (Number.isFinite(upMs)) {
      entries.push({
        key: `up:${t.upAt}`,
        at: upMs,
        iso: t.upAt ?? null,
        local: null,
        stage: "Active",
        activity: null,
        text: "",
        tone: "move",
        sub: "",
        handle: null,
      });
    }
    const latestMs: number = Number.isFinite(progMs) ? progMs : typeof wMs === "number" && Number.isFinite(wMs) ? wMs : NaN;
    const latestIso = Number.isFinite(progMs) ? (t.lastProgressAt ?? null) : (t.workers ?? []).find((w) => w.upAt && Date.parse(w.upAt) === wMs)?.upAt ?? null;
    if (Number.isFinite(latestMs) && (!Number.isFinite(upMs) || Math.abs(latestMs - upMs) >= 60_000)) {
      entries.push({
        key: `prog:${latestIso ?? latestMs}`,
        at: latestMs,
        iso: latestIso,
        local: null,
        stage: "Last report",
        activity: null,
        text: "",
        tone: headTone,
        sub: "",
        handle: null,
      });
    }
  }

  entries.sort((a, b) => b.at - a.at);

  const steps: StoryStep[] = [...entries]
    .filter((e) => e.at > 0)
    .sort((a, b) => a.at - b.at)
    .map((e) => ({
      key: e.key,
      at: e.at,
      iso: e.iso,
      label: e.stage,
      tone: e.tone,
      source: "feed",
      inHour: e.at >= windowStart,
    }));

  return { steps, entries, windowStart, windowEnd };
}

export interface CardView {
  ask: Ask;
  mark: MarkState;
  word: string;
}

export function cardView(c: PlacedCard): CardView {
  return {
    ask: parseAsk(c),
    mark: FAIL_KINDS.has(c.kind) ? "fail" : c.kind === "report" ? "idle" : "need",
    word: knownCardWord(c) ?? "Decision",
  };
}

export const cardLabel = (c: PlacedCard) => (c.label ? `${c.id} ${c.label}` : c.id);

export function placeOf(repo: unknown, project: unknown): { repo: string; project: string } {
  const r = typeof repo === "string" ? repo : "";
  const title = project && typeof project === "object" && !Array.isArray(project) ? (project as { title?: unknown }).title : null;
  const p = typeof title === "string" ? title : "";
  return { repo: r, project: !p || p === r || p === r.split("/").pop() ? "" : p };
}

export function ticketCards(t: Ticket, c: Ctx, settled: boolean): PlacedCard[] {
  if (settled || !t.thread) return [];
  const due = c.d.needs.get(t.thread) ?? [];
  const pend = c.d.attention.pending.filter((x) => cardThread(x) === t.thread);
  if (!pend.length) return due;
  const seen = new Set(due.map(cardKey));
  return [...due, ...pend.filter((x) => !seen.has(cardKey(x)))];
}

const ORDER: readonly TicketState[] = ["need", "fail", "run", "launch", "wait", "idle", "pause", "done"];

export function sortedWorkers(t: Ticket, cards: readonly PlacedCard[]): Worker[] {
  const rank = (w: Worker) => (w.done ? 100 : 0) + ORDER.indexOf(workerState(w, cards));
  return ((t.workers ?? []) as Worker[])
    .map((w, i) => ({ w, i }))
    .sort((a, b) => rank(a.w) - rank(b.w) || a.i - b.i)
    .map((x) => x.w);
}

export const workerKey = (w: Worker) => w.thread || w.label || "";

const SEEN_PRS = 200;
const seenPrs = new Map<string, TreePr>();

export function pickedPr(t: Ticket, url: string | null | undefined): TreePr | null {
  if (!url) return null;
  const all = [t, ...((t.workers ?? []) as Worker[])].flatMap((x) => [x.pr, ...(x.otherPrs ?? [])]);
  const found = all.find((p) => !!p && p.url === url);
  if (found) {
    seenPrs.delete(url);
    seenPrs.set(url, found);
    if (seenPrs.size > SEEN_PRS) seenPrs.delete(seenPrs.keys().next().value ?? "");
    return found;
  }
  const n = /\/(?:pull|merge_requests)\/(\d+)\/?$/.exec(url);
  return seenPrs.get(url) ?? (n ? { url, number: Number(n[1]), state: null } : null);
}

export function ticketPr(t: Ticket, fw: Worker | null, url?: string | null): TreePr | null {
  if (url) return pickedPr(t, url);
  const live = (t.workers ?? []).filter((w) => !w.done && livePr(w.pr));
  return (fw && livePr(fw.pr) ? fw.pr : null) ?? (livePr(t.pr) ? t.pr : null) ?? live[live.length - 1]?.pr ?? null;
}

export const LAST_WORD: Readonly<Record<string, string>> = {
  gate: "Latest gate",
  blocker: "Blocker",
  error: "Error",
  escalate: "Escalation",
  handoff: "Handoff",
  closed: "Closed",
  report: "Report",
  event: "Latest event",
  note: "Latest note",
};

export function isCut(last: Last | null | undefined): boolean {
  return !!last?.handle && /\.\.\.$/.test(last.head ?? "");
}

export function graphTicket(n: GraphNode, c: Ctx): Ticket | null {
  const th = n.ticket?.thread;
  return th ? (c.d.tickets.find((t) => t.thread === th) ?? null) : null;
}

export const isPendingNode = (n: GraphNode) => !!n.ticket && !n.ticket.thread;

function joinedTicket(n: GraphNode, c: Ctx): Ticket | null {
  const pending = n.id.startsWith("pending:");
  const key = pending ? null : n.id.toLowerCase();
  const label = pending ? n.id.slice("pending:".length) : rawLabel(n);
  const repo = n.repo.toLowerCase();
  const hits = c.d.tickets.filter((t) => !!t.thread && !t.done && (key ? ticketIssueKey(t) === key : rawLabel(t) === label && (!repo || !t.repo || t.repo.toLowerCase() === repo)));
  return hits.length === 1 ? (hits[0] ?? null) : null;
}

export function joinedTarget(t: InspectTarget, was: Hit | null, c: Ctx, launch: string | null = null): InspectTarget | null {
  if (t.kind !== "issue" || was?.kind !== "issue" || !isPendingNode(was.n)) return null;
  const cur = find(t, c);
  const n = cur?.kind === "issue" ? cur.n : null;
  if (n && isPendingNode(n) && pendingTicket(n, c)) return null;
  const th = n?.ticket?.thread;
  const tk = th ? c.d.tickets.find((x) => x.thread === th) : joinedTicket(was.n, c);
  if (launch && tk?.launchId !== launch) return null;
  return tk?.thread ? { kind: "ticket", key: tk.thread, worker: null } : null;
}

export function flowMode(c: Ctx): boolean {
  const g = c.fx.view?.graph;
  return !!g && (g.nodes.some((n) => !!n?.id) || !c.d.tickets.some((t) => !t.done));
}

export type GNode = Omit<GraphNode, "number"> & { number: number | null };

export function ticketNode(t: Ticket): GNode {
  const repo = t.repo ?? "";
  const issue = ticketIds(t)?.issue;
  return {
    id: t.thread ? `t:${t.thread}` : pendingKey(t),
    repo,
    number: null,
    label: t.label,
    url: issue?.url ?? ticketIssueUrl(t) ?? "",
    title: titleOf(t),
    state: "open",
    tracked: true,
    labels: [],
    priority: null,
    milestone: null,
    track: repo || "Tickets",
    trackBy: repo ? "repo" : "none",
    parent: null,
    subIssues: [],
    moreSubIssues: false,
    blockedBy: [],
    moreBlockers: false,
    unlocks: [],
    flowList: null,
    ready: false,
    external: false,
    ticket: { thread: t.thread ?? null, link: t.link ?? null, status: t.thread ? (t.status ?? "") : t.status || "launching" },
    warnings: [],
  };
}


export function ticketIssueKey(t: Ticket): string | null {
  if (typeof t.issue === "string" && t.issue.trim()) {
    const own = ghIssue(t.issue.trim());
    return own ? own.ref.toLowerCase() : null;
  }
  const m = /^(?:([\w.-]+\/[\w.-]+)|([\w.-]+))?#(\d+)$/.exec(t.label);
  if (!m) return null;
  let r = m[1] ?? "";
  const known = /^[\w.-]+\/[\w.-]+$/.test(t.repo ?? "") ? (t.repo ?? "") : "";
  if (!r && known && (!m[2] || m[2].toLowerCase() === (known.split("/")[1] ?? "").toLowerCase())) r = known;
  return r ? `${r}#${m[3]}`.toLowerCase() : null;
}

export function pendingTicket(n: GraphNode, c: Ctx): Ticket | null {
  if (!isPendingNode(n)) return null;
  const open = c.d.tickets.filter((t) => !t.done && !t.thread);
  if (!open.length) return null;
  if (n.id.startsWith("pending:")) {
    const label = n.id.slice("pending:".length);
    return open.find((t) => rawLabel(t) === label) ?? null;
  }
  const byIssue = open.filter((t) => ticketIssueKey(t) === n.id.toLowerCase());
  if (byIssue.length === 1) return byIssue[0] ?? null;
  const low = n.label.toLowerCase();
  const byLabel = low ? open.filter((t) => !(typeof t.issue === "string" && t.issue.trim()) && !ticketIssueKey(t) && t.label.toLowerCase() === low) : [];
  return byLabel.length === 1 ? (byLabel[0] ?? null) : null;
}

export function graphState(n: GraphNode, c: Ctx): [MarkState, string] {
  const t = graphTicket(n, c);
  if (t) {
    const cards = ticketCards(t, c, false);
    const st = ticketState(t, cards);
    return [markOf(st, cards), stateWord(t, st)];
  }
  if (n.ticket) {
    const th = n.ticket.thread;
    if (th && c.settled.some((x) => x.thread === th)) return ["done", WORDS.done];
    const status = n.ticket.status || (th ? "" : "launching");
    const st = ownState(status);
    return [st, stateWord({ label: n.label, status }, st)];
  }
  if (n.state === "closed") return ["done", "closed"];
  if (n.ready) return ["pr-green", "ready"];
  if (n.external) return ["external", "external"];
  if (n.flowList === "blocked") return ["wait", "blocked"];
  if (n.flowList === "skipped") return ["idle", "skipped"];
  return ["idle", n.state === "open" ? "open" : "issue"];
}

export function pendingSaid(tk: { thread: string | null; status: string }): string {
  const stuck = tk.status === "stuck";
  if (!tk.thread) return `${stuck ? "Launch did not start" : "Preparing launch"}; the thread has not joined yet.`;
  return stuck ? "Launched, but the thread never joined." : "Launched; the thread has not joined yet.";
}

export function blockedOpenPrs(n: GraphNode, c: Ctx): OpenPrBlock[] {
  const b = (c.fx.view?.blocked ?? []).find((x) => `${x.repo}#${x.number}`.toLowerCase() === n.id.toLowerCase());
  return b?.openPrs ?? [];
}

export function flowSaid(n: GraphNode, c: Ctx): string {
  const out: string[] = [];
  const warns = n.warnings ?? [];
  const view = c.fx.view;
  if (n.state === "closed") out.push(`Closed ${onForge(n.url)}.`);
  if (n.ticket && isPendingNode(n)) out.push(pendingSaid(n.ticket));
  else if (n.flowList === "queue") out.push("In the ready queue: opted in, no open blocker and no ticket yet.");
  else if (n.flowList === "blocked") {
    const b = (view?.blocked ?? []).find((x) => `${x.repo}#${x.number}`.toLowerCase() === n.id.toLowerCase());
    if (n.external) out.push("Held by blockers outside the covered repos, or labelled blocked: external.");
    else if (b?.prStack?.length) out.push("Held by a stacked PR until its base PR merges.");
    else if (b?.openPrs?.length) {
      const prs = b.openPrs.map((p) => `${prLinkLabel(p, n.repo)} (${openPrMeta(p)})`).join(", ");
      out.push(`Held by open ${prs} until ${b.openPrs.length === 1 ? "it merges or closes" : "they merge or close"}.`);
    } else if (b?.fileConflicts?.length) out.push("Held by a file conflict with a running ticket.");
    else if (warns.some((w) => w.kind === "blockedLabel")) out.push("Held by a plain blocked label with no open blocker linked.");
    else if (warns.some((w) => w.kind === "unresolved")) out.push("Held by an unresolved dependency reference.");
    else out.push("Held by an open blocker.");
  } else if (n.flowList === "skipped") out.push("Skipped on a launch card. It stays out of the queue until its labels or blockers change.");
  else if (n.ticket) out.push(`Its board ticket is ${n.ticket.status || "open"}.`);
  else if (!n.tracked) out.push("Not opted into the flow. It shows because an issue the board tracks links to it.");
  else if (view?.enabled && n.state !== "closed") out.push("Not opted into the flow.");
  return out.join(" ");
}

export function nodeOfHit(h: Hit, c: Ctx): GraphNode | null {
  if (h.kind === "issue") return h.n;
  if (h.kind === "card") return c.fx.nodeOf(h.c, c.board.tree);
  if (h.kind === "ticket") return (h.t.thread ? c.fx.byThread.get(h.t.thread) : undefined) ?? graphNode(c, h.t.issue);
  return null;
}

export function flowNodeOf(h: Hit, c: Ctx): GraphNode | null {
  if (!c.fx.view?.graph) return null;
  if (h.kind === "issue") return h.n;
  if (h.kind === "ticket" && h.t.thread) return c.fx.byThread.get(h.t.thread) ?? null;
  return null;
}

export interface Down {
  id: string;
  node: GraphNode | null;
  direct: boolean;
  via: string | null;
  repo: string;
  init: string;
}

export function downRows(n: GraphNode, c: Ctx): Down[] {
  const r = c.fx.reachOf(n.id);
  const direct = new Set(r.direct.map(refKey));
  return r.trans.map((id) => {
    const m = graphNode(c, id);
    const repo = m?.repo ?? "";
    const ini = m?.initiativeId && m.initiativeId !== n.initiativeId ? c.fx.rollups.get(m.initiativeId) : undefined;
    return {
      id,
      node: m,
      direct: direct.has(refKey(id)),
      via: r.via.get(refKey(id)) ?? null,
      repo: repo && refKey(repo) !== refKey(n.repo) ? repo : "",
      init: ini ? ini.name + (ini.runId ? ` (${ini.runId})` : "") : "",
    };
  });
}

export const downWhere = (d: Down) => [d.repo ? `cross-repo ${d.repo}` : "", d.init ? `in ${d.init}` : ""].filter(Boolean).join(", ");

export interface DepEntry {
  id: string;
  act: string;
  src: string;
  label: string;
  title: string;
  node: GraphNode | null;
  state: [MarkState, string] | null;
  tag: string;
  detail: string;
  items: string[];
  noun: string;
  hold: "holds" | "waits" | null;
  why: string;
}

export interface DepRow {
  key: string;
  name: string;
  list: DepEntry[];
  more: boolean;
}

export interface Hub {
  files: string[];
  list: DepEntry[];
}

export interface Suggested {
  total: number;
  shown: DepEntry[];
  rest: DepEntry[];
  hub: Hub | null;
  said: string;
}

export interface Deps {
  lane: string;
  warnings: { kind: string; message: string }[];
  rows: DepRow[];
  suggested: Suggested;
  moreUrl: string | null;
}

const DEP_ROWS: [keyof Pick<GraphNode, "blockedBy" | "unlocks" | "subIssues"> | "parent", string][] = [
  ["blockedBy", "Blocked by"],
  ["unlocks", "Unlocks"],
  ["parent", "Parent"],
  ["subIssues", "Sub-issues"],
];

const LANE_BY: Readonly<Record<string, string>> = {
  epic: "its parent epic",
  milestone: "its milestone",
  component: "the issues linked to it",
  independent: "unlinked issues in its repository",
};

export const HUB_ISSUES = 6;
export const SHOWN_SUGGESTIONS = 5;
export const BODY_TAG = "from issue text";
export const BODY_TITLE = "Read from the issue text and not linked on GitHub yet. Launch readiness counts it like a GitHub link.";

const repoOf = (id: string) => refKey(id.slice(0, id.lastIndexOf("#")));

function depSource(edges: readonly GraphEdge[], n: GraphNode, key: string, other: string): string {
  const match = edges.find((e) => {
    if (key === "blockedBy") return e.kind === "blockedBy" && e.from === n.id && e.to === other;
    if (key === "unlocks") return e.kind === "blockedBy" && e.from === other && e.to === n.id;
    if (key === "parent") return e.kind === "parent" && e.from === n.id && e.to === other;
    return e.kind === "parent" && e.from === other && e.to === n.id;
  });
  return match?.source || "github";
}

function prStackDetail(e: GraphEdge): string {
  const bits: string[] = [];
  if (e.branch && e.baseBranch) bits.push(`${e.branch}${e.pr ? ` (PR #${e.pr})` : ""} on ${e.baseBranch}${e.basePr ? ` (PR #${e.basePr})` : ""}`);
  else if (e.baseBranch) bits.push(`branch ${e.baseBranch}${e.basePr ? ` (PR #${e.basePr})` : ""}`);
  else if (e.branch) bits.push(`branch ${e.branch}${e.pr ? ` (PR #${e.pr})` : ""}`);
  else if (e.pr || e.basePr) bits.push(`${e.pr ? `PR #${e.pr}` : "stacked"}${e.basePr ? ` on PR #${e.basePr}` : ""}`);
  if (e.part) bits.push(`part ${e.part}`);
  return bits.join(" · ");
}

const codeList = (e: GraphEdge) => [...(e.modules ?? []), ...(e.symbols ?? []).map((s) => `symbol ${s}`)];

export function laneSaid(n: GraphNode): string {
  if (!n.track) return "";
  const why = LANE_BY[n.trackBy];
  return `Track: ${n.track}${why ? `, grouped by ${why}` : ""}.`;
}

function holdsOf(c: Ctx, held: string, by: string): boolean {
  const b = (c.fx.view?.blocked ?? []).find((x) => refKey(`${x.repo}#${x.number}`) === refKey(held));
  return !!b?.fileConflicts?.some((f) => refKey(`${f.repo}#${f.number}`) === refKey(by));
}

function liveRank(e: DepEntry): number {
  const x = e.node;
  if (!x || x.state === "closed") return 0;
  if (x.ticket) return 2;
  return x.flowList === "queue" ? 1 : 0;
}

function suggestedSaid(list: readonly DepEntry[]): string {
  const files = list.some((e) => e.act === "fileConflict");
  const code = list.some((e) => e.act === "codeDep" || e.act === "codeDepBy");
  const text = list.some((e) => e.act === "blockedBy" || e.act === "subIssues");
  const from = [files ? "shared files" : "", code ? "code references" : "", text ? "the issue text" : ""].filter(Boolean);
  const src = from.length > 1 ? `${from.slice(0, -1).join(", ")} and ${from[from.length - 1]}` : (from[0] ?? "");
  const head = `These links come from ${src}.`;
  const sub = list.some((e) => e.act === "subIssues");
  const tail = sub ? " A sub-issue listed in the issue text still joins a run launched from this epic." : "";
  if (!files) return `${head} ${sub ? "They hold nothing back from launching." : "They do not affect launching."}${tail}`;
  return `${head} Only a file overlap can hold this issue back, and only with file-conflict serialization on: then this issue waits while the other one runs, and the flow queue never offers or launches the two together.${tail}`;
}

export function depsOf(n: GraphNode, c: Ctx): Deps {
  const edges = c.fx.view?.graph?.edges ?? [];
  const entry = (id: string, act: string, src: string, o: Partial<Pick<DepEntry, "tag" | "detail" | "items" | "noun" | "hold" | "why">> = {}): DepEntry => {
    const x = graphNode(c, id);
    return { id, act, src, label: x?.label || id, title: x?.title ?? "", node: x, state: x ? graphState(x, c) : null, tag: "", detail: "", items: [], noun: "", hold: null, why: "", ...o };
  };
  const stackUp = edges.filter((e) => e.kind === "prStack" && e.from === n.id);
  const stackDown = edges.filter((e) => e.kind === "prStack" && e.to === n.id);
  const conflicts = edges.filter((e) => e.kind === "fileConflict" && (e.from === n.id || e.to === n.id));
  const codeDeps = edges.filter((e) => e.kind === "codeDep" && e.from === n.id);
  const codeBy = edges.filter((e) => e.kind === "codeDep" && e.to === n.id);
  const suggest: DepEntry[] = [];
  const rows: DepRow[] = DEP_ROWS.map(([k, name]) => {
    const ids = (k === "parent" ? (n.parent ? [n.parent] : []) : n[k]).filter(Boolean);
    const list: DepEntry[] = [];
    for (const id of ids) {
      const src = depSource(edges, n, k, id);
      const body = src === "body";
      const e = entry(id, k, src, body ? { tag: BODY_TAG } : {});
      if (body && k === "blockedBy" && e.node?.state === "closed") suggest.push({ ...e, tag: "", why: "Closed blocker, from issue text" });
      else if (body && k === "subIssues" && e.node?.parent && refKey(e.node.parent) !== refKey(n.id)) suggest.push({ ...e, tag: "", why: "Also listed here in the issue text" });
      else list.push(e);
    }
    return { key: k, name, list, more: (k === "blockedBy" && n.moreBlockers) || (k === "subIssues" && n.moreSubIssues) };
  });
  const push = (key: string, name: string, list: DepEntry[]) => {
    if (list.length) rows.push({ key, name, list, more: false });
  };
  push("prStack", "PR stack", stackUp.map((e) => entry(e.to, "prStack", e.source || "git", { detail: prStackDetail(e) })));
  push("stackedBy", "Stacked", stackDown.map((e) => entry(e.from, "stackedBy", e.source || "git", { detail: prStackDetail(e) })));
  const held: DepEntry[] = [];
  for (const e of conflicts) {
    const other = e.from === n.id ? e.to : e.from;
    const hold = holdsOf(c, n.id, other) ? "holds" : holdsOf(c, other, n.id) ? "waits" : null;
    const d = entry(other, "fileConflict", e.source || "code", { items: e.files ?? [], noun: "file", hold, why: "Edits the same files" });
    (hold ? held : suggest).push(d);
  }
  push("fileConflict", "File conflict", held);
  for (const e of codeDeps) suggest.push(entry(e.to, "codeDep", e.source || "code", { items: codeList(e), noun: "code reference", why: "This issue uses its code" }));
  for (const e of codeBy) suggest.push(entry(e.from, "codeDepBy", e.source || "code", { items: codeList(e), noun: "code reference", why: "Uses this issue's code" }));
  return {
    lane: laneSaid(n),
    warnings: (n.warnings ?? []).map((w) => ({ kind: w.kind, message: w.message })),
    rows: rows.filter((r) => r.list.length || r.more),
    suggested: rankSuggested(suggest, edges, repoOf(n.id)),
    moreUrl: safeUrl(n.url),
  };
}

export function hubFiles(edges: readonly GraphEdge[], repo: string): Set<string> {
  const touch = new Map<string, Set<string>>();
  for (const e of edges) {
    if (e.kind !== "fileConflict" || repoOf(e.from) !== repo) continue;
    for (const f of e.files ?? []) {
      const s = touch.get(f) ?? new Set<string>();
      s.add(refKey(e.from)).add(refKey(e.to));
      touch.set(f, s);
    }
  }
  return new Set([...touch].filter(([, s]) => s.size >= HUB_ISSUES).map(([f]) => f));
}

function rankSuggested(list: DepEntry[], edges: readonly GraphEdge[], repo: string): Suggested {
  const hubs = hubFiles(edges, repo);
  const isHub = (e: DepEntry) => e.act === "fileConflict" && e.items.length > 0 && e.items.every((f) => hubs.has(f));
  const folded = list.filter(isHub);
  const ranked = list
    .filter((e) => !isHub(e))
    .map((e, i) => ({ e, i, r: liveRank(e) }))
    .sort((a, b) => b.r - a.r || a.i - b.i);
  const live = ranked.filter((x) => x.r > 0).map((x) => x.e);
  const shown = live.slice(0, SHOWN_SUGGESTIONS);
  const rest = ranked.map((x) => x.e).filter((e) => !shown.includes(e));
  const files = [...new Set(folded.flatMap((e) => e.items))].sort();
  return {
    total: list.length,
    shown,
    rest,
    hub: folded.length ? { files, list: folded } : null,
    said: list.length ? suggestedSaid(list) : "",
  };
}

export const zoomName = (g: TicketGroup) => (g.kind === AD_HOC ? "Standalone" : g.name);

export function hitGroup(h: Hit, c: Ctx, rollupId?: string): TicketGroup | null {
  if (h.kind === "init") return h.g;
  if (h.kind === "new") return null;
  const th = h.kind === "ticket" ? h.t.thread : h.kind === "card" ? cardThread(h.c) : (h.n.ticket?.thread ?? null);
  const g = th ? c.d.groups.find((x) => x.rows.some((r) => r.t.thread === th)) : undefined;
  if (g) return g;
  const id = nodeOfHit(h, c)?.initiativeId;
  return id ? initiativeGroup(c, id, id === rollupId) : null;
}

export function hitLabel(h: Hit): string {
  if (h.kind === "ticket") return shortRef(h.t.issue || h.t.label);
  if (h.kind === "card") return h.c.label || `Card ${h.c.id}`;
  if (h.kind === "issue") return h.n.label || h.n.id;
  if (h.kind === "new") return h.i.label;
  return "";
}

export const initRowOf = (hit: Hit & { kind: "init" }, c: Ctx): Project | null => projectsOf(c.source).get(hit.g.id) ?? null;

export const slotsText = (x: InitRow) => `${x.slots} ${x.slots === 1 ? "slot" : "slots"}${x.watchers ? " + watcher" : ""}`;

export interface Chain {
  r: TicketRow;
  rows: Down[];
  pr: PrChip | null;
  ask: string;
  askWord: string;
}

export function blockerChains(g: TicketGroup, c: Ctx): Chain[] {
  return g.rows
    .filter((r): r is TicketRow & { n: GraphNode } => (r.st === "blocked" || r.st === "fail") && !!r.n)
    .map((r) => ({ r, rows: downRows(r.n, c) }))
    .filter((x) => x.rows.length)
    .sort((a, b) => b.rows.length - a.rows.length || b.rows.filter((d) => d.direct).length - a.rows.filter((d) => d.direct).length)
    .map(({ r, rows }) => {
      const t = r.t;
      const raw = [t, ...(t.workers ?? []).filter((w) => !w.done)].map((x) => livePr(x.pr)).filter((p): p is LivePr => p !== null).pop() ?? null;
      const first = r.cards[0];
      return { r, rows, pr: prChip(raw), ask: first ? parseAsk(first).ask : "", askWord: first ? (knownCardWord(first) ?? "Needs you") : "" };
    });
}

export interface ZoomTicket {
  r: TicketRow;
  rel: "child" | "nested" | null;
  pill: [MarkState, string];
}

export type ZoomItem = { sub: { ref: string; title: string }; r?: undefined } | (ZoomTicket & { sub?: undefined });

export function zoomTickets(g: TicketGroup, c: Ctx): ZoomItem[] {
  const L = issueLayout(c.d, "initiative", { fx: c.fx, cards: c.d.attention.due, tree: c.board.tree });
  const ig: IssueGroup | undefined = L.groups.find((x) => x.id === g.id);
  if (!ig) return [];
  const lead = ig.items.find((x) => x.r?.watcher)?.r;
  const leadPill = lead ? (L.deco.get(lead.key) as RowDeco | undefined)?.inherit : null;
  return ig.items.flatMap((x): ZoomItem[] => {
    if (x.sub) return [{ sub: { ref: x.sub.ref, title: x.sub.title } }];
    const r = x.r;
    if (!r.t.thread) return [];
    const pill = r.watcher && !r.cards.length && leadPill ? leadPill : ticketPill(r.t, r.cards, ticketState(r.t, r.cards), r.snoozed);
    return [{ r, rel: r.rel, pill }];
  });
}

const partOf = (r: PrRow) => (r.w ?? r.t).step?.n ?? Number(/\bPR (\d+)\/\d+\b/.exec(r.w?.label ?? "")?.[1] ?? 0);

export function zoomPrs(g: TicketGroup, c: Ctx): PrRow[] {
  const at = new Map(g.rows.map((r, i) => [r.t.thread, i] as const));
  return prRows(
    g.rows.map((r) => r.t),
    c.board.cards,
  )
    .filter((r) => r.pr && !r.merged && !r.closed && r.t.thread)
    .map((r, i) => ({ r, i }))
    .sort((a, b) => (at.get(a.r.t.thread) ?? 0) - (at.get(b.r.t.thread) ?? 0) || partOf(a.r) - partOf(b.r) || a.i - b.i)
    .map((x) => x.r);
}

export function prPart(r: PrRow): string {
  const n = partOf(r);
  const m = /\bPR \d+\/(\d+)\b/.exec(r.w?.label ?? "");
  const of = (r.w ?? r.t).step?.of || r.of || (m ? Number(m[1]) : 0);
  return n ? `PR ${n}/${Math.max(of, n)}` : "";
}

export interface Backlog {
  word: string;
  ids: string[];
}

export function backlogOf(g: TicketGroup, c: Ctx): Backlog[] | null {
  if (!c.fx.enabled || g.kind === AD_HOC) return null;
  const live = new Set(g.rows.map((r) => (r.n ? refKey(r.n.id) : "")).filter(Boolean));
  const queued = new Set((g.queued ?? []).map((q) => refKey(q.id)));
  const nodes = [...c.fx.nodes.values()].filter((n) => n.initiativeId === g.id && !live.has(refKey(n.id)) && (!n.subIssues.length || queued.has(refKey(n.id))));
  const stuck = new Set((g.queued ?? []).filter((q) => q.phase.includes("blocked")).map((q) => refKey(q.id)));
  const open = (n: GraphNode) => n.state !== "closed";
  const ready = (n: GraphNode) => n.ready && !stuck.has(refKey(n.id));
  const held = (n: GraphNode) =>
    stuck.has(refKey(n.id)) ||
    n.flowList === "blocked" ||
    n.blockedBy.some((b) => {
      const m = graphNode(c, b);
      return !m || open(m);
    });
  const by = (f: (n: GraphNode) => boolean) =>
    nodes
      .filter(f)
      .map((n) => n.id)
      .sort((a, b) => shortRef(a).localeCompare(shortRef(b), undefined, { numeric: true }));
  const out: Backlog[] = [
    { word: "Waiting on dependencies", ids: by((n) => open(n) && !ready(n) && held(n)) },
    { word: "Ready", ids: by((n) => open(n) && ready(n)) },
    { word: "Not started", ids: by((n) => open(n) && !ready(n) && !held(n)) },
    { word: "Done", ids: by((n) => !open(n)) },
  ];
  return out.filter((b) => b.ids.length);
}

export function externalThreads(c: Ctx): Set<string> {
  const out = new Set<string>();
  for (const n of c.fx.nodes.values()) if (n.external && n.ticket?.thread) out.add(n.ticket.thread);
  return out;
}

export function headOf(h: Hit, c: Ctx): string {
  if (h.kind === "init") return initRowOf(h, c)?.name ?? zoomName(h.g);
  if (h.kind === "issue") return h.n.title || h.n.label || h.n.id;
  if (h.kind === "new") return h.i.title || h.i.label;
  if (h.kind === "card" && h.c.exception) return h.c.exception.scope.kind === "githubPush" ? "Review GitHub push" : "Allow this action once?";
  if (h.kind === "card") return cardView(h.c).ask.ask || h.c.label || `Card ${h.c.id}`;
  return titleOf(h.t) || h.t.label;
}

export const ticketRef = (t: Pick<Ticket, "issue" | "label">) => t.issue || t.label;

export function refNamer(refs: readonly string[]): (ref: string) => string {
  const by = new Map<string, Set<string>>();
  for (const r of refs) {
    const k = shortRef(r).toLowerCase();
    by.set(k, (by.get(k) ?? new Set<string>()).add(r.toLowerCase()));
  }
  return (ref) => ((by.get(shortRef(ref).toLowerCase())?.size ?? 0) > 1 ? ref : shortRef(ref));
}

export function prPathRef(pr: LivePr): string {
  const repo = prRepoName(pr);
  return repo ? `${repo}#${pr.number}` : "";
}

export function prExact(pr: LivePr, name: (ref: string) => string): string {
  const path = prPathRef(pr);
  const head = path ? name(path).replace(/#\d+$/, "") : "";
  return `${forgeLabel(pr.url).change} ${head}${changeNum(pr)}`;
}

export function holdOrder<T>(items: readonly T[], keyOf: (x: T) => string, was: ReadonlyMap<string, T> | null): { list: Kept<T>[]; next: Map<string, T> } {
  const live = new Map(items.map((x) => [keyOf(x), x] as const));
  const list: Kept<T>[] = [];
  for (const [key, old] of was ?? []) {
    const x = live.get(key);
    list.push(x === undefined ? { key, x: old, gone: true } : { key, x, gone: false });
  }
  for (const [key, x] of live) if (!was?.has(key)) list.push({ key, x, gone: false });
  return { list, next: new Map(list.map((k) => [k.key, k.x])) };
}

export interface InitAskItem {
  c: PlacedCard;
  ref: string;
  thread: string | null;
  snoozed: boolean;
}

export function initAsks(g: TicketGroup, x: InitRow, c: Ctx): InitAskItem[] {
  const h = healthCtx(c.d, c.fx, c.board.stallThresholdMins, c.now);
  const loose = (pick: (r: TicketRow) => PlacedCard[], cards: readonly PlacedCard[]) => g.rows.flatMap((r) => (pick(r).length ? [] : looseReports(r.t, cards).map((card) => [card, r] as const)));
  const dueLoose = loose((r) => r.cards, h.cards);
  const laterLoose = loose((r) => r.snoozed, h.snoozed ?? []);
  const own = new Map<string, TicketRow>();
  for (const r of g.rows) for (const card of [...r.cards, ...r.pending, ...r.snoozed]) if (!own.has(cardKey(card))) own.set(cardKey(card), r);
  for (const [card, r] of [...dueLoose, ...laterLoose]) if (!own.has(cardKey(card))) own.set(cardKey(card), r);
  const item = (card: PlacedCard, snoozed: boolean): InitAskItem => {
    const r = own.get(cardKey(card));
    const ref = r ? ticketRef(r.t) : card.flow?.repo ? `${card.flow.repo}#${card.flow.number}` : card.label || card.id;
    return { c: card, ref, thread: r?.t.thread ?? cardThread(card), snoozed };
  };
  const seen = new Set<string>();
  const once = (card: PlacedCard) => !seen.has(cardKey(card)) && !!seen.add(cardKey(card));
  const pending = g.rows.flatMap((r) => r.pending);
  const due = [...x.asks.map((a) => a.card), ...pending, ...dueLoose.map(([card]) => card), ...x.offers.map((a) => a.card)].filter(once).map((card) => item(card, false));
  const later = [...snoozedOf(g), ...laterLoose.map(([card]) => card), ...offersOf(g, h, h.snoozed ?? [])]
    .filter(once)
    .sort((a, b) => (wakeAt(a) ?? Infinity) - (wakeAt(b) ?? Infinity))
    .map((card) => item(card, true));
  return [...due, ...later];
}

export function initInvestigations(g: TicketGroup, c: Ctx, graphStale: boolean): Investigation[] {
  const h = healthCtx(c.d, c.fx, c.board.stallThresholdMins, c.now);
  return investigations(c.d, { ...h, graph: c.fx, graphStale, graphGroups: c.board.flow === true, t3Down: c.board.service?.t3?.connected === false }).filter((i) => i.init === g.id);
}

export function stepOf(t: Ticket): string {
  const part = partTag(t, null) || (t.step?.n ? `PR ${t.step.n}/${Math.max(t.step.of || 0, t.step.n)}` : "");
  if (part) return part;
  const r = routeOf(t);
  return r ? `Step ${r.step}/${r.of}` : "";
}

export function noteOf(t: Ticket): { word: string; head: string; iso: string | null; at: string | null } | null {
  const last = (t.latest ?? t.last) as Last | null | undefined;
  const due = last?.kind === "gate" && !last.dismissed && !last.answered;
  const head = !last ? "" : (due ? plain(tidy(last.head ?? "")) : noteText(t)).trim();
  if (!last || !head) return null;
  const word = LAST_WORD[last.kind ?? ""] ?? "Latest message";
  const by = noteBy(t);
  return { word: by ? `${word} from ${by}` : word, head, iso: last.iso ?? null, at: last.at ?? null };
}

export interface NextGate {
  key: string;
  tone: "need" | "fail" | "run" | "pause" | "done" | "idle";
  text: string;
  owner?: boolean;
}

export interface RouteStop {
  index: number;
  label: string;
  status: "past" | "now" | "next";
  proven: boolean;
  tone: MarkState;
  said: string;
  summary: string;
  duration: string | null;
  events: TimelineEntry[];
}

export interface TicketRoute {
  stage: number;
  tone: MarkState;
  stops: RouteStop[];
  waitingOn: NextGate[];
  clears: ReadonlyMap<string, string>;
  unlocks: Down[];
}

function spanText(ms: number): string {
  const mins = Math.max(0, Math.round(ms / 60_000));
  if (mins < 1) return "<1m";
  const hrs = Math.floor(mins / 60);
  const rem = mins % 60;
  if (hrs >= 24) {
    const days = Math.floor(hrs / 24);
    const rH = hrs % 24;
    return rH ? `${days}d ${rH}h` : `${days}d`;
  }
  return hrs ? (rem ? `${hrs}h ${rem}m` : `${hrs}h`) : `${mins}m`;
}

const WORKER_LAUNCHED = /\bPR \d+ worker launched\b/i;
const FIRST_LAUNCH = /\bPR 1 worker launched\b/i;
const REVIEW_ACTS: ReadonlySet<string> = new Set(["review", "waiting_for_ci", "addressing_feedback"]);

function eventStage(e: TimelineEntry): number | null {
  if (WORKER_LAUNCHED.test(e.text)) return 1;
  const act = (e.activity ?? "").toLowerCase();
  if (act === "implementation" || act === "implement") return 1;
  if (REVIEW_ACTS.has(act)) return 2;
  return /^Merged\b/.test(e.stage) ? 3 : null;
}

interface StageLog {
  events: TimelineEntry[][];
  buildAt: number | null;
  reviewAt: number | null;
}

function stageLog(story: TicketStory, live: number): StageLog {
  const events: TimelineEntry[][] = STAGES.map(() => []);
  const timed = story.entries.filter((e) => e.at > 0).sort((a, b) => a.at - b.at);
  const first = timed.find((e) => eventStage(e) !== null);
  const buildAt = first && FIRST_LAUNCH.test(first.text) ? first.at : null;
  const review = buildAt === null ? undefined : timed.find((e) => eventStage(e) === 2);
  let stage = buildAt !== null ? 0 : ((first && eventStage(first)) ?? live);
  for (const e of timed) {
    stage = eventStage(e) ?? stage;
    events[Math.min(stage, live)]!.unshift(e);
  }
  events[live]!.push(...story.entries.filter((e) => !(e.at > 0)));
  return { events, buildAt, reviewAt: review?.at ?? null };
}

export function prRef(p: LivePr, t: Ticket): string {
  const repo = prRepo(p);
  return repo && !`/${ticketRepo(t)}`.endsWith(`/${repo}`) ? prNumIn(p, t) : changeNum(p);
}

const allPrs = (t: Ticket) => [...(t.workers ?? []), t].flatMap((x) => [x.pr, ...(x.otherPrs ?? [])]).flatMap((p) => livePr(p) ?? []);

const SHUT_PRS: ReadonlySet<string> = new Set(["merged", "closed"]);

export function openTicketPrs(t: Ticket, fw: Worker | null, pickedUrl?: string | null): LivePr[] {
  const picked = pickedUrl ? livePr(pickedPr(t, pickedUrl)) : null;
  const focused = fw ? livePr(fw.pr) : null;
  const seen = new Set<string>();
  return [picked, focused, ...allPrs(t)].filter((p): p is LivePr => {
    if (!p || seen.has(p.url) || SHUT_PRS.has(prState(p))) return false;
    seen.add(p.url);
    return true;
  });
}

function openedPrs(t: Ticket): number {
  return new Set(allPrs(t).flatMap((p) => (prState(p) === "closed" ? [] : [p.url]))).size;
}

function prGates(p: LivePr, t: Ticket, alone: boolean): NextGate[] {
  const ref = prRef(p, t);
  if (prState(p) === "queued") return [{ key: `queued:${p.url}`, tone: "run", text: `${ref} is in the merge queue` }];
  const r = p.readiness;
  if (!r) return [{ key: `unread:${p.url}`, tone: "idle", text: `${ref} checks and review not read yet` }];
  const out: NextGate[] = [];
  const add = (kind: string, tone: NextGate["tone"], text: string) => out.push({ key: `${kind}:${p.url}`, tone, text });
  if (r.checks === "failing") add("cifail", "fail", `${ref} needs its checks fixed`);
  if (r.mergeStateStatus === "DIRTY") add("dirty", "fail", `${ref} has merge conflicts`);
  if (r.reviewDecision === "CHANGES_REQUESTED") {
    const open = requestedChanges(p)?.total;
    if (open) add("rc", "fail", `${alone ? "" : `${ref}: `}${open} requested ${open === 1 ? "change" : "changes"} to fix, then a re-review`);
    else if ((r as RcReadiness).requestedChanges?.total === 0) add("rc", "run", `${ref} waiting on reviewer re-review`);
    else add("rc", "fail", `${ref} has changes requested`);
  }
  if (r.isDraft) add("draft", "run", `${ref} is still a draft`);
  if (r.checks === "pending") add("ci", "run", `${ref} still in CI`);
  if (r.mergeStateStatus === "BEHIND") add("behind", "run", `${ref} is behind base`);
  if (r.reviewDecision === "REVIEW_REQUIRED") add("rev", "run", `${ref} waiting for review approval`);
  if (out.length) return out;
  if (r.mergeStateStatus === "BLOCKED") add("blocked", "run", `${ref} held by a merge rule`);
  else if (!MERGEABLE.has(r.mergeStateStatus ?? "")) add("unread", "idle", `${ref} merge state not known yet`);
  else if (r.mergeStateStatus === "UNSTABLE" && !r.checks) add("unread", "idle", `${ref} checks not read yet`);
  return out;
}

export function ticketNextGates(t: Ticket, cards: readonly PlacedCard[], settled: boolean, fw: Worker | null, pickedUrl?: string | null): NextGate[] {
  if (settled) return [];
  if (t.done) return [{ key: "settle", tone: "need", text: "Ready for you to settle", owner: true }];
  const openPrs = openTicketPrs(t, fw, pickedUrl);
  const gates: NextGate[] = [
    ...(t.paused ? [{ key: "paused", tone: "need" as const, text: "Paused by you - resume to continue", owner: true }] : []),
    ...openPrs.flatMap((p) => prGates(p, t, openPrs.length === 1)).filter((g) => g.tone !== "idle" || !cards.length),
  ];
  if (gates.length || cards.length) return gates;
  const stage = ticketStage(t);
  if (stage === 0) {
    return [
      t.status === "stuck"
        ? { key: "stuck", tone: "need", text: "Launch stalled - retry or drop to free the slot", owner: true }
        : { key: "join", tone: "run", text: "Waiting for the ticket thread to join" },
    ];
  }
  const building = (t.workers ?? []).some((w) => !w.done);
  if (openPrs.length && (stage > 1 || !building)) return [{ key: "merge-ready", tone: "done", text: "Ready for the merge gate" }];
  if (stage > 1) return [];
  if (!building) return [{ key: "idle-build", tone: "idle", text: "Waiting for a worker to open a PR" }];
  const planned = t.plan?.prs;
  const none = openPrs[0] ? `${prRef(openPrs[0], t)} ready, worker still building` : "Worker building - no PR open yet";
  return [{ key: openPrs.length ? "building" : "build", tone: "run", text: planned ? `${openedPrs(t)} of ${planned} PRs opened` : none }];
}

export function gateClears(t: Ticket, settled: boolean): Map<string, string> {
  if (settled) return new Map([["settle", "Settled"]]);
  const out = new Map<string, string>();
  if (t.done) return out;
  if (!t.paused) out.set("paused", "Resumed");
  if (ticketStage(t) > 0 && t.joined !== false) {
    out.set("stuck", "Launch joined");
    out.set("join", "Thread joined");
  }
  const opened = openTicketPrs(t, null)[0];
  if (opened) for (const key of ["build", "idle-build"]) out.set(key, `${prRef(opened, t)} opened`);
  for (const p of allPrs(t)) {
    const ref = prRef(p, t);
    const said = (on: boolean | undefined, text: string, ...kinds: string[]) => {
      if (on) for (const kind of kinds) out.set(`${kind}:${p.url}`, `${ref} ${text}`);
    };
    const st = prState(p);
    if (st === "closed") continue;
    if (st === "merged") {
      said(true, "merged", "cifail", "dirty", "rc", "draft", "ci", "behind", "rev", "queued", "blocked", "unread");
      continue;
    }
    const r = p.readiness;
    const mergeable = MERGEABLE.has(r?.mergeStateStatus ?? "");
    said(r?.checks === "passing", "CI passed", "ci", "cifail");
    said(r?.isDraft === false, "ready for review", "draft");
    said(r?.reviewDecision === "APPROVED", "review approved", "rev", "rc");
    said(mergeable, "conflicts resolved", "dirty");
    said(mergeable, "up to date", "behind");
    said(mergeable && !prGates(p, t, true).length, "can merge", "blocked");
  }
  return out;
}

export function ticketRoute(
  t: Ticket,
  cards: readonly PlacedCard[],
  settled: boolean,
  story: TicketStory,
  gn: GraphNode | null,
  fw: Worker | null,
  pickedUrl: string | null | undefined,
  ctx: Ctx,
): TicketRoute {
  const pr = ticketPr(t, fw, pickedUrl);
  const journey = ticketJourney(t, cards, settled, pr, ctx.now);
  const stage = journey.stage;
  const landed = stage >= LANDED;
  const waitingOn = ticketNextGates(t, cards, settled, fw, pickedUrl);
  const unlocks = gn ? downRows(gn, ctx) : [];

  const live = Math.min(stage, LANDED - 1);
  const log = stageLog(story, live);
  const span = (from: number | null, to: number | null) => (from !== null && to !== null && to > from ? spanText(to - from) : null);
  const durationOf = (index: number): string | null => {
    if (index === 1 && stage > 1) return span(log.buildAt, log.reviewAt);
    if (index !== stage) return null;
    return span(index === 1 ? log.buildAt : index === 2 ? log.reviewAt : null, ctx.now);
  };

  const prCount = openedPrs(t);
  const openPrs = openTicketPrs(t, fw, pickedUrl);
  const directUnlocks = unlocks.filter((d) => d.direct).length;
  const furtherUnlocks = unlocks.length - directUnlocks;
  const unlockHint = unlocks.length
    ? `Merging unlocks ${shortRef(unlocks[0]!.id)}${
        directUnlocks > 1
          ? ` and ${directUnlocks - 1} more direct`
          : ""
      }${furtherUnlocks > 0 ? ` (${furtherUnlocks} further downstream)` : ""}`
    : "";

  const known = allPrs(t);
  const reviewed = openPrs.length ? openPrs : pr ? [pr] : [];
  const reviewProven = reviewed.length > 0 && reviewed.every((p) => p.readiness?.reviewDecision === "APPROVED" && p.readiness.checks === "passing");
  const mergeProven = known.length > 0 && known.every((p) => prState(p) === "merged");

  const stops: RouteStop[] = STAGES.map((label, index) => {
    const status: RouteStop["status"] = landed ? "past" : index < stage ? "past" : index === stage ? "now" : "next";
    const tone: MarkState = status === "now" ? journey.tone : status === "past" ? "done" : "idle";
    const proven = status === "past" && ((index === 2 && reviewProven) || (index === 3 && mergeProven));
    const events = log.events[index] ?? [];
    const duration = durationOf(index);
    const said =
      status === "now" ? "in progress" : status === "next" ? "not started" : !proven ? "passed" : index === 3 ? "merged" : "approved, checks passed";
    let summary = "";
    if (status === "past" && index === 1) summary = prCount ? `${prCount} ${prCount === 1 ? "PR" : "PRs"}` : "";
    else if (status === "next") {
      if (index === 1) summary = "Worker implements and opens a PR";
      else if (index === 2) summary = "Checks and review";
      else if (index === 3) {
        const prNames = openPrs.map((p) => prRef(p, t)).slice(0, 2).join(" & ");
        const gateText = prNames ? `Merge gate once ${prNames} ${openPrs.length === 1 ? "is" : "are"} ready` : stage >= 2 ? "Merge gate after review" : "";
        summary = [gateText, unlockHint].filter(Boolean).join(" · ");
      }
    }
    return { index, label, status, proven, tone, said, summary, duration, events };
  });

  return { stage, tone: journey.tone, stops, waitingOn, clears: gateClears(t, settled), unlocks };
}

export interface BlockerProgress {
  id: string;
  label: string;
  title: string;
  node: GraphNode | null;
  kind: "blocker" | "fileConflict";
  conflict: boolean;
  state: [MarkState, string];
  files: string[];
  live: {
    stage: number;
    stageLabel: string;
    tone: MarkState;
    age: string;
    prs: { num: string; word: string; mark: MarkState }[];
    note: string;
    hasCard: boolean;
    workerCount: number;
  } | null;
}

export interface IssueNextStep {
  nowTitle: string;
  nowTone: MarkState;
  nowDetail: string;
  nextTitle: string;
  nextDetail: string;
}

export function blockerProgressOf(n: GraphNode, ctx: Ctx): BlockerProgress[] {
  const out: BlockerProgress[] = [];
  const seen = new Map<string, BlockerProgress>();
  const build = (id: string, kind: "blocker" | "fileConflict", files: string[] = []) => {
    const k = refKey(id);
    const known = seen.get(k);
    if (known) {
      known.files = [...new Set([...known.files, ...files])];
      known.conflict ||= kind === "fileConflict";
      return;
    }
    const bn = graphNode(ctx, id);
    if (bn && bn.state === "closed" && kind === "blocker") return;
    const state: [MarkState, string] = bn ? graphState(bn, ctx) : ["wait", "open"];
    const tk = bn ? graphTicket(bn, ctx) : null;
    let live: BlockerProgress["live"] = null;
    if (tk) {
      const cards = ticketCards(tk, ctx, false);
      const st = ticketState(tk, cards);
      const tone = markOf(st, cards);
      const stage = ticketStage(tk);
      const at = lastAt(tk, cards);
      const ageText = at.iso && Date.parse(at.iso) ? age(at.iso, ctx.now) : (at.local ?? "");
      const prs = openTicketPrs(tk, null)
        .map((p) => {
          const ch = prChip(p);
          return ch ? { num: prRef(p, tk), word: ch.word, mark: ch.mark } : null;
        })
        .filter((x): x is { num: string; word: string; mark: MarkState } => !!x)
        .slice(0, 3);
      const last = noteOf(tk);
      live = {
        stage,
        stageLabel: stageWord(stage),
        tone,
        age: ageText,
        prs,
        note: plain(tidy(last?.head ?? "")),
        hasCard: cards.length > 0,
        workerCount: (tk.workers ?? []).filter((w) => !w.done).length,
      };
    }
    const row: BlockerProgress = {
      id,
      label: bn?.label || shortRef(id),
      title: bn?.title ?? "",
      node: bn,
      kind,
      conflict: kind === "fileConflict",
      state,
      files,
      live,
    };
    seen.set(k, row);
    out.push(row);
  };

  for (const id of n.blockedBy) build(id, "blocker");
  const blockedRec = (ctx.fx.view?.blocked ?? []).find((x) => refKey(`${x.repo}#${x.number}`) === refKey(n.id));
  for (const fc of blockedRec?.fileConflicts ?? []) {
    build(`${fc.repo}#${fc.number}`, "fileConflict", fc.files ?? []);
  }
  return out;
}

const readyAhead = (n: number) => (n ? `, ${n} ready ahead` : "");

const fullLine = (name: string, b: SlotBudget, ahead = 0) => `${name} full: ${b.used} of ${b.cap} in use${readyAhead(ahead)}.`;

function spaceLine(room: FlowCapacity, ahead: number): string {
  if (room.free > 0) {
    const space =
      room.free === room.flow.free
        ? `${room.free} of ${room.flow.cap} flow ${room.flow.cap === 1 ? "slot" : "slots"} free`
        : `Room for ${room.free} more ${room.free === 1 ? "ticket" : "tickets"}`;
    return `${space}${readyAhead(ahead)}.`;
  }
  if (room.heldBy === "tickets") return fullLine("Ticket cap", room.tickets, ahead);
  if (room.heldBy === "execution") return fullLine("Execution slots", room.execution, ahead);
  return room.flow.free > 0 ? `No slot free${readyAhead(ahead)}.` : fullLine("Flow limit", room.flow, ahead);
}

function capLine(room: FlowCapacity, wait: WaitReason): string {
  if (wait.kind !== "capFull") return "";
  const key = wait.targets.find((t) => t.kind === "setting")?.key;
  const cap = key === "maxTicketsTotal" ? { name: "Ticket cap", b: room.tickets } : key === "maxActiveWork" ? { name: "Execution slots", b: room.execution } : null;
  return cap && cap.b.cap > 0 && cap.b.free <= 0 ? `${fullLine(cap.name, cap.b)} ` : "";
}

const FROM_PLAN = "Launch it from Plan work.";

function queuedNext(view: FlowView | null, room: FlowCapacity | null, wait: WaitReason | null, ahead: number): Pick<IssueNextStep, "nextTitle" | "nextDetail"> {
  if (!view?.enabled || !room) return { nextTitle: "Launch by hand", nextDetail: `Flow is off. ${FROM_PLAN}` };
  if (wait) return { nextTitle: WAIT_WORD[wait.kind], nextDetail: `${capLine(room, wait)}${waitSentence(wait)}` };
  if (view.launch === "off") return { nextTitle: WAIT_WORD.manual, nextDetail: `Auto-launch is off. ${FROM_PLAN}` };
  const space = spaceLine(room, ahead);
  if (room.free > ahead) return { nextTitle: WAIT_WORD[view.launch === "auto" ? "starts" : "offerNext"], nextDetail: space };
  const until = room.free > 0 ? "its turn comes" : room.flow.free > 0 ? "one frees" : slotFrees(room);
  return { nextTitle: "Waits for a slot", nextDetail: `${space} Waits until ${until}.` };
}

function optedOutNext(n: GraphNode, view: FlowView | null, blocked: boolean): Pick<IssueNextStep, "nextTitle" | "nextDetail"> {
  const opt = n.optIn;
  if (opt?.locked) return { nextTitle: "Stays out of the flow", nextDetail: `${opt.locked}.` };
  if (opt?.on) return { nextTitle: "Stays out of the flow", nextDetail: "Labelled for flow, but another flow rule keeps it out." };
  const once = blocked ? " once it is unblocked" : "";
  if (!view?.enabled) return { nextTitle: "Launch by hand", nextDetail: `Flow is off. Launch it from Plan work${once}.` };
  if (!opt || view.launch === "off") return { nextTitle: "Launch by hand", nextDetail: `Launch it from Plan work${once}.` };
  return {
    nextTitle: "Turn on In flow",
    nextDetail: `In flow is under Edit settings. The flow then ${view.launch === "auto" ? "starts it" : "offers you a launch card"}${once}.`,
  };
}

function wayOut(n: GraphNode, blockers: readonly BlockerProgress[], held: BlockedIssue | null, ctx: Ctx): string {
  if (blockedOpenPrs(n, ctx).length || !blockers.length) return flowSaid(n, ctx);
  const links = blockers.filter((x) => x.kind === "blocker").length;
  const shared = blockers.length - links;
  const holders = shared === 1 ? "a running ticket" : `${shared} running tickets`;
  if (!links) return `Held by a file conflict with ${holders}.`;
  const more = n.moreBlockers || held?.moreBlockers;
  const files = shared ? ` It also shares files with ${holders}.` : "";
  return `${more ? "At least " : ""}${links} open ${links === 1 ? "blocker" : "blockers"} must finish first.${files}`;
}

export function issueNextStep(n: GraphNode, blockers: readonly BlockerProgress[], ctx: Ctx): IssueNextStep {
  const view = ctx.fx.view;
  const room = view ? capacityOf(view) : null;
  const queue = view?.queue ?? [];
  const mine = (x: { repo: string; number: number }) => refKey(`${x.repo}#${x.number}`) === refKey(n.id);

  if (n.state === "closed") {
    return { nowTitle: "Closed", nowTone: "done", nowDetail: `Closed ${onForge(n.url)}.`, nextTitle: "Done", nextDetail: "No further work needed." };
  }
  if (n.ticket && isPendingNode(n)) {
    const stuck = n.ticket.status === "stuck";
    return {
      nowTitle: stuck ? "Launch stalled" : "Launching",
      nowTone: stuck ? "fail" : "launch",
      nowDetail: pendingSaid(n.ticket),
      nextTitle: stuck ? "Retry or drop" : "Build",
      nextDetail: stuck ? "Retry launch or drop to free the slot." : "Starts building once the thread joins.",
    };
  }
  if (n.flowList === "queue" || n.ready) {
    const at = queue.findIndex(mine);
    const place = at < 0 ? "" : queue.length > 1 ? `, ${at + 1} of ${queue.length}` : "";
    return {
      nowTitle: "Ready in queue",
      nowTone: "pr-green",
      nowDetail: view?.enabled ? `In the ready queue${place}.` : "No open blocker.",
      ...queuedNext(view, room, queue[at]?.wait ?? null, at < 0 ? queue.length : at),
    };
  }
  const optedOut = n.optIn ? !n.optIn.inFlow : !n.tracked;
  if (n.flowList === "blocked" || blockers.length > 0) {
    const held = (view?.blocked ?? []).find(mine) ?? null;
    const now = { nowTitle: "Blocked", nowTone: "wait" as const, nowDetail: wayOut(n, blockers, held, ctx) };
    if (optedOut) return { ...now, ...optedOutNext(n, view, true) };
    if (!view?.enabled || !room) return { ...now, nextTitle: "Launch by hand", nextDetail: "Flow is off. Launch it from Plan work once it is unblocked." };
    return {
      ...now,
      nextTitle: "Joins ready queue",
      nextDetail: `Once unblocked, it joins the ready queue. ${view.launch === "off" ? "Auto-launch is off, so start it from Plan work." : spaceLine(room, queue.length)}`,
    };
  }
  if (n.flowList === "skipped") {
    return {
      nowTitle: "Skipped",
      nowTone: "idle",
      nowDetail: "Skipped on a launch card.",
      nextTitle: "Stays out of queue",
      nextDetail: "Returns to the queue if labels or blockers change, or launch manually.",
    };
  }
  const nowDetail = flowSaid(n, ctx) || "Not currently queued.";
  if (n.ticket) return { nowTitle: "Has a ticket", nowTone: "idle", nowDetail, nextTitle: "Follow its ticket", nextDetail: "The board ticket carries this issue from here." };
  if (optedOut) return { nowTitle: "Out of flow", nowTone: "idle", nowDetail, ...optedOutNext(n, view, false) };
  return { nowTitle: "Open issue", nowTone: "idle", nowDetail, nextTitle: "Waiting on flow pick", nextDetail: "The flow checks it on its next pass." };
}

export interface ReportInsights {
  severity: SeverityInfo;
  senseBy: string | null;
  ageShape: AgeShape;
  cluster: DuplicateCluster | null;
  siblings: NewIssueView[];
  overlaps: RelatedTicket[];
  pulse: RepoPulse;
  room: LaunchRoom | null;
}

export function reportInsights(i: NewIssueView, ctx: Ctx): ReportInsights {
  const sense = readSense(ctx.board.sense);
  const severity = severityOf(i, sense?.reports[i.id]);
  const when = i.dismissed ? i.dismissedAt : i.at;
  const ageShape = ageShapeOf(when, ctx.now);
  const allRows = ctx.board.newIssues ?? [];
  const clusters = clusterSimilar(allRows);
  const cluster = clusters.byIssue.get(i.id) ?? null;
  const siblings = cluster ? cluster.members.filter((m) => m.id !== i.id) : [];
  const covers = coversOf(i);
  const coverThreads = new Set(covers.flatMap((c) => [c.ticketThread, c.thread]));
  const overlaps = relatedWorkOf(i, ctx.d.tickets, ctx.board.cards).filter((r) => !r.ticket.thread || !coverThreads.has(r.ticket.thread));
  const relatedThreads = new Set(overlaps.map((r) => r.ticket.thread).filter((t): t is string => Boolean(t)));
  const pulse = repoPulseOf(i.repo, ctx.d.tickets, ctx.board.cards, allRows, i.id, relatedThreads);
  const room = launchRoomOf(ctx.board.capacity);
  return { severity, senseBy: sense?.by ?? null, ageShape, cluster, siblings, overlaps, pulse, room };
}
