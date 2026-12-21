import { createContext, useContext, useSyncExternalStore } from "react";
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

export const PhoneTabsContext = createContext(false);
export const GlanceContext = createContext<boolean | "phone">(false);

export function useGlance(): boolean {
  return !!useContext(GlanceContext);
}

interface OverviewSlot {
  target: HTMLDivElement | null;
  place?: (slot: HTMLDivElement | null) => void;
}

export const GlanceOverviewSlot = createContext<OverviewSlot | null>(null);
