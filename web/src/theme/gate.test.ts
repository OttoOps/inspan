import { describe, expect, it } from "vitest";
import { BUILTIN_IDS, BUILTIN_THEMES, builtinTheme, DEFAULT_THEME_ID, EXACT_BUILTINS, PRESET_FILES, skinTheme } from "./builtins";
import { contrast, hueDistance, parseColor, toOklch } from "./color";
import { contrastMisses } from "./gate";
import { generate, isDarkCanvas } from "./generate";
import { checkTheme, refusals, resolveTheme } from "./resolve";
import { CHROMA_FLOOR, HUE_BANDS, inBand, ROLES } from "./roles";
import type { ThemeFile } from "./schema";

const seed = (over: Partial<ThemeFile> = {}): ThemeFile => ({
  version: 1,
  name: "Test",
  appearance: "dark",
  canvas: "#0e141b",
  accent: "#4ea1e8",
  ...over,
});

const check = (raw: unknown) => checkTheme("my-theme", raw, BUILTIN_IDS);

describe("built-in themes", () => {
  it("defaults to dispatch, and each skin defaults to its namesake theme", () => {
    expect(DEFAULT_THEME_ID).toBe("dispatch");
    expect(skinTheme("dispatch").id).toBe("dispatch");
    expect(skinTheme("workspace").id).toBe("workspace");
  });

  it("ships dispatch, workspace and curated seed presets, each with light and dark", () => {
    expect(BUILTIN_IDS.slice(0, 2)).toEqual(["dispatch", "workspace"]);
    const presets = BUILTIN_THEMES.filter((t) => !EXACT_BUILTINS.includes(t.id));
    expect(presets.length).toBeGreaterThanOrEqual(3);
    expect(presets.length).toBeLessThanOrEqual(4);
    for (const t of presets) {
      expect(t.file, t.id).toBeDefined();
      expect(Object.keys(t.file!.variants ?? {}), t.id).toHaveLength(1);
      expect(t.theme.light.canvas).not.toBe(t.theme.dark.canvas);
    }
  });

  it("defines every role in both modes of every built-in", () => {
    for (const t of BUILTIN_THEMES) {
      for (const mode of ["light", "dark"] as const) for (const role of ROLES) expect(parseColor(t.theme[mode][role]), `${t.id} ${mode} ${role}`).not.toBeNull();
    }
  });

  it("passes every curated preset through the full gate, like a user's theme", () => {
    for (const [id, file] of Object.entries(PRESET_FILES)) {
      expect(refusals(resolveTheme(file)), id).toEqual([]);
      expect(checkTheme(`my-${id}`, file, BUILTIN_IDS).ok, id).toBe(true);
    }
  });

  it("lists the dispatch and workspace pairs below threshold, so a change cannot add one silently", () => {
    const misses = (id: string) =>
      (["dark", "light"] as const).flatMap((mode) => contrastMisses(builtinTheme(id)!.theme[mode]).map((m) => `${mode}: ${m.pair} ${m.ratio}`));
    expect(misses("dispatch")).toEqual([
      "dark: active-ink on active-fill 2.82",
      "dark: border-strong on surface 2.86",
      "dark: border-strong on surface-raised 2.69",
    ]);
    expect(misses("workspace")).toEqual([
      "dark: header-muted on header-veiled 3.88",
      "dark: active-ink on active-fill 3.74",
      "dark: go-ink on go-hover 3.34",
      "dark: border-strong on canvas 2.28",
      "dark: border-strong on surface 2.08",
      "dark: border-strong on surface-raised 2.08",
      "light: text-3 on surface-raised 4.27",
      "light: text-3 on surface-hover 4.16",
      "light: text-3 on surface-receded 4.27",
      "light: header-muted on header-veiled 4.21",
      "light: border-strong on surface-raised 2.85",
    ]);
  });

  it("keeps every built-in inside the signal bands, with the dispatch ochre brand mark as the one named exception", () => {
    const bands = (id: string) => (["dark", "light"] as const).flatMap((mode) => refusals(builtinTheme(id)!.theme).filter((r) => r.mode === mode && !r.pair).map((r) => `${mode}: ${r.role}`));
    expect(bands("dispatch")).toEqual(["dark: brand", "light: brand"]);
    expect(bands("workspace")).toEqual([]);
  });

  it("derives the command bar's focus and interrupt colors from the mode whose ground matches the bar", () => {
    const d = builtinTheme("dispatch")!.theme;
    expect(d.light["header-focus"]).toBe("#7cc4fa");
    expect(d.light["header-interrupt"]).toBe("#f5bd63");
    expect(d.light["header-veil"]).toBe("#ffffff");
    const w = builtinTheme("workspace")!.theme;
    expect(w.light["header-focus"]).toBe("#0969da");
    expect(w.light["header-veil"]).toBe("#000000");
  });
});

describe("signal bands", () => {
  it("keeps interrupt apart in hue from blocker", () => {
    const gap = Math.min(hueDistance(HUE_BANDS.interrupt.from, HUE_BANDS.blocker.to), hueDistance(HUE_BANDS.interrupt.to, HUE_BANDS.blocker.from));
    expect(gap).toBeGreaterThanOrEqual(15);
    for (let h = 0; h < 360; h++) expect(inBand(h, HUE_BANDS.interrupt) && inBand(h, HUE_BANDS.blocker)).toBe(false);
  });

  it("refuses a family retinted out of its band and accepts one inside it", () => {
    const out = check(seed({ colors: { "done-fill": "#2f6fe0" } }));
    expect(out.ok).toBe(false);
    if (!out.ok) expect(out.refusals.map((r) => r.message)).toContainEqual(expect.stringMatching(/^dark: done-fill hue 2\d\d leaves the green done band \(130 to 175\)$/));
    expect(check(seed({ colors: { "done-fill": "#2ea043" } })).ok).toBe(true);
  });

  it("refuses a grey fill for a signal family", () => {
    const out = check(seed({ colors: { "blocker-fill": "#777777" } }));
    expect(out.ok).toBe(false);
    if (!out.ok) expect(out.refusals[0]?.message).toContain(`blocker-fill needs chroma of at least ${CHROMA_FLOOR}`);
  });

  it("reserves the interrupt band for the interrupt family and go", () => {
    for (const role of ["brand", "series-2", "text-2", "rule", "shadow-pop"] as const) {
      const out = check(seed({ colors: { [role]: "#e29524" } }));
      expect(out.ok, role).toBe(false);
      if (!out.ok) expect(out.refusals.some((r) => r.role === role && r.message.includes("reserved interrupt band")), role).toBe(true);
    }
    const active = check(seed({ colors: { "active-fill": "#e29524" } }));
    expect(!active.ok && active.refusals.some((r) => r.role === "active-fill" && r.message.includes("leaves the blue active band"))).toBe(true);
    expect(check(seed({ colors: { go: "#e29524", "go-ink": "#170f00" } })).ok).toBe(true);
  });
});

describe("contrast gate", () => {
  it("refuses an override that misses, naming the role, the pair and the ratio", () => {
    const out = check(seed({ colors: { "text-3": "#3a4350" } }));
    expect(out.ok).toBe(false);
    if (out.ok) return;
    const r = out.refusals.find((x) => x.pair === "text-3 on surface");
    expect(r).toMatchObject({ mode: "dark", role: "text-3", min: 4.5 });
    expect(r!.ratio).toBeLessThan(4.5);
    expect(r!.message).toMatch(/^dark: text-3 reaches [\d.]+:1 as text-3 on surface, needs 4.5:1$/);
  });

  it("holds visible borders to 3:1", () => {
    const out = check(seed({ colors: { "border-strong": "#1c2430" } }));
    expect(out.ok).toBe(false);
    if (!out.ok) expect(out.refusals.find((r) => r.pair === "border-strong on surface")?.min).toBe(3);
  });

  it("checks primary-action ink on its hover fill, and body text on a signal surface", () => {
    const hover = check(seed({ colors: { "go-hover": "#000000", "go-ink": "#000000" } }));
    expect(!hover.ok && hover.refusals.some((r) => r.pair === "go-ink on go-hover")).toBe(true);
    const selected = check(seed({ colors: { "active-surface": "#525252", "active-text": "#ffffff" } }));
    expect(!selected.ok && selected.refusals.some((r) => r.pair === "text on active-surface")).toBe(true);
  });

  it("measures a translucent ground over each ground it can sit on", () => {
    const strip = check(seed({ colors: { canvas: "#303030", surface: "#000000", strip: "#ffffff2e", "surface-raised": "#000000" } }));
    expect(!strip.ok && strip.refusals.some((r) => r.pair === "text on strip" || r.pair === "text-3 on strip")).toBe(true);
    const launch = check(seed({ colors: { header: "#ffffff", go: "#ffffff1a", "go-ink": "#ffffff" } }));
    expect(!launch.ok && launch.refusals.some((r) => r.pair === "go-ink on go")).toBe(true);
  });

  it("checks the bar's inks on the Workspace bar-button hover", () => {
    const out = check(seed({ colors: { "header-hover": "#f0f0f0" } }));
    expect(!out.ok && out.refusals.some((r) => r.pair === "header-text on header-hover")).toBe(true);
  });

  it("measures a translucent signal surface over the telemetry strip", () => {
    const out = check(seed({ colors: { strip: "#666666", "interrupt-surface": "#00000000" } }));
    expect(!out.ok && out.refusals.some((r) => r.pair === "interrupt-text on interrupt-surface")).toBe(true);
  });

  it("measures the strip over the canvas it paints on, and only for what it carries", () => {
    const inks = { text: "#e0e0e0", "text-2": "#c8c8c8", "text-3": "#b0b0b0" };
    const need = check(seed({ colors: { ...inks, canvas: "#0e141b", surface: "#000000", strip: "#ffffff24", "interrupt-surface": "#00000000" } }));
    expect(!need.ok && need.refusals.some((r) => r.pair === "interrupt-text on interrupt-surface")).toBe(true);
    const paused = check(seed({ colors: { strip: "#595959", "paused-surface": "#00000000", text: "#ffffff", "text-2": "#ffffff", "text-3": "#ffffff" } }));
    expect(paused.ok ? [] : paused.refusals.filter((r) => r.pair === "paused-text on paused-surface")).toEqual([]);
  });

  it("holds a translucent bar hover out of the interrupt band over the bar it paints on", () => {
    const out = check(seed({ colors: { header: "#15191e", "header-hover": "rgb(231 115 16 / 0.31)" } }));
    expect(!out.ok && out.refusals.some((r) => r.role === "header-hover" && r.message.includes("reserved interrupt band"))).toBe(true);
  });

  it("refuses a canvas override that reads as the other appearance", () => {
    const out = check(seed({ colors: { canvas: "#f1f7ff" } }));
    expect(!out.ok && out.refusals.some((r) => r.role === "canvas" && r.mode === "dark")).toBe(true);
  });

  it("finds a saturated bar interrupt label inside the band when the body's misses on the bar", () => {
    const light = resolveTheme(seed({ appearance: "light", canvas: "#f7f4ee", colors: { header: "#9ba4a6" } }));
    expect(toOklch(parseColor(light.light["header-interrupt"])!).c).toBeGreaterThanOrEqual(CHROMA_FLOOR);
    const out = check(seed({ colors: { header: "#4a4a4a" } }));
    if (!out.ok) expect(out.refusals.filter((r) => r.role === "header-interrupt")).toEqual([]);
    const theme = resolveTheme(seed({ colors: { header: "#4a4a4a" } }));
    expect(toOklch(parseColor(theme.dark["header-interrupt"])!).c).toBeGreaterThanOrEqual(CHROMA_FLOOR);
  });

  it("checks the white ink on blocker badges as blocker-ink on blocker-fill", () => {
    const out = check(seed({ colors: { "blocker-fill": "#ff9a94", "blocker-ink": "#ffffff" } }));
    expect(out.ok).toBe(false);
    if (!out.ok) expect(out.refusals.some((r) => r.pair === "blocker-ink on blocker-fill")).toBe(true);
  });
});

describe("generator", () => {
  const seeds = [
    ["#0e141b", "#4ea1e8"],
    ["#1e1e1e", "#569cd6"],
    ["#282a36", "#bd93f9"],
    ["#002b36", "#b58900"],
    ["#fdf6e3", "#268bd2"],
    ["#ffffff", "#ff0000"],
    ["#000000", "#ff8800"],
    ["#4c4c4c", "#4ea1e8"],
  ] as const;

  it("builds themes that pass the gate from typical seeds, in both modes", () => {
    for (const [canvas, accent] of seeds) {
      const appearance = isDarkCanvas(parseColor(canvas)!) ? "dark" : "light";
      expect(refusals(resolveTheme(seed({ canvas, accent, appearance }))), `${canvas} ${accent}`).toEqual([]);
    }
  });

  it("generates the missing mode of a one-mode theme instead of forcing its mode", () => {
    const dark = resolveTheme(seed());
    expect(contrast(parseColor(dark.light.canvas)!, parseColor("#ffffff")!)).toBeLessThan(1.2);
    const light = resolveTheme(seed({ appearance: "light", canvas: "#f7f4ee" }));
    expect(contrast(parseColor(light.dark.canvas)!, parseColor("#000000")!)).toBeLessThan(1.6);
  });

  it("seeds active and focus from the accent, and never interrupt", () => {
    const blue = generate("#0e141b", "#4ea1e8");
    const orange = generate("#0e141b", "#ff8800");
    for (const part of ["fill", "ink", "text", "surface", "border"] as const) {
      expect(orange[`interrupt-${part}`], part).toBe(blue[`interrupt-${part}`]);
    }
    expect(orange.go).toBe(blue.go);
    expect(inBand(toOklch(parseColor(orange["active-text"])!).h, HUE_BANDS.active)).toBe(true);
    expect(inBand(toOklch(parseColor(orange.brand)!).h, HUE_BANDS.interrupt)).toBe(false);
    const teal = generate("#0e141b", "#38b6d8");
    expect(teal["active-text"]).not.toBe(blue["active-text"]);
  });

  it("aims text at 7:1 and falls back to black or white on a midtone canvas", () => {
    const dark = generate("#0e141b", "#4ea1e8");
    expect(contrast(parseColor(dark.text)!, parseColor(dark.canvas)!)).toBeGreaterThanOrEqual(7);
    const mid = generate("#777777", "#4ea1e8");
    expect(contrast(parseColor(mid.text)!, parseColor("#777777")!)).toBeGreaterThanOrEqual(4.58);
  });
});
