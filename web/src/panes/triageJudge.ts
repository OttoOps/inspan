import { cardThread } from "../api/board";
import type { Capacity } from "../api/generated/Capacity";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { taskTitle } from "./glanceBrief";
import { minsSince } from "./initiatives";
import { coversOf, newAt, newLabels, type NewBy, type NewGroup } from "./newIssues";
import { prRefIn, prVerdict } from "./prs";
import type { ReportKind } from "./sense";
import { rowState, titleOf, type Ticket, type TicketState } from "./tickets";

export type SeverityTier = 0 | 1 | 2 | 3;

export interface SeverityInfo {
  kind: ReportKind;
  tier: SeverityTier;
  cueRank: number;
  inferred: boolean;
  cue: string | null;
  shortCue: string | null;
  matchedText: string | null;
  reason: string;
  plainReason: string;
}

export interface GroupMarkCounts {
  risky: number;
  broken: number;
  improvement: number;
  upkeep: number;
}

export type AgeBand = "fresh" | "recent" | "aging" | "stale";

export interface AgeShape {
  mins: number | null;
  band: AgeBand;
  ratio: number;
  step: 1 | 2 | 3 | 4 | 5 | 6;
  word: string;
}

export interface DuplicateCluster {
  id: string;
  members: NewIssueView[];
  size: number;
  repo: string;
  sharedPrefix: string | null;
}

export interface RelatedTicket {
  ticket: Ticket;
  state: TicketState;
  running: boolean;
  shared: string[];
  sharedWords: string[];
  noteWords: string[];
  matchedIn: "title" | "note" | "both";
  openPrs: string[];
  latestHead: string | null;
  latestIso: string | null;
  workerCount: number;
}

export interface RepoAttentionTicket {
  ticket: Ticket;
  state: "fail" | "need";
}

export interface RepoPulse {
  running: number;
  needsYou: number;
  blocked: number;
  open: number;
  attention: RepoAttentionTicket[];
  attentionBlocked: number;
  attentionNeedsYou: number;
  otherReports: NewIssueView[];
}

export interface LaunchRoom {
  used: number;
  cap: number;
  free: number;
  tone: "ok" | "tight" | "full";
  verdict: string;
  short: string;
  detail: string;
}

const DAY_MINS = 24 * 60;
const STALE_MINS = 7 * DAY_MINS;
const AGING_MINS = 4 * DAY_MINS;

const SEVERE_PATTERNS: ReadonlyArray<readonly [RegExp, string, string, number]> = [
  [/\b(deletes?|data\s+loss|corrupt(?:s|ed|ion)?|wipes?|overwrites?)\b/i, "mentions data loss", "data loss?", 5],
  [/\b(security|vuln(?:erability)?|auth(?:entication|orization)?\s+bypass|leak(?:s|ed|ing)?\s+(?:token|secret|key))\b/i, "mentions security", "security?", 4],
  [/\b(crash(?:es|ed|ing)?|panic(?:s|ked)?|deadlock(?:s|ed)?|oom)\b/i, "mentions crash", "crash?", 3],
  [/\b(hangs?|freez(?:es?|ing))\b/i, "mentions a hang", "hangs?", 2],
  [/\b(loops?|infinite)\b/i, "mentions a loop", "loops?", 2],
  [/\b(billing|invoice(?:s)?|checkout|payment(?:s)?)\b/i, "mentions billing or checkout", "billing?", 1],
];

const BROKEN_RE =
  /\b(deletes?|loses?|lost|loops?|crash(?:es|ed)?|corrupt(?:s|ed)?|panic(?:s)?|deadlock(?:s)?|broken|breaks?|fails?|failing|regression|flashes?|freez(?:es?|ing)|hangs?|leak(?:s|ing)?|rollback|fix(?:es)?|bug|error|wrong|stale|missing|duplicate)\b/i;

const FAILURE_RE =
  /\b(deletes|loses|data\s+loss|data\s+lost|crash(?:es|ed|ing)|corrupt(?:s|ed|ion)?|wipes|overwrites|breaks|broken|fails|failing|hangs|freezes|leaks|deadlock(?:s|ed)?|panic(?:s|ked)|oom|out\s+of\s+memory|infinite\s+loops?|regression|vulnerability|auth\s+bypass)\b/i;

const UPKEEP_RE =
  /\b(upgrade|supported\s+image|test\s+runner|fixed\s+clock|single\s+source\s+of\s+truth|reduce\s+memory|refactor|cleanup|clean\s+up|chore|bump|migrate|deprecat(?:e|ed|ion)|lint|ci\b|docs?\b|document)\b/i;

const STOPWORDS = new Set([
  "the",
  "a",
  "an",
  "to",
  "in",
  "on",
  "of",
  "for",
  "with",
  "after",
  "when",
  "you",
  "your",
  "from",
  "and",
  "or",
  "by",
  "at",
  "as",
  "is",
  "it",
  "its",
  "be",
  "are",
  "was",
  "into",
  "while",
  "across",
  "before",
  "that",
  "this",
  "new",
  "old",
  "last",
  "most",
  "single",
  "large",
  "fixed",
  "add",
  "fix",
  "use",
  "keep",
  "move",
  "run",
  "clear",
  "offer",
  "align",
  "improve",
  "reduce",
  "remember",
  "upgrade",
  "split",
  "drop",
  "show",
  "read",
  "count",
  "cap",
  "fold",
  "trace",
  "label",
  "link",
  "document",
  "retire",
  "backfill",
  "batch",
  "prorate",
  "open",
  "opening",
  "going",
  "back",
  "adding",
  "editing",
  "rebuilding",
  "sometimes",
  "supported",
  "recent",
  "pending",
]);

function stem(w: string): string {
  if (w.length <= 4) return w;
  if (w.endsWith("ies") && w.length > 5) return `${w.slice(0, -3)}y`;
  if (w.endsWith("ing") && w.length > 6) return w.slice(0, -3);
  if (w.endsWith("ed") && w.length > 5) return w.slice(0, -2);
  if (/(?:ch|sh|x|z|ss)es$/.test(w) && w.length > 5) return w.slice(0, -2);
  if (w.endsWith("s") && !w.endsWith("ss") && w.length > 4) return w.slice(0, -1);
  return w;
}

function repoParts(repo: string | null | undefined): Set<string> {
  const out = new Set<string>();
  if (!repo) return out;
  for (const part of repo.toLowerCase().split(/[^a-z0-9]+/)) {
    if (part.length > 2) {
      out.add(part);
      out.add(stem(part));
    }
  }
  return out;
}

export function contentStems(text: string | null | undefined, exclude?: ReadonlySet<string>): string[] {
  if (!text) return [];
  const cleaned = taskTitle(text).toLowerCase().replace(/[^a-z0-9]+/g, " ").trim();
  if (!cleaned) return [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of cleaned.split(/\s+/)) {
    if (raw.length <= 2 || STOPWORDS.has(raw) || exclude?.has(raw)) continue;
    const s = stem(raw);
    if (s.length <= 2 || STOPWORDS.has(s) || exclude?.has(s) || seen.has(s)) continue;
    seen.add(s);
    out.push(s);
  }
  return out;
}

function surfaceWordsForStems(text: string | null | undefined, wanted: ReadonlySet<string>): string[] {
  if (!text || !wanted.size) return [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const m of text.matchAll(/[A-Za-z0-9]+/g)) {
    const raw = m[0];
    const lower = raw.toLowerCase();
    const s = stem(lower);
    if ((wanted.has(s) || wanted.has(lower)) && !seen.has(lower)) {
      seen.add(lower);
      out.push(raw);
    }
  }
  return out;
}

export function severityOf(i: NewIssueView, senseKind?: ReportKind | null): SeverityInfo {
  const title = taskTitle(i.title ?? "");
  const handled = i.dismissed || i.disposition === "closed" || i.disposition === "routed" || (coversOf(i).length > 0 && i.reason !== "reopened");
  let kind: ReportKind;
  let inferred = false;
  if (senseKind) {
    kind = senseKind;
  } else if (FAILURE_RE.test(title)) {
    kind = "broken";
    inferred = true;
  } else if (UPKEEP_RE.test(title)) {
    kind = "upkeep";
    inferred = true;
  } else if (BROKEN_RE.test(title)) {
    kind = "broken";
    inferred = true;
  } else {
    kind = "experience";
    inferred = true;
  }

  let cue: string | null = null;
  let shortCue: string | null = null;
  let matchedText: string | null = null;
  let cueRank = 0;
  if (i.reason === "reopened") {
    cue = "reopened on GitHub";
    shortCue = "reopened";
    cueRank = 6;
  } else if (kind === "broken") {
    for (const [re, label, tag, rank] of SEVERE_PATTERNS) {
      const m = re.exec(title);
      if (m) {
        cue = label;
        shortCue = tag;
        matchedText = m[0];
        cueRank = rank;
        break;
      }
    }
    if (!matchedText) {
      const m = FAILURE_RE.exec(title) ?? BROKEN_RE.exec(title);
      if (m) matchedText = m[0];
    }
  } else if (kind === "upkeep") {
    const m = UPKEEP_RE.exec(title);
    if (m) matchedText = m[0];
  }

  if (handled) {
    const word = i.dismissed ? "Dismissed" : i.disposition === "closed" ? "Closed" : i.disposition === "routed" ? "Covered" : "Maybe done already";
    return { kind, tier: 0, cueRank: 0, inferred, cue: null, shortCue: null, matchedText: null, reason: word, plainReason: word };
  }

  if (kind === "broken") {
    const tier: SeverityTier = cue ? 3 : 2;
    const src = inferred ? "Title suggests broken" : "Broken";
    const reason = cue ? `${src} · ${cue}` : src;
    const plainReason =
      i.reason === "reopened"
        ? "Reopened on GitHub after a prior close"
        : matchedText
          ? `Looks broken: the title says "${matchedText}"`
          : "Looks broken from its title";
    return { kind, tier, cueRank, inferred, cue, shortCue, matchedText, reason, plainReason };
  }
  if (i.reason === "reopened") {
    return {
      kind,
      tier: 3,
      cueRank: 6,
      inferred,
      cue,
      shortCue,
      matchedText: null,
      reason: "Reopened on GitHub",
      plainReason: "Reopened on GitHub after a prior close",
    };
  }
  if (kind === "upkeep") {
    const reason = inferred ? "Title suggests upkeep" : "Upkeep";
    const plainReason = matchedText ? `Looks like upkeep: the title says "${matchedText}"` : "Looks like upkeep from its title";
    return { kind, tier: 0, cueRank: 0, inferred, cue: null, shortCue: null, matchedText, reason, plainReason };
  }
  return {
    kind,
    tier: 1,
    cueRank: 0,
    inferred,
    cue: null,
    shortCue: null,
    matchedText: null,
    reason: "Improvement",
    plainReason: "Looks like an improvement from its title",
  };
}

export function reasonTooltip(info: SeverityInfo, senseBy?: string | null): string {
  const kindWord = info.kind === "broken" ? "broken" : info.kind === "upkeep" ? "upkeep" : "an improvement";
  if (!info.inferred && senseBy) return `Sorted as ${kindWord} by ${senseBy} from the title (guess)`;
  return `Guessed as ${kindWord} from the title wording`;
}

export function markCountWords(c: GroupMarkCounts): string[] {
  return [c.risky ? `${c.risky} risky` : "", c.broken ? `${c.broken} broken` : "", c.improvement ? `${c.improvement} improvement` : "", c.upkeep ? `${c.upkeep} upkeep or handled` : ""].filter(Boolean);
}

export function groupMarkCounts(rows: readonly NewIssueView[], kinds?: Readonly<Record<string, ReportKind>>): GroupMarkCounts {
  const out: GroupMarkCounts = { risky: 0, broken: 0, improvement: 0, upkeep: 0 };
  for (const r of rows) {
    const sev = severityOf(r, kinds?.[r.id]);
    if (sev.tier === 3) out.risky++;
    else if (sev.tier === 2) out.broken++;
    else if (sev.tier === 1) out.improvement++;
    else out.upkeep++;
  }
  return out;
}

export function ageShapeOf(iso: string | null | undefined, now: number): AgeShape {
  const mins = minsSince(iso, now);
  if (mins === null) return { mins: null, band: "recent", ratio: 0.2, step: 1, word: "unknown age" };
  const clamped = Math.max(0, mins);
  if (clamped < DAY_MINS) {
    const ratio = 0.14 + 0.18 * (clamped / DAY_MINS);
    const step: AgeShape["step"] = clamped < 360 ? 1 : 2;
    return { mins: clamped, band: "fresh", ratio: Number(ratio.toFixed(2)), step, word: "filed today" };
  }
  if (clamped < AGING_MINS) {
    const ratio = 0.34 + 0.24 * ((clamped - DAY_MINS) / (AGING_MINS - DAY_MINS));
    const step: AgeShape["step"] = clamped < 2 * DAY_MINS ? 3 : 4;
    return { mins: clamped, band: "recent", ratio: Number(ratio.toFixed(2)), step, word: "waiting a few days" };
  }
  if (clamped < STALE_MINS) {
    const ratio = 0.62 + 0.2 * ((clamped - AGING_MINS) / (STALE_MINS - AGING_MINS));
    return { mins: clamped, band: "aging", ratio: Number(ratio.toFixed(2)), step: 5, word: "waiting 4+ days" };
  }
  const ratio = Math.min(1, 0.86 + 0.14 * Math.min(1, (clamped - STALE_MINS) / (7 * DAY_MINS)));
  return { mins: clamped, band: "stale", ratio: Number(ratio.toFixed(2)), step: 6, word: "waiting a week or more" };
}

function commonWordPrefix(a: string, b: string): string | null {
  const ta = taskTitle(a);
  const tb = taskTitle(b);
  let at = 0;
  const max = Math.min(ta.length, tb.length);
  while (at < max && ta[at]!.toLowerCase() === tb[at]!.toLowerCase()) at++;
  if (at === max && (ta.length === tb.length || ta[at] === " " || tb[at] === " ")) {
    const whole = ta.slice(0, at).trim();
    return whole.length >= 12 && whole.split(/\s+/).length >= 3 ? whole : null;
  }
  const cut = ta.lastIndexOf(" ", at - 1);
  if (cut < 12) return null;
  const prefix = ta.slice(0, cut).trim();
  return prefix.split(/\s+/).length >= 3 ? prefix : null;
}

function areSimilar(a: NewIssueView, b: NewIssueView, stemsA: readonly string[], stemsB: readonly string[]): boolean {
  const ta = taskTitle(a.title ?? "").trim().toLowerCase();
  const tb = taskTitle(b.title ?? "").trim().toLowerCase();
  if (!ta || !tb) return false;
  const sameRepo = Boolean(a.repo && b.repo && a.repo === b.repo);
  if (ta === tb && ta.length >= 10) return true;
  if (sameRepo && commonWordPrefix(a.title ?? "", b.title ?? "")) return true;
  if (!stemsA.length || !stemsB.length) return false;
  const setB = new Set(stemsB);
  let shared = 0;
  for (const s of stemsA) if (setB.has(s)) shared++;
  const smaller = Math.min(stemsA.length, stemsB.length);
  const overlap = shared / smaller;
  if (sameRepo) return (shared >= 2 && overlap >= 0.5) || shared >= 3;
  return shared >= 3 && overlap >= 0.8;
}

export interface ClusterIndex {
  byIssue: ReadonlyMap<string, DuplicateCluster>;
  clusters: readonly DuplicateCluster[];
}

export function clusterSimilar(rows: readonly NewIssueView[]): ClusterIndex {
  const n = rows.length;
  if (n < 2) return { byIssue: new Map(), clusters: [] };
  const parent = Array.from({ length: n }, (_, i) => i);
  const find = (x: number): number => {
    while (parent[x] !== x) {
      parent[x] = parent[parent[x]!]!;
      x = parent[x]!;
    }
    return x;
  };
  const union = (x: number, y: number) => {
    const rx = find(x);
    const ry = find(y);
    if (rx !== ry) parent[ry] = rx;
  };

  const stems = rows.map((r) => contentStems(r.title, repoParts(r.repo)));
  for (let i = 0; i < n; i++) {
    for (let j = i + 1; j < n; j++) {
      if (areSimilar(rows[i]!, rows[j]!, stems[i]!, stems[j]!)) union(i, j);
    }
  }

  const buckets = new Map<number, NewIssueView[]>();
  for (let i = 0; i < n; i++) {
    const r = find(i);
    const list = buckets.get(r) ?? [];
    list.push(rows[i]!);
    buckets.set(r, list);
  }

  const byIssue = new Map<string, DuplicateCluster>();
  const clusters: DuplicateCluster[] = [];
  for (const members of buckets.values()) {
    if (members.length < 2) continue;
    members.sort((a, b) => newAt(b) - newAt(a));
    let sharedPrefix: string | null = null;
    for (let i = 1; i < members.length; i++) {
      const p = commonWordPrefix(members[0]!.title ?? "", members[i]!.title ?? "");
      if (p && (!sharedPrefix || p.length < sharedPrefix.length)) sharedPrefix = p;
    }
    const cluster: DuplicateCluster = {
      id: `sim:${members.map((m) => m.id).join("+")}`,
      members,
      size: members.length,
      repo: members.every((m) => m.repo === members[0]!.repo) ? members[0]!.repo || "" : "",
      sharedPrefix,
    };
    clusters.push(cluster);
    for (const m of members) byIssue.set(m.id, cluster);
  }
  return { byIssue, clusters };
}

function compareSeverity(a: NewIssueView, b: NewIssueView, kinds?: Readonly<Record<string, ReportKind>>): number {
  const sa = severityOf(a, kinds?.[a.id]);
  const sb = severityOf(b, kinds?.[b.id]);
  if (sa.tier !== sb.tier) return sb.tier - sa.tier;
  if (sa.cueRank !== sb.cueRank) return sb.cueRank - sa.cueRank;
  const la = newLabels(a);
  const lb = newLabels(b);
  if (a.disposition === "triage" || b.disposition === "triage") {
    const actionableDiff = Number(lb.primary !== "none") - Number(la.primary !== "none");
    if (actionableDiff !== 0) return actionableDiff;
  }
  return 0;
}

export function arrangeGroupRows(
  rows: readonly NewIssueView[],
  opts: {
    clusters: ClusterIndex;
    prioritize: boolean;
    kinds?: Readonly<Record<string, ReportKind>>;
    now: number;
  },
): NewIssueView[] {
  const { clusters, prioritize, kinds } = opts;
  const base = [...rows];
  if (prioritize) {
    base.sort((a, b) => compareSeverity(a, b, kinds) || newAt(b) - newAt(a));
  }
  if (!clusters.clusters.length) return base;
  const inGroup = new Set(base.map((r) => r.id));
  const placed = new Set<string>();
  const out: NewIssueView[] = [];
  for (const row of base) {
    if (placed.has(row.id)) continue;
    placed.add(row.id);
    out.push(row);
    const c = clusters.byIssue.get(row.id);
    if (!c) continue;
    for (const sib of c.members) {
      if (sib.id !== row.id && inGroup.has(sib.id) && !placed.has(sib.id)) {
        placed.add(sib.id);
        out.push(sib);
      }
    }
  }
  return out;
}

export function arrangeGroups(
  groups: readonly NewGroup[],
  opts: {
    by: NewBy;
    clusters: ClusterIndex;
    kinds?: Readonly<Record<string, ReportKind>>;
    now: number;
  },
): NewGroup[] {
  const { by, clusters, kinds, now } = opts;
  if (by === "newest") return [...groups];
  const arranged = groups.map((g) => ({
    ...g,
    rows: arrangeGroupRows(g.rows, { clusters, prioritize: true, kinds, now }),
  }));
  const worst = (g: NewGroup) => (g.rows[0] ? severityOf(g.rows[0], kinds?.[g.rows[0].id]).tier : -1);
  if (by === "kind") return arranged.sort((a, b) => worst(b) - worst(a));
  return arranged.sort((a, b) => {
    const wa = a.rows[0];
    const wb = b.rows[0];
    if (wa && wb) {
      const sevDiff = compareSeverity(wa, wb, kinds);
      if (sevDiff !== 0) return sevDiff;
    }
    if (b.rows.length !== a.rows.length) return b.rows.length - a.rows.length;
    return a.name.localeCompare(b.name);
  });
}

const GENERIC_OVERLAP = new Set([
  "issue",
  "report",
  "status",
  "result",
  "control",
  "dialog",
  "option",
  "setting",
  "settings",
  "worker",
  "queue",
  "change",
  "update",
  "state",
  "mode",
  "test",
  "tests",
]);

function openPrsOf(t: Ticket): string[] {
  const refs = [t, ...(t.workers ?? [])]
    .flatMap((x) => [x.pr, ...(x.otherPrs ?? [])])
    .flatMap((pr) => (pr?.number && !["merged", "closed"].includes(prVerdict(pr)) ? [prRefIn({ ...pr, number: pr.number }, t)] : []));
  return [...new Set(refs)];
}

function cardsForTicket(t: Ticket, cards: readonly PlacedCard[]): PlacedCard[] {
  if (!cards.length || !t.thread) return [];
  return cards.filter((c) => !c.resolved && (cardThread(c) === t.thread || c.ticket === t.thread));
}

function effectiveTicketState(t: Ticket, cards: readonly PlacedCard[]): TicketState {
  const tCards = cardsForTicket(t, cards);
  const st = rowState(t, tCards);
  return st === "blocked" ? "fail" : st;
}

const OVERLAP_WORD: Readonly<Record<TicketState, string>> = {
  need: "needs you",
  fail: "blocked",
  run: "running",
  launch: "launching",
  wait: "waiting",
  pause: "paused",
  idle: "idle",
  done: "done",
};

export const overlapWord = (state: TicketState): string => OVERLAP_WORD[state];

export function relatedWorkOf(i: NewIssueView, tickets: readonly Ticket[], cards: readonly PlacedCard[] = []): RelatedTicket[] {
  if (!i.repo || !i.title || i.dismissed || i.disposition === "closed") return [];
  const skip = new Set([...repoParts(i.repo), ...GENERIC_OVERLAP]);
  const want = new Set(contentStems(i.title, skip));
  if (!want.size) return [];
  const out: RelatedTicket[] = [];
  for (const t of tickets) {
    if (t.done || t.status === "done") continue;
    if (t.repo !== i.repo) continue;
    if (t.issue && i.label && t.issue.toLowerCase().endsWith(i.label.toLowerCase())) continue;
    const tTitle = titleOf(t);
    const titleShared = contentStems(tTitle, skip).filter((s) => want.has(s));
    const noteHead = t.latest?.head ?? null;
    const noteShared = noteHead ? contentStems(noteHead, skip).filter((s) => want.has(s)) : [];
    const shared = [...new Set([...titleShared, ...noteShared])];
    if (!shared.length) continue;
    const matchedIn: RelatedTicket["matchedIn"] = titleShared.length && noteShared.length ? "both" : titleShared.length ? "title" : "note";
    const state = effectiveTicketState(t, cards);
    const running = state === "run" || state === "launch";
    const sharedSet = new Set(shared);
    const noteWords = surfaceWordsForStems(noteHead, sharedSet);
    const sharedWords = titleShared.length ? surfaceWordsForStems(tTitle, sharedSet) : noteWords;
    const workerCount = (t.workers ?? []).filter((w) => !w.done).length;
    out.push({
      ticket: t,
      state,
      running,
      shared,
      sharedWords: sharedWords.length ? sharedWords : shared,
      noteWords,
      matchedIn,
      openPrs: openPrsOf(t),
      latestHead: noteHead,
      latestIso: t.latest?.iso ?? t.lastProgressAt ?? null,
      workerCount,
    });
  }
  out.sort(
    (a, b) =>
      Number(b.running) - Number(a.running) ||
      Number(b.state === "need" || b.state === "fail") - Number(a.state === "need" || a.state === "fail") ||
      b.shared.length - a.shared.length ||
      a.ticket.label.localeCompare(b.ticket.label),
  );
  return out;
}

export function repoPulseOf(
  repo: string | null | undefined,
  tickets: readonly Ticket[],
  cards: readonly PlacedCard[],
  reports: readonly NewIssueView[],
  excludeId: string,
  excludeTicketThreads?: ReadonlySet<string>,
): RepoPulse {
  if (!repo) {
    return { running: 0, needsYou: 0, blocked: 0, open: 0, attention: [], attentionBlocked: 0, attentionNeedsYou: 0, otherReports: [] };
  }
  let running = 0;
  let needsYou = 0;
  let blocked = 0;
  let open = 0;
  const attention: RepoAttentionTicket[] = [];
  for (const t of tickets) {
    if (t.done || t.status === "done" || t.repo !== repo) continue;
    open++;
    const st = effectiveTicketState(t, cards);
    if (st === "fail") {
      blocked++;
      if (!t.thread || !excludeTicketThreads?.has(t.thread)) attention.push({ ticket: t, state: "fail" });
    } else if (st === "need") {
      needsYou++;
      if (!t.thread || !excludeTicketThreads?.has(t.thread)) attention.push({ ticket: t, state: "need" });
    } else if (st === "run" || st === "launch") {
      running++;
    }
  }
  attention.sort((a, b) => Number(b.state === "fail") - Number(a.state === "fail") || a.ticket.label.localeCompare(b.ticket.label));
  const attentionBlocked = attention.filter((a) => a.state === "fail").length;
  const attentionNeedsYou = attention.filter((a) => a.state === "need").length;
  const otherReports = reports.filter((r) => r.id !== excludeId && r.repo === repo && !r.dismissed && r.disposition === "triage");
  return { running, needsYou, blocked, open, attention, attentionBlocked, attentionNeedsYou, otherReports };
}

export function launchRoomOf(c: Capacity | null | undefined): LaunchRoom | null {
  if (!c) return null;
  const free = Math.max(0, c.slotsFree);
  const tone: LaunchRoom["tone"] = free === 0 ? "full" : free <= 2 ? "tight" : "ok";
  return {
    used: c.slotsUsed,
    cap: c.slotsCap,
    free,
    tone,
    verdict: tone === "full" ? "Ticket cap full - launch refused" : tone === "tight" ? `Tight: room for ${free} more now` : "Room to start now",
    short: free === 0 ? `${c.slotsUsed}/${c.slotsCap} open tickets` : `${free} ticket slot${free === 1 ? "" : "s"} free`,
    detail:
      free === 0
        ? `Open tickets ${c.slotsUsed}/${c.slotsCap}. The board refuses a new launch until one closes.`
        : `Open tickets ${c.slotsUsed}/${c.slotsCap}. Each cell is a ticket slot: blue is open now, the bright one is this launch. Launching here does not wait for an execution slot (${c.activeWorkFree} of ${c.activeWorkCap} free).`,
  };
}

const AGE_BANDS = [
  ["age:day", "Last 24 hours", DAY_MINS],
  ["age:week", "Last 7 days", 7 * DAY_MINS],
  ["age:older", "Older", Infinity],
] as const;

export function ageBandsOf<T>(rows: readonly T[], isoOf: (row: T) => string | null | undefined, at: number): { id: string; name: string; rows: T[] }[] {
  const bands = AGE_BANDS.map(([id, name]) => ({ id: id as string, name: name as string, rows: [] as T[] }));
  for (const row of rows) {
    const mins = minsSince(isoOf(row), at);
    const hit = AGE_BANDS.findIndex(([, , under]) => mins !== null && mins < under);
    bands[hit < 0 ? AGE_BANDS.length - 1 : hit]!.rows.push(row);
  }
  return bands.filter((b) => b.rows.length > 0);
}
