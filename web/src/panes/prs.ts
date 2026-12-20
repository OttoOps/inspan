import type { PlacedCard } from "../api/generated/PlacedCard";
import type { MarkState } from "./Mark";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { changeNum, forgeLabel } from "../forge";
import { isMergeGate, mergeTarget, refKey, safeUrl, shortRef } from "./needs";
import { AD_HOC, ownState, tixKey, titleOf, workerState, type Dispatch, type Ticket, type TreePr, type TreeWorker } from "./tickets";

type PrMark = MarkState;
export type StationKind = "gate" | "blocked" | "ready" | "review" | "running" | "paused" | "remaining" | "merged" | "done";

export const PR_KIND: Readonly<Record<string, [StationKind, PrMark, string]>> = {
  merged: ["merged", "pr-merged", "merged"],
  closed: ["remaining", "pr-closed", "closed"],
  queued: ["ready", "pr-green", "queued"],
  ready: ["ready", "pr-green", "ready"],
  failing: ["blocked", "alert", "failing"],
  checksFailing: ["blocked", "alert", "CI failing"],
  conflict: ["blocked", "alert", "conflict"],
  changes: ["blocked", "alert", "changes"],
  draft: ["review", "pr-review", "draft"],
  checksPending: ["review", "pr-review", "CI running"],
  behind: ["review", "pr-review", "behind"],
  review: ["review", "pr-review", "in review"],
  open: ["review", "pr-review", "open"],
};

const WORDS: Record<string, string> = { fail: "failed", run: "running", launch: "launching", wait: "waiting", idle: "idle", pause: "paused" };

const PR_STATES = new Set(["open", "queued", "merged", "closed"]);
const MERGEABLE = new Set(["CLEAN", "HAS_HOOKS", "UNSTABLE"]);
const HELD_REVIEW = new Set(["CHANGES_REQUESTED", "REVIEW_REQUIRED"]);

export interface LivePr extends TreePr {
  url: string;
  number: number;
}

export function livePr(pr: TreePr | null | undefined): LivePr | null {
  return pr && safeUrl(pr.url) && pr.number ? (pr as LivePr) : null;
}

export function prState(pr: TreePr): string {
  const s = (pr.state || "open").toLowerCase();
  return PR_STATES.has(s) ? s : "open";
}

export function prExec(pr: TreePr): "pr-green" | "pr-review" | "alert" | null {
  if (!safeUrl(pr.url)) return null;
  const st = prState(pr);
  if (st === "queued") return "pr-green";
  const r = st === "open" ? pr.readiness : null;
  if (!r) return null;
  if (r.checks === "failing" && r.reviewDecision === "APPROVED") return "alert";
  const green =
    !r.isDraft &&
    (r.checks === "passing" || r.checks == null) &&
    MERGEABLE.has(r.mergeStateStatus ?? "") &&
    !HELD_REVIEW.has(r.reviewDecision ?? "");
  return green ? "pr-green" : "pr-review";
}

export function prVerdict(pr: TreePr): string {
  if (pr.verdict && PR_KIND[pr.verdict]) return pr.verdict;
  const st = prState(pr);
  if (st !== "open") return st;
  const exec = prExec(pr);
  if (!exec) return "open";
  return exec === "pr-green" ? "ready" : exec === "alert" ? "failing" : "review";
}

export function prRepo(pr: TreePr): string {
  return prRepoName(pr).toLowerCase();
}

export function prRepoName(pr: TreePr): string {
  const m = /^https?:\/\/[^\s/]+\/([^\s]+?)\/(?:-\/)?(?:pull|merge_requests)\/\d+/.exec(pr.url ?? "");
  return pr.repository || (m?.[1] ?? "");
}

export function ticketRepo(t: Ticket): string {
  const m = /^([^\s#]+\/[^\s#]+)#\d+$/.exec(t.issue ?? "") ?? /^https?:\/\/[^\s/]+\/([^\s]+?)\/(?:-\/)?issues\/\d+/.exec(t.issue ?? "");
  return (m?.[1] || t.repo || "").toLowerCase();
}

export function prNumIn(pr: TreePr & { number: number | string }, t: Ticket | null): string {
  const repo = prRepoName(pr);
  return !repo || (t && !(t.loose && !t.issue) && repo.toLowerCase() === ticketRepo(t)) ? changeNum(pr) : `${repo}${changeNum(pr)}`;
}

export function prRefIn(pr: TreePr & { number: number | string }, t: Ticket | null): string {
  return `${forgeLabel(pr.url).change} ${prNumIn(pr, t)}`;
}

function hostRefs(text: string): [string, string, number][] {
  return [...text.matchAll(/https?:\/\/([^\s/]+)\/([^\s]+?)\/(?:-\/)?(?:pull|merge_requests)\/(\d+)/g)].map((m) => [
    (m[1] ?? "").toLowerCase().replace(/^www\.github\.com$/, "github.com"),
    (m[2] ?? "").toLowerCase(),
    Number(m[3]),
  ]);
}

export function gateFor(pr: LivePr, t: Ticket | null, cards: readonly PlacedCard[]): PlacedCard | null {
  const re = new RegExp(`#${pr.number}\\b`);
  const repo = prRepo(pr);
  const host = hostRefs(pr.url)[0]?.[0] ?? "";
  const mine = (c: PlacedCard) => {
    const at = mergeTarget(c);
    const named = /\bmerge (?:PR |MR )?[#!](\d+)\b/i.exec(c.text);
    const num = named ? Number(named[1]) : at?.number;
    const aim = c.prUrl ?? (at?.url && hostRefs(at.url)[0]?.[2] === num ? at.url : null);
    const refs = hostRefs(aim ?? "");
    return refs.length ? refs.some(([h, r, n]) => n === pr.number && (!repo || r === repo) && (!host || h === host)) : num !== undefined ? num === pr.number : re.test(c.text);
  };
  return cards.find((c) => isMergeGate(c) && (!t || !c.ticket || c.ticket === t.thread) && mine(c)) ?? null;
}

export interface Station {
  kind: StationKind;
  mark: PrMark;
  word: string;
  card: PlacedCard | null;
}

function stationOf(w: TreeWorker | null, pr: LivePr | null, t: Ticket, cards: readonly PlacedCard[]): Station {
  if (pr) {
    const v = prVerdict(pr);
    const [kind, mark, word] = PR_KIND[v] ?? PR_KIND.open ?? ["review", "pr-review", "open"];
    const gate = v !== "merged" && v !== "closed" ? gateFor(pr, t, cards) : null;
    return gate ? { kind: "gate", mark, word, card: gate } : { kind, mark, word, card: null };
  }
  if (!w || w.done) return { kind: "done", mark: "done", word: "done", card: null };
  const st = workerState(w, cards);
  if (st === "pause") return { kind: "paused", mark: "pause", word: "paused", card: null };
  if (st === "need") {
    const live = cards.filter((c) => c.kind === "gate" && !c.resolved);
    const card = live.find((c) => !!w.thread && c.worker?.thread === w.thread) ?? live.find((c) => !!t.thread && c.ticket === t.thread) ?? null;
    return { kind: "gate", mark: "need", word: "needs you", card };
  }
  if (st === "fail") return { kind: "blocked", mark: "fail", word: "failed", card: null };
  if (st === "run") return { kind: "running", mark: "run", word: "building", card: null };
  return { kind: "remaining", mark: st === "done" ? "idle" : st, word: WORDS[st] ?? st, card: null };
}

export function stepText(w: TreeWorker | null, of: number): string {
  const st = w?.step;
  return st?.n ? `Step ${st.n}/${of || st.of || st.n}` : "";
}

export function routeOf(t: Ticket): { of: number; merged: number; step: number } | null {
  const ws = t.workers ?? [];
  const prog = t.progress ?? null;
  if (!prog && ws.length < 2) return null;
  const of = Math.max(prog?.of ?? 0, ws.length);
  const top = ws.reduce((m, w) => Math.max(m, w.step?.n ?? 0), 0) || ws.length;
  const merged = prog ? (prog.merged ?? 0) : ws.filter((w) => w.pr && prVerdict(w.pr) === "merged").length;
  return { of, merged, step: prog?.step ? prog.step : Math.min(top, of) };
}

export interface PrRow {
  key: string;
  t: Ticket;
  w: TreeWorker | null;
  pr: LivePr | null;
  s: Station;
  of: number;
  merged: boolean;
  closed: boolean;
  at: number;
}

export interface LoosePr extends TreePr {
  thread?: string | null;
  threadLink?: string | null;
  threadTitle?: string | null;
  issue?: string | null;
  issueRef?: string | null;
  issueTitle?: string | null;
  at?: string | null;
}

export function loosePrs(raw: readonly JsonValue[] | undefined): LoosePr[] {
  return (raw ?? []).filter((v): v is JsonValue & object => v !== null && typeof v === "object" && !Array.isArray(v)).map((v) => v as unknown as LoosePr);
}

function looseTicket(p: LoosePr, tickets: readonly Ticket[]): Ticket {
  const ref = p.issueRef ?? p.issue ?? null;
  const byIssue = ref ? tickets.find((t) => !t.done && t.issue && refKey(t.issue) === refKey(ref)) : undefined;
  const known = byIssue ?? (p.thread ? tickets.find((t) => !t.done && !t.issue && t.thread === p.thread) : undefined);
  if (known) return known;
  const title = p.issueTitle || p.threadTitle || p.title || null;
  return { label: ref ? shortRef(ref) : `#${p.number ?? ""}`, issue: ref, repo: prRepo(p), title, humanTitle: title, pr: p, upAt: p.at ?? null, workers: [], loose: true };
}

const RANK: Record<StationKind, number> = { gate: 0, blocked: 1, ready: 2, review: 3, running: 4, paused: 5, remaining: 6, merged: 7, done: 8 };

export function prIdentity(url: string): string {
  const m = /^https?:\/\/(?:www\.)?([^\s/]+)\/([^\s?#]+?)\/(?:-\/)?(pull|merge_requests)\/(\d+)(?:[/?#]|$)/i.exec(url.trim());
  return (m ? `pr:${m[1]}/${m[2]}/${m[3]}/${m[4]}` : `pr:${url}`).toLowerCase();
}

export function prRows(tickets: readonly Ticket[], cards: readonly PlacedCard[], loose: readonly LoosePr[] = []): PrRow[] {
  const rows: PrRow[] = [];
  const seen = new Set<string>();
  for (const t of tickets) {
    if (t.done) continue;
    const of = t.progress?.of ?? 0;
    for (const x of [...(t.workers ?? []), t]) {
      const w = x === t ? null : x;
      const prs = [x.pr, ...(x.otherPrs ?? [])].map(livePr).filter((p): p is LivePr => p !== null);
      const shut = (pr: LivePr) => ["merged", "closed"].includes(prVerdict(pr));
      const running = !!w && !w.done && !!w.thread && ownState(w.status) === "run";
      const wip = running && prs.every(shut) && (!prs.length || w.prTracked !== true);
      for (const pr of [...prs, ...(wip ? [null] : [])]) {
        const key = pr ? `pr:${pr.url}` : `w:${w?.thread ?? ""}`;
        const id = pr ? prIdentity(pr.url) : key.toLowerCase();
        if (seen.has(id)) continue;
        seen.add(id);
        const verdict = pr ? prVerdict(pr) : null;
        rows.push({
          key,
          t,
          w,
          pr,
          s: stationOf(w, pr, t, cards),
          of,
          merged: verdict === "merged",
          closed: verdict === "closed",
          at: Date.parse((w ?? t).upAt ?? "") || 0,
        });
      }
    }
  }
  for (const p of loose) {
    const pr = livePr(p);
    if (!pr || seen.has(prIdentity(pr.url))) continue;
    seen.add(prIdentity(pr.url));
    const key = `pr:${pr.url}`;
    const t = looseTicket(p, tickets);
    const verdict = prVerdict(pr);
    rows.push({ key, t, w: null, pr, s: stationOf(null, pr, t, cards), of: 0, merged: verdict === "merged", closed: verdict === "closed", at: Date.parse(p.at ?? "") || 0 });
  }
  return rows.sort((a, b) => RANK[a.s.kind] - RANK[b.s.kind] || b.at - a.at);
}

export function prTitle(r: PrRow): string {
  const w = r.w;
  return (w && (w.humanTitle || w.issueTitle)) || titleOf(r.t) || (w ? shortLabel(w, r.t) : r.t.label);
}

export function shortLabel(w: TreeWorker, t: Ticket): string {
  const l = w.label ?? "";
  if (t.label && l.startsWith(`${t.label} `)) return l.slice(t.label.length + 1);
  const n = /#(\d+)$/.exec(t.label);
  return n && l.startsWith(`#${n[1]} `) ? l.slice((n[1] ?? "").length + 2) : l;
}

export const prKey = (t: Ticket) => (t.issue ? shortRef(t.issue) : t.label);

export function prParent(r: PrRow): string {
  return [prKey(r.t), stepText(r.w, r.of)].filter(Boolean).join(" · ");
}

export function prBadge(r: PrRow): string {
  return r.pr ? prRefIn(r.pr, r.t) : `WIP ${stepText(r.w, r.of).replace("Step ", "") || "branch"}`;
}

export function prKeys(rows: readonly PrRow[]): string {
  return rows.map((r) => `${r.pr ? prRefIn(r.pr, r.t) : "WIP"} (${prKey(r.t)})`).join(", ");
}

export function prTally(rows: readonly PrRow[], open = false): string {
  const c = new Map<string, number>();
  if (!open) for (const r of rows) c.set(r.s.word, (c.get(r.s.word) ?? 0) + 1);
  const n = rows.length;
  return [`${n} ${n === 1 ? "PR" : "PRs"}`, ...[...c].map(([w, k]) => (n === 1 ? "" : `${k} `) + w.toLowerCase())].join(" · ");
}

export type PrFilter = "active" | "merged" | "all";
export const PR_FILTERS: readonly PrFilter[] = ["active", "merged", "all"];

export interface PrGroup {
  id: string;
  name: string;
  kind: string;
  sub: string;
  rows: PrRow[];
  attention: boolean;
  quiet: boolean;
}

export function prGroups(rows: readonly PrRow[], d: Dispatch, order: Dispatch = d): PrGroup[] {
  const at = new Map(order.groups.map((g, i) => [g.id, i]));
  d.groups.forEach((g, i) => {
    if (!at.has(g.id)) at.set(g.id, order.groups.length + i);
  });
  const byId = new Map<string, PrGroup>();
  for (const r of rows) {
    const id = (!r.t.loose && d.groupOf.get(tixKey(r.t))) || AD_HOC;
    let g = byId.get(id);
    if (!g) {
      const src = d.groups.find((x) => x.id === id);
      g = { id, name: src ? src.name : "Standalone", kind: src ? src.kind : AD_HOC, sub: src ? src.sub : "", rows: [], attention: false, quiet: false };
      byId.set(id, g);
    }
    g.rows.push(r);
  }
  const rank = (g: PrGroup) => at.get(g.id) ?? d.groups.length;
  const groups = [...byId.values()].sort((a, b) => rank(a) - rank(b));
  for (const g of groups) {
    g.attention = g.rows.some((r) => r.s.kind === "gate" || r.s.kind === "blocked");
    g.quiet = !g.attention && g.rows.every((r) => r.pr) && (g.rows.length === 1 || g.rows.every((r) => r.pr && prVerdict(r.pr) === "draft"));
  }
  return groups;
}

export interface PrView {
  all: PrRow[];
  active: PrRow[];
  merged: PrRow[];
  shown: PrRow[];
  groups: PrGroup[];
  counts: Record<PrFilter, number>;
  total: number;
  gates: number;
}

export interface PrViewOptions {
  keep?: (r: PrRow) => boolean;
  order?: Dispatch;
  loose?: readonly LoosePr[];
}

const pick = (rows: readonly PrRow[], mode: PrFilter) =>
  mode === "active" ? rows.filter((r) => !r.merged && !r.closed) : mode === "merged" ? rows.filter((r) => r.merged) : [...rows];

export function prView(d: Dispatch, cards: readonly PlacedCard[], mode: PrFilter, opts: PrViewOptions = {}): PrView {
  const every = prRows(d.tickets, cards, opts.loose);
  const all = opts.keep ? every.filter(opts.keep) : every;
  const active = pick(all, "active");
  const merged = pick(all, "merged").sort((a, b) => b.at - a.at);
  const shown = mode === "active" ? active : mode === "merged" ? merged : all;
  return {
    all,
    active,
    merged,
    shown,
    groups: prGroups(shown, d, opts.order),
    counts: { active: active.length, merged: merged.length, all: all.length },
    total: pick(every, mode).length,
    gates: active.filter((r) => r.pr && r.s.card && isMergeGate(r.s.card)).length,
  };
}
