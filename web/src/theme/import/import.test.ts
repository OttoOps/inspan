import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { BUILTIN_IDS, PRESET_FILES } from "../builtins";
import { parseColor, toOklch, hueDistance } from "../color";
import { checkTheme } from "../resolve";
import { ID_PATTERN, type ThemeFile, type ThemeSource } from "../schema";
import { importTheme, type ImportOptions, type ImportResult } from "./index";

const TIMEOUT = 20_000;
const fixture = (name: string) => readFileSync(join(__dirname, "fixtures", name), "utf8");
const run = (text: string, options: Partial<ImportOptions> = {}): ImportResult => importTheme(text, { builtinIds: BUILTIN_IDS, ...options });

function imported(text: string, options: Partial<ImportOptions> = {}) {
  const r = run(text, options);
  if (!r.ok) throw new Error(`refused: ${JSON.stringify(r.problems)}`);
  return r.value;
}

function refused(text: string, options: Partial<ImportOptions> = {}) {
  const r = run(text, options);
  if (r.ok) throw new Error(`imported: ${JSON.stringify(r.value.file)}`);
  return r.problems;
}

const hue = (hex: string) => toOklch(parseColor(hex)!).h;

function passesGate(id: string, file: ThemeFile) {
  const check = checkTheme(id, file, BUILTIN_IDS);
  expect(check.ok, JSON.stringify(check.ok ? null : [check.problems, check.refusals])).toBe(true);
}

describe("VS Code themes", () => {
  it("imports Dracula from JSONC with comments and trailing commas", () => {
    const { id, file, format, notes } = imported(fixture("dracula.vscode.jsonc"));
    expect(format).toBe("vscode");
    expect(id).toBe("dracula");
    expect(file).toMatchObject({ name: "Dracula", appearance: "dark", canvas: "#282a36", accent: "#6272a4", source: { kind: "vscode", label: "Dracula" } });
    expect(file.colors).toMatchObject({ text: "#f8f8f2", "interrupt-fill": "#ffb86c", "done-fill": "#50fa7b", surface: "#21222c" });
    expect(hueDistance(hue(file.colors!["blocker-fill"]!), hue("#ff5555"))).toBeLessThan(2);
    expect(notes.some((n) => n.includes("editorError.foreground") && n.includes("lightness"))).toBe(true);
    passesGate(id, file);
  }, TIMEOUT);

  it("imports Solarized Light and keeps the board's green when the source green leaves the band", () => {
    const { id, file, notes } = imported(fixture("solarized-light.vscode.json"));
    expect(file.appearance).toBe("light");
    expect(file.colors?.["done-fill"]).toBeUndefined();
    expect(notes.some((n) => n.includes("terminal.ansiGreen") && n.includes("done band"))).toBe(true);
    passesGate(id, file);
  }, TIMEOUT);

  it("moves a failing source color in lightness only, keeping its hue", () => {
    const theme = { name: "Dim", colors: { "editor.background": "#1e1e1e", "editor.foreground": "#2f4f7f", focusBorder: "#3794ff" } };
    const { id, file, notes } = imported(JSON.stringify(theme));
    const text = file.colors!.text!;
    expect(text).not.toBe("#2f4f7f");
    expect(hueDistance(hue(text), hue("#2f4f7f"))).toBeLessThan(2);
    expect(toOklch(parseColor(text)!).l).toBeGreaterThan(toOklch(parseColor("#2f4f7f")!).l);
    expect(notes).toContain(`colors["editor.foreground"] is moved in lightness to pass the board's contrast rules`);
    passesGate(id, file);
  }, TIMEOUT);

  it("keeps the hue and loses chroma only where sRGB cannot hold it at the new lightness", () => {
    const theme = { colors: { "editor.background": "#1b1b1b", "editor.foreground": "#0000ff" } };
    const { id, file } = imported(JSON.stringify(theme));
    const moved = toOklch(parseColor(file.colors!.text!)!);
    const source = toOklch(parseColor("#0000ff")!);
    expect(hueDistance(moved.h, source.h)).toBeLessThan(2);
    expect(moved.l).toBeGreaterThan(source.l);
    expect(moved.c).toBeLessThan(source.c);
    expect(moved.c).toBeGreaterThan(0.1);
    passesGate(id, file);
  }, TIMEOUT);

  it("blends translucent colors onto the canvas", () => {
    const theme = { colors: { "editor.background": "#101010", "editor.foreground": "#ffffffee", focusBorder: "#3794ff80" } };
    const { file } = imported(JSON.stringify(theme));
    expect(file.colors?.text).toMatch(/^#[0-9a-f]{6}$/);
    expect(file.accent).toMatch(/^#[0-9a-f]{6}$/);
    expect(file.name).toBe("Imported theme");
  }, TIMEOUT);

  it("maps the list selection onto the active surface", () => {
    const theme = { colors: { "editor.background": "#1b1b1b", "editor.foreground": "#dddddd", "list.activeSelectionBackground": "#264f78" } };
    const { id, file } = imported(JSON.stringify(theme));
    expect(hueDistance(hue(file.colors!["active-surface"]!), hue("#264f78"))).toBeLessThan(3);
    passesGate(id, file);
  }, TIMEOUT);

  it("falls back to disabledForeground for secondary text", () => {
    const theme = { colors: { "editor.background": "#1b1b1b", "editor.foreground": "#dddddd", disabledForeground: "#b0b0b0" } };
    expect(imported(JSON.stringify(theme)).file.colors?.["text-2"]).toBe("#b0b0b0");
  }, TIMEOUT);

  it("keeps amber chrome out of the decision band", () => {
    const theme = { colors: { "editor.background": "#1b1b1b", "editor.foreground": "#dddddd", "panel.border": "#e0a020" } };
    const { file, notes } = imported(JSON.stringify(theme));
    expect(file.colors?.border).toBeUndefined();
    expect(notes.some((n) => n.includes("panel.border") && n.includes("amber band"))).toBe(true);
  }, TIMEOUT);
});

describe("base16 and base24 schemes", () => {
  it("imports Catppuccin Mocha in the palette form", () => {
    const { id, file, format } = imported(fixture("catppuccin-mocha.base16.yaml"));
    expect(format).toBe("base16");
    expect(file).toMatchObject({ name: "Catppuccin Mocha", appearance: "dark", canvas: "#1e1e2e", accent: "#89b4fa", source: { kind: "base16" } });
    expect(file.colors).toMatchObject({
      text: "#cdd6f4",
      "active-fill": "#89b4fa",
      "interrupt-fill": "#f9e2af",
      "done-fill": "#a6e3a1",
      "paused-fill": "#cba6f7",
    });
    expect(hueDistance(hue(file.colors!["blocker-fill"]!), hue("#f38ba8"))).toBeLessThan(2);
    passesGate(id, file);
  }, TIMEOUT);

  it("imports Catppuccin Latte in the legacy form", () => {
    const { id, file } = imported(fixture("catppuccin-latte.base16.yaml"));
    expect(file).toMatchObject({ name: "Catppuccin Latte", appearance: "light", canvas: "#eff1f5", accent: "#1e66f5" });
    expect(file.colors?.text).toBe("#4c4f69");
    passesGate(id, file);
  }, TIMEOUT);

  it("imports Solarized Dark", () => {
    const { id, file, notes } = imported(fixture("solarized-dark.base16.yaml"));
    expect(file).toMatchObject({ name: "Solarized Dark", appearance: "dark", canvas: "#002b36", accent: "#268bd2" });
    expect(hueDistance(hue(file.colors!["interrupt-fill"]!), hue("#b58900"))).toBeLessThan(2);
    expect(notes.some((n) => n.startsWith("base0B") && n.includes("done band"))).toBe(true);
    passesGate(id, file);
  }, TIMEOUT);

  it("reads a base24 scheme as JSON and marks its source", () => {
    const yaml = fixture("catppuccin-mocha.base16.yaml").replace('system: "base16"', 'system: "base24"');
    const extra = ["base10: \"#181825\"", "base11: \"#11111b\"", "base12: \"#eba0ac\"", "base13: \"#f5e0dc\"", "base14: \"#a6e3a1\"", "base15: \"#89dceb\"", "base16: \"#74c7ec\"", "base17: \"#f5c2e7\""];
    const { file } = imported(`${yaml}${extra.map((l) => `  ${l}`).join("\n")}\n`);
    expect(file.source?.kind).toBe("base24");
  }, TIMEOUT);

  it("refuses a midtone scheme the board cannot make readable", () => {
    const yaml = fixture("solarized-dark.base16.yaml").replace('base00: "002b36"', 'base00: "8a8a8a"');
    const problems = refused(yaml);
    expect(problems.length).toBeGreaterThan(0);
    for (const p of problems) expect(p.path).toMatch(/^base0[0-9A-F]$/);
    expect(problems.some((p) => p.message.includes("needs"))).toBe(true);
  }, TIMEOUT);
});

describe("T3 Code themes", () => {
  it("maps a T3 Code theme group by group and drops its CSS", () => {
    const { id, file, format, notes } = imported(fixture("harbor-dusk.t3.json"));
    expect(format).toBe("t3-code");
    expect(file).toMatchObject({ name: "Harbor Dusk", appearance: "dark", accent: "#4ea1e8", source: { kind: "t3-code", label: "Harbor Dusk" } });
    expect(file.canvas).toMatch(/^#[0-9a-f]{6}$/);
    expect(file.colors).toMatchObject({
      surface: "#1b2733",
      text: "#e8eef4",
      "text-2": "#a0b0c0",
      border: "#2c3a48",
      code: "#14202b",
      "code-text": "#d8e2ec",
      "blocker-text": "#ff8a8a",
      "interrupt-text": "#f5c26b",
    });
    expect(file.colors?.header).toMatch(/^#[0-9a-f]{6}$/);
    expect(file.variants?.light).toMatchObject({ canvas: "#f4f7fa", colors: { text: "#1b2733" } });
    expect(file.variants?.light?.colors?.["text-2"]).toMatch(/^#[0-9a-f]{6}$/);
    expect(file.variants?.light?.colors?.["blocker-fill"]).toMatch(/^#[0-9a-f]{6}$/);
    expect(notes).toContain("css is dropped; a board theme sets colors only");
    expect(notes).toContain("syntax is dropped; a board theme sets colors only");
    expect(JSON.stringify(file)).not.toMatch(/url|css|example|keyword/);
    passesGate(id, file);
  }, TIMEOUT);

  it("seeds a sparse T3 Code theme from T3 Code's defaults for its appearance", () => {
    const sparse = { version: 1, name: "Sparse", appearance: "dark", colors: { toolbar: "#3a4048" } };
    const { id, file, notes } = imported(JSON.stringify(sparse));
    expect(file.appearance).toBe("dark");
    expect(file.colors?.header).toMatch(/^#[0-9a-f]{6}$/);
    expect(notes).toContain("no canvas; T3 Code's default dark canvas seeds the theme");
    passesGate(id, file);
  }, TIMEOUT);

  it("moves a toolbar that fails under the header veil instead of refusing", () => {
    const veiled = { version: 1, name: "Veiled", appearance: "dark", colors: { canvas: "#0d1117", toolbar: "#3a4048", toolbarForeground: "#e6edf3" } };
    const { id, file, notes } = imported(JSON.stringify(veiled));
    expect(hueDistance(hue(file.colors!.header!), hue("#3a4048"))).toBeLessThan(8);
    expect(notes).toContain("colors.toolbar is moved in lightness to pass the board's contrast rules");
    passesGate(id, file);
  }, TIMEOUT);

  it("fits a light toolbar on a dark theme instead of blaming the canvas", () => {
    const light = { version: 1, name: "Light bar", appearance: "dark", colors: { canvas: "#101418", toolbar: "#fcfcfc" } };
    const { id, file } = imported(JSON.stringify(light));
    expect(file.colors?.header).toMatch(/^#[0-9a-f]{6}$/);
    expect(file.colors?.["header-hover"]).toMatch(/^#[0-9a-f]{6}$/);
    passesGate(id, file);
  }, TIMEOUT);

  it("darkens a midtone toolbar until the header's decision color can stay amber", () => {
    const mid = { version: 1, name: "Mid bar", appearance: "dark", colors: { canvas: "#101418", toolbar: "#777777" } };
    const { id, file } = imported(JSON.stringify(mid));
    expect(toOklch(parseColor(file.colors!.header!)!).l).toBeLessThan(toOklch(parseColor("#777777")!).l);
    passesGate(id, file);
  }, TIMEOUT);

  it("keeps a translucent toolbar hover translucent so it lies over the fitted toolbar", () => {
    const hover = { version: 1, name: "Hover", appearance: "dark", colors: { canvas: "#0d1117", toolbar: "#000000", toolbarControlHover: "#ffffff1a" } };
    expect(imported(JSON.stringify(hover)).file.colors?.["header-hover"]).toBe("#ffffff1a");
    const moved = { ...hover, colors: { ...hover.colors, toolbar: "#777777" } };
    const { id, file } = imported(JSON.stringify(moved));
    expect(file.colors?.header).not.toBe("#777777");
    expect(file.colors?.["header-hover"]).toBe("#ffffff1a");
    passesGate(id, file);
  }, TIMEOUT);

  it("keeps a translucent toolbar hover's alpha when the fit moves it", () => {
    const bright = { version: 1, name: "Bright hover", appearance: "dark", colors: { canvas: "#0d1117", toolbar: "#000000", toolbarControlHover: "#ffffff80" } };
    const { id, file } = imported(JSON.stringify(bright));
    const hover = parseColor(file.colors!["header-hover"]!)!;
    expect(hover.a).toBeCloseTo(0x80 / 255, 2);
    expect(file.colors?.["header-hover"]).not.toBe("#ffffff80");
    passesGate(id, file);
  }, TIMEOUT);

  it("reads a seed-only T3 Code theme with no id or version", () => {
    const seeds = { name: "Bare", appearance: "dark", canvas: "#0e141b", accent: "#4ea1e8" };
    const { id, file, format } = imported(JSON.stringify(seeds));
    expect(format).toBe("t3-code");
    passesGate(id, file);
  }, TIMEOUT);

  it("reads hsl() colors and lets unread roles keep any CSS color", () => {
    const theme = { name: "Hsl", appearance: "dark", colors: { canvas: "hsl(210 30% 8%)", text: "hsl(0 0% 95%)", input: "color-mix(in oklab, red 20%, black)", placeholder: "rebeccapurple" } };
    const { id, file } = imported(JSON.stringify(theme));
    expect(file.colors?.text).toBe("#f2f2f2");
    passesGate(id, file);
  }, TIMEOUT);

  it("fills an empty variant from T3 Code's defaults for that mode", () => {
    const theme = { version: 1, name: "Empty", appearance: "dark", colors: { canvas: "#101418" }, variants: { light: {} } };
    const { id, file } = imported(JSON.stringify(theme));
    expect(file.variants?.light).toBeDefined();
    passesGate(id, file);
  }, TIMEOUT);

  it("reads a published seed-only T3 Code theme", () => {
    const seeds = { id: "harbor", name: "Harbor", appearance: "dark", canvas: "#0e141b", accent: "#4ea1e8" };
    const { id, file, format } = imported(JSON.stringify(seeds));
    expect(format).toBe("t3-code");
    expect(file).toMatchObject({ canvas: "#0e141b", accent: "#4ea1e8", source: { kind: "t3-code" } });
    passesGate(id, file);
  }, TIMEOUT);

  it("refuses what T3 Code itself refuses", () => {
    expect(refused(JSON.stringify({ version: 1, name: "T", appearance: "dark", colors: {} }), { format: "t3-code" })[0]?.path).toBe("colors");
    expect(refused(JSON.stringify({ version: 1, name: "T", appearance: "dark", colors: { text: "#ffffff", input: "not a color" } }))[0]?.path).toBe("colors.input");
    expect(refused(JSON.stringify({ version: 1, name: "T", appearance: "dark", colors: { text: "#ffffff", textMuted: "#aaaaaa", bogus: "#000000" } }))[0]?.path).toBe("colors.bogus");
    const base = { version: 1, name: "T", appearance: "dark", colors: { canvas: "#101418" } };
    expect(refused(JSON.stringify({ ...base, version: 2 }), { format: "t3-code" })[0]?.path).toBe("version");
    expect(refused(JSON.stringify({ ...base, appearance: "dim" }), { format: "t3-code" })[0]?.path).toBe("appearance");
    expect(refused(JSON.stringify({ ...base, variants: { dark: { text: "#ffffff" } } }))[0]?.path).toBe("variants.dark");
    expect(refused(JSON.stringify({ ...base, variants: { light: { text: "nope" } } }))[0]?.path).toBe("variants.light.text");
  });
});

describe("board theme files", () => {
  it("round-trips a board export with no mapping", () => {
    for (const [presetId, preset] of Object.entries(PRESET_FILES)) {
      const exported: ThemeFile = { ...preset, name: `${preset.name} copy`, source: { kind: "custom", label: presetId } };
      const { id, file, format, notes } = imported(JSON.stringify(exported, null, 2));
      expect(format).toBe("board");
      expect(file).toEqual(exported);
      expect(notes).toEqual([]);
      passesGate(id, file);
    }
  }, TIMEOUT);

  it("refuses a board file it cannot read instead of reading it as T3 Code", () => {
    const board = { version: 1, name: "B", appearance: "dark", canvas: "#0e141b", accent: "#4ea1e8" };
    expect(refused(JSON.stringify({ ...board, version: 2 }))).toEqual([{ path: "version", message: "must be 1" }]);
    expect(refused(JSON.stringify({ ...board, colors: { "text-2": "nope" } }))[0]?.path).toBe("colors.text-2");
    expect(refused(JSON.stringify({ ...board, colors: { txt: "nope" } }))[0]?.path).toBe("colors.txt");
  });

  it("round-trips a source-less board export with a full variant", () => {
    const exported: ThemeFile = {
      version: 1,
      name: "No source",
      appearance: "dark",
      canvas: "#0e141b",
      accent: "#4ea1e8",
      colors: { surface: "#131b24" },
      variants: { light: { canvas: "#f5f7f8", accent: "#1f6feb", colors: { surface: "#eef1f4" } } },
    };
    const { file, format } = imported(JSON.stringify(exported));
    expect(format).toBe("board");
    expect(file).toEqual(exported);
  }, TIMEOUT);

  it("refuses a name with a broken character", () => {
    const board = { version: 1, name: "B\ud83c", appearance: "dark", canvas: "#0e141b", accent: "#4ea1e8" };
    expect(refused(JSON.stringify(board))[0]?.path).toBe("name");
  });

  it("round-trips the ADR example, overrides and variants included", () => {
    const exported: ThemeFile = {
      version: 1,
      name: "Harbor Night",
      appearance: "dark",
      canvas: "#0e141b",
      accent: "#4ea1e8",
      colors: { surface: "#131b24" },
      variants: { light: { canvas: "#f5f7f8" } },
      source: { kind: "vscode", label: "Harbor" },
    };
    const { file } = imported(JSON.stringify(exported));
    expect(file).toEqual(exported);
  }, TIMEOUT);
});

describe("ids and names", () => {
  const dracula = fixture("dracula.vscode.jsonc");

  it("picks a free id beside the library and the reserved ids", () => {
    expect(imported(dracula, { takenIds: ["dracula"] }).id).toBe("dracula-2");
    expect(imported(dracula, { takenIds: ["dracula", "dracula-2"] }).id).toBe("dracula-3");
    const named = JSON.stringify({ name: "Dispatch", colors: { "editor.background": "#1b1b1b" } });
    expect(imported(named).id).toBe("dispatch-2");
  }, TIMEOUT);

  it("fits the same colors under each name and source it is given", () => {
    const pack: ThemeSource = { kind: "openvsx", label: "Acme Night", pack: { extension: "acme.night", version: "1.2.0", palette: "Latte" } };
    const first = imported(dracula, { name: "Latte", source: pack });
    const again = imported(dracula, { name: "Mocha" });
    expect(first.file).toMatchObject({ name: "Latte", source: pack });
    expect(again.file).toMatchObject({ name: "Mocha", source: { kind: "vscode", label: "Dracula" } });
    const colorsOf = ({ name: _name, source: _source, ...rest }: ThemeFile) => rest;
    expect(colorsOf(again.file)).toEqual(colorsOf(first.file));
    expect(again.notes).toEqual(first.notes);
    expect(imported(dracula, { name: "Latte", source: pack })).toEqual(first);
  }, TIMEOUT);

  it("refuses an explicit id the library already holds", () => {
    expect(refused(dracula, { id: "dracula", takenIds: ["dracula"] })).toEqual([{ path: "id", message: 'id "dracula" is taken by a theme in the library' }]);
  });

  it("cuts a long name on a character boundary", () => {
    const wave = JSON.stringify({ name: `${"a".repeat(47)}\u{1F30A}${"b".repeat(80)}\u{1F30A}`, colors: { "editor.background": "#1b1b1b" } });
    const { file } = imported(wave);
    expect(file.name).toBe("a".repeat(47));
    expect(file.source?.label).not.toMatch(/\p{Cs}/u);
    expect(JSON.stringify(file)).not.toMatch(/\\ud83c/);
  }, TIMEOUT);

  it("refuses a reserved or malformed id", () => {
    expect(refused(dracula, { id: "dispatch" })).toEqual([{ path: "id", message: 'id "dispatch" is reserved' }]);
    expect(refused(dracula, { id: "Not An Id" })[0]?.path).toBe("id");
  });

  it("cleans the name and cuts it to 48 characters", () => {
    const long = JSON.stringify({ name: `\u0007Very${" long".repeat(20)}‮`, colors: { "editor.background": "#1b1b1b" } });
    const { file, id, notes } = imported(long);
    expect(file.name.length).toBeLessThanOrEqual(48);
    expect(file.name.startsWith("Very long")).toBe(true);
    expect(file.source?.label).not.toMatch(/[\u0007‮]/);
    expect(id).toMatch(ID_PATTERN);
    expect(id.startsWith("very-long-long")).toBe(true);
    expect(notes).toContain("the name is cut to 48 characters");
  }, TIMEOUT);
});

describe("refusals", () => {
  it("names the field of a non-color value", () => {
    const cases: Array<[string, string]> = [
      [JSON.stringify({ colors: { "editor.background": "#1b1b1b", "editor.foreground": "url(https://example.invalid)" } }), 'colors["editor.foreground"]'],
      [JSON.stringify({ colors: { "editor.background": "expression(alert(1))" } }), 'colors["editor.background"]'],
      [JSON.stringify({ colors: { "editor.background": "#1b1b1b", focusBorder: 7 } }), 'colors["focusBorder"]'],
      [fixture("catppuccin-mocha.base16.yaml").replace('"#f38ba8"', '"red"'), "palette.base08"],
      [fixture("solarized-dark.base16.yaml").replace('base0E: "6c71c4"', 'base0E: "6c71c4; background: url(x)"'), "base0E"],
      [JSON.stringify({ version: 1, name: "T", appearance: "dark", colors: { canvas: "#101418", text: "var(--x)" } }), "colors.text"],
      [JSON.stringify({ version: 1, name: "T", canvas: "#101418", accent: "#4ea1e8", colors: { text: "rgb(1 2 3) red" }, source: { kind: "custom" } }), "colors.text"],
    ];
    for (const [text, path] of cases) {
      const problems = refused(text);
      expect(problems.map((p) => p.path), text).toContain(path);
    }
  });

  it("names a missing required field", () => {
    expect(refused(JSON.stringify({ colors: { "editor.foreground": "#ffffff", "focusBorder.x": "#000000" } }))[0]?.path).toBe('colors["editor.background"]');
    expect(refused(fixture("solarized-dark.base16.yaml").replace(/^base0F.*$/m, ""))).toEqual([{ path: "base0F", message: "is missing; a scheme sets every base color" }]);
    expect(refused(JSON.stringify({ version: 1, name: "T", appearance: "dark" }), { format: "t3-code" })[0]?.path).toBe("colors");
  });

  it("refuses CSS and unknown fields in a board file", () => {
    const board = { version: 1, name: "T", appearance: "dark", canvas: "#101418", accent: "#4ea1e8", css: "body{}", source: { kind: "custom" } };
    expect(refused(JSON.stringify(board)).map((p) => p.path)).toContain("css");
  });

  it("refuses malformed files", () => {
    expect(refused("")[0]?.message).toBe("the file is empty");
    expect(refused("{ \"colors\": { ")[0]?.message).toContain("not valid JSON");
    expect(refused("{ /* open")[0]?.message).toContain("never closes");
    expect(refused("[1, 2]")[0]?.message).toContain("is not a VS Code theme");
    expect(refused(JSON.stringify({ hello: "world" }))[0]?.message).toContain("is not a VS Code theme");
    expect(refused("scheme: x\n  - list item\n")[0]?.message).toContain("line 2");
    expect(refused(`{"name": "${"x".repeat(300 * 1024)}"}`)[0]?.message).toContain("larger than 256 KiB");
  });
});
