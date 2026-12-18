import type { DispatchHistory } from "./generated/DispatchHistory";
import type { HistoryEvent } from "./generated/HistoryEvent";
import type { HistoryGap } from "./generated/HistoryGap";
import type { HistoryKind } from "./generated/HistoryKind";
import type { HistoryStatus } from "./generated/HistoryStatus";

export interface HistoryTally {
  count: number;
  exact: boolean;
}

export interface LiveHistory {
  status: HistoryStatus;
  from: number;
  events: HistoryEvent[];
  merges: HistoryTally;
  starts: HistoryTally;
  gaps: HistoryGap[];
  truncated: boolean;
  error: string | null;
}

const UNKNOWN: HistoryTally = { count: 0, exact: false };

const toSecond = (ms: number) => Math.floor(ms / 1000) * 1000;

function unavailable(h: DispatchHistory | null | undefined, now: number): LiveHistory {
  const from = h ? Date.parse(h.from) : toSecond(now - 60 * 60_000);
  return { status: "unavailable", from, events: [], merges: UNKNOWN, starts: UNKNOWN, gaps: [], truncated: false, error: h?.error ?? null };
}

function tally(h: DispatchHistory, live: readonly HistoryEvent[], kind: HistoryKind, moved: boolean): HistoryTally {
  const { total, shown } = kind === "merge" ? h.merges : h.starts;
  const left = live.filter((e) => e.kind === kind).length;
  const hidden = total - shown;
  if (hidden <= 0) return { count: left, exact: true };
  if (!moved) return { count: total, exact: true };
  if (left < shown) return { count: left, exact: true };
  return { count: left + hidden, exact: false };
}

function gapsAt(h: DispatchHistory, from: number, now: number): HistoryGap[] {
  const gaps = h.gaps.filter((g) => (g.kind === "recording" ? g.since === null || Date.parse(g.since) > from : g.kind !== "lost" || (g.since !== null && Date.parse(g.since) >= from)));
  const stale = h.staleAfter === null || Date.parse(h.staleAfter) < toSecond(now);
  if (stale && !gaps.some((g) => g.kind === "watcher")) gaps.push({ kind: "watcher", since: h.observedThrough });
  return gaps;
}

export function liveHistory(h: DispatchHistory | null | undefined, now: number): LiveHistory {
  if (!h || h.status === "unavailable") return unavailable(h, now);
  const start = Date.parse(h.from);
  const from = Math.max(start, toSecond(now - h.windowMins * 60_000));
  const events = h.events.filter((e) => Date.parse(e.observedAt) >= from);
  const moved = from > start;
  const merges = tally(h, events, "merge", moved);
  const starts = tally(h, events, "start", moved);
  const gaps = gapsAt(h, from, now);
  const truncated = !merges.exact || !starts.exact || merges.count + starts.count > events.length;
  return { status: gaps.length ? "partial" : "complete", from, events, merges, starts, gaps, truncated, error: null };
}
