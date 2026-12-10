import { composite, fromOklch, parseColor, toHex, type Rgba } from "../color";
import type { Problem } from "../schema";

const NUM = "([+-]?(?:\\d+(?:\\.\\d*)?|\\.\\d+)(?:e[+-]?\\d+)?)";
const OKLCH = new RegExp(`^oklch\\(\\s*${NUM}(%?)\\s+${NUM}(%?)\\s+${NUM}(?:deg)?\\s*(?:/\\s*${NUM}(%?)\\s*)?\\)$`, "i");

function parseOklch(text: string): Rgba | null {
  const m = OKLCH.exec(text);
  if (!m) return null;
  const [, l, lPct, c, cPct, h, a, aPct] = m;
  const L = lPct ? Number(l) / 100 : Number(l);
  const C = cPct ? (Number(c) / 100) * 0.4 : Number(c);
  const H = ((Number(h) % 360) + 360) % 360;
  if (![L, C, H].every(Number.isFinite) || L < 0 || L > 1 || C < 0) return null;
  const alpha = a === undefined ? 1 : aPct ? Number(a) / 100 : Number(a);
  if (!Number.isFinite(alpha)) return null;
  return { ...fromOklch({ l: L, c: C, h: H }), a: Math.min(1, Math.max(0, alpha)) };
}

const HSL = new RegExp(`^hsla?\\(\\s*${NUM}(?:deg)?\\s*[\\s,]\\s*${NUM}%\\s*[\\s,]\\s*${NUM}%\\s*(?:[/,]\\s*${NUM}(%?)\\s*)?\\)$`, "i");

function parseHsl(text: string): Rgba | null {
  const m = HSL.exec(text);
  if (!m) return null;
  const [, h, s, l, a, aPct] = m;
  const H = ((Number(h) % 360) + 360) % 360;
  const S = Math.min(1, Math.max(0, Number(s) / 100));
  const L = Math.min(1, Math.max(0, Number(l) / 100));
  if (![H, S, L].every(Number.isFinite)) return null;
  const k = (n: number) => (n + H / 30) % 12;
  const f = (n: number) => L - S * Math.min(L, 1 - L) * Math.max(-1, Math.min(k(n) - 3, 9 - k(n), 1));
  const alpha = a === undefined ? 1 : aPct ? Number(a) / 100 : Number(a);
  if (!Number.isFinite(alpha)) return null;
  return { r: f(0) * 255, g: f(8) * 255, b: f(4) * 255, a: Math.min(1, Math.max(0, alpha)) };
}

export function sourceColor(value: unknown): Rgba | null {
  if (typeof value !== "string" || value.length > 64) return null;
  const text = value.trim();
  return parseColor(text) ?? parseOklch(text) ?? parseHsl(text);
}

export function readColor(value: unknown, path: string, problems: Problem[], ground: Rgba | null): string | undefined {
  const color = sourceColor(value);
  if (!color) {
    problems.push({ path, message: "must be a hex, rgb(), hsl() or oklch() color" });
    return undefined;
  }
  if (color.a >= 1) return toHex(color);
  if (!ground) {
    problems.push({ path, message: "must be opaque" });
    return undefined;
  }
  return toHex(composite(color, ground));
}
