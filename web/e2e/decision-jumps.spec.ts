import { expect, test } from "@playwright/test";
import { boardState, gateCards, holdStream, liveStream, pane, serveBoard, watchCsp } from "./board";
import { contrastMisses, overflow, setPrefs } from "./parity";

test("Up next opens the exact decision without answering it", async ({ page, isMobile }) => {
  const cards = gateCards(9);
  cards[6]!.text = "Merge https://github.com/acme/storefront/pull/83 at d4db97c?";
  const state = boardState(cards);
  const violations = await watchCsp(page);
  await serveBoard(page, state);
  await holdStream(page, state);
  const writes: string[] = [];
  page.on("request", (req) => {
    if (req.method() === "POST") writes.push(req.url());
  });
  await page.goto("./");
  const needs = pane(page, "needs");
  const jump = needs.getByRole("button", { name: /Go to Merge PR acme\/storefront#83/ });
  const tile = needs.locator('article[data-card="c6"]');
  await expect(tile).toHaveCount(0);
  await expect(jump).toBeInViewport({ ratio: 1 });
  if (isMobile) await jump.tap();
  else await jump.press("Enter");
  await expect(tile).toBeFocused();
  await expect(tile.locator(".nc-target")).toHaveText("Merge PR acme/storefront#83?");
  await expect(tile.getByRole("button", { name: "merge, reply to c6 widgets#16" })).toBeInViewport({ ratio: 1 });
  await expect(needs.locator(".nc-undo")).toHaveCount(0);
  expect(writes).toEqual([]);
  if (isMobile) {
    await expect(needs.locator("article.nc")).toHaveCount(1);
    await needs.getByRole("button", { name: "Show all 9" }).tap();
    await expect(needs.locator("article.nc")).toHaveCount(9);
  }
  await needs.getByRole("button", { name: "Show fewer" }).click();
  await expect(needs.getByRole("button", { name: "Show all 9" })).toBeFocused();
  await expect(jump).toBeVisible();
  expect(await violations()).toEqual([]);
});

test("a phone or tablet can reach a listed card without expanding the queue", async ({ page, isMobile }) => {
  if (!isMobile) await page.setViewportSize({ width: 768, height: 1024 });
  const state = boardState(gateCards(7));
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.goto("./");
  const needs = pane(page, "needs");
  const jumps = needs.locator("button[data-jump-card]");
  await expect(jumps).toHaveCount(isMobile ? 6 : 5);
  for (const jump of await jumps.all()) await expect(jump).toBeInViewport({ ratio: 1 });
  if (isMobile) await jumps.first().tap();
  else await jumps.first().press("Enter");
  await expect(needs.locator(`article[data-card="${isMobile ? "c1" : "c2"}"]`)).toBeFocused();
  await expect(needs.locator("article.nc")).toHaveCount(isMobile ? 1 : 4);
  if (isMobile) {
    await expect(needs.locator('[data-jump-card="c1"]')).toHaveCount(0);
    await needs.locator('[data-jump-card="c0"]').tap();
    await expect(needs.locator('article[data-card="c0"]')).toBeFocused();
  }
  await expect(needs.getByRole("button", { name: "Show all 7" })).toHaveAttribute("aria-expanded", "false");
});

for (const key of ["r", "f"]) {
  test(`${key} follows the focused jump to the exact hidden decision`, async ({ page, isMobile }) => {
    test.skip(isMobile && key === "f", "Focus mode uses the desktop workbench");
    const state = boardState(gateCards(9));
    await serveBoard(page, state);
    await holdStream(page, state);
    await page.goto("./");
    const needs = pane(page, "needs");
    await needs.locator('article[data-card="c0"]').focus();
    const jump = needs.getByRole("button", { name: /Go to Merge PR acme\/widgets#86/ });
    await jump.press(key);
    if (key === "r") {
      await expect(needs.getByRole("textbox", { name: "Reply to c6 widgets#16" })).toBeFocused();
    } else {
      await expect(page.locator(".insp[data-docked]").getByRole("heading", { level: 2 })).toHaveText(/PR #86 /);
    }
  });
}

test("resizing preserves the focused decision or lands on Show all when it leaves the preview", async ({ page, isMobile }) => {
  test.skip(isMobile, "resizes the desktop workbench");
  const state = boardState(gateCards(9));
  await serveBoard(page, state);
  await holdStream(page, state);
  await page.setViewportSize({ width: 768, height: 1024 });
  await page.goto("./");
  const needs = pane(page, "needs");
  await needs.getByRole("button", { name: /Go to Merge PR acme\/widgets#82/ }).focus();
  await page.setViewportSize({ width: 1280, height: 800 });
  await expect(needs.locator('article[data-card="c2"]')).toBeFocused();
  await page.setViewportSize({ width: 768, height: 1024 });
  await needs.getByRole("button", { name: /Go to Merge PR acme\/widgets#87/ }).focus();
  await page.setViewportSize({ width: 1280, height: 800 });
  await expect(needs.getByRole("button", { name: "Show all 9" })).toBeFocused();
  const kept = needs.getByRole("button", { name: /Go to Merge PR acme\/widgets#85/ });
  await kept.focus();
  await page.setViewportSize({ width: 1920, height: 1080 });
  await expect(needs.locator("button[data-jump-card]").first()).toHaveAttribute("data-jump-card", "c4");
  await expect(kept).toBeFocused();
  await needs.getByRole("button", { name: /Go to Merge PR acme\/widgets#87/ }).focus();
  await page.setViewportSize({ width: 1280, height: 800 });
  await expect(needs.getByRole("button", { name: "Show all 9" })).toBeFocused();
  await needs.getByRole("button", { name: /Go to Merge PR acme\/widgets#83/ }).focus();
  await page.setViewportSize({ width: 1920, height: 1080 });
  await expect(needs.locator('article[data-card="c3"]')).toBeFocused();
  await kept.focus();
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(needs.locator("button[data-jump-card]").first()).toHaveAttribute("data-jump-card", "c1");
  await expect(kept).toBeFocused();
});

test("a replacement under a focused jump never opens as the original decision", async ({ page }) => {
  const cards = gateCards(7);
  cards[5]!.text = "Merge https://github.com/acme/shipping-labels-and-carrier-integrations-for-international-orders/pull/85?";
  const state = boardState(cards);
  const emit = await liveStream(page, state);
  await serveBoard(page, state);
  await page.goto("./");
  const needs = pane(page, "needs");
  const jump = needs.getByRole("button", { name: /Go to Merge PR acme\/shipping-labels/ });
  await jump.focus();
  const before = await jump.boundingBox();
  const changed = { ...cards[5]!, text: "Merge PR #185?", token: "replacement" };
  await emit({ ...state, rev: 2, cards: cards.map((c) => c.id === changed.id ? changed : c) });
  await expect(jump).toHaveCount(0);
  const notice = needs.getByRole("button", { name: "c5 changed" });
  await expect(notice).toBeFocused();
  await expect(notice).toBeDisabled();
  expect(await notice.boundingBox()).toEqual(before);
  await page.keyboard.press("r");
  await expect(notice).toBeFocused();
  await expect(needs.getByRole("textbox", { name: /Reply to/ })).toHaveCount(0);
  await page.keyboard.press("f");
  await expect(page.locator(".app")).not.toHaveAttribute("data-focus", "");
  await page.keyboard.press("Enter");
  await expect(needs.locator('article[data-card="c5"]')).toHaveCount(0);
  await expect(needs.locator(".nc-undo")).toHaveCount(0);
});

test("Up next adapts to available room and flags ambiguous targets", async ({ page, isMobile }) => {
  const cards = gateCards(10);
  cards[5]!.text = "Merge https://github.com/acme/a/pull/15 or https://github.com/acme/b/pull/15?";
  const state = boardState(cards);
  await serveBoard(page, state);
  await holdStream(page, state);
  await setPrefs(page, "light", "dispatch");
  await page.goto("./");
  const next = page.getByRole("group", { name: "Up next" });
  for (const width of isMobile ? [320, 390, 720] : [1920, 1280, 1024, 768]) {
    await page.setViewportSize({ width, height: 900 });
    await expect(next.getByRole("button", { name: /Check target/ })).toHaveText(/widgets#15/);
    await expect.poll(() => page.locator(".nc-list").evaluate((list) => {
      const tiles = [...list.querySelectorAll<HTMLElement>(".nc-item")];
      const lead = tiles.filter((el) => el.offsetTop === tiles[0]?.offsetTop);
      return list.querySelector<HTMLElement>("[data-jump-card]")?.dataset.jumpCard === `c${lead.length}`;
    })).toBe(true);
    expect(await overflow(page)).toEqual([]);
    expect(await contrastMisses(page, ".nc-next")).toEqual([]);
    if (isMobile) {
      for (const button of await next.getByRole("button").all()) expect((await button.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    }
  }
});
