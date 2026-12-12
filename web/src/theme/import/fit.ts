import { fromOklch, luminance, parseColor, toHex, toOklch } from "../color";
import { bandMisses, contrastMisses, HEADER_VEILED, type ContrastMiss } from "../gate";
import type { Appearance } from "../generate";
import { derive, themePalettes, type ThemePalettes } from "../resolve";
import { isRole, type ResolvedPalette, type Role } from "../roles";
import type { Problem, RoleColors, ThemeFile } from "../schema";
import { otherMode, veilOver, type Origin } from "./draft";

const STEP = 0.01;

const DERIVED_FROM: Readonly<Record<string, Role>> = { "header-focus": "active-text", "header-interrupt": "interrupt-text" };
const owner = (slot: string): string => DERIVED_FROM[slot] ?? slot;
const backing = (slot: string): string => (slot === HEADER_VEILED ? "header" : slot);
const bandBacking = (slot: string): string => (slot in DERIVED_FROM ? "header" : owner(slot));
const MAX_ROUNDS = 64;

export type Fitted = { ok: true; file: ThemeFile; moved: string[] } | { ok: false; problems: Problem[] };

function colorsOf(file: ThemeFile, mode: Appearance): RoleColors {
  return (mode === file.appearance ? file.colors : file.variants?.[mode]?.colors) ?? {};
}

function withRole(file: ThemeFile, mode: Appearance, role: Role, hex: string): ThemeFile {
  const current = colorsOf(file, mode);
  const linked = role === "header" && current.header && current["header-hover"] === veilOver(current.header);
  const patch: RoleColors = linked ? { [role]: hex, "header-hover": veilOver(hex) } : { [role]: hex };
  if (mode === file.appearance) return { ...file, colors: { ...file.colors, ...patch } };
  const variant = file.variants?.[mode] ?? {};
  return { ...file, variants: { ...file.variants, [mode]: { ...variant, colors: { ...variant.colors, ...patch } } } };
}

function bare(file: ThemeFile): ThemeFile {
  const { colors: _colors, variants, ...rest } = file;
  if (!variants) return rest;
  const out: NonNullable<ThemeFile["variants"]> = {};
  for (const mode of ["light", "dark"] as const) {
    const v = variants[mode];
    if (v) out[mode] = { ...(v.canvas ? { canvas: v.canvas } : {}), ...(v.accent ? { accent: v.accent } : {}) };
  }
  return { ...rest, variants: out };
}

function resolved(base: ThemePalettes, file: ThemeFile): Record<Appearance, ResolvedPalette> {
  return derive({
    light: { ...base.light, ...colorsOf(file, "light") },
    dark: { ...base.dark, ...colorsOf(file, "dark") },
  });
}

function involving(palette: ResolvedPalette, role: Role): number {
  return (
    contrastMisses(palette).filter((m) => owner(m.fg) === role || backing(m.bg) === role).length +
    bandMisses(palette).filter((m) => owner(m.role) === role || bandBacking(m.role) === role).length
  );
}

function slotColor(palette: ResolvedPalette, slot: ContrastMiss["bg"]): string {
  return slot === HEADER_VEILED ? palette.header : palette[slot];
}

function move(base: ThemePalettes, file: ThemeFile, mode: Appearance, role: Role, against: string): ThemeFile | null {
  const own = parseColor(colorsOf(file, mode)[role]!)!;
  const other = parseColor(against);
  const start = toOklch(own);
  const up = other ? luminance(own) >= luminance(other) : mode === "dark";
  for (const lighter of [up, !up]) {
    for (let step = 1; ; step++) {
      const l = start.l + (lighter ? step : -step) * STEP;
      if (l < 0 || l > 1) break;
      const next = withRole(file, mode, role, toHex({ ...fromOklch({ l, c: start.c, h: start.h }), a: own.a }));
      if (involving(resolved(base, next)[mode], role) === 0) return next;
    }
  }
  return null;
}

const FITS_MAX = 64;
const fits = new Map<string, Fitted>();

export function fit(input: ThemeFile, origins: Record<Appearance, Origin>): Fitted {
  const { name, source, ...colors } = input;
  const key = JSON.stringify([colors, origins]);
  let found = fits.get(key);
  if (found) fits.delete(key);
  else found = search(input, origins);
  fits.set(key, found);
  if (fits.size > FITS_MAX) fits.delete(fits.keys().next().value!);
  const copy = structuredClone(found);
  if (!copy.ok) return copy;
  const file: ThemeFile = { ...copy.file, name, source };
  if (source === undefined) delete file.source;
  return { ...copy, file };
}

function search(input: ThemeFile, origins: Record<Appearance, Origin>): Fitted {
  const base = themePalettes(bare(input));
  let file = input;
  const moved = new Set<string>();
  const where = (mode: Appearance, role: string) => origins[mode][role as Role] ?? (role === "canvas" ? origins[mode].canvas : undefined);
  const canvasOf = (mode: Appearance) => origins[mode].canvas ?? origins[input.appearance].canvas ?? "canvas";
  for (let round = 0; round < MAX_ROUNDS; round++) {
    const theme = resolved(base, file);
    const problems: Problem[] = [];
    let next: { mode: Appearance; tries: Array<readonly [Role, string]>; miss: ContrastMiss; band?: string } | null = null;
    for (const mode of [file.appearance, otherMode(file.appearance)]) {
      const palette = theme[mode];
      const own = colorsOf(file, mode);
      for (const b of bandMisses(palette)) {
        const header = bandBacking(b.role);
        if (header === "header" && own.header) {
          next ??= { mode, tries: [["header", palette[b.role]]], miss: { pair: b.role, fg: b.role, bg: "header", ratio: 0, min: 0 }, band: b.message };
          continue;
        }
        problems.push({ path: where(mode, owner(b.role)) ?? canvasOf(mode), message: `${mode}: ${b.message}` });
      }
      for (const m of contrastMisses(palette)) {
        const fg = owner(m.fg);
        const tries: Array<readonly [Role, string]> = [];
        if (isRole(fg) && own[fg]) tries.push([fg, slotColor(palette, m.bg)]);
        const bg = backing(m.bg);
        if (isRole(bg) && own[bg]) tries.push([bg, palette[m.fg]]);
        if (tries.length === 0) {
          const path = where(mode, bg) ?? where(mode, fg) ?? canvasOf(mode);
          problems.push({ path, message: `${mode}: ${m.fg} reaches ${m.ratio}:1 as ${m.pair}, needs ${m.min}:1` });
          continue;
        }
        next ??= { mode, tries, miss: m };
      }
    }
    if (problems.length > 0) return { ok: false, problems };
    if (!next) return { ok: true, file, moved: [...moved] };
    const { mode, tries, miss, band } = next;
    let done: readonly [Role, ThemeFile] | null = null;
    for (const [role, against] of tries) {
      const shifted = move(base, file, mode, role, against);
      if (shifted) {
        done = [role, shifted];
        break;
      }
    }
    if (!done) {
      const role = tries[0]![0];
      return {
        ok: false,
        problems: [{
          path: where(mode, role) ?? role,
          message: `${mode}: ${band ?? `${miss.pair} reaches ${miss.ratio}:1, needs ${miss.min}:1`}, and no lightness of the source hue passes the board's contrast rules`,
        }],
      };
    }
    moved.add(where(mode, done[0]) ?? done[0]);
    file = done[1];
  }
  return { ok: false, problems: [{ path: "", message: "the colors could not be settled to pass the board's contrast rules" }] };
}
