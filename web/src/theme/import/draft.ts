import { BLACK, composite, parseColor, toHex, toOklch, WHITE } from "../color";
import { isDarkCanvas, VEIL_MAX, type Appearance } from "../generate";
import { BAND_NAMES, CHROMA_FLOOR, HUE_BANDS, INTERRUPT_BAND_HOLDERS, SATURATED_PARTS, familyOf, inBand, type Family, type FamilyPart, type Role } from "../roles";
import type { Problem, RoleColors, SourceKind } from "../schema";

export type ImportFormat = "board" | "vscode" | "base16" | "t3-code";

export type Origin = Partial<Record<Role, string>> & { canvas?: string };

export interface ModeDraft {
  canvas?: string;
  accent?: string;
  colors: RoleColors;
  origin: Origin;
}

export interface Draft {
  format: ImportFormat;
  kind: SourceKind;
  name: string;
  primary: ModeDraft & { canvas: string; accent: string };
  second?: ModeDraft;
  notes: string[];
}

export type Mapped = { ok: true; draft: Draft } | { ok: false; problems: Problem[] };

export const FALLBACK_ACCENT = "#4ea1e8";

export function modeDraft(): ModeDraft {
  return { colors: {}, origin: {} };
}

export function isObject(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function why(hex: string, family: Family, part: FamilyPart): string | null {
  const { h, c } = toOklch(parseColor(hex)!);
  const saturated = c >= CHROMA_FLOOR;
  if ((SATURATED_PARTS as readonly string[]).includes(part) && !saturated) return `is too gray to carry the ${family} signal`;
  if (saturated && !inBand(h, HUE_BANDS[family])) return `hue ${Math.round(h)} is outside the ${BAND_NAMES[family]} ${family} band (${HUE_BANDS[family].from} to ${HUE_BANDS[family].to})`;
  return null;
}

export function fitsSignal(hex: string, family: Family, part: FamilyPart = "fill"): boolean {
  return why(hex, family, part) === null;
}

export function setRole(mode: ModeDraft, role: Role, hex: string, path: string, notes: string[]): boolean {
  const family = familyOf(role);
  if (family && role !== "blocker-mark") {
    const reason = why(hex, family, role.slice(family.length + 1) as FamilyPart);
    if (reason) {
      notes.push(`${path} ${reason}, so the board keeps its own ${role}`);
      return false;
    }
  } else {
    const { h, c } = toOklch(parseColor(hex)!);
    if (c >= CHROMA_FLOOR && inBand(h, HUE_BANDS.interrupt) && !INTERRUPT_BAND_HOLDERS.has(role)) {
      notes.push(`${path} falls in the amber band the board keeps for decisions, so the board keeps its own ${role}`);
      return false;
    }
  }
  mode.colors[role] = hex;
  mode.origin[role] = path;
  return true;
}

export function setSignal(mode: ModeDraft, family: Family, hex: string, path: string, notes: string[]): boolean {
  if (!fitsSignal(hex, family, "fill") || !fitsSignal(hex, family, "text")) return false;
  setRole(mode, `${family}-fill`, hex, path, notes);
  setRole(mode, `${family}-text`, hex, path, notes);
  return true;
}

export function signalFrom(
  mode: ModeDraft,
  family: Family,
  candidates: ReadonlyArray<readonly [hex: string, path: string]>,
  notes: string[],
): void {
  for (const [hex, path] of candidates) if (setSignal(mode, family, hex, path, notes)) return;
  const first = candidates[0];
  if (first) notes.push(`${first[1]} ${why(first[0], family, "fill") ?? why(first[0], family, "text")}, so the board keeps its own ${family} colors`);
}

export const otherMode = (mode: Appearance): Appearance => (mode === "light" ? "dark" : "light");

export function veilOver(headerHex: string): string {
  const header = parseColor(headerHex)!;
  return toHex(composite({ ...(isDarkCanvas(header) ? WHITE : BLACK), a: VEIL_MAX }, header));
}
