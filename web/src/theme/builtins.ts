import type { Skin } from "./prefs";
import { derive, resolveTheme, type ResolvedTheme, type ThemePalettes } from "./resolve";
import type { Palette } from "./roles";
import type { ThemeFile } from "./schema";
import data from "./builtins.json" with { type: "json" };

export interface BuiltinTheme {
  id: string;
  name: string;
  theme: ResolvedTheme;
  file?: ThemeFile;
}

const DISPATCH: ThemePalettes = data.dispatch as ThemePalettes;

type Shared = "series-1" | "series-2" | "series-3" | "series-4" | "shadow-pop" | "flash";
const SHARED: readonly Shared[] = ["series-1", "series-2", "series-3", "series-4", "shadow-pop", "flash"];

function onDispatch(mode: keyof ThemePalettes, own: Omit<Palette, Shared>): Palette {
  const d = DISPATCH[mode];
  return { ...own, ...Object.fromEntries(SHARED.map((k) => [k, d[k]])) } as Palette;
}

const WORKSPACE: ThemePalettes = {
  dark: onDispatch("dark", data.workspace.dark as Omit<Palette, Shared>),
  light: onDispatch("light", data.workspace.light as Omit<Palette, Shared>),
};

export const PRESET_FILES: Record<string, ThemeFile> = data.presets as Record<string, ThemeFile>;

export const DEFAULT_THEME_ID = "dispatch";

export const BUILTIN_THEMES: readonly BuiltinTheme[] = [
  { id: "dispatch", name: "Dispatch", theme: derive(DISPATCH) },
  { id: "workspace", name: "Workspace", theme: derive(WORKSPACE) },
  ...Object.entries(PRESET_FILES).map(([id, file]) => ({ id, name: file.name, file, theme: resolveTheme(file) })),
];

export const BUILTIN_IDS: readonly string[] = BUILTIN_THEMES.map((t) => t.id);

export const EXACT_BUILTINS: readonly string[] = ["dispatch", "workspace"];

export function builtinTheme(id: string): BuiltinTheme | undefined {
  return BUILTIN_THEMES.find((t) => t.id === id);
}

export function skinTheme(skin: Skin): BuiltinTheme {
  const theme = builtinTheme(skin);
  if (!theme) throw new Error(`no built-in theme for skin ${skin}`);
  return theme;
}
