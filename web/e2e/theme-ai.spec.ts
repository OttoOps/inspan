import { expect, test, type Page } from "@playwright/test";
import { builtinTheme } from "../src/theme/builtins";
import type { ThemeFile } from "../src/theme/schema";
import { boardState, serveBoard, watchCsp } from "./board";
import { setPrefs } from "./parity";
import { FakeThemes, resolved, rgb, Steps, type DescribeAsk } from "./themes";

const WARM_CANVAS = "#1c1714";

function warmer(ask: DescribeAsk): ThemeFile {
  const base = ask.theme as ThemeFile;
  return { ...base, name: `${base.name.replace(/ copy$/, "")} Warm`, canvas: WARM_CANVAS, source: { kind: "ai" } };
}

async function openBoard(page: Page) {
  const csp = await watchCsp(page);
  await setPrefs(page, "dark", "dispatch");
  await serveBoard(page, boardState());
  const themes = new FakeThemes(null);
  await themes.serve(page);
  await page.goto("./");
  await expect(page.locator(".top")).toBeVisible();
  await page.locator("body").evaluate((b) => b.focus());
  return { themes, csp };
}

const body = (page: Page) => page.locator("body");
const dispatchCanvas = () => rgb(builtinTheme("dispatch")!.theme.dark.canvas);

const describeInput = (page: Page) => page.getByRole("dialog", { name: "Themes" }).getByRole("textbox", { name: "Describe a change" });

async function describe(page: Page, text: string) {
  const input = describeInput(page);
  await input.fill(text);
  await input.press("Enter");
}

async function typeRequest(page: Page, text: string) {
  await expect(describeInput(page)).toBeFocused();
  await page.keyboard.type(text);
  await page.keyboard.press("Enter");
}

test("customizes with AI from Shift+D in three steps, or two with Describe a change open and focused", async ({ page }) => {
  const { themes, csp } = await openBoard(page);
  themes.agent = warmer;
  const steps = new Steps();
  await steps.take(() => page.keyboard.press("Shift+D"));
  const dialog = page.getByRole("dialog", { name: "Themes" });
  await expect(dialog).toBeVisible();
  await steps.take(() => typeRequest(page, "warmer"));
  const box = dialog.getByRole("region", { name: "Describe a change" });
  await expect(box.getByRole("status")).toContainText("“warmer”");
  expect(themes.asks).toHaveLength(1);
  expect(themes.asks[0]).toMatchObject({ request: "warmer", basedOn: null });

  await expect(box.getByText("Dispatch Warm", { exact: true })).toBeVisible({ timeout: 10_000 });
  await expect(box.getByRole("link", { name: "the agent working on this request" })).toHaveAttribute("href", "https://app.t3.codes/threads/p/th-ask-1");
  await expect(body(page)).toHaveCSS("background-color", rgb(WARM_CANVAS));
  const id = [...themes.proposals.keys()][0]!;
  await steps.take(() => box.getByRole("button", { name: "Apply" }).click());
  await expect(dialog).toBeHidden();
  expect(themes.picks).toEqual([{ version: 1, theme: id, versions: { [id]: themes.versions.get(id) } }]);
  expect(themes.proposals.size).toBe(0);
  await expect(page.locator("link#inspan-theme")).toHaveAttribute("data-dark", id);
  await expect(body(page)).toHaveCSS("background-color", rgb(resolved(id, themes.library.get(id)).dark.canvas));
  steps.measure("customizeWithAiFromScratch", 3);
  const toast = page.getByRole("status").filter({ hasText: "Theme: Dispatch Warm." });
  await expect(toast).toBeVisible();
  const tabs = page.locator(".phone-bar");
  if (await tabs.count()) {
    const clear = async () => (await tabs.boundingBox())!.y - (await toast.boundingBox())!.y - (await toast.boundingBox())!.height;
    expect(await clear()).toBeGreaterThanOrEqual(0);
    const row = (await tabs.boundingBox())!.height;
    await tabs.evaluate((el, h) => (el.style.minHeight = `${h * 2}px`), row);
    expect((await tabs.boundingBox())!.height).toBeGreaterThan(row * 1.5);
    await expect.poll(clear).toBeGreaterThanOrEqual(0);
    await tabs.evaluate((el) => (el.style.minHeight = ""));
  }
  await toast.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByText("Restored the previous theme.")).toBeVisible();
  await expect(body(page)).toHaveCSS("background-color", dispatchCanvas());

  await page.keyboard.press("Shift+D");
  await expect(dialog).toBeVisible();
  const open = new Steps();
  await open.take(() => typeRequest(page, "warmer again"));
  await expect(box.getByText("Dispatch Warm", { exact: true })).toBeVisible({ timeout: 10_000 });
  const second = [...themes.proposals.keys()][0]!;
  await open.take(() => box.getByRole("button", { name: "Apply" }).click());
  await expect(dialog).toBeHidden();
  await expect(page.locator("link#inspan-theme")).toHaveAttribute("data-dark", second);
  await expect(body(page)).toHaveCSS("background-color", rgb(resolved(second, themes.library.get(second)).dark.canvas));
  open.measure("customizeWithAiInPlace", 2);
  expect(themes.picks).toHaveLength(3);
  expect(await csp()).toEqual([]);
});

test("a draft that arrives with no request open shows only a quiet notice", async ({ page }) => {
  const { themes } = await openBoard(page);
  const file: ThemeFile = { version: 1, name: "Harbor Warm", appearance: "dark", canvas: WARM_CANVAS, accent: "#4ea1e8", source: { kind: "ai" } };
  themes.propose(file, { thread: "mcp:someone", basedOn: "harbor", at: "2026-12-10T09:00:00Z" });
  await page.keyboard.press("Shift+T");
  const dialog = page.getByRole("dialog", { name: "Themes" });
  const box = dialog.getByRole("region", { name: "Describe a change" });
  const notice = box.getByText("An agent proposed a draft theme, Harbor Warm. Pick a draft in Your themes to apply it.");
  await expect(notice).toBeVisible();
  await expect(box.getByRole("button", { name: "Apply" })).toHaveCount(0);
  await expect(box.getByRole("alert")).toHaveCount(0);
  const option = dialog.getByRole("option", { name: /Harbor Warm/ });
  await expect(option).toContainText("Draft");
  await expect(option).not.toHaveAttribute("aria-selected", "true");
  const quiet = await option.locator(".tp-detail").evaluate((el) => getComputedStyle(el).color);
  await expect(notice).toHaveCSS("color", quiet);
  await expect(body(page)).toHaveCSS("background-color", dispatchCanvas());
  await expect(page.locator("article.nc").filter({ hasText: "Harbor Warm" })).toHaveCount(0);
  expect(themes.picks).toEqual([]);
});

test("discards a draft, and keeps one another browser applied in the meantime", async ({ page }) => {
  const { themes } = await openBoard(page);
  themes.agent = warmer;
  await page.keyboard.press("Shift+T");
  const dialog = page.getByRole("dialog", { name: "Themes" });
  const box = dialog.getByRole("region", { name: "Describe a change" });
  await describe(page, "warmer");
  await expect(box.getByText("Dispatch Warm", { exact: true })).toBeVisible({ timeout: 10_000 });
  const first = [...themes.proposals.keys()][0]!;
  await box.getByRole("button", { name: "Discard" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Discarded the draft Dispatch Warm." })).toBeVisible();
  expect(themes.removes).toEqual([first]);
  expect(themes.library.has(first)).toBe(false);

  await page.keyboard.press("Shift+T");
  await describe(page, "warmer again");
  await expect(box.getByText("Dispatch Warm", { exact: true })).toBeVisible({ timeout: 10_000 });
  const second = [...themes.proposals.keys()][0]!;
  themes.proposals.delete(second);
  await box.getByRole("button", { name: "Discard" }).click();
  await expect(box.getByRole("alert")).toContainText("is no longer a draft");
  expect(themes.removes).toEqual([first]);
  expect(themes.library.has(second)).toBe(true);
});
