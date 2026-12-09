import { describe, expect, it } from "vitest";
import { BUILTIN_IDS } from "./builtins";
import { validateThemeFile, validateThemeId } from "./schema";

const minimal = { version: 1, name: "Harbor Night", appearance: "dark", canvas: "#0e141b", accent: "#4ea1e8" };

const paths = (raw: unknown) => {
  const r = validateThemeFile(raw);
  return r.ok ? [] : r.problems.map((p) => p.path);
};

describe("theme ids", () => {
  it("accepts lowercase ids up to 48 characters", () => {
    expect(validateThemeId("harbor-night", BUILTIN_IDS)).toBeNull();
    expect(validateThemeId("a".repeat(48), BUILTIN_IDS)).toBeNull();
  });

  it("refuses ids outside the pattern", () => {
    for (const id of ["", "-x", "Harbor", "a".repeat(49), "a_b", "a b", 7]) expect(validateThemeId(id, BUILTIN_IDS), String(id)).not.toBeNull();
  });

  it("reserves the mode ids, t3-code and every built-in id", () => {
    for (const id of ["system", "light", "dark", "t3-code", "dispatch", "workspace", ...BUILTIN_IDS]) {
      expect(validateThemeId(id, BUILTIN_IDS)?.message, id).toContain("reserved");
    }
  });
});

describe("theme files", () => {
  it("accepts the ADR example", () => {
    const r = validateThemeFile({
      ...minimal,
      colors: { surface: "#131b24" },
      variants: { light: { canvas: "#f5f7f8" } },
      source: { kind: "vscode", label: "Harbor" },
    });
    expect(r.ok).toBe(true);
  });

  it("needs version 1, a name of 1 to 48 characters, an appearance and both seeds", () => {
    expect(paths({ ...minimal, version: 2 })).toEqual(["version"]);
    expect(paths({ ...minimal, name: "" })).toEqual(["name"]);
    expect(paths({ ...minimal, name: "n".repeat(49) })).toEqual(["name"]);
    expect(paths({ ...minimal, appearance: "dim" })).toEqual(["appearance"]);
    expect(paths({ ...minimal, canvas: undefined })).toEqual(["canvas"]);
    expect(paths({ ...minimal, accent: undefined })).toEqual(["accent"]);
    expect(validateThemeFile("{}").ok).toBe(false);
  });

  it("sets colors only: no raw CSS, images or unknown fields", () => {
    expect(paths({ ...minimal, css: "body { display: none }" })).toEqual(["css"]);
    expect(paths({ ...minimal, background: { image: "x.png" } })).toEqual(["background"]);
    expect(paths({ ...minimal, colors: { surface: "url(x.png)" } })).toEqual(["colors.surface"]);
    expect(paths({ ...minimal, colors: { surface: "#000; display: none" } })).toEqual(["colors.surface"]);
    expect(paths({ ...minimal, colors: { "font-family": "#000000" } })).toEqual(["colors.font-family"]);
    expect(paths({ ...minimal, variants: { light: { canvas: "#fff", css: "x" } } })).toEqual(["variants.light.css"]);
  });

  it("keeps the ground opaque", () => {
    expect(paths({ ...minimal, canvas: "#0e141b80" })).toEqual(["canvas"]);
    expect(paths({ ...minimal, colors: { surface: "rgb(0 0 0 / 0.5)" } })).toEqual(["colors.surface"]);
    expect(paths({ ...minimal, colors: { "interrupt-surface": "rgb(187 128 9 / 0.12)" } })).toEqual([]);
  });

  it("takes a variant only for the other mode", () => {
    expect(paths({ ...minimal, variants: { dark: { canvas: "#000000" } } })).toEqual(["variants.dark"]);
    expect(paths({ ...minimal, variants: { dim: {} } })).toEqual(["variants.dim"]);
  });

  it("refuses a canvas that reads as the other appearance", () => {
    expect(paths({ ...minimal, canvas: "#ffffff" })).toEqual(["canvas"]);
    expect(paths({ ...minimal, appearance: "light", canvas: "#ffffff" })).toEqual([]);
    expect(paths({ ...minimal, variants: { light: { canvas: "#101010" } } })).toEqual(["variants.light.canvas"]);
  });

  it("checks the source", () => {
    expect(paths({ ...minimal, source: { kind: "web" } })).toEqual(["source.kind"]);
    expect(paths({ ...minimal, source: { kind: "base16", label: "" } })).toEqual(["source.label"]);
  });
});
