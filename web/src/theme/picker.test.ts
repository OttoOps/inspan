import { describe, expect, it } from "vitest";
import type { StoredTheme } from "../api/generated/StoredTheme";
import { BUILTIN_THEMES } from "./builtins";
import { choiceFor, currentKey, currentModes, DEFAULT_KEY, entryKey, filterEntries, moveHighlight, pickWord, themeEntries, undoChoice, undoFor } from "./picker";

const NIGHT: StoredTheme = {
  id: "quay-night",
  name: "Quay Night",
  updatedAt: "2026-12-01T00:00:00Z",
  version: "v1",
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
    expect(undoChoice({ light: "linen", dark: "quay-night" }, "both")).toEqual({ light: "linen", dark: "quay-night" });
    expect(undoChoice({ light: null, dark: "quay-night" }, "both")).toEqual({ light: null, dark: "quay-night" });
    expect(undoChoice(null, "both")).toEqual({ theme: null });
    expect(undoChoice({ light: "linen", dark: "quay-night" }, "light")).toEqual({ light: "linen" });
    expect(undoChoice({ light: "linen", dark: "quay-night" }, "dark")).toEqual({ dark: "quay-night" });
    expect(undoChoice(null, "dark")).toEqual({ dark: null });
  });

  it("undoes with only the versions it names, and sends a theme that is gone back to null", () => {
    const versions = { "quay-night": "v1", "quay-day": "v2" };
    expect(undoFor({ light: "quay-day", dark: "quay-night" }, "light", versions)).toEqual({ choice: { light: "quay-day" }, versions: { "quay-day": "v2" } });
    expect(undoFor({ light: "linen", dark: "quay-night" }, "light", versions)).toEqual({ choice: { light: "linen" } });
    expect(undoFor({ light: "gone", dark: "quay-night" }, "both", versions)).toEqual({ choice: { light: null, dark: "quay-night" }, versions: { "quay-night": "v1" } });
    expect(undoFor({ light: "constructor", dark: "to-string" }, "both", { "quay-night": "v1" })).toEqual({ choice: { light: null, dark: null } });
    expect(undoFor({ light: "constructor", dark: "constructor" }, "both", { constructor: "v3" })).toEqual({ choice: { light: "constructor", dark: "constructor" }, versions: { constructor: "v3" } });
    expect(undoFor(null, "both", undefined)).toEqual({ choice: { theme: null } });
  });

  it("lists the modes each entry is current for", () => {
    const active = { light: "linen", dark: "quay-night" };
    expect(currentModes(active, "theme:linen")).toEqual(["light"]);
    expect(currentModes(active, "theme:quay-night")).toEqual(["dark"]);
    expect(currentModes({ light: null, dark: null }, DEFAULT_KEY)).toEqual(["light", "dark"]);
    expect(currentModes(active, DEFAULT_KEY)).toEqual([]);
  });

  it("picks one theme for both modes, or names only the mode being picked", () => {
    const [def, ...rest] = themeEntries("workspace", [NIGHT]);
    const night = rest.at(-1)!;
    expect(choiceFor(night.id, "both")).toEqual({ theme: "quay-night" });
    expect(choiceFor(def!.id, "both")).toEqual({ theme: null });
    expect(choiceFor(night.id, "light")).toEqual({ light: "quay-night" });
    expect(choiceFor(def!.id, "dark")).toEqual({ dark: null });
  });

  it("words the toast by the modes it changed", () => {
    expect(pickWord("both")).toBe("Theme");
    expect(pickWord("light")).toBe("Light theme");
    expect(pickWord("dark")).toBe("Dark theme");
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
