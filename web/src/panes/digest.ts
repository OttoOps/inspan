import type { HistoryEvent } from "../api/generated/HistoryEvent";
import { feedGroups, feedKey, type FeedEntry, type FeedGroup } from "./activity";
import { listsAll, type Movement } from "./movement";

const HOUR = 3_600_000;
const BRANCH_LAUNCH = /^Launched (\S+) on branch\b/;
const POOL_LAUNCH = /^(.+?) launched on \S+(?: \(|$)/;
const ROUTINE = [/^GitHub push (?:in progress|confirmed)\b/, BRANCH_LAUNCH, POOL_LAUNCH];

export const isRoutine = (f: FeedEntry): boolean => f.label === "board" && !f.ticket && ROUTINE.some((r) => r.test(f.head ?? ""));

export function digest(feed: readonly FeedEntry[], base: ReadonlySet<string>): FeedGroup[] {
  const out: FeedGroup[] = [];
  const anchor = new Map<string, FeedGroup>();
  for (const g of feedGroups(feed)) {
    const last = out[out.length - 1];
    const known = g.rows.some((r) => base.has(feedKey(r)));
    const into = !g.ticket ? undefined : last?.ticket === g.ticket ? last : known ? anchor.get(g.ticket) : undefined;
    if (into) into.rows.push(...g.rows);
    else out.push(g);
    if (known && g.ticket && !anchor.has(g.ticket)) anchor.set(g.ticket, into ?? g);
  }
  return out;
}

export const feedTime = (f: FeedEntry | undefined): number => Date.parse(f?.iso ?? "") || 0;

export interface Since {
  from: number;
  at: number | null;
}

export const sinceOf = (look: { at: number; through: number } | null, now: number): Since => (look ? { from: look.through, at: look.at } : { from: now - HOUR, at: null });

export const isFresh = (g: FeedGroup, since: Since): boolean => feedTime(g.rows[0]) > since.from;

export function routineText(rows: readonly FeedEntry[]): string {
  const pushes = new Set(rows.flatMap((f) => /^GitHub push \w+(?: \w+)?\. (.+)$/.exec(f.head ?? "")?.[1] ?? [])).size;
  const named = (r: RegExp) => rows.flatMap((f) => r.exec(f.head ?? "")?.[1] ?? []);
  const branches = named(BRANCH_LAUNCH);
  const launches = branches.length + named(POOL_LAUNCH).filter((what) => !branches.includes(what)).length;
  const count = (n: number, one: string, many: string) => (n ? [`${n} ${n === 1 ? one : many}`] : []);
  return [...count(pushes, "push", "pushes"), ...count(launches, "launch", "launches")].join(", ");
}

export interface Moves {
  merges: HistoryEvent[];
  starts: HistoryEvent[];
  span: string;
}

export function movedSince(m: Movement | null, since: Since): Moves | null {
  if (!m || m.state === "unknown" || !listsAll(m) || !m.asOf) return null;
  const whole = since.at !== null && since.from >= m.from;
  const events = whole ? m.events.filter((e) => Date.parse(e.observedAt) > since.from) : m.events;
  const mins = Math.round((m.asOf - m.from) / 60_000);
  return {
    merges: events.filter((e) => e.kind === "merge"),
    starts: events.filter((e) => e.kind === "start"),
    span: whole || (since.at === null && mins === 60) ? "" : mins === 60 ? " in the last hour" : ` in the last ${mins}m`,
  };
}
