export interface Rgba {
  r: number;
  g: number;
  b: number;
  a: number;
}

export interface Oklch {
  l: number;
  c: number;
  h: number;
}

const HEX = /^#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i;
const NUM = "(-?\\d+(?:\\.\\d+)?%?)";
const WS = "[ \\t\\n\\r\\f]";
const RGB_SPACE = new RegExp(`^rgba?\\(${WS}*${NUM}${WS}+${NUM}${WS}+${NUM}${WS}*(?:/${WS}*${NUM}${WS}*)?\\)$`, "i");
const RGB_COMMA = new RegExp(`^rgba?\\(${WS}*${NUM}${WS}*,${WS}*${NUM}${WS}*,${WS}*${NUM}${WS}*(?:,${WS}*${NUM}${WS}*)?\\)$`, "i");

function channel(raw: string): number {
  const n = raw.endsWith("%") ? (parseFloat(raw) / 100) * 255 : parseFloat(raw);
  return Math.min(255, Math.max(0, n));
}

function alpha(raw: string | undefined): number {
  if (raw === undefined) return 1;
  const n = raw.endsWith("%") ? parseFloat(raw) / 100 : parseFloat(raw);
  return Math.min(1, Math.max(0, n));
}

export function parseColor(input: string): Rgba | null {
  const text = input.replace(/^[ \t\n\r\f]+|[ \t\n\r\f]+$/g, "");
  if (HEX.test(text)) {
    let hex = text.slice(1);
    if (hex.length <= 4) hex = [...hex].map((d) => d + d).join("");
    const n = (i: number) => parseInt(hex.slice(i, i + 2), 16);
    return { r: n(0), g: n(2), b: n(4), a: hex.length === 8 ? n(6) / 255 : 1 };
  }
  const comma = RGB_COMMA.exec(text);
  const m = RGB_SPACE.exec(text) ?? comma;
  if (!m) return null;
  const [, r, g, b, a] = m;
  if (r === undefined || g === undefined || b === undefined) return null;
  if (comma && new Set([r, g, b].map((v) => v.endsWith("%"))).size > 1) return null;
  return { r: channel(r), g: channel(g), b: channel(b), a: alpha(a) };
}

export function isColor(input: unknown): input is string {
  return typeof input === "string" && input.length <= 64 && parseColor(input) !== null;
}

const hex2 = (n: number) => Math.round(Math.min(255, Math.max(0, n))).toString(16).padStart(2, "0");

export function toHex(c: Rgba): string {
  const base = `#${hex2(c.r)}${hex2(c.g)}${hex2(c.b)}`;
  return c.a >= 1 ? base : `${base}${hex2(c.a * 255)}`;
}

function toLinear(v: number): number {
  const s = v / 255;
  return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
}

function fromLinear(v: number): number {
  const s = v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055;
  return s * 255;
}

export function luminance(c: Rgba): number {
  return 0.2126 * toLinear(c.r) + 0.7152 * toLinear(c.g) + 0.0722 * toLinear(c.b);
}

export function composite(top: Rgba, under: Rgba): Rgba {
  if (top.a >= 1) return top;
  const a = top.a;
  return {
    r: top.r * a + under.r * (1 - a),
    g: top.g * a + under.g * (1 - a),
    b: top.b * a + under.b * (1 - a),
    a: 1,
  };
}

export function contrast(fg: Rgba, bg: Rgba): number {
  const solidBg = bg.a >= 1 ? bg : composite(bg, { r: 255, g: 255, b: 255, a: 1 });
  const solidFg = composite(fg, solidBg);
  const a = luminance(solidFg);
  const b = luminance(solidBg);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

export function toOklch(c: Rgba): Oklch {
  const r = toLinear(c.r);
  const g = toLinear(c.g);
  const b = toLinear(c.b);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  const h = (Math.atan2(B, A) * 180) / Math.PI;
  return { l: L, c: Math.hypot(A, B), h: h < 0 ? h + 360 : h };
}

function oklchToLinear({ l: L, c, h }: Oklch): [number, number, number] {
  const rad = (h * Math.PI) / 180;
  const A = c * Math.cos(rad);
  const B = c * Math.sin(rad);
  const l = (L + 0.3963377774 * A + 0.2158037573 * B) ** 3;
  const m = (L - 0.1055613458 * A - 0.0638541728 * B) ** 3;
  const s = (L - 0.0894841775 * A - 1.291485548 * B) ** 3;
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
}

const inGamut = (rgb: [number, number, number]) => rgb.every((v) => v >= -1e-4 && v <= 1 + 1e-4);

export function fromOklch(color: Oklch): Rgba {
  const target = { ...color, l: Math.min(1, Math.max(0, color.l)), c: Math.max(0, color.c) };
  let rgb = oklchToLinear(target);
  if (!inGamut(rgb)) {
    let lo = 0;
    let hi = target.c;
    for (let i = 0; i < 24; i++) {
      const mid = (lo + hi) / 2;
      if (inGamut(oklchToLinear({ ...target, c: mid }))) lo = mid;
      else hi = mid;
    }
    rgb = oklchToLinear({ ...target, c: lo });
  }
  const [r, g, b] = rgb.map((v) => Math.round(fromLinear(Math.min(1, Math.max(0, v))))) as [number, number, number];
  return { r, g, b, a: 1 };
}

export function oklchHex(color: Oklch): string {
  return toHex(fromOklch(color));
}

export function hueDistance(a: number, b: number): number {
  const d = Math.abs(a - b) % 360;
  return d > 180 ? 360 - d : d;
}

export const WHITE: Rgba = { r: 255, g: 255, b: 255, a: 1 };
export const BLACK: Rgba = { r: 0, g: 0, b: 0, a: 1 };
