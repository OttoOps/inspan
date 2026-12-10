import { createContext, useContext } from "react";
import type { Prefs, PrefsPatch } from "./prefs";

export interface PrefsControl {
  prefs: Prefs;
  setPrefs: (patch: PrefsPatch) => void;
  openThemes?: () => void;
}

export const PrefsContext = createContext<PrefsControl | null>(null);

export function useOptionalPrefs(): PrefsControl | null {
  return useContext(PrefsContext);
}
