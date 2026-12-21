import { cardThread } from "../api/board";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { FeedEntry, SettledItem } from "../panes/activity";
import { FAIL_KINDS } from "../panes/needs";
import { livePr, loosePrs, prExec, prRepo, prRows, type LivePr, type PrRow } from "../panes/prs";
import { cardsByThread, ticketsOf, ticketState, type QueuedIssue, type Ticket, type TicketGroup, type TreeWorker } from "../panes/tickets";

export type FacetKey = "projects" | "statuses" | "kinds";
export const FACET_KEYS: readonly FacetKey[] = ["projects", "statuses", "kinds"];

export interface Filter {
  readonly projects: ReadonlySet<string>;
  readonly statuses: ReadonlySet<string>;
  readonly kinds: ReadonlySet<string>;
  readonly q: string;
}

export const NO_FILTER: Filter = { projects: new Set(), statuses: new Set(), kinds: new Set(), q: "" };

export const PHASES: readonly (readonly [string, string])[] = [
  ["running", "running"],
  ["ready", "ready to launch"],
  ["waiting", "needs you"],
  ["blocked", "blocked"],
  ["external", "blocked: external"],
  ["paused", "paused"],
  ["pr-green", "ready to merge"],
  ["pr-review", "in review or CI"],
  ["alert", "alert"],
  ["done", "done"],
];

export const CARD_KINDS: readonly string[] = ["gate", "blocker", "report", "escalate", "exception"];

export interface Place {
  id: string;
  repo: string;
  title: string;
}

export interface Desc {
  place: Place | null;
  phase: string | readonly string[] | null;
  kind?: string;
  text: readonly unknown[];
}

export type Known = ReadonlyMap<string, Place>;

export function filtering(f: Filter): boolean {
  return f.projects.size > 0 || f.statuses.size > 0 || f.kinds.size > 0 || f.q.trim() !== "";
}

const str = (v: unknown) => (typeof v === "string" ? v.trim() : typeof v === "number" ? String(v) : "");

function record(v: unknown): Record<string, unknown> | null {
  return v !== null && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
}

export function placeOf(it: unknown): Place | null {
  const o = record(it);
  if (!o) return null;
  const project = record(o.project);
  const id = str(project?.id);
  const repo = str(o.repo);
  const title = str(project?.title);
  return id || repo || title ? { id, repo, title } : null;
}

export function placeKey(p: Place | null): string {
  return p ? p.id || p.repo.toLowerCase() || p.title.toLowerCase() : "";
}

export function placeHit(p: Place | null | undefined, v: string): boolean {
  if (!p) return false;
  if (p.id && v === p.id) return true;
  const low = v.toLowerCase();
  return (!!p.repo && low === p.repo.toLowerCase()) || (!!p.title && low === p.title.toLowerCase());
}

export function knownPlaces(board: BoardState | null): Known {
  const m = new Map<string, Place>();
  if (!board) return m;
  const add = (it: unknown) => {
    const p = placeOf(it);
    const k = placeKey(p);
    if (!p || !k) return;
    const o = m.get(k);
    if (!o) m.set(k, { ...p });
    else {
      o.repo = o.repo || p.repo;
      o.title = o.title || p.title;
    }
  };
  for (const list of [board.tree, board.settled.tickets, board.cards, board.feed, board.newIssues, board.dismissedIssues] as readonly (readonly unknown[])[]) for (const it of list) add(it);
  for (const r of prRows(ticketsOf(board.tree), board.cards, loosePrs(board.loosePrs))) if (!r.t.thread) add(r.t);
  return m;
}

export function placeMatch(p: Place | null, v: string, known: Known): boolean {
  if (placeHit(p, v)) return true;
  if (p?.id) return placeHit(known.get(p.id), v);
  if (!p?.repo) return false;
  const k = known.get(v);
  return !!k?.id && k.repo.toLowerCase() === p.repo.toLowerCase();
}

export interface ProjectValue {
  value: string;
  label: string;
  title: string | null;
  place: Place | null;
}

export function projectValues(known: Known, picked: ReadonlySet<string>): ProjectValue[] {
  const m = new Map<string, ProjectValue>();
  const all = [...known];
  for (const [k, p] of all) {
    if (!p.id && p.repo && all.some(([, o]) => o.id && o.repo.toLowerCase() === p.repo.toLowerCase())) continue;
    const label = p.repo || p.title || p.id;
    m.set(k, { value: k, label, title: p.title && p.title !== label ? `T3 project ${p.title}` : null, place: p });
  }
  const listed = [...m.values()];
  for (const v of picked) if (!m.has(v) && !listed.some((o) => placeHit(o.place, v))) m.set(v, { value: v, label: v, title: null, place: null });
  return [...m.values()].sort((a, b) => a.label.localeCompare(b.label) || (a.value < b.value ? -1 : 1));
}

export function projectLabel(v: string, known: Known): string {
  return projectValues(known, new Set([v])).find((o) => o.value === v || placeHit(o.place, v))?.label ?? v;
}

export function extOf(flow: FlowView | null): Set<string> {
  const out = new Set<string>();
  for (const n of flow?.graph?.nodes ?? []) if (n.external && n.ticket?.thread) out.add(n.ticket.thread);
  return out;
}

export function phaseOf(t: Ticket, cards: readonly PlacedCard[], ext: ReadonlySet<string>): string[] {
  if (t.done) return ["done"];
  const tags = new Set<string>();
  for (const x of [t, ...(t.workers ?? []).filter((w) => !w.done)]) {
    const e = x.pr ? prExec(x.pr) : null;
    if (e) tags.add(e);
    if (x.paused) tags.add("paused");
  }
  if (cards.some((c) => FAIL_KINDS.has(c.kind)) || ticketState(t, []) === "fail") tags.add("blocked");
  if (t.thread && ext.has(t.thread)) tags.add("external");
  if (cards.length) tags.add("waiting");
  else if (!tags.has("blocked") && !t.paused) tags.add("running");
  return [...tags];
}

export interface FilterCtx {
  needs: ReadonlyMap<string, PlacedCard[]>;
  tix: ReadonlyMap<string, Ticket>;
  settled: ReadonlyMap<string, Ticket>;
  ext: ReadonlySet<string>;
  known: Known;
}

export function filterCtx(board: BoardState, ext: ReadonlySet<string>, known: Known = knownPlaces(board)): FilterCtx {
  const needs = cardsByThread(board.cards);
  const tix = new Map<string, Ticket>();
  for (const t of ticketsOf(board.tree)) if (t.thread) tix.set(t.thread, t);
  const settled = new Map<string, Ticket>();
  for (const t of ticketsOf(board.settled.tickets as JsonValue[])) if (t.thread) settled.set(t.thread, t);
  return { needs, tix, settled, ext, known };
}

function ticketPhase(thread: string | null | undefined, ctx: FilterCtx): string[] | string | null {
  const t = thread ? ctx.tix.get(thread) : undefined;
  if (t) return phaseOf(t, ctx.needs.get(t.thread ?? "") ?? [], ctx.ext);
  return thread && ctx.settled.has(thread) ? "done" : null;
}

const placeText = (t: Ticket) => [t.repo, t.project?.title];

function prRefs(p: LivePr): string[] {
  const repo = prRepo(p);
  return repo ? [`#${p.number}`, `${repo}#${p.number}`] : [`#${p.number}`];
}

export function prNumbers(xs: readonly TreeWorker[]): string[] {
  return xs
    .flatMap((x) => [x.pr, ...(x.otherPrs ?? [])])
    .map(livePr)
    .flatMap((p) => (p ? prRefs(p) : []));
}

export function ticketDesc(t: Ticket, ctx: FilterCtx, prs: readonly string[] = prNumbers([t, ...(t.workers ?? [])])): Desc {
  return {
    place: placeOf(t),
    phase: phaseOf(t, (t.thread && ctx.needs.get(t.thread)) || [], ctx.ext),
    text: [t.label, t.issue, t.title, t.humanTitle, t.issueTitle, ...placeText(t), ...prs],
  };
}

export function cardDesc(c: PlacedCard, ctx: FilterCtx): Desc {
  const thread = cardThread(c);
  const t = thread ? ctx.tix.get(thread) : undefined;
  return {
    place: placeOf(c) ?? placeOf(t),
    kind: c.kind,
    phase: ticketPhase(thread, ctx) ?? (FAIL_KINDS.has(c.kind) ? "blocked" : "waiting"),
    text: [c.id, c.label, c.text, c.cause, c.repo, record(c.project)?.title, t?.title],
  };
}

export function feedDesc(f: FeedEntry, ctx: FilterCtx): Desc {
  const t = f.ticket ? (ctx.tix.get(f.ticket) ?? ctx.settled.get(f.ticket)) : undefined;
  const s = f.ticketStatus;
  const known = s === "done" ? "done" : s === "failed" || s === "gone" ? "blocked" : s === "waiting" ? "waiting" : s ? "running" : null;
  return {
    place: placeOf(f) ?? placeOf(t),
    phase: ticketPhase(f.ticket, ctx) ?? known,
    text: [f.label, f.kind, f.head, f.repo, record(f.project)?.title, f.ticketLabel, f.ticketTitle, t?.label, t?.title, t?.humanTitle, t?.issueTitle],
  };
}

export function historyDescs(e: HistoryEvent, ctx: FilterCtx): Desc[] {
  const base = [e.kind, e.pr?.reference, e.pr?.title, e.pr ? `#${e.pr.number}` : null, e.repo];
  const project = record(e.project)?.title;
  if (!e.tickets.length) return [{ place: placeOf(e), phase: null, text: [...base, project] }];
  const lead = e.tickets.find((r) => !r.missing);
  const own = placeOf({ repo: e.repo });
  return e.tickets.map((r) => {
    const refs = [r.thread, r.label, r.issue, r.initiative];
    if (r.missing) return { place: own, phase: null, text: [...base, ...refs] };
    const t = ctx.tix.get(r.thread) ?? ctx.settled.get(r.thread);
    const first = r === lead;
    const at = placeOf(t);
    return {
      place: at ?? (first ? placeOf(e) : own),
      phase: ticketPhase(r.thread, ctx) ?? (r.done ? "done" : null),
      text: [...base, first ? project : null, at?.title, at?.repo, ...refs, t?.title, t?.humanTitle, t?.issueTitle],
    };
  });
}

export function historyMatches(e: HistoryEvent, f: Filter, ctx: FilterCtx): boolean {
  return historyDescs(e, ctx).some((d) => matches(d, f, ctx.known));
}

export function settledDesc(it: SettledItem): Desc {
  if (it.kind === "t") return { place: placeOf(it.t), phase: "done", text: [it.t.label, it.t.issue, it.t.title, it.t.humanTitle, it.t.issueTitle, it.t.link, ...placeText(it.t)] };
  return { place: null, phase: null, text: [it.a.question, it.a.answer] };
}

export function prDesc(r: PrRow, ctx: FilterCtx): Desc {
  const d = ticketDesc(r.t, ctx, []);
  const w = r.w;
  return { ...d, text: [...d.text, w?.label, w?.title, w?.humanTitle, w?.issueTitle, r.pr?.title, ...(r.pr ? prRefs(r.pr) : [])] };
}

const GH_URL = /^https?:\/\/(?:www\.)?github\.com\/([\w.-]+\/[\w.-]+)\/(?:pull|issues)\/(\d+)\/?(?:[?#].*)?$/;

const GH_REFS = /https?:\/\/(?:www\.)?github\.com\/([\w.-]+\/[\w.-]+)\/(?:pull|issues)\/(\d+)(?![\w%-])/g;

export function termsOf(q: string): string[] {
  return q.toLowerCase().split(/\s+/).filter(Boolean);
}

export function textHit(text: readonly unknown[], terms: readonly string[]): boolean {
  if (!terms.length) return true;
  const items = text.filter((x) => typeof x === "string" || typeof x === "number").map((x) => String(x).toLowerCase());
  const hay = items.join("\n");
  return terms.every((w) => {
    const m = GH_URL.exec(w);
    if (!m) return hay.includes(w);
    const ref = `${m[1]}#${m[2]}`;
    return items.includes(ref) || items.some((x) => [...x.matchAll(GH_REFS)].some((r) => `${r[1]}#${r[2]}` === ref));
  });
}

export function matches(d: Desc, f: Filter, known: Known): boolean {
  const has = (set: ReadonlySet<string>, v: string | null | undefined) => !set.size || (v !== null && v !== undefined && set.has(v));
  if (f.projects.size && ![...f.projects].some((v) => placeMatch(d.place, v, known))) return false;
  const phases: (string | null)[] = d.phase === null ? [null] : typeof d.phase === "string" ? [d.phase] : [...d.phase];
  if (!phases.length) phases.push(null);
  if (!phases.some((p) => has(f.statuses, p))) return false;
  if (d.kind !== undefined && !has(f.kinds, d.kind)) return false;
  return textHit(d.text, termsOf(f.q));
}

export function groupText(g: TicketGroup): unknown[] {
  return [g.name, g.sub, g.id.replace(/^(?:epic|repo):/, ""), g.init?.epicId, g.init?.runId, g.init?.repo];
}

function queuedDesc(q: QueuedIssue): Desc {
  const repo = q.n?.repo || q.id.slice(0, q.id.lastIndexOf("#"));
  return { place: repo ? { id: "", repo, title: "" } : null, phase: q.phase.length ? q.phase : null, text: [q.id, q.n?.label, q.n?.title, repo] };
}

export function withQueuedRepos(known: Known, groups: readonly TicketGroup[]): Known {
  const m = new Map(known);
  for (const q of groups.flatMap((g) => g.queued ?? [])) {
    const p = queuedDesc(q).place;
    const k = placeKey(p);
    if (p && k && !m.has(k)) m.set(k, p);
  }
  return m;
}

export function groupMatches(g: TicketGroup, f: Filter, ctx: FilterCtx): boolean {
  const items = [...g.rows.map((r) => ticketDesc(r.t, ctx)), ...(g.queued ?? []).map(queuedDesc)];
  if (items.some((d) => matches(d, f, ctx.known))) return true;
  const terms = termsOf(f.q);
  if (!terms.length || !textHit(groupText(g), terms)) return false;
  const facets = { ...f, q: "" };
  return items.some((d) => matches(d, facets, ctx.known));
}

export function shownCount(n: number, total: number, on: boolean): number | string {
  return on ? `${n}/${total}` : total;
}
