import { beforeEach, describe, expect, it } from "vitest";
import { FEED_VISIT_KEY, lastLook, SAME_LOOK_MS, saveLook } from "./feedVisit";

const T = Date.parse("2026-12-21T21:00:00Z");

describe("last look at Activity", () => {
  beforeEach(() => localStorage.clear());

  it("remembers when the feed was last seen and how far", () => {
    expect(lastLook(localStorage, T)).toBeNull();
    saveLook(localStorage, T - 1000, T, null);
    expect(lastLook(localStorage, T + SAME_LOOK_MS)).toEqual({ at: T, through: T - 1000 });
  });

  it("treats a quick return as the same look", () => {
    const before = { at: T - 3_600_000, through: T - 3_700_000 };
    saveLook(localStorage, T - 1000, T, before);
    expect(lastLook(localStorage, T + SAME_LOOK_MS - 1)).toEqual(before);
    expect(lastLook(localStorage, T + SAME_LOOK_MS)).toEqual({ at: T, through: T - 1000 });
  });

  it("never moves the mark back", () => {
    saveLook(localStorage, T, T, null);
    saveLook(localStorage, T - 9000, T + 1, null);
    expect(lastLook(localStorage, T + SAME_LOOK_MS + 1)?.through).toBe(T);
  });

  it("ignores a record that is broken, old or from the future", () => {
    for (const raw of ["{", "null", "[]", '{"at":"x","through":1}', JSON.stringify({ at: T + 1, through: T }), JSON.stringify({ at: T - 8 * 86_400_000, through: 1 })]) {
      localStorage.setItem(FEED_VISIT_KEY, raw);
      expect(lastLook(localStorage, T), raw).toBeNull();
    }
    expect(lastLook(null, T)).toBeNull();
  });

  it("stores times and nothing from the board", () => {
    saveLook(localStorage, T, T, { at: T - 1, through: T - 1 });
    expect(localStorage.getItem(FEED_VISIT_KEY)).toMatch(/^[{}":,a-z\d]+$/);
  });
});
