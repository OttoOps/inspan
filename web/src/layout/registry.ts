import type { ComponentType } from "react";
import type { IconName } from "./icons";

export type Urgency = "blocker" | "gate" | "clear";

export interface PaneTally {
  tone: "blocker" | "gate" | "stalled";
  n: number;
  word: string;
  parts?: string | undefined;
}

export interface PaneSummary {
  count: number | string | null;
  text: string;
  urgency: Urgency | null;
  title?: string | undefined;
  folded?: string | undefined;
  uncounted?: boolean | undefined;
  tallies?: readonly PaneTally[] | undefined;
  note?: string | undefined;
}

export function tallied(count: PaneSummary["count"], given: readonly PaneTally[], note = ""): PaneSummary {
  const tallies = given.filter((t) => t.n > 0);
  const urgency = (["blocker", "gate"] as const).find((tone) => tallies.some((t) => t.tone === tone)) ?? null;
  const text = [note, ...tallies.map((t) => `${t.n} ${t.word}`)].filter(Boolean).join(" · ");
  return { count, text, urgency, tallies, note };
}

export interface PaneConstraints {
  minimumWidth: number;
  minimumHeight: number;
  maximumWidth?: number;
  maximumHeight?: number;
}

export interface PaneSpec {
  id: string;
  title: string;
  short?: string;
  icon: IconName;
  constraints: PaneConstraints;
  Body: ComponentType;
  useSummary: () => PaneSummary;
  quietCount?: boolean;
  Tools?: ComponentType;
  useShown?: () => boolean;
  useHold?: () => boolean;
}

export function countUrgency(summary: PaneSummary, quiet = false): Urgency | undefined {
  return quiet && summary.urgency === "gate" ? undefined : (summary.urgency ?? undefined);
}

export const COARSE_POINTER = "(pointer: coarse)";

export function coarsePointer(): boolean {
  return typeof window !== "undefined" && typeof window.matchMedia === "function" && window.matchMedia(COARSE_POINTER).matches;
}

export const PANE_BAR = 40;
export const PANE_BORDER = 1;
export const PANE_INSET = 4;
export const COLLAPSED_SIZE = PANE_BAR + 2 * PANE_BORDER + 2 * PANE_INSET;
