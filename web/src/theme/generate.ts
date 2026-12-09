import { BLACK, composite, contrast, fromOklch, hueDistance, luminance, parseColor, toHex, toOklch, WHITE, type Oklch, type Rgba } from "./color";
import { CHROMA_FLOOR, HUE_BANDS, inBand, type Family, type Palette } from "./roles";

export const VEIL_MAX = 0.16;

export type Appearance = "light" | "dark";

export const DARK_LUMINANCE = 0.179;
export const TEXT_TARGET = 7;
export const TEXT_MIN = 4.5;
export const LINE_MIN = 3;

export const FAMILY_HUE: Record<Exclude<Family, "active">, number> = {
  interrupt: 72,
  done: 158,
  blocker: 27,
  paused: 295,
};

const ACTIVE_FALLBACK_HUE = 250;
const BAND_MARGIN = 6;

function rgba(hex: string): Rgba {
  const c = parseColor(hex);
  if (!c) throw new Error(`not a color: ${hex}`);
  return c;
}

function minRatio(fg: Rgba, bgs: readonly Rgba[]): number {
  return Math.min(...bgs.map((bg) => contrast(fg, bg)));
}

function lightest(bgs: readonly Rgba[]): number {
  return Math.max(...bgs.map((b) => toOklch(b).l));
}

function darkest(bgs: readonly Rgba[]): number {
  return Math.min(...bgs.map((b) => toOklch(b).l));
}

export function blackOrWhite(bgs: readonly Rgba[]): Rgba {
  return minRatio(BLACK, bgs) >= minRatio(WHITE, bgs) ? BLACK : WHITE;
}

export function solve(bgs: readonly Rgba[], target: number, hue: number, chroma: number, lighter: boolean): Rgba {
  const at = (l: number) => fromOklch({ l, c: chroma, h: hue });
  const ratio = (l: number) => minRatio(at(l), bgs);
  if (lighter) {
    let lo = lightest(bgs);
    let hi = 1;
    if (ratio(hi) < target) return at(hi);
    for (let i = 0; i < 28; i++) {
      const mid = (lo + hi) / 2;
      if (ratio(mid) >= target) hi = mid;
      else lo = mid;
    }
    return at(hi);
  }
  let lo = 0;
  let hi = darkest(bgs);
  if (ratio(lo) < target) return at(lo);
  for (let i = 0; i < 28; i++) {
    const mid = (lo + hi) / 2;
    if (ratio(mid) >= target) lo = mid;
    else hi = mid;
  }
  return at(lo);
}

export function readable(bgs: readonly Rgba[], target: number, hue: number, chroma: number, lighter: boolean, floor = TEXT_MIN): Rgba {
  const passes = (c: Rgba) => minRatio(c, bgs) >= floor;
  const vivid = (c: Rgba) => chroma < CHROMA_FLOOR || toOklch(c).c >= CHROMA_FLOOR;
  const tries = [lighter, !lighter].flatMap((side) => [solve(bgs, target, hue, chroma, side), solve(bgs, floor, hue, chroma, side)]);
  return tries.find((c) => passes(c) && vivid(c)) ?? tries.find(passes) ?? blackOrWhite(bgs);
}

function inkOn(fill: Rgba, hue: number): Rgba {
  const lighter = minRatio(WHITE, [fill]) > minRatio(BLACK, [fill]);
  return readable([fill], TEXT_TARGET, hue, 0.03, lighter);
}

function shift(base: Oklch, dl: number, chroma?: number, hue?: number): Rgba {
  return fromOklch({ l: base.l + dl, c: chroma ?? base.c, h: hue ?? base.h });
}

function withAlpha(c: Rgba, a: number): string {
  return toHex({ ...c, a });
}

export function activeHue(accent: Oklch): number {
  if (accent.c < CHROMA_FLOOR / 2) return ACTIVE_FALLBACK_HUE;
  const from = HUE_BANDS.active.from + BAND_MARGIN;
  const to = HUE_BANDS.active.to - BAND_MARGIN;
  if (accent.h >= from && accent.h <= to) return accent.h;
  return hueDistance(accent.h, from) < hueDistance(accent.h, to) ? from : to;
}

export function isDarkCanvas(canvas: Rgba): boolean {
  return luminance(canvas) < DARK_LUMINANCE;
}

export function mirrorCanvas(canvasHex: string, to: Appearance): string {
  const c = toOklch(rgba(canvasHex));
  return toHex(fromOklch({ l: to === "light" ? 0.975 : 0.17, c: Math.min(c.c, to === "light" ? 0.012 : 0.02), h: c.h }));
}

export function generate(canvasHex: string, accentHex: string): Palette {
  const canvas = rgba(canvasHex);
  const accent = toOklch(rgba(accentHex));
  const dark = isDarkCanvas(canvas);
  const base = toOklch(canvas);
  const tintHue = base.c > 0.01 ? base.h : accent.h;
  const tint = Math.min(base.c, 0.035);
  const ground = { l: base.l, c: tint, h: tintHue };
  const step = (dl: number) => shift(ground, dark ? dl : -dl);

  const strip = dark ? step(0.02) : shift(ground, 0.02);
  const surface = dark ? step(0.03) : shift(ground, 0.025);
  const raised = dark ? step(0.055) : shift(ground, 0.01);
  const hover = step(dark ? 0.085 : 0.03);
  const receded = step(dark ? 0.012 : 0.012);
  const code = step(dark ? 0.11 : 0.045);
  const header = dark ? step(base.l > 0.3 ? -0.06 : 0.06) : surface;
  const headerBorder = dark ? step(0.15) : step(0.12);
  const border = step(0.12);
  const track = step(0.15);
  const rule = step(dark ? 0.24 : 0.45);
  const surfaces = [canvas, strip, surface, raised, hover, receded];
  const lighter = dark;

  const text = readable(surfaces, TEXT_TARGET, tintHue, tint / 2, lighter);
  const text2 = readable(surfaces, 5.5, tintHue, tint / 2, lighter);
  const text3 = readable(surfaces, 4.6, tintHue, tint / 2, lighter);
  const borderStrong = readable([canvas, surface, raised], 3.2, tintHue, tint, lighter, LINE_MIN);
  const darkHeader = isDarkCanvas(header);
  const veiled = composite({ ...(darkHeader ? WHITE : BLACK), a: VEIL_MAX }, header);
  const headerText = readable([header, veiled], TEXT_TARGET, tintHue, tint / 2, darkHeader);
  const headerMuted = readable([header, veiled], 4.8, tintHue, tint, darkHeader);
  const codeText = readable([code], TEXT_TARGET, tintHue, tint / 2, lighter);

  const textBgs = [canvas, surface, raised];
  const family = (hue: number, fillL: number, fillC: number) => {
    let fill = fromOklch({ l: fillL, c: fillC, h: hue });
    const ink = inkOn(fill, hue);
    const familySurface = dark ? shift(ground, 0.04, 0.03, hue) : fromOklch({ l: Math.min(0.985, base.l + 0.01), c: 0.025, h: hue });
    const familyBorder = dark ? shift(ground, 0.2, 0.07, hue) : shift(ground, -0.17, 0.08, hue);
    const familyText = readable([...textBgs, familySurface], 4.8, hue, 0.13, lighter);
    if (minRatio(ink, [fill]) < TEXT_MIN) fill = solve([ink], TEXT_MIN, hue, fillC, isDarkCanvas(ink));
    return { fill, ink, text: familyText, surface: familySurface, border: familyBorder };
  };

  const aHue = activeHue(accent);
  const interrupt = family(FAMILY_HUE.interrupt, dark ? 0.73 : 0.68, 0.15);
  const done = family(FAMILY_HUE.done, dark ? 0.66 : 0.54, 0.13);
  const active = family(aHue, dark ? 0.68 : 0.53, Math.min(0.19, Math.max(0.12, accent.c)));
  if (minRatio(canvas, [active.fill]) < TEXT_MIN) active.fill = solve([canvas], TEXT_MIN + 0.1, aHue, 0.14, lighter);
  const blocker = family(FAMILY_HUE.blocker, dark ? 0.56 : 0.54, 0.19);
  const paused = family(FAMILY_HUE.paused, dark ? 0.76 : 0.5, 0.14);
  const blockerMark = readable([surface, canvas], 3.4, FAMILY_HUE.blocker, 0.19, lighter, LINE_MIN);

  const goHover = shift(toOklch(interrupt.fill), dark ? 0.04 : -0.05);
  const brandSeed = accent.c >= CHROMA_FLOOR && !inBand(accent.h, HUE_BANDS.interrupt) ? accent : toOklch(active.fill);
  const brand = readable([header], 3.2, brandSeed.h, brandSeed.c, isDarkCanvas(header), LINE_MIN);
  const series = (hue: number) => fromOklch({ l: dark ? 0.79 : 0.53, c: 0.12, h: hue });

  const hex = toHex;
  return {
    canvas: hex(canvas),
    strip: hex(strip),
    surface: hex(surface),
    "surface-raised": hex(raised),
    "surface-hover": hex(hover),
    "surface-receded": hex(receded),
    code: hex(code),
    "code-text": hex(codeText),
    header: hex(header),
    "header-border": hex(headerBorder),
    "header-text": hex(headerText),
    "header-muted": hex(headerMuted),
    "header-hover": hex(veiled),
    border: hex(border),
    "border-strong": hex(borderStrong),
    rule: hex(rule),
    track: hex(track),
    text: hex(text),
    "text-2": hex(text2),
    "text-3": hex(text3),
    go: hex(interrupt.fill),
    "go-hover": hex(goHover),
    "go-ink": hex(interrupt.ink),
    "series-1": hex(series(aHue)),
    "series-2": hex(series(50)),
    "series-3": hex(series(186)),
    "series-4": hex(series(312)),
    "shadow-pop": dark ? "#00000073" : withAlpha(rgba("#0f172a"), 0.14),
    flash: withAlpha(done.fill, 0.18),
    brand: hex(brand),
    ...familyHex("interrupt", interrupt),
    ...familyHex("done", done),
    ...familyHex("active", active),
    ...familyHex("blocker", blocker),
    ...familyHex("paused", paused),
    "blocker-mark": hex(blockerMark),
  } as Palette;
}

function familyHex(name: Family, f: Record<"fill" | "ink" | "text" | "surface" | "border", Rgba>): Record<string, string> {
  return {
    [`${name}-fill`]: toHex(f.fill),
    [`${name}-ink`]: toHex(f.ink),
    [`${name}-text`]: toHex(f.text),
    [`${name}-surface`]: toHex(f.surface),
    [`${name}-border`]: toHex(f.border),
  };
}
