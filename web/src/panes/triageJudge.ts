import type { Capacity } from "../api/generated/Capacity";
import type { NewIssueView } from "../api/generated/NewIssueView";
import { taskTitle } from "./glanceBrief";
import { minsSince } from "./initiatives";
import { coversOf, newAt, newLabels } from "./newIssues";
import type { ReportKind } from "./sense";
import { ticketState, titleOf, type Ticket } from "./tickets";

export type SeverityTier = 0 | 1 | 2 | 3;

export interface SeverityInfo {
  kind: ReportKind;
  tier: SeverityTier;
  inferred: boolean;
  cue: string | null;
  shortCue: string | null;
  reason: string;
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
  running: boolean;
  shared: string[];
}

export interface LaunchRoom {
  launchable: number;
  ticketUsed: number;
  ticketCap: number;
  ticketFree: number;
  execUsed: number;
  execCap: number;
  execFree: number;
  running: number;
  tone: "ok" | "tight" | "full";
  short: string;
  detail: string;
}

const DAY_MINS = 24 * 60;
const STALE_MINS = 7 * DAY_MINS;
const AGING_MINS = 4 * DAY_MINS;

const SEVERE_PATTERNS: ReadonlyArray<readonly [RegExp, string, string]> = [
  [/\b(deletes?|data\s+loss|corrupt(?:s|ed|ion)?|wipes?|overwrites?)\b/i, "mentions data loss", "deletes data"],
  [/\b(crash(?:es|ed|ing)?|panic(?:s|ked)?|deadlock(?:s|ed)?|oom)\b/i, "mentions crash", "crash"],
  [/\b(loops?|infinite|hangs?|freez(?:es?|ing))\b/i, "mentions hang or loop", "loops"],
  [/\b(security|vuln(?:erability)?|auth(?:entication|orization)?\s+bypass|leak(?:s|ed|ing)?\s+(?:token|secret|key))\b/i, "mentions security", "security"],
  [/\b(billing|invoice(?:s)?|checkout|payment(?:s)?)\b/i, "mentions billing or checkout", "billing"],
];

const BROKEN_RE =
  /\b(deletes?|loses?|lost|loops?|crash(?:es|ed)?|corrupt(?:s|ed)?|panic(?:s)?|deadlock(?:s)?|broken|breaks?|fails?|failing|regression|flashes?|freez(?:es?|ing)|hangs?|leak(?:s|ing)?|rollback|fix(?:es)?|bug|error|wrong|stale|missing|duplicate)\b/i;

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

export function severityOf(i: NewIssueView, senseKind?: ReportKind | null): SeverityInfo {
  const title = taskTitle(i.title ?? "");
  const handled = i.dismissed || i.disposition === "closed" || i.disposition === "routed" || coversOf(i).length > 0;
  let kind: ReportKind;
  let inferred = false;
  if (senseKind) {
    kind = senseKind;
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
  if (i.reason === "reopened") {
    cue = "reopened on GitHub";
    shortCue = "reopened";
  } else if (kind === "broken") {
    for (const [re, label, tag] of SEVERE_PATTERNS) {
      if (re.test(title)) {
        cue = label;
        shortCue = tag;
        break;
      }
    }
  }

  if (handled) {
    const word = i.disposition === "closed" ? "Closed" : i.disposition === "routed" || coversOf(i).length > 0 ? "Covered" : "Dismissed";
    return { kind, tier: 0, inferred, cue: null, shortCue: null, reason: word };
  }

  if (kind === "broken") {
    const tier: SeverityTier = cue ? 3 : 2;
    const src = inferred ? "Title suggests broken" : "Broken";
    return { kind, tier, inferred, cue, shortCue, reason: cue ? `${src} · ${cue}` : src };
  }
  if (i.reason === "reopened") {
    return { kind, tier: 3, inferred, cue, shortCue, reason: "Reopened on GitHub" };
  }
  if (kind === "upkeep") {
    return { kind, tier: 0, inferred, cue: null, shortCue: null, reason: inferred ? "Title suggests upkeep" : "Upkeep" };
  }
  return { kind, tier: 1, inferred, cue: null, shortCue: null, reason: "Improvement" };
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
      repo: members[0]!.repo || "",
      sharedPrefix,
    };
    clusters.push(cluster);
    for (const m of members) byIssue.set(m.id, cluster);
  }
  return { byIssue, clusters };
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
    base.sort((a, b) => {
      const la = newLabels(a);
      const lb = newLabels(b);
      const sa = severityOf(a, kinds?.[a.id]);
      const sb = severityOf(b, kinds?.[b.id]);
      const actionableDiff = Number(la.primary !== "none") - Number(lb.primary !== "none");
      if (actionableDiff !== 0) return -actionableDiff;
      if (sa.tier !== sb.tier) return sb.tier - sa.tier;
      return newAt(b) - newAt(a);
    });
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

const GENERIC_OVERLAP = new Set(["issue", "report", "status", "result", "control", "dialog", "option", "setting", "settings", "worker", "queue", "change", "update", "state", "mode"]);

export function relatedWorkOf(i: NewIssueView, tickets: readonly Ticket[]): RelatedTicket[] {
  if (!i.repo || !i.title || i.dismissed || i.disposition === "closed") return [];
  const skip = new Set([...repoParts(i.repo), ...GENERIC_OVERLAP]);
  const want = new Set(contentStems(i.title, skip));
  if (!want.size) return [];
  const out: RelatedTicket[] = [];
  for (const t of tickets) {
    if (t.done || t.status === "done") continue;
    if (t.repo !== i.repo) continue;
    if (t.issue && i.label && t.issue.toLowerCase().endsWith(i.label.toLowerCase())) continue;
    const tStems = contentStems(titleOf(t), skip);
    const shared = tStems.filter((s) => want.has(s));
    if (!shared.length) continue;
    const st = ticketState(t, []);
    const running = st === "run" || st === "launch";
    out.push({ ticket: t, running, shared });
  }
  out.sort((a, b) => Number(b.running) - Number(a.running) || b.shared.length - a.shared.length || a.ticket.label.localeCompare(b.ticket.label));
  return out;
}

export function repoActiveCounts(repo: string | null | undefined, tickets: readonly Ticket[]): { running: number; open: number } {
  if (!repo) return { running: 0, open: 0 };
  let running = 0;
  let open = 0;
  for (const t of tickets) {
    if (t.done || t.status === "done" || t.repo !== repo) continue;
    open++;
    const st = ticketState(t, []);
    if (st === "run" || st === "launch") running++;
  }
  return { running, open };
}

export function launchRoomOf(c: Capacity | null | undefined): LaunchRoom | null {
  if (!c) return null;
  const ticketFree = Math.max(0, c.slotsFree);
  const execFree = Math.max(0, c.activeWorkFree);
  const launchable = Math.min(ticketFree, execFree);
  const tone: LaunchRoom["tone"] = ticketFree === 0 || execFree === 0 ? "full" : launchable <= 2 ? "tight" : "ok";
  let short: string;
  if (ticketFree === 0) short = `Ticket cap full (${c.slotsUsed}/${c.slotsCap})`;
  else if (execFree === 0) short = `Exec slots full (${c.activeWorkUsed}/${c.activeWorkCap})`;
  else short = `${ticketFree} ticket ${ticketFree === 1 ? "slot" : "slots"} free · ${execFree} exec free`;
  const detail =
    ticketFree === 0
      ? `Open tickets ${c.slotsUsed}/${c.slotsCap} (new launches refused) · Execution ${c.activeWorkUsed}/${c.activeWorkCap}`
      : execFree === 0
        ? `Execution slots ${c.activeWorkUsed}/${c.activeWorkCap} full · Open tickets ${c.slotsUsed}/${c.slotsCap}`
        : `Room for ${launchable} more ${launchable === 1 ? "launch" : "launches"} now (${c.slotsUsed}/${c.slotsCap} open tickets, ${c.activeWorkUsed}/${c.activeWorkCap} execution slots, ${c.activeRunningWorkers} running)`;
  return {
    launchable,
    ticketUsed: c.slotsUsed,
    ticketCap: c.slotsCap,
    ticketFree,
    execUsed: c.activeWorkUsed,
    execCap: c.activeWorkCap,
    execFree,
    running: c.activeRunningWorkers,
    tone,
    short,
    detail,
  };
}
