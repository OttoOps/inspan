import { describe, expect, it } from "vitest";
import served from "../api/fixtures/board-layouts.json";
import {
  BUCKETS,
  BUILTIN_PRESETS,
  FALLBACK_PRESET,
  GLANCE_PRESET,
  LAYOUT_VERSION,
  MAX_LAYOUT_BYTES,
  STACKED_DISPATCH,
  defaultPresetFor,
  isBuiltinPreset,
  type Bucket,
} from "../api/layouts";
import { boardLayouts } from "../test/fixtures";
import { BUILTIN_ARRANGEMENTS } from "./presets";

const builtins = served.presets.filter((p) => p.builtin).map(({ id, name }) => ({ id, name }));

describe("the layout preset contract", () => {
  it("names the built-in presets, in order, that GET /api/board/layouts serves", () => {
    expect([...BUILTIN_PRESETS]).toEqual(builtins.map((p) => p.id));
    expect(BUILTIN_ARRANGEMENTS.map(({ id, name }) => ({ id, name }))).toEqual(builtins);
  });

  it("opens an unset phone in Stacked Dispatch and every wider bucket in Glance, as the server does", () => {
    expect(BUCKETS.map(defaultPresetFor)).toEqual([STACKED_DISPATCH, GLANCE_PRESET, GLANCE_PRESET, GLANCE_PRESET]);
    expect(isBuiltinPreset(GLANCE_PRESET)).toBe(true);
    for (const b of served.buckets) {
      expect(b.defaultPreset).toBe(defaultPresetFor(b.bucket as Bucket));
      expect(b.active).toBe(b.defaultPreset);
      expect(b.updatedAt).toBeNull();
    }
  });

  it("falls back to Stacked Dispatch for a saved bucket whose preset is gone, as the server does", () => {
    expect(FALLBACK_PRESET).toBe(served.fallbackPreset);
    expect(FALLBACK_PRESET).toBe(STACKED_DISPATCH);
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
