import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { SPRINGS, spring } from "./spring";

const css = readFileSync(resolve(__dirname, "../theme/tokens.css"), "utf8");

describe("springs", () => {
  it.each(Object.entries(SPRINGS))("draws the %s token from the same curve as the script", (name, { ms, easing }) => {
    expect(css).toContain(`--spring-${name}: ${ms}ms ${easing};`);
  });

  it("overshoots only when underdamped", () => {
    const peak = (easing: string) => Math.max(...easing.slice(7, -1).split(", ").map(Number));
    expect(peak(spring(0.6, 800).easing)).toBeGreaterThan(1.05);
    expect(peak(spring(1, 1600).easing)).toBe(1);
  });
});
