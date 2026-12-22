import type { BoardState } from "../api/generated/BoardState";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { FeedEntry, FeedGroup } from "./activity";
import { activityLabel, eventLine, eventVerb, feedHead, feedKey, movedNote } from "./activity";
import { askTone } from "./AskLink";
import { feedTime, isFresh, type Moves, type Since } from "./digest";
import type { MarkState } from "./Mark";
import type { Movement } from "./movement";
import { age } from "./needs";
import { refIndex, ticketRef } from "./refs";
import { titleOf, type Ticket } from "./tickets";

export const HOUR_MS = 3_600_000;
export const QUIET_GAP_MS = 15 * 60_000;

export const TRACK_W = 232;
export const GUTTER_END = 30;
export const BREAK_X = 34;
export const AXIS_START = 42;
export const AXIS_END = 224;

export type StoryTone = "fail" | "need" | "done" | "pause" | "move";

export interface StoryStep {
  key: string;
  at: number;
  iso: string | null;
  label: string;
  tone: StoryTone;
  source: "feed" | "history";
  inHour: boolean;
  entry?: FeedEntry;
}

export interface ChronoDot {
  id: string;
  at: number;
  x: number;
  tone: StoryTone;
  ticket: string | null;
  groupKey: string | null;
  title: string;
  summary: string;
  stack: number;
}

export interface GapNote {
  ms: number;
  label: string;
  tier: "short" | "medium" | "long";
  silent: boolean;
}

export interface HourVerdict {
  headline: string;
  headlineTone: StoryTone | "quiet";
  broken: number;
  needs: number;
  merged: number;
  started: number;
  changed: number;
  lastLifeAt: number | null;
  lastLifeTone: StoryTone | "quiet";
  silentMs: number;
}

export interface StoryRowMeta {
  groupKey: string;
  ticket: string | null;
  tone: StoryTone;
  mark: MarkState | null;
  word: string;
  steps: StoryStep[];
  gapBefore: GapNote | null;
  fresh: boolean;
}

export interface ActivityStoryModel {
  windowStart: number;
  windowEnd: number;
  visitX: number | null;
  dots: ChronoDot[];
  verdict: HourVerdict;
  rows: Map<string, StoryRowMeta>;
  topSilence: GapNote | null;
}

const FAIL_RE = /\b(failed|refused|rejected|crashed|unconfirmed|denied|timed out|oom)\b/i;
const MERGE_RE = /^Merged\b/i;
const LAUNCH_RE = /\b(launched|started|queued)\b/i;
const REVIEW_RE = /\b(review|checks passed|checks green|fixes committed)\b/i;
const WAIT_RE = /\b(waiting for|queued|device checks|resume check)\b/i;

export function trackX(at: number, windowStart: number, windowEnd: number): number {
  if (at < windowStart) return 16;
  const frac = Math.max(0, Math.min(1, (at - windowStart) / Math.max(1, windowEnd - windowStart)));
  return AXIS_START + frac * (AXIS_END - AXIS_START);
}

export function markToTone(mk: MarkState | null | undefined, asleep = false): StoryTone {
  if (!mk) return "move";
  if (mk === "fail" || mk === "alert" || mk === "pr-closed") return "fail";
  if (mk === "need") return asleep ? "move" : "need";
  if (mk === "done" || mk === "pr-merged" || mk === "pr-green") return "done";
  if (mk === "pause") return "pause";
  return "move";
}

export function entryTone(f: FeedEntry): StoryTone {
  const head = f.head ?? "";
  if (MERGE_RE.test(head.trim())) return "done";
  if (FAIL_RE.test(head)) return "fail";
  return "move";
}

export function stepStage(f: FeedEntry, sub: string): string {
  const move = movedNote(f);
  if (move) return "Moved";
  const head = feedHead(f.head, sub);
  const ev = eventLine(head);
  const verb = eventVerb(ev);
  if (verb) return verb;
  if (MERGE_RE.test(head)) {
    const pr = /#(\d+)/.exec(head);
    return pr ? `Merged #${pr[1]}` : "Merged";
  }
  if (FAIL_RE.test(head)) {
    if (/refused/i.test(head)) return "Refused";
    if (/rejected/i.test(head)) return "Rejected";
    if (/crashed/i.test(head)) return "Crashed";
    return "Failed";
  }
  const act = f.kind === "note" ? activityLabel(f.activity) : null;
  if (act === "Review") return "In review";
  if (act === "Waiting for CI") return "Waiting for CI";
  if (act === "Addressing feedback") return "Fixes";
  if (act) return act;
  if (f.activity === "test") return "Testing";
  if (f.activity === "implement") return "Building";
  if (/queued/i.test(head)) return "Queued";
  if (/device checks/i.test(head)) return "Device checks";
  if (/migrat/i.test(head)) return "Migrating";
  if (/resume check/i.test(head)) return "Resume check";
  if (REVIEW_RE.test(head)) return "Review";
  if (LAUNCH_RE.test(head)) return "Launched";
  if (WAIT_RE.test(head)) return "Waiting";
  return "Updated";
}

export function formatGap(ms: number, silent: boolean): GapNote | null {
  if (ms < QUIET_GAP_MS) return null;
  const mins = Math.round(ms / 60_000);
  const hrs = Math.floor(mins / 60);
  const rem = mins % 60;
  const span = hrs ? (rem ? `${hrs}h ${rem}m` : `${hrs}h`) : `${mins}m`;
  const tier: GapNote["tier"] = mins >= 60 ? "long" : mins >= 30 ? "medium" : "short";
  return { ms, label: silent ? `${span} quiet` : `${span} gap`, tier, silent };
}

function historyTicketThread(e: HistoryEvent): string | null {
  return e.tickets.find((t) => !t.missing)?.thread ?? e.tickets[0]?.thread ?? null;
}

function historyLabel(e: HistoryEvent, tickets: readonly Ticket[]): string {
  const th = historyTicketThread(e);
  const t = th ? tickets.find((x) => x.thread === th) : undefined;
  return t ? titleOf(t) || t.label : e.tickets[0]?.label ?? e.pr?.reference ?? "Ticket";
}

function dedupeNearby(steps: StoryStep[]): StoryStep[] {
  const sorted = [...steps].sort((a, b) => a.at - b.at);
  const out: StoryStep[] = [];
  for (const s of sorted) {
    const prev = out[out.length - 1];
    if (prev && prev.tone === s.tone && prev.source !== s.source && Math.abs(prev.at - s.at) < 120_000) {
      if (s.source === "feed") out[out.length - 1] = s;
      continue;
    }
    out.push(s);
  }
  return out;
}

export function buildActivityStory(opts: {
  board: BoardState | null;
  groups: readonly FeedGroup[];
  allFeed: readonly FeedEntry[];
  tickets: readonly Ticket[];
  requests: ReadonlyMap<string, PlacedCard | undefined>;
  asleep: ReadonlySet<string>;
  movement: Movement | null;
  moves: Moves | null;
  since: Since;
  now: number;
  askedCount: number;
}): ActivityStoryModel {
  const { board, groups, allFeed, tickets, requests, asleep, movement, moves, since, now, askedCount } = opts;
  const ix = board ? refIndex(board) : null;
  const windowEnd = now;
  const windowStart = now - HOUR_MS;
  const visitX = since.at !== null && since.from >= windowStart && since.from <= windowEnd ? trackX(since.from, windowStart, windowEnd) : null;

  const historyEvents = movement && movement.state !== "unknown" ? movement.events : [];
  const historyByTicket = new Map<string, HistoryEvent[]>();
  for (const e of historyEvents) {
    for (const tk of e.tickets) {
      if (!tk.thread) continue;
      const list = historyByTicket.get(tk.thread) ?? [];
      list.push(e);
      historyByTicket.set(tk.thread, list);
    }
  }

  const allTimestamps: number[] = [];
  for (const f of allFeed) {
    const t = feedTime(f);
    if (t) allTimestamps.push(t);
  }
  for (const e of historyEvents) {
    const t = Date.parse(e.observedAt);
    if (Number.isFinite(t)) allTimestamps.push(t);
  }

  const rows = new Map<string, StoryRowMeta>();
  const groupByTicket = new Map<string, string>();
  for (const g of groups) {
    if (g.ticket && !groupByTicket.has(g.ticket)) groupByTicket.set(g.ticket, g.key);
  }

  const rawDots: Omit<ChronoDot, "stack">[] = [];
  const seenDotKeys = new Set<string>();

  let brokenCount = 0;
  const brokenTickets = new Set<string>();
  const freshTickets = new Set<string>();
  let freshUngrouped = 0;

  for (let i = 0; i < groups.length; i++) {
    const g = groups[i]!;
    const latest = g.rows[0]!;
    const t = g.ticket ? tickets.find((x) => x.thread === g.ticket) : undefined;
    const ref = ix && t ? ticketRef(ix, t) : null;
    const req = g.ticket ? requests.get(g.ticket) : undefined;
    const isAsleep = !!g.ticket && asleep.has(g.ticket) && !req;
    const fresh = isFresh(g, since);

    let tone: StoryTone;
    if (req && askTone(req) === "fail") tone = "fail";
    else if (ref) tone = markToTone(ref.mk, isAsleep);
    else tone = entryTone(latest);

    if (tone === "fail") {
      if (g.ticket) brokenTickets.add(g.ticket);
      else brokenCount += 1;
    }

    if (fresh) {
      if (g.ticket) freshTickets.add(g.ticket);
      else freshUngrouped += 1;
    }

    const rawSteps: StoryStep[] = g.rows.map((r, idx) => {
      const at = feedTime(r);
      const isHead = idx === 0;
      const stepTone: StoryTone = isHead ? tone : entryTone(r);
      return {
        key: feedKey(r),
        at,
        iso: r.iso ?? null,
        label: stepStage(r, ""),
        tone: stepTone,
        source: "feed",
        inHour: at >= windowStart,
        entry: r,
      };
    });

    if (g.ticket) {
      for (const he of historyByTicket.get(g.ticket) ?? []) {
        const at = Date.parse(he.observedAt);
        if (!Number.isFinite(at)) continue;
        rawSteps.push({
          key: `hist:${he.id}`,
          at,
          iso: he.observedAt,
          label: he.kind === "merge" ? (he.pr?.reference ? `Merged #${he.pr.reference.split("#").pop()}` : "Merged") : "Started",
          tone: he.kind === "merge" ? "done" : "move",
          source: "history",
          inHour: at >= windowStart,
        });
      }
    }

    const steps = dedupeNearby(rawSteps);

    let gapBefore: GapNote | null = null;
    if (i > 0) {
      const prevAt = feedTime(groups[i - 1]!.rows[0]);
      const currAt = feedTime(latest);
      if (prevAt > 0 && currAt > 0 && prevAt > currAt) {
        const gapMs = prevAt - currAt;
        if (gapMs >= QUIET_GAP_MS) {
          const hadInner = allTimestamps.some((ts) => ts > currAt + 30_000 && ts < prevAt - 30_000);
          gapBefore = formatGap(gapMs, !hadInner);
        }
      }
    }

    const fallbackMark: MarkState | null =
      tone === "fail" ? "fail" : tone === "done" ? "done" : tone === "need" ? "need" : tone === "pause" ? "pause" : null;

    rows.set(g.key, {
      groupKey: g.key,
      ticket: g.ticket,
      tone,
      mark: ref ? (ref.mk === "need" && isAsleep ? "wait" : ref.mk) : fallbackMark,
      word: ref ? (ref.mk === "need" && isAsleep ? "snoozed" : ref.word) : tone === "fail" ? "failed" : tone === "done" ? "done" : "activity",
      steps,
      gapBefore,
      fresh,
    });

    const title = t ? titleOf(t) || t.label : movedNote(latest)?.item ?? latest.ticketLabel ?? latest.label ?? "Board";
    for (const s of steps) {
      if (s.at < windowStart || s.at > windowEnd) continue;
      const dKey = `${g.ticket ?? g.key}:${Math.round(s.at / 60_000)}:${s.tone}`;
      if (seenDotKeys.has(dKey)) continue;
      seenDotKeys.add(dKey);
      rawDots.push({
        id: s.key,
        at: s.at,
        x: trackX(s.at, windowStart, windowEnd),
        tone: s.tone,
        ticket: g.ticket,
        groupKey: g.key,
        title,
        summary: `${s.label} · ${age(new Date(s.at).toISOString(), now)} ago`,
      });
    }
  }

  for (const he of historyEvents) {
    const at = Date.parse(he.observedAt);
    if (!Number.isFinite(at) || at < windowStart || at > windowEnd) continue;
    const th = historyTicketThread(he);
    const tone: StoryTone = he.kind === "merge" ? "done" : "move";
    const dKey = `${th ?? he.id}:${Math.round(at / 60_000)}:${tone}`;
    if (seenDotKeys.has(dKey)) continue;
    seenDotKeys.add(dKey);
    const label = historyLabel(he, tickets);
    const what = he.kind === "merge" ? (he.pr?.reference ? `Merged #${he.pr.reference.split("#").pop()}` : "Merged") : "Started";
    rawDots.push({
      id: `h:${he.id}`,
      at,
      x: trackX(at, windowStart, windowEnd),
      tone,
      ticket: th,
      groupKey: th ? (groupByTicket.get(th) ?? null) : null,
      title: label,
      summary: `${what} · ${age(he.observedAt, now)} ago`,
    });
  }

  rawDots.sort((a, b) => a.at - b.at);
  const bucketCounts = new Map<string, number>();
  const dots: ChronoDot[] = rawDots.map((d) => {
    const slot = Math.floor(((d.x - AXIS_START) / Math.max(1, AXIS_END - AXIS_START)) * 28);
    const band = d.tone === "fail" ? "down" : d.tone === "need" ? "mid" : "up";
    const bk = `${band}:${slot}`;
    const stack = bucketCounts.get(bk) ?? 0;
    bucketCounts.set(bk, stack + 1);
    return { ...d, stack };
  });

  const broken = brokenTickets.size + brokenCount;
  const merged = moves ? moves.merges.length : groups.filter((g) => isFresh(g, since) && rows.get(g.key)?.tone === "done").length;
  const started = moves ? moves.starts.length : 0;
  const changed = freshTickets.size || freshUngrouped;

  const newestFeed = feedTime(groups[0]?.rows[0]);
  const newestHistory = historyEvents.reduce((m, e) => Math.max(m, Date.parse(e.observedAt) || 0), 0);
  const lastLifeAt = newestFeed && newestFeed >= windowStart ? newestFeed : Math.max(newestFeed, newestHistory) || null;
  const silentMs = lastLifeAt ? Math.max(0, now - lastLifeAt) : 0;
  const topRowTone = groups[0] ? (rows.get(groups[0].key)?.tone ?? "move") : "move";
  const lastLifeTone: StoryTone | "quiet" = !lastLifeAt ? "quiet" : silentMs >= HOUR_MS ? "pause" : newestFeed === lastLifeAt ? topRowTone : "move";

  const topSilence = lastLifeAt && silentMs >= QUIET_GAP_MS ? formatGap(silentMs, true) : null;

  let headline = "";
  let headlineTone: StoryTone | "quiet" = "move";
  if (!groups.length && !historyEvents.length) {
    headline = "Quiet";
    headlineTone = "quiet";
  } else if (broken > 0 && merged > 0) {
    headline = `${merged} merged, ${broken} broken`;
    headlineTone = "fail";
  } else if (broken > 0) {
    headline = `${broken} broken`;
    headlineTone = "fail";
  } else if (merged > 0) {
    headline = `${merged} merged`;
    headlineTone = "done";
  } else if (changed > 0) {
    const word = freshTickets.size ? (changed === 1 ? "ticket" : "tickets") : changed === 1 ? "notice" : "notices";
    headline = `${changed} ${word} changed`;
    headlineTone = askedCount > 0 ? "need" : "move";
  } else if (since.at !== null) {
    headline = "Nothing new";
    headlineTone = "done";
  } else {
    headline = "Quiet";
    headlineTone = "quiet";
  }

  return {
    windowStart,
    windowEnd,
    visitX,
    dots,
    verdict: {
      headline,
      headlineTone,
      broken,
      needs: askedCount,
      merged,
      started,
      changed,
      lastLifeAt,
      lastLifeTone,
      silentMs,
    },
    rows,
    topSilence,
  };
}
