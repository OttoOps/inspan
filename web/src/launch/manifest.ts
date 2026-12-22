import type { ModelsView } from "../api/board";
import type { BoardState } from "../api/generated/BoardState";
import type { Capacity } from "../api/generated/Capacity";
import type { FlowView } from "../api/generated/FlowView";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { LeadTone } from "../layout/Lead";
import type { MarkState } from "../panes/Mark";
import { taskTitle } from "../panes/glanceBrief";
import { explicitTargetOf, newLabels, routeOf } from "../panes/newIssues";
import { capacityOf } from "../panes/queue";
import type { ReportKind } from "../panes/sense";
import { cardsByThread, issueRef, rowState, ticketsOf, titleOf, type RowState, type Ticket } from "../panes/tickets";
import { relatedWorkOf, severityOf, type SeverityInfo } from "../panes/triageJudge";
import { launchEntries, launchShorthand, parseIssueRef, refIdentity, resolveIssueProject, shorthandProject, type IssueRef } from "./refs";

export const MOST = 20;

export type Fate = "starts" | "open" | "twice" | "full" | "project" | "read" | "held" | "over";

export interface Line {
  at: number;
  raw: string;
  key: string;
  ref: string;
  title: string | null;
  known: boolean;
  fate: Fate;
  mark: MarkState;
  word: string;
  notes: string[];
}

export interface Room {
  used: number;
  cap: number;
  free: number;
  slots: { used: number; cap: number } | null;
}

export interface Plan {
  lines: Line[];
  starts: number;
  room: Room | null;
}

export interface PlanInput {
  text: string;
  board: Pick<BoardState, "tree" | "cards" | "newIssues" | "capacity"> | null;
  flow: FlowView | null;
  models: ModelsView | null;
  picks: ReadonlyMap<string, string>;
}

const OPEN_MARK: Readonly<Record<RowState, readonly [MarkState, string]>> = {
  run: ["run", "Already running"],
  launch: ["launch", "Already launching"],
  need: ["need", "Open, waits on you"],
  blocked: ["fail", "Open, blocked on you"],
  fail: ["fail", "Open, failed"],
  wait: ["wait", "Already waiting"],
  pause: ["pause", "Open, paused"],
  idle: ["idle", "Already open"],
  done: ["done", "Finished"],
};

export function roomOf(c: Capacity | null | undefined): Room | null {
  return c && c.slotsCap > 0 ? { used: c.slotsUsed, cap: c.slotsCap, free: Math.max(0, c.slotsFree), slots: c.activeWorkCap > 0 ? { used: c.activeWorkUsed, cap: c.activeWorkCap } : null } : null;
}

function sameIssue(a: IssueRef, b: IssueRef): boolean {
  if (a.tracker !== b.tracker || a.key.toLowerCase() !== b.key.toLowerCase()) return false;
  if (a.tracker === "jira") return !a.host || !b.host || a.site === b.site;
  return a.host === b.host && a.scope.toLowerCase() === b.scope.toLowerCase();
}

function shorthandRef(raw: string, d: ModelsView | null): { ref: string; parsed: IssueRef | null } | null {
  const p = shorthandProject(raw, d);
  const n = /(\d+)$/.exec(raw)?.[1];
  if (!p || !n) return null;
  const host = p.remote?.host?.toLowerCase();
  const path = p.remote?.path ?? p.githubRepo;
  const ref = !path ? null : !host || host === "github.com" ? `${path}#${n}` : `${host}/${path}#${n}`;
  return { ref: ref ?? `${p.title || p.id} ${n}`, parsed: ref ? parseIssueRef(ref) : null };
}

const refOf = (p: IssueRef) => (p.tracker === "jira" ? p.key : `${p.scope}#${p.key}`);

function ticketFor(p: IssueRef, tickets: readonly Ticket[]): Ticket | null {
  const hit = (t: Ticket) => [issueRef(t), t.issue, t.label].some((r) => {
    const o = r ? parseIssueRef(r) : null;
    return !!o && sameIssue(p, o);
  });
  return tickets.find((t) => !t.done && hit(t)) ?? tickets.find(hit) ?? null;
}

export function planOf({ text, board, flow: view, models, picks }: PlanInput): Plan {
  const flow = view?.enabled ? view : null;
  const tickets = ticketsOf(board?.tree ?? []);
  const cards = cardsByThread(board?.cards ?? []);
  const room = roomOf(board?.capacity);
  const seen = new Set<string>();
  let starts = 0;
  const lines = launchEntries(text).map((raw, at): Line => {
    const typed = parseIssueRef(raw);
    const short = typed ? null : shorthandRef(raw, models);
    const p = typed ?? short?.parsed ?? null;
    const key = refIdentity(short?.parsed ? short.ref : raw);
    const twice = seen.has(key);
    seen.add(key);
    const ref = p ? refOf(p) : (short?.ref ?? raw);
    const base = { at, raw, key: twice ? `${key}:${at}` : key, ref, title: null, known: false, notes: [] as string[] };
    if (!p && !short) return { ...base, fate: "read", mark: "idle", word: "Read at launch", notes: [launchShorthand(raw) ? "No single project here has that name" : "Starts too, once the board finds its issue"] };
    const t = p ? ticketFor(p, tickets) : null;
    const same = (i: { repo: string; number: number }) => p?.tracker === "github" && p.scope.toLowerCase() === i.repo.toLowerCase() && p.key === String(i.number);
    const node = flow?.graph?.nodes.find(same) ?? null;
    const queued = flow?.queue.find(same) ?? null;
    const blocked = flow?.blocked.find(same) ?? null;
    const report = board?.newIssues.find(same) ?? null;
    const named = (t && titleOf(t)) || queued?.title || blocked?.title || node?.title || report?.title || "";
    const title = named ? taskTitle(named) : null;
    const known = !!(t || node || queued || blocked || report);
    const row = { ...base, title, known };
    if (t && !t.done) {
      const theirs = (t.thread && cards.get(t.thread)) || [];
      const [mark, word] = OPEN_MARK[rowState(t, theirs)];
      return { ...row, fate: "open", mark, word };
    }
    if (twice) return { ...row, fate: "twice", mark: "idle", word: "Listed twice" };
    if (p && p.tracker !== "github" && !picks.get(raw) && models && !resolveIssueProject(p, models)) return { ...row, fate: "project", mark: "need", word: "Choose a project" };
    const route = report ? routeOf(report) : null;
    const overlap = report ? relatedWorkOf(report, tickets)[0] : undefined;
    const notes = [
      t?.done ? "Finished once already" : "",
      node?.state === "closed" || report?.disposition === "closed" ? "Closed on GitHub" : "",
      blocked?.blockers.length ? `Blocked by ${blocked.blockers.map((b) => b.label).slice(0, 2).join(", ")}${blocked.blockers.length > 2 || blocked.moreBlockers ? " and more" : ""}` : "",
      route ? `${route.label} already covers it` : "",
      overlap ? `May overlap ${overlap.ticket.label}` : "",
    ].filter(Boolean);
    if (room && starts >= room.free) return { ...row, fate: "full", mark: "fail", word: "Refused, no room", notes };
    starts += 1;
    return { ...row, fate: "starts", mark: "launch", word: "Starts now", notes };
  });
  if (lines.length <= MOST && !lines.some((l) => l.fate === "project")) return { lines, starts, room };
  const held = lines.map((l): Line => {
    if (l.at >= MOST) return { ...l, fate: "over", mark: "fail", word: `Past the ${MOST} limit` };
    return l.fate === "starts" || l.fate === "full" ? { ...l, fate: "held", mark: "wait", word: "Held" } : l;
  });
  return { lines: held, starts: 0, room };
}

export interface Verdict {
  tone: LeadTone;
  focus: string;
  rest: string;
  sub: string;
}

const issues = (n: number) => `${n} ${n === 1 ? "issue" : "issues"}`;

export function verdictOf({ lines, starts, room }: Plan): Verdict {
  const n = lines.length;
  const of = (f: Fate) => lines.filter((l) => l.fate === f).length;
  if (!n)
    return !room
      ? { tone: "waiting", focus: "Nothing", rest: " to start yet", sub: "Type an issue, or add one from the list." }
      : room.free
        ? { tone: "news", focus: `${room.free}`, rest: ` more ${room.free === 1 ? "ticket fits" : "tickets fit"}`, sub: "Each launch starts at once." }
        : { tone: "blocked", focus: "No room", rest: " for another ticket", sub: "Close or finish one first. A launch now is refused." };
  if (n > MOST) return { tone: "blocked", focus: `${MOST}`, rest: " at most in one launch", sub: `Take ${n - MOST} off the list. Until then none of them start.` };
  const project = of("project");
  if (project) return { tone: "needs", focus: `${project}`, rest: ` ${project === 1 ? "needs" : "need"} a project`, sub: "Choose it below. Until then nothing starts." };
  const read = of("read");
  const open = of("open");
  const full = of("full");
  const twice = of("twice");
  const rest = [open ? `${open} already on the board` : "", full ? `${full} over the ticket limit` : "", twice ? `${twice} listed twice` : "", read ? `${read} more once read` : ""].filter(Boolean);
  if (starts) {
    return { tone: "news", focus: `${starts}`, rest: `${starts < n ? ` of ${n}` : ""} ${starts === 1 ? "starts" : "start"} now`, sub: rest.join(" · ") };
  }
  if (read === n) return { tone: "waiting", focus: `${issues(n).replace(/issues?$/, n === 1 ? "line" : "lines")}`, rest: " to read first", sub: "Each one starts once the board knows its issue." };
  return { tone: full ? "blocked" : "waiting", focus: "None", rest: n === 1 ? " to start" : " of these start", sub: rest.join(" · ") };
}

export function dropEntry(text: string, at: number): string {
  let n = 0;
  return text
    .split(/\r?\n/)
    .flatMap((line) => {
      const here = launchEntries(line);
      const mine = at - n;
      n += here.length;
      if (mine < 0 || mine >= here.length) return [line];
      const kept = here.filter((_, i) => i !== mine);
      return kept.length ? [kept.join(" ")] : [];
    })
    .join("\n");
}

export function inlineLines(text: string): number | null {
  const rows = text.split(/\r?\n/);
  return text.trim() && rows.every((r, i) => launchEntries(r).length === 1 || (!r && i === rows.length - 1)) ? rows.length : null;
}

export function addEntry(text: string, ref: string): string {
  const kept = text.replace(/\s+$/, "");
  return kept ? `${kept}\n${ref}` : ref;
}

export interface Offer {
  key: string;
  ref: string;
  label: string;
  title: string;
  severity: SeverityInfo | null;
  at: string | null;
  near: string | null;
}

export interface Offers {
  ready: Offer[];
  why: string;
  reports: Offer[];
}

function whyReady(v: FlowView, room: Room | null): string {
  const flow = capacityOf(v);
  if (v.launch === "off") return "Nothing starts these until you do";
  if (!flow.free) return room?.free ? "Flow is full. By hand skips the wait" : "Waiting for room";
  return v.launch === "auto" ? "The flow starts these on its own" : "The flow asks you before each one";
}

const filed = (i: NewIssueView) => Date.parse(i.at) || 0;

export function offersOf(plan: Plan, board: PlanInput["board"], flow: FlowView | null, kinds: Readonly<Record<string, ReportKind>> = {}): Offers {
  const taken = new Set(plan.lines.map((l) => l.key));
  const tickets = ticketsOf(board?.tree ?? []);
  const free = (ref: string) => {
    const key = refIdentity(ref);
    if (taken.has(key)) return null;
    const p = parseIssueRef(ref);
    const t = p && ticketFor(p, tickets);
    if (t && !t.done) return null;
    taken.add(key);
    return key;
  };
  const ready = (flow?.enabled ? flow.queue : []).flatMap((i): Offer[] => {
    const ref = `${i.repo}#${i.number}`;
    const key = free(ref);
    return key ? [{ key, ref, label: i.label, title: taskTitle(i.title), severity: null, at: null, near: null }] : [];
  });
  const reports = (board?.newIssues ?? [])
    .filter((i) => newLabels(i).canLaunch)
    .map((i) => ({ i, severity: severityOf(i, kinds[i.id]) }))
    .sort((a, b) => b.severity.tier - a.severity.tier || filed(b.i) - filed(a.i))
    .flatMap(({ i, severity }): Offer[] => {
      const ref = explicitTargetOf(i);
      const key = ref && free(ref);
      const near = ref && key ? relatedWorkOf(i, tickets).find((r) => r.running)?.ticket.label ?? null : null;
      return ref && key ? [{ key, ref, label: i.label, title: taskTitle(i.title ?? i.label), severity, at: i.at, near }] : [];
    });
  return { ready, why: flow && ready.length ? whyReady(flow, roomOf(board?.capacity)) : "", reports };
}
