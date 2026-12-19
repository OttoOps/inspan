import { describe, expect, it } from "vitest";
import served from "../api/fixtures/board-layouts.json";
import { BUCKETS, BUILTIN_PRESETS, DEFAULT_PRESET, GLANCE_PRESET, LAYOUT_VERSION, MAX_LAYOUT_BYTES, isBuiltinPreset } from "../api/layouts";
import { boardLayouts } from "../test/fixtures";
import { BUILTIN_ARRANGEMENTS } from "./presets";

const builtins = served.presets.filter((p) => p.builtin).map(({ id, name }) => ({ id, name }));

describe("the layout preset contract", () => {
  it("names the built-in presets, in order, that GET /api/board/layouts serves", () => {
    expect([...BUILTIN_PRESETS]).toEqual(builtins.map((p) => p.id));
    expect(BUILTIN_ARRANGEMENTS.map(({ id, name }) => ({ id, name }))).toEqual(builtins);
  });

  it("keeps Stacked Dispatch the default and offers Glance as a built-in", () => {
    expect(DEFAULT_PRESET).toBe(served.defaultPreset);
    expect(DEFAULT_PRESET).toBe("stacked-dispatch");
    expect(isBuiltinPreset(GLANCE_PRESET)).toBe(true);
    expect(served.buckets.every((b) => b.active === DEFAULT_PRESET)).toBe(true);
  });

  it("agrees on the version, the size cap and the buckets", () => {
    expect(LAYOUT_VERSION).toBe(served.version);
    expect(MAX_LAYOUT_BYTES).toBe(served.maxBytes);
    expect([...BUCKETS]).toEqual(served.buckets.map((b) => b.bucket));
  });

  it("serves the test fixtures the same built-in presets", () => {
    expect(boardLayouts().presets).toEqual(served.presets);
  });
});
