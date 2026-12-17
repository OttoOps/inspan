import type { BlockedIssue } from "../api/generated/BlockedIssue";
import type { FlowIssue } from "../api/generated/FlowIssue";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { FLOW_FORGE } from "../forge";
import { flowPhase, nodeById, readySlots, runOpen, slotsLine, type Slot } from "./queue";

export type LeadKind = "loading" | "off" | "disabled" | "error" | "next" | "nomatch" | "blocked" | "skipped" | "runs" | "empty";

export interface Lead {
  kind: LeadKind;
  line: string;
  next: FlowIssue | null;
  slot: Slot | null;
  card: string | null;
  bottleneck: GraphNode | null;
  ready: number;
  waiting: number | null;
  waitingShown: number | string | null;
  skipped: number;
  openRuns: number | null;
  runs: number;
  slots: string | null;
}

export interface LeadInput {
  flowOn: boolean;
  v: FlowView | null;
  error: string | null;
  cards: readonly PlacedCard[];
  filtering: boolean;
  match: (i: FlowIssue | BlockedIssue, phase: readonly string[]) => boolean;
  count: (n: number, total: number) => number | string;
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

const BLANK: Omit<Lead, "kind" | "line"> = {
  next: null,
  slot: null,
  card: null,
  bottleneck: null,
  ready: 0,
  waiting: null,
  waitingShown: null,
  skipped: 0,
  openRuns: null,
  runs: 0,
  slots: null,
};

export const LEAD_OFF = `The flow queue is off, so nothing starts on its own. Plan work launches an issue now.`;

function waitLine(blocked: number, runs: number): string {
  const held = `${plural(blocked, "issue waits", "issues wait")} on other work`;
  return runs ? `Nothing can start yet: ${held}, and ${plural(runs, "run is", "runs are")} open.` : `Nothing can start yet: ${held}.`;
}

export function leadOf({ flowOn, v, error, cards, filtering, match, count }: LeadInput): Lead {
  if (!flowOn) return { ...BLANK, kind: "off", line: LEAD_OFF };
  if (!v) {
    if (error) return { ...BLANK, kind: "error", line: `Could not read the flow queue from ${FLOW_FORGE.name}.` };
    return { ...BLANK, kind: "loading", line: "Reading the flow queue." };
  }
  if (!v.enabled) return { ...BLANK, kind: "disabled", line: "The flow queue is not enabled, so nothing starts on its own." };

  const runs = v.runs ?? [];
  const openRuns = runs.filter(runOpen).length;
  const slots = readySlots(v.queue, v.free, cards);
  const shownBlocked = v.blocked.filter((b) => match(b, flowPhase(v, b, ["blocked"]))).length;
  const base = {
    ...BLANK,
    ready: v.queue.length,
    waiting: v.blocked.length,
    waitingShown: count(shownBlocked, v.blocked.length),
    skipped: v.skipped.length,
    openRuns,
    runs: runs.length,
    slots: slotsLine(v),
  };

  if (v.queue.length) {
    const at = v.queue.findIndex((i) => match(i, flowPhase(v, i, ["ready"])));
    const next = at < 0 ? null : (v.queue[at] ?? null);
    if (!next) {
      return { ...base, kind: "nomatch", line: `No ready issues match the filter. ${plural(v.queue.length, "issue is", "issues are")} ready in all.` };
    }
    const slot = slots[at] ?? null;
    const card = slot?.card ?? null;
    const line = card
      ? "Offered a free slot. Answer its launch card in Needs you."
      : slot?.wait
        ? "Ready, and waits for a flow slot to open."
        : "Ready, with a flow slot free.";
    return { ...base, kind: "next", line: filtering && at > 0 ? `${line} First ready issue that matches the filter.` : line, next, slot, card };
  }

  if (v.blocked.length) {
    const bottleneck = nodeById(v, v.topBottleneck?.issueId);
    return { ...base, kind: "blocked", line: waitLine(v.blocked.length, openRuns), bottleneck };
  }
  if (v.skipped.length) return { ...base, kind: "skipped", line: `Nothing is ready. The flow skipped ${plural(v.skipped.length, "issue")}.` };
  if (openRuns) return { ...base, kind: "runs", line: `Nothing is queued, and ${plural(openRuns, "run is", "runs are")} open.` };
  return {
    ...base,
    kind: "empty",
    line: "The queue is empty. Open issues in the covered repositories join it when they match the flow's opt-in. Plan work launches one now.",
  };
}
