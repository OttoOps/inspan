import { expect, test, type Page, type Request } from "@playwright/test";
import { boardState, gateCards, holdStream, serveBoard, watchCsp } from "./board";
import { longPress } from "./touch";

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

test("keeps the title still through Undo and tabs answers, more, then Full message", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop viewport");
  await page.setViewportSize({ width: 2000, height: 1250 });
  const cards = gateCards(1);
  cards[0] = {
    ...cards[0]!,
    text: `Reply "merge" to merge PR #80 once ${"the canary has run in every region and the dashboards stay green ".repeat(12)}here: https://github.com/acme/widgets/pull/80`,
  };
  await serveCards(page, cards);
  const c0 = card(page, "c0");
  const answer = c0.getByRole("button", { name: "merge, reply to c0 widgets#10" });
  const full = c0.getByRole("button", { name: "Open full message" });
  await expect(full).toBeVisible();
  await answer.focus();
  await page.keyboard.press("Tab");
  await expect(c0.getByRole("button", { name: "hold, reply to c0 widgets#10" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(c0.getByRole("button", { name: "More for c0 widgets#10" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(full).toBeFocused();

  const before = await c0.locator(".nc-title").boundingBox();
  await answer.click();
  await expect(c0.getByRole("button", { name: /^Undo reply/ })).toBeVisible();
  const during = await c0.locator(".nc-title").boundingBox();
  expect(during?.y).toBe(before?.y);
  await c0.getByRole("button", { name: /^Undo reply/ }).click();

  await slot(page, 260);
  const narrow = await c0.locator(".nc-title").boundingBox();
  await answer.click();
  await expect(c0.getByRole("button", { name: /^Undo reply/ })).toBeVisible();
  expect((await c0.locator(".nc-title").boundingBox())?.y).toBe(narrow?.y);
  const status = c0.locator(".nc-what");
  await status.click();
  await expect(status).toHaveAttribute("aria-expanded", "true");
  await expect(status).toHaveCSS("white-space", "normal");
});

test("a touch long press opens a card's menu", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await serveCards(page, gateCards(1));
  await longPress(page, card(page, "c0").locator(".nc-title"));
  await expect(page.getByRole("menu", { name: /^Actions for card/ })).toBeVisible();
});

test("opens the full message for a card", async ({ page }) => {
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  await page.route(/\/api\/cards\/c0\/context$/, (route) => route.fulfill({ status: 200, json: { thread: "worker-0", message: "Last thing the thread said." } }));
  await serveCards(page, gateCards(1));
  const more = card(page, "c0").getByRole("button", { name: "More for c0 widgets#10" });
  await more.click();
  await page.getByRole("menuitem", { name: "Full message for c0 widgets#10" }).click();
  const dialog = page.getByRole("dialog", { name: "widgets#10" });
  await expect(dialog.getByText("The whole ask, word for word.")).toBeVisible();
  await expect(dialog.getByText("Last thing the thread said.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(more).toBeFocused();
});

test("shows the tile's whole title in the full message and keeps the message readable on a short screen", async ({ page }) => {
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  const title = "Ship the docs fix once the canary has run in every region and the dashboards stay green ".repeat(3).trim();
  const cards = gateCards(1);
  cards[0] = { ...cards[0]!, label: `widgets#10: ${title}` };
  await serveCards(page, cards);
  await page.setViewportSize({ width: 390, height: 320 });
  await card(page, "c0").getByRole("button", { name: "Open full message" }).click();
  const dialog = page.getByRole("dialog", { name: `widgets#10 ${title}` });
  await expect(dialog.getByRole("heading", { level: 2 })).toHaveText(title);
  const body = dialog.locator(".nc-dlg-body");
  expect((await body.evaluate((el) => el.clientHeight))).toBeGreaterThan(100);
  await expect(dialog.getByText("The whole ask, word for word.")).toBeAttached();
});

test("opens the full message from the card's own button on a short card", async ({ page }) => {
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  await serveCards(page, gateCards(1));
  const full = card(page, "c0").getByRole("button", { name: "Open full message" });
  await expect(full).toBeVisible();
  await expect(full).toHaveAttribute("aria-haspopup", "dialog");
  await full.click();
  const dialog = page.getByRole("dialog", { name: "widgets#10" });
  await expect(dialog.getByText("The whole ask, word for word.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(full).toBeFocused();
});

test("Escape from the full message over the drawer returns to the drawer's button", async ({ page }) => {
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  await serveCards(page, gateCards(1));
  await card(page, "c0").locator(".nc-title").click();
  const drawer = page.locator(".insp[role=dialog]");
  await expect(drawer).toBeVisible();
  const full = drawer.getByRole("button", { name: "Full message for card c0 widgets#10" });
  await full.click();
  const dialog = page.locator("dialog.nc-dlg");
  await expect(dialog.getByText("The whole ask, word for word.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(drawer).toBeVisible();
  await expect(full).toBeFocused();
});

test("shows the full message in view when the browser has no showModal", async ({ page }) => {
  await page.addInitScript(() => {
    Reflect.deleteProperty(HTMLDialogElement.prototype, "showModal");
  });
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask, word for word.", from: "worker-0" } }));
  await serveCards(page, gateCards(1));
  await page.evaluate(() => {
    const drop = (rules: CSSRuleList, owner: CSSStyleSheet | CSSGroupingRule) => {
      for (let i = rules.length - 1; i >= 0; i--) {
        const rule = rules[i];
        if (rule instanceof CSSStyleRule && rule.selectorText.includes(":modal")) owner.deleteRule(i);
        else if (rule instanceof CSSGroupingRule) drop(rule.cssRules, rule);
      }
    };
    for (const sheet of document.styleSheets) drop(sheet.cssRules, sheet);
  });
  await card(page, "c0").locator(".nc-title").click();
  const drawer = page.locator(".insp[role=dialog]");
  await drawer.getByRole("button", { name: "Full message for card c0 widgets#10" }).click();
  await expect(drawer).toHaveCount(0);
  const dialog = page.locator("dialog.nc-dlg");
  await expect(dialog).toHaveAttribute("data-fallback", "");
  await expect(dialog).toHaveCSS("position", "fixed");
  await expect(dialog.getByText("The whole ask, word for word.")).toBeInViewport();
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(card(page, "c0")).toBeFocused();
});

test("gives the card's Full message a 44px target on the phone", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await serveCards(page, gateCards(1));
  const full = card(page, "c0").getByRole("button", { name: "Open full message" });
  await expect(full).toBeVisible();
  const box = await full.boundingBox();
  expect(box && box.width >= 44 && box.height >= 44).toBe(true);
});

const tipOf = (page: Page, id: string) => card(page, id).locator(".icon-btn-wrap:has(> .nc-full) > .icon-btn-tip");

test("draws the card's Full message as an icon with a tooltip on hover and keyboard focus", async ({ page, isMobile }) => {
  test.skip(isMobile, "hovers with a mouse");
  await serveCards(page, gateCards(1));
  const full = card(page, "c0").getByRole("button", { name: "Open full message" });
  const tip = tipOf(page, "c0");
  await expect(full).toBeVisible();
  await expect(tip).toBeHidden();
  const box = await full.boundingBox();
  expect(box && Math.round(box.width)).toBe(32);
  await full.hover();
  await expect(tip).toBeVisible();
  await expect(tip).toHaveText("Open full message");
  await page.mouse.move(0, 0);
  await expect(tip).toBeHidden();
  await full.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(full).toBeFocused();
  await expect(tip).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(tip).toBeHidden();
  await expect(full).toBeFocused();
});

test("Escape over a hovered tooltip hides it and still reaches the board, and a click on it opens nothing", async ({ page, isMobile }) => {
  test.skip(isMobile, "hovers with a mouse");
  await serveCards(page, gateCards(1));
  const full = card(page, "c0").getByRole("button", { name: "Open full message" });
  const tip = tipOf(page, "c0");
  const answer = card(page, "c0").getByRole("button", { name: "merge, reply to c0 widgets#10" });
  await answer.focus();
  await full.hover();
  await expect(tip).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(tip).toBeHidden();
  await expect(answer).not.toBeFocused();
  await page.mouse.move(0, 0);
  await full.hover();
  await expect(tip).toBeVisible();
  await tip.click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("puts the tooltip below the button when the pane's top edge would clip it", async ({ page, isMobile }) => {
  test.skip(isMobile, "hovers with a mouse");
  await serveCards(page, gateCards(20));
  const body = page.locator('[data-pane="needs"] .pane-body');
  const full = card(page, "c4").getByRole("button", { name: "Open full message" });
  await full.evaluate((el) => {
    const scroller = el.closest(".pane-body") as HTMLElement;
    scroller.scrollTop += el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 4;
  });
  await full.hover();
  const tip = tipOf(page, "c4");
  await expect(tip).toBeVisible();
  const [t, b, area] = await Promise.all([tip.boundingBox(), full.boundingBox(), body.boundingBox()]);
  expect(t && b && t.y).toBeGreaterThanOrEqual(b!.y + b!.height);
  expect(t && area && t.y + t.height).toBeLessThanOrEqual(area!.y + area!.height);
});

test("moves an open tooltip below the button when the pane scrolls it to the top edge", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop keyboard");
  await serveCards(page, gateCards(20));
  const body = page.locator('[data-pane="needs"] .pane-body');
  const full = card(page, "c4").getByRole("button", { name: "Open full message" });
  await full.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(full).toBeFocused();
  const tip = tipOf(page, "c4");
  await expect(tip).toBeVisible();
  await full.evaluate((el) => {
    const scroller = el.closest(".pane-body") as HTMLElement;
    scroller.scrollTop += el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 4;
  });
  await expect(card(page, "c4").locator(".icon-btn-wrap:has(> .nc-full)")).toHaveAttribute("data-tip", "below");
  const [t, area] = await Promise.all([tip.boundingBox(), body.boundingBox()]);
  expect(t && area && t.y).toBeGreaterThanOrEqual(area!.y);
});

test("hides a focused button's tooltip once the pane scrolls the button out of view", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop keyboard");
  await serveCards(page, gateCards(20));
  const full = card(page, "c4").getByRole("button", { name: "Open full message" });
  await full.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(tipOf(page, "c4")).toBeVisible();
  await full.evaluate((el) => {
    const scroller = el.closest(".pane-body") as HTMLElement;
    scroller.scrollTop += el.getBoundingClientRect().bottom - scroller.getBoundingClientRect().top + 2;
  });
  await expect(tipOf(page, "c4")).toBeHidden();
  await expect(full).toBeFocused();
});

test("Escape in an open card menu closes the menu even over a hovered tooltip", async ({ page, isMobile }) => {
  test.skip(isMobile, "hovers with a mouse");
  await serveCards(page, gateCards(2));
  await card(page, "c0").getByRole("button", { name: "More for c0 widgets#10" }).click();
  const menu = page.getByRole("menu");
  await expect(menu).toBeVisible();
  await card(page, "c1").getByRole("button", { name: "Open full message" }).hover();
  await expect(tipOf(page, "c1")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
  await expect(tipOf(page, "c1")).toBeHidden();
});

test("shows the Full message label once text labels are on, after a reload too", async ({ page }) => {
  await serveCards(page, gateCards(1));
  const full = card(page, "c0").getByRole("button", { name: "Open full message" });
  const label = full.locator(".icon-btn-text");
  await expect(label).toBeHidden();
  const toggle = page.getByRole("button", { name: "Show text labels" });
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  await expect(label).toBeVisible();
  await expect(label).toHaveText("Open full message");
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-labels", "on");
  await expect(page.getByRole("button", { name: "Show text labels" })).toHaveAttribute("aria-pressed", "true");
  await expect(card(page, "c0").getByRole("button", { name: "Open full message" }).locator(".icon-btn-text")).toBeVisible();
});

test("keeps a long tooltip inside a narrow pane, wrapped", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop keyboard");
  const long = gateCards(1).map((c) => ({ ...c, repo: "acme/an-extremely-long-repository-name-for-tooltips", label: "an-extremely-long-repository-name-for-tooltips#10" }));
  await serveCards(page, long);
  await slot(page, 300);
  const more = card(page, "c0").getByRole("button", { name: /^More for / });
  await more.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(more).toBeFocused();
  const tip = more.locator("xpath=..").locator(".icon-btn-tip");
  await expect(tip).toBeVisible();
  const [t, area] = await Promise.all([tip.boundingBox(), page.locator('[data-pane="needs"] .pane-body').boundingBox()]);
  expect(t!.x).toBeGreaterThanOrEqual(area!.x);
  expect(t!.x + t!.width).toBeLessThanOrEqual(area!.x + area!.width);
  expect(t!.height).toBeGreaterThan(20);
});

test("puts a wrapped tooltip below the button when its height would not fit above", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop keyboard");
  const long = gateCards(6).map((c) => ({ ...c, repo: "acme/an-extremely-long-repository-name-for-tooltips", label: `an-extremely-long-repository-name-for-tooltips#${c.id}` }));
  await serveCards(page, long);
  await slot(page, 300);
  const more = card(page, "c3").getByRole("button", { name: /^More for / });
  await more.evaluate((el) => {
    const scroller = el.closest(".pane-body") as HTMLElement;
    scroller.scrollTop += el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 34;
  });
  await more.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  const tip = more.locator("xpath=..").locator(".icon-btn-tip");
  await expect(tip).toBeVisible();
  const [t, area] = await Promise.all([tip.boundingBox(), page.locator('[data-pane="needs"] .pane-body').boundingBox()]);
  expect(t!.height).toBeGreaterThan(32);
  expect(t!.y).toBeGreaterThanOrEqual(area!.y);
});

test("keeps a wrapped tooltip above the button in a short pane when it just fits", async ({ page, isMobile }) => {
  test.skip(isMobile, "uses a desktop keyboard");
  const long = gateCards(8).map((c) => ({ ...c, repo: "acme/an-extremely-long-repository-name-for-tooltips", label: `an-extremely-long-repository-name-for-tooltips#${c.id}` }));
  await serveCards(page, long);
  await page.locator('[data-pane="needs"]').evaluate((p) => {
    (p as HTMLElement).style.width = "300px";
    (p as HTMLElement).style.height = "120px";
  });
  const more = card(page, "c3").getByRole("button", { name: /^More for / });
  await more.focus();
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.press("Tab");
  await expect(more).toBeFocused();
  await more.evaluate((el) => {
    const body = el.closest(".pane-body") as HTMLElement;
    body.scrollTop += el.getBoundingClientRect().top - body.getBoundingClientRect().top - 45;
  });
  const tip = more.locator("xpath=..").locator(".icon-btn-tip");
  await expect(tip).toBeVisible();
  const [t, area] = await Promise.all([tip.boundingBox(), page.locator('[data-pane="needs"] .pane-body').boundingBox()]);
  expect(t!.height).toBeGreaterThan(32);
  expect(t!.y).toBeGreaterThanOrEqual(area!.y);
  expect(t!.y + t!.height).toBeLessThanOrEqual(area!.y + area!.height);
});

async function slot(page: Page, width: number) {
  await page.locator('[data-pane="needs"]').evaluate((el, w) => {
    (el as HTMLElement).style.width = `${w}px`;
  }, width);
}

test.describe("container reflow", () => {
  test.skip(({ isMobile }) => isMobile, "resizes a desktop viewport");

  test("lays tiles out in rows for wide, narrow and phone slots in dark and light", async ({ page }) => {
    await page.setViewportSize({ width: 2000, height: 1250 });
    await serveCards(page, gateCards(4, 1));
    const tiles = page.locator('[data-pane="needs"] article.nc');
    await expect(tiles).toHaveCount(4);
    const boxes = await tiles.evaluateAll((els) => els.map((el) => el.getBoundingClientRect()).map((r) => ({ y: r.top, h: r.height })));
    expect(new Set(boxes.map((b) => Math.round(b.y))).size).toBe(1);
    expect(new Set(boxes.map((b) => Math.round(b.h))).size).toBe(1);
    const replies = await tiles.locator(".nc-act").evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().top)));
    expect(replies).toHaveLength(4);
    expect(new Set(replies).size).toBe(1);

    const c0 = card(page, "c0");
    const num = await c0.locator(".nc-num").evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    const title = await c0.locator(".nc-title").evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
    expect(num).toBeGreaterThan(title);
    const dark = await c0.evaluate((el) => getComputedStyle(el).backgroundColor);
    await page.getByRole("button", { name: "Theme: dark" }).click();
    await expect.poll(() => c0.evaluate((el) => getComputedStyle(el).backgroundColor)).not.toBe(dark);

    await page.setViewportSize({ width: 420, height: 844 });
    await expect(page.getByRole("tablist", { name: "Board sections" })).toBeVisible();
    await expect(c0.locator(".nc-title")).toBeVisible();
    const narrowNum = await c0.locator(".nc-num").boundingBox();
    const narrowTitle = await c0.locator(".nc-title").boundingBox();
    const act = await c0.locator(".nc-act").boundingBox();
    expect(narrowNum && act && act.y >= narrowNum.y + narrowNum.height).toBe(true);
    expect(narrowTitle && act && narrowTitle.y >= act.y + act.height).toBe(true);
    await expect(c0.getByRole("button", { name: "More for c0 widgets#10" })).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  });

  for (const count of [1, 3]) {
    test(`keeps ${count} card${count > 1 ? "s" : ""} at a full row's card width, left-aligned`, async ({ page }) => {
      await page.setViewportSize({ width: 2000, height: 1250 });
      await serveCards(page, gateCards(count));
      const tiles = page.locator('[data-pane="needs"] article.nc');
      await expect(tiles).toHaveCount(count);
      const list = page.locator('[data-pane="needs"] .nc-list');
      const grid = await list.evaluate((el) => {
        const r = el.getBoundingClientRect();
        return { x: r.left, width: el.clientWidth, gap: parseFloat(getComputedStyle(el).columnGap) };
      });
      const cols = Math.floor((grid.width + grid.gap) / (340 + grid.gap));
      expect(cols).toBeGreaterThan(3);
      const rowCard = (grid.width - grid.gap * (cols - 1)) / cols;
      const boxes = await tiles.evaluateAll((els) => els.map((el) => el.getBoundingClientRect()).map((r) => ({ x: r.left, y: r.top, w: r.width, h: r.height })));
      boxes.forEach((b, i) => {
        expect(b.w).toBeCloseTo(rowCard, 0);
        expect(b.x).toBeCloseTo(grid.x + i * (rowCard + grid.gap), 0);
        expect(b.y).toBeCloseTo(boxes[0]!.y, 0);
        expect(b.h).toBeLessThan(400);
      });

      await slot(page, 260);
      const narrow = await list.evaluate((el) => el.clientWidth);
      const narrowBoxes = await tiles.evaluateAll((els) => els.map((el) => el.getBoundingClientRect().width));
      narrowBoxes.forEach((w) => expect(w).toBeCloseTo(narrow, 0));
    });
  }

  test("keeps a short card at its own height beside a tall one", async ({ page }) => {
    await page.setViewportSize({ width: 2000, height: 1250 });
    const cards = gateCards(3);
    cards[0] = { ...cards[0]!, options: Array.from({ length: 8 }, (_, i) => `Deploy option ${i + 1} to every region and keep the canary running for a full day`) };
    await serveCards(page, cards);
    const tiles = page.locator('[data-pane="needs"] article.nc');
    await expect(tiles).toHaveCount(3);
    const [tall, short, other] = await tiles.evaluateAll((els) => els.map((el) => el.getBoundingClientRect()).map((r) => ({ y: r.top, h: r.height })));
    expect(short!.y).toBeCloseTo(tall!.y, 0);
    expect(short!.h).toBeCloseTo(other!.h, 0);
    expect(tall!.h - short!.h).toBeGreaterThan(100);
  });

  test("gives cards one height whether titles and asks take one line or two, with or without an ask or ticket number", async ({ page }) => {
    await page.setViewportSize({ width: 2000, height: 1250 });
    const long = "Hold the deploy until the canary has run in every region and the dashboards stay green for a full day";
    const base = gateCards(7);
    const cards = [
      { ...base[0]!, label: "widgets#10: Ship the docs fix", text: "Merge #80?" },
      { ...base[1]!, label: `widgets#11: ${long}`, text: `${long}, then merge #81?` },
      { ...base[2]!, label: "widgets#12: Ship the docs fix", text: "" },
      { ...base[3]!, label: "release-notes", text: "Merge #83?" },
      { ...base[4]!, label: "release-notes", text: `${long}, then merge #84?` },
      { ...base[5]!, label: "widgets#15: Ship the docs fix", text: `${long}, then merge #85?` },
      { ...base[6]!, label: "widgets#16: Ship the docs fix once the canary has run, after [[card:c0]]", text: "Hold the deploy until the canary has run in every region, after [[card:c0]]", at: "2026-12-01T11:00:00Z" },
    ];
    await serveCards(page, cards);
    const tiles = page.locator('[data-pane="needs"] article.nc');
    await expect(tiles).toHaveCount(7);

    const lines = (id: string, part: string) =>
      card(page, id)
        .locator(part)
        .evaluate((el) => {
          const range = document.createRange();
          range.selectNodeContents(el);
          return new Set([...range.getClientRects()].filter((r) => r.height > 0 && r.bottom <= el.getBoundingClientRect().bottom + 1).map((r) => Math.round(r.top))).size;
        });
    expect(await lines("c0", ".nc-title")).toBe(1);
    expect(await lines("c1", ".nc-title")).toBe(2);
    expect(await lines("c0", ".nc-q")).toBe(1);
    expect(await lines("c1", ".nc-q")).toBe(2);
    await expect(card(page, "c2").locator(".nc-q")).toHaveText("");
    await expect(card(page, "c3").locator(".nc-nokey")).toBeVisible();
    await expect(card(page, "c3").locator(".nc-num")).toHaveCount(0);
    for (const part of [".nc-title", ".nc-q"]) {
      const slot = card(page, "c6").locator(part);
      const [box, chip] = await Promise.all([slot.boundingBox(), slot.locator('.ref[data-ref="card"]').boundingBox()]);
      expect(chip!.y).toBeGreaterThan(box!.y + box!.height / 2 - 1);
      expect(chip!.y + chip!.height).toBeLessThanOrEqual(box!.y + box!.height + 0.5);
    }

    const boxes = await tiles.evaluateAll((els) =>
      els.map((el) => {
        const r = el.getBoundingClientRect();
        const opt = el.querySelector('button[data-opt="1"]')!.getBoundingClientRect();
        return { y: Math.round(r.top), h: r.height, opt: opt.top };
      }),
    );
    for (const b of boxes) expect(b.h).toBeCloseTo(boxes[0]!.h, 0);
    const rows = [...new Set(boxes.map((b) => b.y))].map((y) => boxes.filter((b) => b.y === y));
    expect(rows.some((row) => row.length > 1)).toBe(true);
    for (const row of rows) for (const b of row) expect(b.opt).toBeCloseTo(row[0]!.opt, 0);

    await slot(page, 260);
    const list = await page.locator('[data-pane="needs"] .nc-list').evaluate((el) => el.clientWidth);
    const narrow = await tiles.evaluateAll((els) => els.map((el) => el.getBoundingClientRect()).map((r) => ({ x: Math.round(r.left), w: r.width })));
    expect(new Set(narrow.map((b) => b.x)).size).toBe(1);
    for (const b of narrow) expect(b.w).toBeCloseTo(list, 0);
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
    const more = c0.getByRole("button", { name: "More for c0 widgets#10" });
    await more.click();
    await expect(page.getByRole("menuitem", { name: "Review PR #80 for c0 widgets#10" })).toBeVisible();
    await page.getByRole("menuitem", { name: "Reply in your own words to c0 widgets#10" }).click();
    await c0.getByRole("textbox").fill("Hold the deploy until the canary has run in both regions for a full day. ".repeat(5));
    await c0.getByRole("button", { name: "Send reply to c0 widgets#10" }).click();
    await expect(c0.getByRole("button", { name: /^Undo reply/ })).toBeVisible();
    const ask = await c0.locator(".nc-title").boundingBox();
    expect(ask && ask.width > 300).toBe(true);
    await c0.getByRole("button", { name: /^Undo reply/ }).click();

    for (const width of [440, 260]) {
      await slot(page, width);
      await expect(more).toBeVisible();
      await expect(c0.locator(".nc-kind")).toBeVisible();
      await expect(c0.locator(".nc-num")).toBeVisible();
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

test("shows a done notice at the foot of the screen, then fades it, without moving a card", async ({ page }) => {
  await serveCards(page, gateCards(4));
  const tiles = page.locator("article.nc");
  await expect(tiles).toHaveCount(4);
  const spots = () =>
    tiles.evaluateAll((els) =>
      els.map((el) => {
        const body = el.closest(".pane-body") as HTMLElement;
        const at = el.getBoundingClientRect();
        const frame = body.getBoundingClientRect();
        return [el.getAttribute("data-card"), Math.round(at.left - frame.left), Math.round(at.top - frame.top + body.scrollTop)];
      }),
    );
  const last = tiles.last();
  const before = await spots();

  await last.getByRole("button", { name: /^merge, reply to / }).click();
  await page.mouse.move(0, 0);
  const toast = page.locator(".nc-toast");
  await expect(toast).toHaveText(/widgets#\d+ answered: merge/, { timeout: 8000 });
  await expect(toast.getByRole("link", { name: "Activity & Settled" })).toHaveAttribute("href", "#activity");
  expect(await spots()).toEqual(before);
  expect(await toast.evaluate((el) => getComputedStyle(el).backgroundColor)).toMatch(/^rgb\(/);
  const over = await toast.boundingBox();
  const first = await tiles.first().boundingBox();
  const view = page.viewportSize();
  expect(over && first && over.y >= first.y + first.height).toBe(true);
  expect(over && view && over.y + over.height <= view.height && over.y + over.height >= view.height - 40).toBe(true);

  await expect(toast).toBeHidden({ timeout: 8000 });
  expect(await spots()).toEqual(before);
});
