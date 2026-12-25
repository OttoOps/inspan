import { cardThread } from "../api/board";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphEdge } from "../api/generated/GraphEdge";
import type { GraphNode } from "../api/generated/GraphNode";
import type { InitiativeRollup } from "../api/generated/InitiativeRollup";
import type { CardEscalation } from "../api/generated/CardEscalation";
import type { CauseGroup } from "../api/generated/CauseGroup";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { changeRef, forgeLabel, forgeTag, GITHUB, GITLAB, onForge } from "../forge";
import { ACT_MAX, askAt, cutsMarkedAction, gateBody, type Inline, type Line, mdInline, mdLine, mdPlain, plain, plainWithUrls, REF_TOK, REF_TOK_CUT, requestText, safeUrl, trimCutQuote, unmarkAction, unslant, untok } from "./markdown";

export { plain, safeUrl, untok } from "./markdown";

export const FAIL_KINDS: ReadonlySet<string> = new Set(["blocker", "error", "escalate"]);
const KIND_RANK: Readonly<Record<string, number>> = { blocker: 0, error: 0, escalate: 0, gate: 1, exception: 1, report: 2 };
const KIND_WORD: Readonly<Record<string, string>> = { blocker: "Blocked", error: "Error", escalate: "Escalated", report: "Report" };

export type Tone = "gate" | "fail" | "report";

export function toneOf(card: Pick<PlacedCard, "kind">): Tone {
  if (FAIL_KINDS.has(card.kind)) return "fail";
  return card.kind === "report" ? "report" : "gate";
}

export function isFail(card: Pick<PlacedCard, "kind">): boolean {
  return FAIL_KINDS.has(card.kind);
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

const QUOTED = String.raw`"[^"]*"|“[^”]*”|(?<![\p{L}\p{N}])'(?:[^']|'(?=[\p{L}\p{N}]))*'(?![\p{L}\p{N}])|(?<![\p{L}\p{N}])‘(?:[^’]|’(?=[\p{L}\p{N}]))*’(?![\p{L}\p{N}])`;

interface Held {
  source: string;
  plain: string;
}

const CUT_URL_END = /(?<!\]\(<?)https?:\/\/[^\s<>]*(?:\.\.\.|…)$/;

const codeSource = (s: string) => (s.includes("`") ? `\`\` ${s} \`\`` : `\`${s}\``);

function linkSource(href: string, label: string): string {
  for (const source of [`[${label}](${href})`, `[${label}](<${href}>)`]) {
    const [n, ...more] = mdLine(source);
    if (n?.t === "a" && !more.length && n.href === href && mdPlain(n.kids) === label) return source;
  }
  return label;
}

function flatten(line: Line, put: (held: Held) => string, code: boolean): string {
  return line
    .map((n) => {
      if (n.t === "text") return n.s;
      if (n.t === "tok") return n.cut ? n.id + n.cut : put({ source: n.broken ?? `[[${n.kind}:${n.id}]]`, plain: n.id });
      if (n.t === "code") {
        const bare = plain(n.s) === n.s;
        return code || !bare ? put({ source: bare ? n.s : codeSource(n.s), plain: n.s }) : n.s;
      }
      if (n.t !== "a") return flatten(n.kids, put, code);
      if (n.bare || !n.kids.length) return safeUrl(n.href) ?? "";
      const label = mdPlain(n.kids);
      return safeUrl(n.href) ? put({ source: linkSource(n.href, label), plain: label }) : label;
    })
    .join("");
}

export const lineSource = (line: Line) => flatten(line, (x) => x.source, true);

function hold(raw: string, put: (held: Held) => string, code = false): string {
  const at = raw.search(CUT_URL_END);
  return flatten(mdLine(unmarkAction(at < 0 ? raw : raw.slice(0, at))), put, code) + (at < 0 ? "" : raw.slice(at));
}

export function tidy(raw: string): string {
  const held: Held[] = [];
  const put = (x: Held) => `\uE002${held.push(x) - 1}\uE003`;
  let t = hold(raw, put).replace(/\s*Publishing:.*$/s, "");
  t = t.replace(/https:\/\/github\.com\/[\w.-]+\/[\w.-]+\/(?:pull|issues)\/(\d+)[^\s,;)]*/g, "#$1");
  t = t.replace(/https?:\/\/[^\s<>\uE000-\uE003]*[^\s<>\uE000-\uE003.…]/g, (u) => put({ source: u, plain: u }));
  t = t.replace(/\b(?=[0-9a-f]*[a-f])([0-9a-f]{7})[0-9a-f]{1,33}\b/g, "$1");
  t = t.replace(/((?:\b(?:head|commit|from|at|sha)\s+|\()\d{7})\d{1,33}\b/gi, "$1");
  t = t.replace(/(#\d+),? \1\b/g, "$1").replace(/\s+/g, " ").trim();
  t = t.replace(/\.\.\.$/, "…");
  if (/^[a-z]+(?:\s|:|,|$)/.test(t)) t = cap(t);
  return t.replace(/\uE002(\d+)\uE003/g, (_, i: string) => held[Number(i)]?.source ?? "");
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
  const flat = (line: Inline[]): Inline[] => line.flatMap((t) => (t.t === "b" || t.t === "i" ? flat(t.kids) : [t]));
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
  const { pre, line, links } = actionOf(unslant(card.text), find);
  const held: Held[] = [];
  const put = (x: Held) => `\uE000${held.push(x) - 1}\uE001`;
  const keep = (t: string) => hold(t, put, true);
  const back = (t: string, as: keyof Held) => t.replace(/\uE000(\d+)\uE001/g, (_, i: string) => held[Number(i)]?.[as] ?? "");
  const done = (t: string) => back(t, keepToks ? "source" : "plain");
  let s = keep(outside(outside(line, / here:\s*`(https?:\/\/[^`]+)`/, " here: $1"), /,? here:\s*(`[^`]+`)/, ": $1"))
    .replace(/\s+/g, " ")
    .trim();
  let detail = tidy(keep(pre));
  const hi = unquoted(s).search(/,? here: (?:https?:\/\/|\uE000)/);
  const here = hi < 0 ? null : /^,? here: (?:https?:\/\/\S+?|\uE000\d+\uE001)(?:\s*\.)?(?:\s+(.*))?$/s.exec(s.slice(hi));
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
    .replace(new RegExp(QUOTED, "gu"), (q) => put({ source: back(q, "source"), plain: back(q, "plain") }))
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
    ask: done(namePrs(tidy(typed), prs, issues, mrs).replace(/\bPR #(\d+)\b/g, owned).replace(/\bMR !(\d+) on GitLab\b/g, ownedMr)),
    detail: done(detail),
    link: cands.map(whole).find((l) => l) ?? (pr ? linkOf(pr) : null),
  };
}

export function agoText(iso: string, now: number): string {
  const a = age(iso, now);
  return a === "now" ? "just now" : a && `${a} ago`;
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

export const answerable = (card: Pick<PlacedCard, "ticket" | "flow" | "openIssue" | "loosePr">) =>
  !!(card.ticket || card.flow || card.openIssue || card.loosePr?.action);

export function looseTileSummary(card: Pick<PlacedCard, "loosePr">): { lead: string; rest: string } | null {
  const l = card.loosePr;
  if (!l) return null;
  const sha = l.head ? l.head.slice(0, 7) : "";
  const at = sha ? ` at ${sha}` : "";
  const lead =
    l.cause === "conflict"
      ? `Conflicts with base branch${at}`
      : l.cause === "checks"
        ? `Failing required check${at}`
        : `Unresolved review threads${at}`;
  const rest = l.reason
    ? l.reason
    : l.cause === "conflict"
      ? "Rebase on base branch, or dismiss."
      : l.cause === "checks"
        ? "Fix failing check, or dismiss."
        : "Resolve review threads, or dismiss.";
  return { lead, rest };
}

export const replyable = (card: Pick<PlacedCard, "ticket" | "openIssue">) => !!(card.ticket || card.openIssue);

export const dismissable = (card: Pick<PlacedCard, "escalation" | "exception">) => !card.exception && (!card.escalation || card.escalation.recovered);

const optForms = (option: string) => [plain(option), plainWithUrls(option), option];

export function optText(option: string, options: readonly string[] = []): string {
  const taken = new Set(options.filter((o) => o !== option).flatMap(optForms).map((s) => s.toLowerCase()));
  return optForms(option).find((s) => s && !taken.has(s.toLowerCase())) ?? option;
}

export const answerText = (card: Pick<PlacedCard, "options">, text: string) => (card.options.includes(text) ? optText(text, card.options) : text);

export const optNo = (card: Pick<PlacedCard, "options">, option: string) => card.options.indexOf(option) + 1;

export const opensThread = (card: Pick<PlacedCard, "escalation">, option: string) => !!card.escalation && option === OPEN_THREAD;

export function escalationHead(card: Pick<PlacedCard, "text">): string {
  return unmarkAction(card.text).split("\n").map((l) => l.trim()).find(Boolean) ?? "";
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

export function ticketOf(card: Pick<PlacedCard, "ticket" | "exception">, tree: readonly JsonValue[]): TreeTicket | null {
  const thread = cardThread(card);
  if (!thread) return null;
  for (const v of tree) {
    const t = asTicket(v);
    if (t?.thread === thread) return t;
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
  return typeof t.gate === "string" && t.gate ? humanize(plain(t.gate)) : "";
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
  readonly stackBases = new Map<string, GraphEdge[]>();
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
    for (const edge of view?.graph?.edges ?? []) {
      if (edge.kind !== "prStack" || !edge.from || !edge.to) continue;
      if (!edge.basePr && this.nodes.get(refKey(edge.to))?.state === "closed") continue;
      const key = refKey(edge.from);
      const bases = this.stackBases.get(key) ?? [];
      bases.push(edge);
      this.stackBases.set(key, bases);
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
    const thread = cardThread(card);
    return (
      (thread ? this.byThread.get(thread) : undefined) ??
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
const CLIPPED = /\b(PR|MR|pull request|merge request|merge) ([A-Za-z0-9_][\w.-]*\/[\w./-]*|(?:[A-Za-z0-9_][\w.-]*(?:\/[\w.-]+)*)?[#!]\d*)\.\.\.$/i;

const CUT_URL = /https?:\/\/[^\s/]+\/\S*?\/(?:-\/)?(pull|merge_requests)\/\d*\.\.\.$/i;
const NAMED_WORD = /\b(?:PR|MR|[Pp]ull request|[Mm]erge request) ([A-Za-z0-9_][\w.-]*(?:\/[A-Za-z0-9_][\w.-]*)+)([#!])(\d+)\b/g;
const TARGET_WORD = /\bhere:|(?<![\w-])merge(?![\w-]| requests?\b)/gi;
const NAMES_CHANGE = [CHANGE_URL, PR_WORD, NAMED_WORD, /(?<![\w-])merge\s+[\w./-]*[#!]\d+\b(?!$)/i, /\bhere:\s*<?https?:\/\/\S+[\s>]/i, /\[\[pr:[^[\]]+\]\]/];
const ASKS_FOR_CHANGE = /(?<![\w-])merge\s+(?:(?:PR|MR|pull request|merge request)\s+)?(?:\[|<?https?:|[\w./-]*[#!]\d)|\bhere:\s*(?:<|\[[^\]]*\]\()?https?:/i;
const CUT_END = /(?:\.\.[.?]|…)$/;
const namesChange = (text: string) => NAMES_CHANGE.some((re) => unquoted(text).replace(CUT_END, "").search(re) >= 0);

interface Clip {
  at: number;
  kind: string;
  part: string;
}

function clippedRef(text: string, own: Change | null, gate: boolean): Clip | null {
  const url = CUT_URL.exec(text);
  if (url) return { at: url.index, kind: url[1]?.toLowerCase() === "pull" ? "PR" : "MR", part: "link" };
  const m = CLIPPED.exec(text);
  const word = (m?.[1] ?? "").toLowerCase();
  const ref = (m?.[2] ?? "").toLowerCase();
  if (!m || (word === "merge" && (!gate || !ref.startsWith("#")))) return null;
  const mr = word === "merge" ? !!own?.mr : ref.includes("!") || (!ref.includes("#") && (word === "mr" || word === "merge request"));
  return { at: m.index, kind: mr ? "MR" : "PR", part: "number" };
}

const lostKind = (asked: string, own: Change | null) => (own?.mr || /\bmr\b|merge request/i.test(asked) ? "MR" : "PR");

/** Where a cut text last says what to merge or open without naming it. An earlier change may be a different one. */
function lostTarget(text: string, own: Change | null, gate: boolean): Clip | null {
  const last = [...text.matchAll(TARGET_WORD)].filter((m) => gate || (own && /^here/i.test(m[0]))).at(-1);
  const asked = last ? unquoted(text).slice(last.index) : "";
  return !last || namesChange(asked) ? null : { at: last.index, kind: lostKind(asked, own), part: "link" };
}

/** Where a cut request leaves out its change while the text or the card names one it may not mean. A text with no
 * request in it has lost all of it. */
function lostRequest(text: string, own: Change | null, request = requestText(trimCutQuote(text))): Clip | null {
  const lost = request === null
    ? !ASKS_FOR_CHANGE.test(text) && namesChange(text)
    : CUT_END.test(request) && !namesChange(request) && (!!own || namesChange(text));
  return lost ? { at: text.length, kind: lostKind(request ?? "", own), part: "link" } : null;
}

const clipOf = (card: CardChanges, own: Change | null, gate: boolean) =>
  card.textCut ? (clippedRef(card.text, own, gate) ?? lostTarget(card.text, own, gate) ?? (gate ? lostRequest(card.text, own) : null)) : null;

function tailClip(message: string, request: string, own: Change | null, gate: boolean): Clip | null {
  const clip = clippedRef(message, own, gate);
  if (clip || message.includes(ACTION_MARK)) return clip;
  return lostTarget(message.split("\n").at(-1) ?? "", own, gate) ?? (gate ? lostRequest(message, own, request) : null);
}

export interface Change {
  n: number;
  host?: string;
  repo?: string;
  short?: boolean;
  mr?: boolean;
  url?: string;
  tok?: string;
}

function namedChange(path: string, n: number, mr: boolean): Change {
  const [first = "", ...rest] = path.toLowerCase().split("/");
  const hosted = first.includes(".") && rest.length > 1;
  return { n, host: hosted ? first : undefined, repo: hosted ? rest.join("/") : path.toLowerCase(), tok: `${path}#${n}`, mr };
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
  const flat = (c: Change): Change | null => (c.host && !c.url ? { ...c, host: undefined, repo: `${c.host}/${c.repo}` } : null);
  const fa = flat(a);
  const fb = flat(b);
  return exact(a, b) || (!!fa && exact(fa, b)) || (!!fb && exact(a, fb));
}

function exact(a: Change, b: Change): boolean {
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

type CardChanges = Pick<PlacedCard, "kind" | "text"> & Partial<Pick<PlacedCard, "prUrl" | "repo" | "textCut" | "glanceText" | "glanceCut">>;

const ACTION_MARK = "**ACTION NEEDED:**";

const letters = (text: string) => plain(text).replace(/https?:\/\//g, "").replace(/[^\p{L}\p{N}]+/gu, "");

/** A card whose text is cut, with that line read again from the longer message behind it. A cut message with no marked
 * line may start with another line, so then the card stays as it is unless the two begin alike. */
function withFullLine<C extends CardChanges>(card: C): C {
  if (!card.textCut || !card.glanceText || card.glanceText === card.text) return card;
  const lines = card.glanceText.split(/\r?\n/);
  const marked = lines.findIndex((line) => line.includes(ACTION_MARK));
  const first = lines.findIndex((line) => line.trim());
  const line = lines[marked] ?? "";
  const asked = line.slice(line.indexOf(ACTION_MARK) + ACTION_MARK.length).trim();
  const text = asked || (lines[first] ?? "").trim();
  if (marked < 0 && card.glanceCut && !letters(text).startsWith(letters(card.text))) return card;
  const textCut = !!card.glanceCut && (asked ? marked : first) === lines.length - 1;
  return textCut && text.length <= card.text.length ? card : { ...card, text, textCut };
}

function wholeUrl(card: CardChanges): (u: string) => string | null {
  const known = safeUrl(card.prUrl);
  return (u) => {
    if (!cutAt(card.text, u)) return u;
    return known && known.toLowerCase() !== u.toLowerCase() && known.toLowerCase().startsWith(u.toLowerCase()) ? known : null;
  };
}

function changesIn(card: CardChanges, whole: (u: string) => string | null): Change[] {
  const found: Change[] = [];
  const own = safeUrl(card.prUrl) ? urlChange(card.prUrl ?? "") : null;
  const clip = clipOf(card, own, card.kind === "gate");
  const said = unquoted(clip ? card.text.slice(0, clip.at) : card.text).replace(REF_TOK, (all, kind: string, id: string) => {
    const m = kind === "pr" ? PR_TOK.exec(id.trim()) : null;
    if (m) found.push({ n: Number(m[2]), repo: m[1]?.toLowerCase(), short: !!m[1] && !m[1].includes("/"), tok: id.trim() });
    return " ".repeat(all.length);
  });
  for (const m of said.matchAll(new RegExp(CHANGE_URL, "g"))) {
    const u = whole(m[0]);
    const c = u ? urlChange(u) : null;
    if (c) found.push(c);
  }
  for (const m of said.matchAll(NAMED_WORD)) found.push(namedChange(m[1] ?? "", Number(m[3]), m[2] === "!"));
  for (const m of said.matchAll(PR_WORD)) found.push({ n: Number(m[1] ?? m[2]), mr: m[2] !== undefined });
  if (isMergeGate(card)) for (const m of said.matchAll(MERGE_WORD)) found.push({ n: Number(m[1]) });
  return found;
}

function mergeActionText(nodes: Inline[]): string {
  return nodes.map((node) => {
    if (node.t === "b" || node.t === "i") return mergeActionText(node.kids);
    if (node.t === "a") return ` ${node.href} `;
    if (node.t === "code") return /\bmerge\b/i.test(node.s) ? " " : node.s;
    if (node.t === "text") return node.s;
    const ref = node.kind === "pr" ? PR_TOK.exec(node.id) : null;
    return ref ? `[[pr:${ref[1] ?? ""}#${ref[2]}]]` : " ";
  }).join("");
}

function mergeAction(card: PlacedCard): string | null {
  const { text, textCut } = withFullLine(card);
  return textCut && ([CLIPPED, CUT_URL, REF_TOK_CUT].some((re) => re.test(text)) || lostTarget(text, null, true) || lostRequest(text, null)) ? null : text;
}

const MERGE_REF = /\b(merge|or|and)\s+(?:(PR|MR|pull request|merge request)\s+)?(?:(https?:\/\/\S+)|([\w.-]+(?:\/[\w.-]+)*)?([#!])(\d+)\b(?:\s+in\s+([\w.-]+(?:\/[\w.-]+)+))?)/gi;

export function mergeRowTarget(card: PlacedCard): Change | null {
  if (card.kind !== "gate") return null;
  const action = mergeAction(card);
  if (!action) return null;
  const line = actionOf(action).links[0] ?? action;
  const marked = mergeActionText(mdInline(unquoted(line)));
  const text = untok(marked);
  if (!/\bmerge\b/i.test(text)) return null;
  const direct = [...text.matchAll(MERGE_REF)].find((m) => m[1]?.toLowerCase() === "merge");
  const here = urlChange(hereUrl(action) ?? "");
  const own = card.prUrl ? urlChange(card.prUrl) : null;
  const mentioned = own && prRefs(action).some(([repo, n]) => repo === own.repo && n === own.n);
  const known = mentioned ? null : own;
  if (direct) {
    const rest = text.slice(direct.index + direct[0].length);
    const clause = rest.split(/\b(?:after|once|when|until|because|if)\b/i, 1)[0] ?? "";
    if (clause.match(MERGE_REF)) return null;
    const [, , type, url, path, sigil, digits, inRepo] = direct;
    if (url) return urlChange(url);
    const n = Number(digits);
    const mr = sigil === "!";
    if (type && /^m/i.test(type) !== mr) return null;
    const repo = path ?? inRepo?.replace(/\.+$/, "");
    const target = repo ? { ...namedChange(repo, n, mr), short: !repo.includes("/") } : type || mr ? { n, mr } : { n };
    const adjacent = urlChange(/^\s*\(?\s*(https?:\/\/\S+)/i.exec(rest)?.[1] ?? "");
    if (adjacent && here && !exact(adjacent, here)) return null;
    const link = here ?? adjacent ?? known;
    if (link) return same(target, link) ? link : null;
    return target;
  }
  if (here) return here;
  if (/\bmerge\s+(?:after|once|when|until|if)\b/i.test(text)) return null;
  const refs = changesIn({ ...card, text: marked, textCut: false }, wholeUrl(card));
  const one = refs.find((r) => r.url) ?? refs.find((r) => r.repo) ?? refs[0];
  if (!one) return known;
  if (!refs.every((r) => exact(r, one))) return null;
  return known && same(known, one) ? known : one;
}

export function tilePr(card: CardChanges, request?: string): TilePr | null {
  card = withFullLine(card);
  const known = safeUrl(card.prUrl);
  const own = known ? urlChange(known) : null;
  const whole = wholeUrl(card);
  const at = hereUrl(card.text);
  const here = at ? CHANGE_URL.exec(at)?.[0] : undefined;
  const hereUrlWhole = here ? whole(here) : null;
  const target = hereUrlWhole && isMergeGate(card) ? urlChange(hereUrlWhole) : null;
  if (target) return pillOf(target);
  const found = changesIn(card, whole);
  const one = found.find((c) => c.url) ?? found.find((c) => c.tok && c.repo) ?? found.find((c) => c.tok) ?? found.find((c) => c.mr !== undefined) ?? found[0];
  if (!one) {
    if (own) return pillOf(own);
    return request ? tilePr({ ...card, text: request, textCut: false }) : null;
  }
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

function optionPair(lines: string[], options: string[], limit: number) {
  if (lines.length !== 2 || options.length !== 2) return null;
  const meanings: string[] = [];
  for (const [i, line] of lines.entries()) {
    const part = /^- "([^"]{1,16})": (\S.*)$/.exec(line);
    if (!part?.[2] || part[1] !== options[i] || part[2].length > limit || /[\[\]*`<>]|https?:|(?:\.\.\.|…)$/.test(part[2]) || plain(part[2]) !== part[2]) return null;
    meanings.push(part[2]);
  }
  return meanings;
}

const REVIEW_PROMPT = /^decide each open review finding: (?:(?:reply )?"fix it" or "ship as is"|fix it, or ship as is(?:\. Reply "fix it" or "ship as is")?)(?:, here: (https:\/\/\S+))?$/i;

export function reviewChoices(card: PlacedCard, target?: string | null) {
  if (!card.glanceText || card.kind !== "gate" || card.ask || card.prUrl || card.exception || card.loosePr || card.escalation || card.run || card.flow) return null;
  const { text, options, glanceText } = card;
  if (options[0] !== "fix it" || options[1] !== "ship as is" || glanceText.length > ACT_MAX + 3) return null;
  const action = REVIEW_PROMPT.exec(text);
  const issue = issueTarget(card, []);
  if (!action || !issue || (target !== undefined && target !== `issue ${issue}`)) return null;
  if (action[1] && !decisionSource(text, { href: action[1], text: "" }, `issue ${issue}`)?.issue) return null;
  const [head, ask, yes, no, ...rest] = glanceText.split(/\r?\n/);
  if (head !== `**ACTION NEEDED:** ${text}` || !ask || !yes || !no || rest[0]?.trim()) return null;
  if (rest.some((s) => /^\s*(?:\*\*Decide:|[-*] "(?:fix it|ship as is)")/i.test(s))) return null;
  const raw = /^\*\*Decide:\*\* (\S.{1,159}\?)$/.exec(ask)?.[1];
  if (!raw) return null;
  const suffix = ` for [[issue:${issue}]]?`;
  const question = raw.endsWith(suffix) ? raw.slice(0, -suffix.length) + "?" : raw;
  if (question === "?" || /[\[\]*`<>#]|https?:/.test(question) || plain(question) !== question) return null;
  const meanings = optionPair([yes, no], options, 116);
  return meanings ? { question, issue, meanings, labels: meanings } : null;
}

export function choiceMeanings(card: Pick<PlacedCard, "text" | "options" | "textCut">, note: string, target: string | null) {
  const { text, options } = card;
  if (options.length !== 2 || options[0] === options[1] || text.length > ACT_MAX || card.textCut) return null;
  const lines = text.trim().split(/\r?\n/);
  const pair = lines.slice(-2);
  if (lines.length < 3 || lines.slice(0, -2).some((l) => /^\s*[-*]\s/.test(l))) return null;
  const meanings = optionPair(pair, options, 48);
  if (!meanings) return null;
  const tail = " " + pair.join(" ");
  const labels = meanings.map((meaning, i) => {
    const to = /^lands PR #(\d+) on ([\w/.-]+)$/.exec(meaning);
    if (to && target?.startsWith("PR ") && target.endsWith(`#${to[1]}`) && options[i] === "merge") return `#${to[1]} → ${to[2]}`;
    return meaning;
  });
  return { meanings, labels, note: note.endsWith(tail) ? note.slice(0, -tail.length) : note };
}

export function decisionNote(card: PlacedCard, ask: Ask, target: string, text: string): string {
  const merge = /^Merge PR ((?:[^\s#]+\/[^\s#]+)?#\d+) at (?:head )?([0-9a-f]{7,40})(?:: reply ["“]merge["”]\.?|\?(?: (.+))?)$/i.exec(text);
  if (merge && isMergeGate(card) && target.startsWith("PR ") && card.options.includes("merge")) {
    const [, pr, sha, after] = merge;
    if (pr?.startsWith("#") ? target.endsWith(pr) : target === `PR ${pr}`) {
      return after ? `Head ${sha} · ${after}` : `Head ${sha}`;
    }
  }
  if (isFail(card) && /^Retry,? or drop the ticket\?$/i.test(text) && card.options.includes("retry") && card.options.includes("drop")) {
    const why = card.cause || ask.detail.split(/ - ["“]retry["”]:/i)[0]?.trim();
    if (why) return why;
  }
  const choices = /^(.+): reply ["“]([^"”]+)["”] or ["“]([^"”]+)["”][.]?$/.exec(text);
  if (choices && card.options.length === 2 && card.options[0] === choices[2] && card.options[1] === choices[3]) return choices[1]!;
  return text;
}

export function glanceRequest(card: PlacedCard) {
  if (card.exception || card.loosePr || card.escalation || card.kind === "report") return null;
  const completeAction = !card.ask && card.glanceText && card.glanceCut && !card.textCut && cutsMarkedAction(card.glanceText.slice(0, -3), card.text);
  if (completeAction) card = { ...card, glanceText: null, glanceCut: false };
  const source = card.ask || card.glanceText || card.text;
  const preview = !card.ask && (card.glanceText ? card.glanceCut : card.textCut) ? trimCutQuote(source) : source;
  const selected = requestText(preview) ?? (completeAction ? card.text : card.ask);
  const raw = selected || (preview !== card.text ? preview.split("\n")[0] : null);
  if (!raw) return null;
  const parsed = selected ? parseAsk({ ...card, text: raw }, true, false) : null;
  const text = parsed ? [parsed.ask, parsed.detail].filter(Boolean).join(" ") : tidy(raw);
  return text ? { raw, text, context: card } : null;
}

export function evidenceRefs(card: PlacedCard, request: string): string {
  return (card.text.match(REF_TOK) ?? []).filter((ref) => !request.includes(ref)).join(" ");
}

export interface Decision {
  text: string;
  pre: string;
  post: string;
  sure: boolean;
  target: string | null;
  url: string | null;
  change: boolean;
  step: string | null;
}

const PLAIN_HOSTS = new Set(["github.com", "gitlab.com"]);

function changeName(c: Change, home: string): string {
  const f = c.url ? forgeLabel(c.url) : c.mr ? GITLAB : GITHUB;
  if (c.url && c.repo) {
    const where = c.host && !PLAIN_HOSTS.has(c.host) ? `${c.host}/${c.repo}` : c.repo;
    return `${f.change} ${where}${f.sigil}${c.n}`;
  }
  if (c.tok && c.repo) {
    const full = c.short && home.toLowerCase().split("/").pop() === c.repo ? home : c.host && !PLAIN_HOSTS.has(c.host) ? `${c.host}/${c.repo}` : c.repo;
    return `${f.change} ${full}${f.sigil}${c.n}`;
  }
  return `${f.change} ${f.sigil}${c.n}`;
}

const qualified = (c: Change) => !!(c.url || (c.tok && c.repo));

function candidates(found: Change[], home: string): string[] {
  const named = found.filter(qualified);
  const loose = found.filter((c) => !qualified(c) && !named.some((q) => same(c, q)));
  const kept = [...named, ...loose];
  const names = [...new Set(kept.map((c) => changeName(c, home)))];
  return names.length === 1 && kept.some((c) => !same(c, kept[0] ?? c)) ? [names[0] ?? "", names[0] ?? ""] : names;
}

interface IssueWorker {
  thread?: string | null;
  issue?: string | null;
  pr?: { url?: string | null } | null;
  otherPrs?: { url?: string | null }[];
  step?: { n?: number; of?: number } | null;
}

type TreeHolder = TreeTicket & { workers?: IssueWorker[]; progress?: { of?: number } | null };

const ISSUE_KEY = /^[A-Z][A-Z0-9_]*-\d+$/;

function issueTarget(card: Pick<PlacedCard, "label" | "flow" | "ticket" | "worker"> & Partial<Pick<PlacedCard, "repo">>, tree: readonly JsonValue[]): string | null {
  if (card.flow) return `${card.flow.repo}#${card.flow.number}`;
  const t = ticketOf(card, tree) as TreeHolder | null;
  const thread = card.worker?.thread;
  const mine = thread ? t?.workers?.find((w) => w.thread === thread)?.issue : null;
  const issue = mine || t?.issue || t?.liveIssue;
  if (issue) return issue;
  const key = tileKey(card.label);
  const repo = typeof card.repo === "string" ? card.repo : "";
  if (key && repo && repo.toLowerCase().split("/").pop() === key.repo.toLowerCase()) return `${repo}${key.num}`;
  const label = card.label?.trim() ?? "";
  return ISSUE_KEY.test(label) || /^[\w.-]+(?:\/[\w.-]+)+#\d+$/.test(label) ? label : null;
}

const ISSUE_URL = /(https?):\/\/([^\s/]+)\/([^\s]+?)\/(-\/)?issues\/(\d+)/g;
const JIRA_URL = /(https?):\/\/([^\s/]+)((?:\/[^\s/]+)*?)\/browse\/([A-Za-z][A-Za-z0-9_]*-\d+)\b/g;
const PLAIN_REF = /(?<![\w./#-])([A-Za-z0-9_][\w.-]*(?:\/[A-Za-z0-9_][\w.-]*)+)#(\d+)\b/g;

function issueRefs(text: string): string[] {
  const out: string[] = [];
  let rest = unquoted(text).replace(REF_TOK, (all, kind: string, id: string) => {
    if (kind === "issue") out.push(id.trim());
    return " ".repeat(all.length);
  });
  rest = rest.replace(ISSUE_URL, (all, scheme: string, host: string, path: string, lab: string | undefined, n: string) => {
    const h = host.toLowerCase();
    const plain = scheme.toLowerCase() === "https" && !h.includes(":");
    out.push(h === "github.com" ? `${path}#${n}` : lab && !plain ? `${scheme.toLowerCase()}://${h}/${path}/-/issues/${n}` : `${h}/${path}#${n}`);
    return " ".repeat(all.length);
  });
  rest = rest.replace(JIRA_URL, (all, scheme: string, host: string, prefix: string, key: string) => {
    const h = host.toLowerCase();
    const k = key.toUpperCase();
    out.push(scheme.toLowerCase() === "https" && !h.includes(":") && !prefix ? `${h}/${k}` : `${scheme.toLowerCase()}://${h}${prefix}/browse/${k}`);
    return " ".repeat(all.length);
  });
  rest = rest.replace(new RegExp(CHANGE_URL, "g"), (all) => " ".repeat(all.length)).replace(NAMED_WORD, (all) => " ".repeat(all.length));
  for (const m of rest.matchAll(PLAIN_REF)) out.push(`${m[1]}#${m[2]}`);
  return out.filter((r) => /\/.+#\d+$/.test(r) || JIRA_KEY.test(r) || /^https?:\/\//.test(r));
}

const JIRA_KEY = /(?:^|\/)([A-Z][A-Z0-9_]*-\d+)$/;

function sameIssue(a: string, b: string): boolean {
  if (ISSUE_KEY.test(a) || ISSUE_KEY.test(b)) return JIRA_KEY.exec(a)?.[1] === JIRA_KEY.exec(b)?.[1];
  return a.toLowerCase() === b.toLowerCase();
}

export function decisionSource(text: string, link: AskLink, target: string) {
  const { href } = link;
  if (!href.startsWith("https://") || !URL.canParse(href) || cutAt(text, href) || hereUrl(text) !== href) return null;
  const url = new URL(href);
  if (url.username || url.password || href.includes("\\") || !text.trimEnd().endsWith(href)) return null;
  const at = issueRefs(url.origin + url.pathname);
  if (at.length) {
    if (at.length !== 1 || !/\/(issues\/\d+|browse\/[A-Z][A-Z0-9_]*-\d+)\/?$/.test(url.pathname)) return null;
    return target.toLowerCase() === ("issue " + at[0]).toLowerCase() ? { href, issue: true, label: target } : null;
  }
  return link.text === "Open link" ? { href, issue: false, label: url.host } : null;
}

export function stepOf(card: Pick<PlacedCard, "ticket" | "worker"> & Partial<Pick<PlacedCard, "prUrl">>, tree: readonly JsonValue[]): string | null {
  const t = ticketOf(card, tree) as TreeHolder | null;
  const workers = t?.workers ?? [];
  const thread = card.worker?.thread;
  const own = !thread && safeUrl(card.prUrl) ? urlChange(card.prUrl ?? "") : null;
  const holds = (w: IssueWorker) => [w.pr, ...(w.otherPrs ?? [])].some((p) => { const c = safeUrl(p?.url) ? urlChange(p?.url ?? "") : null; return !!c && !!own && same(c, own); });
  const held = own ? workers.filter(holds) : [];
  const worker = thread ? workers.find((w) => w.thread === thread) : held.length === 1 ? held[0] : undefined;
  const n = worker?.step?.n;
  if (!n) return null;
  const of = Math.max(n, t?.progress?.of ?? 0, ...workers.map((w) => w.step?.of ?? 0));
  return of > 1 ? `Step ${n} of ${of}` : null;
}

interface PrHolder {
  pr?: { url?: string | null } | null;
  otherPrs?: { url?: string | null }[];
}

function ticketPrs(card: Pick<PlacedCard, "ticket">, tree: readonly JsonValue[]): Change[] {
  const t = ticketOf(card, tree) as (TreeTicket & PrHolder & { workers?: PrHolder[] }) | null;
  if (!t) return [];
  const held = [t, ...(t.workers ?? [])].flatMap((w) => [w.pr, ...(w.otherPrs ?? [])]);
  const out: Change[] = [];
  for (const p of held) {
    const c = safeUrl(p?.url) ? urlChange(p?.url ?? "") : null;
    if (c && !out.some((o) => same(o, c))) out.push(c);
  }
  return out;
}

function repoChange(repo: string, n: number, mr: boolean): Change {
  const [host = "", ...path] = repo.toLowerCase().split("/");
  return path.length > 1 ? { n, host, repo: path.join("/"), mr } : { n, repo: repo.toLowerCase(), mr };
}

export function decisionOf(
  card: Pick<PlacedCard, "kind" | "text" | "label" | "flow" | "ticket" | "worker"> & Partial<Pick<PlacedCard, "prUrl" | "repo" | "options" | "loosePr" | "exception" | "textCut" | "glanceText" | "glanceCut">>,
  pill: TilePr | null,
  tree: readonly JsonValue[],
  boardUrl: string | null = null,
  request: string | null = null,
): Decision {
  card = withFullLine(card);
  const merge = isMergeGate(card);
  const step = stepOf(card, tree);
  const home = homeOf(card.repo, card.label);
  const full = typeof card.repo === "string" ? card.repo : home;
  const unclear = (text: string): Decision => ({ text, pre: text, post: "", sure: false, target: null, url: null, change: false, step });
  const said = (target: string, url: string | null = null, change = true): Decision => {
    const [pre, post] = merge ? ["Merge ", "?"] : card.flow ? ["Launch ", "?"] : card.kind === "report" ? ["About ", ""] : ["Your call on ", ""];
    return { text: pre + target + post, pre, post, sure: true, target, url, change, step };
  };
  if (card.exception) {
    const scope = card.exception.scope;
    return said(scope.kind === "githubPush" ? scope.repo : plainWithUrls(scope.target), null, false);
  }
  if (card.loosePr) {
    const url = safeUrl(card.prUrl);
    const mr = !!url && /\/-\/merge_requests\/\d+/.test(url);
    const f = mr ? GITLAB : GITHUB;
    return said(`${f.change} ${card.loosePr.repo}${f.sigil}${card.loosePr.number}`, url);
  }
  const either = (all: string[]) => {
    const names = [...new Set(all)];
    return names.length > 1 ? unclear(`Which one: ${names.slice(0, -1).join(", ")} or ${names.at(-1)}?`) : unclear(`Which ${names[0] ?? "change"}? More than one has that name.`);
  };
  const choices = [...(card.options ?? []), ...(request ? [request] : [])];
  const asked = choices.flatMap((text) => changesIn({ ...card, text, textCut: false }, (u) => u));
  const pick = (c: Change, target: string, url: string | null): Decision => {
    const odd = asked.filter((o) => !same(o, c));
    return odd.length ? either([...new Set([target, ...candidates(odd, full)])]) : said(target, url);
  };
  const own = safeUrl(card.prUrl) ? urlChange(card.prUrl ?? "") : null;
  const gate = card.kind === "gate";
  const clip = clipOf(card, own, gate) ?? (request && card.glanceText && card.glanceCut ? tailClip(card.glanceText, request, own, gate) : null);
  if (clip) return unclear(`Which ${clip.kind}? Its ${clip.part} may be cut short.`);
  const at = pill?.url ? urlChange(pill.url) : null;
  if (at) return (request || merge) && own && !same(at, own) ? either([changeName(at, full), changeName(own, full)]) : pick(at, changeName(at, full), at.url ?? null);
  const board = boardUrl ? urlChange(boardUrl) : null;
  const linkOf = (exact: Change) => (board && same(board, exact) ? (board.url ?? null) : null);
  if (pill) {
    const mr = pill.refs.some((r) => r.mr);
    const f = mr ? GITLAB : GITHUB;
    const named = pill.refs.find((r) => r.tok && r.repo);
    const bare: Change = named ?? { n: pill.n, mr };
    if (own && !same(own, bare) && (request || merge || !named)) return either([changeName(bare, full), changeName(own, full)]);
    const held = ticketPrs(card, tree).filter((c) => same(c, bare) && !!c.mr === mr);
    if (held.length > 1) return either(held.map((c) => changeName(c, full)));
    if (held[0]) return pick(held[0], changeName(held[0], full), held[0].url ?? null);
    if (own && same(own, bare)) return pick(own, changeName(own, full), own.url ?? null);
    if (named) {
      const homed = !named.short || (home.includes("/") && home.toLowerCase().split("/").pop() === named.repo);
      if (homed) {
        const repo = named.short ? home : (named.repo ?? "");
        return pick(named.short ? { ...repoChange(repo, named.n, mr), tok: named.tok } : named, changeName(named, full), linkOf(repoChange(repo, named.n, mr)));
      }
      return board ? pick(board, changeName(board, full), board.url ?? null) : unclear(`Which repository has ${changeName(named, full)}?`);
    }
    const repo = typeof card.repo === "string" ? card.repo.trim() : "";
    if (repo.includes("/")) return pick(repoChange(repo, pill.n, mr), `${f.change} ${repo}${f.sigil}${pill.n}`, linkOf(repoChange(repo, pill.n, mr)));
    return unclear(`${merge ? "Merge" : "Which repository has"} ${f.change} ${f.sigil}${pill.n}${merge ? " from which repository" : ""}?`);
  }
  const told = [card.text, ...choices];
  const found = told.flatMap((text, i) => changesIn({ ...card, text, textCut: !i && card.textCut }, i ? (u) => u : wholeUrl(card)));
  const names = candidates(found, full);
  if (names.length > 1) return either(names);
  const owned = (c: Change) => !!c.url || (!!c.tok && !!c.repo && (!c.short || (home.includes("/") && home.toLowerCase().split("/").pop() === c.repo)));
  if (names[0]) return found.some(owned) ? said(names[0], found.find((c) => c.url)?.url ?? null) : unclear(`Which repository has ${names[0]}?`);
  const issue = issueTarget(card, tree);
  const others = [...new Set(told.flatMap(issueRefs).filter((r) => !issue || !sameIssue(r, issue)))];
  if (others.length > 1 || (others[0] && issue)) return either([...(issue ? [`issue ${issue}`] : []), ...others]);
  if (others[0]) return said(others[0], null, false);
  if (issue) return said(`issue ${issue}`, null, false);
  const key = tileKey(card.label);
  return unclear(key ? `Which repository has issue ${key.repo}${key.num}?` : "No target named.");
}
