import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { cardThread } from "../api/board";
import type { FeedEntry, FeedGroup } from "./activity";
import { activityLabel, eventLine, eventVerb, feedHead, feedKey, movedNote } from "./activity";
import { askTone } from "./AskLink";
import { feedTime, isFresh, pushLanded, pushOf, pushUnsent, type Since } from "./digest";
import { lanesOf, type HourLane } from "./lanes";
import type { MarkState } from "./Mark";
import type { Links, Movement } from "./movement";
import { age } from "./needs";
import { loosePrs, prTrouble } from "./prs";
import { refIndex, ticketRef } from "./refs";
import { hasFailed, prsOf, type Ticket } from "./tickets";
import { titlesOf } from "./titles";

export const HOUR_MS = 3_600_000;
export const QUIET_GAP_MS = 15 * 60_000;

export type StoryTone = "fail" | "need" | "done" | "pause" | "move";

export interface StoryStep {
  key: string;
  at: number;
  iso: string | null;
  label: string;
  tone: StoryTone;
  source: "feed" | "history";
  tells?: string;
}

export interface GapNote {
  ms: number;
  label: string;
  tier: "short" | "medium" | "long";
}

export interface StoryRowMeta {
  groupKey: string;
  ticket: string | null;
  title: string;
  ref: string;
  tone: StoryTone;
  mark: MarkState | null;
  word: string;
  steps: StoryStep[];
  gapBefore: GapNote | null;
  fresh: boolean;
  liveNote: string | null;
}

export interface ActivityStoryModel {
  windowStart: number;
  windowEnd: number;
  visitAt: number | null;
  lanes: HourLane[];
  headline: string;
  headlineTone: StoryTone | "quiet";
  changed: number;
  sound: boolean;
  lastLifeAt: number | null;
  lastLifeTone: StoryTone | "quiet";
  silentMs: number;
  rows: Map<string, StoryRowMeta>;
  topSilence: GapNote | null;
}

const FAIL_RE = /\b(failed|refused|rejected|crashed|unconfirmed|denied|timed out|oom)\b/i;
const MERGE_RE = /^Merged (?:\[\[pr:([^\]\s]+[#!]\d+)\]\]|([\w./-]*[#!]\d+)\b)/i;
const LAUNCH_RE = /\b(launched|started|queued)\b/i;
const STARTS_RE = /^(launched|started)\b/i;
const REVIEW_RE = /\b(review|checks passed|checks green|fixes committed)\b/i;
const WAIT_RE = /\b(waiting for|queued|device checks|resume check)\b/i;

export function markToTone(mk: MarkState | null | undefined): StoryTone {
  if (!mk) return "move";
  if (mk === "fail" || mk === "alert" || mk === "pr-closed") return "fail";
  if (mk === "need") return "need";
  if (mk === "done" || mk === "pr-merged" || mk === "pr-green") return "done";
  if (mk === "pause") return "pause";
  return "move";
}

export function entryTone(f: FeedEntry): StoryTone {
  const head = (f.head ?? "").trim();
  if (MERGE_RE.test(head)) return "done";
  return FAIL_RE.test(head) ? "fail" : "move";
}

export function redNotes(feed: readonly FeedEntry[], tickets: readonly Ticket[]): FeedEntry[] {
  const newer = new Set<string>();
  return [...feed]
    .sort((a, b) => feedTime(b) - feedTime(a))
    .filter((f) => {
      if (pushUnsent(f)) return false;
      const alone = !f.ticket && f.label === "board" && !movedNote(f);
      const about = f.ticket ?? ticketForFeed(f, tickets)?.thread ?? (alone ? (pushOf(f) ?? feedKey(f)) : `${f.repo ?? ""} ${f.ticketLabel ?? f.label ?? ""}`);
      if (newer.has(about)) return false;
      newer.add(about);
      return entryTone(f) === "fail" && !pushLanded(f);
    });
}

export interface MergeNote {
  pr: string;
  commit: string | null;
  method: string | null;
}

export function mergeNote(f: Pick<FeedEntry, "head" | "repo">): MergeNote | null {
  const text = (f.head ?? "").trim();
  const hit = MERGE_RE.exec(text);
  const ref = hit?.[1] ?? hit?.[2];
  if (!ref) return null;
  const home = f.repo ?? "";
  const cut = ref.search(/[#!]/);
  const own = ref.slice(0, cut).toLowerCase();
  const local = !own || (!own.includes("/") && home.toLowerCase().endsWith(`/${own}`));
  const commit = /\bat (?:\[\[commit:)?([0-9a-f]{7,40})\b/i.exec(text)?.[1]?.slice(0, 7) ?? null;
  const how = /(?:\(|\bby )(rebase|squash|merge)\b/i.exec(text)?.[1]?.toLowerCase() ?? null;
  return { pr: home && local ? `${home}${ref.slice(cut)}` : ref, commit, method: how };
}

export function ticketForFeed(f: FeedEntry, tickets: readonly Ticket[]): Ticket | undefined {
  if (f.ticket) return tickets.find((x) => x.thread === f.ticket);
  const moved = movedNote(f)?.item;
  for (const said of moved ? [moved] : [f.ticketLabel, f.label]) {
    if (!said || said === "board") continue;
    for (const c of moved ? [said] : new Set([said, said.split(/\s+/)[0]])) {
      const hits = tickets.filter((x) => x.label === c && (!f.repo || !x.repo || x.repo === f.repo));
      if (hits.length === 1) return hits[0];
    }
  }
  return undefined;
}

export function stepStage(f: FeedEntry, sub: string): string {
  const move = movedNote(f);
  if (move) return "Moved";
  const head = feedHead(f.head, sub);
  const ev = eventLine(head);
  const verb = eventVerb(ev);
  if (verb) return verb;
  const merged = MERGE_RE.exec(head);
  if (merged) return `Merged ${/[#!]\d+$/.exec(merged[1] ?? merged[2] ?? "")?.[0] ?? ""}`.trim();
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

export function transitionText(steps: readonly StoryStep[]): string {
  const [first, last] = [steps[0], steps.at(-1)];
  if (!first || !last) return "";
  const span = first.iso ? age(first.iso, last.at) : "";
  const took = span === "now" ? "<1m" : span;
  if (first.label === last.label) {
    return took ? `${last.label} ${steps.every((s) => s.label === last.label) ? "for" : "again after"} ${took}` : last.label;
  }
  return took ? `${first.label} → ${last.label} in ${took}` : `${first.label} → ${last.label}`;
}

export function formatGap(ms: number): GapNote | null {
  if (ms < QUIET_GAP_MS) return null;
  const mins = Math.round(ms / 60_000);
  const hrs = Math.floor(mins / 60);
  const rem = mins % 60;
  const span = hrs ? (rem ? `${hrs}h ${rem}m` : `${hrs}h`) : `${mins}m`;
  const tier: GapNote["tier"] = mins >= 60 ? "long" : mins >= 30 ? "medium" : "short";
  return { ms, label: `${span} quiet`, tier };
}

function dedupeNearby(steps: StoryStep[]): StoryStep[] {
  const sorted = [...steps].sort((a, b) => a.at - b.at);
  const out: StoryStep[] = [];
  for (const s of sorted) {
    const prev = out[out.length - 1];
    if (prev && prev.tone === s.tone && prev.source !== s.source && Math.abs(prev.at - s.at) < 120_000) {
      const [noted, seen] = s.source === "feed" ? [s, prev] : [prev, s];
      out[out.length - 1] = seen.label === "Started" && STARTS_RE.test(noted.label) ? { ...noted, tells: seen.key } : noted;
      continue;
    }
    out.push(s);
  }
  return out;
}

function liveWord(mk: MarkState | null, word: string, t: Ticket | undefined): string | null {
  if (!t || [t, ...(t.workers ?? []).filter((w) => !w.done)].some((x) => x.statusStale)) return null;
  if (mk === "run") return "Running now";
  if (mk === "done") return "Done now";
  if (mk === "pause") return word === "paused" ? "Paused now" : "Silent now";
  if (mk === "need") return "Waiting on you";
  if (mk === "wait" && word === "snoozed") return "Snoozed";
  if (t.status === "idle") return "Idle now";
  return null;
}

export function buildActivityStory(opts: {
  board: BoardState | null;
  flow?: FlowView | null;
  groups: readonly FeedGroup[];
  allFeed: readonly FeedEntry[];
  tickets: readonly Ticket[];
  failing?: readonly Ticket[];
  requests: ReadonlyMap<string, PlacedCard | undefined>;
  due?: readonly PlacedCard[];
  asleep: ReadonlySet<string>;
  movement: Movement | null;
  links: Links;
  since: Since;
  now: number;
}): ActivityStoryModel {
  const { board, flow, groups, allFeed, tickets, failing = [], requests, due = [], asleep, movement, links, since, now } = opts;
  const ix = board ? refIndex(board) : null;
  const titles = titlesOf(board, flow, tickets);
  const windowStart = now - HOUR_MS;
  const visitAt = since.at !== null && since.at >= windowStart && since.at <= now ? since.at : null;

  const events = movement && movement.state !== "unknown" ? movement.events : [];
  const eventsOf = new Map<string, HistoryEvent[]>();
  for (const e of events) for (const tk of e.tickets) if (tk.thread) eventsOf.set(tk.thread, [...(eventsOf.get(tk.thread) ?? []), e]);
  const times = [...allFeed.map(feedTime), ...events.map((e) => Date.parse(e.observedAt))].filter((t) => t > 0);

  const rows = new Map<string, StoryRowMeta>();
  const freshTickets = new Set<string>();
  const freshLoose = new Set<string>();

  groups.forEach((g, i) => {
    const latest = g.rows[0]!;
    const move = movedNote(latest);
    const t = ticketForFeed(latest, tickets);
    const thread = g.ticket ?? t?.thread ?? null;
    const mark = ix && t ? ticketRef(ix, t) : null;
    const req = thread ? requests.get(thread) : undefined;
    const asked = !!thread && requests.has(thread);
    const down = !!t && hasFailed(t);
    const failed = !asked && !mark?.settled && down;
    const asksOnly = asked && !down && mark?.mk === "fail" && !due.some((c) => cardThread(c) === thread && askTone(c) === "fail");
    const snoozed = !failed && !asked && !!thread && asleep.has(thread) && (mark?.mk === "need" || mark?.mk === "fail");
    const mk = failed ? "fail" : asksOnly ? "need" : snoozed ? "wait" : (mark?.mk ?? null);
    const tone = req && askTone(req) === "fail" ? "fail" : mark ? markToTone(mk) : entryTone(latest);
    const fresh = isFresh(g, since);
    if (fresh && thread) freshTickets.add(thread);
    else for (const f of g.rows) if (feedTime(f) > since.from) freshLoose.add(feedKey(f));

    const steps: StoryStep[] = g.rows.map((r, idx) => ({
      key: feedKey(r),
      at: feedTime(r),
      iso: r.iso ?? null,
      label: stepStage(r, ""),
      tone: idx === 0 ? tone : entryTone(r),
      source: "feed",
    }));
    for (const e of thread ? (eventsOf.get(thread) ?? []) : []) {
      const at = Date.parse(e.observedAt);
      if (!Number.isFinite(at)) continue;
      const merge = e.kind === "merge";
      const pr = e.pr?.reference ? /[#!]\d+$/.exec(e.pr.reference)?.[0] : null;
      steps.push({ key: `hist:${e.id}`, at, iso: e.observedAt, label: merge ? (pr ? `Merged ${pr}` : "Merged") : "Started", tone: merge ? "done" : "move", source: "history" });
    }

    const prevAt = i ? feedTime(groups[i - 1]!.rows[0]) : 0;
    const at = feedTime(latest);
    const alone = prevAt > 0 && at > 0 && !times.some((ts) => ts > at + 30_000 && ts < prevAt - 30_000);
    const wordOf = { fail: "failed", done: "merged", need: "needs you", pause: "silent", move: "activity" } as const;
    const word = failed ? (t?.status === "stuck" ? "stuck" : "failed") : asksOnly ? wordOf.need : snoozed ? "snoozed" : mark ? mark.word : wordOf[tone];
    const ref = move?.item ?? t?.label ?? latest.ticketLabel ?? latest.label ?? "";

    rows.set(g.key, {
      groupKey: g.key,
      ticket: thread,
      title: (move && !t && !/^[\w./-]*[#!]\d+$/.test(ref) ? "" : titles({ thread, repo: latest.repo, ref })) || (latest.ticketTitle?.trim() ?? ""),
      ref,
      tone,
      mark: mark ? mk : tone === "move" ? null : tone,
      word,
      steps: dedupeNearby(steps),
      gapBefore: alone ? formatGap(prevAt - at) : null,
      fresh,
      liveNote: tone !== "fail" && FAIL_RE.test(latest.head ?? "") ? liveWord(mk, word, t) : null,
    });
  });

  const red = redNotes(allFeed, tickets);
  const lanes = lanesOf({ groups, rows, feed: allFeed, red, tickets, failing, due, movement, links, titles, since, now });
  const edge = since.at ?? windowStart;
  const past = lanes.flatMap((l) => (l.kind === "done" || l.kind === "start" ? l.items : l.items.filter((it) => (it.from ?? it.at) > edge)));
  for (const it of past) if (it.ticket) freshTickets.add(it.ticket);
    else freshLoose.add(it.note ?? it.id);
  const changed = freshTickets.size || freshLoose.size;
  const settled = ix?.settled ?? new Set<Ticket>();
  const unsettled = tickets.filter((t) => !settled.has(t));
  const unsure =
    [...unsettled.flatMap(prsOf), ...loosePrs(board?.loosePrs)].some(prTrouble) ||
    unsettled.some((t) => [t, ...(t.workers ?? [])].some((x) => !t.done && !x.done && x.statusStale) || entryTone({ head: t.latest?.head } as FeedEntry) === "fail");

  const newestFeed = feedTime(groups[0]?.rows[0]);
  const newestEvent = events.reduce((m, e) => Math.max(m, Date.parse(e.observedAt) || 0), 0);
  const lastLifeAt = newestFeed >= windowStart && newestFeed ? newestFeed : Math.max(newestFeed, newestEvent) || null;
  const silentMs = lastLifeAt ? Math.max(0, now - lastLifeAt) : 0;
  const topTone = groups[0] ? (rows.get(groups[0].key)?.tone ?? "move") : "move";

  const [headline, headlineTone]: [string, StoryTone | "quiet"] =
    changed > 0
      ? [freshTickets.size ? `${changed} ${changed === 1 ? "ticket" : "tickets"} changed` : `${changed} ${changed === 1 ? "update" : "updates"}`, "move"]
      : since.at !== null && (groups.length || events.length)
        ? ["Nothing new", "done"]
        : ["Quiet", "quiet"];

  return {
    windowStart,
    windowEnd: now,
    visitAt,
    lanes,
    headline,
    headlineTone,
    changed,
    sound: !lanes[0]!.items.length && !unsure && !red.length,
    lastLifeAt,
    lastLifeTone: !lastLifeAt ? "quiet" : silentMs >= HOUR_MS ? "pause" : newestFeed === lastLifeAt ? topTone : "move",
    silentMs,
    rows,
    topSilence: lastLifeAt ? formatGap(silentMs) : null,
  };
}
