export type ThemePref = "system" | "dark" | "light";
export type Density = "comfortable" | "compact";
export type Skin = "dispatch" | "workspace";

export interface Prefs {
  theme: ThemePref;
  density: Density;
  skin: Skin;
  labels: boolean;
}

export const PREF_KEYS = {
  theme: "t3board.theme",
  density: "t3board.density",
  skin: "t3board.layout",
  labels: "t3board.labels",
} as const;

export interface PrefStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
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

export function loadPrefs(storage: PrefStorage | null, fallbackSkin: Skin = "dispatch"): Prefs {
  const theme = read(storage, PREF_KEYS.theme);
  const skin = read(storage, PREF_KEYS.skin);
  return {
    theme: theme === "light" || theme === "system" ? theme : "dark",
    density: read(storage, PREF_KEYS.density) === "compact" ? "compact" : "comfortable",
    skin: skin === "workspace" || skin === "dispatch" ? skin : fallbackSkin,
    labels: read(storage, PREF_KEYS.labels) === "on",
  };
}

export function savePrefs(storage: PrefStorage | null, prefs: Partial<Prefs>): void {
  try {
    for (const key of ["theme", "density", "skin"] as const) {
      const value = prefs[key];
      if (value) storage?.setItem(PREF_KEYS[key], value);
    }
    if (prefs.labels !== undefined) storage?.setItem(PREF_KEYS.labels, prefs.labels ? "on" : "off");
  } catch {
    return;
  }
}

export function themeColor(dark: boolean, skin: Skin): string {
  if (skin === "workspace") return dark ? "#0d1117" : "#ffffff";
  return dark ? "#131c2b" : "#182232";
}

export function resolveDark(theme: ThemePref, systemDark: boolean): boolean {
  return theme === "dark" || (theme === "system" && systemDark);
}

export function applyPrefs(root: HTMLElement, prefs: Prefs, systemDark: boolean): void {
  const dark = resolveDark(prefs.theme, systemDark);
  root.ownerDocument.querySelector('meta[name="theme-color"]')?.setAttribute("content", themeColor(dark, prefs.skin));
  root.setAttribute("data-theme", dark ? "dark" : "light");
  root.setAttribute("data-layout", prefs.skin);
  if (prefs.density === "compact") root.setAttribute("data-density", "compact");
  else root.removeAttribute("data-density");
  if (prefs.labels) root.setAttribute("data-labels", "on");
  else root.removeAttribute("data-labels");
}

export function safeStorage(): PrefStorage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}
