import { createContext, useContext } from "react";
import type { OpenVsxClient, ThemeClient, ThemeSessionClient } from "../api/themes";
import type { ThemeLibrary } from "./library";
import type { Prefs, PrefsPatch } from "./prefs";

export interface PrefsControl {
  prefs: Prefs;
  setPrefs: (patch: PrefsPatch) => void;
  openThemes?: () => void;
  themeClients?: { themes: ThemeClient; openVsx: OpenVsxClient; library: ThemeLibrary; sessions?: ThemeSessionClient };
}

export const PrefsContext = createContext<PrefsControl | null>(null);

export function useOptionalPrefs(): PrefsControl | null {
  return useContext(PrefsContext);
}
