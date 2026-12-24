import type { BoardState } from "../api/generated/BoardState";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { cutLine, mdLine, mdPlain } from "./markdown";
import { lineSource, tidy } from "./needs";
import { shortLabel } from "./prs";
import { ticketsOf, titleOf, type Ticket, type TreePr } from "./tickets";

export type ActivityKind = "implementation" | "testing" | "review" | "waiting_for_ci" | "addressing_feedback";

export const ACTIVITY_LABELS: Readonly<Record<ActivityKind, string>> = {
  implementation: "Implementation",
  testing: "Testing",
  review: "Review",
  waiting_for_ci: "Waiting for CI",
  addressing_feedback: "Addressing feedback",
};

export function activityLabel(raw: string | null | undefined): string | null {
  if (!raw) return null;
  return ACTIVITY_LABELS[raw as ActivityKind] ?? null;
}

export function activityOf(t: Ticket): { code: ActivityKind; label: string } | null {
  const last = t.latest ?? t.last;
  if (!last || last.kind !== "note") return null;
  const label = activityLabel(last.activity);
  return label ? { code: last.activity as ActivityKind, label } : null;
}

export interface FeedEntry {
  handle?: string | null;
  at?: string | null;
  iso?: string | null;
  label?: string | null;
  kind?: string | null;
  head?: string | null;
  activity?: string | null;
  ticket?: string | null;
  ticketLabel?: string | null;
  ticketTitle?: string | null;
  ticketStatus?: string | null;
  repo?: string | null;
  project?: { id?: string | null; title?: string | null } | null;
}

export interface FeedGroup {
  key: string;
  label: string;
  ticket: string | null;
  rows: FeedEntry[];
}

export interface Ask {
  id: string;
  question: string;
  answer?: string | null;
  answerCut?: boolean;
  status?: string | null;
  link?: string | null;
  at?: string | null;
  answeredAt?: string | null;
  request?: string | null;
  local?: { intent?: string | null; provider?: string | null } | null;
}

export interface SettledTicket extends Ticket {
  settledAt?: string | null;
  settledIso?: string | null;
}

export type SettledItem = { kind: "t"; key: string; t: SettledTicket } | { kind: "a"; key: string; a: Ask };

function objects(list: readonly JsonValue[] | undefined): Record<string, unknown>[] {
  return (list ?? []).filter((v): v is JsonValue & Record<string, unknown> => v !== null && typeof v === "object" && !Array.isArray(v));
}

export function feedOf(board: Pick<BoardState, "feed"> | null): FeedEntry[] {
  return objects(board?.feed) as FeedEntry[];
}

export function asksOf(list: readonly JsonValue[] | undefined): Ask[] {
  return objects(list)
    .filter((a) => typeof a.id === "string")
    .map((a) => ({ ...(a as unknown as Ask), question: typeof a.question === "string" ? a.question : "" }));
}

export const feedKey = (f: FeedEntry): string => f.handle || `${f.iso ?? ""}${f.label ?? ""}${f.head ?? ""}`;

export function feedGroups(feed: readonly FeedEntry[]): FeedGroup[] {
  const out: FeedGroup[] = [];
  for (const f of feed) {
    const g = out[out.length - 1];
    const label = f.label ?? "";
    const ticket = f.ticket ?? null;
    if (g && g.label === label && g.ticket === ticket) g.rows.push(f);
    else out.push({ key: feedKey(f), label, ticket, rows: [f] });
  }
  return out;
}

export interface Who {
  ticket: string;
  sub: string;
}

export function whoOf(f: FeedEntry, pool: readonly Ticket[]): Who {
  let ticket = f.ticketLabel || "";
  const label = f.label ?? "";
  if (!ticket) {
    const m = /^#(\d+)\b/.exec(label);
    const t = m ? pool.find((x) => (x.label ?? "").endsWith(`#${m[1]}`)) : undefined;
    ticket = t ? t.label : label;
  }
  const sub = label && label !== ticket ? shortLabel({ label }, { label: ticket }) : "";
  return { ticket, sub };
}

export function feedHead(head: string | null | undefined, sub: string): string {
  let t = tidy(head ?? "");
  const pr = /PR \d+\/\d+/.exec(sub);
  if (pr) t = t.replace(new RegExp(`^${pr[0].replace("/", "\\/")}\\s+`), "");
  return /^(?!https?:)[a-z]+(?:\s|:|,|$)/.test(t) ? (t[0] ?? "").toUpperCase() + t.slice(1) : t;
}

export function movedNote(f: FeedEntry) {
  if (f.ticket || f.label !== "board") return null;
  const m = /^moved (.+) from (\S+) to (\S+) on (\S+) \(.+\)$/i.exec(f.head?.trim() ?? "");
  if (!m || m[2] === m[4] || (m[1]?.length ?? 0) > 64) return null;
  return { item: m[1], update: `Moved · ${m[2]} → ${m[4]}` };
}

export function eventLine(text: string): string | null {
  const merged = /^Merged (\[\[pr:[\w./-]+#(\d+)\]\]) at (\[\[commit:[0-9a-f]{7,40}\]\]) \((rebase|squash|merge), head [0-9a-f]{7}\): #(\d+)$/i.exec(text);
  if (merged && merged[2] === merged[5]) return `Merged ${merged[1]} · ${merged[3]} · ${merged[4]}`;
  const launch = /^PR (\d+) worker launched: ([\w./:-]+), effort ([\w-]+) on ([\w-]+)\.(?: As planned\.)?$/.exec(text);
  if (launch) return `PR ${launch[1]} launched · ${launch[4]} · ${launch[2]} · ${launch[3]} effort`;
  return null;
}

const PLAIN_VERB: readonly (readonly [RegExp, string])[] = [
  [/^Merged /, "Merged"],
  [/^PR \d+ launched /, "Launched"],
  [/^Moved /, "Moved"],
];

export function eventVerb(event: string | null): string | null {
  const merged = /^Merged \[\[pr:[^\]]*(#\d+)\]\]/.exec(event ?? "");
  if (merged) return `Merged ${merged[1]}`;
  return PLAIN_VERB.find(([re]) => event !== null && re.test(event))?.[1] ?? null;
}

export function updatePreview(text: string, lead: boolean): string {
  const limit = lead ? 160 : 64;
  const line = mdLine(text);
  const said = mdPlain(line);
  if (said.length <= limit) return text;
  const first = said.search(/[.!?](?=\s)/);
  if (!lead) {
    const clause = /^(.{12,46}\[\[commit:[0-9a-f]{7,40}\]\]), including /i.exec(text);
    if (clause?.[1]) return clause[1];
  }
  const sentence = first >= 10 && first < limit && !lead;
  const cut = sentence ? first + 1 : said.lastIndexOf(" ", limit);
  if (cut < 1) return text;
  const kept = cutLine(line, cut);
  const excerpt = lineSource(kept.line).trimEnd();
  if (!excerpt) return text;
  if (kept.whole && sentence) return excerpt;
  return `${excerpt}${/https?:\/\/\S+$/.test(excerpt) ? " " : ""}…`;
}

export interface Hold {
  groups: FeedGroup[];
  held: number;
}

export function holdFeed(groups: readonly FeedGroup[], prior: readonly FeedGroup[] | null, live: boolean): Hold {
  if (live || !prior?.length) return { groups: [...groups], held: 0 };
  const now = new Map(groups.flatMap((g) => g.rows.map((r) => [feedKey(r), r] as const)));
  const seen = new Set(prior.flatMap((g) => g.rows.map(feedKey)));
  return {
    groups: prior.map((g) => ({
      ...g,
      rows: g.rows.map((r) => now.get(feedKey(r)) ?? (r.activity ? { ...r, activity: null } : r)),
    })),
    held: groups.filter((g) => g.rows.some((r) => !seen.has(feedKey(r)))).length,
  };
}

export interface ListHold<T> {
  shown: T[];
  held: number;
}

export function holdList<T>(items: readonly T[], prior: readonly string[] | null, live: boolean, keyOf: (it: T) => string): ListHold<T> {
  if (live || !prior?.length) return { shown: [...items], held: 0 };
  const was = new Set(prior);
  const shown = items.filter((it) => was.has(keyOf(it)));
  return { shown, held: items.length - shown.length };
}

export function pool(board: Pick<BoardState, "tree" | "settled"> | null): Ticket[] {
  return board ? [...ticketsOf(board.tree), ...ticketsOf(board.settled.tickets)] : [];
}

export function doneTickets(board: Pick<BoardState, "tree"> | null): Ticket[] {
  return board ? ticketsOf(board.tree).filter((t) => t.done) : [];
}

export function archiveHit(q: string): (...parts: unknown[]) => boolean {
  const low = q.trim().toLowerCase();
  return (...parts) => !low || parts.some((p) => typeof p === "string" && p.toLowerCase().includes(low));
}

export function doneFind(t: Ticket, q: string): boolean {
  return archiveHit(q)(t.label, titleOf(t), t.repo, t.link);
}

export function settledItems(board: Pick<BoardState, "settled"> | null, q: string): SettledItem[] {
  if (!board) return [];
  const hit = archiveHit(q);
  const tickets = ticketsOf(board.settled.tickets)
    .filter((t) => hit(t.label, t.link))
    .map((t): SettledItem => ({ kind: "t", key: `t:${t.thread ?? t.label}`, t: t as SettledTicket }));
  const asks = asksOf(board.settled.asks)
    .filter((a) => hit(a.question, a.answer))
    .map((a): SettledItem => ({ kind: "a", key: `a:${a.id}`, a }));
  return [...tickets, ...asks];
}

export function isClosedAsk(a: Ask): boolean {
  return a.status !== "running" && a.status !== "waiting";
}

export function closedAskCount(board: Pick<BoardState, "asks" | "counts"> | null): number {
  return board?.counts.closedAsks ?? asksOf(board?.asks).filter(isClosedAsk).length;
}

export function canSettleAll(board: Pick<BoardState, "tree" | "asks" | "counts"> | null): boolean {
  return doneTickets(board).length > 0 || closedAskCount(board) > 0;
}

export function settledPr(t: Ticket): TreePr | null {
  const pr = t.pr;
  return pr && typeof pr.number === "number" ? pr : null;
}

export const ANSWER_FOLD = 120;

export function longAnswer(text: string): boolean {
  return text.length > ANSWER_FOLD || text.includes("\n");
}

const SAME_SECOND_MS = 1000;

export function askRefAt(a: Pick<Ask, "answeredAt" | "at" | "local">): string | null | undefined {
  const at = a.answeredAt ?? a.at;
  if (!a.local || !at || Number.isNaN(Date.parse(at))) return at;
  return new Date(Date.parse(at) + SAME_SECOND_MS - 1).toISOString();
}
