import { feedGroups, feedKey, type FeedEntry, type FeedGroup } from "./activity";

const HOUR = 3_600_000;
const BRANCH_LAUNCH = /^Launched .+? on branch\b/;
const POOL_LAUNCH = /^.+? launched on \S+(?: \(|$)/;
const PUSH = /(\S+ branch \S+) at /;
const PUSHED = /^(?:GitHub push confirmed|The branch already pointed)\b/;
const UNSENT = /^GitHub push (?:in progress|stopped before sending)\b/;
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
  const launches = rows.filter((f) => [BRANCH_LAUNCH, POOL_LAUNCH].some((r) => r.test(f.head ?? ""))).length;
  const count = (n: number, one: string, many: string) => (n ? [`${n} ${n === 1 ? one : many}`] : []);
  return [...count(pushes, "push", "pushes"), ...count(launches, "launch", "launches")].join(", ");
}

export const pushOf = (f: FeedEntry): string | null => (f.label === "board" && !f.ticket ? (PUSH.exec(f.head ?? "")?.[1] ?? null) : null);

export const pushUnsent = (f: FeedEntry): boolean => !!pushOf(f) && UNSENT.test(f.head ?? "");

export const pushLanded = (f: FeedEntry): boolean => !!pushOf(f) && PUSHED.test(f.head ?? "");
