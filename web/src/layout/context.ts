import { createContext, useContext, useSyncExternalStore, type RefObject } from "react";
import type { GlanceScope, GlanceState } from "../panes/glance";
import type { WorkbenchController } from "./controller";

export const WorkbenchContext = createContext<WorkbenchController | null>(null);

export function useWorkbench(): WorkbenchController {
  const controller = useContext(WorkbenchContext);
  if (!controller) throw new Error("useWorkbench needs a Workbench above it");
  return controller;
}

export function useWorkbenchValue<T>(select: (controller: WorkbenchController) => T): T {
  const controller = useWorkbench();
  return useSyncExternalStore(controller.subscribe, () => select(controller));
}

export const PreviewContext = createContext(false);
export const PhoneTabsContext = createContext(false);
export const GlanceContext = createContext<boolean | "phone">(false);

export function useGlance(): boolean {
  return !!useContext(GlanceContext);
}

export interface GlanceSelection {
  filter: string;
  scope: GlanceScope | null;
  status: GlanceState | null;
  more: boolean;
}

interface OverviewSlot {
  target: HTMLDivElement | null;
  reset?: RefObject<(() => void) | null>;
  details?: () => void;
  revealInitiatives?: () => void;
  selection?: RefObject<GlanceSelection | null>;
  previewKey?: string;
  onPreview?: (key: string) => void;
}

export const GlanceOverviewSlot = createContext<OverviewSlot | null>(null);
