import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { beforeAll, expect, it } from "vitest";
import { themeCss } from "./apply";
import { BUILTIN_IDS, BUILTIN_THEMES } from "./builtins";
import { parseColor } from "./color";
import { isDarkCanvas } from "./generate";
import { checkTheme } from "./resolve";

const FIXTURE = join(__dirname, "parity.json");
const WRITE = "INSPAN_WRITE_THEME_PARITY";
const TIMEOUT = 30_000;

const CANVASES = [
  "#000000", "#0b0b0b", "#101418", "#1e1e2e", "#282a36", "#2e3440", "#3b3b3b", "#555555", "#6a6a6a", "#777777",
  "#888888", "#aaaaaa", "#d0d0d0", "#eeeeee", "#fafafa", "#ffffff", "#fdf6e3", "#002b36", "#1a1b26", "#f7f4ee",
  "#0e141b", "#331a00", "#003300", "#200020", "#ffe0e0", "#e0ffe0", "#e8e0ff", "#401010", "#0a2a4a", "#5a4a00",
];
const ACCENTS = ["#4ea1e8", "#ff0000", "#e29524", "#00ff00", "#808080", "#8a2be2", "#ffd700", "#ff69b4", "#00ced1", "#1f6feb"];

const theme = (canvas: string, accent: string, extra: Record<string, unknown> = {}) => ({
  version: 1,
  name: "Parity",
  appearance: isDarkCanvas(parseColor(canvas)!) ? "dark" : "light",
  canvas,
  accent,
  ...extra,
});

const CASES: [string, unknown][] = [
  ...CANVASES.flatMap((c) => ACCENTS.map((a) => ["seeded", theme(c, a)] as [string, unknown])),
  ["seeded", theme("#0e141b", "#4ea1e8", { variants: { light: { canvas: "#f5f7f8", accent: "#3b6fd4" } } })],
  ["seeded", theme("#f7f4ee", "#3b6fd4", { variants: { dark: { canvas: "#1a1814", colors: { "text-3": "#9a9a9a" } } } })],
  ["seeded", theme("rgb(14 20 27)", "rgba(78, 161, 232, 0.5)")],
  ["seeded", theme("RGB(10% 20% 30%)", "#4EA1E8", { colors: { "interrupt-surface": "rgb(187 128 9 / 0.12)", "done-border": "rgb(46 160 67 / 40%)" } })],
  ["seeded", theme("  #ABC  ", "#4ea1e880")],
  ["seeded", theme("rgb(0.49999999999999994 0 0)", "#4ea1e8", { colors: { text: "rgb(116.15 116.15 116.15)" } })],
  ["seeded", theme("#0e141b", "#4ea1e8", { name: "﻿  Harbor copy  ", source: { kind: "vscode", label: "Harbor" } })],
  ["contrast", theme("#0e141b", "#4ea1e8", { colors: { text: "#333333" } })],
  ["contrast", theme("#f7f4ee", "#3b6fd4", { colors: { "header-text": "#555555", "border-strong": "#eeeeee" } })],
  ["contrast", theme("#0e141b", "#4ea1e8", { colors: { code: "#9da3a8", "code-text": "#000000" } })],
  ["band", theme("#0e141b", "#4ea1e8", { colors: { "done-fill": "#ff0000" } })],
  ["band", theme("#0e141b", "#4ea1e8", { colors: { "series-1": "#e29524", "blocker-text": "#808080" } })],
  ["band", theme("#0e141b", "#4ea1e8", { variants: { light: { colors: { "active-fill": "#ff8800" } } } })],
  ["mismatch", theme("#0e141b", "#4ea1e8", { variants: { light: { canvas: "#111111" } } })],
  ["opaque", theme("#0e141b", "#4ea1e8", { colors: { surface: "rgb(0 0 0 / 0.5)", code: "#00000080" } })],
  ["schema", null],
  ["schema", []],
  ["schema", "theme"],
  ["schema", {}],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), version: 2, extra: true, css: "body{}" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), version: "1" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), version: 1.0, name: "   " }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), name: "x".repeat(49) }],
  ["seeded", { ...theme("#0e141b", "#4ea1e8"), name: "\u{1f600}".repeat(24) }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), name: "\u{1f600}".repeat(25) }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), name: 7 }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), name: "Harbor \ud800" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), name: "\udc00Harbor" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), name: "\ude00\ud83d" }],
  ["seeded", { ...theme("#0e141b", "#4ea1e8"), name: "Harbor \ud83d\ude00 \\ud800" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), name: "\ud800".repeat(49) }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), appearance: "dim" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), appearance: "light" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), canvas: "rgb(10, 20%, 30)" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), canvas: "rgb(10 20, 30)" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), canvas: "#0e141b80" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), canvas: "rgb(1.5 2. 3)" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), canvas: "red", accent: "#12345" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), accent: `rgb(${" ".repeat(60)}1 2 3)` }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), accent: null, canvas: 12 }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), colors: { nope: "#fff", text: "blue", canvas: "rgb(0 0 0 / 50%)" } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), colors: [] }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), colors: null }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), variants: { dark: { canvas: "#000000" }, light: { canvas: "#ffffff", font: "x" }, dim: {} } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), variants: { light: null } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), variants: { light: { canvas: "#00000000", accent: "x", colors: { brand: 1 } } } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), variants: [] }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "unknown", label: "", url: "x" } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "ai", label: "y".repeat(121) } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "ai", label: null } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "vscode", label: "Harbor \udbff" } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), name: "\ud800", source: { kind: "ai\ud800", label: "\udfff" }, canvas: "#000\ud800" }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: "ai" }],
  ["seeded", theme("#1e1e2e", "#cba6f7", { source: { kind: "openvsx", label: "Catppuccin for VSCode", pack: { extension: "Catppuccin.catppuccin-vsc", version: "3.16.0", palette: "Catppuccin Mocha" } } })],
  ["seeded", theme("#1e1e2e", "#cba6f7", { source: { kind: "openvsx", pack: { extension: "a_1.b.c-d", version: "1.0.0-beta+3", palette: "\u{1f600}".repeat(60) } } })],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "openvsx", pack: "Catppuccin Mocha" } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "openvsx", pack: null } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "vscode", pack: { extension: "a.b", version: "1", palette: "x" } } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "nope", pack: { extension: "a.b", version: "1", palette: "x" } } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "openvsx", pack: { extension: "catppuccin", version: "v3", palette: "", url: "x" } } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "openvsx", pack: { extension: "a.b..c", version: "1..2", palette: "z".repeat(121) } } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "openvsx", pack: { extension: ".b", version: "1", palette: "x" } } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "openvsx", pack: { extension: "a.b", version: `1${"0".repeat(64)}`, palette: 7 } } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "openvsx", pack: { extension: `${"a".repeat(129)}.b`, version: "1", palette: "x" } } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "openvsx", pack: { extension: "a.b", version: "1", palette: "Mocha \udbff" } } }],
  ["schema", { ...theme("#0e141b", "#4ea1e8"), source: { kind: "openvsx", pack: { version: "1", palette: "x" } } }],
];

const IDS = ["parity", "x", "a".repeat(48), "a".repeat(49), "Bad", "-x", "x_y", "system", "light", "dark", "t3-code", "dispatch", "harbor", "", "9-9"];

const sha256 = (text: string) => createHash("sha256").update(text).digest("hex");

function fixture() {
  return {
    builtins: BUILTIN_THEMES.map((t) => ({ id: t.id, name: t.name, css: themeCss(t.theme.light, t.theme.dark) })),
    ids: IDS.map((id) => {
      const check = checkTheme(id, theme("#0e141b", "#4ea1e8"), BUILTIN_IDS);
      return { id, ok: check.ok, problems: check.ok ? [] : check.problems };
    }),
    cases: CASES.map(([kind, raw]) => {
      const check = checkTheme("parity", raw, BUILTIN_IDS);
      if (!check.ok) return { kind, raw, check };
      return { kind, raw, check: { ok: true, file: check.file, cssSha256: sha256(themeCss(check.theme.light, check.theme.dark)) } };
    }),
  };
}

let built: ReturnType<typeof fixture>;

beforeAll(() => {
  built = fixture();
}, TIMEOUT);

it("matches the committed fixture the Rust port checks against", () => {
  const fresh = JSON.parse(JSON.stringify(built));
  if (process.env[WRITE]) {
    writeFileSync(FIXTURE, JSON.stringify(fresh, null, 1) + "\n");
    return;
  }
  const committed = JSON.parse(readFileSync(FIXTURE, "utf8"));
  expect(fresh, `web/src/theme/parity.json is stale; regenerate it with ${WRITE}=1 npx vitest run src/theme/parity.test.ts`).toEqual(committed);
}, TIMEOUT);

it("covers both outcomes for every kind of input", () => {
  const cases = built.cases;
  for (const kind of ["contrast", "band", "mismatch", "opaque", "schema"]) {
    expect(cases.filter((c) => c.kind === kind).every((c) => !c.check.ok), kind).toBe(true);
  }
  expect(cases.filter((c) => c.check.ok).length).toBeGreaterThan(100);
}, TIMEOUT);
