export type ThemePref = "system" | "dark" | "light";
export type Density = "comfortable" | "compact";
export type Skin = "dispatch" | "workspace";

export interface Prefs {
  theme: ThemePref;
  density: Density;
  skin: Skin;
}

export const PREF_KEYS = {
  theme: "t3board.theme",
  density: "t3board.density",
  skin: "t3board.layout",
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

export function loadPrefs(storage: PrefStorage | null): Prefs {
  const theme = read(storage, PREF_KEYS.theme);
  return {
    theme: theme === "light" || theme === "system" ? theme : "dark",
    density: read(storage, PREF_KEYS.density) === "compact" ? "compact" : "comfortable",
    skin: read(storage, PREF_KEYS.skin) === "workspace" ? "workspace" : "dispatch",
  };
}

export function savePrefs(storage: PrefStorage | null, prefs: Prefs): void {
  try {
    storage?.setItem(PREF_KEYS.theme, prefs.theme);
    storage?.setItem(PREF_KEYS.density, prefs.density);
    storage?.setItem(PREF_KEYS.skin, prefs.skin);
  } catch {
    return;
  }
}

export function resolveDark(theme: ThemePref, systemDark: boolean): boolean {
  return theme === "dark" || (theme === "system" && systemDark);
}

export function applyPrefs(root: HTMLElement, prefs: Prefs, systemDark: boolean): void {
  root.setAttribute("data-theme", resolveDark(prefs.theme, systemDark) ? "dark" : "light");
  root.setAttribute("data-layout", prefs.skin);
  if (prefs.density === "compact") root.setAttribute("data-density", "compact");
  else root.removeAttribute("data-density");
}

export function safeStorage(): PrefStorage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}
