import type { IssueStep } from "../api/board";
import type { Disposition } from "../api/generated/Disposition";
import type { IssueCover } from "../api/generated/IssueCover";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { RouteKind } from "../api/generated/RouteKind";
import type { Desc } from "../filter/match";
import { changeRef, onForge } from "../forge";
import type { MarkState } from "./Mark";
import { taskTitle } from "./glanceBrief";
import { safeUrl } from "./needs";
import { REPORT_KINDS, type ReportKind } from "./sense";
import type { TreePr } from "./tickets";

export const NEW_BY = ["kind", "repo", "thread", "newest"] as const;
export type NewBy = (typeof NEW_BY)[number];
export const NEW_BY_LABEL: Readonly<Record<NewBy, string>> = { kind: "Kind", repo: "Repository", thread: "Filing thread", newest: "Newest" };
export const NEW_BY_WORD: Readonly<Record<NewBy, string>> = { kind: "kind", repo: "repository", thread: "filing thread", newest: "newest first" };
export const NEW_BY_KEY = "t3board.newBy";

export const NEW_SHOWS = ["triage", "unverified", "routed", "closed", "all"] as const;
export type NewShow = (typeof NEW_SHOWS)[number];
export const NEW_SHOW_LABEL: Readonly<Record<NewShow, string>> = {
  triage: "To triage",
  unverified: "Unverified",
  routed: "Routed",
  closed: "Closed",
  all: "All",
};
export const NEW_SHOW_WORD: Readonly<Record<NewShow, string>> = {
  triage: "to triage",
  unverified: "unverified",
  routed: "routed",
  closed: "closed",
  all: "reported",
};

export function isUnverified(i: NewIssueView): boolean {
  if (i.dismissed || i.disposition === "dismissed") return false;
  if (i.github?.stale != null) return true;
  return i.disposition === "triage" && (i.reason === "unverified" || i.reason === "unchecked" || i.github?.state === "unknown");
}

export function inShow(i: NewIssueView, show: NewShow): boolean {
  if (i.dismissed || i.disposition === "dismissed") return false;
  if (show === "all") return true;
  if (show === "unverified") return isUnverified(i);
  return i.disposition === show;
}

export function showCounts(list: readonly NewIssueView[]): Record<NewShow, number> {
  const n: Record<NewShow, number> = { triage: 0, unverified: 0, routed: 0, closed: 0, all: 0 };
  for (const i of list) {
    if (i.dismissed || i.disposition === "dismissed") continue;
    n.all++;
    if (i.disposition === "triage") n.triage++;
    else if (i.disposition === "routed") n.routed++;
    else if (i.disposition === "closed") n.closed++;
    if (isUnverified(i)) n.unverified++;
  }
  return n;
}

export const DISPOSITION_MARK: Readonly<Record<Disposition, readonly [MarkState, string]>> = {
  triage: ["wait", "to triage"],
  routed: ["run", "routed"],
  closed: ["closed", "closed"],
  dismissed: ["idle", "dismissed"],
};

export interface IssueStatus {
  mark: MarkState;
  word: string;
}

export function statusOf(i: NewIssueView): IssueStatus {
  if (i.dismissed || i.disposition === "dismissed") return { mark: "idle", word: "dismissed" };
  if (i.disposition === "closed") return { mark: "closed", word: "closed" };
  if (i.disposition === "routed") {
    switch (i.reason) {
      case "pr":
        return { mark: "pr-review", word: "open PR" };
      case "worker":
        return { mark: "run", word: "in progress" };
      case "ticket":
        return { mark: "run", word: "ticket open" };
      case "card":
        return { mark: "need", word: "needs you" };
      case "run":
        return { mark: "run", word: "in run" };
      case "queued":
        return { mark: "wait", word: "queued" };
      default:
        return { mark: "run", word: "routed" };
    }
  }
  if (i.reason === "reopened") return { mark: "need", word: "reopened" };
  if (i.reason === "coverageEnded") return { mark: "need", word: "review status" };
  if (i.reason === "unverified" || i.github?.stale != null) return { mark: "alert", word: "unverified" };
  if (i.reason === "unchecked" || i.github?.state === "unknown") return { mark: "idle", word: "unchecked" };
  return { mark: "wait", word: "open" };
}

export function sharedStarts(rows: readonly NewIssueView[]): Map<string, string> {
  const titles = rows.map((i) => taskTitle(i.title ?? ""));
  const sorted = [...new Set(titles)].sort();
  const repeated = new Map<string, string>();
  for (let index = 1; index < sorted.length; index++) {
    const a = sorted[index - 1]!;
    const b = sorted[index]!;
    let at = 0;
    while (at < a.length && a[at] === b[at]) at++;
    const prefix = a.slice(0, a.lastIndexOf(" ", at - 1) + 1);
    if (prefix.length < 12 || prefix.trim().split(" ").length < 3) continue;
    for (const text of [a, b]) {
      if (prefix.length > (repeated.get(text)?.length ?? 0)) repeated.set(text, prefix);
    }
  }
  const starts = new Map<string, string>();
  titles.forEach((text, index) => {
    const prefix = repeated.get(text);
    if (prefix) starts.set(rows[index]!.id, prefix);
  });
  return starts;
}

export function rowWhy(i: NewIssueView): string | null {
  if (i.dismissed || i.disposition === "dismissed") return null;
  return i.why || null;
}

export interface RouteView {
  issue: string;
  kind: RouteKind;
  label: string;
  word: string;
  said: string;
  href: string | null;
  t3: string | null;
  thread: string | null;
  worker: string | null;
  id: string | null;
  why: string;
}

function prButtonWord(label: string): string {
  const clean = label.trim();
  if (/^(?:PR|MR)\b/i.test(clean)) return `View ${clean}`;
  return "View PR";
}

export function routeOf(i: NewIssueView): RouteView | null {
  const r = !i.dismissed && i.disposition === "routed" ? i.route : null;
  if (!r) return null;
  const href = safeUrl(r.url);
  const t3 = safeUrl(r.link);
  const base = { issue: i.label, kind: r.kind, label: r.label, href: null, t3, thread: r.thread, worker: null, id: r.id, why: i.why };
  switch (r.kind) {
    case "pr":
      return {
        ...base,
        href,
        word: prButtonWord(r.label),
        said: href ? `View ${r.label} for ${i.label} ${onForge(href)}` : `View ${r.label} for ${i.label}`,
      };
    case "worker":
      return { ...base, word: "Follow work", said: `Follow ${i.label} in worker ${r.label}` };
    case "ticket":
      return { ...base, word: "Follow work", said: `Follow ${i.label} under ticket ${r.label}` };
    case "card":
      return {
        ...base,
        word: "Answer",
        said: `Answer the card about ${i.label} in Needs you${r.id ? `, card ${r.id}` : ""}`,
      };
    case "run":
      return {
        ...base,
        word: "Follow work",
        said: `Follow ${i.label} in ${r.id ? `flow run ${r.id}` : "the flow run"} for ${r.label}`,
      };
    case "queue":
      return { ...base, word: "View queue", said: `View queue: follow ${i.label} in the flow queue` };
  }
}

const ENDED: ReadonlySet<string> = new Set(["merged", "closed", "ended"]);

export function coverLive(c: IssueCover): boolean {
  return c.kind === "worker" || (c.kind === "pr" && !ENDED.has(coverPr(c)?.state ?? "open"));
}

function coverPrRoute(i: NewIssueView, c: IssueCover): RouteView | null {
  const pr = coverPr(c);
  const href = safeUrl(pr?.url);
  if (!pr?.number || !href) return null;
  const label = changeRef({ url: pr.url, number: pr.number });
  return {
    issue: i.label,
    kind: "pr",
    label,
    word: `View ${label}`,
    said: `View ${label} for ${i.label} ${onForge(href)}`,
    href,
    t3: null,
    thread: c.thread || null,
    worker: null,
    id: null,
    why: coverOf(c)?.said ?? "",
  };
}

function coverWorkRoute(i: NewIssueView, c: IssueCover): RouteView | null {
  const t3 = safeUrl(c.link);
  if (!c.ticketThread && !t3) return null;
  const who = c.worker || c.ticket || "covering work";
  return {
    issue: i.label,
    kind: c.ticketThread ? "ticket" : "worker",
    label: c.ticket || who,
    word: "Follow work",
    said: c.ticketThread ? `Follow ${i.label} under ticket ${c.ticket || who}` : `Follow ${i.label} in worker ${who}`,
    href: null,
    t3,
    thread: c.ticketThread || c.thread || null,
    worker: c.ticketThread ? c.thread || c.worker || null : null,
    id: null,
    why: coverOf(c)?.said ?? "",
  };
}

export function coverRoute(i: NewIssueView, c: IssueCover): RouteView | null {
  return coverPrRoute(i, c) ?? coverWorkRoute(i, c);
}

export function evidenceRouteOf(i: NewIssueView): RouteView | null {
  if (i.dismissed || i.disposition === "dismissed") return null;
  const routed = routeOf(i);
  if (routed) return routed;
  const all = coversOf(i);
  const live = i.disposition === "closed" ? all.filter(coverLive) : [];
  const covers = live.length ? live : all;
  for (const to of [coverPrRoute, coverWorkRoute]) {
    for (const c of covers) {
      const route = to(i, c);
      if (route) return route;
    }
  }
  return null;
}

export interface NewGroup {
  id: string;
  name: string;
  rows: NewIssueView[];
}

export function newAt(i: NewIssueView): number {
  return Date.parse((i.dismissed ? i.dismissedAt : i.at) ?? "") || 0;
}

export const KIND_NAME: Readonly<Record<ReportKind, string>> = { broken: "Broken", experience: "Improvements", upkeep: "Upkeep" };

export function newGroups(list: readonly NewIssueView[], by: NewBy, kinds: Readonly<Record<string, ReportKind>> = {}): NewGroup[] {
  const sorted = [...list].sort((a, b) => newAt(b) - newAt(a));
  if (by === "newest") return [{ id: "newest", name: "", rows: sorted }];
  if (by === "kind")
    return [...REPORT_KINDS, null].flatMap((k) => {
      const rows = sorted.filter((i) => (kinds[i.id] ?? null) === k);
      return rows.length ? [{ id: k ?? "unsorted", name: k ? KIND_NAME[k] : "Not sorted yet", rows }] : [];
    });
  const repo = by === "repo";
  const byId = new Map<string, NewGroup>();
  for (const i of sorted) {
    const id = repo ? i.repo || "" : i.thread || i.threadTitle || "";
    let g = byId.get(id);
    if (!g) {
      g = { id, name: repo ? i.repo || "No repository" : i.threadTitle || "Thread unknown", rows: [] };
      byId.set(id, g);
    }
    g.rows.push(i);
  }
  const groups = [...byId.values()];
  return repo ? groups.sort((a, b) => b.rows.length - a.rows.length || a.name.localeCompare(b.name)) : groups;
}

export interface Cover {
  mark: MarkState;
  word: string;
  said: string;
}

export function coverPr(c: IssueCover): TreePr | null {
  const pr = c.pr;
  return pr && typeof pr === "object" && !Array.isArray(pr) ? (pr as TreePr) : null;
}

export function coverOf(c: IssueCover): Cover | null {
  const from = c.worker ? ` from ${c.worker}` : "";
  const pr = coverPr(c);
  const n = pr?.number;
  const ref = n ? changeRef({ url: pr?.url, number: n }) : "";
  if (c.kind === "merged" && n) return { mark: "pr-merged", word: `${ref} merged`, said: `${ref} merged${from}` };
  if (c.kind === "pr" && n) {
    if (pr?.state === "closed") return { mark: "pr-closed", word: `${ref} closed`, said: `${ref} closed unmerged${from}` };
    if (pr?.state === "ended") return { mark: "pr-closed", word: `${ref} ended`, said: `${ref} is no longer tracked as open${from}` };
    return { mark: "pr-review", word: `${ref} open`, said: `${ref} is open${from}` };
  }
  if (c.kind === "worker") {
    const who = c.worker || c.ticket;
    return { mark: "run", word: `Running in ${who}`, said: `A worker is on it: ${who}${c.ticket && c.worker ? ` under ${c.ticket}` : ""}` };
  }
  return null;
}

export function coversOf(i: NewIssueView): IssueCover[] {
  return i.dismissed ? [] : i.coveredBy.filter((c) => coverOf(c) !== null);
}

export function coverHref(c: IssueCover): string | null {
  return safeUrl(coverPr(c)?.url) ?? safeUrl(c.link);
}

export function refOf(i: NewIssueView): string {
  return `${i.repo}#${i.number}`;
}

const EXPLICIT_REPO = /^[^/\s]+\/[^/\s]+$/;

export function explicitTargetOf(i: NewIssueView): string | null {
  const repo = (i.github?.repo || i.repo || "").trim();
  const num = i.github?.number ?? i.number;
  if (!EXPLICIT_REPO.test(repo) || !Number.isInteger(num) || num <= 0) return null;
  return `${repo}#${num}`;
}

export function hasCurrentOpenState(i: NewIssueView): boolean {
  return !i.dismissed && i.disposition !== "dismissed" && i.disposition !== "closed" && i.github?.state === "open" && i.github?.stale == null;
}

export function newDesc(i: NewIssueView): Desc {
  const ghRef = i.github?.repo && i.github?.number ? `${i.github.repo}#${i.github.number}` : null;
  return {
    place: i.repo ? { id: "", repo: i.repo, title: "" } : null,
    phase: null,
    text: [i.label, i.repo ? refOf(i) : null, ghRef, i.repo, i.title, i.note, i.threadTitle],
  };
}

export type PrimaryActionKind = "launch" | "review" | "route" | "none";

export interface NewLabels {
  primary: PrimaryActionKind;
  canLaunch: boolean;
  canRelaunch: boolean;
  relaunchTarget: string | null;
  relaunchBlocked: string | null;
  route: RouteView | null;
  launch: string;
  launchSaid: string;
  review: string;
  reviewSaid: string;
  flip: string;
  flipSaid: string;
  flipStep: IssueStep;
}

export function newLabels(i: NewIssueView): NewLabels {
  const dismissed = i.dismissed || i.disposition === "dismissed";
  const flip = dismissed ? "Restore" : "Dismiss";
  const flipSaid = `${flip} ${i.label}`;
  const flipStep: IssueStep = dismissed ? "restore" : "dismiss";
  const base = {
    canLaunch: false,
    canRelaunch: false,
    relaunchTarget: null as string | null,
    relaunchBlocked: null as string | null,
    route: null as RouteView | null,
    launch: "Launch",
    launchSaid: `Launch a ticket for ${i.label}`,
    review: "Review status",
    reviewSaid: `Review status of ${i.label}`,
    flip,
    flipSaid,
    flipStep,
  };
  if (dismissed) return { ...base, primary: "none" };
  const route = evidenceRouteOf(i);
  if (i.disposition === "closed") {
    return { ...base, primary: route ? "route" : "none", route };
  }
  if (i.disposition === "routed") {
    return { ...base, primary: route ? "route" : "none", route };
  }
  const covers = coversOf(i);
  const needsReview = i.reason === "coverageEnded" || i.reason === "unverified" || i.github?.stale != null || covers.length > 0;
  if (needsReview) {
    const currentOpen = hasCurrentOpenState(i);
    const target = explicitTargetOf(i);
    const canRelaunch = currentOpen && target !== null;
    const relaunchBlocked = canRelaunch
      ? null
      : !currentOpen
        ? "Relaunch requires a current open check on GitHub."
        : "Relaunch requires an explicit owner/repo#number target.";
    return {
      ...base,
      primary: "review",
      canRelaunch,
      relaunchTarget: canRelaunch ? target : null,
      relaunchBlocked,
      route,
    };
  }
  return { ...base, primary: "launch", canLaunch: true };
}

export const DONE_WORD: Readonly<Record<IssueStep, string>> = { launch: "Launched", dismiss: "Dismissed", restore: "Restored" };

export function actKey(id: string, step: IssueStep): string {
  return `${step}:${id}`;
}

export function findNew(board: { newIssues: readonly NewIssueView[]; dismissedIssues: readonly NewIssueView[] } | null, id: string): NewIssueView | null {
  if (!board) return null;
  return board.newIssues.find((i) => i.id === id) ?? board.dismissedIssues.find((i) => i.id === id) ?? null;
}

export function selectionScopeText(items: readonly NewIssueView[], dismissed: boolean): string {
  const n = items.length;
  if (!n) return "";
  if (dismissed) return `${n} dismissed ${n === 1 ? "report" : "reports"} selected. Restoring returns them to Triage without changing GitHub.`;
  const c = showCounts(items);
  const parts: string[] = [];
  if (c.triage) parts.push(`${c.triage} to triage`);
  if (c.routed) parts.push(`${c.routed} routed`);
  if (c.closed) parts.push(`${c.closed} closed`);
  const mix = parts.length ? ` (${parts.join(", ")})` : "";
  return `${n} ${n === 1 ? "report" : "reports"} selected${mix}. Local dismissal only; GitHub issues stay unchanged and can be restored from Show dismissed.`;
}
