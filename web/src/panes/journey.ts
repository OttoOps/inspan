import type { PlacedCard } from "../api/generated/PlacedCard";
import { expectedWait, unread } from "./initiatives";
import type { ProjectSource } from "./projects";
import type { MarkState } from "./Mark";
import { livePr, prVerdict, type PrRow } from "./prs";
import { ownState, sinceMins, type Ticket, type TicketRow, type TreePr } from "./tickets";

export const STAGES = ["Launch", "Build", "Review", "Merge"] as const;
export const LANDED = STAGES.length;
const SILENT_MINS: readonly number[] = [10, 60, 60, 60];

const SHUT = new Set(["merged", "closed"]);
const READY = new Set(["ready", "queued"]);

export function ticketStage(t: Ticket): number {
  if (t.done) return LANDED;
  const verdicts = [t, ...(t.workers ?? []).filter((w) => !w.done)].flatMap((x) => {
    const pr = livePr(x.pr);
    return pr ? [prVerdict(pr)] : [];
  });
  const open = verdicts.filter((v) => !SHUT.has(v));
  if (open.some((v) => READY.has(v))) return 3;
  if (open.length) return 2;
  if (t.joined === false || (ownState(t.status) === "launch" && !(t.workers ?? []).length)) return 0;
  return 1;
}

export function prStage(r: PrRow): number {
  if (r.merged) return LANDED;
  if (!r.pr) return 1;
  return READY.has(prVerdict(r.pr)) ? 3 : 2;
}

export function stageWord(at: number): string {
  return STAGES[at] ?? "Done";
}

const PACED: ReadonlySet<string> = new Set(["run", "launch", "wait", "idle"]);

export function silentAt(at: number, state: string, mins: number | null, cards: readonly PlacedCard[] = []): boolean {
  const limit = SILENT_MINS[at];
  return limit !== undefined && mins !== null && !cards.length && PACED.has(state) && mins > limit;
}

export function stalledIn({ t, st, open, watcher }: Pick<TicketRow, "t" | "st" | "open" | "watcher">, now: number, stallMins: number): boolean {
  if (watcher || open.length || unread(t) || expectedWait(t)) return false;
  const quiet = sinceMins(t, now);
  return st !== "wait" && quiet !== null && quiet >= stallMins && silentAt(ticketStage(t), st, quiet);
}

export type Stalls = (r: Pick<TicketRow, "t" | "st" | "open" | "watcher">) => boolean;

export function stallsOf({ board, read }: Pick<ProjectSource, "board" | "read">): Stalls {
  if (board.service?.t3?.connected === false) return () => false;
  return (r) => stalledIn(r, read, board.stallThresholdMins ?? 240);
}

export function prChecks(pr: TreePr | null | undefined): [MarkState, string][] {
  const r = pr?.readiness;
  if (!r) return [];
  const out: [MarkState, string][] = [];
  if (r.isDraft) out.push(["pr-open", "Draft"]);
  if (r.checks === "passing") out.push(["done", "Checks passing"]);
  else if (r.checks === "failing") out.push(["alert", "Checks failing"]);
  else if (r.checks === "pending") out.push(["pr-review", "Checks running"]);
  if (r.reviewDecision === "APPROVED") out.push(["done", "Approved"]);
  else if (r.reviewDecision === "CHANGES_REQUESTED") out.push(["alert", "Changes requested"]);
  else if (r.reviewDecision === "REVIEW_REQUIRED") out.push(["pr-review", "Review required"]);
  if (r.mergeStateStatus === "DIRTY") out.push(["alert", "Merge conflict"]);
  else if (r.mergeStateStatus === "BEHIND") out.push(["pr-review", "Behind base"]);
  else if (r.mergeStateStatus === "CLEAN") out.push(["done", "Mergeable"]);
  return out;
}
