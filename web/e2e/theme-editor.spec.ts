import { readFile } from "node:fs/promises";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { builtinTheme } from "../src/theme/builtins";
import { editTarget, setOverride, setSeed } from "../src/theme/editor";
import { themeEntries } from "../src/theme/picker";
import { boardState, serveBoard, watchCsp } from "./board";
import { setPrefs } from "./parity";
import { FakeThemes, QUAY, quayTheme, resolved, rgb, Steps, type Pick } from "./themes";

async function openBoard(page: Page, pick: Pick) {
  const csp = await watchCsp(page);
  await setPrefs(page, "dark", "dispatch");
  await serveBoard(page, boardState());
  const themes = new FakeThemes(pick);
  await themes.serve(page);
  await page.goto("./");
  await expect(page.locator(".top")).toBeVisible();
  await page.locator("body").evaluate((b) => b.focus());
  return { themes, csp };
}

async function editorFor(page: Page, search: string, button: string): Promise<Locator> {
  await page.keyboard.press("Shift+T");
  const picker = page.getByRole("dialog", { name: "Themes" });
  await expect(picker.getByRole("option", { name: /^Quay Night/ })).toBeVisible();
  await picker.getByRole("combobox", { name: "Search themes" }).fill(search);
  await picker.getByRole("button", { name: button }).click();
  const editor = page.getByRole("dialog", { name: button.replace(/…$/, "") });
  await expect(editor).toBeVisible();
  return editor;
}

async function tabTo(page: Page, target: Locator, most = 24) {
  for (let i = 0; i < most; i++) {
    if (await target.evaluate((el) => el === document.activeElement)) return;
    await page.keyboard.press("Tab");
  }
  await expect(target).toBeFocused();
}

async function fits(page: Page, dialog: Locator) {
  await dialog.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
  const box = (await dialog.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize()!.width);
}

const body = (page: Page) => page.locator("body");
const inline = (page: Page, name: string) => page.evaluate((n) => document.documentElement.style.getPropertyValue(n), name);
const dispatchCanvas = () => rgb(builtinTheme("dispatch")!.theme.dark.canvas);

test("customizes the current theme by hand in five steps, saves the copy and applies it with Undo", async ({ page }) => {
  const { themes, csp } = await openBoard(page, null);
  const steps = new Steps();
  await steps.take(() => page.keyboard.press("Shift+T"));
  await steps.take(() => page.getByRole("dialog", { name: "Themes" }).getByRole("button", { name: "Customize Dispatch…" }).click());
  const editor = page.getByRole("dialog", { name: "Customize Dispatch" });
  await expect(editor.getByRole("textbox", { name: "Name", exact: true })).toHaveValue("Dispatch copy");
  await fits(page, editor);
  const accent = editor.getByRole("textbox", { name: "Accent", exact: true });
  await expect(accent).not.toBeFocused();
  await steps.take(() => accent.click());
  await steps.take(() => page.keyboard.type("#3f8f5a"));
  await expect(accent).toHaveValue("#3f8f5a");
  const file = setSeed(editTarget(themeEntries("dispatch", [])[0]!, "dark").file, "dark", "accent", "#3f8f5a");
  const theme = resolved("dispatch-copy", file);
  await expect.poll(() => inline(page, "--theme-active-fill")).toBe(theme.dark["active-fill"]);
  await steps.take(() => editor.getByRole("button", { name: "Save" }).click());

  await expect(editor).toBeHidden();
  expect(themes.saves).toEqual([{ id: "dispatch-copy", file }]);
  expect(themes.picks).toEqual([{ version: 1, theme: "dispatch-copy", versions: { "dispatch-copy": "w1" } }]);
  await expect(page.locator("link#inspan-theme")).toHaveAttribute("data-dark", "dispatch-copy");
  await expect(body(page)).toHaveCSS("background-color", rgb(theme.dark.canvas));
  steps.atOrUnderT3("customize", 5);
  expect(await page.evaluate(() => document.documentElement.getAttribute("style") ?? "")).not.toContain("--theme-");
  const toast = page.getByRole("status").filter({ hasText: "Theme: Dispatch copy, saved to your themes." });
  await expect(toast).toBeVisible();
  await toast.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByText("Restored the previous theme.")).toBeVisible();
  expect(themes.picks.at(-1)).toEqual({ version: 1, theme: null });
  await expect(page.locator("link#inspan-theme")).toHaveCount(0);
  await expect(body(page)).toHaveCSS("background-color", dispatchCanvas());
  expect(await csp()).toEqual([]);
});

test("edits seeds and an override by keyboard alone with a live preview, and refuses a failing override by role, pair and ratio", async ({ page }) => {
  const { themes } = await openBoard(page, null);
  await page.keyboard.press("Shift+T");
  const picker = page.getByRole("dialog", { name: "Themes" });
  await expect(picker.getByRole("option", { name: QUAY.name })).toBeVisible();
  for (let i = 0; i < 40 && (await picker.locator('[aria-selected="true"]').textContent()) !== QUAY.name; i++) await page.keyboard.press("ArrowDown");
  await expect(body(page)).toHaveCSS("background-color", rgb(quayTheme().dark.canvas));
  await tabTo(page, picker.getByRole("button", { name: "Edit Quay Night…" }));
  await page.keyboard.press("Enter");
  const editor = page.getByRole("dialog", { name: "Edit Quay Night" });
  await expect(editor.getByRole("textbox", { name: "Name", exact: true })).toBeFocused();
  await fits(page, editor);

  const canvas = editor.getByRole("textbox", { name: "Canvas", exact: true });
  await tabTo(page, canvas);
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.type("#14202c");
  await expect(body(page)).toHaveCSS("background-color", rgb("#14202c"));

  const role = editor.getByRole("combobox", { name: "Role to override" });
  await tabTo(page, role);
  await role.selectOption("surface");
  await page.keyboard.press("Tab");
  await expect(editor.getByRole("button", { name: "Add override" })).toBeFocused();
  await page.keyboard.press("Enter");
  const surface = editor.getByRole("textbox", { name: "surface", exact: true });
  await expect(surface).toBeFocused();
  await page.keyboard.type("#1b2a38");
  await expect.poll(() => inline(page, "--theme-surface")).toBe("#1b2a38");

  await role.selectOption("text-3");
  await editor.getByRole("button", { name: "Add override" }).click();
  const text3 = editor.getByRole("textbox", { name: "text-3", exact: true });
  await text3.fill("#1a222b");
  await expect(text3).toHaveAttribute("aria-invalid", "true");
  await expect(editor.getByRole("status")).toHaveText(/^Save is blocked: \d+ problems?\.$/);
  await expect(editor.getByRole("list", { name: "Problems" })).toContainText(/dark: text-3 reaches \d+(\.\d+)?:1 as text-3 on canvas, needs 4\.5:1/);
  await expect(editor.getByRole("button", { name: "Save" })).toBeDisabled();
  await expect(editor.getByRole("button", { name: "Export" })).toBeDisabled();

  await tabTo(page, editor.getByRole("button", { name: "Remove the text-3 override" }));
  await page.keyboard.press("Enter");
  await expect(editor.getByRole("status")).toHaveText("Passes the contrast and signal checks.");
  const save = editor.getByRole("button", { name: "Save" });
  await tabTo(page, save);
  await page.keyboard.press("Enter");
  await expect(editor).toBeHidden();
  const file = setOverride(setSeed(QUAY, "dark", "canvas", "#14202c"), "dark", "surface", "#1b2a38");
  expect(themes.saves).toEqual([{ id: "quay-night", file }]);
  expect(themes.picks).toEqual([{ version: 1, theme: "quay-night", versions: { "quay-night": themes.versions.get("quay-night") } }]);
  await expect(body(page)).toHaveCSS("background-color", rgb("#14202c"));
  await expect(page.getByRole("button", { name: "Menu", exact: true })).toBeFocused();
});

test("selects a hex field whole on the click that focuses it, and places the caret on a click once focused", async ({ page }) => {
  await openBoard(page, null);
  const editor = await editorFor(page, "linen", "Customize Linen…");
  const canvas = editor.getByRole("textbox", { name: "Canvas", exact: true });
  const value = await canvas.inputValue();
  const selection = () => canvas.evaluate((el: HTMLInputElement) => [el.selectionStart, el.selectionEnd]);
  await canvas.click();
  await expect(canvas).toBeFocused();
  expect(await selection()).toEqual([0, value.length]);
  await canvas.click();
  const [start, end] = (await selection()) as [number, number];
  expect(start).toBe(end);
  await page.keyboard.type("0");
  await expect(canvas).toHaveValue(`${value.slice(0, start)}0${value.slice(start)}`);
});

test("restores the page on Escape and on Cancel without saving", async ({ page }) => {
  const { themes } = await openBoard(page, null);
  let editor = await editorFor(page, "linen", "Customize Linen…");
  await editor.getByRole("textbox", { name: "Canvas", exact: true }).fill("#202833");
  await expect(body(page)).toHaveCSS("background-color", rgb("#202833"));
  const steps = new Steps();
  await steps.take(() => page.keyboard.press("Escape"));
  await expect(editor).toBeHidden();
  await expect(page.getByRole("button", { name: "Menu", exact: true })).toBeFocused();
  await expect(body(page)).toHaveCSS("background-color", dispatchCanvas());
  steps.atOrUnderT3("revertUnsavedEdit", 1);

  editor = await editorFor(page, "linen", "Customize Linen…");
  await editor.getByRole("textbox", { name: "Canvas", exact: true }).fill("#202833");
  await expect(body(page)).toHaveCSS("background-color", rgb("#202833"));
  await page.mouse.click(4, 4);
  await expect(editor).toBeVisible();
  await editor.getByRole("button", { name: "Cancel" }).click();
  await expect(editor).toBeHidden();
  await expect(body(page)).toHaveCSS("background-color", dispatchCanvas());
  expect(await page.evaluate(() => document.documentElement.getAttribute("style") ?? "")).not.toContain("--theme-");
  expect(themes.saves).toEqual([]);
  expect(themes.picks).toEqual([]);
});

test("edits the picked library theme in place and repaints it, and Undo saves the earlier file back", async ({ page }) => {
  const { themes } = await openBoard(page, { light: "quay-night", dark: "quay-night" });
  await expect(body(page)).toHaveCSS("background-color", rgb(QUAY.canvas));
  const editor = await editorFor(page, "quay", "Edit Quay Night…");
  await editor.getByRole("textbox", { name: "Canvas", exact: true }).fill("#0c1a28");
  await editor.getByRole("button", { name: "Save" }).click();
  await expect(editor).toBeHidden();
  expect(themes.saves).toEqual([{ id: "quay-night", file: { ...QUAY, canvas: "#0c1a28" } }]);
  await expect(page.locator("link#inspan-theme")).toHaveAttribute("href", /rev=quay-night\.quay-night\.1$/);
  await expect(body(page)).toHaveCSS("background-color", rgb("#0c1a28"));
  await page.getByRole("status").filter({ hasText: "Theme: Quay Night, saved to your themes." }).getByRole("button", { name: "Undo" }).click();
  await expect(page.getByText("Restored the previous theme.")).toBeVisible();
  expect(themes.saves.at(-1)).toEqual({ id: "quay-night", file: QUAY });
  expect(themes.guards.map((g) => g.ifMatch)).toEqual(['"v0"', '"w1"']);
  await expect(body(page)).toHaveCSS("background-color", rgb(QUAY.canvas));
});

test("shows the refusal to delete the picked theme, deletes one that is not picked, and Undo brings it back", async ({ page }) => {
  const { themes } = await openBoard(page, { light: "quay-night", dark: "quay-night" });
  let editor = await editorFor(page, "quay", "Edit Quay Night…");
  await editor.getByRole("button", { name: "Delete" }).click();
  await expect(editor.getByRole("list", { name: "Problems" })).toHaveText(`"quay-night" is the board's picked theme; pick another theme before deleting it`);
  await expect(editor.getByRole("status")).toHaveText("Could not delete Quay Night.");
  await expect(editor.getByRole("button", { name: "Save" })).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(editor).toBeHidden();
  expect(themes.library.has("quay-night")).toBe(true);

  themes.pick = null;
  editor = await editorFor(page, "quay", "Edit Quay Night…");
  await editor.getByRole("button", { name: "Delete" }).click();
  await expect(editor).toBeHidden();
  expect(themes.removes).toEqual(["quay-night", "quay-night"]);
  const toast = page.getByRole("status").filter({ hasText: "Deleted Quay Night." });
  await expect(toast).toBeVisible();
  await page.keyboard.press("Shift+T");
  const picker = page.getByRole("dialog", { name: "Themes" });
  await expect(picker.getByRole("option", { name: "Linen" })).toBeVisible();
  await expect(picker.getByRole("option", { name: QUAY.name })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await toast.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByText("Restored the previous theme.")).toBeVisible();
  expect(themes.saves).toEqual([{ id: "quay-night", file: QUAY }]);
  expect(themes.guards.map((g) => [g.method, g.ifMatch, g.ifNoneMatch])).toEqual([
    ["DELETE", '"v0"', null],
    ["DELETE", '"v0"', null],
    ["PUT", null, "*"],
  ]);
  await page.keyboard.press("Shift+T");
  await expect(page.getByRole("dialog", { name: "Themes" }).getByRole("option", { name: QUAY.name })).toBeVisible();
});

test("exports the draft as its JSON file from the page", async ({ page }) => {
  const { csp } = await openBoard(page, null);
  const requests: string[] = [];
  page.on("request", (r) => requests.push(r.url()));
  const editor = await editorFor(page, "linen", "Customize Linen…");
  await editor.getByRole("textbox", { name: "Name", exact: true }).fill("Linen Harbor");
  const downloading = page.waitForEvent("download");
  await editor.getByRole("button", { name: "Export" }).click();
  const download = await downloading;
  expect(download.suggestedFilename()).toBe("linen-harbor.json");
  const text = await readFile((await download.path())!, "utf8");
  expect(JSON.parse(text)).toEqual({ ...builtinTheme("linen")!.file, name: "Linen Harbor", source: { kind: "custom" } });
  expect(requests.filter((u) => !u.startsWith("blob:") && new URL(u).origin !== new URL(page.url()).origin)).toEqual([]);
  expect(await csp()).toEqual([]);
});

test("keeps a theme with a long unbroken name inside the screen", async ({ page }) => {
  const { themes } = await openBoard(page, null);
  const name = "W".repeat(48);
  themes.library.set("wide", { ...QUAY, name });
  const editor = await editorFor(page, "WWW", `Edit ${name}…`);
  await fits(page, editor);
  const box = (await editor.getByRole("heading").boundingBox())!;
  expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize()!.width);
});

test("keeps an unsaved draft when Escape closes the top bar menu", async ({ page }) => {
  const { themes } = await openBoard(page, null);
  const editor = await editorFor(page, "linen", "Customize Linen…");
  const name = editor.getByRole("textbox", { name: "Name", exact: true });
  await name.fill("Linen draft");
  const menuButton = page.getByRole("button", { name: "Menu", exact: true });
  await menuButton.focus();
  await page.keyboard.press("Enter");
  const menu = page.getByRole("menu", { name: "Menu" });
  await expect(menu).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
  await expect(menuButton).toBeFocused();
  await expect(editor).toBeVisible();
  await expect(name).toHaveValue("Linen draft");
  expect(themes.saves).toEqual([]);
});
