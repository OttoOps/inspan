import { createContext, useContext, useEffect } from "react";

export type RevealPane = (id: string) => void;

export const PaneNavContext = createContext<RevealPane>(() => {});

export function useRevealPane(): RevealPane {
  return useContext(PaneNavContext);
}

export type OwnsPane = (id: string) => boolean;

export class PaneNavHost {
  private target: RevealPane | null = null;
  private owner: OwnsPane | null = null;
  private pending: string | null = null;
  private readonly watchers = new Set<RevealPane>();

  watch(listener: RevealPane): () => void {
    this.watchers.add(listener);
    return () => void this.watchers.delete(listener);
  }

  owns(id: string): boolean {
    return this.owner?.(id) ?? false;
  }

  readonly reveal: RevealPane = (id) => {
    if (this.target) this.target(id);
    else this.pending = id;
    for (const watcher of [...this.watchers]) watcher(id);
  };

  register(target: RevealPane, owns: OwnsPane | null = null): () => void {
    this.target = target;
    this.owner = owns;
    const wanted = this.pending;
    this.pending = null;
    if (wanted) target(wanted);
    return () => {
      if (this.target !== target) return;
      this.target = null;
      this.owner = null;
    };
  }
}

export const PaneNavHostContext = createContext<PaneNavHost | null>(null);

export function useRegisterReveal(reveal: RevealPane, owns: OwnsPane | null = null): void {
  const host = useContext(PaneNavHostContext);
  useEffect(() => host?.register(reveal, owns), [host, reveal, owns]);
}
