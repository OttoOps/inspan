import { describe, expect, it } from "vitest";
import type { StoredTheme } from "../api/generated/StoredTheme";
import { BUILTIN_THEMES } from "./builtins";
import {
  choiceFor,
  currentKey,
  currentModes,
  DEFAULT_KEY,
  entryKey,
  filterEntries,
  groupPacks,
  isPack,
  moveHighlight,
  pickWord,
  shortNames,
  shownVariant,
  switchTarget,
  themeEntries,
  undoChoice,
  undoFor,
  type PackGroup,
} from "./picker";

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

function palette(id: string, name: string, extension: string, version: string): StoredTheme {
  const source = { kind: "openvsx" as const, label: "Acme Pack", pack: { extension, version, palette: name } };
  return { id, name, updatedAt: "2026-12-01T00:00:00Z", version: "v1", file: { version: 1, name, appearance: "dark", canvas: "#101820", accent: "#4ea1e8", source } };
}

describe("theme packs", () => {
  const DAY = palette("acme-day", "Acme Day", "acme.pack", "1.0.0");
  const DUSK = palette("acme-dusk", "Acme Dusk", "Acme.Pack", "1.0.0");
  const OLD = palette("acme-old", "Acme Day 2", "acme.pack", "0.9.0");
  const library = () => themeEntries("dispatch", [DAY, NIGHT, DUSK, OLD]).filter((e) => e.group === "library");
  const packs = () => groupPacks(library()).filter(isPack);

  it("groups a pack's palettes by extension, ignoring case, and exact version, where the first one sits", () => {
    const items = groupPacks(library());
    expect(items.map((i) => i.key)).toEqual(["pack:acme.pack@1.0.0", "theme:quay-night", "pack:acme.pack@0.9.0"]);
    const [pack] = packs();
    expect(pack).toMatchObject({ label: "Acme Pack", extension: "acme.pack", version: "1.0.0" });
    expect(pack!.variants.map((v) => v.id)).toEqual(["acme-day", "acme-dusk"]);
  });

  it("finds pack themes by the pack's label too", () => {
    expect(filterEntries(library(), "acme pack").map((e) => e.id)).toEqual(["acme-day", "acme-dusk", "acme-old"]);
  });

  it("switches the modes the pack holds, or the mode asked for", () => {
    const pack = packs()[0] as PackGroup;
    expect(switchTarget({ light: "acme-day", dark: "acme-day" }, pack, "both")).toBe("both");
    expect(switchTarget({ light: "linen", dark: "acme-dusk" }, pack, "both")).toBe("dark");
    expect(switchTarget({ light: "acme-day", dark: null }, pack, "both")).toBe("light");
    expect(switchTarget({ light: "acme-day", dark: "acme-dusk" }, pack, "both")).toBe("both");
    expect(switchTarget({ light: null, dark: null }, pack, "both")).toBe("both");
    expect(switchTarget({ light: "acme-day", dark: null }, pack, "dark")).toBe("dark");
  });

  it("shows the chosen palette, else the one the mode holds, else any held, else the first", () => {
    const pack = packs()[0] as PackGroup;
    expect(shownVariant({ light: "acme-day", dark: "acme-dusk" }, pack, "dark").id).toBe("acme-dusk");
    expect(shownVariant({ light: "acme-dusk", dark: null }, pack, "dark").id).toBe("acme-dusk");
    expect(shownVariant({ light: null, dark: null }, pack, "dark").id).toBe("acme-day");
    expect(shownVariant({ light: null, dark: "acme-dusk" }, pack, "dark", "theme:acme-day").id).toBe("acme-day");
  });

  it("shortens palette names by the words they all start with", () => {
    expect(shortNames(["Catppuccin Latte", "Catppuccin Frappé", "Catppuccin Mocha"])).toEqual(["Latte", "Frappé", "Mocha"]);
    expect(shortNames(["Acme Day", "Acme"])).toEqual(["Acme Day", "Acme"]);
    expect(shortNames(["Day", "Night"])).toEqual(["Day", "Night"]);
    expect(shortNames(["Solo One"])).toEqual(["Solo One"]);
  });
});
