import { createContext, useContext } from "react";

export type RevealPane = (id: string) => void;

export const PaneNavContext = createContext<RevealPane>(() => {});

export function useRevealPane(): RevealPane {
  return useContext(PaneNavContext);
}
