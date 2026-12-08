import type { IssueStep } from "../api/board";
import type { IssueCover } from "../api/generated/IssueCover";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { Desc } from "../filter/match";
import { changeRef } from "../forge";
import type { MarkState } from "./Mark";
import { safeUrl } from "./needs";
import type { TreePr } from "./tickets";

export const NEW_BY = ["repo", "thread", "newest"] as const;
export type NewBy = (typeof NEW_BY)[number];
export const NEW_BY_LABEL: Readonly<Record<NewBy, string>> = { repo: "Repository", thread: "Filing thread", newest: "Newest" };
export const NEW_BY_WORD: Readonly<Record<NewBy, string>> = { repo: "repository", thread: "filing thread", newest: "newest first" };
export const NEW_BY_KEY = "t3board.newBy";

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
  launch: string;
  launchSaid: string;
  flip: string;
  flipSaid: string;
  flipStep: IssueStep;
}

export function newLabels(i: NewIssueView): NewLabels {
  const covers = coversOf(i);
  const first = covers[0] ? coverOf(covers[0]) : null;
  return {
    launch: first ? "Launch anyway" : "Launch",
    launchSaid: first ? `Launch another ticket for ${i.label}, already covered: ${first.said}` : `Launch a ticket for ${i.label}`,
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
