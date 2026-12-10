import { describe, expect, it } from "vitest";
import type { StoredTheme } from "../api/generated/StoredTheme";
import { BUILTIN_THEMES } from "./builtins";
import { currentKey, DEFAULT_KEY, entryKey, filterEntries, moveHighlight, themeEntries, undoChoice } from "./picker";

const NIGHT: StoredTheme = {
  id: "quay-night",
  name: "Quay Night",
  updatedAt: "2026-12-01T00:00:00Z",
  file: { version: 1, name: "Quay Night", appearance: "dark", canvas: "#101820", accent: "#4ea1e8" },
};

describe("theme picker entries", () => {
  it("lists Default first, then every built-in, then the library", () => {
    const entries = themeEntries("dispatch", [NIGHT]);
    expect(entries.map((e) => e.key)).toEqual([DEFAULT_KEY, ...BUILTIN_THEMES.map((t) => entryKey(t.id)), "theme:quay-night"]);
    expect(entries[0]).toMatchObject({ id: null, name: "Default", detail: "Dispatch", group: "default" });
    expect(entries.at(-1)).toMatchObject({ id: "quay-night", group: "library" });
    expect(entries.at(-1)!.theme.dark.canvas).toBe("#101820");
  });

  it("previews Default as the skin's own theme", () => {
    const [def] = themeEntries("workspace", []);
    expect(def!.detail).toBe("Workspace");
    expect(def!.theme).toEqual(BUILTIN_THEMES.find((t) => t.id === "workspace")!.theme);
  });

  it("filters by name, ignoring case and spaces around the query", () => {
    const entries = themeEntries("dispatch", [NIGHT]);
    expect(filterEntries(entries, "  quay ").map((e) => e.id)).toEqual(["quay-night"]);
    expect(filterEntries(entries, "DEFAULT").map((e) => e.key)).toEqual([DEFAULT_KEY]);
    expect(filterEntries(entries, "")).toHaveLength(entries.length);
    expect(filterEntries(entries, "no such theme")).toEqual([]);
  });
});

describe("theme picks", () => {
  it("marks the theme each mode paints as current, and Default where a mode falls back to the skin", () => {
    const active = { light: "linen", dark: "quay-night" };
    expect(currentKey(active, true)).toBe("theme:quay-night");
    expect(currentKey(active, false)).toBe("theme:linen");
    expect(currentKey({ light: "linen", dark: null }, true)).toBe(DEFAULT_KEY);
  });

  it("keeps a per-mode pick whole for Undo, and turns no pick into the default", () => {
    expect(undoChoice({ light: "linen", dark: "quay-night" })).toEqual({ light: "linen", dark: "quay-night" });
    expect(undoChoice(null)).toEqual({ theme: null });
  });

  it("moves the highlight within the list without wrapping", () => {
    const keys = ["a", "b", "c"];
    expect(moveHighlight(keys, "a", 1)).toBe("b");
    expect(moveHighlight(keys, "c", 1)).toBe("c");
    expect(moveHighlight(keys, "a", -1)).toBe("a");
    expect(moveHighlight(keys, null, 1)).toBe("a");
    expect(moveHighlight(keys, null, -1)).toBe("c");
    expect(moveHighlight([], null, 1)).toBeNull();
  });
});
