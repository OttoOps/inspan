import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page, type Route } from "@playwright/test";
import { themeProperties } from "../src/theme/apply";
import { BUILTIN_IDS, builtinTheme } from "../src/theme/builtins";
import { parseColor } from "../src/theme/color";
import { importTheme } from "../src/theme/import";
import { parseJsonc } from "../src/theme/import/jsonc";
import { nearMatch } from "../src/theme/near";
import { checkTheme, resolveTheme, type ResolvedTheme } from "../src/theme/resolve";
import { boardState, fromMenu, serveBoard, watchCsp } from "./board";
import { setPrefs } from "./parity";
import { Steps } from "./themes";

const FIXTURES = join(import.meta.dirname, "..", "src", "theme", "import", "fixtures");
const fixturePath = (name: string) => join(FIXTURES, name);
const fixture = (name: string) => readFileSync(fixturePath(name), "utf8");

type Stored = { id: string; name: string; file: unknown; updatedAt: string; version: string };
type Pick = { light: string | null; dark: string | null } | null;

function rgb(value: string): string {
  const c = parseColor(value)!;
  return `rgb(${c.r}, ${c.g}, ${c.b})`;
}

function vscodeJson(name: string): Record<string, unknown> {
  const parsed = parseJsonc(fixture(name));
  if (!parsed.ok) throw new Error(parsed.message);
  return parsed.value as Record<string, unknown>;
}

function softened(theme: Record<string, unknown>, canvas: string): Record<string, unknown> {
  return { ...theme, name: "Dracula Soft", colors: { ...(theme.colors as Record<string, string>), "editor.background": canvas } };
}

const BOARD_FILE = { version: 1, name: "Acme Slate", appearance: "dark", canvas: "#1c2128", accent: "#d29922" };

function catppuccinVariant(name: string, canvas: string): Record<string, unknown> {
  const mocha = catppuccin("catppuccin-mocha.base16.yaml");
  return { ...mocha, name, colors: { ...(mocha.colors as Record<string, string>), "editor.background": canvas } };
}

function catppuccin(scheme: string): Record<string, unknown> {
  const base = Object.fromEntries(
    [...fixture(scheme).matchAll(/^\s*(base0[0-9A-F]):\s*"#?([0-9a-fA-F]{6})"/gm)].map(([, key, hex]) => [key!, `#${hex}`]),
  );
  return {
    name: scheme.includes("latte") ? "Catppuccin Latte" : "Catppuccin Mocha",
    type: scheme.includes("latte") ? "light" : "dark",
    colors: {
      "editor.background": base.base00,
      "editor.foreground": base.base05,
      focusBorder: base.base0D,
      "editorWidget.background": base.base01,
      "panel.border": base.base02,
      "editorError.foreground": base.base08,
      "editorWarning.foreground": base.base0A,
      "terminal.ansiGreen": base.base0B,
    },
  };
}

const OPEN_VSX = {
  dracula: {
    result: { namespace: "dracula-theme", name: "theme-dracula", version: "2.25.1", displayName: "Dracula Official", description: "Official Dracula Theme", license: "MIT", downloads: 900000, themes: 2, icon: null },
    themes: [
      { label: "Dracula", uiTheme: "vs-dark", theme: vscodeJson("dracula.vscode.jsonc") },
      { label: "Dracula Soft", uiTheme: "vs-dark", theme: softened(vscodeJson("dracula.vscode.jsonc"), "#343746") },
    ],
  },
  catppuccin: {
    result: { namespace: "catppuccin", name: "catppuccin-vsc", version: "3.17.0", displayName: "Catppuccin for VSCode", description: "Soothing pastel theme", license: "MIT", downloads: 400000, themes: 4, icon: null },
    themes: [
      { label: "Catppuccin Latte", uiTheme: "vs", theme: catppuccin("catppuccin-latte.base16.yaml") },
      { label: "Catppuccin Frappé", uiTheme: "vs-dark", theme: catppuccinVariant("Catppuccin Frappé", "#303446") },
      { label: "Catppuccin Macchiato", uiTheme: "vs-dark", theme: catppuccinVariant("Catppuccin Macchiato", "#24273a") },
      { label: "Catppuccin Mocha", uiTheme: "vs-dark", theme: catppuccin("catppuccin-mocha.base16.yaml") },
    ],
  },
  solarized: {
    result: { namespace: "ryanolsonx", name: "solarized", version: "2.0.3", displayName: "Solarized", description: "Solarized for VS Code", license: "MIT", downloads: 300000, themes: 1, icon: null },
    themes: [{ label: "Solarized Light", uiTheme: "vs", theme: vscodeJson("solarized-light.vscode.json") }],
  },
} as const;

class FakeBoard {
  library: Stored[] = [];
  pick: Pick = null;
  picks: unknown[] = [];
  saves: string[] = [];
  preconditions: Record<string, string>[] = [];
  clock = 0;
  searches: string[] = [];
  held: Promise<void> | null = null;
  installs: unknown[] = [];

  resolved(id: string): ResolvedTheme {
    const builtin = builtinTheme(id);
    if (builtin) return builtin.theme;
    const stored = this.library.find((t) => t.id === id);
    const check = checkTheme(id, stored?.file, BUILTIN_IDS);
    if (!check.ok) throw new Error(`theme ${id}: ${JSON.stringify(check)}`);
    return check.theme;
  }

  rev(): string | null {
    return this.pick ? `${this.pick.light}.${this.pick.dark}.${this.picks.length}` : null;
  }

  css(): string {
    return (["dark", "light"] as const)
      .map((mode) => {
        const id = this.pick?.[mode];
        if (!id) return "";
        const props = themeProperties(this.resolved(id)[mode]).map(([name, value]) => `  ${name}: ${value};\n`).join("");
        return `html:root[data-layout][data-theme="${mode}"] {\n${props}}\n`;
      })
      .join("");
  }

  active() {
    return { light: this.pick?.light ?? null, dark: this.pick?.dark ?? null };
  }

  async serve(page: Page): Promise<void> {
    await page.route(/\/api\/board\/theme\.css/, (route) => route.fulfill({ status: 200, contentType: "text/css; charset=utf-8", body: this.css() }));
    await page.route(/\/api\/board\/themes(\?.*)?$/, (route) =>
      route.fulfill({
        status: 200,
        json: { version: 1, defaultTheme: "dispatch", maxThemes: 50, builtins: [], themes: this.library, pick: this.pick, active: this.active(), rev: this.rev(), discarded: [] },
      }),
    );
    await page.route(/\/api\/board\/themes\/openvsx\/search/, (route) => this.search(route));
    await page.route(/\/api\/board\/themes\/openvsx\/install$/, (route) => this.install(route));
    await page.route(/\/api\/board\/themes\/(?!openvsx)[^/?]+$/, (route) => this.save(route));
    await page.route(/\/api\/board\/theme$/, (route) => this.put(route));
    await page.route(/\/api\/settings(\/pools|\/workflow)?$/, (route) => {
      const path = new URL(route.request().url()).pathname;
      if (path.endsWith("/pools")) return route.fulfill({ status: 200, json: { pools: [] } });
      if (path.endsWith("/workflow")) return route.fulfill({ status: 200, json: WORKFLOW });
      return route.fulfill({ status: 200, json: SETTINGS });
    });
  }

  private async search(route: Route): Promise<void> {
    expect(Object.keys(route.request().headers())).toContain("x-inspan-csrf");
    const q = (new URL(route.request().url()).searchParams.get("q") ?? "").toLowerCase();
    this.searches.push(q);
    await this.held;
    const all = Object.values(OPEN_VSX).map((x) => x.result);
    const plain = all.filter((x) => x.displayName.toLowerCase().includes(q));
    const near = plain.length === 0 && q.length > 3 ? all.filter((x) => nearMatch(q, x)) : [];
    const fallback = near.length > 0;
    await route.fulfill({ status: 200, json: { query: q, offset: 0, nextOffset: null, fallback, results: fallback ? near : plain } });
  }

  private async install(route: Route): Promise<void> {
    const body = route.request().postDataJSON() as { namespace: string; name: string; version: string };
    this.installs.push(body);
    const hit = Object.values(OPEN_VSX).find((x) => x.result.namespace === body.namespace && x.result.name === body.name);
    if (!hit) return route.fulfill({ status: 404, json: { error: "no such extension" } });
    await route.fulfill({ status: 200, json: { ...body, displayName: hit.result.displayName, license: "MIT", icon: null, themes: hit.themes } });
  }

  private async save(route: Route): Promise<void> {
    const id = decodeURIComponent(new URL(route.request().url()).pathname.split("/").pop()!);
    const file = route.request().postDataJSON() as { name: string };
    const check = checkTheme(id, file, BUILTIN_IDS);
    if (!check.ok) return route.fulfill({ status: 400, json: { error: "refused", problems: check.problems, refusals: check.refusals } });
    const headers = route.request().headers();
    const have = this.library.find((t) => t.id === id);
    const create = headers["if-none-match"];
    const replace = headers["if-match"];
    this.preconditions.push(create ? { "if-none-match": create } : replace ? { "if-match": replace } : {});
    if ((create === "*" && have) || (replace && replace !== `"${have?.version}"`)) return route.fulfill({ status: 412, json: { error: `theme "${id}" changed since it was read` } });
    this.saves.push(id);
    this.clock += 1;
    const theme = { id, name: file.name, file, updatedAt: "2026-12-09T00:00:00Z", version: `v${this.clock}` };
    this.library = [...this.library.filter((t) => t.id !== id), theme];
    await route.fulfill({ status: 200, json: { theme, active: this.active(), rev: this.rev() } });
  }

  private async put(route: Route): Promise<void> {
    const { order: _order, ...body } = route.request().postDataJSON() as { theme?: string | null; light?: string | null; dark?: string | null; order?: unknown };
    this.picks.push(body);
    const previous = this.pick;
    const next =
      "theme" in body
        ? { light: body.theme ?? null, dark: body.theme ?? null }
        : { light: "light" in body ? (body.light ?? null) : (previous?.light ?? null), dark: "dark" in body ? (body.dark ?? null) : (previous?.dark ?? null) };
    this.pick = next.light === null && next.dark === null ? null : next;
    await route.fulfill({ status: 200, json: { pick: this.pick, previous, active: this.active(), rev: this.rev() } });
  }
}

const DEFAULTS = {
  board: { feed: 200, undoSecs: 5, openLinks: "desktop", remote: { mode: "off", allowUsers: [], requirePairing: false, settingsUsers: [] } },
  maxTicketsTotal: 6,
  maxConcurrentRuns: 4,
  link: { down: 10, miss: 3, stall: 30 },
  wake: ["event", "gate"],
  deny: [],
  upstreams: [],
};
const SETTINGS = { path: "/home/me/.config/inspan/config.json", revision: "r1", file: {}, values: {}, defaults: DEFAULTS, running: {}, restart: null, errors: [] };
const WORKFLOW = { configPath: "/home/me/.config/inspan/config.json", configError: null, configProblems: [], slots: {}, skills: [], repoOverrides: [] };

let violations: (() => Promise<string[]>) | null = null;

test.beforeEach(async ({ page }) => {
  violations = await watchCsp(page);
});

test.afterEach(async ({}, testInfo) => {
  if (!violations || testInfo.status === "skipped") return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

async function openBoard(page: Page) {
  await setPrefs(page, "dark", "dispatch");
  await serveBoard(page, boardState());
  const board = new FakeBoard();
  await board.serve(page);
  await page.goto("./");
  await expect(page.locator(".top")).toBeVisible();
  await page.locator("body").evaluate((b) => b.focus());
  return { board, steps: new Steps() };
}

async function openImport(page: Page, steps: Steps) {
  await steps.take(() => page.keyboard.press("Shift+T"));
  await steps.take(() => page.getByRole("dialog", { name: "Themes" }).getByRole("button", { name: "Import a theme…" }).click());
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await expect(dlg).toBeVisible();
  await expect(dlg.getByRole("searchbox", { name: "Search Open VSX themes" })).toBeFocused();
  return dlg;
}

async function expectApplied(page: Page, board: FakeBoard, id: string, name: string) {
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await expect(dlg.getByRole("status").filter({ hasText: `Theme: ${name}.` })).toBeVisible();
  expect(board.picks.at(-1)).toEqual({ version: 1, theme: id, versions: { [id]: board.library.find((t) => t.id === id)!.version } });
  await expect(page.locator("link#inspan-theme")).toHaveAttribute("data-dark", id);
  await expect(page.locator("body")).toHaveCSS("background-color", rgb(board.resolved(id).dark.canvas));
  expect(await page.evaluate(() => document.documentElement.getAttribute("style") ?? "")).not.toContain("--theme-");
}

function importedCanvas(name: string): string {
  return canvasOf(fixture(name));
}

function canvasOf(text: string): string {
  const r = importTheme(text, { builtinIds: BUILTIN_IDS });
  if (!r.ok) throw new Error(JSON.stringify(r.problems));
  return rgb(resolveTheme(r.value.file).dark.canvas);
}

const base16 = (name: string) => name.endsWith(".base16.yaml");

const SOURCES = [
  { theme: "Dracula", paste: "dracula.vscode.jsonc", file: "dracula.vscode.jsonc", id: "dracula", name: "Dracula" },
  { theme: "Catppuccin", paste: "catppuccin-mocha.base16.yaml", file: "catppuccin-latte.base16.yaml", id: "catppuccin-latte", name: "Catppuccin Latte" },
  { theme: "Solarized", paste: "solarized-dark.base16.yaml", file: "solarized-light.vscode.json", id: "solarized-light", name: "Solarized Light" },
] as const;

for (const s of SOURCES) {
  test(`imports and applies ${s.theme} from pasted text in five steps`, async ({ page }) => {
    const { board, steps } = await openBoard(page);
    const dlg = await openImport(page, steps);
    const paste = dlg.getByRole("textbox", { name: "Or paste a theme" });
    await steps.take(() => paste.click());
    await steps.take(() => paste.fill(fixture(s.paste)));
    await expect(dlg.getByRole("heading", { name: "Preview" })).toBeVisible();
    await expect(page.locator("body")).toHaveCSS("background-color", importedCanvas(s.paste));
    expect(board.saves).toEqual([]);
    const name = await dlg.getByRole("textbox", { name: "Name" }).inputValue();
    const id = name.toLowerCase().replace(/[^a-z0-9]+/g, "-");
    await steps.take(() => dlg.getByRole("button", { name: "Save and apply" }).click());
    await expectApplied(page, board, id, name);
    expect(board.saves).toEqual([id]);
    expect(board.preconditions).toEqual([{ "if-none-match": "*" }]);
    if (base16(s.paste)) steps.measure("importBase16Paste", 5);
    else steps.atOrUnderT3("importPaste", 5);
    });

  test(`imports and applies ${s.theme} from a dropped file in four steps`, async ({ page }) => {
    const { board, steps } = await openBoard(page);
    const dlg = await openImport(page, steps);
    const drop = await page.evaluateHandle(
      ([name, text]) => {
        const dt = new DataTransfer();
        dt.items.add(new File([text], name));
        return dt;
      },
      [s.file, fixture(s.file)] as const,
    );
    await steps.take(() => dlg.getByTestId("theme-drop").dispatchEvent("drop", { dataTransfer: drop }));
    await expect(dlg.getByRole("textbox", { name: "Name" })).toHaveValue(s.name);
    await steps.take(() => dlg.getByRole("button", { name: "Save and apply" }).click());
    await expectApplied(page, board, s.id, s.name);
    if (base16(s.file)) steps.measure("importBase16DroppedFile", 4);
    else steps.atOrUnderT3("importDroppedFile", 4);
  });

  test(`imports and applies ${s.theme} from a chosen file in five steps`, async ({ page }) => {
    const { board, steps } = await openBoard(page);
    const dlg = await openImport(page, steps);
    const chooser = page.waitForEvent("filechooser");
    await steps.take(() => dlg.getByRole("button", { name: "Choose a file…" }).click());
    await steps.take(async () => (await chooser).setFiles(fixturePath(s.file)));
    await expect(dlg.getByRole("textbox", { name: "Name" })).toHaveValue(s.name);
    await expect(dlg.getByText(`from ${s.file}.`, { exact: false })).toBeVisible();
    await steps.take(() => dlg.getByRole("button", { name: "Save and apply" }).click());
    await expectApplied(page, board, s.id, s.name);
    if (base16(s.file)) steps.measure("importBase16ChosenFile", 5);
    else steps.atOrUnderT3("importChosenFile", 5);
  });
}

const OTHER_FORMATS = [
  { what: "a T3 Code theme from a chosen file", file: { name: "harbor-dusk.json", text: fixture("harbor-dusk.t3.json") }, id: "harbor-dusk", name: "Harbor Dusk" },
  { what: "a board theme file from pasted text", paste: JSON.stringify(BOARD_FILE, null, 2), id: "acme-slate", name: "Acme Slate" },
] as const;

for (const f of OTHER_FORMATS) {
  test(`imports and applies ${f.what} in five steps`, async ({ page }) => {
    const { board, steps } = await openBoard(page);
    const dlg = await openImport(page, steps);
    if ("file" in f) {
      const chooser = page.waitForEvent("filechooser");
      await steps.take(() => dlg.getByRole("button", { name: "Choose a file…" }).click());
      await steps.take(async () => (await chooser).setFiles({ name: f.file.name, mimeType: "application/json", buffer: Buffer.from(f.file.text) }));
    } else {
      const paste = dlg.getByRole("textbox", { name: "Or paste a theme" });
      await steps.take(() => paste.click());
      await steps.take(() => paste.fill(f.paste));
    }
    await expect(dlg.getByRole("textbox", { name: "Name" })).toHaveValue(f.name);
    await steps.take(() => dlg.getByRole("button", { name: "Save and apply" }).click());
    await expectApplied(page, board, f.id, f.name);
    steps.measure("file" in f ? "importT3FileChosen" : "importBoardFilePaste", 5);
  });
}

test("imports Dracula from Open VSX and applies one of its palettes in six steps", async ({ page }) => {
  const { board, steps } = await openBoard(page);
  const dlg = await openImport(page, steps);
  await steps.take(() => page.keyboard.type("dracula"));
  await steps.take(() => dlg.getByRole("button", { name: "Install Dracula Official" }).click());
  await expect(dlg.getByRole("heading", { name: "Palettes in Dracula Official" })).toBeVisible();
  expect(board.saves).toEqual([]);
  await steps.take(() => dlg.getByRole("button", { name: /^Dracula$/ }).click());
  await expect(dlg.getByRole("heading", { name: "Preview" })).toBeVisible();
  expect(board.saves).toEqual([]);
  await steps.take(() => dlg.getByRole("button", { name: "Save and apply" }).click());
  await expectApplied(page, board, "dracula", "Dracula");
  expect(board.saves).toEqual(["dracula"]);
  expect(board.installs).toEqual([{ namespace: "dracula-theme", name: "theme-dracula", version: "2.25.1" }]);
  expect(board.searches).toEqual(["dracula"]);
  steps.atOrUnderT3("importOpenVsx", 6);
});

test("imports and applies Solarized from Open VSX in five steps", async ({ page }) => {
  const { board, steps } = await openBoard(page);
  const dlg = await openImport(page, steps);
  await steps.take(() => page.keyboard.type("solarized"));
  await steps.take(() => dlg.getByRole("button", { name: "Install Solarized" }).click());
  await expect(dlg.getByRole("heading", { name: "Preview" })).toBeVisible();
  await expect(page.locator("body")).toHaveCSS("background-color", importedCanvas("solarized-light.vscode.json"));
  expect(board.saves).toEqual([]);
  await steps.take(() => dlg.getByRole("button", { name: "Save and apply" }).click());
  await expectApplied(page, board, "solarized-light", "Solarized Light");
  steps.atOrUnderT3("importOpenVsx", 5);
});

test("imports Catppuccin from Open VSX and applies one palette in six steps", async ({ page }) => {
  const { board, steps } = await openBoard(page);
  const dlg = await openImport(page, steps);
  await steps.take(() => page.keyboard.type("catppuccin"));
  await steps.take(() => dlg.getByRole("button", { name: "Install Catppuccin for VSCode" }).click());
  await expect(dlg.getByRole("heading", { name: "Palettes in Catppuccin for VSCode" })).toBeVisible();
  expect(board.saves).toEqual([]);
  const mocha = dlg.getByRole("button", { name: /Catppuccin Mocha/ });
  await mocha.hover();
  await expect(page.locator("body")).toHaveCSS("background-color", canvasOf(JSON.stringify(OPEN_VSX.catppuccin.themes[3].theme)));
  await steps.take(() => mocha.click());
  await steps.take(() => dlg.getByRole("button", { name: "Save and apply" }).click());
  await expectApplied(page, board, "catppuccin-mocha", "Catppuccin Mocha");
  expect(board.saves).toEqual(["catppuccin-mocha"]);
  steps.atOrUnderT3("importOpenVsx", 6);
});

test("keeps Catppuccin listed while a misspelled name is typed, and labels the closest matches", async ({ page }) => {
  const { board, steps } = await openBoard(page);
  const dlg = await openImport(page, steps);
  const install = dlg.getByRole("button", { name: "Install Catppuccin for VSCode" });
  await page.keyboard.type("catp");
  await expect(install).toBeVisible();
  await expect(dlg.getByText("Closest matches")).toBeHidden();
  let release = () => {};
  board.held = new Promise((done) => {
    release = done;
  });
  await page.keyboard.type("ucc");
  await expect.poll(() => board.searches).toEqual(["catp", "catpucc"]);
  await expect(dlg.getByRole("list", { name: "Open VSX themes" })).toHaveAttribute("aria-busy", "true");
  await expect(install).toBeVisible();
  await expect(dlg.getByText("Closest matches")).toBeHidden();
  release();
  await expect(dlg.getByText("Closest matches")).toBeVisible();
  await expect(dlg.getByRole("list", { name: "Open VSX themes" })).toHaveAttribute("aria-busy", "false");
  await expect(dlg.getByRole("button", { name: "More results" })).toBeHidden();
  await install.click();
  await expect(dlg.getByRole("heading", { name: "Palettes in Catppuccin for VSCode" })).toBeVisible();
  expect(board.searches).toEqual(["catp", "catpucc"]);
});

const CATPPUCCIN_IDS = ["catppuccin-latte", "catppuccin-frappe", "catppuccin-macchiato", "catppuccin-mocha"];
const catppuccinPack = (palette: string) => ({ kind: "openvsx", label: "Catppuccin for VSCode", pack: { extension: "catppuccin.catppuccin-vsc", version: "3.17.0", palette } });

test("saves all four Catppuccin palettes in one go, each with its pack identity", async ({ page }) => {
  const { board, steps } = await openBoard(page);
  const dlg = await openImport(page, steps);
  await steps.take(() => page.keyboard.type("catppuccin"));
  await steps.take(() => dlg.getByRole("button", { name: "Install Catppuccin for VSCode" }).click());
  await expect(dlg.getByRole("heading", { name: "Palettes in Catppuccin for VSCode" })).toBeVisible();
  await steps.take(() => dlg.getByRole("button", { name: "Save all palettes" }).click());
  await expect(dlg.getByRole("status").filter({ hasText: "Saved 4 palettes of Catppuccin for VSCode to your library." })).toBeVisible();
  expect(board.saves).toEqual(CATPPUCCIN_IDS);
  expect(board.preconditions).toEqual(CATPPUCCIN_IDS.map(() => ({ "if-none-match": "*" })));
  expect(board.library.map((t) => (t.file as { source?: unknown }).source)).toEqual(OPEN_VSX.catppuccin.themes.map((t) => catppuccinPack(t.label)));
  expect(board.picks).toEqual([]);
  for (const t of OPEN_VSX.catppuccin.themes) await expect(dlg.getByRole("button", { name: `${t.label} In your library` })).toBeVisible();
  await expect(dlg.getByRole("button", { name: "Save all palettes" })).toBeDisabled();
  expect(steps.count).toBeLessThanOrEqual(5);
});

test("saves Catppuccin palettes one at a time from the same list without searching again", async ({ page }) => {
  const { board, steps } = await openBoard(page);
  const dlg = await openImport(page, steps);
  await steps.take(() => page.keyboard.type("catppuccin"));
  await steps.take(() => dlg.getByRole("button", { name: "Install Catppuccin for VSCode" }).click());
  for (const label of ["Catppuccin Mocha", "Catppuccin Latte"]) {
    await steps.take(() => dlg.getByRole("button", { name: new RegExp(`^${label}`) }).click());
    await steps.take(() => dlg.getByRole("button", { name: "Save and apply" }).click());
    await expect(dlg.getByRole("heading", { name: "Palettes in Catppuccin for VSCode" })).toBeVisible();
    await expect(dlg.getByRole("button", { name: `${label} In your library` })).toBeVisible();
  }
  expect(board.saves).toEqual(["catppuccin-mocha", "catppuccin-latte"]);
  expect(board.library.map((t) => (t.file as { source?: unknown }).source)).toEqual([catppuccinPack("Catppuccin Mocha"), catppuccinPack("Catppuccin Latte")]);
  await steps.take(() => dlg.getByRole("button", { name: "Save the other 2 palettes" }).click());
  await expect(dlg.getByRole("status").filter({ hasText: "Saved 2 palettes of Catppuccin for VSCode to your library." })).toBeVisible();
  expect(board.saves).toEqual(["catppuccin-mocha", "catppuccin-latte", "catppuccin-frappe", "catppuccin-macchiato"]);
  expect(board.searches).toEqual(["catppuccin"]);
  expect(board.installs).toHaveLength(1);
});

test("replaces a theme in the library and puts it back on Undo", async ({ page }) => {
  const { board, steps } = await openBoard(page);
  const mine = { version: 1, name: "Dracula", appearance: "dark", canvas: "#101820", accent: "#4ea1e8" };
  board.library = [{ id: "dracula", name: "Dracula", updatedAt: "2026-12-01T00:00:00Z", version: "mine", file: mine }];
  const dlg = await openImport(page, steps);
  const paste = dlg.getByRole("textbox", { name: "Or paste a theme" });
  await steps.take(() => paste.click());
  await steps.take(() => paste.fill(fixture("dracula.vscode.jsonc")));
  await steps.take(() => dlg.getByRole("button", { name: "Replace and apply" }).click());
  await expectApplied(page, board, "dracula", "Dracula");
  expect(board.preconditions).toEqual([{ "if-match": '"mine"' }]);
  await dlg.getByRole("button", { name: "Undo" }).click();
  await expect(dlg.getByRole("status").filter({ hasText: "Restored Dracula and the previous theme." })).toBeVisible();
  expect(board.library.find((t) => t.id === "dracula")?.file).toEqual(mine);
  expect(board.preconditions.at(-1)).toEqual({ "if-match": '"v1"' });
});

test("imports Solarized from a dropped file and resolves a name clash by keeping both", async ({ page }) => {
  const { board, steps } = await openBoard(page);
  board.library = [{ id: "solarized-dark", name: "Solarized Dark", updatedAt: "2026-12-01T00:00:00Z", version: "sd", file: { version: 1, name: "Solarized Dark", appearance: "dark", canvas: "#002b36", accent: "#268bd2" } }];
  const dlg = await openImport(page, steps);
  const text = fixture("solarized-dark.base16.yaml");
  const drop = await page.evaluateHandle((t) => {
    const dt = new DataTransfer();
    dt.items.add(new File([t], "solarized-dark.yaml", { type: "text/yaml" }));
    return dt;
  }, text);
  await steps.take(() => dlg.getByTestId("theme-drop").dispatchEvent("drop", { dataTransfer: drop }));
  await expect(dlg.getByText(/A theme named “Solarized Dark” is already in your library/)).toBeVisible();
  await steps.take(() => dlg.getByRole("button", { name: "Keep both and apply" }).click());
  await expectApplied(page, board, "solarized-dark-2", "Solarized Dark 2");
  expect(board.library.map((t) => t.name)).toEqual(["Solarized Dark", "Solarized Dark 2"]);
  steps.measure("importBase16DroppedFile", 4);
  await dlg.getByRole("button", { name: "Undo" }).click();
  await expect(dlg.getByRole("status").filter({ hasText: "Restored the previous theme." })).toBeVisible();
  expect(board.picks.at(-1)).toEqual({ version: 1, theme: null });
});

test("opens the import panel from Settings", async ({ page, isMobile }) => {
  const { board, steps } = await openBoard(page);
  await steps.take(() => page.getByRole("button", { name: "Menu", exact: true }).click());
  await steps.take(() => page.getByRole("menuitem", { name: "Settings" }).click());
  const dlg = page.getByRole("dialog", { name: "Settings" });
  if (isMobile) await steps.take(() => dlg.getByRole("button", { name: /^Themes/ }).click());
  else await steps.take(() => dlg.getByRole("tab", { name: "Themes", exact: true }).click());
  const paste = dlg.getByRole("textbox", { name: "Or paste a theme" });
  await steps.take(() => dlg.getByRole("button", { name: "Paste", exact: true }).click());
  await expect(paste).toBeFocused();
  await steps.take(() => paste.fill(fixture("dracula.vscode.jsonc")));
  await steps.take(() => dlg.getByRole("button", { name: "Save and apply" }).click());
  await expectApplied(page, board, "dracula", "Dracula");
  steps.atOrUnderT3("importPaste", 6);
});

async function expectSwitched(page: Page, board: FakeBoard, id: string, name: string) {
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await expect(dlg.getByRole("status").filter({ hasText: `Theme: ${name}.` })).toBeVisible();
  expect(board.picks.at(-1)).toEqual({ version: 1, theme: id, versions: { [id]: board.library.find((t) => t.id === id)!.version } });
  await expect(page.locator("link#inspan-theme")).toHaveAttribute("data-dark", id);
  await expect(page.locator("body")).toHaveCSS("background-color", rgb(board.resolved(id).dark.canvas));
}

test("keeps the picker's footer and list still while the pointer crosses short, long and pack themes", async ({ page, isMobile }) => {
  const { board } = await openBoard(page);
  const stored = (id: string, name: string, canvas: string, source?: unknown): Stored => ({
    id,
    name,
    updatedAt: "2026-12-01T00:00:00Z",
    version: "v1",
    file: { version: 1, name, appearance: "dark", canvas, accent: "#89b4fa", ...(source ? { source } : {}) },
  });
  board.library = [
    ...["Harbor Dusk", "Moorland", "Quay Night", "Slate Ink", "Tidewater"].map((name, i) => stored(name.toLowerCase().replace(" ", "-"), name, `#1${i}1820`)),
    stored("catppuccin-latte", "Catppuccin Latte, livelier accents", "#eff1f5", catppuccinPack("Catppuccin Latte, livelier accents")),
    stored("catppuccin-frappe", "Catppuccin Frappé", "#303446", catppuccinPack("Catppuccin Frappé")),
    stored("dracula-at-night", "Dracula At Night", "#21222c"),
    stored("catppuccin-mocha-contrast", "Catppuccin Mocha, higher row contrast", "#1e1e2d"),
    stored("catppuccin-mocha", "Catppuccin Mocha", "#1e1e2e"),
    stored("catppuccin-mocha-livelier", "Catppuccin Mocha, livelier accents", "#1e1e2f"),
  ];
  await page.keyboard.press("Shift+T");
  const picker = page.getByRole("dialog", { name: "Themes" });
  const list = picker.getByRole("listbox", { name: "Themes" });
  const short = list.getByRole("option", { name: "Catppuccin Mocha", exact: true });
  const long = list.getByRole("option", { name: "Catppuccin Mocha, livelier accents" });
  const pack = list.locator('[role="option"][data-pack-key]');
  await expect(long).toBeVisible();
  await expect(pack).toHaveCount(1);
  await list.evaluate((l) => {
    l.scrollTop = l.scrollHeight;
  });
  const layout = () =>
    picker.evaluate((pop) => {
      const box = (el: Element) => {
        const r = el.getBoundingClientRect();
        return { x: r.x, y: r.y, width: r.width, height: r.height };
      };
      const l = pop.querySelector(".tp-list")!;
      return {
        pop: box(pop),
        foot: box(pop.querySelector(".tp-foot")!),
        list: box(l),
        overflows: l.scrollHeight > l.clientHeight,
        scrollTop: l.scrollTop,
        buttons: [...pop.querySelectorAll(".tp-foot .pbtn")].map(box),
        edit: box(pop.querySelector(".tp-edit")!),
        labels: [...pop.querySelectorAll(".tp-foot-label")].map((el) => ({
          text: el.textContent,
          width: el.clientWidth,
          clipped: el.scrollWidth > el.clientWidth,
          ellipsis: getComputedStyle(el).textOverflow === "ellipsis",
        })),
      };
    });
  const settled = (id: string) =>
    list.evaluate(
      (l, want) =>
        new Promise<string[]>((done) => {
          const seen: string[] = [];
          const frame = () => {
            seen.push(l.getAttribute("aria-activedescendant") ?? "");
            if (seen.length < 12) requestAnimationFrame(frame);
            else done(seen.filter((s) => s !== want));
          };
          requestAnimationFrame(frame);
        }),
      id,
    );
  const visit = async (option: typeof short, edit: string, at = option) => {
    const r = (await at.boundingBox())!;
    await page.mouse.move(r.x + r.width / 2, r.y + r.height / 2);
    await expect(picker.getByRole("button", { name: edit })).toBeVisible();
    const id = (await option.getAttribute("id"))!;
    await expect(list).toHaveAttribute("aria-activedescendant", id);
    expect(await settled(id)).toEqual([]);
    return layout();
  };

  const first = await visit(short, "Edit Catppuccin Mocha…");
  expect(first.overflows).toBe(true);
  expect(first.scrollTop).toBeGreaterThan(0);
  const packEdit = "Edit Catppuccin Latte, livelier accents…";
  const frappe = pack.locator('[data-palette-key="theme:catppuccin-frappe"]');
  const tours = [
    [long, "Edit Catppuccin Mocha, livelier accents…"],
    [short, "Edit Catppuccin Mocha…"],
    [pack, packEdit],
    [long, "Edit Catppuccin Mocha, livelier accents…"],
    [pack, packEdit],
    [pack, "Edit Catppuccin Frappé…", frappe],
    [short, "Edit Catppuccin Mocha…"],
  ] as const;
  const whole = (now: Awaited<ReturnType<typeof layout>>) => {
    for (const text of ["Import a theme…", "Next palette"]) expect(now.labels.find((l) => l.text === text)).toMatchObject({ clipped: false });
  };
  const inside = (now: Awaited<ReturnType<typeof layout>>) => {
    for (const b of now.buttons) {
      expect(b.x).toBeGreaterThanOrEqual(now.pop.x - 0.5);
      expect(b.x + b.width).toBeLessThanOrEqual(now.pop.x + now.pop.width + 0.5);
      expect(b.y).toBe(now.buttons[0]!.y);
    }
  };
  let packWidth: number | null = null;
  for (const [option, edit, at] of tours) {
    const now = await visit(option, edit, at);
    expect(now.foot).toEqual(first.foot);
    expect(now.list).toEqual(first.list);
    expect(now.scrollTop).toBe(first.scrollTop);
    if (option === pack) {
      await expect(picker.getByRole("button", { name: "Import a theme…" })).toBeVisible();
      await expect(picker.getByRole("button", { name: /^Show the next palette of Catppuccin for VSCode/ })).toBeVisible();
      expect(now.buttons).toHaveLength(3);
      expect(now.edit.width).toBe((packWidth ??= now.edit.width));
      whole(now);
    } else expect(now.edit.width).toBe(first.edit.width);
    const label = now.labels.find((l) => l.text === edit)!;
    if (edit.includes("livelier")) expect(label).toMatchObject({ clipped: true, ellipsis: true });
    inside(now);
  }

  if (isMobile) await page.setViewportSize({ width: 320, height: 844 });
  const narrow = await visit(pack, packEdit);
  expect(narrow.buttons).toHaveLength(3);
  inside(narrow);
  whole(narrow);
  for (const size of [18, 48]) {
    await picker.evaluate((pop, px) => {
      for (const b of pop.querySelectorAll<HTMLElement>(".tp-foot .pbtn")) b.style.fontSize = `${px}px`;
    }, size);
    const big = await layout();
    expect(big.buttons).toHaveLength(3);
    inside(big);
    expect(big.edit.width).toBeGreaterThanOrEqual(Math.min(6 * size, 0.12 * big.foot.width) - 0.5);
    for (const l of big.labels) expect(l.width).toBeGreaterThan(0);
  }
});

test("switches Catppuccin palettes from Settings and the top-bar picker, and saves one more from its entry", async ({ page, isMobile }) => {
  const { board, steps } = await openBoard(page);
  const dlg = await openImport(page, steps);
  await steps.take(() => page.keyboard.type("catppuccin"));
  await steps.take(() => dlg.getByRole("button", { name: "Install Catppuccin for VSCode" }).click());
  for (const label of ["Catppuccin Mocha", "Catppuccin Latte"]) {
    await dlg.getByRole("button", { name: new RegExp(`^${label}`) }).click();
    await dlg.getByRole("button", { name: "Save and apply" }).click();
    await expect(dlg.getByRole("button", { name: `${label} In your library` })).toBeVisible();
  }
  await dlg.getByRole("button", { name: "Done" }).click();
  const pack = "Catppuccin for VSCode 3.17.0";
  await steps.take(() => dlg.getByText("Your themes", { exact: true }).click());
  const switcher = dlg.getByRole("group", { name: `Switch ${pack} palette` });
  await expect(switcher.getByRole("button", { name: "Catppuccin Latte" })).toHaveAttribute("aria-pressed", "true");
  const searches = board.searches.length;

  await steps.take(() => switcher.getByRole("button", { name: "Catppuccin Mocha" }).click());
  await expectSwitched(page, board, "catppuccin-mocha", "Catppuccin Mocha");
  await expect(switcher.getByRole("button", { name: "Catppuccin Mocha" })).toHaveAttribute("aria-pressed", "true");

  await steps.take(() => dlg.getByRole("button", { name: `Manage the palettes of ${pack}` }).click());
  await steps.take(() => dlg.getByRole("button", { name: `Find the other palettes of ${pack}` }).click());
  const missing = dlg.getByRole("list", { name: `Palettes of ${pack} not saved yet` });
  await expect(missing.getByRole("listitem")).toHaveCount(2);
  await steps.take(() => missing.getByRole("button", { name: "Save Catppuccin Frappé" }).click());
  await expect(dlg.getByRole("status").filter({ hasText: "Saved Catppuccin Frappé to your themes." })).toBeVisible();
  expect(board.installs.at(-1)).toEqual({ namespace: "catppuccin", name: "catppuccin-vsc", version: "3.17.0" });
  expect(board.searches).toHaveLength(searches);
  await steps.take(() => switcher.getByRole("button", { name: "Catppuccin Frappé" }).click());
  await expectSwitched(page, board, "catppuccin-frappe", "Catppuccin Frappé");

  await page.keyboard.press("Escape");
  await expect(dlg).toBeHidden();
  await page.getByRole("button", { name: "Menu", exact: true }).hover();
  await steps.take(() => page.keyboard.press("Shift+T"));
  const picker = page.getByRole("dialog", { name: "Themes" });
  const option = picker.locator('[role="option"][data-pack-key]');
  await expect(option).toHaveCount(1);
  await expect(option).toHaveAttribute("data-theme-key", "theme:catppuccin-frappe");
  await picker.getByRole("option", { name: /^Dispatch\b/ }).hover();
  await expect(option).toHaveAttribute("aria-selected", "false");
  await option.getByText("Catppuccin Frappé", { exact: true }).hover();
  await expect(option).toHaveAttribute("aria-selected", "true");
  await expect(picker.getByRole("button", { name: "Show the next palette of Catppuccin for VSCode: Catppuccin Mocha" })).toBeVisible();
  const box = (await picker.boundingBox())!;
  for (const b of await picker.locator(".tp-foot .pbtn").all()) {
    const r = (await b.boundingBox())!;
    expect(r.x + r.width).toBeLessThanOrEqual(box.x + box.width + 0.5);
  }
  if (isMobile) await steps.take(() => option.locator('[data-palette-key="theme:catppuccin-latte"]').click());
  else {
    await steps.take(() => page.keyboard.press("ArrowLeft"));
    await expect(option).toHaveAttribute("data-theme-key", "theme:catppuccin-latte");
    await expect(page.locator("body")).toHaveCSS("background-color", rgb(board.resolved("catppuccin-latte").dark.canvas));
    await steps.take(() => page.keyboard.press("Enter"));
  }
  await expect.poll(() => board.picks.at(-1)).toMatchObject({ version: 1, theme: "catppuccin-latte" });
  await expect(page.locator("link#inspan-theme")).toHaveAttribute("data-dark", "catppuccin-latte");

  const other = await page.context().newPage();
  await setPrefs(other, "dark", "dispatch");
  await serveBoard(other, boardState());
  await board.serve(other);
  await other.goto("./");
  await expect(other.locator(".top")).toBeVisible();
  await fromMenu(other, "Themes");
  const there = other.getByRole("dialog", { name: "Themes" }).locator('[role="option"][data-pack-key]');
  await expect(there).toHaveAttribute("data-theme-key", "theme:catppuccin-latte");
  await expect(there).toHaveAttribute("data-current", "");
  await other.keyboard.press("Escape");
  await expect(other.locator("link#inspan-theme")).toHaveAttribute("data-dark", "catppuccin-latte");
  await expect(other.locator("body")).toHaveCSS("background-color", rgb(board.resolved("catppuccin-latte").dark.canvas));
  await other.close();
});
