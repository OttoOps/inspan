import type { HistoryEvent } from "../api/generated/HistoryEvent";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { cardKey, cardThread } from "../api/board";
import type { FeedEntry, FeedGroup } from "./activity";
import { feedKey } from "./activity";
import { askTone, askWord } from "./AskLink";
import { feedTime, type Since } from "./digest";
import { evidenceOf, leadTicket, listsAll, ticketName, type Links, type Movement } from "./movement";
import { agoText, plain } from "./needs";
import { HOUR_MS, mergeNote, stepStage, ticketForFeed, type StoryRowMeta } from "./story";
import { titleOf, type Ticket } from "./tickets";
import type { Titles } from "./titles";

export type LaneKind = "fail" | "done" | "need" | "start";

export interface LaneItem {
  id: string;
  at: number;
  from: number | null;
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

const prKey = (ref: string) => {
  const cut = ref.search(/[#!]\d+$/);
  return `${ref.slice(0, Math.max(0, cut)).toLowerCase().split("/").slice(-2).join("/")}#${ref.slice(cut + 1)}`;
};

export function samePr(a: string, b: string): boolean {
  const [x, y] = [a, b].map((ref) => {
    const cut = ref.search(/[#!]\d+$/);
    return { repo: ref.slice(0, Math.max(0, cut)).toLowerCase(), n: ref.slice(cut + 1) };
  }) as [{ repo: string; n: string }, { repo: string; n: string }];
  return x.n === y.n && (!x.repo || !y.repo || x.repo === y.repo || x.repo.endsWith(`/${y.repo}`) || y.repo.endsWith(`/${x.repo}`));
}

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
    const at = when(c.at) ?? now;
    return item(`card:${cardKey(c)}`, at, thread, { ...(known ? { title: known } : byThread.has(thread ?? "") ? null : { title: c.label ?? askWord(c), ref: "" }), from: at, said: `${askWord(c)}, ${ago(at)}`, card: c });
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
    if (meta?.tone !== "fail" || (meta.ticket && brokenAt.has(meta.ticket)) || !ticketForFeed(g.rows[0]!, tickets)) continue;
    if (meta.ticket) brokenAt.add(meta.ticket);
    const at = timeOf(g.rows[0]);
    broken.push(item(`row:${g.key}`, at, meta.ticket, { row: g.key, title: meta.title || meta.ref, ref: meta.title ? meta.ref : "", said: `${meta.word}, last update ${ago(at)}` }));
  }
  for (const t of failing) {
    if (t.thread && brokenAt.has(t.thread)) continue;
    if (t.thread) brokenAt.add(t.thread);
    const at = when(t.lastProgressAt ?? t.upAt);
    const word = t.status === "stuck" ? "stuck" : "failed";
    broken.push(item(`ticket:${t.thread ?? t.launchId ?? t.label}`, at ?? now, t.thread ?? null, { title: titleOf(t) || t.label, ref: titleOf(t) ? t.label : "", said: at === null ? word : `${word}, last update ${ago(at)}` }));
  }

  for (const f of red) {
    if (ticketForFeed(f, tickets) || (f.ticket && brokenAt.has(f.ticket))) continue;
    const key = feedKey(f);
    const at = timeOf(f);
    const name = f.ticketLabel ?? f.label ?? "";
    const known = titles({ thread: f.ticket, repo: f.repo, ref: name });
    const board = name === "board";
    const title = board ? (plain(f.head ?? "").split(". ")[0] ?? "") : known || name;
    broken.push(item(`red:${key}`, at, f.ticket ?? null, { row: rowWith.get(key) ?? null, title, ref: !board && known ? name : "", said: board ? ago(at) : `${stepStage(f, "").toLowerCase()} ${ago(at)}` }));
  }

  const known = movement && movement.state !== "unknown" ? movement : null;
  const from = since.at ?? now - HOUR_MS;
  const used = new Set<string>();
  const mergeId = (pr: string, or: string) => {
    const id = `merge:${used.has(prKey(pr)) ? or : prKey(pr)}`;
    used.add(prKey(pr));
    return id;
  };
  const past = (kind: HistoryEvent["kind"]) => {
    const all = (known?.events ?? []).filter((e) => e.kind === kind && (when(e.observedAt) ?? 0) > from);
    return all.flatMap((e) => {
      const at = when(e.observedAt);
      if (at === null) return [];
      const lead = leadTicket(e);
      const thread = lead?.thread ?? null;
      const to = evidenceOf(e, links);
      const name = ticketName(lead);
      const title = e.pr?.title || titles({ thread, ref: lead?.issue ?? lead?.label });
      return [item(kind === "merge" && e.pr ? mergeId(e.pr.reference, e.id) : `${kind}:${e.id}`, at, thread, { title: title || name, ref: to ? tail(to.text) : title ? name : "", href: to?.href ?? null })];
    });
  };
  const merged = past("merge");
  const seen = (known?.events ?? []).flatMap((e) => (e.kind === "merge" && e.pr ? [e.pr.reference] : []));
  for (const f of [...feed].sort((a, b) => feedTime(a) - feedTime(b))) {
    const t = ticketForFeed(f, tickets);
    const note = mergeNote(f.repo ? f : { ...f, repo: t?.repo });
    const at = Math.min(now, feedTime(f));
    if (!note || seen.some((r) => samePr(r, note.pr))) continue;
    seen.push(note.pr);
    if (at <= from) continue;
    const thread = f.ticket ?? t?.thread ?? null;
    const url = t?.pr && samePr(note.pr, `${t.pr.repository ?? t.repo ?? ""}#${t.pr.number}`) ? (t.pr.url ?? null) : null;
    const title = titles({ thread, repo: f.repo, ref: f.ticketLabel ?? f.label });
    merged.push(item(mergeId(note.pr, feedKey(f)), at, thread, { title: title || (f.ticketLabel ?? f.label ?? tail(note.pr)), ref: tail(note.pr), href: url, said: `reported ${ago(at)}` }));
  }

  const newest = (list: LaneItem[]) => list.sort((a, b) => b.at - a.at);
  const whole = !!known && listsAll(known) && known.from <= from + TICK_MS;
  return [
    { kind: "fail", label: "Broken", items: newest(broken), atLeast: false },
    { kind: "done", label: "Merged", items: newest(merged), atLeast: !whole },
    { kind: "need", label: "Waiting", items: newest(due.filter((c) => askTone(c) !== "fail").map(ofCard)), atLeast: false },
    { kind: "start", label: "Started", items: newest(past("start")), atLeast: !whole },
  ];
}
