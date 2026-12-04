import { createContext, useContext, useEffect } from "react";

export type RevealPane = (id: string) => void;

export const PaneNavContext = createContext<RevealPane>(() => {});

export function useRevealPane(): RevealPane {
  return useContext(PaneNavContext);
}

export class PaneNavHost {
  private target: RevealPane | null = null;
  private pending: string | null = null;

  readonly reveal: RevealPane = (id) => {
    if (this.target) this.target(id);
    else this.pending = id;
  };

  register(target: RevealPane): () => void {
    this.target = target;
    const wanted = this.pending;
    this.pending = null;
    if (wanted) target(wanted);
    return () => {
      if (this.target === target) this.target = null;
    };
  }
}

export const PaneNavHostContext = createContext<PaneNavHost | null>(null);

export function useRegisterReveal(reveal: RevealPane): void {
  const host = useContext(PaneNavHostContext);
  useEffect(() => host?.register(reveal), [host, reveal]);
}
