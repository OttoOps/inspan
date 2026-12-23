import type { HistoryEvent } from "../api/generated/HistoryEvent";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { cardKey, cardThread } from "../api/board";
import type { FeedEntry, FeedGroup } from "./activity";
import { feedKey } from "./activity";
import { askTone, askWord } from "./AskLink";
import { feedTime, type Since } from "./digest";
import { evidenceOf, leadTicket, listsAll, ticketName, type Links, type Movement } from "./movement";
import { agoText, plain } from "./needs";
import { prAtRef, prAtUrl, samePr, type PrAt } from "./samePr";
import { HOUR_MS, mergeNote, stepStage, ticketForFeed, type StoryRowMeta } from "./story";
import { prsOf, titleOf, type Ticket } from "./tickets";
import type { Titles } from "./titles";

export type LaneKind = "fail" | "done" | "need" | "start";

export interface LaneItem {
  id: string;
  at: number;
  from: number | null;
  began: string;
  ticket: string | null;
  row: string | null;
  note: string | null;
  told: readonly string[];
  title: string;
  ref: string;
  href: string | null;
  said: string;
  card: PlacedCard | null;
  pr: PrAt | null;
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
  red: readonly FeedEntry[];
  tickets: readonly Ticket[];
  failing: readonly Ticket[];
  due: readonly PlacedCard[];
  movement: Movement | null;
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

const TICK_MS = 60_000;

export interface Merge {
  at: number;
  pr: PrAt | null;
  e: HistoryEvent | null;
  notes: FeedEntry[];
  said: string;
  href: string | null;
}

interface MergeSources {
  events: readonly HistoryEvent[];
  feed: readonly FeedEntry[];
  tickets: readonly Ticket[];
  from: number;
  now: number;
}

export function mergesSince({ events, feed, tickets, from, now }: MergeSources): Merge[] {
  const all = events.flatMap((e): Merge[] => {
    if (e.kind !== "merge") return [];
    const pr = e.pr ? (prAtUrl(e.pr.url) ?? prAtRef(e.pr.reference)) : null;
    return [{ at: when(e.observedAt) ?? 0, pr, e, notes: [], said: "", href: null }];
  });
  const noted = feed.flatMap((f): (Merge & { pr: PrAt })[] => {
    const t = ticketForFeed(f, tickets);
    const note = mergeNote(f.repo ? f : { ...f, repo: t?.repo });
    if (!note || !feedTime(f)) return [];
    const said = prAtRef(note.pr);
    const own = new Set((t ? prsOf(t) : []).flatMap(({ url }) => {
      const known = prAtUrl(url);
      return url && known && samePr(known, said) ? [url] : [];
    }));
    const href = own.size === 1 ? [...own][0]! : null;
    return [{ at: Math.min(now, feedTime(f)), pr: prAtUrl(href) ?? said, e: null, notes: [f], said: note.pr, href }];
  });
  const named = (m: { pr: PrAt }) => m.pr.repo.includes("/");
  for (const m of noted.sort((a, b) => Number(named(b)) - Number(named(a)) || a.at - b.at)) {
    const told = all.filter((x) => x.pr && samePr(x.pr, m.pr));
    if (!told.length) all.push(m);
    if (told.length !== 1) continue;
    const known = told[0]!;
    known.notes.push(...m.notes);
    if (!known.e) known.at = Math.min(known.at, m.at);
  }
  return all.filter((m) => m.at > from);
}

const brokenId = (t: Ticket) => `ticket:${t.thread ?? t.launchId ?? t.label}`;

export const sameItem = (a: LaneItem, b: LaneItem): boolean => (a.pr && b.pr ? samePr(a.pr, b.pr) : a.id === b.id);

export function lanesOf({ groups, rows, feed, red, tickets, failing, due, movement, links, titles, since, now }: LaneSources): HourLane[] {
  const byThread = new Map(tickets.flatMap((t) => (t.thread ? [[t.thread, t] as const] : [])));
  const rowOf = new Map<string, string>();
  for (const g of groups) {
    const thread = rows.get(g.key)?.ticket;
    if (thread && !rowOf.has(thread)) rowOf.set(thread, g.key);
  }
  const rowWith = new Map(groups.flatMap((g) => g.rows.map((f) => [feedKey(f), g.key] as const)));
  const timeOf = (f: FeedEntry | undefined) => Math.min(now, feedTime(f)) || now;
  const ago = (at: number) => agoText(new Date(at).toISOString(), now);
  const item = (id: string, at: number, thread: string | null, over: Partial<LaneItem>): LaneItem => {
    const t = thread ? byThread.get(thread) : undefined;
    return {
      id,
      at,
      from: null,
      began: "",
      ticket: thread,
      row: thread ? (rowOf.get(thread) ?? null) : null,
      note: null,
      told: [],
      title: t ? titleOf(t) || t.label : "",
      ref: t?.label ?? "",
      href: null,
      said: ago(at),
      card: null,
      pr: null,
      ...over,
    };
  };
  const ofCard = (c: PlacedCard): LaneItem => {
    const thread = cardThread(c) ?? null;
    const known = thread ? titles({ thread }) : "";
    const at = when(c.at) ?? now;
    return item(`card:${cardKey(c)}`, at, thread, { ...(known ? { title: known } : byThread.has(thread ?? "") ? null : { title: c.label ?? askWord(c), ref: "" }), from: at, began: askWord(c), said: `${askWord(c)}, ${ago(at)}`, card: c });
  };

  const lastFailed = new Map(
    [...groups].reverse().flatMap((g) => {
      const meta = rows.get(g.key);
      const at = feedTime(g.rows[0]);
      return meta?.ticket && meta.tone === "fail" && at ? [[meta.ticket, at] as const] : [];
    }),
  );
  const broken = due
    .filter((c) => askTone(c) === "fail")
    .map(ofCard)
    .map((it) => {
      const last = lastFailed.get(it.ticket ?? "") ?? 0;
      return last > it.at ? { ...it, at: last, said: `${it.said}, last update ${ago(last)}` } : it;
    });
  const brokenAt = new Set(broken.map((i) => i.ticket));
  for (const g of groups) {
    const meta = rows.get(g.key);
    const t = ticketForFeed(g.rows[0]!, tickets);
    if (meta?.tone !== "fail" || (meta.ticket && brokenAt.has(meta.ticket)) || !t) continue;
    if (meta.ticket) brokenAt.add(meta.ticket);
    const at = timeOf(g.rows[0]);
    broken.push(item(brokenId(t), at, meta.ticket, { row: g.key, note: feedKey(g.rows[0]!), title: meta.title || meta.ref, ref: meta.title ? meta.ref : "", said: `${meta.word}, last update ${ago(at)}` }));
  }
  for (const t of failing) {
    if (t.thread && brokenAt.has(t.thread)) continue;
    if (t.thread) brokenAt.add(t.thread);
    const at = when(t.lastProgressAt ?? t.upAt);
    const word = t.status === "stuck" ? "stuck" : "failed";
    broken.push(item(brokenId(t), at ?? now, t.thread ?? null, { title: titleOf(t) || t.label, ref: titleOf(t) ? t.label : "", said: at === null ? word : `${word}, last update ${ago(at)}` }));
  }

  for (const f of red) {
    if (ticketForFeed(f, tickets) || (f.ticket && brokenAt.has(f.ticket))) continue;
    const key = feedKey(f);
    const at = timeOf(f);
    const name = f.ticketLabel ?? f.label ?? "";
    const known = titles({ thread: f.ticket, repo: f.repo, ref: name });
    const board = name === "board";
    const title = board ? (plain(f.head ?? "").split(". ")[0] ?? "") : known || name;
    broken.push(item(f.ticket ? `ticket:${f.ticket}` : `red:${key}`, at, f.ticket ?? null, { row: rowWith.get(key) ?? null, note: key, title, ref: !board && known ? name : "", said: board ? ago(at) : `${stepStage(f, "").toLowerCase()} ${ago(at)}` }));
  }

  const known = movement && movement.state !== "unknown" ? movement : null;
  const from = since.at ?? now - HOUR_MS;
  const pastItem = (e: HistoryEvent, at: number): LaneItem => {
    const lead = leadTicket(e);
    const thread = lead?.thread ?? null;
    const to = evidenceOf(e, links);
    const name = ticketName(lead);
    const title = e.pr?.title || titles({ thread, ref: lead?.issue ?? lead?.label });
    return item(`${e.kind}:${e.id}`, at, thread, { told: [`hist:${e.id}`], title: title || name, ref: to ? tail(to.text) : title ? name : "", href: to?.href ?? null });
  };
  const started = (known?.events ?? []).flatMap((e) => {
    const at = when(e.observedAt);
    return e.kind === "start" && at !== null && at > from ? [pastItem(e, at)] : [];
  });
  const merged = mergesSince({ events: known?.events ?? [], feed, tickets, from, now }).map(({ at, pr, e, notes, said, href }): LaneItem => {
    const f = notes[0];
    const note = f ? feedKey(f) : null;
    const keys = notes.map(feedKey);
    const row = keys.map((k) => rowWith.get(k)).find(Boolean) ?? null;
    if (e) {
      const it = pastItem(e, at);
      return { ...it, pr, note, told: [...it.told, ...keys], row: it.row ?? row };
    }
    const t = f && ticketForFeed(f, tickets);
    const thread = f?.ticket ?? t?.thread ?? null;
    const name = f?.ticketLabel ?? f?.label ?? "";
    const ref = tail(said);
    return item(`note:${note}`, at, thread, { row, note, told: keys, title: titles({ thread, repo: f?.repo, ref: name }) || name || ref, ref, href, said: `reported ${ago(at)}`, pr });
  });

  const newest = (list: LaneItem[]) => list.sort((a, b) => b.at - a.at);
  const whole = !!known && listsAll(known) && known.from <= from + (since.at === null ? TICK_MS : 0);
  return [
    { kind: "fail", label: "Broken", items: newest(broken), atLeast: false },
    { kind: "done", label: "Merged", items: newest(merged), atLeast: !whole },
    { kind: "need", label: "Waiting", items: newest(due.filter((c) => askTone(c) !== "fail").map(ofCard)), atLeast: false },
    { kind: "start", label: "Started", items: newest(started), atLeast: !whole },
  ];
}
