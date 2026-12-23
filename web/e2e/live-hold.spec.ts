import { expect, test, type Page } from "@playwright/test";
import { pinFonts, blurWindow, boardState, gateCards, liveStream, pane, phoneSection, serveBoard, showEveryDecision, slot, watchCsp } from "./board";
import { ASKS_BY_COUNT, BLOCKER, evidenceBoard } from "./evidence";

let violations: (() => Promise<string[]>) | null = null;

test.beforeEach(async ({ page }) => {
  await pinFonts(page);
  violations = await watchCsp(page);
});

test.afterEach(async ({}, testInfo) => {
  if (!violations || testInfo.status === "skipped") return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

const now = Date.now();
const ago = (m: number) => new Date(now - m * 60000).toISOString();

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
  await expect(needs.locator("article.nc").first()).toBeVisible();
  await showEveryDecision(page);
  await expect(needs.locator("article.nc")).toHaveCount(2);
  await needs.locator('article[data-card="c0"] .nc-top').hover();
  const blocker = { ...(c2 as object), kind: "blocker", text: "CI is red" };
  await emit({ ...first, rev: 2, cards: [c0, blocker] });
  if (isMobile) await expect(page.getByRole("tab", { name: /^Dispatch, Needs you, choose section, 1 new - 1 blocker waiting/ })).toBeVisible();
  else await expect(needs.getByRole("button", { name: "Show 1 new - 1 blocker in Needs you" })).toBeVisible();
  await expect(needs.locator('article[data-card="c2"]')).toHaveCount(0);
  await expect(needs.locator(".nc-gone")).toHaveText("c1 resolved");
  await page.mouse.move(0, 0);
  await expect(needs.locator('article[data-card="c2"]')).toBeVisible();
  await expect(needs.locator(".nc-gone")).toHaveCount(0);
});

test("shows a card that arrives after the last card was answered, with no refresh", async ({ page }) => {
  await page.clock.install();
  const [c0, c1, c2] = gateCards(3);
  const first = { ...boardState([c0]), tree: [ticket(10), ticket(11), ticket(12)] };
  const emit = await liveStream(page, first);
  await serveBoard(page, first);
  await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => route.fulfill({ status: 200, json: { ok: true } }));
  await page.goto("./");
  const needs = pane(page, "needs");
  const answer = needs.getByRole("button", { name: "merge, reply to c0 widgets#10" });
  await answer.click();
  await page.clock.runFor(5000);
  await expect(needs.getByText("Sent “merge” to widgets#10. Waiting for the ticket.")).toBeVisible({ timeout: 8000 });
  await emit({ ...first, rev: 2, cards: [] });
  await expect(needs.locator(".nc-gone")).toHaveText("Merge sent widgets#10");
  await page.mouse.move(0, 0);
  await page.clock.runFor(1500);
  await expect(needs.locator(".all-clear")).toBeVisible({ timeout: 9000 });
  await emit({ ...first, rev: 3, cards: [c1] });
  await expect(needs.locator('article[data-card="c1"]')).toBeVisible();
  await expect(needs.getByRole("button", { name: /new .*in Needs you/ })).toHaveCount(0);
  await needs.locator('article[data-card="c1"] .nc-top').hover();
  await emit({ ...first, rev: 4, cards: [] });
  await expect(needs.locator(".nc-gone")).toHaveText("c1 resolved");
  await page.mouse.move(0, 0);
  await page.clock.runFor(1500);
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
    await phoneSection(page, /^PRs/);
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

test.describe("Show N new leaves the pane's buttons where they were", () => {
  test.skip(({ isMobile }) => isMobile, "the phone shows one pane at a time and has no hover");

  const withPr = (n: number) => ({ ...ticket(n), upAt: ago(1), pr: { url: `https://github.com/acme/widgets/pull/${n + 80}`, number: n + 80, state: "open", verdict: "review" } });
  const panes = [
    { id: "prs", tab: /^PRs/, name: "PRs in progress", row: ".pr-row .pr-age", line: ".pr-row", title: ".pr-t", seg: ".pr-seg-btn", item: withPr },
    { id: "issues", tab: /^Issues/, name: "Issues in progress", row: ".ix-row", line: ".ix-row", title: ".ix-t", seg: ".ix-seg-btn", item: ticket },
  ];
  const ready = async (page: Page, box: ReturnType<typeof pane>, row: string) => {
    await expect(box.locator(".pr-hd, .ix-hd").first()).toBeVisible();
    const head = box.locator(".ix-hd").first();
    if ((await head.count()) && (await head.getAttribute("aria-expanded")) === "false") await head.click();
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await expect(box.locator(row).first()).toBeVisible();
  };
  const range = (from: number, n: number) => Array.from({ length: n }, (_, i) => from + i);
  const unfold = async (row: ReturnType<typeof pane>) => {
    await row.locator(".ix-open").click();
    await row.locator(".story").evaluate((el) => Promise.all(el.getAnimations({ subtree: true }).map((a) => a.finished)));
  };
  const boxes = (loc: ReturnType<typeof pane>) => loc.evaluateAll((els) => els.map((el) => {
    const r = el.getBoundingClientRect();
    return { x: r.x, y: r.y, width: r.width, height: r.height };
  }));

  test("a merge decision arriving with a PR leaves the focused filter in its title bar", async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 900 });
    const first = { ...boardState(), tree: [withPr(10), withPr(11)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const box = pane(page, "prs");
    const merged = box.getByRole("button", { name: /^Merged,/ });
    await expect(box.locator(".pane-slot .pr-seg")).toBeVisible();
    await merged.focus();
    const before = await boxes(box.locator(".pane-bar button"));
    const gate = { ...gateCards(1)[0], ticket: "th-12", text: "Merge https://github.com/acme/widgets/pull/92 at d4db97c?" };
    await emit({ ...boardState([gate]), rev: 2, tree: [...first.tree, withPr(12)] });
    await expect(box.locator(".pane-summary").getByRole("img", { name: "1 needs you" })).toBeVisible();
    await expect(box.locator(".pr-pane > .pr-new")).toBeVisible();
    await frames(page);
    expect(await boxes(box.locator(".pane-bar button"))).toEqual(before);
    await expect(merged).toBeFocused();
  });

  for (const state of ["the pane idle", "the title hovered", "Maximize focused"]) {
    test(`the PR filters return to the title bar after a decision clears with ${state}`, async ({ page }) => {
      await page.setViewportSize({ width: 975, height: 900 });
      const gate = { ...gateCards(1)[0], ticket: "th-10", text: "Merge https://github.com/acme/widgets/pull/90 at d4db97c?" };
      const first = { ...boardState([gate]), tree: [withPr(10), withPr(11)] };
      const emit = await liveStream(page, first);
      await serveBoard(page, first);
      await page.goto("./");
      const box = pane(page, "prs");
      await expect(box.locator(".pane-summary").getByRole("img", { name: "1 needs you" })).toBeVisible();
      await expect(box.locator(".pr-pane .pr-seg")).toBeVisible();
      const max = box.getByRole("button", { name: "Maximize PRs in progress" });
      if (state === "the title hovered") await box.locator(".pane-title-text").hover();
      if (state === "Maximize focused") await max.focus();
      await emit({ ...boardState(), rev: 2, tree: first.tree });
      await expect(box.locator(".pane-signal.is-gate")).toHaveCount(0);
      if (state !== "the pane idle") {
        await frames(page);
        await expect(box.locator(".pr-pane .pr-seg")).toBeVisible();
        if (state === "Maximize focused") await max.blur();
        else await page.mouse.move(0, 0);
      }
      await expect(box.locator(".pane-slot .pr-seg")).toBeVisible();
      await box.locator(".pr-row").first().hover();
      await emit({ ...boardState(), rev: 3, tree: [...first.tree, withPr(12)] });
      await expect(box.locator(".pane-slot .pr-new")).toHaveText("1 new");
    });
  }

  test("Show N new keeps focus as the pending count grows and shrinks", async ({ page }) => {
    await page.setViewportSize({ width: 880, height: 480 });
    const first = { ...boardState(), tree: [withPr(10), withPr(11)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const box = pane(page, "prs");
    await box.locator(".pr-row").first().hover();
    const update = (rev: number, n: number) => emit({ ...first, rev, tree: [...first.tree, ...range(30, n).map(withPr)] });
    const top = box.locator(".pane-slot .pr-new");
    await update(2, 1);
    await expect(top).toBeVisible();
    await top.focus();
    await update(3, 10);
    await expect(box.locator(".pr-pane > .pr-new")).toHaveText("10 new");
    await expect(box.locator(".pr-new")).toBeFocused();
    await expect(box.locator(".pr-new")).toBeInViewport({ ratio: 1 });
    await update(4, 1);
    await expect(top).toHaveText("1 new");
    await expect(top).toBeFocused();
  });

  for (const p of panes) {
    test(`keeps ${p.name}'s Maximize button in view when Show 20 new appears in its title bar`, async ({ page }) => {
      await page.setViewportSize({ width: 975, height: 900 });
      const first = { ...boardState(), tree: [p.item(10), p.item(11)] };
      const emit = await liveStream(page, first);
      await serveBoard(page, first);
      await page.goto("./");
      const box = pane(page, p.id);
      const max = page.getByRole("button", { name: `Maximize ${p.name}` });
      await ready(page, box, p.row);
      if (p.id === "issues") await page.getByRole("separator", { name: "Resize Issues in progress and PRs in progress" }).press("Shift+ArrowRight");
      await expect(box.locator(`.pane-slot ${p.seg}`)).toHaveCount(3);
      await frames(page);
      const controls = box.locator(".pane-bar button:not(.pr-new, .ix-new)");
      const before = await boxes(controls);
      await box.locator(p.row).first().hover();
      await emit({ ...first, rev: 2, tree: [p.item(10), p.item(11), ...range(30, 20).map(p.item)] });
      const news = box.locator(".pane-slot").getByRole("button", { name: `Show 20 new in ${p.name}` });
      await expect(news).toBeVisible();
      await frames(page);
      const edge = await box.boundingBox();
      const after = await max.boundingBox();
      expect(await boxes(controls)).toEqual(before);
      expect(after!.x + after!.width).toBeLessThanOrEqual(edge!.x + edge!.width);
      if (p.id === "prs") {
        await news.click();
        await expect(box.getByRole("button", { name: "All, 22 pull requests" })).toBeVisible();
      }
    });

    test(`keeps ${p.name}'s filter buttons still when Show N new appears in a narrow window`, async ({ page }) => {
      await page.setViewportSize({ width: 390, height: 844 });
      const first = { ...boardState(), tree: [p.item(10), p.item(11)] };
      const emit = await liveStream(page, first);
      await serveBoard(page, first);
      await page.goto("./");
      await phoneSection(page, p.tab);
      const box = pane(page, p.id);
      await ready(page, box, p.row);
      await box.locator(p.row).first().hover();
      await expect(box.locator(p.seg)).toHaveCount(3);
      const before = await boxes(box.locator(p.seg));
      await emit({ ...first, rev: 2, tree: [p.item(10), p.item(11), p.item(12)] });
      await expect(box.getByRole("button", { name: `Show 1 new in ${p.name}` })).toBeVisible();
      await frames(page);
      expect(await boxes(box.locator(p.seg))).toEqual(before);
    });

    test(`keeps the rows below a retitled row still while ${p.name} holds, then wraps the new title`, async ({ page }) => {
      await page.setViewportSize({ width: 390, height: 844 });
      const long = "A much longer title that a live update gives this row so that it wraps onto a second line";
      const first = { ...boardState(), tree: [p.item(10), p.item(11), p.item(12)] };
      const emit = await liveStream(page, first);
      await serveBoard(page, first);
      await page.goto("./");
      await phoneSection(page, p.tab);
      const box = pane(page, p.id);
      await ready(page, box, p.row);
      const rows = box.locator(p.line);
      await expect(rows).toHaveCount(3);
      const top = rows.nth(0);
      const below = rows.nth(1);
      const last = rows.nth(2);
      await expect(top.locator(p.title)).toHaveText("Ticket 10");
      const was = (await top.boundingBox())!.height;
      await last.hover();
      await frames(page);
      const before = await boxes(rows);
      await emit({ ...first, rev: 2, tree: first.tree.map((row, i) => i === 0 ? { ...row, title: long } : row) });
      await expect(top.locator(p.title)).toHaveText(long);
      await frames(page);
      expect(await boxes(rows)).toEqual(before);
      await page.mouse.move(0, 0);
      await expect.poll(async () => (await top.boundingBox())!.height, { timeout: 9000 }).toBeGreaterThan(was + 10);
      await expect(top.locator(p.title)).toHaveText(long);
      expect((await below.boundingBox())!.y).toBeGreaterThan(before[1]!.y + 10);
    });
  }

  test("a held Issues in progress row still grows when its own story button is used", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const workers = Array.from({ length: 8 }, (_, n) => ({ thread: `w-${n}`, label: `widgets#10 PR ${n + 1}/8`, link: null, status: "running", done: false, upAt: ago(5) }));
    const first = { ...boardState(), tree: [{ ...ticket(10), workers }, ticket(11)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    await phoneSection(page, /^Issues/);
    const box = pane(page, "issues");
    await ready(page, box, ".ix-row");
    const row = box.locator('.ix-row[data-key="th-10"]');
    const was = (await row.boundingBox())!.height;
    await row.locator(".ix-age").hover();
    await emit({ ...first, rev: 2, tree: [{ ...ticket(10), workers, title: "A retitled ticket" }, ticket(11), ticket(12)] });
    await expect(box.getByRole("button", { name: "Show 1 new in Issues in progress" })).toBeVisible();
    await expect(row).toHaveAttribute("data-pinned", "");
    await unfold(row);
    await expect(row.locator(".ix-w:visible")).toHaveCount(8);
    await expect(row.getByRole("button", { name: "Fold widgets#10" })).toBeVisible();
    await expect.poll(async () => (await row.boundingBox())!.height).toBeGreaterThan(was + 10);
    await frames(page);
    const grown = await boxes(box.locator(".ix-row"));
    const long = "A much longer title that a live update gives this row so that it wraps onto a second line";
    await emit({ ...first, rev: 3, tree: [{ ...ticket(10), workers, title: long }, ticket(11), ticket(12)] });
    await expect(row.locator(".ix-t")).toHaveText(long);
    await frames(page);
    expect(await boxes(box.locator(".ix-row"))).toEqual(grown);
    await expect(box.locator('.ix-row[data-key="th-12"]')).toHaveCount(0);
  });

  test("a held Issues in progress row keeps the height its own story button gave it against an update in the same moment", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const workers = Array.from({ length: 8 }, (_, n) => ({ thread: `w-${n}`, label: `widgets#10 PR ${n + 1}/8`, link: null, status: "running", done: false, upAt: ago(5) }));
    const first = { ...boardState(), tree: [{ ...ticket(10), workers }, ticket(11)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    await phoneSection(page, /^Issues/);
    const box = pane(page, "issues");
    await ready(page, box, ".ix-row");
    const row = box.locator('.ix-row[data-key="th-10"]');
    const was = (await row.boundingBox())!.height;
    await row.locator(".ix-age").hover();
    await emit({ ...first, rev: 2, tree: [{ ...ticket(10), workers }, ticket(11), ticket(12)] });
    await expect(box.getByRole("button", { name: "Show 1 new in Issues in progress" })).toBeVisible();
    const long = "A much longer title that a live update gives this row so that it wraps onto a second line";
    const next = JSON.stringify({ ...first, rev: 3, tree: [{ ...ticket(10), workers, title: long }, ticket(11), ticket(12)] });
    await page.emulateMedia({ reducedMotion: "reduce" });
    const grown = await page.evaluate(async (data) => {
      document.querySelector<HTMLElement>('[data-pane="issues"] .ix-row[data-key="th-10"] .ix-open')!.click();
      await new Promise<void>((done) => queueMicrotask(done));
      const shown = [...document.querySelectorAll('[data-pane="issues"] .ix-row')].map((el) => {
        const r = el.getBoundingClientRect();
        return { x: r.x, y: r.y, width: r.width, height: r.height };
      });
      const streams = (window as unknown as { __streams?: EventTarget[] }).__streams ?? [];
      streams[streams.length - 1]?.dispatchEvent(new MessageEvent("state", { data }));
      return shown;
    }, next);
    expect(grown[0]!.height).toBeGreaterThan(was + 10);
    await expect(row.locator(".ix-t")).toHaveText(long);
    await frames(page);
    expect(await boxes(box.locator(".ix-row"))).toEqual(grown);
  });

  test("a held Issues in progress row shows a control a live update added once keyboard focus reaches it", async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 844 });
    const workers = (n: number) => Array.from({ length: n }, (_, i) => ({ thread: `w-${i}`, label: `widgets#10 PR ${i + 1}/${n}`, link: null, status: "running", done: false, upAt: ago(5) }));
    const first = { ...boardState(), tree: [{ ...ticket(10), workers: workers(0) }, ticket(11)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    await phoneSection(page, /^Issues/);
    const box = pane(page, "issues");
    await ready(page, box, ".ix-row");
    const row = box.locator('.ix-row[data-key="th-10"]');
    await unfold(row);
    await box.locator('.ix-row[data-key="th-11"] .ix-age').hover();
    await emit({ ...first, rev: 2, tree: [{ ...ticket(10), workers: workers(8) }, ticket(11), ticket(12)] });
    await expect(box.getByRole("button", { name: "Show 1 new in Issues in progress" })).toBeVisible();
    const control = row.locator('[data-worker="w-7"] .ix-wi');
    await expect(control).toHaveCount(1);
    await frames(page);
    const held = (await row.boundingBox())!;
    const cut = (await control.boundingBox())!;
    expect(cut.y + cut.height).toBeGreaterThan(held.y + held.height);
    await control.focus();
    await frames(page);
    const open = (await row.boundingBox())!;
    const ctl = (await control.boundingBox())!;
    expect(ctl.y + ctl.height).toBeLessThanOrEqual(open.y + open.height);
    await expect(control).toBeFocused();
    await expect(box.locator('.ix-row[data-key="th-12"]')).toHaveCount(0);
  });

  test("a held Issues in progress row keeps its focused control in view when a live update pushes it past the row's edge", async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 844 });
    const workers = Array.from({ length: 8 }, (_, i) => ({ thread: `w-${i}`, label: `widgets#10 PR ${i + 1}/8`, link: null, status: "running", done: false, upAt: ago(5) }));
    const first = { ...boardState(), tree: [{ ...ticket(10), workers }, ticket(11)] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    await phoneSection(page, /^Issues/);
    const box = pane(page, "issues");
    await ready(page, box, ".ix-row");
    const row = box.locator('.ix-row[data-key="th-10"]');
    await unfold(row);
    const control = row.locator(".ix-inspect");
    await page.mouse.move(0, 0);
    await control.focus();
    await emit({ ...first, rev: 2, tree: [{ ...ticket(10), workers }, ticket(11), ticket(12)] });
    await expect(box.getByRole("button", { name: "Show 1 new in Issues in progress" })).toBeVisible();
    await frames(page);
    const failed = workers.map((w, i) => (i === 7 ? { ...w, status: "failed", label: "widgets#10 PR 8/8 with a much longer worker label" } : w));
    await emit({ ...first, rev: 3, tree: [{ ...ticket(10), workers: failed }, ticket(11), ticket(12)] });
    await expect(row.locator(".ix-ws")).toContainText("much longer worker label");
    await frames(page);
    const shown = (await row.boundingBox())!;
    const ctl = (await control.boundingBox())!;
    expect(ctl.y + ctl.height).toBeLessThanOrEqual(shown.y + shown.height);
    await expect(control).toBeFocused();
    await expect(box.locator('.ix-row[data-key="th-12"]')).toHaveCount(0);
  });

  test("a held Issues in progress row that grows for its focused control keeps that control inside the list", async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 720 });
    const workers = Array.from({ length: 8 }, (_, i) => ({ thread: `w-${i}`, label: `widgets#15 PR ${i + 1}/8`, link: null, status: "running", done: false, upAt: ago(5) }));
    const tree = Array.from({ length: 20 }, (_, i) => (i === 5 ? { ...ticket(i + 10), workers } : ticket(i + 10)));
    const first = { ...boardState(), tree };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    await phoneSection(page, /^Issues/);
    const box = pane(page, "issues");
    await ready(page, box, ".ix-row");
    const row = box.locator('.ix-row[data-key="th-15"]');
    await unfold(row);
    const control = row.locator(".ix-inspect");
    await page.mouse.move(0, 0);
    await control.focus();
    const list = box.locator(".ix-list");
    await control.evaluate((b) => {
      const l = b.closest<HTMLElement>(".ix-list")!;
      l.scrollTop += b.getBoundingClientRect().bottom - l.getBoundingClientRect().bottom + 3;
    });
    await emit({ ...first, rev: 2, tree: [...tree, ticket(50)] });
    await expect(row).toHaveAttribute("data-pinned", "");
    const failed = workers.map((w, i) => (i === 7 ? { ...w, status: "failed", label: "widgets#15 PR 8/8 with a much longer worker label" } : w));
    await emit({ ...first, rev: 3, tree: [...tree.map((t, i) => (i === 5 ? { ...t, workers: failed } : t)), ticket(50)] });
    await expect(row.locator(".ix-ws")).toContainText("much longer worker label");
    await frames(page);
    const ctl = (await control.boundingBox())!;
    const edge = (await list.boundingBox())!;
    expect(ctl.y + ctl.height).toBeLessThanOrEqual(edge.y + edge.height);
    await expect(control).toBeFocused();
    await expect(box.locator('.ix-row[data-key="th-50"]')).toHaveCount(0);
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
      const failed = { ...ticket(10), status: "failed", last: { kind: "note", head: "The build failed on a missing file.", iso: ago(10), at: "" } };
      const first = { ...boardState([c0, ...rest.slice(0, 13)]), tree: [failed] };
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
      await expect(row.locator(".ix-cause")).toBeVisible();
      await expect(body).toHaveAttribute("data-room", /\d+/);
      await frames(page, 15);
      const room = await body.getAttribute("data-room");
      const card = needs.locator('article[data-card="c0"]');
      if (left === "focus") await card.focus();
      else await card.locator(".nc-act").first().hover();
      await blurWindow(page);
      await emit({ ...first, rev: 2, cards: [c0, ...rest.slice(13)], tree: [ticket(10)] });
      await expect(row.locator(".ix-cause")).toHaveCount(0);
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
    await expect(needs.locator(".nc-gone")).toHaveText(["c0 resolved", "c1 resolved"]);
    await frames(page);
    expect(await top(page, "prs")).toBe(before);
    await expect(needs.locator(".all-clear")).toHaveCount(0);
    await expect(control).toBeFocused();
    await control.blur();
    await expect(needs.locator(".all-clear")).toBeVisible();
    expect(await top(page, "prs")).toBeLessThan(before - 100);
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

test.describe("Initiatives holds still while it is in use", () => {
  test.skip(({ isMobile }) => isMobile, "the phone shows one pane at a time and has no hover");

  type Tree = { thread: string; workers: { status: string }[] }[];
  const healed = (state: ReturnType<typeof evidenceBoard>) => ({
    ...state,
    rev: 2,
    tree: (state.tree as Tree).map((t) => (t.thread === "th-themes-120" ? { ...t, workers: t.workers.map((w) => ({ ...w, status: "running" })) } : t)),
  });
  const ledger = { ...ticket(7), thread: "th-ledger-7", label: "ledger#7", issue: "acme/ledger#7", repo: "acme/ledger", activeSlots: 1 };

  async function box(page: Page, sel: string) {
    const b = await pane(page, "initiatives").locator(sel).boundingBox();
    if (!b) throw new Error(`${sel} not laid out`);
    return { x: Math.round(b.x), y: Math.round(b.y) };
  }

  test("keeps Inspect under a resting pointer when the row above it clears, then lands the change", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    const go = '[data-inv="silent:repo:acme/atlas"] .ini-inv-go';
    await expect(ini.locator(".ini-inv-row")).toHaveCount(3);
    await ini.locator(go).hover();
    await frames(page);
    const before = await box(page, go);
    await emit(healed(first));
    await expect(ini.locator(".ini-gone .ini-gone-t")).toHaveText("themes#120 PR 1/1 no longer needs investigation");
    await expect(ini.locator(".ini-gone")).toHaveCSS("outline-style", "dashed");
    await expect(ini.locator(".ini-inv-n")).toHaveText("2");
    await frames(page);
    expect(await box(page, go)).toEqual(before);
    await page.mouse.move(0, 0);
    await expect(ini.locator(".ini-gone")).toHaveCount(0);
    await expect(ini.locator('[data-inv="failed:th-themes-120"]')).toHaveCount(0);
    expect((await box(page, go)).y).toBeLessThan(before.y);
  });

  test("keeps holding while the pointer moves from one row to another", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    await expect(ini.locator(".ini-inv-row")).toHaveCount(3);
    await ini.locator('[data-inv="silent:repo:acme/atlas"] .ini-inv-go').hover();
    await ini.locator(".ini-inv-row").first().hover();
    expect(await ini.locator(".pane-body").evaluate((el) => el.scrollTop)).toBe(0);
    await page.waitForTimeout(1500);
    await emit(healed(first));
    await expect(ini.locator(".ini-gone .ini-gone-t")).toHaveText("themes#120 PR 1/1 no longer needs investigation");
  });

  test("lets go of the pointer and focus left in it when the window loses focus, and holds again once the pointer moves", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    const go = '[data-inv="silent:repo:acme/atlas"] .ini-inv-go';
    await expect(ini.locator(".ini-inv-row")).toHaveCount(3);
    await ini.locator(go).hover();
    await ini.locator(go).focus();
    await blurWindow(page);
    const next = healed(first);
    await emit(next);
    await expect(ini.locator('[data-inv="failed:th-themes-120"]')).toHaveCount(0);
    await expect(ini.locator(".ini-gone")).toHaveCount(0);
    const at = (await ini.locator(go).boundingBox())!;
    await page.mouse.move(at.x + at.width / 2 + 3, at.y + at.height / 2);
    await emit({ ...next, rev: 3, tree: [...(next.tree as unknown[]), ledger] });
    await expect(ini.getByRole("button", { name: /^Show 1 new/ })).toBeVisible();
  });

  test("keeps the focused initiative row still while rows leave and arrive, then lands them together", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    await ini.getByRole("button", { name: "Maximize Initiatives" }).click();
    await page.mouse.move(0, 0);
    const go = ini.getByRole("button", { name: "Inspect acme/atlas", exact: true });
    await go.focus();
    await frames(page);
    const sel = 'tr[data-init="repo:acme/atlas"] .ini-go';
    const before = await box(page, sel);
    const rest = (first.tree as Tree).filter((t) => !t.thread.startsWith("th-themes-"));
    await emit({ ...first, rev: 2, tree: [...rest, ledger] });
    await expect(ini.locator("tr.ini-gone")).toHaveText("acme/themes is no longer active");
    await expect(page.getByRole("button", { name: "Show 1 new in Initiatives" })).toBeVisible();
    await expect(ini.locator('tr[data-init="repo:acme/ledger"]')).toHaveCount(0);
    await frames(page);
    expect(await box(page, sel)).toEqual(before);
    await expect(go).toBeFocused();
    await go.blur();
    await expect(ini.locator('tr[data-init="repo:acme/ledger"]')).toHaveCount(1);
    await expect(ini.locator(".ini-gone")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Show 1 new in Initiatives" })).toHaveCount(0);
    expect((await box(page, sel)).y).toBeLessThan(before.y);
  });

  test("sizes a leaving row's line from its height at the update, after a reflow with no render", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    await ini.getByRole("button", { name: "Maximize Initiatives" }).click();
    await page.mouse.move(0, 0);
    const go = ini.getByRole("button", { name: "Inspect acme/atlas", exact: true });
    await go.focus();
    await frames(page);
    const themes = ini.locator('tr[data-init="repo:acme/themes"]');
    const short = (await themes.boundingBox())!.height;
    await page.evaluate(() => document.styleSheets[0]!.insertRule('tr[data-init="repo:acme/themes"] { padding-bottom: 63px !important }'));
    await expect.poll(async () => (await themes.boundingBox())!.height).toBeGreaterThan(short + 50);
    const tall = (await themes.boundingBox())!.height;
    const sel = 'tr[data-init="repo:acme/atlas"] .ini-go';
    const before = await box(page, sel);
    const rest = (first.tree as Tree).filter((t) => !t.thread.startsWith("th-themes-"));
    await emit({ ...first, rev: 2, tree: rest });
    await expect(ini.locator("tr.ini-gone")).toHaveText("acme/themes is no longer active");
    await frames(page);
    expect(Math.round((await ini.locator("tr.ini-gone").boundingBox())!.height)).toBe(Math.round(tall));
    expect(await box(page, sel)).toEqual(before);
  });

  test("holds while its list is scrolled a little from the top", async ({ page }) => {
    await page.clock.install();
    await page.setViewportSize({ width: 1440, height: 900 });
    const base = evidenceBoard();
    const more = Array.from({ length: 8 }, (_, i) => ({
      ...ticket(300 + i), label: `service-${i}#1`, issue: `acme/service-${i}#1`, repo: `acme/service-${i}`,
    }));
    const first = { ...base, tree: [...(base.tree as Tree), ...more] };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    await expect(ini.locator(".ini-inv-row")).toHaveCount(3);
    await page.mouse.move(0, 0);
    const body = ini.locator(".pane-body");
    expect(await body.evaluate((el) => el.scrollHeight - el.clientHeight)).toBeGreaterThan(20);
    await body.evaluate((el) => {
      el.scrollTop = 6;
    });
    await frames(page);
    await page.clock.runFor(6500);
    await emit({ ...first, rev: 2, tree: [...(first.tree as Tree), ledger] });
    const news = page.getByRole("button", { name: "Show 1 new in Initiatives" });
    await expect(news).toBeVisible();
    await expect(ini.locator('tr[data-init="repo:acme/ledger"]')).toHaveCount(0);
    await news.click();
    await expect(ini.locator('tr[data-init="repo:acme/ledger"]')).toHaveCount(1);
  });

  test("keeps focus on the line left by a focused initiative that goes", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    await ini.getByRole("button", { name: "Maximize Initiatives" }).click();
    await page.mouse.move(0, 0);
    await ini.getByRole("button", { name: "Inspect acme/themes", exact: true }).focus();
    const rest = (first.tree as Tree).filter((t) => !t.thread.startsWith("th-themes-"));
    await emit({ ...first, rev: 2, tree: rest });
    await expect(ini.locator("tr.ini-gone")).toBeFocused();
    await frames(page, 70);
    await expect(ini.locator("tr.ini-gone")).toBeFocused();
  });

  test("keeps a focused row still while the row above it grows", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    await ini.getByRole("button", { name: "Maximize Initiatives" }).click();
    await page.mouse.move(0, 0);
    const go = ini.getByRole("button", { name: "Inspect acme/atlas", exact: true });
    await go.focus();
    await frames(page);
    const sel = 'tr[data-init="repo:acme/atlas"] .ini-go';
    const before = await box(page, sel);
    const more = [122, 123, 124, 125, 126, 127].map((n) => ({ ...ticket(n), thread: `th-themes-${n}`, label: `themes#${n}`, issue: `acme/themes#${n}`, repo: "acme/themes", activeSlots: 1 }));
    await emit({ ...first, rev: 2, tree: [...(first.tree as Tree), ...more] });
    await frames(page, 20);
    expect(await box(page, sel)).toEqual(before);
    await expect(ini.locator('tr[data-init="repo:acme/themes"] .ini-key')).toHaveCount(2);
    await go.blur();
    await expect(ini.locator('tr[data-init="repo:acme/themes"] .ini-key')).toHaveCount(8);
  });

  test("shows a failed worker swapped for another as a gone line and one new", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    const go = '[data-inv="silent:repo:acme/atlas"] .ini-inv-go';
    await ini.locator(go).hover();
    await frames(page);
    const before = await box(page, go);
    const tree = (first.tree as Tree).map((t) =>
      t.thread === "th-themes-120" ? { ...t, workers: t.workers.map((w) => ({ ...w, thread: "w-122", label: "themes#120 PR 2/2" })) } : t,
    );
    await emit({ ...first, rev: 2, tree });
    await expect(ini.locator(".ini-gone .ini-gone-t")).toHaveText("themes#120 PR 1/1 no longer needs investigation");
    await expect(page.getByRole("button", { name: "Show 1 new in Initiatives" })).toBeVisible();
    await expect(ini.locator('[data-inv="failed:th-themes-120"]')).toHaveCount(0);
    await frames(page);
    expect(await box(page, go)).toEqual(before);
    await page.mouse.move(0, 0);
    await expect(ini.locator(".ini-gone")).toHaveCount(0);
    await expect(ini.locator('[data-inv="failed:th-themes-120"]')).toContainText("themes#120 PR 2/2");
  });

  test("keeps the ask under a resting pointer when the ask beside it resolves", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const c6 = ASKS_BY_COUNT[6].find((c) => (c as { id: string }).id === "c6") as Record<string, unknown>;
    const c7 = { ...c6, id: "c7", label: "atlas#348", ticket: "th-atlas-348", handle: "m-c7", token: "tok-c7", text: "Trace through closed issues?" };
    const first = evidenceBoard([c6, c7]);
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    await ini.getByRole("button", { name: "Maximize Initiatives" }).click();
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    const asks = ini.locator('tr[data-init="repo:acme/atlas"] .ini-ask');
    await expect(asks).toHaveCount(2);
    const [lead, next] = await asks.evaluateAll((els) => els.map((e) => e.getAttribute("data-ask")));
    await asks.first().hover();
    await frames(page);
    const before = await box(page, 'tr[data-init="repo:acme/atlas"] .ini-ask >> nth=0');
    await emit(evidenceBoard([c6, c7].filter((c) => c.id !== lead)));
    await frames(page, 20);
    expect(await box(page, 'tr[data-init="repo:acme/atlas"] .ini-ask >> nth=0')).toEqual(before);
    await expect(asks.first()).toHaveAttribute("data-ask", lead!);
    await page.mouse.move(0, 0);
    await expect(asks).toHaveCount(1);
    await expect(asks.first()).toHaveAttribute("data-ask", next!);
  });

  test("holds while focus is in the pane's title bar", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    const go = '[data-inv="silent:repo:acme/atlas"] .ini-inv-go';
    await expect(ini.locator(".ini-inv-row")).toHaveCount(3);
    await page.mouse.move(0, 0);
    await ini.getByRole("button", { name: "Maximize Initiatives" }).focus();
    await frames(page);
    const before = await box(page, go);
    await emit(healed(first));
    await expect(ini.locator(".ini-gone")).toHaveCount(1);
    await frames(page, 70);
    expect(await box(page, go)).toEqual(before);
  });

  test("holds while the pointer rests on the pane's title bar", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    const go = '[data-inv="silent:repo:acme/atlas"] .ini-inv-go';
    await expect(ini.locator(".ini-inv-row")).toHaveCount(3);
    await ini.locator(".pane-title").hover();
    await frames(page);
    const before = await box(page, go);
    await emit(healed(first));
    await expect(ini.locator(".ini-gone")).toHaveCount(1);
    await frames(page, 70);
    expect(await box(page, go)).toEqual(before);
  });

  test("puts focus back on a focused initiative that leaves and returns", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    await ini.getByRole("button", { name: "Maximize Initiatives" }).click();
    await page.mouse.move(0, 0);
    const go = ini.getByRole("button", { name: "Inspect acme/themes", exact: true });
    await go.focus();
    const rest = (first.tree as Tree).filter((t) => !t.thread.startsWith("th-themes-"));
    await emit({ ...first, rev: 2, tree: rest });
    await expect(ini.locator("tr.ini-gone")).toBeFocused();
    await emit({ ...first, rev: 3 });
    await expect(go).toBeFocused();
    await expect(ini.locator("tr.ini-gone")).toHaveCount(0);
  });

  test("holds while the inspector a row click opened has focus", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    await ini.getByRole("button", { name: "Maximize Initiatives" }).click();
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await ini.locator('tr[data-init="repo:acme/atlas"] .ini-name').click();
    await expect(page.getByRole("dialog")).toBeVisible();
    await page.mouse.move(0, 0);
    await frames(page);
    const sel = 'tr[data-init="repo:acme/atlas"] .ini-go';
    const before = await box(page, sel);
    const rest = (first.tree as Tree).filter((t) => !t.thread.startsWith("th-themes-"));
    await emit({ ...first, rev: 2, tree: rest });
    await expect(ini.locator("tr.ini-gone")).toHaveCount(1);
    await frames(page, 70);
    expect(await box(page, sel)).toEqual(before);
  });

  test("keeps a focused Show N new in a title bar that fills, then moves it under the rows once focus leaves it", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard([]);
    const themes = (first.tree as Tree).filter((t) => t.thread === "th-themes-120").map((t) => ({ ...t, workers: [] }));
    const base = { ...first, tree: themes };
    const emit = await liveStream(page, base);
    await serveBoard(page, base);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    const max = ini.getByRole("button", { name: "Maximize Initiatives" });
    await max.focus();
    await slot(page, "initiatives", 295);
    await emit({ ...base, rev: 2, tree: [...themes, ledger] });
    const news = page.getByRole("button", { name: "Show 1 new in Initiatives" });
    await expect(ini.locator(".pane-slot > .ini-new")).toHaveCount(1);
    await news.focus();
    await emit({ ...base, rev: 3, cards: [BLOCKER], tree: [...themes, ledger] });
    await expect(ini.locator(".pane-signal-word")).toBeVisible();
    await frames(page, 10);
    await expect(news).toBeFocused();
    await expect(ini.locator(".pane-slot > .ini-new")).toHaveCount(1);
    await max.focus();
    await expect(ini.locator(".ini-pane > .ini-new")).toHaveCount(1);
  });

  test("Show N new lands held rows at once and focuses the first", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const first = evidenceBoard();
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const ini = pane(page, "initiatives");
    await ini.getByRole("button", { name: "Maximize Initiatives" }).click();
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await ini.locator('tr[data-init="repo:acme/atlas"] .ini-go').hover();
    await emit({ ...first, rev: 2, tree: [...(first.tree as Tree), ledger] });
    const news = page.getByRole("button", { name: "Show 1 new in Initiatives" });
    await expect(news).toBeVisible();
    await news.click();
    await expect(ini.getByRole("button", { name: "Inspect acme/ledger", exact: true })).toBeFocused();
  });
});

test("keeps the focused Needs you strip in its title bar as the count grows", async ({ page, isMobile }) => {
  test.skip(isMobile, "the phone keeps the strip above the cards");
  const first = boardState(gateCards(8));
  const emit = await liveStream(page, first);
  await serveBoard(page, first);
  await page.goto("./");
  const needs = pane(page, "needs");
  await slot(page, "needs", 562);
  await needs.locator("article.nc").first().hover();
  await emit({ ...first, rev: 2, cards: gateCards(9) });
  const news = needs.locator(".pane-slot .nc-new");
  await news.focus();
  const before = await needs.locator("article.nc").first().boundingBox();
  await emit({ ...first, rev: 3, cards: gateCards(10) });
  await expect(needs.locator(".pane-count")).toHaveText("10");
  await frames(page);
  await expect(news).toBeFocused();
  expect(await needs.locator("article.nc").first().boundingBox()).toEqual(before);
});
