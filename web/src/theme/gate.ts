import { composite, contrast, parseColor, toOklch, type Rgba } from "./color";
import { VEIL_MAX } from "./generate";
import {
  BAND_NAMES,
  CHROMA_FLOOR,
  DERIVED,
  FAMILIES,
  HUE_BANDS,
  INTERRUPT_BAND_HOLDERS,
  ROLES,
  SATURATED_PARTS,
  familyOf,
  inBand,
  type Derived,
  type Family,
  type ResolvedPalette,
  type Role,
} from "./roles";

type Slot = Role | Derived;

export const HEADER_VEILED = "header-veiled";
type Backdrop = Slot | typeof HEADER_VEILED;

export interface ContrastPair {
  fg: Slot;
  bg: Backdrop;
  min: number;
  under?: readonly Role[];
}

const SURFACES: readonly Role[] = ["canvas", "strip", "surface", "surface-raised", "surface-hover", "surface-receded"];
const LINE_BACKS: readonly Role[] = ["canvas", "surface", "surface-raised"];

const BODY: readonly Role[] = ["canvas", "surface", "surface-raised"];
const BODY_AND_HEADER: readonly Role[] = [...BODY, "header"];

const grounds = (bg: Backdrop): readonly Role[] => (bg === "strip" ? ["canvas"] : BODY);
const text = (fg: Slot, bg: Backdrop, under: readonly Role[] = grounds(bg)): ContrastPair => ({ fg, bg, min: 4.5, under });
const line = (fg: Slot, bg: Backdrop): ContrastPair => ({ fg, bg, min: 3, under: grounds(bg) });

export const CONTRAST_PAIRS: readonly ContrastPair[] = [
  ...(["text", "text-2", "text-3"] as const).flatMap((fg) => SURFACES.map((bg) => text(fg, bg))),
  text("header-text", "header"),
  text("header-muted", "header"),
  text("header-text", HEADER_VEILED),
  text("header-muted", HEADER_VEILED),
  text("header-interrupt", "header"),
  text("header-interrupt", HEADER_VEILED),
  text("header-text", "header-hover", ["header"]),
  text("header-interrupt", "header-hover", ["header"]),
  text("code-text", "code"),
  text("text", "code"),
  text("text-2", "code"),
  text("interrupt-text", "strip"),
  ...FAMILIES.flatMap((f) => [
    text(`${f}-text`, `${f}-surface`, f === "interrupt" ? [...BODY, "strip"] : BODY),
    text("text", `${f}-surface`),
    text(`${f}-text`, "canvas"),
    text(`${f}-ink`, `${f}-fill`),
  ]),
  text("go-ink", "go", BODY_AND_HEADER),
  text("go-ink", "go-hover", BODY_AND_HEADER),
  text("canvas", "active-fill"),
  ...LINE_BACKS.map((bg) => line("border-strong", bg)),
  line("blocker-mark", "surface"),
  line("header-focus", "header"),
  line("brand", "header"),
];

export interface ContrastMiss {
  pair: string;
  fg: Slot;
  bg: Backdrop;
  ratio: number;
  min: number;
}

export const OPAQUE_ROLES: readonly Role[] = ["canvas", "surface", "header", "code"];

function onGround(palette: ResolvedPalette, slot: Backdrop): Rgba | null {
  return onGrounds(palette, slot, slot.startsWith("header-") ? ["header"] : ["surface"])[0] ?? null;
}

function onGrounds(palette: ResolvedPalette, slot: Backdrop, under: readonly Role[]): Rgba[] {
  if (slot === HEADER_VEILED) {
    const header = parseColor(palette.header);
    const veil = parseColor(palette["header-veil"]);
    return header && veil ? [composite({ ...veil, a: VEIL_MAX }, header)] : [];
  }
  const color = parseColor(palette[slot]);
  if (!color) return [];
  if (color.a >= 1) return [color];
  const grounds = under.filter((u) => u !== slot).flatMap((u) => {
    const ground = parseColor(palette[u]);
    if (!ground) return [];
    if (ground.a >= 1) return [ground];
    const base = parseColor(palette[u === "strip" ? "canvas" : "surface"]);
    return base && base.a >= 1 ? [composite(ground, base)] : [];
  });
  return grounds.length > 0 ? grounds.map((g) => composite(color, g)) : [color];
}

export function pairName(p: ContrastPair): string {
  return `${p.fg} on ${p.bg}`;
}

export function round2(n: number): number {
  return Math.floor(n * 100) / 100;
}

export function contrastMisses(palette: ResolvedPalette): ContrastMiss[] {
  const misses: ContrastMiss[] = [];
  for (const p of CONTRAST_PAIRS) {
    const bgs = onGrounds(palette, p.bg, p.under ?? BODY);
    const fg = parseColor(palette[p.fg]);
    if (bgs.length === 0 || !fg) continue;
    const ratio = Math.min(...bgs.map((bg) => contrast(fg, bg)));
    if (ratio < p.min) misses.push({ pair: pairName(p), fg: p.fg, bg: p.bg, ratio: round2(ratio), min: p.min });
  }
  return misses;
}

export interface BandMiss {
  role: Slot;
  hue: number;
  chroma: number;
  message: string;
}

function partOf(role: Slot, family: Family): string {
  if (role === "header-interrupt") return "text";
  if (role === "blocker-mark") return "fill";
  return role.slice(family.length + 1);
}

export function bandMisses(palette: ResolvedPalette): BandMiss[] {
  const misses: BandMiss[] = [];
  const interrupt = HUE_BANDS.interrupt;
  for (const role of [...ROLES, ...DERIVED] as Slot[]) {
    const color = onGround(palette, role);
    if (!color) continue;
    const { h, c } = toOklch(color);
    const hue = Math.round(h);
    const chroma = Math.round(c * 1000) / 1000;
    const saturated = c >= CHROMA_FLOOR;
    const family = familyOf(role);
    if (family) {
      const band = HUE_BANDS[family];
      const part = partOf(role, family);
      const mustSaturate = (SATURATED_PARTS as readonly string[]).includes(part);
      if (mustSaturate && !saturated) {
        misses.push({ role, hue, chroma, message: `${role} needs chroma of at least ${CHROMA_FLOOR} to carry the ${family} signal, has ${chroma}` });
        continue;
      }
      if (saturated && !inBand(h, band)) {
        misses.push({ role, hue, chroma, message: `${role} hue ${hue} leaves the ${BAND_NAMES[family]} ${family} band (${band.from} to ${band.to})` });
        continue;
      }
    }
    if (saturated && inBand(h, interrupt) && !INTERRUPT_BAND_HOLDERS.has(role)) {
      misses.push({ role, hue, chroma, message: `${role} hue ${hue} falls in the reserved interrupt band (${interrupt.from} to ${interrupt.to})` });
    }
  }
  return misses;
}
