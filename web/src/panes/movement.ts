import { useEffect, useMemo, useRef, useState } from "react";
import type { BoardState } from "../api/generated/BoardState";
import type { DispatchHistory } from "../api/generated/DispatchHistory";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import type { HistoryGap } from "../api/generated/HistoryGap";
import type { HistoryKind } from "../api/generated/HistoryKind";
import type { HistoryTicket } from "../api/generated/HistoryTicket";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { liveHistory, type HistoryTally } from "../api/history";
import { useBoardFilter } from "../filter/FilterProvider";
import { gitlabIssueUrl } from "../forge";
import { issueUrl } from "../inspector/model";
import { parseIssueRef } from "../launch/refs";
import { useBoard } from "../store/react";
import { AGE_TICK_MS, useDeadline } from "./hooks";
import { safeUrl } from "./needs";
import { ticketsOf } from "./tickets";

export type MoveState = "unknown" | "empty" | "moved";

export interface Movement {
  state: MoveState;
  from: number;
  asOf: number | null;
  events: HistoryEvent[];
  merges: HistoryTally;
  starts: HistoryTally;
  filtered: boolean;
  hidden: number;
  sent: Record<HistoryKind, number>;
  gaps: HistoryGap[];
  offline: number | null;
  error: string | null;
}

export interface Scope {
  on: boolean;
  history: (e: HistoryEvent) => boolean;
}

const ALL: Scope = { on: false, history: () => true };

const at = (iso: string | null | undefined) => {
  const t = Date.parse(iso ?? "");
  return Number.isFinite(t) ? t : null;
};

const toSecond = (ms: number) => Math.floor(ms / 1000) * 1000;

export const moveKey = (e: HistoryEvent): string => e.id;

export function fresher(kept: DispatchHistory | null, next: DispatchHistory | null | undefined): DispatchHistory | null {
  if (!next) return null;
  if (!kept || kept === next) return next;
  const was = at(kept.asOf);
  const now = at(next.asOf);
  return was !== null && now !== null && now < was ? kept : next;
}

function dedupe(events: readonly HistoryEvent[], sent: readonly HistoryEvent[], from: number): { events: HistoryEvent[]; dupes: Record<HistoryKind, number> } {
  const first = new Map<string, number>();
  for (const e of sent) first.set(moveKey(e), Math.min(first.get(moveKey(e)) ?? Infinity, at(e.observedAt) ?? Infinity));
  const byKey = new Map<string, HistoryEvent>();
  const dupes: Record<HistoryKind, number> = { merge: 0, start: 0 };
  for (const e of events) {
    const key = moveKey(e);
    const had = byKey.get(key);
    if ((first.get(key) ?? Infinity) < from) {
      dupes[e.kind] += 1;
      continue;
    }
    if (!had) {
      byKey.set(key, e);
      continue;
    }
    dupes[e.kind] += 1;
    if ((at(e.observedAt) ?? Infinity) < (at(had.observedAt) ?? Infinity)) byKey.set(key, e);
  }
  const sorted = [...byKey.values()].sort((a, b) => (at(b.observedAt) ?? 0) - (at(a.observedAt) ?? 0) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  return { events: sorted, dupes };
}

export function movementOf(h: DispatchHistory | null | undefined, now: number, scope: Scope = ALL, offline: number | null = null): Movement {
  const live = liveHistory(h, now);
  const asOf = at(h?.asOf);
  const sent = { merge: h?.merges.shown ?? 0, start: h?.starts.shown ?? 0 };
  const base = { from: live.from, asOf, filtered: scope.on, sent, offline };
  if (live.status === "unavailable") return { ...base, state: "unknown", events: [], merges: live.merges, starts: live.starts, hidden: 0, gaps: [], error: live.error };
  const { events: all, dupes } = dedupe(live.events, h?.events ?? [], live.from);
  const events = scope.on ? all.filter(scope.history) : all;
  const tally = (kind: HistoryKind): HistoryTally => {
    const t = kind === "merge" ? live.merges : live.starts;
    const held = all.filter((e) => e.kind === kind).length;
    if (!scope.on) return t.exact ? { count: Math.max(held, t.count - dupes[kind]), exact: true } : { count: held, exact: false };
    const c = kind === "merge" ? h?.merges : h?.starts;
    const left = live.events.filter((e) => e.kind === kind).length;
    return { count: events.filter((e) => e.kind === kind).length, exact: t.exact && (!c || c.total <= c.shown || left < c.shown) };
  };
  const merges = tally("merge");
  const starts = tally("start");
  return { ...base, state: merges.count + starts.count > 0 ? "moved" : "empty", events, merges, starts, hidden: all.length - events.length, gaps: live.gaps, error: null };
}

export function nextChange(h: DispatchHistory | null | undefined, now: number): number {
  if (!h || h.status === "unavailable") return Infinity;
  const window = h.windowMins * 60_000;
  const due: number[] = [];
  const after = (iso: string | null) => {
    const t = at(iso);
    return t === null ? null : toSecond(t) + 1000;
  };
  for (const e of h.events) {
    const t = after(e.observedAt);
    if (t !== null) due.push(t + window);
  }
  const stale = after(h.staleAfter);
  if (stale !== null) due.push(stale);
  for (const g of h.gaps) {
    const t = after(g.since);
    if (t !== null) due.push(t + window);
  }
  return due.filter((t) => t > now).reduce((a, b) => Math.min(a, b), Infinity);
}

export interface Evidence {
  href: string;
  thread: boolean;
  text: string;
}

export type Links = ReadonlyMap<string, string>;

export function threadLinks(board: Pick<BoardState, "tree" | "settled"> | null): Links {
  const links = new Map<string, string>();
  if (!board) return links;
  for (const list of [board.settled.tickets as JsonValue[], board.tree]) {
    for (const t of ticketsOf(list)) {
      const href = safeUrl(t.link);
      if (t.thread && href) links.set(t.thread, href);
    }
  }
  return links;
}

export const leadTicket = (e: HistoryEvent): HistoryTicket | undefined => e.tickets.find((t) => !t.missing) ?? e.tickets[0];

function issueHref(issue: string | null): string | null {
  if (!issue) return null;
  const s = issue.trim();
  const gitlab = gitlabIssueUrl(s);
  if (gitlab) return gitlab;
  const hosted = safeUrl(s);
  if (hosted) return hosted;
  const ref = parseIssueRef(s);
  if (ref?.tracker === "jira" && ref.site) return safeUrl(`https://${ref.site}/browse/${ref.key}`);
  return /^[\w.-]+\/[\w.-]+#\d+$/.test(s) ? issueUrl(s, null) : null;
}

export function ticketName(t: HistoryTicket | undefined): string {
  if (!t) return "";
  return t.label ?? t.issue ?? (t.missing ? "a ticket no longer on the board" : t.thread);
}

export function evidenceOf(e: HistoryEvent, links: Links): Evidence | null {
  if (e.kind === "merge") {
    const href = safeUrl(e.pr?.url);
    return href && e.pr ? { href, thread: false, text: e.pr.reference } : null;
  }
  const t = leadTicket(e);
  if (!t) return null;
  const thread = t.missing ? null : links.get(t.thread);
  if (thread) return { href: thread, thread: true, text: ticketName(t) };
  const issue = issueHref(t.issue);
  return issue ? { href: issue, thread: false, text: ticketName(t) } : null;
}

export function useMovement(): { movement: Movement | null; links: Links } {
  const raw = useBoard((s) => (s.board ? (s.board.history ?? null) : undefined));
  const tree = useBoard((s) => s.board?.tree);
  const settled = useBoard((s) => s.board?.settled);
  const links = useMemo(() => threadLinks(tree && settled ? { tree, settled } : null), [tree, settled]);
  const filter = useBoardFilter();
  const offline = useBoard((s) => (s.board && s.connection !== "live" ? (s.boardAt ?? s.offlineSince) : null));
  const kept = useRef<DispatchHistory | null>(null);
  const history = raw === undefined ? null : fresher(kept.current, raw);
  kept.current = history;
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), AGE_TICK_MS);
    return () => window.clearInterval(timer);
  }, []);
  useDeadline(nextChange(history, now), setNow);
  const movement = raw === undefined ? null : movementOf(history, now, filter, offline);
  return { movement, links };
}
