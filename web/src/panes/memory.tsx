import { createContext, useCallback, useContext, useState, useSyncExternalStore, type ReactNode, type UIEvent } from "react";

class Memory {
  private readonly values = new Map<string, unknown>();
  private readonly listeners = new Set<() => void>();
  readonly scrolls = new Map<string, number>();

  get<T>(key: string, initial: T): T {
    return this.values.has(key) ? (this.values.get(key) as T) : initial;
  }

  set(key: string, value: unknown): void {
    this.values.set(key, value);
    for (const l of [...this.listeners]) l();
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };
}

const MemoryContext = createContext<Memory | null>(null);

export function PaneMemoryProvider({ children }: { children: ReactNode }) {
  const [memory] = useState(() => new Memory());
  return <MemoryContext.Provider value={memory}>{children}</MemoryContext.Provider>;
}

export interface PaneScroll {
  ref: (el: HTMLElement | null) => void;
  onScroll: (e: UIEvent<HTMLElement>) => void;
}

export function usePaneScroll(key: string): PaneScroll {
  const memory = useContext(MemoryContext);
  const ref = useCallback(
    (el: HTMLElement | null) => {
      const top = memory?.scrolls.get(key);
      if (el) el.scrollTop = top ?? 0;
    },
    [memory, key],
  );
  const onScroll = useCallback((e: UIEvent<HTMLElement>) => memory?.scrolls.set(key, e.currentTarget.scrollTop), [memory, key]);
  return { ref, onScroll };
}

export type PaneMemorySet<T> = (next: T | ((current: T) => T)) => void;

export function usePaneMemory<T>(key: string, initial: T): [T, PaneMemorySet<T>] {
  const memory = useContext(MemoryContext);
  const [local, setLocal] = useState(initial);
  const subscribe = memory ? memory.subscribe : () => () => {};
  const value = useSyncExternalStore(subscribe, () => (memory ? memory.get(key, initial) : local));
  const set = useCallback<PaneMemorySet<T>>(
    (next) => {
      if (!memory) return setLocal(next);
      memory.set(key, next instanceof Function ? next(memory.get(key, initial)) : next);
    },
    [memory, key, initial],
  );
  return [value, set];
}
