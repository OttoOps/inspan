import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from "react";

export type InspectTarget = { kind: "init"; key: string } | { kind: "ticket"; key: string; worker: string | null };

export interface Inspector {
  readonly current: InspectTarget | null;
  inspect(target: InspectTarget, from: HTMLElement | null): void;
  close(): void;
}

const NONE: Inspector = { current: null, inspect: () => {}, close: () => {} };

const InspectContext = createContext<Inspector>(NONE);

export function InspectProvider({
  children,
  onInspect,
}: {
  children: ReactNode;
  onInspect?: (target: InspectTarget, from: HTMLElement | null) => void;
}) {
  const [current, setCurrent] = useState<InspectTarget | null>(null);
  const inspect = useCallback(
    (target: InspectTarget, from: HTMLElement | null) => {
      setCurrent(target);
      onInspect?.(target, from);
    },
    [onInspect],
  );
  const close = useCallback(() => setCurrent(null), []);
  const value = useMemo(() => ({ current, inspect, close }), [current, inspect, close]);
  return <InspectContext.Provider value={value}>{children}</InspectContext.Provider>;
}

export function useInspector(): Inspector {
  return useContext(InspectContext);
}

export function isInspected(current: InspectTarget | null, target: InspectTarget): boolean {
  if (!current || current.kind !== target.kind || current.key !== target.key) return false;
  return current.kind === "init" || target.kind === "init" || !current.worker || current.worker === target.worker;
}
