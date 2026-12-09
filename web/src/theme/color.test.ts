import { describe, expect, it } from "vitest";
import { BLACK, contrast, fromOklch, isColor, parseColor, toHex, toOklch, WHITE } from "./color";

describe("color", () => {
  it("parses hex and rgb() colors and nothing else", () => {
    expect(parseColor("#fff")).toEqual({ r: 255, g: 255, b: 255, a: 1 });
    expect(parseColor("#0c1017")).toEqual({ r: 12, g: 16, b: 23, a: 1 });
    expect(parseColor("#00000080")?.a).toBeCloseTo(0.5, 2);
    expect(parseColor("rgb(187 128 9 / 0.12)")).toEqual({ r: 187, g: 128, b: 9, a: 0.12 });
    expect(parseColor("rgba(1, 2, 3, 0.5)")).toEqual({ r: 1, g: 2, b: 3, a: 0.5 });
    expect(parseColor("rgb(100%, 0%, 0%, 50%)")).toEqual({ r: 255, g: 0, b: 0, a: 0.5 });
    expect(parseColor("rgb(255 0% 0)")).toEqual({ r: 255, g: 0, b: 0, a: 1 });
    for (const bad of ["red", "var(--x)", "url(x.png)", "#12", "rgb(1 2)", "#0c1017; background: url(x)", "linear-gradient(#000, #fff)", "rgb(10%, 35, 45)", "rgb(14\u00a08%\u00a027)", "\u00a0#ffffff"]) {
      expect(isColor(bad), bad).toBe(false);
    }
  });

  it("measures WCAG contrast, compositing a translucent color", () => {
    expect(contrast(BLACK, WHITE)).toBeCloseTo(21, 5);
    expect(contrast(WHITE, WHITE)).toBeCloseTo(1, 5);
    expect(contrast(parseColor("#4c6282")!, parseColor("#121822")!)).toBeCloseTo(2.86, 2);
    expect(contrast({ ...BLACK, a: 0 }, WHITE)).toBeCloseTo(1, 5);
  });

  it("round-trips through OKLCH", () => {
    for (const hex of ["#e29524", "#46a0e6", "#0c1017", "#ffffff", "#6941c6"]) {
      expect(toHex(fromOklch(toOklch(parseColor(hex)!)))).toBe(hex);
    }
    expect(toOklch(parseColor("#e29524")!).h).toBeCloseTo(70.1, 1);
  });

  it("maps an out-of-gamut OKLCH color into sRGB by lowering chroma", () => {
    const c = fromOklch({ l: 0.9, c: 0.4, h: 250 });
    for (const v of [c.r, c.g, c.b]) expect(v).toBeGreaterThanOrEqual(0);
    expect(Math.abs(toOklch(c).h - 250)).toBeLessThan(3);
  });
});
