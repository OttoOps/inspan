import { expect, test, type Locator, type Page } from "@playwright/test";
import { boardState, fromMenu, gateCards, holdStream, serveBoard, watchCsp } from "./board";
import { flowOf } from "./flow";

test.use({ isMobile: false, launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"], args: ["--disable-features=OverlayScrollbar"] } });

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

async function narrowestNeeds(page: Page): Promise<Locator> {
  await page.setViewportSize({ width: 800, height: 900 });
  const state = { ...boardState(gateCards(4).map((c, i) => ({ ...c, link: `https://app.t3.codes/threads/p/t${i}` }))), flow: true };
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: flowOf([0, 0, 0, 0], 1) }));
  await page.goto("./");
  await fromMenu(page, "Edit layout");
  await page.getByLabel("Presets").selectOption({ label: "Classic 3-Column" });
  await page.getByRole("toolbar", { name: "Edit layout" }).getByRole("button", { name: "Done" }).click();
  const needs = page.locator('[data-pane="needs"]');
  await expect(needs.locator('article[data-card="c1"] .nc-bn')).toBeVisible();
  return needs;
}

function iconRows(needs: Locator): Promise<string[]> {
  return needs.locator("article[data-card]").evaluateAll((cards) =>
    cards.flatMap((card) => {
      const boxes = [...card.querySelectorAll(".nc-quick :is(.nc-full, .nc-thr, .nc-rep, .nc-dis)")].map((el) => el.getBoundingClientRect());
      const id = (card as HTMLElement).dataset.card;
      if (boxes.length !== 4) return [`${id}: ${boxes.length} icons`];
      const small = boxes.filter((b) => b.width < 44 || b.height < 44).map((b) => `${Math.round(b.width)}x${Math.round(b.height)}`);
      const lines = new Set(boxes.map((b) => Math.round(b.top))).size;
      return [...(small.length ? [`${id}: ${small.join(", ")}`] : []), ...(lines > 1 ? [`${id}: ${lines} lines`] : [])];
    }),
  );
}

test("keeps four quick icons 44px targets on one line when the pointer turns coarse mid-session", async ({ page, context, hasTouch }) => {
  test.skip(hasTouch, "starts with a fine pointer");
  const needs = await narrowestNeeds(page);
  expect(await page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(false);
  expect(await needs.locator(".pane-body").evaluate((el: HTMLElement) => el.offsetWidth - el.clientWidth), "the scrollbar takes room from the pane").toBeGreaterThanOrEqual(15);
  const cdp = await context.newCDPSession(page);
  await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
  await expect.poll(() => page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(true);
  await expect(needs.locator("article[data-card]")).toHaveCount(4);
  for (const labels of [false, true]) {
    if (labels) await fromMenu(page, "Show text labels");
    await expect.poll(() => iconRows(needs), `labels ${labels}`).toEqual([]);
  }
});

test("keeps four quick icons 44px targets on one line beside a classic scrollbar in the narrowest Needs you", async ({ page, hasTouch }) => {
  test.skip(!hasTouch, "a coarse pointer beside a scrollbar that takes room");
  const needs = await narrowestNeeds(page);
  const scroller = needs.locator(".pane-body");
  const badge = needs.locator('article[data-card="c1"] .nc-bn');
  expect(await page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(true);
  expect(await scroller.evaluate((el: HTMLElement) => el.offsetWidth - el.clientWidth), "the scrollbar takes room from the pane").toBeGreaterThanOrEqual(15);
  for (const labels of [false, true]) {
    if (labels) await fromMenu(page, "Show text labels");
    await expect(needs.locator("article[data-card]")).toHaveCount(4);
    expect(await iconRows(needs), `labels ${labels}`).toEqual([]);
    await badge.scrollIntoViewIfNeeded();
    const [b, tile] = await Promise.all([badge.boundingBox(), needs.locator('article[data-card="c1"]').boundingBox()]);
    expect(b!.x + b!.width, `labels ${labels}: the badge stays inside its tile`).toBeLessThanOrEqual(tile!.x + tile!.width);
    const edge = await page.evaluate(([x, y]) => !!document.elementFromPoint(x!, y!)?.closest(".nc-bn"), [b!.x + b!.width - 2, b!.y + b!.height / 2]);
    expect(edge, `labels ${labels}: the badge's right edge is its own`).toBe(true);
    expect(await scroller.evaluate((el) => el.scrollWidth - el.clientWidth), `labels ${labels}`).toBeLessThanOrEqual(0);
  }
});
