import { describe, expect, it } from "vitest";
import { BUILTIN_IDS, builtinTheme } from "./builtins";
import { checkDraft, copyName, editTarget, exportText, fieldPath, modeValues, newThemeId, setOverride, setSeed } from "./editor";
import { importTheme } from "./import";
import { themeEntries } from "./picker";
import { NAME_MAX, type ThemeFile } from "./schema";

const NIGHT: ThemeFile = { version: 1, name: "Quay Night", appearance: "dark", canvas: "#101820", accent: "#4ea1e8" };
const STORED = { id: "quay-night", name: NIGHT.name, file: NIGHT, updatedAt: "2026-12-01T00:00:00Z", version: "v1" };

const entry = (key: string) => themeEntries("dispatch", [STORED]).find((e) => e.key === key)!;

describe("theme editor drafts", () => {
  it("edits a library theme in place under its own id", () => {
    const target = editTarget(entry("theme:quay-night"), "light");
    expect(target).toEqual({ id: "quay-night", version: "v1", baseName: "Quay Night", file: NIGHT, seeded: false });
  });

  it("copies a curated built-in under a new name and never its id", () => {
    const linen = builtinTheme("linen")!;
    const target = editTarget(entry("theme:linen"), "dark");
    expect(target.id).toBeNull();
    expect(target.file).toEqual({ ...linen.file, name: "Linen copy", source: { kind: "custom" } });
    expect(linen.file!.name).toBe("Linen");
  });

  it("seeds a copy of Dispatch from its canvas and accent in both modes, and the copy passes the gate", () => {
    for (const key of ["default", "theme:dispatch", "theme:workspace"]) {
      for (const mode of ["dark", "light"] as const) {
        const e = entry(key);
        const target = editTarget(e, mode);
        expect(target.id).toBeNull();
        expect(target.file.appearance).toBe(mode);
        expect(target.file.canvas).toBe(e.theme[mode].canvas);
        expect(target.file.variants?.[mode === "dark" ? "light" : "dark"]?.canvas).toBe(e.theme[mode === "dark" ? "light" : "dark"].canvas);
        const check = checkDraft(target.file);
        expect(check.problems).toEqual([]);
        expect(check.refusals).toEqual([]);
      }
    }
    expect(editTarget(entry("default"), "dark").file.name).toBe("Dispatch copy");
  });

  it("keeps a copy's name within the limit", () => {
    const name = copyName("x".repeat(NAME_MAX));
    expect([...name]).toHaveLength(NAME_MAX);
    expect(name.endsWith(" copy")).toBe(true);
  });

  it("sets seeds at the top level for the theme's own mode and in the variant for the other", () => {
    const dark = setSeed(NIGHT, "dark", "accent", "#3f8f5a");
    expect(dark.accent).toBe("#3f8f5a");
    const light = setSeed(NIGHT, "light", "canvas", "#f4f1ea");
    expect(light.variants).toEqual({ light: { canvas: "#f4f1ea" } });
    expect(modeValues(light, "light")).toEqual({ canvas: "#f4f1ea", colors: {} });
    expect(setSeed(light, "light", "canvas", null)).toEqual(NIGHT);
    expect(setSeed(NIGHT, "dark", "canvas", null)).toBe(NIGHT);
  });

  it("adds and removes single-role overrides per mode and drops empty maps", () => {
    const dark = setOverride(NIGHT, "dark", "surface", "#131b24");
    expect(dark.colors).toEqual({ surface: "#131b24" });
    expect(setOverride(dark, "dark", "surface", null)).toEqual(NIGHT);
    const light = setOverride(NIGHT, "light", "text-3", "#55606b");
    expect(light.variants).toEqual({ light: { colors: { "text-3": "#55606b" } } });
    expect(modeValues(light, "light").colors).toEqual({ "text-3": "#55606b" });
    expect(setOverride(light, "light", "text-3", null)).toEqual(NIGHT);
  });

  it("refuses a failing override by role, pair and ratio", () => {
    const check = checkDraft(setOverride(NIGHT, "dark", "text-3", "#1a222b"));
    expect(check.problems).toEqual([]);
    const miss = check.refusals.find((r) => r.role === "text-3" && r.pair === "text-3 on canvas");
    expect(miss).toMatchObject({ mode: "dark", min: 4.5 });
    expect(miss!.ratio).toBeLessThan(4.5);
    expect(miss!.message).toMatch(/^dark: text-3 reaches \d+(\.\d+)?:1 as text-3 on canvas, needs 4\.5:1$/);
    expect(check.theme).not.toBeNull();
  });

  it("reports a schema problem at the field it belongs to", () => {
    const light = setSeed(NIGHT, "light", "canvas", "#101010");
    const check = checkDraft(light);
    expect(check.theme).toBeNull();
    expect(check.problems).toContainEqual({ path: "variants.light.canvas", message: "reads as dark, but this is the light variant" });
    expect(fieldPath(light, "light", "canvas", "seed")).toBe("variants.light.canvas");
    expect(fieldPath(light, "dark", "text-3", "role")).toBe("colors.text-3");
    expect(fieldPath(light, "dark", "canvas", "role")).toBe("colors.canvas");
  });

  it("still resolves the colors to preview while only the name is refused", () => {
    const check = checkDraft({ ...NIGHT, name: "" });
    expect(check.file).toBeNull();
    expect(check.problems.map((p) => p.path)).toEqual(["name"]);
    expect(check.theme?.dark.canvas).toBe(NIGHT.canvas);
  });

  it("gives a new theme a free id from its name", () => {
    expect(newThemeId("Linen copy", BUILTIN_IDS, [])).toBe("linen-copy");
    expect(newThemeId("Linen copy", BUILTIN_IDS, ["linen-copy"])).toBe("linen-copy-2");
    expect(newThemeId("Linen", BUILTIN_IDS, [])).toBe("linen-2");
    expect(newThemeId("☾", BUILTIN_IDS, [])).toBe("custom-theme");
  });

  it("exports a file the board importer reads back unchanged", () => {
    const file = setOverride(setSeed(NIGHT, "light", "canvas", "#f4f1ea"), "dark", "surface", "#131b24");
    const back = importTheme(exportText(file), { builtinIds: BUILTIN_IDS });
    expect(back.ok && back.value.format).toBe("board");
    expect(back.ok && back.value.file).toEqual(file);
  });
});
