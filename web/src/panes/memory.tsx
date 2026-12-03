import { createContext, useCallback, useContext, useState, useSyncExternalStore, type ReactNode } from "react";

class Memory {
  private readonly values = new Map<string, unknown>();
  private readonly listeners = new Set<() => void>();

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

export function usePaneMemory<T>(key: string, initial: T): [T, (value: T) => void] {
  const memory = useContext(MemoryContext);
  const [local, setLocal] = useState(initial);
  const subscribe = memory ? memory.subscribe : () => () => {};
  const value = useSyncExternalStore(subscribe, () => (memory ? memory.get(key, initial) : local));
  const set = useCallback((next: T) => (memory ? memory.set(key, next) : setLocal(next)), [memory, key]);
  return [value, set];
}
