import { builtinTheme, skinTheme } from "./builtins";
import { cssVar } from "./roles";

export type ThemePref = "system" | "dark" | "light";
export type Density = "comfortable" | "compact";
export type Skin = "dispatch" | "workspace";

export interface Prefs {
  theme: ThemePref;
  density: Density;
  skin: Skin;
  layout: Skin | null;
  labels: boolean;
}

export const SKIN_WORD: Record<Skin, string> = { dispatch: "Dispatch", workspace: "Workspace" };

export type PrefsPatch = Partial<Omit<Prefs, "skin">>;

export const PREF_KEYS = {
  theme: "t3board.theme",
  density: "t3board.density",
  skin: "t3board.layout",
  labels: "t3board.labels",
} as const;

export interface PrefStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

function isSkin(value: string): value is Skin {
  return value === "workspace" || value === "dispatch";
}

function read(storage: PrefStorage | null, key: string): string {
  try {
    return storage?.getItem(key) ?? "";
  } catch {
    return "";
  }
}

export function serverSkin(doc: Document = document): Skin {
  return doc.querySelector<HTMLMetaElement>('meta[name="inspan-layout"]')?.content === "workspace" ? "workspace" : "dispatch";
}

export interface ServerTheme {
  light: string | null;
  dark: string | null;
}

export const NO_SERVER_THEME: ServerTheme = { light: null, dark: null };

export function serverTheme(doc: Document = document): ServerTheme {
  const link = doc.querySelector<HTMLLinkElement>('link#inspan-theme[rel="stylesheet"]');
  return { light: link?.dataset.light || null, dark: link?.dataset.dark || null };
}

export function activeThemeId(server: ServerTheme, dark: boolean, skin: Skin): string {
  return server[dark ? "dark" : "light"] ?? skin;
}

export function loadPrefs(storage: PrefStorage | null, fallbackSkin: Skin = "dispatch"): Prefs {
  const theme = read(storage, PREF_KEYS.theme);
  const stored = read(storage, PREF_KEYS.skin);
  const layout = isSkin(stored) ? stored : null;
  return {
    theme: theme === "light" || theme === "system" ? theme : "dark",
    density: read(storage, PREF_KEYS.density) === "compact" ? "compact" : "comfortable",
    skin: layout ?? fallbackSkin,
    layout,
    labels: read(storage, PREF_KEYS.labels) === "on",
  };
}

export function savePrefs(storage: PrefStorage | null, prefs: PrefsPatch): void {
  try {
    for (const key of ["theme", "density"] as const) {
      const value = prefs[key];
      if (value) storage?.setItem(PREF_KEYS[key], value);
    }
    if (prefs.layout !== undefined) {
      if (prefs.layout) storage?.setItem(PREF_KEYS.skin, prefs.layout);
      else storage?.removeItem(PREF_KEYS.skin);
    }
    if (prefs.labels !== undefined) storage?.setItem(PREF_KEYS.labels, prefs.labels ? "on" : "off");
  } catch {
    return;
  }
}

export function withPatch(prefs: Prefs, patch: PrefsPatch, fallbackSkin: Skin): Prefs {
  const next = { ...prefs, ...patch };
  return patch.layout === undefined ? next : { ...next, skin: patch.layout ?? fallbackSkin };
}

export function themeColor(dark: boolean, skin: Skin, server: ServerTheme = NO_SERVER_THEME): string {
  const theme = builtinTheme(activeThemeId(server, dark, skin)) ?? skinTheme(skin);
  return theme.theme[dark ? "dark" : "light"].header;
}

function paintedHeader(root: HTMLElement): string {
  const view = root.ownerDocument.defaultView;
  return view ? view.getComputedStyle(root).getPropertyValue(cssVar("header")).trim() : "";
}

export function resolveDark(theme: ThemePref, systemDark: boolean): boolean {
  return theme === "dark" || (theme === "system" && systemDark);
}

export function applyPrefs(root: HTMLElement, prefs: Prefs, systemDark: boolean, server: ServerTheme = serverTheme(root.ownerDocument)): void {
  const dark = resolveDark(prefs.theme, systemDark);
  root.setAttribute("data-theme", dark ? "dark" : "light");
  root.setAttribute("data-layout", prefs.skin);
  if (prefs.density === "compact") root.setAttribute("data-density", "compact");
  else root.removeAttribute("data-density");
  if (prefs.labels) root.setAttribute("data-labels", "on");
  else root.removeAttribute("data-labels");
  const color = paintedHeader(root) || themeColor(dark, prefs.skin, server);
  root.ownerDocument.querySelector('meta[name="theme-color"]')?.setAttribute("content", color);
}

export function safeStorage(): PrefStorage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}
