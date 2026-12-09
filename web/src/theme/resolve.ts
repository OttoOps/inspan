import { BLACK, composite, contrast, parseColor, toHex, WHITE, type Rgba } from "./color";
import { bandMisses, contrastMisses } from "./gate";
import { FAMILY_HUE, generate, isDarkCanvas, mirrorCanvas, readable, TEXT_MIN, VEIL_MAX, type Appearance } from "./generate";
import type { Palette, ResolvedPalette, Role } from "./roles";
import { validateThemeFile, validateThemeId, type Problem, type RoleColors, type ThemeFile } from "./schema";

export type ResolvedTheme = Record<Appearance, ResolvedPalette>;
export type ThemePalettes = Record<Appearance, Palette>;

export interface Refusal {
  mode: Appearance;
  role: Role | "header-veil" | "header-focus" | "header-interrupt";
  pair?: string;
  ratio?: number;
  min?: number;
  message: string;
}

const other = (mode: Appearance): Appearance => (mode === "light" ? "dark" : "light");

function overlay(base: Palette, colors: RoleColors | undefined): Palette {
  return colors ? { ...base, ...colors } : base;
}

export function themePalettes(file: ThemeFile): ThemePalettes {
  const mode = file.appearance;
  const second = other(mode);
  const variant = file.variants?.[second];
  const secondCanvas = variant?.canvas ?? mirrorCanvas(file.canvas, second);
  return {
    [mode]: overlay(generate(file.canvas, file.accent), file.colors),
    [second]: overlay(generate(secondCanvas, variant?.accent ?? file.accent), variant?.colors),
  } as ThemePalettes;
}

export function derive(palettes: ThemePalettes): ResolvedTheme {
  const one = (mode: Appearance): ResolvedPalette => {
    const p = palettes[mode];
    const header = parseColor(p.header);
    const darkHeader = header ? isDarkCanvas(header) : mode === "dark";
    const source = palettes[darkHeader ? "dark" : "light"];
    return {
      ...p,
      "header-veil": darkHeader ? "#ffffff" : "#000000",
      "header-focus": source["active-text"],
      "header-interrupt": headerInterrupt(source["interrupt-text"], header, darkHeader),
    };
  };
  return { light: one("light"), dark: one("dark") };
}

function headerInterrupt(text: string, header: Rgba | null, darkHeader: boolean): string {
  const ink = parseColor(text);
  if (!header || !ink) return text;
  const grounds = [header, composite({ ...(darkHeader ? WHITE : BLACK), a: VEIL_MAX }, header)];
  if (grounds.every((g) => contrast(ink, g) >= TEXT_MIN)) return text;
  return toHex(readable(grounds, 4.8, FAMILY_HUE.interrupt, 0.13, darkHeader));
}

export function resolveTheme(file: ThemeFile): ResolvedTheme {
  return derive(themePalettes(file));
}

export function refusals(theme: ResolvedTheme): Refusal[] {
  const out: Refusal[] = [];
  for (const mode of ["dark", "light"] as const) {
    for (const m of bandMisses(theme[mode])) out.push({ mode, role: m.role, message: `${mode}: ${m.message}` });
    for (const m of contrastMisses(theme[mode])) {
      out.push({
        mode,
        role: m.fg,
        pair: m.pair,
        ratio: m.ratio,
        min: m.min,
        message: `${mode}: ${m.fg} reaches ${m.ratio}:1 as ${m.pair}, needs ${m.min}:1`,
      });
    }
  }
  return out;
}

export type ThemeCheck =
  | { ok: true; file: ThemeFile; theme: ResolvedTheme }
  | { ok: false; problems: Problem[]; refusals: Refusal[] };

export function checkTheme(id: unknown, raw: unknown, builtinIds: readonly string[]): ThemeCheck {
  const idProblem = validateThemeId(id, builtinIds);
  const parsed = validateThemeFile(raw);
  if (!parsed.ok || idProblem) {
    return { ok: false, problems: [...(idProblem ? [idProblem] : []), ...(parsed.ok ? [] : parsed.problems)], refusals: [] };
  }
  const theme = resolveTheme(parsed.value);
  const refused = refusals(theme);
  if (refused.length > 0) return { ok: false, problems: [], refusals: refused };
  return { ok: true, file: parsed.value, theme };
}
