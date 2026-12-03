import { expect, test, type Page, type Request } from "@playwright/test";
import { boardState, gateCards, holdStream, serveBoard, watchCsp } from "./board";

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

async function serveCards(page: Page, cards: unknown[]): Promise<Request[]> {
  const posts: Request[] = [];
  const state = boardState(cards);
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.route(/\/api\/cards\/[^/]+\/(answer|dismiss)$/, async (route) => {
    posts.push(route.request());
    await route.fulfill({ status: 200, json: { ok: true } });
  });
  await page.goto("./");
  return posts;
}

const card = (page: Page, id: string) => page.locator(`article[data-card="${id}"]`);

test("holds a reply for five seconds, undoes it, then sends it", async ({ page }) => {
  const posts = await serveCards(page, gateCards(2));
  const c0 = card(page, "c0");
  await expect(page.getByText("Live", { exact: true })).toBeVisible();
  await expect(c0.getByText("Merge PR #80 at d4db97c? Checks are green.")).toBeVisible();

  await c0.getByRole("button", { name: "merge, reply to c0 widgets#10" }).click();
  const undo = c0.getByRole("button", { name: "Undo reply “merge” to c0" });
  await expect(undo).toBeFocused();
  await expect(c0.getByText("Sending “merge” to widgets#10")).toBeVisible();
  await expect(c0.locator(".nc-undo-secs")).toHaveText(/^[1-5]s$/);
  await undo.click();
  await expect(c0.getByRole("button", { name: "merge, reply to c0 widgets#10" })).toBeFocused();
  await page.waitForTimeout(5500);
  expect(posts).toEqual([]);

  await c0.getByRole("button", { name: "merge, reply to c0 widgets#10" }).click();
  await expect(c0.getByText("Sent “merge” to widgets#10. Waiting for the ticket.")).toBeVisible({ timeout: 8000 });
  expect(posts).toHaveLength(1);
  expect(posts[0]?.url()).toMatch(/\/api\/cards\/c0\/answer$/);
  expect(posts[0]?.postDataJSON()).toEqual({ text: "merge", at: "2026-12-01T10:00:00Z", token: "tok-0" });
  await expect(card(page, "c1").getByRole("button", { name: "merge, reply to c1 widgets#11" })).toBeVisible();
});

test("opens the full message for a card", async ({ page }) => {
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  await page.route(/\/api\/cards\/c0\/context$/, (route) => route.fulfill({ status: 200, json: { thread: "worker-0", message: "Last thing the thread said." } }));
  await serveCards(page, gateCards(1));
  await card(page, "c0").getByRole("button", { name: "Full ask and context for c0 widgets#10" }).click();
  const dialog = page.getByRole("dialog", { name: "widgets#10" });
  await expect(dialog.getByText("The whole ask, word for word.")).toBeVisible();
  await expect(dialog.getByText("Last thing the thread said.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(card(page, "c0").getByRole("button", { name: "Full ask and context for c0 widgets#10" })).toBeFocused();
});

async function slot(page: Page, width: number) {
  await page.locator('[data-pane="needs"]').evaluate((el, w) => {
    (el as HTMLElement).style.width = `${w}px`;
  }, width);
}

test.describe("container reflow", () => {
  test.skip(({ isMobile }) => isMobile, "resizes a desktop viewport");

  test("lays a card out for wide, narrow and phone slots in dark and light", async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await serveCards(page, gateCards(2, 1));
    const c0 = card(page, "c0");
    const dismiss = c0.getByRole("button", { name: "Dismiss c0 widgets#10" });
    const text = dismiss.locator(".nc-btn-text");
    await expect(text).toBeVisible();
    const q = await c0.locator(".nc-q").boundingBox();
    const act = await c0.locator(".nc-act").boundingBox();
    expect(q && act && act.x > q.x + q.width - 1).toBe(true);
    expect(q && act && act.y < q.y + q.height).toBe(true);

    const dark = await c0.evaluate((el) => getComputedStyle(el).backgroundColor);
    await page.getByRole("button", { name: "Theme: dark" }).click();
    await expect.poll(() => c0.evaluate((el) => getComputedStyle(el).backgroundColor)).not.toBe(dark);

    await page.setViewportSize({ width: 420, height: 844 });
    await expect(dismiss).toBeVisible();
    await expect.poll(() => text.evaluate((el) => el.getBoundingClientRect().width)).toBeLessThanOrEqual(1);
    const narrowQ = await c0.locator(".nc-q").boundingBox();
    const narrowAct = await c0.locator(".nc-act").boundingBox();
    expect(narrowQ && narrowAct && narrowAct.y >= narrowQ.y + narrowQ.height).toBe(true);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  });

  test("reflows within narrow dock slots at a desktop viewport", async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const cards = gateCards(1);
    cards[0] = {
      ...cards[0]!,
      text: "Pick the deploy region, here: https://github.com/acme/widgets/pull/80",
      options: ["Deploy to us-east and keep the canary running in the East", "Deploy to us-east and keep the canary running in the West"],
    };
    await serveCards(page, cards);
    const c0 = card(page, "c0");
    const review = c0.getByRole("link", { name: "Review PR #80 for c0 widgets#10" });
    const label = c0.getByRole("button", { name: "Dismiss c0 widgets#10" }).locator(".nc-btn-text");
    await expect(label).toBeVisible();

    await c0.getByRole("button", { name: "Reply in your own words to c0 widgets#10" }).click();
    await c0.getByRole("textbox").fill("Hold the deploy until the canary has run in both regions for a full day. ".repeat(5));
    await c0.getByRole("button", { name: "Send reply to c0 widgets#10" }).click();
    await expect(c0.getByRole("button", { name: /^Undo reply/ })).toBeVisible();
    const ask = await c0.locator(".nc-q").boundingBox();
    expect(ask && ask.width > 300).toBe(true);
    await c0.getByRole("button", { name: /^Undo reply/ }).click();

    for (const width of [440, 260]) {
      await slot(page, width);
      await expect.poll(() => label.evaluate((el) => el.getBoundingClientRect().width)).toBeLessThanOrEqual(1);
      await expect(review).toBeVisible();
      await expect(c0.locator(".nc-kw")).toBeVisible();
      for (const name of ["East", "West"]) {
        const option = c0.getByRole("button", { name: new RegExp(`running in the ${name}, reply to c0`) });
        const fits = await option.evaluate((el) => el.scrollWidth <= el.clientWidth + 1 && el.scrollHeight <= el.clientHeight + 1);
        expect(fits).toBe(true);
      }
      const pane = await page.locator('[data-pane="needs"]').boundingBox();
      const box = await c0.boundingBox();
      expect(pane && box && box.x + box.width <= pane.x + pane.width + 1).toBe(true);
    }
  });
});
