import { describe, expect, it } from "vitest";
import { boardTrim, sameColors } from "./chat";
import type { ThemeFile } from "./schema";

const BASE: ThemeFile = { version: 1, name: "Quay Night", appearance: "dark", canvas: "#101820", accent: "#4ea1e8" };

describe("sameColors", () => {
  it("matches the same colors whatever the name, source or spelling", () => {
    expect(sameColors({ ...BASE, canvas: "#1c1714" }, { ...BASE, name: "My Warm", canvas: "rgb(28, 23, 20)" })).toBe(true);
    expect(sameColors({ ...BASE, colors: { flash: "rgb(28 23 20 / 0.5)" } }, { ...BASE, colors: { flash: "rgb(28 23 20 / 50%)" } })).toBe(true);
  });

  it("keeps fractional channels apart even when they round to the same value", () => {
    expect(sameColors({ ...BASE, canvas: "rgb(20.51, 23, 20)" }, { ...BASE, canvas: "rgb(21.49, 23, 20)" })).toBe(false);
    expect(sameColors({ ...BASE, colors: { flash: "rgb(28 23 20 / 0.5004)" } }, { ...BASE, colors: { flash: "rgb(28 23 20 / 0.5)" } })).toBe(false);
    expect(sameColors({ ...BASE, colors: { flash: "rgb(28 23 20 / 0.5000004)" } }, { ...BASE, colors: { flash: "rgb(28 23 20 / 0.5)" } })).toBe(false);
    expect(sameColors({ ...BASE, colors: { flash: "rgb(28 23 20 / 0.5000000004)" } }, { ...BASE, colors: { flash: "rgb(28 23 20 / 0.5)" } })).toBe(false);
  });
});

describe("boardTrim", () => {
  it("trims the Unicode White_Space the board trims, and nothing else", () => {
    expect(boardTrim("\u0085 warmer \u3000")).toBe("warmer");
    expect(boardTrim("\uFEFFwarmer")).toBe("\uFEFFwarmer");
  });

  it("trims in linear time, whatever whitespace sits inside", () => {
    const text = `a${" ".repeat(200_000)}b `;
    const began = performance.now();
    expect(boardTrim(text)).toBe(text.slice(0, -1));
    expect(performance.now() - began).toBeLessThan(200);
  });
});
