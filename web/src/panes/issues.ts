import { cardKey } from "../api/board";
import type { InitiativeRollup } from "../api/generated/InitiativeRollup";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { countsOf, progressOf, trackerOf, type Progress } from "./initiatives";
import type { MarkState } from "./Mark";
import { answeredText, FAIL_KINDS, refKey, rootTail, shortRef, sortCards, tidy, untok, type FlowIndex } from "./needs";
import { livePr, prExec, prState, prVerdict, PR_KIND, type LivePr } from "./prs";
import { AD_HOC, issueRef, minsText, parentRef, ownState, sinceMins, ticketState, workerState, type Dispatch, type RowState, type Ticket, type TicketGroup, type TicketRow, type TicketState, type TreePr, type TreeWorker } from "./tickets";

const PR_TROUBLE_VERDICTS: ReadonlySet<string> = new Set(["failing", "checksFailing", "conflict", "changes"]);

export function groupTroubleWord(g: IssueGroup): string | null {
  for (const r of g.rows) {
    if (r.watcher) continue;
    const prs = [r.t.pr, ...(r.t.workers ?? []).filter((w) => !w.done).map((w) => w.pr)];
    for (const raw of prs) {
      const pr = livePr(raw);
      if (!pr) continue;
      const v = prVerdict(pr);
      if (v === "checksFailing" || pr.readiness?.checks === "failing") return "CI failing";
      if (v === "conflict") return "Conflict";
      if (v === "changes") return "Changes requested";
      if (v === "failing") return "PR failing";
    }
  }
  return null;
}

export function groupHasTrouble(g: IssueGroup): boolean {
  return groupTroubleWord(g) !== null;
}

const MARK_WORST: Readonly<Record<string, number>> = { fail: 0, need: 1, alert: 2, pause: 3 };

export function groupHeaderMark<T extends { mark: MarkState; word: string; silent: number | null }>(g: IssueGroup, project: T): Omit<T, "mark"> & { mark: MarkState } {
  const rank = (m: MarkState) => MARK_WORST[m] ?? 4;
  const trouble = groupTroubleWord(g);
  if (trouble && rank("alert") < rank(project.mark)) {
    return { ...project, mark: "alert" as MarkState, word: trouble, silent: null };
  }
  return project;
}

export interface GroupCount {
  state: MarkState;
  count: number;
  label: string;
  thread?: string;
}

export function groupCounts(g: IssueGroup, by: TixBy): GroupCount[] {
  const work = g.rows.filter((r) => !(r.watcher && by === "initiative"));
  if (!work.length) return [];
  const counts = new Map<string, number>();
  const threads = new Map<string, string | null>();
  let troublePrs = 0;
  let troubleThread: string | null = null;
  for (const r of work) {
    const prs = [r.t.pr, ...(r.t.workers ?? []).filter((w) => !w.done).map((w) => w.pr)];
    const hasBadPr = prs.some((raw) => {
      const pr = livePr(raw);
      return !!pr && (PR_TROUBLE_VERDICTS.has(prVerdict(pr)) || pr.readiness?.checks === "failing");
    });
    if (hasBadPr && r.st !== "blocked" && r.st !== "fail") {
      troublePrs += 1;
      troubleThread = troublePrs === 1 ? (r.t.thread ?? null) : null;
    }
    const next = (counts.get(r.st) ?? 0) + 1;
    counts.set(r.st, next);
    threads.set(r.st, next === 1 ? (r.t.thread ?? null) : null);
  }
  const out: GroupCount[] = [];
  const push = (state: MarkState, n: number, one: string, many = one, thread?: string | null) => {
    if (n > 0) out.push({ state, count: n, label: `${n} ${n === 1 ? one : many}`, ...(n === 1 && thread ? { thread } : {}) });
  };
  push("fail", counts.get("blocked") ?? 0, "blocked", "blocked", threads.get("blocked"));
  push("fail", counts.get("fail") ?? 0, "failed", "failed", threads.get("fail"));
  push("need", counts.get("need") ?? 0, "needs you", "need you", threads.get("need"));
  push("alert", troublePrs, "CI failing", "PRs failing", troubleThread);
  push("run", counts.get("run") ?? 0, "running", "running", threads.get("run"));
  push("launch", counts.get("launch") ?? 0, "launching", "launching", threads.get("launch"));
  push("pause", counts.get("pause") ?? 0, "paused", "paused", threads.get("pause"));
  push("wait", counts.get("wait") ?? 0, "waiting", "waiting", threads.get("wait"));
  push("idle", counts.get("idle") ?? 0, "idle", "idle", threads.get("idle"));
  return out;
}

export function trimWords(text: string, maxChars: number): string {
  const s = text.trim();
  if (s.length <= maxChars) return s;
  const head = s.slice(0, maxChars);
  const minEnd = Math.floor(maxChars * 0.45);
  const stop = Math.max(head.lastIndexOf(". "), head.lastIndexOf("! "), head.lastIndexOf("? "));
  if (stop >= minEnd) return head.slice(0, stop + 1).trim();
  const space = head.lastIndexOf(" ");
  if (space >= minEnd) return `${head.slice(0, space).replace(/[,;:\-–]+$/, "").trim()}…`;
  return `${head.trim()}…`;
}

export function autoOpenGroups(
  groups: readonly IssueGroup[],
  roomPx: number,
  projects?: ReadonlyMap<string, { state: string; sig?: { holds: number } | null }> | null,
  phone = false,
  withSilentCause = phone,
): ReadonlySet<string> {
  const open = new Set<string>();
  for (const g of groups) if (g.attention) open.add(g.id);
  if (roomPx <= 0 || !groups.length) return open;
  const headH = phone ? 48 : 32;
  const openGap = 12;
  const rowCost = (r: IssueRow): number => {
    const title = (r.t.humanTitle || r.t.title || r.t.label || "").trim();
    const hasPill = r.cards.length > 0 || (r.t.workers ?? []).filter((w) => !w.done).length > 1 || !!r.t.progress?.of || (!!r.t.pr && PR_TROUBLE_VERDICTS.has(prVerdict(r.t.pr)));
    const hasCause = r.st === "fail" || r.st === "pause" || r.st === "wait" || (withSilentCause && r.st === "idle");
    if (phone) {
      return 70 + (title.length > 26 ? 22 : 0) + (hasPill ? 32 : 0) + (hasCause ? 30 : 0);
    }
    return 30 + (title.length > 44 ? 20 : 0) + (hasCause ? 22 : 0);
  };
  const costOf = (g: IssueGroup) => {
    let h = openGap;
    let quietCounted = false;
    for (const item of g.items) {
      if (item.sub) {
        h += 22;
        continue;
      }
      if (item.r.quiet) {
        if (!quietCounted) {
          h += 32;
          quietCounted = true;
        }
        continue;
      }
      h += rowCost(item.r);
    }
    return h;
  };
  let spare = roomPx - groups.length * headH - (phone ? 20 : 8);
  for (const g of groups) if (open.has(g.id)) spare -= costOf(g);
  if (spare <= 0) return open;

  const tierOf = (g: IssueGroup): number => {
    if (groupHasTrouble(g)) return 0;
    const proj = projects?.get(g.id);
    if (proj?.state === "stalled" && (proj.sig?.holds ?? 0) > 0) return 1;
    if (proj?.state === "stalled" || g.rows.some((r) => r.st === "pause")) return 2;
    if (g.rows.some((r) => !r.watcher && (r.st === "run" || r.st === "launch"))) return 3;
    return 4;
  };
  const candidates = groups
    .map((g, i) => ({ g, i, tier: tierOf(g), cost: costOf(g) }))
    .filter((x) => !open.has(x.g.id))
    .sort((a, b) => a.tier - b.tier || a.i - b.i);

  for (const c of candidates) {
    if (c.cost <= spare) {
      open.add(c.g.id);
      spare -= c.cost;
    }
  }
  return open;
}

export function ticketFeedNote(
  thread: string | null | undefined,
  feed: readonly { ticket?: string | null; head?: string | null }[] | undefined,
): string {
  if (!thread || !feed?.length) return "";
  for (const entry of feed) {
    if (entry.ticket !== thread || !entry.head) continue;
    const text = untok(tidy(entry.head));
    if (text) return text;
  }
  return "";
}

export type TixBy = "initiative" | "state" | "repo";
export const TIX_BY: readonly TixBy[] = ["initiative", "state", "repo"];
export const TIX_BY_WORD: Readonly<Record<TixBy, string>> = { initiative: "initiative", state: "state", repo: "repository" };

type OpenState = Exclude<RowState, "done">;
const TIX_RANK: Readonly<Record<OpenState, number>> = { blocked: 0, need: 1, fail: 2, run: 3, launch: 4, wait: 5, pause: 6, idle: 7 };
const TIX_STATE: Readonly<Record<OpenState, string>> = {
  blocked: "Blocked",
  need: "Needs you",
  fail: "Failed",
  run: "Running",
  launch: "Launching",
  wait: "Waiting",
  pause: "Paused",
  idle: "Idle",
};
const TIX_TALLY: Readonly<Record<OpenState, string>> = {
  blocked: "blocked",
  need: "needs you",
  fail: "failed",
  run: "running",
  launch: "launching",
  wait: "waiting",
  pause: "paused",
  idle: "idle",
};
export const WORDS: Readonly<Record<TicketState, string>> = {
  need: "needs you",
  fail: "failed",
  run: "running",
  launch: "launching",
  wait: "waiting",
  idle: "idle",
  pause: "paused",
  done: "done",
};

const rankOf = (st: RowState) => TIX_RANK[st as OpenState] ?? TIX_RANK.idle;

export type ChipHide = "all" | "wide" | null;

export interface IssueRow extends TicketRow {
  cr: number;
  rel: "child" | "nested" | null;
  chip: string | null;
  chipHide: ChipHide;
  quiet: boolean;
}

export interface SubEpic {
  key: string;
  ref: string;
  title: string;
  parent: string;
}

export type IssueItem = { r: IssueRow; sub?: undefined } | { sub: SubEpic; r?: undefined };

export interface RowDeco {
  gid: string;
  watcher: boolean;
  rel: "child" | "nested" | null;
  receded: boolean;
  chip: string | null;
  chipHide: ChipHide;
  chipTip: string | null;
  watch: string | null;
  run: string | null;
  inherit: [MarkState, string] | null;
  holds: [number, number] | null;
}

export interface IssueGroup {
  id: string;
  name: string;
  kind: string;
  sub: string;
  init: InitiativeRollup | null;
  rows: IssueRow[];
  attention: boolean;
  items: IssueItem[];
  quiet: IssueRow[];
  cards: string[];
  progress?: Progress;
}

export interface IssueLayout {
  by: TixBy;
  groups: IssueGroup[];
  deco: Map<string, RowDeco>;
  live: Set<string>;
}

export interface LayoutContext {
  fx: FlowIndex;
  cards: readonly PlacedCard[];
  tree: readonly JsonValue[];
}

const holdsOf = (r: TicketRow) => r.n?.transitiveUnlocksCount ?? 0;
const failing = (r: TicketRow) => r.st === "blocked" || r.st === "fail";

export function inheritedStatus(rows: readonly IssueRow[]): [MarkState, string] {
  const has = (k: RowState) => rows.some((r) => r.st === k && (!r.watcher || k === "fail"));
  if (has("blocked")) return ["fail", "Blocked on you"];
  if (has("fail")) return ["fail", "Failed"];
  if (has("need")) return ["need", "Needs you"];
  if (has("run") || has("wait")) return ["run", "Running"];
  if (has("launch")) return ["launch", "Launching"];
  if (has("pause")) return ["pause", "Paused"];
  return ["idle", "Idle"];
}

function runProgress(g: TicketGroup, held: ReadonlySet<string>): Progress {
  const whole = { ...g, rows: g.all };
  return progressOf(whole, countsOf(whole, trackerOf(whole), held));
}

const parentOf = (r: TicketRow, fx: FlowIndex): string | null | undefined => {
  const known = [r.t.liveParentIssue, r.t.parentIssue].filter((p): p is string => !!p && fx.nodes.has(refKey(p)));
  const placed = known.find((p) => fx.nodes.get(refKey(p))?.parent || fx.nodes.get(refKey(p))?.rootEpic);
  return r.n?.liveParent || r.n?.parent || placed || known[0] || parentRef(r.t);
};

function arrange(g: IssueGroup, by: TixBy, fx: FlowIndex, up: Map<string, string>, chainRoot: (p: string) => string): IssueItem[] {
  const cmp = (a: IssueRow, b: IssueRow) =>
    rankOf(a.st) - rankOf(b.st) || (a.st === "blocked" ? holdsOf(b) - holdsOf(a) : 0) || a.cr - b.cr || a.i - b.i;
  const sorted = [...g.rows].sort(cmp);
  if (by !== "initiative") return sorted.map((r) => ({ r }));
  const lead = sorted.filter((r) => r.watcher);
  const epics = new Set(lead.flatMap((r) => [r.t.issue, r.t.liveIssue]).filter((x): x is string => !!x).map(refKey));
  if (g.init?.epicId) epics.add(refKey(g.init.epicId));
  if (!g.init && g.id.startsWith("epic:")) epics.add(refKey(g.id.slice(5)));
  const nested = g.init?.nestedEpics ?? [];
  const rootOf = (p: string): string | null => {
    const n = fx.nodes.get(refKey(p));
    if (n?.rootEpic) return n.rootEpic;
    const e = nested.find((x) => refKey(x.id) === refKey(p));
    if (e) return e.parentId;
    const r = chainRoot(p);
    return refKey(r) === refKey(p) ? null : r;
  };
  const direct: IssueRow[] = [];
  const subs = new Map<string, SubEpic & { rows: IssueRow[] }>();
  for (const r of sorted) {
    if (r.watcher) continue;
    const p = parentOf(r, fx);
    if (p && epics.has(refKey(p))) {
      r.rel = "child";
      r.chip = `of ${shortRef(p)}`;
      r.chipHide = epics.size === 1 ? (g.name === shortRef(p) ? "all" : "wide") : null;
      direct.push(r);
      continue;
    }
    const root = p ? rootOf(p) : null;
    if (p && root && epics.has(refKey(root))) {
      r.rel = "nested";
      r.chip = `of ${shortRef(p)} → ${rootTail(p, root)}`;
      let s = subs.get(refKey(p));
      if (!s) {
        const e = nested.find((x) => refKey(x.id) === refKey(p));
        const n = fx.nodes.get(refKey(p));
        s = { key: `${g.id}:${refKey(p)}`, ref: p, title: e?.title || n?.title || "", parent: e?.parentId || n?.parent || up.get(refKey(p)) || root, rows: [] };
        subs.set(refKey(p), s);
      }
      s.rows.push(r);
      continue;
    }
    direct.push(r);
  }
  if (g.kind === AD_HOC) for (const r of direct) r.quiet = r.st === "idle" && !r.cards.length;
  const out: IssueItem[] = lead.map((r) => ({ r }));
  const placed = new Set<string>();
  for (const r of sorted) {
    if (r.watcher || r.quiet) continue;
    const s = r.rel === "nested" ? subs.get(refKey(parentOf(r, fx))) : undefined;
    if (!s) out.push({ r });
    else if (!placed.has(s.key)) {
      placed.add(s.key);
      const { rows, ...sub } = s;
      out.push({ sub }, ...rows.map((x) => ({ r: x })));
    }
  }
  return [...out, ...direct.filter((r) => r.quiet).map((r) => ({ r }))];
}

export function issueLayout(d: Dispatch, by: TixBy, ctx: LayoutContext): IssueLayout {
  const { fx } = ctx;
  const cardRank = new Map(sortCards(ctx.cards, fx, ctx.tree).map((c, i) => [c.id, i]));
  const up = new Map(d.every.filter((t) => issueRef(t) && parentRef(t)).map((t) => [refKey(issueRef(t)), parentRef(t) as string]));
  const chainRoot = (start: string) => {
    let p = start;
    const seen = new Set<string>();
    while (up.has(refKey(p)) && !seen.has(refKey(p))) {
      seen.add(refKey(p));
      p = up.get(refKey(p)) ?? p;
    }
    return p;
  };
  const rowOf = (r: TicketRow): IssueRow => ({
    ...r,
    cr: r.cards.length ? Math.min(...r.cards.map((c) => cardRank.get(c.id) ?? 0)) : 0,
    rel: null,
    chip: null,
    chipHide: null,
    quiet: false,
  });
  const base = (g: Omit<IssueGroup, "attention" | "items" | "quiet" | "cards">): IssueGroup => ({
    ...g,
    attention: g.rows.some((r) => failing(r) || r.st === "need"),
    items: [],
    quiet: [],
    cards: g.rows.flatMap((r) => r.cards.map(cardKey)),
  });
  let groups: IssueGroup[];
  if (by === "initiative") {
    groups = d.groups.map((g) => ({
      ...base({ id: g.id, name: g.name, kind: g.kind, sub: g.sub, init: g.init, rows: g.rows.map(rowOf) }),
      progress: g.init ? runProgress(g, d.held) : undefined,
    }));
  } else {
    const byId = new Map<string, IssueRow[]>();
    for (const r of d.groups.flatMap((g) => g.rows).sort((a, b) => a.i - b.i)) {
      const id = by === "state" ? r.st : r.t.repo || r.t.project?.title || "";
      byId.set(id, [...(byId.get(id) ?? []), rowOf(r)]);
    }
    groups = [...byId].map(([id, rows]) =>
      base({ id, name: by === "state" ? (TIX_STATE[id as OpenState] ?? id) : id || "No repository", kind: by, sub: "", init: null, rows }),
    );
    groups.sort(by === "state" ? (a, b) => rankOf(a.id as RowState) - rankOf(b.id as RowState) : (a, b) => Number(!a.id) - Number(!b.id) || a.name.localeCompare(b.name));
  }
  const deco = new Map<string, RowDeco>();
  for (const g of groups) {
    const p = g.progress;
    g.items = arrange(g, by, fx, up, chainRoot);
    g.quiet = g.items.flatMap((x) => (x.r?.quiet ? [x.r] : []));
    const lead = g.items.find((x) => x.r?.watcher)?.r;
    for (const x of g.items) {
      const r = x.r;
      if (!r) continue;
      const parent = parentOf(r, fx);
      const chip = r.chip || (parent ? `of ${shortRef(parent)}` : null);
      deco.set(r.key, {
        gid: g.id,
        watcher: r.watcher && by === "initiative",
        rel: r.rel,
        receded: by === "initiative" && g.kind === AD_HOC,
        chip,
        chipHide: r.chipHide,
        chipTip: parent ? `Sub-issue of ${parent}` : null,
        watch: r.watcher ? `epic watcher${g.init?.runId ? ` · ${g.init.runId}` : ""}` : null,
        run: r.watcher && by === "initiative" && g.init?.runId && p ? p.lead + (p.rest ? ` · ${p.rest}` : "") : null,
        inherit: r === lead && !r.cards.length && by === "initiative" ? inheritedStatus(g.rows) : null,
        holds: failing(r) && holdsOf(r) > 0 ? [r.n?.directUnlocksCount ?? 0, holdsOf(r)] : null,
      });
    }
  }
  return { by, groups, deco, live: new Set(ctx.cards.map(cardKey)) };
}

const PR_PILLS: ReadonlySet<MarkState> = new Set(["pr-green", "alert", "pr-review"]);

export function tixTally(g: IssueGroup, by: TixBy, open = false): string {
  const n = g.rows.length;
  const out = [`${n} ${n === 1 ? "ticket" : "tickets"}`];
  const c = new Map<OpenState, number>();
  const masked = (r: IssueRow) => !r.cards.length && PR_PILLS.has(ticketPill(r.t, r.cards, ticketState(r.t, r.cards))[0]);
  for (const r of g.rows) if (!(r.watcher && by === "initiative") && (!open || masked(r))) c.set(r.st as OpenState, (c.get(r.st as OpenState) ?? 0) + 1);
  if (by !== "state") for (const k of Object.keys(TIX_RANK) as OpenState[]) if (c.get(k)) out.push(`${c.get(k)} ${TIX_TALLY[k]}`);
  const p = g.init?.progress;
  const runLine = open && by === "initiative" && !!g.init?.runId && g.rows.some((r) => r.watcher && !r.cards.length);
  if (p && typeof p.total === "number" && g.progress && !runLine) out.push(g.progress.lead);
  return out.join(" · ");
}

export function groupKeys(g: IssueGroup, silentAt: number | null): string {
  return `(${g.rows
    .map((r) => {
      const m = silentAt !== null && (r.st === "idle" || r.st === "pause") ? sinceMins(r.t, silentAt) : null;
      return r.t.label + (m !== null ? ` ${TIX_STATE[r.st as OpenState]} ${minsText(m)}` : "");
    })
    .join(", ")})`;
}

export function markOf(st: TicketState, cards: readonly PlacedCard[]): MarkState {
  return st === "need" && cards.some((c) => FAIL_KINDS.has(c.kind)) ? "fail" : st;
}

export function stateWord(t: Ticket, st: TicketState): string {
  return st === "fail" && t.status === "stuck" ? "stuck" : WORDS[st];
}

export function ticketPill(t: Ticket, cards: readonly PlacedCard[], st: TicketState, snoozed: readonly PlacedCard[] = []): [MarkState, string] {
  if (st === "need") return cards.some((c) => FAIL_KINDS.has(c.kind)) ? ["fail", "Blocked"] : ["need", "Needs you"];
  if (st === "pause" || t.paused) return ["pause", "Paused"];
  if (st === "fail") return ["fail", t.status === "stuck" ? "Stuck" : "Failed"];
  if (st === "run") return ["run", "Running"];
  if (st === "launch") return ["launch", "Launching"];
  const live = [t, ...(t.workers ?? []).filter((w) => !w.done)].flatMap((x) => {
    const pr = livePr(x.pr);
    return pr ? [prVerdict(pr)] : [];
  });
  const kind = (v: string) => PR_KIND[v]?.[0];
  if (live.some((v) => v === "ready" || v === "queued")) return ["pr-green", "Ready"];
  if (live.some((v) => kind(v) === "blocked")) return ["alert", "Attention"];
  if (live.some((v) => kind(v) === "review")) return ["pr-review", "In review"];
  if (snoozed.length) return ["wait", "Snoozed"];
  if (st === "wait") return ["wait", "Waiting"];
  return ["idle", "Idle"];
}

export function launchNote(t: Ticket): string {
  const stuck = t.status === "stuck";
  if (!t.thread) return stuck ? "Launch did not start" : "Preparing launch…";
  return stuck ? "Launched, but the thread never joined" : "Launched, waiting for the thread to join";
}

export function joinTag(t: Ticket): string | null {
  if (t.joined !== false) return null;
  return t.status === "stuck" ? (t.thread ? "never joined" : "did not start") : "not joined yet";
}

export function noteOf(t: Ticket): string {
  const last = t.latest ?? t.last;
  if (!last) return t.joined === false ? launchNote(t) : "";
  const settled = last.dismissed || last.answered || !noteBy(t);
  if (last.kind === "gate" && settled) return `${last.dismissed ? "Dismissed: " : "Answered: "}${untok(answeredText(last.head ?? "", t.latest?.label ?? t.label))}`;
  return untok(tidy(last.head ?? ""));
}

export function noteBy(t: Ticket): string | null {
  const l = t.latest;
  if (!l?.thread || l.thread === t.thread) return null;
  return workerName({ label: l.label ?? "" }, t) || "Worker";
}

export function pendingActs(t: Ticket): { retry: boolean; drop: boolean } {
  if (t.joined !== false || t.done || !t.launchId) return { retry: false, drop: false };
  const stuck = t.launch === "stuck";
  return { retry: stuck && !!t.issue, drop: stuck || t.launch === "joining" };
}

export function canPause(x: TreeWorker): boolean {
  return !!x.thread && x.joined !== false && !x.done;
}

export function canClose(t: Ticket): boolean {
  const own = ownState(t.status);
  return !!t.thread && t.joined !== false && !t.done && (own === "idle" || own === "pause" || own === "fail");
}

export interface PrChip {
  pr: LivePr;
  mark: MarkState;
  word: string;
  said: string;
}

const PR_SAID: Readonly<Record<string, string>> = { "pr-green": "ready to merge", alert: "approved with failing checks" };

function prWord(pr: TreePr, exec: ReturnType<typeof prExec>): string {
  const st = prState(pr);
  const r = pr.readiness;
  if (st === "queued" || !exec || !r) return st;
  if (exec === "pr-green") return "ready";
  if (exec === "alert") return "failing";
  if (r.isDraft) return "draft";
  if (r.reviewDecision === "CHANGES_REQUESTED") return "changes";
  if (r.checks === "failing") return "CI failing";
  if (r.checks === "pending") return "CI";
  if (r.mergeStateStatus === "DIRTY") return "conflict";
  if (r.mergeStateStatus === "BEHIND") return "behind";
  return "review";
}

const WORD_MARK: Readonly<Record<string, MarkState>> = { failing: "alert", "CI failing": "alert", changes: "alert", conflict: "alert", draft: "pr-open" };

export function prChip(raw: TreePr | null | undefined): PrChip | null {
  const pr = livePr(raw);
  if (!pr) return null;
  const exec = prExec(pr);
  const word = prWord(pr, exec);
  return { pr, mark: WORD_MARK[word] ?? exec ?? (`pr-${prState(pr)}` as MarkState), word, said: PR_SAID[exec ?? ""] ?? word };
}

export const WORKERS_SHOWN = 1;

export interface WorkerView {
  all: TreeWorker[];
  shown: TreeWorker[];
  extra: number;
  done: TreeWorker[];
}

export function workersOf(t: Ticket, cards: readonly PlacedCard[], open: boolean): WorkerView {
  const all = t.workers ?? [];
  const live = all.filter((w) => !w.done);
  const done = all.filter((w) => w.done);
  const extra = Math.max(0, live.length - WORKERS_SHOWN);
  const order = ["need", "fail", "run", "launch", "wait", "idle", "pause", "done"];
  const rank = (w: TreeWorker) => order.indexOf(workerState(w, cards));
  const tpr = t.pr?.url;
  const prRank = (w: TreeWorker) => {
    if (w.pr && tpr && w.pr.url === tpr) return Number.MAX_SAFE_INTEGER;
    const i = w.pr ? ["alert", "pr-green", "pr-review"].indexOf(prExec(w.pr) ?? "") : -1;
    return i < 0 ? Number.MAX_SAFE_INTEGER : i;
  };
  const shown = open && (extra || done.length) ? all : [...live].sort((a, b) => rank(a) - rank(b) || prRank(a) - prRank(b)).slice(0, WORKERS_SHOWN);
  return { all, shown, extra, done };
}

export function workerName(w: TreeWorker, t: Ticket): string {
  const l = w.label ?? "";
  if (t.label && l.startsWith(`${t.label} `)) return l.slice(t.label.length + 1);
  const n = /#(\d+)$/.exec(t.label);
  return n && l.startsWith(`#${n[1]} `) ? l.slice((n[1] ?? "").length + 2) : l;
}

export function rowAt(t: Ticket, cards: readonly PlacedCard[]): { iso: string | null; local: string | null } {
  const l = t.latest;
  return !cards.length && l?.iso ? { iso: l.iso, local: l.at ?? null } : lastAt(t, cards);
}

export function runningAt(t: Ticket): string | null {
  const heard = [t.status === "running" ? t.upAt : null, ...(t.workers ?? []).filter((w) => workerState(w, []) === "run").map((w) => w.upAt)];
  return heard.reduce<string | null>((a, b) => (Date.parse(b ?? "") > (Date.parse(a ?? "") || 0) ? (b ?? null) : a), null);
}

export function lastAt(t: Ticket, cards: readonly PlacedCard[]): { iso: string | null; local: string | null } {
  const c = cards[0];
  if (c) return { iso: c.at, local: c.atLocal };
  const all = [t, ...(t.workers ?? [])].filter((x) => Date.parse(x.upAt ?? ""));
  if (!all.length) return { iso: null, local: t.lastUp ?? null };
  const top = all.reduce((a, b) => (Date.parse(b.upAt ?? "") > Date.parse(a.upAt ?? "") ? b : a));
  return { iso: top.upAt ?? null, local: top.lastUp ?? null };
}
