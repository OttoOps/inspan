import type { ComponentType } from "react";
import type { IconName } from "./icons";

export type Urgency = "blocker" | "gate" | "clear";

export interface PaneSummary {
  count: number | string | null;
  text: string;
  urgency: Urgency | null;
  title?: string | undefined;
  folded?: string | undefined;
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
  Tools?: ComponentType;
  useShown?: () => boolean;
  useHold?: () => boolean;
}

export const PANE_BAR = 40;
export const PANE_BORDER = 1;
export const PANE_INSET = 4;
export const COLLAPSED_SIZE = PANE_BAR + 2 * PANE_BORDER + 2 * PANE_INSET;
