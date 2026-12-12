import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { InitiativeRollup } from "../api/generated/InitiativeRollup";
import type { CardEscalation } from "../api/generated/CardEscalation";
import type { CauseGroup } from "../api/generated/CauseGroup";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { changeRef, forgeLabel, forgeTag, GITLAB, onForge } from "../forge";
import { askAt, gateBody, type Inline, mdInline } from "./markdown";

export const FAIL_KINDS: ReadonlySet<string> = new Set(["blocker", "error", "escalate"]);
const KIND_RANK: Readonly<Record<string, number>> = { blocker: 0, error: 0, escalate: 0, gate: 1, report: 2 };
const KIND_WORD: Readonly<Record<string, string>> = { blocker: "Blocked", error: "Error", escalate: "Escalated", report: "Report" };

export type Tone = "gate" | "fail" | "report";

export function toneOf(card: Pick<PlacedCard, "kind">): Tone {
  if (FAIL_KINDS.has(card.kind)) return "fail";
  return card.kind === "report" ? "report" : "gate";
}

export function isFail(card: Pick<PlacedCard, "kind">): boolean {
  return FAIL_KINDS.has(card.kind);
}

const REF_TOK = /\[\[([a-z]+):([^[\]\n]+)\]\]/g;
const REF_TOK_CUT = /\[\[[a-z]*(?::([^[\]\n]*?))?\]?(\.\.\.|…)(?=[*_`~]*$)/;

export function untok(text: string): string {
  return text.replace(REF_TOK, (_, _kind: string, id: string) => id.trim()).replace(REF_TOK_CUT, (_, id: string | undefined, cut: string) => (id ?? "").trim() + cut);
}

const MARK_ANY = /(?:\*\*ACTION NEEDED(?::\*\*|\*\*:)|__ACTION NEEDED:__|\bACTION NEEDED:)\s*/g;

function unmark(text: string): string {
  return text.replace(MARK_ANY, "").replace(/\*\*|__|`/g, "");
}

export function plain(text: string): string {
  return unmark(untok(text));
}

export function prRefs(text: string): [string, number][] {
  return [...text.matchAll(/https?:\/\/[^\s/]+\/([^\s]+?)\/(?:-\/)?(?:pull|merge_requests)\/(\d+)/g)].map((m) => [
    (m[1] ?? "").toLowerCase(),
    Number(m[2]),
  ]);
}

export function isMergeGate(card: Pick<PlacedCard, "kind" | "text">): boolean {
  return card.kind === "gate" && /\bmerge\b/i.test(card.text) && (prRefs(card.text).length > 0 || /#\d+\b/.test(card.text));
}

export const MERGE_GATE = "Merge gate";

export function knownCardWord(card: Pick<PlacedCard, "kind" | "text" | "flow" | "options">): string | null {
  const word = KIND_WORD[card.kind];
  if (word) return word;
  if (isMergeGate(card)) return MERGE_GATE;
  if (card.flow) return "Launch offer";
  if (card.kind === "gate" && card.options.length > 0) return "Choice gate";
  return null;
}

export const cardName = (c: Pick<PlacedCard, "id" | "label">) => (c.label ? `${c.id} ${c.label}` : c.id);

export function cardWord(card: Pick<PlacedCard, "kind" | "text" | "flow" | "options">): string {
  return knownCardWord(card) ?? (card.kind === "gate" ? "Gate" : cap(card.kind));
}

const cap = (s: string) => (s ? (s[0] ?? "").toUpperCase() + s.slice(1) : s);

const TOK_ANY = /\[\[[a-z]+:[^[\]\n]+\]\]|\[\[[a-z]*(?::[^[\]\n]*?)?\]?(?:\.\.\.|…)(?=[*_`~]*$)/g;
const QUOTED = String.raw`"[^"]*"|“[^”]*”|(?<![\p{L}\p{N}])'(?:[^']|'(?=[\p{L}\p{N}]))*'(?![\p{L}\p{N}])|(?<![\p{L}\p{N}])‘(?:[^’]|’(?=[\p{L}\p{N}]))*’(?![\p{L}\p{N}])`;

export function tidy(raw: string): string {
  const toks: string[] = [];
  let t = unmark(raw.replace(TOK_ANY, (x) => "" + (toks.push(x) - 1) + "")).replace(/\s*Publishing:.*$/s, "");
  t = t.replace(/https:\/\/github\.com\/[\w.-]+\/[\w.-]+\/(?:pull|issues)\/(\d+)[^\s,;)]*/g, "#$1");
  t = t.replace(/\b(?=[0-9a-f]*[a-f])([0-9a-f]{7})[0-9a-f]{1,33}\b/g, "$1");
  t = t.replace(/((?:\b(?:head|commit|from|at|sha)\s+|\()\d{7})\d{1,33}\b/gi, "$1");
  t = t.replace(/(#\d+),? \1\b/g, "$1").replace(/\s+/g, " ").trim();
  t = t.replace(/\.\.\.$/, "…");
  if (/^[a-z]+(?:\s|:|,|$)/.test(t)) t = cap(t);
  return t.replace(/(\d+)/g, (_, i: string) => toks[Number(i)] ?? "");
}

function actionOf(text: string, find = true): { pre: string; line: string; links: string[] } {
  if (!find) {
    const i = text.indexOf("**ACTION NEEDED:**");
    return i < 0 ? { pre: "", line: text, links: [text] } : { pre: text.slice(0, i), line: text.slice(i), links: [text.slice(i)] };
  }
  const found = askAt(text);
  if (!found) return { pre: "", line: text, links: [text] };
  const t = text.replace(/\r\n?/g, "\n");
  if (found.how === "action") {
    const line = t.slice(found.start);
    return { pre: t.slice(0, found.start), line, links: line.startsWith("**") ? [line] : [t.slice(found.start, found.end), t] };
  }
  if (found.how === "question" && found.start === 0) return { pre: "", line: text, links: [text] };
  return { pre: gateBody(text, found), line: found.text, links: [t.slice(found.start, found.end), t] };
}

export interface AskLink {
  href: string;
  text: string;
}

function linkOf(raw: string): AskLink | null {
  const m = /https:\/\/github\.com\/[\w.-]+\/[\w.-]+\/(pull|issues)\/(\d+)[^\s,;)`]*/.exec(raw);
  if (m) return { href: m[0].replace(/[.]+$/, ""), text: (m[1] === "pull" ? "Review PR #" : "Open issue #") + m[2] };
  const u = /https?:\/\/[^\s,;)`]+/.exec(raw);
  if (!u) return null;
  const href = u[0].replace(/[.]+$/, "");
  const g = /^https?:\/\/[^\s/]+\/[^\s]+?\/-\/(merge_requests|issues)\/(\d+)\b/.exec(href);
  if (!g) return { href, text: "Open link" };
  const what = g[1] === "issues" ? `Open issue #${g[2]}` : `Review ${changeRef({ url: href, number: g[2] ?? "" })}`;
  return { href, text: `${what} ${onForge(href)}` };
}

function unquoted(t: string): string {
  return t.replace(new RegExp("`[^`]*`|" + QUOTED, "gu"), (q) => (q[0] === "`" ? q : " ".repeat(q.length)));
}

function linksIn(part: string): (AskLink | null)[] {
  const at = hereIn(part);
  return [at ? linkOf(at) : null, linkOf(unquoted(part))];
}

function hereUrl(text: string): string | null {
  for (const part of actionOf(text).links) {
    const at = hereIn(part);
    if (at) return at;
    if (/https?:\/\//.test(unquoted(part))) return null;
  }
  return null;
}

function hereIn(part: string): string | null {
  const flat = (line: Inline[]): Inline[] => line.flatMap((t) => (t.t === "b" ? flat(t.kids) : [t]));
  const toks = flat(mdInline(unquoted(part).replace(/\n/g, " "))).reduce<Inline[]>((out, t) => {
    const last = out[out.length - 1];
    if (t.t === "text" && last?.t === "text") out[out.length - 1] = { t: "text", s: last.s + t.s };
    else out.push(t);
    return out;
  }, []);
  for (let i = 0; i + 1 < toks.length; i++) {
    const t = toks[i];
    const next = toks[i + 1];
    if (t?.t !== "text" || !/\bhere:\s*$/.test(t.s)) continue;
    if (next?.t === "a" && /^https?:\/\//.test(next.href)) return next.href;
    if (next?.t === "code" && /^https?:\/\/\S+$/.test(next.s.trim())) return next.s.trim();
  }
  return null;
}

function outside(t: string, re: RegExp, to: string): string {
  const m = re.exec(unquoted(t));
  return m ? t.slice(0, m.index) + t.slice(m.index, m.index + m[0].length).replace(re, to) + t.slice(m.index + m[0].length) : t;
}

function namePrs(s: string, prs: Set<number>, issues: Set<number>, mrs: Set<number>): string {
  return s
    .split(new RegExp("(" + QUOTED + ")", "u"))
    .map((t, i) =>
      i % 2
        ? t
        : t
            .replace(/(?:#\d+ )?PR \d+\/\d+ (#\d+)\b/g, "PR $1")
            .replace(/\bPR(?: \d+\/\d+)? ready to merge: (#\d+)\b/g, "PR $1 ready to merge")
            .replace(/(#\d+) \(PR \d+ of \d+\)/g, "PR $1")
            .replace(/(?<![\w/#-])(?<!\b(?:PRs?|[Pp]ull request|MR|[Ii]ssues?) )#(\d+)\b/g, (m, n: string, at: number, all: string) =>
              prs.has(Number(n)) || (!issues.has(Number(n)) && /\bmerge $/i.test(all.slice(0, at)))
                ? "PR " + m
                : issues.has(Number(n))
                  ? "issue " + m
                  : m,
            )
            .replace(/\bPR #(\d+)\b/g, (m, n: string) => (mrs.has(Number(n)) ? `${GITLAB.change} ${GITLAB.sigil}${n} on ${GITLAB.name}` : m)),
    )
    .join("");
}

export function cutAt(text: string, url: string): boolean {
  return /(?:…|\.\.\.)$/.test(url) || (text.endsWith("...") && text.slice(0, -3).endsWith(url));
}

export interface Ask {
  ask: string;
  detail: string;
  link: AskLink | null;
}

function awayRepo(url: string, home: string): string | null {
  const m = /^https?:\/\/[^\s/]+\/([^\s]+?)\/(?:-\/)?(?:pull|merge_requests|issues)\/\d+/i.exec(url);
  const repo = m?.[1] ?? "";
  const h = home.toLowerCase();
  const r = repo.toLowerCase();
  return !repo || !h || r === h || h.endsWith(`/${r}`) || (!h.includes("/") && r.endsWith(`/${h}`)) ? null : repo;
}

function homeOf(repo: unknown, label?: string | null): string {
  const home = typeof repo === "string" ? repo : "";
  const name = /^([\w.-]+)#\d+$/.exec(label ?? "")?.[1];
  return name && home.split("/").pop()?.toLowerCase() !== name.toLowerCase() ? name : home;
}

export function parseAsk(card: Pick<PlacedCard, "text" | "label" | "prUrl"> & Partial<Pick<PlacedCard, "repo">>, keepToks = false, find = true): Ask {
  const { pre, line, links } = actionOf(card.text, find);
  const code: string[] = [];
  const keep = (t: string) =>
    t.replace(/`([^`]+)`|\[\[[a-z]+:[^[\]\n]+\]\]/g, (tok, x: string | undefined) => "" + (code.push(x === undefined ? tok : x) - 1) + "");
  const back = (t: string) => t.replace(/(\d+)/g, (_, i: string) => code[Number(i)] ?? "");
  const done = keepToks ? (t: string) => t : untok;
  let s = unmark(keep(outside(outside(line, / here:\s*`(https?:\/\/[^`]+)`/, " here: $1"), /,? here:\s*(`[^`]+`)/, ": $1")))
    .replace(/\s+/g, " ")
    .trim();
  let detail = tidy(keep(pre));
  const hi = unquoted(s).search(/,? here: https?:\/\//);
  const here = hi < 0 ? null : /^,? here: https?:\/\/\S+?(?:\s*\.)?(?:\s+(.*))?$/s.exec(s.slice(hi));
  if (here) {
    s = s.slice(0, hi);
    if (here[1]) detail = (detail ? detail + " " : "") + tidy(here[1]);
  }
  const own = card.label ? [card.label + ": ", card.label + " "].find((k) => s.startsWith(k)) : undefined;
  if (own) s = s.slice(own.length);
  const then = new RegExp("^([A-Za-z].*?),? then reply (" + QUOTED + ")(?:,? and (.+))?$", "su").exec(s);
  if (then) {
    const first = then[1] ?? "";
    s =
      "reply " +
      then[2] +
      " after you " +
      (/^(?!I\b)[A-Z][a-z]/.test(first) ? first[0]?.toLowerCase() + first.slice(1) : first) +
      (then[3] ? ", and " + then[3] : "");
  }
  s = s.replace(/,? (?:or review it first|or reply with changes)$/, "");
  const said = unquoted(card.text);
  const home = homeOf(card.repo, card.label);
  const prs = new Set(prRefs(said).map(([, n]) => n));
  const issues = new Set([...said.matchAll(/https?:\/\/[^\s/]+\/[^\s]+?\/(?:-\/)?issues\/(\d+)/g)].map((m) => Number(m[1])));
  const pulls = new Set([...said.matchAll(/https?:\/\/[^\s/]+\/[^\s]+?\/pull\/(\d+)/g)].map((m) => Number(m[1])));
  const mrs = new Set([...said.matchAll(/https?:\/\/[^\s/]+\/[^\s]+?\/-\/merge_requests\/(\d+)/g)].map((m) => Number(m[1])).filter((n) => !pulls.has(n)));
  const typed = s
    .replace(new RegExp(QUOTED, "gu"), (q) => "" + (code.push(back(q)) - 1) + "")
    .replace(/https:\/\/github\.com\/[\w.-]+\/[\w.-]+\/(pull|issues)\/(\d+)[^\s,;)]*/g, (u: string, k: string, n: string) => `${k === "pull" ? "PR" : "issue"} ${awayRepo(u, home) ?? ""}#${n}`)
    .replace(/https?:\/\/[^\s/]+\/[^\s]+?\/-\/(merge_requests|issues)\/(\d+)[^\s,;)]*/g, (u: string, k: string, n: string) => {
      const away = awayRepo(u, home);
      if (k === "issues") return `issue ${away ?? ""}#${n}`;
      return away ? `${GITLAB.change} ${away}${GITLAB.sigil}${n}` : changeRef({ url: u, number: n });
    });
  const owners = new Map<number, Set<string>>();
  for (const m of said.matchAll(/https?:\/\/[^\s/]+\/[^\s]+?\/pull\/(\d+)/g)) owners.set(Number(m[1]), (owners.get(Number(m[1])) ?? new Set<string>()).add(awayRepo(m[0], home) ?? ""));
  const aim = safeUrl(card.prUrl) ?? links.map(hereIn).find((u): u is string => !!u) ?? null;
  const aimAt = aim ? /\/(pull|merge_requests)\/(\d+)/.exec(aim) : null;
  const aimed = aimAt?.[2];
  const aimAway = aim && aimed ? awayRepo(aim, home) : null;
  const owned = (m: string, n: string) => {
    if (aimed === n && aimAt?.[1] === "pull") return aimAway ? `PR ${aimAway}#${n}` : m;
    const o = owners.get(Number(n));
    const away = o?.size === 1 ? [...o][0] : "";
    return away ? `PR ${away}#${n}` : m;
  };
  const ownedMr = (m: string, n: string) => (aimed === n && aimAt?.[1] === "merge_requests" && aimAway ? `${GITLAB.change} ${aimAway}${GITLAB.sigil}${n} on ${GITLAB.name}` : m);
  const pr = card.prUrl && /^https?:\/\//.test(card.prUrl) ? card.prUrl : null;
  const whole = (l: AskLink | null) => (l && !cutAt(card.text, l.href) ? l : null);
  const cands = links.flatMap(linksIn);
  return {
    ask: done(back(namePrs(tidy(typed), prs, issues, mrs).replace(/\bPR #(\d+)\b/g, owned).replace(/\bMR !(\d+) on GitLab\b/g, ownedMr))),
    detail: done(back(detail)),
    link: cands.map(whole).find((l) => l) ?? (pr ? linkOf(pr) : null) ?? cands.find((l) => l) ?? null,
  };
}

export function safeUrl(u: string | null | undefined): string | null {
  return typeof u === "string" && /^https?:\/\//.test(u) ? u : null;
}

export function age(iso: string, now: number): string {
  const t = Date.parse(iso);
  if (!t) return "";
  const m = Math.max(0, Math.round((now - t) / 60000));
  if (m < 1) return "now";
  if (m < 60) return `${m}m`;
  const hrs = Math.floor(m / 60);
  if (hrs < 48) return `${hrs}h ${m % 60}m`;
  return `${Math.floor(hrs / 24)}d`;
}

export const OPEN_THREAD = "Open thread";
const DISMISS = "Dismiss";

export function cardOptions(card: Pick<PlacedCard, "options" | "escalation" | "link">): string[] {
  const e = card.escalation;
  if (!e) return card.options;
  return card.options.filter((o) => (o === DISMISS ? e.recovered : o !== OPEN_THREAD || !!safeUrl(card.link)));
}

export const dismissable = (card: Pick<PlacedCard, "escalation">) => !card.escalation || card.escalation.recovered;

export const optNo = (card: Pick<PlacedCard, "options">, option: string) => card.options.indexOf(option) + 1;

export const opensThread = (card: Pick<PlacedCard, "escalation">, option: string) => !!card.escalation && option === OPEN_THREAD;

export function escalationHead(card: Pick<PlacedCard, "text">): string {
  return untok(card.text).split("\n").map((l) => l.trim()).find(Boolean) ?? "";
}

export function escalationFacts(e: CardEscalation, now: number): string[] {
  const out: string[] = [];
  if (e.reason === "failed") {
    const n = e.failedRuns ?? 1;
    const how = e.ended && e.ended !== "failed" ? e.ended : null;
    out.push(n > 1 ? `Last ${n} runs failed${how ? `, the latest ${how}` : ""}` : `Last run ${how ?? "failed"}`);
  }
  const idle = age(e.idleSince, now);
  if (idle) out.push(idle === "now" ? "Idle under a minute" : `Idle ${idle}`);
  if (e.nudges > 0) out.push(`${e.nudges} ${e.nudges === 1 ? "nudge" : "nudges"} unanswered`);
  return out;
}

interface TreeTicket {
  thread?: string;
  issue?: string;
  liveIssue?: string;
  label?: string;
  title?: string;
  humanTitle?: string;
  gate?: string;
  done?: boolean;
}

function asTicket(v: JsonValue): TreeTicket | null {
  return v !== null && typeof v === "object" && !Array.isArray(v) ? (v as TreeTicket) : null;
}

export function ticketOf(card: Pick<PlacedCard, "ticket">, tree: readonly JsonValue[]): TreeTicket | null {
  if (!card.ticket) return null;
  for (const v of tree) {
    const t = asTicket(v);
    if (t?.thread === card.ticket) return t;
  }
  return null;
}

function humanize(slug: string): string {
  return cap(slug.replace(/^gate:\s*/, "").replace(/[_-]+/g, " ").replace(/\s+/g, " ").trim());
}

export function ticketTitle(t: TreeTicket | null): string {
  if (!t) return "";
  if (typeof t.humanTitle === "string" && t.humanTitle) return t.humanTitle;
  const raw = (typeof t.title === "string" ? t.title : "").trim();
  const bare = raw.replace(/^\S*#\d+:\s*/, "");
  if (bare && bare !== t.label && !/^https?:\/\/\S+$/.test(bare)) return bare;
  return typeof t.gate === "string" && t.gate ? humanize(t.gate) : "";
}

export const refKey = (ref: string | null | undefined) => (ref ?? "").toLowerCase();

export function shortRef(ref: string): string {
  const m = /([^/\s]+)#(\d+)$/.exec(ref);
  return m ? `${m[1]}#${m[2]}` : ref;
}

export function rootTail(p: string, root: string): string {
  const a = /^(.*)#(\d+)$/.exec(p);
  const b = /^(.*)#(\d+)$/.exec(root);
  return a && b && (a[1] ?? "").toLowerCase() === (b[1] ?? "").toLowerCase() ? `#${b[2]}` : shortRef(root);
}

interface Reach {
  direct: string[];
  trans: string[];
  via: Map<string, string>;
}

export class FlowIndex {
  readonly nodes = new Map<string, GraphNode>();
  readonly byThread = new Map<string, GraphNode>();
  readonly inits = new Map<string, string>();
  readonly rollups = new Map<string, InitiativeRollup>();
  readonly initOfThread = new Map<string, string>();
  readonly lanes = new Map<string, string>();
  private readonly reach = new Map<string, Reach>();

  constructor(readonly view: FlowView | null) {
    for (const n of view?.graph?.nodes ?? []) {
      this.nodes.set(refKey(n.id), n);
      if (n.ticket?.thread) this.byThread.set(n.ticket.thread, n);
    }
    for (const i of view?.initiatives ?? []) {
      this.inits.set(i.id, i.name);
      this.rollups.set(i.id, i);
      for (const t of i.ticketThreads ?? []) this.initOfThread.set(t, i.id);
    }
    for (const r of view?.runs ?? []) if (r.target.kind === "lane") this.lanes.set(r.id, r.target.lane);
  }

  get enabled(): boolean {
    return this.view?.enabled === true;
  }

  nodeOf(card: PlacedCard, tree: readonly JsonValue[]): GraphNode | null {
    if (!this.enabled) return null;
    const t = ticketOf(card, tree);
    return (
      (card.ticket ? this.byThread.get(card.ticket) : undefined) ??
      (t?.issue ? this.nodes.get(refKey(t.issue)) : undefined) ??
      (t?.liveIssue ? this.nodes.get(refKey(t.liveIssue)) : undefined) ??
      (card.flow ? this.nodes.get(refKey(`${card.flow.repo}#${card.flow.number}`)) : undefined) ??
      null
    );
  }

  reachOf(id: string): Reach {
    const k = refKey(id);
    const hit = this.reach.get(k);
    if (hit) return hit;
    const direct = this.nodes.get(k)?.unlocks ?? [];
    const seen = new Set([k]);
    const trans: string[] = [];
    const via = new Map<string, string>();
    let edge: [string, string][] = [];
    for (const d of direct) {
      if (seen.has(refKey(d))) continue;
      seen.add(refKey(d));
      trans.push(d);
      edge.push([d, d]);
    }
    while (edge.length) {
      const next: [string, string][] = [];
      for (const [x, from] of edge) {
        for (const y of this.nodes.get(refKey(x))?.unlocks ?? []) {
          if (seen.has(refKey(y))) continue;
          seen.add(refKey(y));
          trans.push(y);
          via.set(refKey(y), from);
          next.push([y, from]);
        }
      }
      edge = next;
    }
    const r = { direct, trans, via };
    this.reach.set(k, r);
    return r;
  }

  impact(card: PlacedCard, tree: readonly JsonValue[]): [number, number] {
    const n = this.nodeOf(card, tree);
    if (!n) return [0, 0];
    return [n.transitiveUnlocksCount ?? this.reachOf(n.id).trans.length, n.directUnlocksCount ?? n.unlocks.length];
  }
}

export function sortCards(cards: readonly PlacedCard[], fx: FlowIndex, tree: readonly JsonValue[]): PlacedCard[] {
  return cards
    .map((c, i) => {
      const [tr, di] = fx.impact(c, tree);
      return { c, i, k: KIND_RANK[c.kind] ?? 2, tr, di, at: Date.parse(c.at) || Infinity };
    })
    .sort((a, b) => a.k - b.k || b.tr - a.tr || b.di - a.di || a.at - b.at || a.i - b.i)
    .map((x) => x.c);
}

export interface SameCause {
  cause: string;
  others: string[];
}

export function sameCause(card: Pick<PlacedCard, "id">, causes: readonly CauseGroup[] | undefined): SameCause | null {
  const g = causes?.find((x) => x.cards.includes(card.id));
  return g ? { cause: g.cause, others: g.cards.filter((id) => id !== card.id) } : null;
}

export function keepCausesTogether<T extends Pick<PlacedCard, "id">>(sorted: readonly T[], causes: readonly CauseGroup[] | undefined): T[] {
  if (!causes?.length) return [...sorted];
  const groupOf = new Map(causes.flatMap((g, i) => g.cards.map((id) => [id, i] as const)));
  const placed = new Set<number>();
  const out: T[] = [];
  for (const c of sorted) {
    const g = groupOf.get(c.id);
    if (g === undefined) out.push(c);
    else if (!placed.has(g)) {
      placed.add(g);
      out.push(...sorted.filter((x) => groupOf.get(x.id) === g));
    }
  }
  return out;
}

export interface Bottleneck {
  cardId: string;
  issueId: string;
  text: string;
}

interface Candidate {
  issueId: string;
  directIssues: string[];
  transitiveIssues: string[];
  crossScopeIssues: { issueId: string; initiativeId?: string | null }[];
  directCount?: number;
  transitiveCount?: number;
}

export function bottleneckOf(cards: readonly PlacedCard[], fx: FlowIndex, tree: readonly JsonValue[]): Bottleneck | null {
  if (!fx.enabled) return null;
  const top = fx.view?.topBottleneck ?? null;
  let tb: Candidate | null = top;
  let host = top
    ? (cards.find((c) => c.id === top.cardId) ??
      cards.find((c) => refKey(fx.nodeOf(c, tree)?.id) === refKey(top.issueId)))
    : undefined;
  if (!top) {
    host = sortCards(cards.filter(isFail), fx, tree)[0];
    const n = host ? fx.nodeOf(host, tree) : null;
    const r = n ? fx.reachOf(n.id) : null;
    if (!n || !r || !r.trans.length) return null;
    const root = n.initiativeId;
    const cross = r.trans
      .map((x) => fx.nodes.get(refKey(x)))
      .filter((m): m is GraphNode => !!m && ((!!root && !!m.initiativeId && m.initiativeId !== root) || refKey(m.repo) !== refKey(n.repo)))
      .map((m) => ({ issueId: m.id, initiativeId: m.initiativeId ?? null }));
    tb = { issueId: n.id, directIssues: r.direct, transitiveIssues: r.trans, crossScopeIssues: cross };
  }
  if (!host || !tb || !tb.transitiveIssues.length) return null;
  const cross = new Map(tb.crossScopeIssues.map((x) => [refKey(x.issueId), x.initiativeId ? fx.inits.get(x.initiativeId) : undefined]));
  const label = (x: string) => {
    const name = cross.get(refKey(x));
    return shortRef(x) + (name ? ` in ${name}` : "");
  };
  const direct = [...tb.directIssues].sort((a, b) => Number(cross.has(refKey(b))) - Number(cross.has(refKey(a))));
  const dset = new Set(direct.map(refKey));
  const via = fx.reachOf(tb.issueId).via;
  const adds = tb.transitiveIssues
    .filter((x) => !dset.has(refKey(x)))
    .map((x) => {
      const from = via.get(refKey(x));
      return label(x) + (from ? ` via ${rootTail(x, from)}` : "");
    });
  const total = tb.transitiveCount ?? tb.transitiveIssues.length;
  const text =
    `${shortRef(tb.issueId)} holds ${tb.directCount ?? direct.length} direct (${direct.map(label).join(", ")})` +
    ` · ${total} total` +
    (adds.length ? ` (adds ${adds.join(", ")})` : "");
  return { cardId: host.id, issueId: tb.issueId, text };
}

export function answeredText(head: string, label: string): string {
  const t = parseAsk({ text: head, label }).ask.replace(new RegExp(`^Reply (?:${QUOTED}) to `, "u"), "");
  return /^[A-Z][a-z]/.test(t) ? (t[0] ?? "").toLowerCase() + t.slice(1) : t;
}

const TILE_FAIL_WORD: Readonly<Record<string, string>> = { blocker: "Blocker", error: "Error", escalate: "Escalated" };

const CHANGE_URL = /https?:\/\/[^\s/]+\/[^\s]+?\/(?:-\/)?(?:pull|merge_requests)\/\d+/;

export function mergeTarget(card: Pick<PlacedCard, "kind" | "text">): { number: number; url: string | null } | null {
  if (!isMergeGate(card)) return null;
  for (const part of actionOf(card.text).links) {
    const at = hereIn(part) ?? CHANGE_URL.exec(unquoted(part))?.[0] ?? "";
    const here = prRefs(at)[0];
    if (here) return { number: here[1], url: CHANGE_URL.exec(at)?.[0] ?? null };
    if (hereIn(part)) break;
  }
  const said = unquoted(plain(card.text));
  const url = prRefs(said)[0];
  if (url) return { number: url[1], url: CHANGE_URL.exec(said)?.[0] ?? null };
  const m = /\bmerge (?:PR )?#(\d+)\b/i.exec(said) ?? /#(\d+)\b/.exec(said);
  return m ? { number: Number(m[1]), url: null } : null;
}

export function mergePr(card: Pick<PlacedCard, "kind" | "text">): number | null {
  return mergeTarget(card)?.number ?? null;
}

export function tileKind(card: Pick<PlacedCard, "kind" | "flow">): string | null {
  const fail = TILE_FAIL_WORD[card.kind];
  if (fail) return fail;
  if (card.kind === "report") return "Report";
  return card.flow ? "Launch" : null;
}

export interface TilePr {
  n: number;
  text: string;
  url: string | null;
  tok: string | null;
  refs: Change[];
}

export const PR_TOK = /^(?:([A-Za-z0-9_][\w.-]*(?:\/[A-Za-z0-9_][\w.-]*)?)(?:#| +PR ?#?)|(?:PR ?)?#?)(\d+)$/i;
const PR_WORD = /\b(?:PR|[Pp]ull request) #(\d+)\b|\bMR !(\d+)\b/g;
const MERGE_WORD = /\bmerge (?:PR )?#(\d+)\b/gi;

export interface Change {
  n: number;
  host?: string;
  repo?: string;
  short?: boolean;
  mr?: boolean;
  url?: string;
  tok?: string;
}

function urlChange(url: string): Change | null {
  const m = /^https?:\/\/([^\s/]+)\/(.+?)\/(-\/merge_requests|pull)\/(\d+)/i.exec(url);
  return m ? { n: Number(m[4]), host: (m[1] ?? "").toLowerCase().replace(/^www\./, ""), repo: (m[2] ?? "").toLowerCase(), mr: m[3] !== "pull", url } : null;
}

function sameRepo(a: Change, b: Change): boolean {
  if (!a.repo || !b.repo || a.repo === b.repo) return true;
  if (a.short && !b.short) return b.repo.endsWith(`/${a.repo}`);
  if (b.short && !a.short) return a.repo.endsWith(`/${b.repo}`);
  return false;
}

function same(a: Change, b: Change): boolean {
  return a.n === b.n && (!a.host || !b.host || a.host === b.host) && sameRepo(a, b) && (a.mr === undefined || b.mr === undefined || a.mr === b.mr);
}

export function prPill(number: number, url: string | null): TilePr {
  return { n: number, text: `${changeRef({ url, number })}${forgeTag(url)}`, url, tok: null, refs: [] };
}

export function pillTakes(pill: TilePr, url: string): boolean {
  const c = urlChange(url);
  return !!c && c.n === pill.n && pill.refs.every((r) => same(r, c));
}

const pillOf = (c: Change) => prPill(c.n, c.url ?? null);

export function awayPill(pill: TilePr | null, home: unknown, label?: string | null): TilePr | null {
  const away = pill?.url ? awayRepo(pill.url, homeOf(home, label)) : null;
  if (!pill?.url || !away) return pill;
  const f = forgeLabel(pill.url);
  return { ...pill, text: `${f.change} ${away}${f.sigil}${pill.n}${forgeTag(pill.url)}` };
}

export function tilePr(card: Pick<PlacedCard, "kind" | "text"> & Partial<Pick<PlacedCard, "prUrl" | "repo">>): TilePr | null {
  const known = safeUrl(card.prUrl);
  const own = known ? urlChange(known) : null;
  const whole = (u: string): string | null => {
    if (!cutAt(card.text, u)) return u;
    return known && known.toLowerCase() !== u.toLowerCase() && known.toLowerCase().startsWith(u.toLowerCase()) ? known : null;
  };
  const at = hereUrl(card.text);
  const here = at ? CHANGE_URL.exec(at)?.[0] : undefined;
  const hereUrlWhole = here ? whole(here) : null;
  const target = hereUrlWhole && isMergeGate(card) ? urlChange(hereUrlWhole) : null;
  if (target) return pillOf(target);
  const found: Change[] = [];
  const said = unquoted(card.text).replace(REF_TOK, (all, kind: string, id: string) => {
    const m = kind === "pr" ? PR_TOK.exec(id.trim()) : null;
    if (m) found.push({ n: Number(m[2]), repo: m[1]?.toLowerCase(), short: !!m[1] && !m[1].includes("/"), tok: id.trim() });
    return " ".repeat(all.length);
  });
  for (const m of said.matchAll(new RegExp(CHANGE_URL, "g"))) {
    const u = whole(m[0]);
    const c = u ? urlChange(u) : null;
    if (c) found.push(c);
  }
  for (const m of said.matchAll(PR_WORD)) found.push({ n: Number(m[1] ?? m[2]), mr: m[2] !== undefined });
  if (isMergeGate(card)) for (const m of said.matchAll(MERGE_WORD)) found.push({ n: Number(m[1]) });
  const one = found.find((c) => c.url) ?? found.find((c) => c.tok && c.repo) ?? found.find((c) => c.tok) ?? found.find((c) => c.mr !== undefined) ?? found[0];
  if (!one) return own ? pillOf(own) : null;
  if (!found.every((a) => found.every((b) => same(a, b)))) {
    const text = card.text.replace(/\r\n?/g, "\n");
    const ask = askAt(text);
    const named = ask ? [...text.slice(ask.start, ask.end).matchAll(new RegExp(CHANGE_URL, "g"))].map((m) => whole(m[0])) : [];
    const asked = named.length && named.every((u) => u === named[0]) && named[0] ? urlChange(named[0]) : null;
    if (asked && found.some((c) => same(c, asked))) return pillOf(asked);
    return own && found.some((c) => same(c, own)) ? pillOf(own) : null;
  }
  if (one.url) return pillOf(one);
  if (own && found.every((c) => same(c, own))) return pillOf(own);
  const repo = typeof card.repo === "string" ? card.repo : null;
  const mr = found.some((c) => c.mr);
  const text = mr ? `${GITLAB.change} ${GITLAB.sigil}${one.n} on ${GITLAB.name}` : prPill(one.n, null).text;
  if (one.tok && one.repo) return { n: one.n, text, url: null, tok: one.tok, refs: found };
  if (repo) {
    const [host = "", ...path] = repo.toLowerCase().split("/");
    const want: Change = path.length > 1 ? { n: one.n, host, repo: path.join("/") } : { n: one.n, repo: repo.toLowerCase() };
    return { n: one.n, text, url: null, tok: `${path.length > 1 ? path.at(-1) : repo}#${one.n}`, refs: [...found, want] };
  }
  return { n: one.n, text, url: null, tok: one.tok ?? null, refs: found };
}

export interface TileKey {
  num: string;
  repo: string;
}

export function tileKey(label: string | null | undefined): TileKey | null {
  const m = /^(.*?)#(\d+)(?::\s.*)?$/s.exec((label ?? "").trim());
  if (!m) return null;
  const repo = (m[1] ?? "").trim();
  return { num: `#${m[2]}`, repo: repo.slice(repo.lastIndexOf("/") + 1) };
}

export function tileAsk(card: Pick<PlacedCard, "kind" | "text" | "options" | "label">, ask: string): string {
  const whole = ask.trim();
  let s = whole;
  const opts = card.options.map((o) => o.toLowerCase());
  const said = (q: string) => opts.includes(q.slice(1, -1).toLowerCase());
  if (isMergeGate(card)) {
    const m = new RegExp(`^Reply (${QUOTED}) to merge (?:PR )?#(\\d+)(?: at (?:head )?[0-9a-f]{7,40})?[.,;:]?\\s*`, "iu").exec(s);
    const n = Number(m?.[2]);
    if (m && said(m[1] ?? "") && (n === mergePr(card) || tileKey(card.label)?.num === `#${n}`)) s = s.slice(m[0].length);
    const note = /^\((.+)\)\.?$/s.exec(s);
    if (note) s = note[1] ?? "";
  }
  const after = new RegExp(`^Reply (${QUOTED}) after you `, "u").exec(s);
  if (after && said(after[1] ?? "")) s = s.slice(after[0].length);
  s = s.trim();
  if (!s || s === whole) return s;
  s = cap(s);
  return /[.?!…:]$/.test(s) ? s : s + ".";
}
