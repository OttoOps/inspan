import { expect, test, type Locator, type Page } from "@playwright/test";
import { builtinTheme } from "../src/theme/builtins";
import { boardState, fromMenu, serveBoard, watchCsp } from "./board";
import { contrastMisses, setPrefs } from "./parity";
import { FakeThemes, QUAY, quayTheme, resolved, rgb, type Pick } from "./themes";

async function openBoard(page: Page, pick: Pick) {
  const csp = await watchCsp(page);
  await setPrefs(page, "dark", "dispatch");
  await serveBoard(page, boardState());
  const themes = new FakeThemes(pick);
  await themes.serve(page);
  await page.goto("./");
  await expect(page.locator(".top")).toBeVisible();
  return { themes, csp };
}

type ThemeTask = "Your themes" | "Built-in themes" | "Import a theme" | "Theme chat";

function summary(dlg: Locator, name: ThemeTask) {
  return dlg.locator("summary").filter({ has: dlg.page().getByRole("heading", { name, exact: true }) });
}

async function openThemesTab(page: Page, isMobile: boolean, ...tasks: ThemeTask[]): Promise<Locator> {
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  if (isMobile) await dlg.getByRole("button", { name: /^Themes/ }).click();
  else await dlg.getByRole("tab", { name: "Themes", exact: true }).click();
  await expect(dlg.getByRole("heading", { name: "Current themes" })).toBeVisible();
  for (const name of tasks) await summary(dlg, name).click();
  return dlg;
}

async function closeSettings(page: Page) {
  await page.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: "Close", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Settings" })).toBeHidden();
}

async function pickerOption(page: Page, name: string): Promise<Locator> {
  await fromMenu(page, "Themes");
  const picker = page.getByRole("dialog", { name: "Themes" });
  await expect(picker).toBeVisible();
  return picker.getByRole("option", { name: new RegExp(`^${name}`) });
}

const body = (page: Page) => page.locator("body");
const row = (dlg: Locator, key: string) => dlg.locator(`li[data-theme-key="${key}"]`);

test("lists every theme and marks the current pair", async ({ page, isMobile }) => {
  const { csp } = await openBoard(page, { light: "linen", dark: "quay-night" });
  const dlg = await openThemesTab(page, isMobile, "Your themes", "Built-in themes");
  await expect(dlg.getByRole("list", { name: "Your themes" }).getByRole("listitem")).toHaveCount(1);
  await expect(dlg.getByRole("list", { name: "Built-in themes" }).getByRole("listitem")).toHaveCount(7);
  await expect(row(dlg, "theme:quay-night")).toContainText("Current for dark mode");
  await expect(row(dlg, "theme:linen")).toContainText("Current for light mode");
  await expect(row(dlg, "theme:quay-night")).toContainText(/Dark(?! and)/);
  await expect(row(dlg, "theme:fjord")).toContainText("Light and dark");
  await summary(dlg, "Your themes").hover();
  expect(await contrastMisses(page, ".tl-saved > .conf-summary")).toEqual([]);
  const linen = row(dlg, "theme:linen").locator("summary");
  await linen.click();
  await linen.hover();
  expect(await contrastMisses(page, ".tl-choice[open] > summary")).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
  expect(await csp()).toEqual([]);
});

test("finds each theme source without applying a theme", async ({ page, isMobile }) => {
  const { csp, themes } = await openBoard(page, { light: "linen", dark: "quay-night" });
  const dlg = await openThemesTab(page, isMobile);
  await expect(dlg.locator(".tl-mode").filter({ hasText: "Light" })).toContainText("Linen");
  await expect(dlg.locator(".tl-mode").filter({ hasText: "Dark" })).toContainText("Quay Night");
  await expect(dlg.getByRole("button", { name: "Apply Fjord" })).toBeHidden();
  await expect(dlg.getByRole("button", { name: "Delete Quay Night" })).toBeHidden();
  await expect(dlg.getByRole("textbox", { name: "Or paste a theme" })).toBeHidden();
  await expect(dlg.locator(".tl-tasks > details[open], .tl-import > details[open]")).toHaveCount(0);
  const links = dlg.getByRole("navigation", { name: "Import source" });
  await links.getByRole("button", { name: "From a file" }).click();
  await expect(dlg.getByRole("heading", { name: "From a file" })).toBeFocused();
  await summary(dlg, "Import a theme").click();
  const search = dlg.getByRole("combobox", { name: "Search settings" });
  for (const [query, destination] of [
    ["apply to", dlg.getByRole("radio", { name: "Both modes" })],
    ["import a theme", summary(dlg, "Import a theme")],
    ["from a file", dlg.getByRole("heading", { name: "From a file" })],
    ["open vsx", dlg.getByRole("searchbox", { name: "Search Open VSX themes" })],
    ["theme chat", dlg.getByRole("textbox", { name: "Describe a theme change" })],
    ["paste a theme", dlg.getByRole("textbox", { name: "Or paste a theme" })],
    ["built-in themes", summary(dlg, "Built-in themes")],
    ["default", row(dlg, "default").locator("summary")],
    ["your themes", summary(dlg, "Your themes")],
  ] as const) {
    await search.fill(query);
    await search.press("Enter");
    await expect(destination).toBeFocused();
  }
  const fjord = row(dlg, "theme:fjord").locator("summary");
  await expect(fjord).toBeVisible();
  await fjord.focus();
  await page.keyboard.press("Enter");
  await expect(dlg.getByRole("button", { name: "Apply Fjord" })).toBeVisible();
  await expect(dlg.getByRole("button", { name: "Export Fjord" })).toBeInViewport();
  await row(dlg, "theme:harbor").locator("summary").click();
  await expect(dlg.getByRole("button", { name: "Apply Fjord" })).toBeHidden();
  await expect(dlg.getByRole("button", { name: "Export Harbor" })).toBeVisible();
  await search.fill("fjord");
  await search.press("Enter");
  await expect(fjord).toBeFocused();
  await expect(dlg.getByRole("button", { name: "Export Fjord" })).toBeInViewport();
  await expect(dlg.getByRole("button", { name: "Apply Harbor" })).toBeHidden();
  await expect(dlg.getByRole("button", { name: "Edit Quay Night" })).toBeVisible();
  expect(themes.picks).toEqual([]);
  expect(await csp()).toEqual([]);
});

test("locates either current theme without changing the modes or saving", async ({ page, isMobile }) => {
  const { themes, csp } = await openBoard(page, { light: "linen", dark: "quay-night" });
  const dlg = await openThemesTab(page, isMobile);
  const light = dlg.locator(".tl-mode").filter({ has: page.getByRole("button", { name: /Show Linen in the library/ }) });
  const preview = await light.locator(".tl-preview").boundingBox();
  if (!preview) throw new Error("Light preview is missing");
  await page.mouse.click(preview.x + preview.width / 2, preview.y + preview.height / 2);
  await expect(row(dlg, "theme:linen").locator("summary")).toBeFocused();
  await expect(dlg.getByRole("button", { name: "Customize Linen" })).toBeInViewport();
  await expect(dlg.getByRole("radio", { name: "Both modes" })).toBeChecked();
  await dlg.getByRole("radio", { name: "Light", exact: true }).check();
  await dlg.getByRole("button", { name: /Show Quay Night in the library/ }).press("Enter");
  const edit = dlg.getByRole("button", { name: "Edit Quay Night" });
  await expect(edit).toBeFocused();
  await expect(edit).toBeInViewport();
  await expect(dlg.getByRole("radio", { name: "Light", exact: true })).toBeChecked();
  await edit.click();
  const editor = dlg.getByRole("dialog", { name: "Edit Quay Night" });
  await expect(editor.getByRole("button", { name: "Save", exact: true })).toHaveAccessibleDescription(/both modes for everyone.*dark theme uses this file/i);
  await editor.getByRole("button", { name: "Cancel" }).click();
  await expect(edit).toBeFocused();
  expect(themes.picks).toEqual([]);
  expect(themes.saves).toEqual([]);
  expect(await csp()).toEqual([]);
});

test("applies a theme from Settings and the picker shows it", async ({ page, isMobile }) => {
  const { themes } = await openBoard(page, null);
  const dlg = await openThemesTab(page, isMobile, "Built-in themes");
  await row(dlg, "theme:fjord").locator("summary").click();
  await expect(row(dlg, "theme:fjord")).toContainText("Both modes for everyone");
  await dlg.getByRole("button", { name: "Apply Fjord" }).click();
  await expect(dlg.getByRole("status").filter({ hasText: "Theme: Fjord." })).toBeVisible();
  await expect(row(dlg, "theme:fjord").getByRole("button", { name: "Undo" })).toBeInViewport({ ratio: 1 });
  await expect(body(page)).toHaveCSS("background-color", rgb(builtinTheme("fjord")!.theme.dark.canvas));
  await expect(row(dlg, "theme:fjord")).toContainText("Current");
  await expect(dlg.getByRole("button", { name: "Apply Fjord" })).toBeDisabled();
  expect(themes.picks).toEqual([{ version: 1, theme: "fjord" }]);
  await dlg.getByRole("radio", { name: "Light" }).check();
  await summary(dlg, "Your themes").click();
  const apply = dlg.getByRole("button", { name: `Apply to Light, ${QUAY.name}` });
  await expect(apply).toHaveText("Apply to Light");
  await apply.click();
  await expect(dlg.getByRole("status").filter({ hasText: `Light theme: ${QUAY.name}.` })).toBeVisible();
  await expect(row(dlg, "theme:quay-night")).toContainText("Current for light mode");
  await expect(row(dlg, "theme:fjord")).toContainText("Current for dark mode");
  expect(themes.picks.at(-1)).toEqual({ version: 1, light: "quay-night", versions: { "quay-night": "v0" } });
  await closeSettings(page);
  await expect(await pickerOption(page, "Fjord")).toHaveAccessibleName(/current/);
});

test("keeps Undo beside a theme in a long library until a later choice replaces it", async ({ page, isMobile }) => {
  const { themes } = await openBoard(page, null);
  for (let i = 0; i < 14; i++) {
    themes.library.set(`sample-${i}`, { ...QUAY, name: `Sample ${i}` });
  }
  const dlg = await openThemesTab(page, isMobile, "Your themes", "Built-in themes");
  await row(dlg, "theme:fjord").locator("summary").click();
  await dlg.getByRole("button", { name: "Apply Fjord" }).click();
  const undo = dlg.getByRole("button", { name: "Undo", exact: true });
  await expect(undo).toBeInViewport({ ratio: 1 });
  await expect(row(dlg, "theme:fjord").locator("summary")).toBeInViewport();
  await dlg.getByRole("button", { name: "Paste", exact: true }).click();
  await dlg.getByLabel("Or paste a theme").fill(JSON.stringify({ ...QUAY, name: "Harbor lights" }));
  await dlg.getByRole("button", { name: "Save and apply" }).click();
  await expect(dlg.getByRole("status").filter({ hasText: "Theme: Harbor lights." })).toBeInViewport();
  await expect(undo).toHaveCount(1);
  await expect(undo).toBeInViewport({ ratio: 1 });
  await undo.click();
  await expect(dlg.getByText("Restored the previous theme.")).toBeInViewport();
  expect(themes.pick).toEqual({ light: "fjord", dark: "fjord" });
});

test("previews in this browser and applies and undoes only the chosen mode", async ({ page, isMobile }) => {
  const { themes, csp } = await openBoard(page, { light: "linen", dark: "fjord" });
  const dlg = await openThemesTab(page, isMobile);
  await dlg.getByRole("radio", { name: "Dark" }).check();
  await expect(dlg.getByRole("group", { name: "Apply to" })).toHaveAccessibleDescription(/changes dark mode for everyone/);
  await dlg.getByRole("button", { name: "Paste", exact: true }).click();
  const paste = dlg.getByRole("textbox", { name: "Or paste a theme" });
  await expect(paste).toBeFocused();
  const slate = { version: 1, name: "Acme Slate", appearance: "dark", canvas: "#1c2128", accent: "#d29922" };
  const previous = rgb(builtinTheme("fjord")!.theme.dark.canvas);
  const canvas = rgb(resolved("acme-slate", slate).dark.canvas);
  await paste.fill(JSON.stringify(slate));
  await expect(body(page)).toHaveCSS("background-color", canvas);
  await summary(dlg, "Import a theme").click();
  await expect(body(page)).toHaveCSS("background-color", previous);
  await summary(dlg, "Import a theme").click();
  await expect(paste).toHaveValue(JSON.stringify(slate));
  await expect(body(page)).toHaveCSS("background-color", canvas);
  await summary(dlg, "Theme chat").click();
  await expect(paste).toBeHidden();
  await expect(body(page)).toHaveCSS("background-color", previous);
  expect(themes.picks).toEqual([]);
  expect(themes.saves).toEqual([]);
  await summary(dlg, "Import a theme").click();
  await expect(dlg.getByText(/Only you see this preview/)).toContainText("changes dark mode for everyone");
  await dlg.getByRole("button", { name: "Save and apply" }).click();
  await expect(dlg.getByRole("status").filter({ hasText: "Dark theme: Acme Slate." })).toBeVisible();
  expect(themes.picks).toEqual([{ version: 1, dark: "acme-slate", versions: { "acme-slate": "w1" } }]);
  expect(themes.pick).toEqual({ light: "linen", dark: "acme-slate" });
  await dlg.getByRole("radio", { name: "Light" }).check();
  await dlg.getByRole("button", { name: "Undo" }).click();
  await expect(body(page)).toHaveCSS("background-color", previous);
  expect(themes.picks.at(-1)).toEqual({ version: 1, dark: "fjord" });
  expect(themes.pick).toEqual({ light: "linen", dark: "fjord" });
  expect(await csp()).toEqual([]);
});

test("keeps the picker's selected mode on a direct import and Undo", async ({ page }) => {
  const { themes } = await openBoard(page, { light: "linen", dark: "fjord" });
  await page.keyboard.press("Shift+T");
  const picker = page.getByRole("dialog", { name: "Themes" });
  await picker.getByRole("group", { name: "Theme for" }).getByRole("radio", { name: "Dark" }).check();
  await picker.getByRole("button", { name: "Import a theme…" }).click();
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await expect(dlg.getByRole("radio", { name: "Dark", exact: true })).toBeChecked();
  await expect(dlg.getByRole("searchbox", { name: "Search Open VSX themes" })).toBeFocused();
  await dlg.getByLabel("Or paste a theme").fill(JSON.stringify({ ...QUAY, name: "Acme Slate" }));
  await dlg.getByRole("button", { name: "Save and apply" }).click();
  await dlg.getByRole("button", { name: "Undo" }).click();
  await expect(dlg.getByText("Restored the previous theme.")).toBeVisible();
  expect(themes.picks).toEqual([{ version: 1, dark: "acme-slate", versions: { "acme-slate": "w1" } }, { version: 1, dark: "fjord" }]);
  expect(themes.pick).toEqual({ light: "linen", dark: "fjord" });
});

test("keeps the edited theme and Undo in view in a long library", async ({ page, isMobile }) => {
  const { themes } = await openBoard(page, null);
  for (let i = 0; i < 14; i++) {
    themes.library.set(`sample-${i}`, { ...QUAY, name: `Sample ${i}` });
    themes.versions.set(`sample-${i}`, "v0");
  }
  const dlg = await openThemesTab(page, isMobile, "Your themes");
  const last = row(dlg, "theme:sample-13");
  await last.locator("summary").click();
  await last.getByRole("button", { name: "Edit Sample 13" }).click();
  const editor = dlg.getByRole("dialog", { name: "Edit Sample 13" });
  await editor.getByRole("textbox", { name: "Name" }).fill("Sample Dusk");
  await editor.getByRole("button", { name: "Save", exact: true }).click();
  await expect(last.getByRole("button", { name: "Undo" })).toBeInViewport({ ratio: 1 });
  const edit = last.getByRole("button", { name: "Edit Sample Dusk" });
  await expect(edit).toBeFocused();
  await expect(edit).toBeInViewport({ ratio: 1 });
});

test("keeps a pending search until the user finishes a theme edit", async ({ page, isMobile }) => {
  const { themes } = await openBoard(page, null);
  const dlg = await openThemesTab(page, isMobile, "Built-in themes");
  await row(dlg, "theme:linen").locator("summary").click();
  await dlg.getByRole("button", { name: "Customize Linen" }).click();
  const editor = dlg.getByRole("dialog", { name: "Customize Linen" });
  const name = editor.getByRole("textbox", { name: "Name" });
  await name.fill("Linen in progress");
  const search = dlg.getByRole("combobox", { name: "Search settings" });
  await search.fill("fjord");
  await search.press("Enter");
  await expect(editor.getByText("Save or cancel this edit to open Fjord.")).toBeVisible();
  await expect(name).toHaveValue("Linen in progress");
  await editor.getByRole("button", { name: "Stay here" }).click();
  await expect(name).toBeFocused();
  await expect(name).toHaveValue("Linen in progress");
  await search.fill("fjord");
  await search.press("Enter");
  await editor.getByRole("button", { name: "Cancel" }).click();
  await expect(row(dlg, "theme:fjord").locator("summary")).toBeFocused();
  await expect(dlg.getByRole("button", { name: "Apply Fjord" })).toBeInViewport();
  await dlg.getByRole("button", { name: "Customize Fjord" }).click();
  await search.fill("default");
  await search.press("Enter");
  await expect(row(dlg, "default").locator("summary")).toBeFocused();
  expect(themes.picks).toEqual([]);
  expect(themes.saves).toEqual([]);
});

function pauseResponse() {
  let release!: () => void;
  const pending = new Promise<void>((resolve) => { release = resolve; });
  return { pending, release };
}

for (const [query, selector, collapse, error] of [
  ["Default", '[data-theme-key="default"] summary', true],
  ["Linen", '[data-theme-key="theme:linen"] summary', true],
  ["Linen", '[data-theme-key="theme:linen"] summary', false],
  ["From a file", ".ti-file-head", true, "before"],
  ["From a file", ".ti-file-head", true, "after"],
] as const) {
  const scenario = error ? `a load error ${error} saving` : `Your themes ${collapse ? "closed" : "open"}`;
  test(`keeps ${query} and Undo in view during a save with ${scenario}`, async ({ page, isMobile }) => {
    const name = error ? "W".repeat(48) : "Quay Dusk";
    const load = error === "after" ? pauseResponse() : null;
    if (error) {
      await page.setViewportSize(isMobile ? { width: 320, height: 360 } : { width: 1024, height: 390 });
      await page.route(/\/api\/settings$/, async (route) => {
        if (load) await load.pending;
        await route.fulfill({ status: 500, json: { error: "The settings file could not be read." } });
      });
    }
    await openBoard(page, null);
    const dlg = await openThemesTab(page, isMobile, "Your themes");
    await dlg.getByRole("button", { name: "Edit Quay Night" }).click();
    const editor = dlg.getByRole("dialog", { name: "Edit Quay Night" });
    await editor.getByRole("textbox", { name: "Name" }).fill(name);
    const search = dlg.getByRole("combobox", { name: "Search settings" });
    await search.fill("fjord");
    await search.press("Enter");
    await expect(editor.getByText("Save or cancel this edit to open Fjord.")).toBeVisible();
    const result = dlg.locator(selector);
    const save = pauseResponse();
    await page.route(/\/api\/board\/theme$/, async (route) => {
      await save.pending;
      await route.fallback();
    }, { times: 1 });
    try {
      await editor.getByRole("button", { name: "Save", exact: true }).click();
      await expect(editor).toBeHidden();
      if (collapse) await summary(dlg, "Your themes").click();
      await search.fill(query);
      await search.press("Enter");
      await expect(result).toBeFocused();
      await expect(result).toBeInViewport({ ratio: 1 });
    } finally {
      save.release();
    }
    const undo = dlg.getByRole("button", { name: "Undo" });
    if (load) {
      await expect(undo).toBeInViewport({ ratio: 1 });
      await expect(result).toBeInViewport({ ratio: 1 });
      load.release();
    }
    if (error) await expect(dlg.getByRole("button", { name: "Try again" })).toBeInViewport({ ratio: 1 });
    await expect(undo).toBeInViewport({ ratio: 1 });
    await expect(dlg.getByText(`Theme: ${name}, saved to your themes.`)).toBeInViewport({ ratio: 1 });
    await expect(result).toBeFocused();
    await expect(result).toBeInViewport({ ratio: 1 });
    await undo.click();
    await expect(dlg.getByText("Restored the previous theme.")).toBeInViewport();
    await expect(result).toBeInViewport({ ratio: 1 });
    await search.fill("appearance");
    await search.press("Enter");
    await expect(dlg.getByText("Restored the previous theme.")).toBeHidden();
  });
}

test("edits a theme from Settings and the picker shows the new name", async ({ page, isMobile }) => {
  const { themes } = await openBoard(page, null);
  const dlg = await openThemesTab(page, isMobile, "Your themes");
  await dlg.getByRole("button", { name: `Edit ${QUAY.name}` }).click();
  const editor = dlg.getByRole("dialog", { name: `Edit ${QUAY.name}` });
  await expect(editor).toBeVisible();
  await expect(dlg.getByRole("textbox", { name: "Or paste a theme" })).toBeHidden();
  await editor.getByRole("textbox", { name: "Name" }).fill("Quay Dusk");
  await editor.getByRole("button", { name: "Save" }).click();
  await expect(dlg.getByRole("status").filter({ hasText: "Theme: Quay Dusk, saved to your themes." })).toBeVisible();
  await expect(dlg.getByRole("button", { name: "Edit Quay Dusk" })).toBeFocused();
  await expect(body(page)).toHaveCSS("background-color", rgb(quayTheme().dark.canvas));
  expect(themes.saves.map((s) => s.id)).toEqual(["quay-night"]);
  await closeSettings(page);
  await expect(await pickerOption(page, "Quay Dusk")).toHaveAccessibleName(/current/);
});

test("Escape in the editor leaves Settings open", async ({ page, isMobile }) => {
  await openBoard(page, null);
  const dlg = await openThemesTab(page, isMobile, "Built-in themes");
  await row(dlg, "theme:linen").locator("summary").click();
  await dlg.getByRole("button", { name: "Customize Linen" }).click();
  const editor = dlg.getByRole("dialog", { name: "Customize Linen" });
  await expect(editor).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(editor).toBeHidden();
  await expect(dlg).toBeVisible();
  await expect(dlg.getByRole("button", { name: "Customize Linen" })).toBeFocused();
});

test("deletes a theme from Settings and drops it from the picker", async ({ page, isMobile }) => {
  const { themes } = await openBoard(page, null);
  const dlg = await openThemesTab(page, isMobile, "Your themes");
  await dlg.getByRole("button", { name: `Delete ${QUAY.name}` }).click();
  await expect(dlg.getByRole("status").filter({ hasText: `Deleted ${QUAY.name}.` })).toBeVisible();
  await expect(dlg.getByText(/No themes of your own yet/)).toBeVisible();
  expect(themes.removes).toEqual(["quay-night"]);
  await closeSettings(page);
  const gone = await pickerOption(page, "Fjord");
  await expect(gone).toBeVisible();
  await expect(page.getByRole("dialog", { name: "Themes" }).getByRole("option", { name: new RegExp(`^${QUAY.name}`) })).toHaveCount(0);
  await page.keyboard.press("Escape");
  const again = await openThemesTab(page, isMobile, "Your themes");
  await expect(again.getByText(/No themes of your own yet/)).toBeVisible();
});

test("Undo after a delete in Settings saves the theme back", async ({ page, isMobile }) => {
  const { themes } = await openBoard(page, null);
  const dlg = await openThemesTab(page, isMobile, "Your themes");
  await dlg.getByRole("button", { name: `Delete ${QUAY.name}` }).click();
  await dlg.getByRole("button", { name: "Undo" }).click();
  await expect(dlg.getByRole("status").filter({ hasText: "Restored the previous theme." })).toBeVisible();
  await expect(row(dlg, "theme:quay-night")).toBeVisible();
  expect(themes.guards.at(-1)).toMatchObject({ method: "PUT", id: "quay-night", ifNoneMatch: "*" });
});

test("exports a theme from Settings as its JSON file", async ({ page, isMobile }) => {
  await openBoard(page, null);
  const dlg = await openThemesTab(page, isMobile, "Your themes");
  const download = page.waitForEvent("download");
  await dlg.getByRole("button", { name: `Export ${QUAY.name}` }).click();
  const file = await download;
  expect(file.suggestedFilename()).toBe("quay-night.json");
});

test("keeps an import preview on the page after the editor is cancelled", async ({ page, isMobile }) => {
  await openBoard(page, null);
  const dlg = await openThemesTab(page, isMobile, "Built-in themes", "Import a theme");
  const slate = { version: 1, name: "Acme Slate", appearance: "dark", canvas: "#1c2128", accent: "#d29922" };
  const canvas = rgb(resolved("acme-slate", slate).dark.canvas);
  await dlg.getByRole("textbox", { name: "Or paste a theme" }).fill(JSON.stringify(slate));
  await expect(dlg.getByRole("heading", { name: "Preview" })).toBeVisible();
  await expect(body(page)).toHaveCSS("background-color", canvas);
  await row(dlg, "theme:linen").locator("summary").click();
  await dlg.getByRole("button", { name: "Customize Linen" }).click();
  const editor = dlg.getByRole("dialog", { name: "Customize Linen" });
  await expect(body(page)).toHaveCSS("background-color", rgb(builtinTheme("linen")!.theme.dark.canvas));
  await editor.getByRole("button", { name: "Cancel" }).click();
  await expect(editor).toBeHidden();
  await expect(dlg.getByRole("heading", { name: "Preview" })).toBeVisible();
  await expect(body(page)).toHaveCSS("background-color", canvas);
});

test("keeps an import preview on the page after the editor saves", async ({ page, isMobile }) => {
  await openBoard(page, null);
  const dlg = await openThemesTab(page, isMobile, "Built-in themes", "Import a theme");
  const slate = { version: 1, name: "Acme Slate", appearance: "dark", canvas: "#1c2128", accent: "#d29922" };
  const canvas = rgb(resolved("acme-slate", slate).dark.canvas);
  await dlg.getByRole("textbox", { name: "Or paste a theme" }).fill(JSON.stringify(slate));
  await expect(body(page)).toHaveCSS("background-color", canvas);
  await row(dlg, "theme:linen").locator("summary").click();
  await dlg.getByRole("button", { name: "Customize Linen" }).click();
  await dlg.getByRole("dialog", { name: "Customize Linen" }).getByRole("button", { name: "Save" }).click();
  await expect(dlg.getByRole("status").filter({ hasText: "Theme: Linen copy, saved to your themes." })).toBeVisible();
  await expect(dlg.getByRole("heading", { name: "Preview" })).toBeVisible();
  await expect(body(page)).toHaveCSS("background-color", canvas);
});
