import type { IssueStep } from "../api/board";
import type { Disposition } from "../api/generated/Disposition";
import type { IssueCover } from "../api/generated/IssueCover";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { RouteKind } from "../api/generated/RouteKind";
import type { Desc } from "../filter/match";
import { changeRef, onForge } from "../forge";
import type { MarkState } from "./Mark";
import { safeUrl } from "./needs";
import type { TreePr } from "./tickets";

export const NEW_BY = ["repo", "thread", "newest"] as const;
export type NewBy = (typeof NEW_BY)[number];
export const NEW_BY_LABEL: Readonly<Record<NewBy, string>> = { repo: "Repository", thread: "Filing thread", newest: "Newest" };
export const NEW_BY_WORD: Readonly<Record<NewBy, string>> = { repo: "repository", thread: "filing thread", newest: "newest first" };
export const NEW_BY_KEY = "t3board.newBy";

export const NEW_SHOWS = ["triage", "routed", "closed", "all"] as const;
export type NewShow = (typeof NEW_SHOWS)[number];
export const NEW_SHOW_LABEL: Readonly<Record<NewShow, string>> = { triage: "To triage", routed: "Routed", closed: "Closed", all: "All" };
export const NEW_SHOW_WORD: Readonly<Record<NewShow, string>> = { triage: "to triage", routed: "routed", closed: "closed", all: "new" };

export function inShow(i: NewIssueView, show: NewShow): boolean {
  return show === "all" || i.disposition === show;
}

export function showCounts(list: readonly NewIssueView[]): Record<NewShow, number> {
  const n: Record<NewShow, number> = { triage: 0, routed: 0, closed: 0, all: list.length };
  for (const i of list) if (i.disposition !== "dismissed") n[i.disposition]++;
  return n;
}

export const DISPOSITION_MARK: Readonly<Record<Disposition, readonly [MarkState, string]>> = {
  triage: ["wait", "to triage"],
  routed: ["run", "routed"],
  closed: ["done", "closed"],
  dismissed: ["idle", "dismissed"],
};

export function rowWhy(i: NewIssueView): string | null {
  if (i.dismissed || i.disposition === "dismissed") return null;
  if (i.disposition === "triage" && (i.reason === "open" || i.reason === "unchecked")) return null;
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
  id: string | null;
}

export function routeOf(i: NewIssueView): RouteView | null {
  const r = i.disposition === "routed" ? i.route : null;
  if (!r) return null;
  const href = safeUrl(r.url);
  const t3 = safeUrl(r.link);
  const base = { issue: i.label, kind: r.kind, label: r.label, href: null, t3, thread: r.thread, id: r.id };
  switch (r.kind) {
    case "pr":
      return { ...base, href, word: `Open ${r.label}`, said: href ? `Follow ${i.label} in ${r.label} ${onForge(href)}` : `Follow ${i.label} in ${r.label}` };
    case "worker":
      return { ...base, word: "Open worker", said: `Follow ${i.label} in worker ${r.label}` };
    case "ticket":
      return { ...base, word: `Open ${r.label}`, said: `Follow ${i.label} under ticket ${r.label}` };
    case "card":
      return { ...base, word: r.id ? `Go to card ${r.id}` : "Go to Needs you", said: `Answer the card about ${i.label} in Needs you${r.id ? `, card ${r.id}` : ""}` };
    case "run":
      return { ...base, word: r.id ? `Go to ${r.id}` : "Go to Flow runs", said: `Follow ${i.label} in ${r.id ? `flow run ${r.id}` : "the flow run"} for ${r.label}` };
    case "queue":
      return { ...base, word: "Go to flow queue", said: `Follow ${i.label} in the flow queue` };
  }
}

export interface NewGroup {
  id: string;
  name: string;
  rows: NewIssueView[];
}

export function newAt(i: NewIssueView): number {
  return Date.parse((i.dismissed ? i.dismissedAt : i.at) ?? "") || 0;
}

export function newGroups(list: readonly NewIssueView[], by: NewBy): NewGroup[] {
  const sorted = [...list].sort((a, b) => newAt(b) - newAt(a));
  if (by === "newest") return [{ id: "newest", name: "", rows: sorted }];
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
  if (c.kind === "merged" && n) return { mark: "pr-merged", word: `Fixed by ${ref}`, said: `Fixed by ${ref}${from}` };
  if (c.kind === "pr" && n) return { mark: "pr-review", word: `${ref} open`, said: `${ref} is open${from}` };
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

export function newDesc(i: NewIssueView): Desc {
  return { place: i.repo ? { id: "", repo: i.repo, title: "" } : null, phase: null, text: [i.label, i.repo ? refOf(i) : null, i.repo, i.title, i.note, i.threadTitle] };
}

export interface NewLabels {
  primary: boolean;
  launch: string;
  launchSaid: string;
  flip: string;
  flipSaid: string;
  flipStep: IssueStep;
}

export function newLabels(i: NewIssueView): NewLabels {
  const covers = coversOf(i);
  const first = covers[0] ? coverOf(covers[0]) : null;
  const handled = i.disposition === "routed" || i.disposition === "closed";
  const launchSaid = handled
    ? `Launch another ticket for ${i.label}, already ${i.disposition}: ${i.why}`
    : first
      ? `Launch another ticket for ${i.label}, already covered: ${first.said}`
      : `Launch a ticket for ${i.label}`;
  return {
    primary: !handled,
    launch: handled || first ? "Launch anyway" : "Launch",
    launchSaid,
    flip: i.dismissed ? "Restore" : "Dismiss",
    flipSaid: `${i.dismissed ? "Restore" : "Dismiss"} ${i.label}`,
    flipStep: i.dismissed ? "restore" : "dismiss",
  };
}

export const DONE_WORD: Readonly<Record<IssueStep, string>> = { launch: "Launched", dismiss: "Dismissed", restore: "Restored" };

export function actKey(id: string, step: IssueStep): string {
  return `${step}:${id}`;
}

export function findNew(board: { newIssues: readonly NewIssueView[]; dismissedIssues: readonly NewIssueView[] } | null, id: string): NewIssueView | null {
  if (!board) return null;
  return board.newIssues.find((i) => i.id === id) ?? board.dismissedIssues.find((i) => i.id === id) ?? null;
}
