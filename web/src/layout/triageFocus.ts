import { createContext, useContext } from "react";

export const FOCUS_PANE = "needs";
export const FOCUS_KEY = "f";

export interface TriageFocus {
  on: boolean;
  can: boolean;
  toggle(): void;
  leave(): void;
  lost(): void;
}

const IDLE: TriageFocus = { on: false, can: false, toggle: () => {}, leave: () => {}, lost: () => {} };

export const TriageFocusContext = createContext<TriageFocus>(IDLE);

export function useTriageFocus(): TriageFocus {
  return useContext(TriageFocusContext);
}
