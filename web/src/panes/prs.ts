import type { PlacedCard } from "../api/generated/PlacedCard";
import type { MarkState } from "./Mark";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { changeNum, forgeLabel } from "../forge";
import { mergeRowTarget, refKey, safeUrl, shortRef } from "./needs";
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
  draft: ["review", "pr-open", "draft"],
  checksPending: ["review", "pr-review", "CI running"],
  behind: ["review", "pr-review", "behind"],
  review: ["review", "pr-review", "in review"],
  open: ["review", "pr-open", "open"],
};

const WORDS: Record<string, string> = { fail: "failed", run: "running", launch: "launching", wait: "waiting", idle: "idle", pause: "paused" };

const PR_STATES = new Set(["open", "queued", "merged", "closed"]);
export const MERGEABLE: ReadonlySet<string> = new Set(["CLEAN", "HAS_HOOKS", "UNSTABLE"]);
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

export function prTrouble(pr: TreePr | null | undefined): boolean {
  const r = pr && ["open", "queued"].includes(prState(pr)) ? pr.readiness : null;
  return !!r && (r.checks === "failing" || r.reviewDecision === "CHANGES_REQUESTED" || r.mergeStateStatus === "DIRTY");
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

export function changeAt(url: string) {
  const m = /^https?:\/\/([^\s/]+)\/([^\s?#]+?)\/(?:-\/)?(pull|merge_requests)\/(\d+)(?:[/?#]|$)/.exec(url.trim().toLowerCase());
  if (!m) return null;
  const host = m[1]!.replace(/^www\.github\.com$/, "github.com");
  return { host, repo: m[2]!, kind: m[3], number: Number(m[4]) };
}

function rowForGate(card: PlacedCard, rows: readonly PrRow[], tickets: ReadonlyMap<string, Set<string>>): PrRow | null {
  const target = mergeRowTarget(card);
  if (!target) return null;
  const id = target.url ? prIdentity(target.url) : null;
  const matches = rows.filter(({ pr }) => {
    if (!pr || pr.number !== target.n) return false;
    const key = prIdentity(pr.url);
    if (card.ticket && !tickets.get(key)?.has(card.ticket)) return false;
    if (id) return key === id;
    const row = changeAt(pr.url);
    if (!row || (target.mr !== undefined && target.mr !== (row.kind === "merge_requests"))) return false;
    if (target.mr && target.host && row.repo === `${target.host}/${target.repo}`) return true;
    if (target.host && target.host.replace(/^www\.github\.com$/, "github.com") !== row.host) return false;
    return !target.repo || target.repo === (target.short ? row.repo.split("/").at(-1) : row.repo);
  });
  const [row] = matches;
  if (matches.length !== 1 || !row) return null;
  return row.t.thread || target.repo ? row : null;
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
    const [kind, mark, word] = PR_KIND[v] ?? PR_KIND.open ?? ["review", "pr-open", "open"];
    return { kind, mark, word, card: null };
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
  const last = of || st?.of || st?.n || 0;
  return st?.n && last > 1 ? `Step ${st.n}/${last}` : "";
}

export function routeOf(t: Ticket): { of: number; merged: number; step: number } | null {
  const ws = t.workers ?? [];
  const prog = t.progress ?? null;
  if (!prog && ws.length < 2) return null;
  const of = Math.max(prog?.of ?? 0, ws.length);
  if (of < 2) return null;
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
  ticketThread?: string | null;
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
  const known = p.ticketThread !== undefined
    ? p.ticketThread && tickets.find((t) => !t.done && t.thread === p.ticketThread)
    : (ref ? tickets.find((t) => !t.done && t.issue && refKey(t.issue) === refKey(ref)) : undefined)
      ?? (p.thread ? tickets.find((t) => !t.done && !t.issue && t.thread === p.thread) : undefined);
  if (known) return known;
  const title = p.issueTitle || p.threadTitle || p.title || null;
  return { label: ref ? shortRef(ref) : `#${p.number ?? ""}`, issue: ref, repo: prRepo(p), title, humanTitle: title, pr: p, upAt: p.at ?? null, workers: [], loose: true };
}

const RANK: Record<StationKind, number> = { gate: 0, blocked: 1, ready: 2, review: 3, running: 4, paused: 5, remaining: 6, merged: 7, done: 8 };

export function prIdentity(url: string): string {
  const pr = changeAt(url);
  return pr ? `pr:${pr.host}/${pr.repo}/${pr.kind}/${pr.number}` : `pr:${url.toLowerCase()}`;
}

export function prRows(tickets: readonly Ticket[], cards: readonly PlacedCard[], loose: readonly LoosePr[] = []): PrRow[] {
  const rows: PrRow[] = [];
  const seen = new Map<string, Set<string>>();
  function repeated(id: string, t: Ticket): boolean {
    const existing = seen.get(id);
    const threads = existing ?? new Set<string>();
    if (t.thread) threads.add(t.thread);
    if (existing) return true;
    seen.set(id, threads);
    return false;
  }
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
        if (repeated(id, t)) continue;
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
    if (!pr) continue;
    const t = looseTicket(p, tickets);
    if (repeated(prIdentity(pr.url), t)) continue;
    const key = `pr:${pr.url}`;
    const verdict = prVerdict(pr);
    rows.push({ key, t, w: null, pr, s: stationOf(null, pr, t, cards), of: 0, merged: verdict === "merged", closed: verdict === "closed", at: Date.parse(p.at ?? "") || 0 });
  }
  for (const card of cards) {
    const row = rowForGate(card, rows, seen);
    if (row && !row.merged && !row.closed && !row.s.card) row.s = { ...row.s, kind: "gate", card };
  }
  return rows.sort((a, b) => RANK[a.s.kind] - RANK[b.s.kind] || b.at - a.at);
}

export function prTitle(r: PrRow): string {
  const w = r.w;
  const own = r.pr?.title?.trim();
  if (own && own !== titleOf(r.t)) return own;
  return (w && (w.humanTitle || w.issueTitle)) || titleOf(r.t) || (w ? shortLabel(w, r.t) : r.t.label);
}

export function prPart(r: PrRow): string {
  const step = stepText(r.w, r.of);
  if (step) return step;
  const label = r.w ? shortLabel(r.w, r.t) : "";
  if (label) return label;
  return r.pr?.head ? r.pr.head.slice(0, 7) : "";
}

export function prFamily(r: PrRow): string {
  if (!r.t.loose) return tixKey(r.t);
  return r.t.issue ? `issue:${refKey(r.t.issue)}` : r.key;
}

export function sharedParts(rows: readonly PrRow[]): ReadonlyMap<string, string> {
  const same = new Map<string, PrRow[]>();
  for (const r of rows) {
    const k = `${prFamily(r)}|${prTitle(r)}`;
    same.set(k, [...(same.get(k) ?? []), r]);
  }
  return new Map([...same.values()].flatMap((list) => (list.length > 1 ? list.flatMap((r) => (prPart(r) ? [[r.key, prPart(r)] as const] : [])) : [])));
}

export function shortLabel(w: TreeWorker, t: Ticket): string {
  const l = w.label ?? "";
  if (t.label && l.startsWith(`${t.label} `)) return l.slice(t.label.length + 1);
  const n = /#(\d+)$/.exec(t.label);
  return n && l.startsWith(`#${n[1]} `) ? l.slice((n[1] ?? "").length + 2) : l;
}

export const prKey = (t: Ticket) => (t.issue ? shortRef(t.issue) : t.label);

export function prParent(r: PrRow, part = ""): string {
  const step = r.pr ? stepText(r.w, r.of) : "";
  return [prKey(r.t), step === part ? "" : step].filter(Boolean).join(" · ");
}

export function prBadge(r: PrRow): string {
  return r.pr ? prRefIn(r.pr, r.t) : `WIP ${stepText(r.w, r.of).replace("Step ", "") || "branch"}`;
}

export function prKeys(rows: readonly PrRow[]): string {
  return rows.map((r) => `${r.pr ? prRefIn(r.pr, r.t) : "WIP"} (${prKey(r.t)})`).join(", ");
}

export function buildingTogether(rows: readonly PrRow[]): PrRow | null {
  const first = rows[0];
  if (rows.length < 3 || !first?.w || !first.t.thread) return null;
  const title = prTitle(first);
  const step = prBadge(first);
  const same = rows.every(
    (r) =>
      !r.pr && r.w && r.s.kind === "running" && !r.s.card && r.t.thread === first.t.thread &&
      r.w.step?.n === first.w?.step?.n && r.w.step?.of === first.w?.step?.of && prTitle(r) === title && prBadge(r) === step,
  );
  return same ? first : null;
}

export const workerCount = (n: number) => (n ? `${n} worker${n === 1 ? "" : "s"}` : "");

export function prCount(n: number, workers: number, long = false): string {
  const prs = n - workers;
  if (workers && !prs && !long) return workerCount(workers);
  const label = `${prs} ${long ? "pull request" : "PR"}${prs === 1 ? "" : "s"}`;
  return workers ? `${label} · ${workerCount(workers)}` : label;
}

export function prTally(rows: readonly PrRow[], open = false): string {
  const c = new Map<string, number>();
  if (!open) for (const r of rows) c.set(r.s.word, (c.get(r.s.word) ?? 0) + 1);
  const n = rows.length;
  return [prCount(n, rows.filter((r) => !r.pr).length), ...[...c].map(([w, k]) => (n === 1 ? "" : `${k} `) + w.toLowerCase())].join(" · ");
}

export function usualState(rows: readonly PrRow[]): { word: string; n: number } | null {
  if (rows.length < 4) return null;
  const c = new Map<string, number>();
  for (const r of rows) c.set(r.s.word, (c.get(r.s.word) ?? 0) + 1);
  const [top, next] = [...c].sort((a, b) => b[1] - a[1]);
  return top && top[1] > 2 && top[1] > (next?.[1] ?? 0) ? { word: top[0], n: top[1] } : null;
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
  const partOrder = (r: PrRow): number | null => {
    if (r.w?.step?.n) return r.w.step.n;
    const m = /\b(?:PR|Step)\s+(\d+)(?:\/\d+)?\b/i.exec(prPart(r));
    return m ? Number(m[1]) : null;
  };
  for (const g of groups) {
    if (g.rows.length > 1) {
      const idx = new Map(g.rows.map((r, i) => [r, i] as const));
      const lead = new Map<string, { rank: number; at: number }>();
      g.rows.forEach((r, i) => {
        const k = prFamily(r);
        const was = lead.get(k);
        const mine = RANK[r.s.kind];
        if (!was || mine < was.rank) lead.set(k, { rank: mine, at: i });
      });
      g.rows.sort((a, b) => {
        const la = lead.get(prFamily(a))!;
        const lb = lead.get(prFamily(b))!;
        if (la !== lb) return la.rank - lb.rank || la.at - lb.at;
        const oa = partOrder(a);
        const ob = partOrder(b);
        if (oa !== null && ob !== null && oa !== ob) return oa - ob;
        return (idx.get(a) ?? 0) - (idx.get(b) ?? 0);
      });
    }
    g.attention = g.rows.some((r) => r.s.kind === "gate" || r.s.kind === "blocked");
    const quietPrs = g.rows.every((r) => r.pr && (g.rows.length === 1 || prVerdict(r.pr) === "draft"));
    g.quiet = !g.attention && (quietPrs || !!buildingTogether(g.rows));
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
  totalPrs: number;
  workers: number;
  gates: number;
}

export interface PrViewOptions {
  keep?: (r: PrRow) => boolean;
  order?: Dispatch;
  loose?: readonly LoosePr[];
}

const pick = (rows: readonly PrRow[], mode: PrFilter) =>
  mode === "active" ? rows.filter((r) => !r.merged && !r.closed) : mode === "merged" ? rows.filter((r) => r.merged) : [...rows];

const changes = (rows: readonly PrRow[]) => rows.filter((r) => r.pr).length;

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
    counts: { active: changes(active), merged: merged.length, all: changes(all) },
    totalPrs: pick(every, mode).filter((r) => r.pr).length,
    workers: active.filter((r) => !r.pr).length,
    gates: active.filter((r) => r.pr && r.s.kind === "gate").length,
  };
}
