import { expect, test, type Page } from "@playwright/test";
import { blurWindow, boardState, gateCards, liveStream, pane, serveBoard, watchCsp } from "./board";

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

const ago = (m: number) => new Date(Date.now() - m * 60000).toISOString();

function ticket(n: number) {
  return { thread: `th-${n}`, label: `widgets#${n}`, issue: `acme/widgets#${n}`, repo: "acme/widgets", title: `Ticket ${n}`, status: "running", done: false, workers: [], upAt: ago(10), lastProgressAt: ago(10) };
}

test("holds new cards while the pointer rests on Needs you and keeps a line for one that resolved", async ({ page, isMobile }) => {
  const [c0, c1, c2] = gateCards(3);
  const first = { ...boardState([c0, c1]), tree: [ticket(10), ticket(11)] };
  const emit = await liveStream(page, first);
  await serveBoard(page, first);
  await page.goto("./");
  const needs = pane(page, "needs");
  await expect(needs.locator("article.nc")).toHaveCount(2);
  await needs.locator('article[data-card="c0"] .nc-top').hover();
  const blocker = { ...(c2 as object), kind: "blocker", text: "CI is red" };
  await emit({ ...first, rev: 2, cards: [c0, blocker] });
  if (isMobile) await expect(page.getByRole("tab", { name: /^Needs you, 2, 1 new - 1 blocker waiting/ })).toBeVisible();
  else await expect(needs.getByRole("button", { name: "Show 1 new - 1 blocker in Needs you" })).toBeVisible();
  await expect(needs.locator('article[data-card="c2"]')).toHaveCount(0);
  await expect(needs.locator(".nc-gone")).toHaveText("c1 resolved");
  await page.mouse.move(0, 0);
  await expect(needs.locator('article[data-card="c2"]')).toBeVisible();
  await expect(needs.locator(".nc-gone")).toHaveCount(0);
});

test("shows a card that arrives after the last card was answered, with no refresh", async ({ page }) => {
  const [c0, c1, c2] = gateCards(3);
  const first = { ...boardState([c0]), tree: [ticket(10), ticket(11), ticket(12)] };
  const emit = await liveStream(page, first);
  await serveBoard(page, first);
  await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => route.fulfill({ status: 200, json: { ok: true } }));
  await page.goto("./");
  const needs = pane(page, "needs");
  const answer = needs.getByRole("button", { name: "merge, reply to c0 widgets#10" });
  await answer.click();
  await expect(needs.getByText("Sent “merge” to widgets#10. Waiting for the ticket.")).toBeVisible({ timeout: 8000 });
  await emit({ ...first, rev: 2, cards: [] });
  await expect(needs.locator(".nc-gone")).toHaveText("c0 resolved");
  await page.mouse.move(0, 0);
  await expect(needs.locator(".all-clear")).toBeVisible({ timeout: 9000 });
  await emit({ ...first, rev: 3, cards: [c1] });
  await expect(needs.locator('article[data-card="c1"]')).toBeVisible();
  await expect(needs.getByRole("button", { name: /new .*in Needs you/ })).toHaveCount(0);
  await needs.locator('article[data-card="c1"] .nc-top').hover();
  await emit({ ...first, rev: 4, cards: [] });
  await expect(needs.locator(".nc-gone")).toHaveText("c1 resolved");
  await page.mouse.move(0, 0);
  await expect(needs.locator(".all-clear")).toBeVisible({ timeout: 9000 });
  await needs.locator(".all-clear").hover();
  await emit({ ...first, rev: 5, cards: [c2] });
  await expect(needs.locator('article[data-card="c2"]')).toBeVisible();
});

test("holds a new ticket while the pointer rests on Issues in progress", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone shows one pane at a time and has no hover");
  const first = { ...boardState(), tree: [ticket(10), ticket(11)] };
  const emit = await liveStream(page, first);
  await serveBoard(page, first);
  await page.goto("./");
  const issues = pane(page, "issues");
  const head = issues.locator(".ix-hd").first();
  if ((await head.getAttribute("aria-expanded")) === "false") await head.click();
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await expect(issues.locator(".ix-row")).toHaveCount(2);
  await issues.locator('.ix-row[data-key="th-10"] .ix-age').hover();
  await emit({ ...first, rev: 2, tree: [ticket(10), ticket(12)] });
  await expect(issues.getByRole("button", { name: "Show 1 new in Issues in progress" })).toBeVisible();
  await expect(issues.locator('.ix-row[data-key="th-12"]')).toHaveCount(0);
  await expect(issues.locator(".ix-gone")).toHaveText("widgets#11 left the board");
  await page.mouse.move(0, 0);
  await expect(issues.locator('.ix-row[data-key="th-12"]')).toBeVisible();
  await expect(issues.locator(".ix-gone")).toHaveCount(0);
});

test.describe("PRs in progress holds while in use", () => {
  test.skip(({ isMobile }) => isMobile, "the phone shows one pane at a time and has no hover");

  const withPr = (n: number, m: number, verdict = "review") => ({
    ...ticket(n),
    upAt: ago(m),
    pr: { url: `https://github.com/acme/widgets/pull/${n + 80}`, number: n + 80, state: "open", verdict },
  });
  const key = (n: number) => `pr:https://github.com/acme/widgets/pull/${n + 80}`;
  const order = (prs: ReturnType<typeof pane>) => prs.locator(".pr-row").evaluateAll((els) => els.map((el) => el.getAttribute("data-key")));

  test("keeps rows still under the pointer, updates them in place and holds a new pull request", async ({ page }) => {
    const first = { ...boardState(), tree: [withPr(10, 5), withPr(11, 10)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const prs = pane(page, "prs");
    await expect(prs.locator(".pr-row")).toHaveCount(2);
    expect(await order(prs)).toEqual([key(10), key(11)]);
    await prs.locator(`.pr-row[data-key="${key(11)}"] .pr-age`).hover();
    await emit({ ...first, rev: 2, tree: [withPr(10, 5), withPr(11, 10, "failing"), withPr(12, 1)] });
    await expect(prs.getByRole("button", { name: "Show 1 new in PRs in progress" })).toBeVisible();
    await expect(prs.locator(`.pr-row[data-key="${key(11)}"]`)).toHaveAttribute("data-kind", "blocked");
    expect(await order(prs)).toEqual([key(10), key(11)]);
    await page.mouse.move(0, 0);
    await expect(prs.locator(`.pr-row[data-key="${key(12)}"]`)).toBeVisible();
    expect(await order(prs)).toEqual([key(11), key(12), key(10)]);
  });

  test("keeps updating once the window loses focus with the pointer and focus left on a row", async ({ page }) => {
    const first = { ...boardState(), tree: [withPr(10, 5), withPr(11, 10)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const prs = pane(page, "prs");
    await expect(prs.locator(".pr-row")).toHaveCount(2);
    await prs.locator(`.pr-row[data-key="${key(11)}"] .pr-age`).hover();
    await prs.locator(`.pr-row[data-key="${key(11)}"] .pr-t`).focus();
    await blurWindow(page);
    await emit({ ...first, rev: 2, tree: [withPr(10, 5), withPr(11, 10, "failing"), withPr(12, 1)] });
    await expect(prs.locator(`.pr-row[data-key="${key(12)}"]`)).toBeVisible();
    await expect(prs.getByRole("button", { name: "Show 1 new in PRs in progress" })).toHaveCount(0);
    expect(await order(prs)).toEqual([key(11), key(12), key(10)]);
  });

  test("Show N new stays until the pointer reaches it and focuses the new pull request", async ({ page }) => {
    const first = { ...boardState(), tree: [withPr(10, 5), withPr(11, 10)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const prs = pane(page, "prs");
    await prs.locator(`.pr-row[data-key="${key(11)}"] .pr-age`).hover();
    await emit({ ...first, rev: 2, tree: [withPr(10, 5), withPr(11, 10), withPr(12, 1)] });
    await prs.getByRole("button", { name: "Show 1 new in PRs in progress" }).click();
    await expect(prs.locator(`.pr-row[data-key="${key(12)}"]`)).toBeFocused();
  });

  test("keeps the hold when the pointer moves from the filter buttons onto a row", async ({ page }) => {
    const first = { ...boardState(), tree: [withPr(10, 5), withPr(11, 10)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const prs = pane(page, "prs");
    await prs.getByRole("button", { name: /^Merged,/ }).hover();
    await prs.locator(`.pr-row[data-key="${key(11)}"] .pr-age`).hover();
    await page.waitForTimeout(1500);
    await emit({ ...first, rev: 2, tree: [withPr(10, 5), withPr(11, 10), withPr(12, 1)] });
    await expect(prs.getByRole("button", { name: "Show 1 new in PRs in progress" })).toBeVisible();
    expect(await order(prs)).toEqual([key(10), key(11)]);
  });

  test("holds while focus is on the pane's Maximize button", async ({ page }) => {
    const first = { ...boardState(), tree: [withPr(10, 5), withPr(11, 10)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const prs = pane(page, "prs");
    await page.mouse.move(0, 0);
    await page.getByRole("button", { name: "Maximize PRs in progress" }).focus();
    await page.waitForTimeout(1500);
    await emit({ ...first, rev: 2, tree: [withPr(10, 5), withPr(11, 10), withPr(12, 1)] });
    await expect(prs.getByRole("button", { name: "Show 1 new in PRs in progress" })).toBeVisible();
    expect(await order(prs)).toEqual([key(10), key(11)]);
  });

  test("a stand-in line keeps the height of the row it replaces", async ({ page }) => {
    const first = { ...boardState(), tree: [withPr(10, 5), withPr(11, 10)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const prs = pane(page, "prs");
    const row = prs.locator(`.pr-row[data-key="${key(11)}"]`);
    const box = await row.boundingBox();
    await page.mouse.move(box!.x + box!.width / 2, box!.y + box!.height - 2);
    await emit({ ...first, rev: 2, tree: [withPr(10, 5, "merged"), withPr(11, 10), withPr(12, 1)] });
    await expect(prs.locator(".pr-gone")).toHaveText(/#90 merged$/);
    await frames(page);
    expect((await row.boundingBox())?.y).toBe(box?.y);
    await page.waitForTimeout(1500);
    await expect(prs.locator(`.pr-row[data-key="${key(12)}"]`)).toHaveCount(0);
  });

  test("keeps a held row in place when Show N new appears in a narrow window", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const first = { ...boardState(), tree: [withPr(10, 5), withPr(11, 10)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    await page.getByRole("tab", { name: /^PRs/ }).click();
    const prs = pane(page, "prs");
    const row = prs.locator(`.pr-row[data-key="${key(11)}"]`);
    await row.locator(".pr-age").hover();
    const before = await row.boundingBox();
    await emit({ ...first, rev: 2, tree: [withPr(10, 5), withPr(11, 10), withPr(12, 1)] });
    await expect(prs.getByRole("button", { name: "Show 1 new in PRs in progress" })).toBeVisible();
    await frames(page);
    expect((await row.boundingBox())?.y).toBe(before?.y);
  });

  test("holds while a row has focus, then shows the new pull request once focus leaves", async ({ page }) => {
    const first = { ...boardState(), tree: [withPr(10, 5), withPr(11, 10)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const prs = pane(page, "prs");
    await page.mouse.move(0, 0);
    const title = prs.locator(`.pr-row[data-key="${key(11)}"] .pr-t`);
    await title.focus();
    await emit({ ...first, rev: 2, tree: [withPr(10, 5), withPr(11, 10, "failing"), withPr(12, 1)] });
    await expect(prs.getByRole("button", { name: "Show 1 new in PRs in progress" })).toBeVisible();
    expect(await order(prs)).toEqual([key(10), key(11)]);
    await expect(title).toBeFocused();
    await title.blur();
    await expect(prs.locator(`.pr-row[data-key="${key(12)}"]`)).toBeVisible();
    expect(await order(prs)).toEqual([key(11), key(12), key(10)]);
  });
});

test("shows new cards in Needs you once the window loses focus with the pointer and focus left in it", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone has no hover and no second window");
  const [c0, c1, c2] = gateCards(3);
  const first = { ...boardState([c0, c1]), tree: [ticket(10), ticket(11)] };
  const emit = await liveStream(page, first);
  await serveBoard(page, first);
  await page.goto("./");
  const needs = pane(page, "needs");
  await expect(needs.locator("article.nc")).toHaveCount(2);
  await needs.locator('article[data-card="c0"] .nc-top').hover();
  await needs.locator('article[data-card="c0"]').focus();
  await emit({ ...first, rev: 2, cards: [c0, c1, c2] });
  await expect(needs.getByRole("button", { name: "Show 1 new in Needs you" })).toBeVisible();
  await blurWindow(page);
  await expect(needs.locator('article[data-card="c2"]')).toBeVisible();
  await expect(needs.getByRole("button", { name: "Show 1 new in Needs you" })).toHaveCount(0);
});

test("holds Needs you again once the pointer moves on a card after the window lost focus", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone has no hover and no second window");
  const [c0, c1, c2, c3] = gateCards(4);
  const first = { ...boardState([c0, c1]), tree: [ticket(10), ticket(11)] };
  const emit = await liveStream(page, first);
  await serveBoard(page, first);
  await page.goto("./");
  const needs = pane(page, "needs");
  await expect(needs.locator("article.nc")).toHaveCount(2);
  const top = needs.locator('article[data-card="c0"] .nc-top');
  await top.hover();
  await blurWindow(page);
  await emit({ ...first, rev: 2, cards: [c0, c1, c2] });
  await expect(needs.locator('article[data-card="c2"]')).toBeVisible();
  const box = (await top.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2 + 3, box.y + box.height / 2);
  await emit({ ...first, rev: 3, cards: [c0, c1, c2, c3] });
  await expect(needs.getByRole("button", { name: "Show 1 new in Needs you" })).toBeVisible();
  await expect(needs.locator('article[data-card="c3"]')).toHaveCount(0);
});

test("keeps showing new cards when Needs you grows under a still pointer while the window is unfocused", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone shows one pane at a time and has no hover");
  await page.setViewportSize({ width: 1280, height: 800 });
  const [c0, c1, c2] = gateCards(3);
  const first = { ...boardState(), tree: [ticket(10), ticket(11)] };
  const emit = await liveStream(page, first);
  await serveBoard(page, first);
  await page.goto("./");
  const needs = pane(page, "needs");
  await expect(needs.locator(".all-clear")).toBeVisible();
  const box = (await needs.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height + 40);
  await blurWindow(page);
  await emit({ ...first, rev: 2, cards: [c0, c1] });
  await expect.poll(async () => (await needs.boundingBox())!.height).toBeGreaterThan(box.height + 80);
  await frames(page);
  await emit({ ...first, rev: 3, cards: [c0, c1, c2] });
  await expect(needs.locator('article[data-card="c2"]')).toBeVisible();
  await expect(needs.getByRole("button", { name: "Show 1 new in Needs you" })).toHaveCount(0);
});

test("keeps Issues in progress updating once the window loses focus with the pointer and focus left in it", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone shows one pane at a time and has no hover");
  const first = { ...boardState(), tree: [ticket(10), ticket(11)] };
  const emit = await liveStream(page, first);
  await serveBoard(page, first);
  await page.goto("./");
  const issues = pane(page, "issues");
  const head = issues.locator(".ix-hd").first();
  if ((await head.getAttribute("aria-expanded")) === "false") await head.click();
  await expect(issues.locator(".ix-row")).toHaveCount(2);
  await issues.locator('.ix-row[data-key="th-10"] .ix-age').hover();
  await issues.locator('.ix-row[data-key="th-10"] button').first().focus();
  await blurWindow(page);
  await emit({ ...first, rev: 2, tree: [ticket(10), ticket(12)] });
  await expect(issues.locator('.ix-row[data-key="th-12"]')).toBeVisible();
  await expect(issues.getByRole("button", { name: "Show 1 new in Issues in progress" })).toHaveCount(0);
});

test("Go to card shows a card held behind N new", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone shows one pane at a time");
  const cards = gateCards(3);
  const tree = cards.map((_, i) => ({ ...ticket(i + 10), thread: `thread-${i}` }));
  const first = { ...boardState(cards.slice(0, 2)), tree };
  const emit = await liveStream(page, first);
  await serveBoard(page, first);
  await page.goto("./");
  const needs = pane(page, "needs");
  await expect(needs.locator("article.nc")).toHaveCount(2);
  await needs.locator('article[data-card="c0"] .nc-title').hover();
  await emit({ ...first, rev: 2, cards });
  await expect(needs.getByRole("button", { name: "Show 1 new in Needs you" })).toBeVisible();
  const go = pane(page, "issues").locator('.ix-row[data-key="thread-2"] .ix-needs');
  await go.focus();
  await page.keyboard.press("Enter");
  await expect(needs.locator('article[data-card="c2"]')).toBeFocused();
});

test("Go to card shows a card past the first four tiles", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone shows one pane at a time");
  const cards = gateCards(6);
  const tree = cards.map((_, i) => ({ ...ticket(i + 10), thread: `thread-${i}` }));
  const state = { ...boardState(cards), tree };
  await liveStream(page, state);
  await serveBoard(page, state);
  await page.goto("./");
  const needs = pane(page, "needs");
  await expect(needs.locator("article.nc")).toHaveCount(4);
  const last = await needs.locator("article.nc").evaluateAll((els) => els.map((el) => el.getAttribute("data-card")));
  const hidden = cards.map((c) => c.id).find((id) => !last.includes(id))!;
  const go = pane(page, "issues").locator(`.ix-row[data-key="thread-${hidden.slice(1)}"] .ix-needs`);
  await go.focus();
  await page.keyboard.press("Enter");
  await expect(needs.locator(`article[data-card="${hidden}"]`)).toBeFocused();
  await needs.getByRole("button", { name: "Show fewer" }).click();
  await expect(needs.locator("article.nc")).toHaveCount(4);
  const issues = pane(page, "issues");
  await issues.getByRole("button", { name: new RegExp(`^Inspect widgets#${Number(hidden.slice(1)) + 10}\\b`) }).click();
  await page.getByRole("dialog").getByRole("button", { name: /^Go to card .* in Needs you$/ }).click();
  await expect(needs.locator(`article[data-card="${hidden}"]`)).toBeFocused();
});

async function top(page: Page, id: string) {
  const b = await pane(page, id).boundingBox();
  if (!b) throw new Error(`${id} not laid out`);
  return Math.round(b.y);
}

async function frames(page: Page, n = 10) {
  await page.evaluate((count) => new Promise<void>((done) => {
    let left = count;
    const tick = () => (--left <= 0 ? done() : requestAnimationFrame(tick));
    requestAnimationFrame(tick);
  }), n);
}

test.describe("Needs you resizes only when the panes below are not in use", () => {
  test.skip(({ isMobile }) => isMobile, "the phone shows one pane at a time");

  test("keeps Issues in progress under the pointer while new asks arrive, then fits them", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    const first = { ...boardState(), tree: [ticket(10), ticket(11)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const needs = pane(page, "needs");
    await expect(needs.locator(".all-clear")).toBeVisible();
    await pane(page, "issues").locator(".pane-body").hover();
    await frames(page);
    const before = await top(page, "issues");
    await emit({ ...first, rev: 2, cards: gateCards(2) });
    await expect(needs.locator("article.nc")).toHaveCount(2);
    await frames(page);
    expect(await top(page, "issues")).toBe(before);
    await page.mouse.move(0, 0);
    await expect.poll(() => top(page, "issues")).toBeGreaterThan(before + 100);
    const view = await needs.locator(".pane-body").boundingBox();
    const tile = await needs.locator("article.nc").first().boundingBox();
    expect(tile!.y + tile!.height).toBeLessThanOrEqual(view!.y + view!.height + 0.5);
  });

  test("fits arriving asks once the window loses focus with the pointer and focus left in Issues in progress", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    const first = { ...boardState(), tree: [ticket(10), ticket(11)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const needs = pane(page, "needs");
    await expect(needs.locator(".all-clear")).toBeVisible();
    const issues = pane(page, "issues");
    const head = issues.locator(".ix-hd").first();
    await issues.locator(".pane-body").hover();
    await head.focus();
    await frames(page);
    const before = await top(page, "issues");
    await emit({ ...first, rev: 2, cards: gateCards(2) });
    await expect(needs.locator("article.nc")).toHaveCount(2);
    await frames(page);
    expect(await top(page, "issues")).toBe(before);
    await blurWindow(page);
    await expect.poll(() => top(page, "issues")).toBeGreaterThan(before + 100);
    const view = await needs.locator(".pane-body").boundingBox();
    const tile = await needs.locator("article.nc").last().boundingBox();
    expect(tile!.y + tile!.height).toBeLessThanOrEqual(view!.y + view!.height + 0.5);
  });

  for (const left of ["focus", "pointer"] as const) {
    test(`gives Needs you the room a live update frees once the window loses focus with the ${left} left on a card`, async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 800 });
      const [c0, ...rest] = gateCards(20);
      const first = { ...boardState([c0, ...rest.slice(0, 13).map((c) => ({ ...(c as object), ticket: "th-10" }))]), tree: [ticket(10)] };
      const emit = await liveStream(page, first);
      await serveBoard(page, first);
      await page.goto("./");
      const needs = pane(page, "needs");
      const body = needs.locator(".pane-body");
      const issues = pane(page, "issues");
      const head = issues.locator(".ix-hd").first();
      if ((await head.getAttribute("aria-expanded")) === "false") await head.click();
      const row = issues.locator(".ix-row").first();
      await page.mouse.move(0, 0);
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await expect(row).toBeVisible();
      await expect(body).toHaveAttribute("data-room", /\d+/);
      await frames(page, 15);
      const room = await body.getAttribute("data-room");
      const tall = (await row.boundingBox())!.height;
      const card = needs.locator('article[data-card="c0"]');
      if (left === "focus") await card.focus();
      else await card.locator(".nc-act").first().hover();
      await blurWindow(page);
      await emit({ ...first, rev: 2, cards: [c0, ...rest.slice(13)] });
      await expect.poll(async () => (await row.boundingBox())?.height ?? 0).toBeLessThan(tall);
      await expect.poll(() => body.getAttribute("data-room")).not.toBe(room);
    });
  }

  test("keeps the focused control in PRs in progress still while asks resolve, then gives the room back", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = { ...boardState(gateCards(2)), tree: [ticket(10), ticket(11)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const needs = pane(page, "needs");
    await expect(needs.locator("article.nc")).toHaveCount(2);
    await page.mouse.move(0, 0);
    await frames(page);
    const control = pane(page, "prs").getByRole("button", { name: "Collapse PRs in progress" });
    await control.focus();
    const before = await top(page, "prs");
    await emit({ ...first, rev: 2, cards: [] });
    await expect(needs.locator(".all-clear")).toBeVisible();
    await frames(page);
    expect(await top(page, "prs")).toBe(before);
    await expect(control).toBeFocused();
    await control.blur();
    await expect.poll(() => top(page, "prs")).toBeLessThan(before - 100);
  });

  test("keeps Issues in progress still under an open row menu while asks arrive", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    const first = { ...boardState(), tree: [ticket(10), ticket(11)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    await expect(pane(page, "needs").locator(".all-clear")).toBeVisible();
    const issues = pane(page, "issues");
    const head = issues.locator(".ix-hd").first();
    if ((await head.getAttribute("aria-expanded")) === "false") await head.click();
    await page.mouse.move(0, 0);
    await issues.locator(".ix-row button").first().focus();
    await page.keyboard.press("Shift+F10");
    const menu = page.getByRole("menu");
    await expect(menu).toBeVisible();
    await frames(page);
    const before = await top(page, "issues");
    await emit({ ...first, rev: 2, cards: gateCards(2) });
    await expect(pane(page, "needs").locator("article.nc")).toHaveCount(2);
    await frames(page);
    expect(await top(page, "issues")).toBe(before);
    await page.keyboard.press("Escape");
    await expect(menu).toBeHidden();
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await expect.poll(() => top(page, "issues")).toBeGreaterThan(before + 100);
  });

  test("keeps the board still while the Keyboard shortcuts dialog is open, then fits", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = { ...boardState(), tree: [ticket(10), ticket(11)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    await expect(pane(page, "needs").locator(".all-clear")).toBeVisible();
    await page.mouse.move(0, 0);
    await page.keyboard.press("?");
    const dialog = page.getByRole("dialog", { name: "Keyboard shortcuts" });
    await expect(dialog).toBeVisible();
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await frames(page);
    const before = await top(page, "issues");
    await emit({ ...first, rev: 2, cards: gateCards(2) });
    await expect(pane(page, "needs").locator("article.nc")).toHaveCount(2);
    await frames(page);
    expect(await top(page, "issues")).toBe(before);
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await expect.poll(() => top(page, "issues")).toBeGreaterThan(before + 100);
  });
});
