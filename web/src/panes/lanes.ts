import type { HistoryEvent } from "../api/generated/HistoryEvent";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { cardThread } from "../api/board";
import type { FeedEntry, FeedGroup } from "./activity";
import { feedKey, movedNote } from "./activity";
import { askTone, askWord } from "./AskLink";
import { feedTime, type Moves, type Since } from "./digest";
import { evidenceOf, leadTicket, ticketName, type Links, type Movement } from "./movement";
import { agoText } from "./needs";
import { HOUR_MS, mergeNote, ticketForFeed, type StoryRowMeta } from "./story";
import { titleOf, type Ticket } from "./tickets";
import type { Titles } from "./titles";

export type LaneKind = "fail" | "done" | "need" | "start";

export interface LaneItem {
  id: string;
  at: number;
  ticket: string | null;
  row: string | null;
  title: string;
  ref: string;
  href: string | null;
  said: string;
  card: PlacedCard | null;
}

export interface HourLane {
  kind: LaneKind;
  label: string;
  items: LaneItem[];
  atLeast: boolean;
}

interface LaneSources {
  groups: readonly FeedGroup[];
  rows: ReadonlyMap<string, StoryRowMeta>;
  feed: readonly FeedEntry[];
  tickets: readonly Ticket[];
  failing: readonly Ticket[];
  due: readonly PlacedCard[];
  movement: Movement | null;
  moves: Moves | null;
  links: Links;
  titles: Titles;
  since: Since;
  now: number;
}

const when = (iso: string | null | undefined): number | null => {
  const t = Date.parse(iso ?? "");
  return Number.isFinite(t) ? t : null;
};

const tail = (ref: string) => ref.toLowerCase().split("/").pop() ?? "";

function samePr(a: string, b: string): boolean {
  return a.includes("/") && b.includes("/") ? a.toLowerCase() === b.toLowerCase() : tail(a) === tail(b);
}

export function lanesOf({ groups, rows, feed, tickets, failing, due, movement, moves, links, titles, since, now }: LaneSources): HourLane[] {
  const byThread = new Map(tickets.flatMap((t) => (t.thread ? [[t.thread, t] as const] : [])));
  const rowOf = new Map<string, string>();
  for (const g of groups) {
    const thread = rows.get(g.key)?.ticket;
    if (thread && !rowOf.has(thread)) rowOf.set(thread, g.key);
  }
  const ago = (at: number) => agoText(new Date(at).toISOString(), now);
  const item = (id: string, at: number, thread: string | null, over: Partial<LaneItem>): LaneItem => {
    const t = thread ? byThread.get(thread) : undefined;
    return {
      id,
      at,
      ticket: thread,
      row: thread ? (rowOf.get(thread) ?? null) : null,
      title: t ? titleOf(t) || t.label : "",
      ref: t?.label ?? "",
      href: null,
      said: ago(at),
      card: null,
      ...over,
    };
  };
  const ofCard = (c: PlacedCard): LaneItem => {
    const thread = cardThread(c) ?? null;
    const known = thread ? titles({ thread }) : "";
    return item(`card:${c.id}`, when(c.at) ?? now, thread, { ...(known ? { title: known } : byThread.has(thread ?? "") ? null : { title: c.label ?? askWord(c), ref: "" }), said: `${askWord(c)}, ${ago(when(c.at) ?? now)}`, card: c });
  };

  const broken = due.filter((c) => askTone(c) === "fail").map(ofCard);
  const brokenAt = new Set(broken.map((i) => i.ticket));
  for (const g of groups) {
    const meta = rows.get(g.key);
    if (meta?.tone !== "fail" || (meta.ticket && brokenAt.has(meta.ticket))) continue;
    if (meta.ticket) brokenAt.add(meta.ticket);
    const f = g.rows[0]!;
    const at = feedTime(f) || now;
    broken.push(item(`row:${g.key}`, at, meta.ticket, { row: g.key, title: meta.title || meta.ref, ref: meta.title ? meta.ref : "", said: `${meta.word}, ${ago(at)}` }));
  }
  for (const t of failing) {
    if (!t.thread || brokenAt.has(t.thread)) continue;
    brokenAt.add(t.thread);
    const at = when(t.lastProgressAt ?? t.upAt);
    broken.push(item(`ticket:${t.thread}`, at ?? now - HOUR_MS - 1, t.thread, at === null ? { said: "" } : {}));
  }

  const known = movement && movement.state !== "unknown" ? movement : null;
  const from = known && since.at !== null && since.from >= known.from ? since.from : now - HOUR_MS;
  const past = (kind: HistoryEvent["kind"]) => {
    const all = moves ? (kind === "merge" ? moves.merges : moves.starts) : (known?.events ?? []).filter((e) => e.kind === kind && (when(e.observedAt) ?? 0) > from);
    return all.flatMap((e) => {
      const at = when(e.observedAt);
      if (at === null) return [];
      const lead = leadTicket(e);
      const thread = lead?.thread ?? null;
      const to = evidenceOf(e, links);
      const name = ticketName(lead);
      const title = e.pr?.title || titles({ thread, ref: lead?.issue ?? lead?.label });
      return [item(`${kind}:${e.id}`, at, thread, { title: title || name, ref: to ? tail(to.text) : title ? name : "", href: to?.href ?? null })];
    });
  };
  const merged = past("merge");
  const seen = (known?.events ?? []).flatMap((e) => (e.kind === "merge" && e.pr ? [e.pr.reference] : []));
  for (const f of [...feed].sort((a, b) => feedTime(a) - feedTime(b))) {
    const note = mergeNote(f);
    const at = feedTime(f);
    if (!note || at <= from || at > now || seen.some((r) => samePr(r, note.pr))) continue;
    seen.push(note.pr);
    const t = ticketForFeed(f, tickets, movedNote(f)?.item);
    const thread = f.ticket ?? t?.thread ?? null;
    const url = t?.pr && samePr(note.pr, `${t.pr.repository ?? t.repo ?? ""}#${t.pr.number}`) ? (t.pr.url ?? null) : null;
    const title = titles({ thread, repo: f.repo, ref: f.ticketLabel ?? f.label });
    merged.push(item(`note:${feedKey(f)}`, at, thread, { title: title || (f.ticketLabel ?? f.label ?? tail(note.pr)), ref: tail(note.pr), href: url, said: `reported ${ago(at)}` }));
  }

  const newest = (list: LaneItem[]) => list.sort((a, b) => b.at - a.at);
  const whole = !!moves && !moves.span;
  return [
    { kind: "fail", label: "Broken", items: newest(broken), atLeast: false },
    { kind: "done", label: "Merged", items: newest(merged), atLeast: !whole },
    { kind: "need", label: "Waiting", items: newest(due.filter((c) => askTone(c) !== "fail").map(ofCard)), atLeast: false },
    { kind: "start", label: "Started", items: newest(past("start")), atLeast: !whole },
  ];
}
