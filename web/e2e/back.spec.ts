import { expect, test, type Page } from "@playwright/test";
import { boardState, gateCards, pane, serveBoard, watchCsp } from "./board";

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

async function open(page: Page) {
  await serveBoard(page, boardState(gateCards(1)));
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: { instanceLabels: {}, projects: [], trackers: {}, repoOverrides: [] } }));
  await page.goto("about:blank");
  await page.goto("./");
  await expect(pane(page, "needs").locator("article.nc")).toHaveCount(1);
}

const composer = (page: Page) => page.getByRole("dialog", { name: /Launch tickets|Ask your agent/ });
const depth = (page: Page) => page.evaluate(() => window.history.length);

test("Back closes the Launch drawer and stays on the board", async ({ page }) => {
  await open(page);
  const before = await depth(page);
  await page.keyboard.press("l");
  await expect(composer(page)).toBeVisible();
  await expect.poll(() => depth(page)).toBe(before + 1);
  await page.goBack();
  await expect(composer(page)).toHaveCount(0);
  await expect(page).toHaveURL(/:\d+\/(#.*)?$/);
  await expect(pane(page, "needs").locator("article.nc")).toHaveCount(1);
});

test("Back closes the inspector and stays on the board", async ({ page }) => {
  await open(page);
  const card = pane(page, "needs").locator("article.nc").first();
  await card.focus();
  await page.keyboard.press(" ");
  const d = page.getByRole("dialog");
  await expect(d.getByRole("heading", { level: 2 })).toBeFocused();
  await page.goBack();
  await expect(d).toHaveCount(0);
  await expect(page).toHaveURL(/:\d+\/(#.*)?$/);
  await expect(card).toBeFocused();
});

test("closing a drawer with Escape drops its history entry", async ({ page }) => {
  await open(page);
  const before = await depth(page);
  await page.keyboard.press("l");
  await expect(composer(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(composer(page)).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => (window.history.state as Record<string, unknown> | null)?.inspanDrawer ?? false)).toBe(false);
  await page.keyboard.press("a");
  await expect(composer(page)).toBeVisible();
  await expect.poll(() => depth(page)).toBe(before + 1);
  await page.goBack();
  await expect(composer(page)).toHaveCount(0);
  await expect(page).toHaveURL(/:\d+\/(#.*)?$/);
});

test("Back closes a drawer opened after a reload that left a drawer entry", async ({ page }) => {
  await open(page);
  await page.keyboard.press("l");
  await expect(composer(page)).toBeVisible();
  await page.reload();
  await expect(pane(page, "needs").locator("article.nc")).toHaveCount(1);
  await expect(composer(page)).toHaveCount(0);
  await page.keyboard.press("a");
  await expect(composer(page)).toBeVisible();
  await page.goBack();
  await expect(composer(page)).toHaveCount(0);
  await expect(page).toHaveURL(/:\d+\/(#.*)?$/);
});

test("a view switched while a drawer is open keeps its hash once the drawer closes", async ({ page }) => {
  await open(page);
  await expect(page).toHaveURL(/:\d+\/$/);
  const card = pane(page, "needs").locator("article.nc").first();
  await card.focus();
  await page.keyboard.press(" ");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("g");
  await page.keyboard.press("n");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("tab", { name: /New issues/ })).toHaveAttribute("aria-selected", "true");
  await expect(page).toHaveURL(/#issues$/);
});

test("skipping a stale drawer entry with Forward keeps the view switched since", async ({ page }) => {
  await open(page);
  await page.evaluate(() => window.history.replaceState(window.history.state, "", "#dispatch"));
  const marked = () => page.evaluate(() => (window.history.state as Record<string, unknown> | null)?.inspanDrawer ?? false);
  await page.keyboard.press("a");
  await expect(composer(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(composer(page)).toHaveCount(0);
  await expect.poll(marked).toBe(false);
  await page.keyboard.press("g");
  await page.keyboard.press("n");
  await expect(page).toHaveURL(/#issues$/);
  await page.goForward();
  await expect.poll(marked).toBe(false);
  await page.waitForTimeout(300);
  await expect(page).toHaveURL(/#issues$/);
  await expect(page.getByRole("tab", { name: /New issues/ })).toHaveAttribute("aria-selected", "true");
});
