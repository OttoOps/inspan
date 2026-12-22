import { expect, test, type Page } from "@playwright/test";
import { boardState, gateCards, liveStream, pane, phoneSection, serveBoard, slot, watchCsp } from "./board";
import { BLOCKER, evidenceBoard } from "./evidence";

test.use({ launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] } });
test.skip(({ isMobile }) => isMobile, "the phone shows one pane at a time and has no hover");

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

type Tree = { thread: string; workers: { status: string }[] }[];
const at = new Date().toISOString();
const ledger = { thread: "th-ledger-7", label: "ledger#7", issue: "acme/ledger#7", repo: "acme/ledger", title: "Ticket 7", status: "running", done: false, workers: [], upAt: at, lastProgressAt: at, activeSlots: 1 };

async function frames(page: Page, n: number) {
  await page.evaluate((count) => new Promise<void>((done) => {
    let left = count;
    const tick = () => (--left <= 0 ? done() : requestAnimationFrame(tick));
    requestAnimationFrame(tick);
  }), n);
}

test("keeps Inspect still when Show N new moves under rows that just fit", async ({ page }) => {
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
  await ini.evaluate((el: HTMLElement) => {
    const body = el.querySelector<HTMLElement>(".pane-body")!;
    const style = getComputedStyle(body);
    const pad = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
    const bar = el.querySelector<HTMLElement>(".pane-bar")!.getBoundingClientRect().height;
    const rows = body.querySelector<HTMLElement>(".ini-pane")!.getBoundingClientRect().height;
    el.style.height = `${Math.ceil(bar + rows + pad + 3)}px`;
  });
  await frames(page, 10);
  const go = ini.getByRole("button", { name: "Inspect acme/themes", exact: true });
  const before = await go.boundingBox();
  await max.focus();
  await expect(ini.locator(".ini-pane > .ini-new")).toHaveCount(1);
  await frames(page, 10);
  expect(await go.boundingBox()).toEqual(before);
});

const item = (n: number) => ({
  ...ledger, thread: `th-${n}`, issue: `acme/ledger#${n}`, label: `ledger#${n}`,
  pr: { url: `https://github.com/acme/ledger/pull/${n}`, number: n, state: "open", verdict: "review" },
});

test("the scrollbar below held PRs leaves the filters still", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 340 });
  const first = { ...boardState(), tree: [item(10), item(11)] };
  const emit = await liveStream(page, first);
  await serveBoard(page, first);
  await page.goto("./");
  await phoneSection(page, /^PRs/);
  const box = pane(page, "prs");
  const overflow = () => box.locator(".pane-body").evaluate((el) => el.scrollHeight > el.clientHeight);
  const spare = await box.locator(".pane-body").evaluate((el) => {
    const bottom = el.querySelector(".pr-pane")!.getBoundingClientRect().bottom;
    return Math.floor(el.getBoundingClientRect().bottom - bottom - parseFloat(getComputedStyle(el).paddingBottom));
  });
  await page.setViewportSize({ width: 390, height: 340 - spare + 3 });
  await frames(page, 5);
  const filters = () => box.locator(".pr-seg-btn").evaluateAll((els) => els.map((el) => el.getBoundingClientRect().toJSON()));
  await box.locator(".pr-row").first().hover();
  await frames(page, 5);
  expect(await overflow()).toBe(false);
  const before = await filters();
  await emit({ ...first, rev: 2, tree: [...first.tree, item(12)] });
  await expect(box.locator(".pr-new")).toHaveCount(1);
  await frames(page, 5);
  expect(await overflow()).toBe(true);
  expect(await filters()).toEqual(before);
});

for (const id of ["prs", "issues"]) {
  test(`keeps the last held row in view when the ${id} list just fits`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 560 });
    const first = { ...boardState(), tree: Array.from({ length: 6 }, (_, i) => item(i + 10)) };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    await phoneSection(page, id === "prs" ? /^PRs/ : /^Issues/);
    const box = pane(page, id);
    const head = box.locator(".ix-hd").first();
    if (id === "issues" && (await head.getAttribute("aria-expanded")) === "false") await head.click();
    const list = box.locator(".pr-list, .ix-list");
    const row = list.locator(".pr-row, .ix-row").last();
    await expect(row).toBeVisible();
    await frames(page, 5);
    const overflow = await list.evaluate((el) => el.scrollHeight - el.clientHeight);
    await page.setViewportSize({ width: 390, height: 560 + overflow + 3 });
    await frames(page, 5);
    expect(await list.evaluate((el) => el.clientHeight >= el.scrollHeight)).toBe(true);
    await row.hover();
    await expect(row).toBeInViewport({ ratio: 1 });
    const before = await row.boundingBox();
    await emit({ ...first, rev: 2, tree: [...first.tree, item(99)] });
    await expect(box.locator(".pr-new, .ix-new")).toBeVisible();
    await frames(page, 5);
    await expect(row).toBeInViewport({ ratio: 1 });
    expect(await row.boundingBox()).toEqual(before);
  });
}

test("keeps a retitled row's height while Issues in progress holds and its scrollbar goes away", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 850 });
  const issue = (n: number) => ({ thread: `th-${n}`, label: `widgets#${n}`, issue: `acme/widgets#${n}`, repo: "acme/widgets", title: `Ticket ${n}`, status: "running", done: false, workers: [], upAt: at, lastProgressAt: at });
  const workers = Array.from({ length: 8 }, (_, i) => ({ thread: `w-${i}`, label: `widgets#11 PR ${i + 1}/8`, link: null, status: "running", done: false, upAt: at }));
  const tree = [issue(10), { ...issue(11), workers }, issue(12), issue(13)];
  const first = { ...boardState(), tree };
  const emit = await liveStream(page, first);
  await serveBoard(page, first);
  await page.goto("./");
  await phoneSection(page, /^Issues/);
  const box = pane(page, "issues");
  const head = box.locator(".ix-hd").first();
  await expect(head).toBeVisible();
  if ((await head.getAttribute("aria-expanded")) === "false") await head.click();
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  const top = box.locator('.ix-row[data-key="th-10"]');
  const below = box.locator('.ix-row[data-key="th-11"]');
  await below.locator(".ix-open").click();
  await below.locator(".story").evaluate((el) => Promise.all(el.getAnimations({ subtree: true }).map((a) => a.finished)));
  await expect(top).toBeVisible();
  const list = box.locator(".ix-list");
  const geom = () => list.evaluate((el: HTMLElement) => ({ w: el.clientWidth, h: el.clientHeight, sh: el.scrollHeight }));
  let dims = await geom();
  for (let height = 900; height >= 500; height -= 5) {
    await page.setViewportSize({ width: 390, height });
    await frames(page, 2);
    dims = await geom();
    if (dims.h < dims.sh && dims.sh - dims.h < 15) break;
  }
  expect(dims.h).toBeLessThan(dims.sh);
  await below.locator(".ix-age").hover();
  const long = "A much longer title that a live update gives this row so that it wraps onto a second line";
  const retitled = [{ ...tree[0]!, title: long }, ...tree.slice(1)];
  await emit({ ...first, rev: 2, tree: retitled });
  await expect(top.locator(".ix-t")).toHaveText(long);
  await frames(page, 2);
  const before = await below.boundingBox();
  await emit({ ...first, rev: 3, tree: retitled.slice(0, 3) });
  await expect(box.locator(".ix-gone")).toHaveText("widgets#13 left the board");
  await frames(page, 2);
  expect((await geom()).w).toBeGreaterThan(dims.w);
  expect((await below.boundingBox())?.y).toBe(before?.y);
});

const LISTS = [
  { id: "issues", title: "Issues in progress", list: ".ix-list", row: ".ix-row", news: ".ix-new", focus: ".ix-t" },
  { id: "prs", title: "PRs in progress", list: ".pr-list", row: ".pr-row", news: ".pr-new", focus: ".pr-t" },
] as const;

function gap(list: Element): number {
  const body = list.closest(".pane-body")!;
  const pad = parseFloat(getComputedStyle(body).paddingBottom);
  return body.getBoundingClientRect().bottom - pad - list.getBoundingClientRect().bottom;
}

for (const l of LISTS) {
  test(`the ${l.id} list fills its pane with no held updates`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const first = { ...boardState(), tree: Array.from({ length: 18 }, (_, i) => item(i + 10)) };
    await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const list = pane(page, l.id).locator(l.list);
    const head = pane(page, l.id).locator(".ix-hd").first();
    if (l.id === "issues" && (await head.getAttribute("aria-expanded")) === "false") await head.click();
    await expect(list.locator(l.row).nth(6)).toBeVisible();
    await page.mouse.move(0, 0);
    await frames(page, 5);
    expect(await list.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
    expect(await list.evaluate(gap)).toBeLessThanOrEqual(1);
  });

  test(`held updates in the ${l.id} list show in its title bar without moving rows, scroll or focus`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const first = { ...boardState(), tree: Array.from({ length: 18 }, (_, i) => item(i + 10)) };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const box = pane(page, l.id);
    const list = box.locator(l.list);
    const head = box.locator(".ix-hd").first();
    if (l.id === "issues" && (await head.getAttribute("aria-expanded")) === "false") await head.click();
    await expect(list.locator(l.row).nth(6)).toBeVisible();
    await list.evaluate((el) => {
      el.scrollTop = 40;
    });
    const row = list.locator(l.row).nth(4);
    await row.locator(l.focus).first().focus();
    await row.hover();
    await frames(page, 5);
    const before = { row: await row.boundingBox(), list: await list.boundingBox(), top: await list.evaluate((el) => el.scrollTop) };
    expect(before.top).toBe(40);

    await emit({ ...first, rev: 2, tree: [item(99), ...first.tree] });
    const news = page.getByRole("button", { name: `Show 1 new in ${l.title}` });
    await expect(news).toBeVisible();
    await expect(box.locator(`.pane-slot ${l.news}`)).toHaveCount(1);
    await frames(page, 5);
    expect(await row.boundingBox()).toEqual(before.row);
    expect(await list.boundingBox()).toEqual(before.list);
    expect(await list.evaluate((el) => el.scrollTop)).toBe(40);
    await expect(row.locator(l.focus).first()).toBeFocused();
    expect(await list.evaluate(gap)).toBeLessThanOrEqual(1);

    await news.click();
    await expect(news).toHaveCount(0);
    await expect(list.locator(`${l.row}[data-key*="99"]`)).toHaveCount(1);
    await page.mouse.move(0, 0);
    await frames(page, 5);
    expect(await list.boundingBox()).toEqual(before.list);
    expect(await list.evaluate(gap)).toBeLessThanOrEqual(1);
  });
}

for (const l of LISTS) {
  test(`a held ${l.id} list keeps its height when a gate crowds the title bar at the fit threshold`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    const first = { ...boardState(), tree: Array.from({ length: 18 }, (_, i) => item(i + 10)) };
    const emit = await liveStream(page, first);
    await serveBoard(page, first);
    await page.goto("./");
    const box = pane(page, l.id);
    const list = box.locator(l.list);
    const head = box.locator(".ix-hd").first();
    if (l.id === "issues" && (await head.getAttribute("aria-expanded")) === "false") await head.click();
    const below = () => box.locator(".ix-pane, .pr-pane").evaluate((el) => el.hasAttribute("data-news-below"));
    await expect(list.locator(l.row).nth(4)).toBeVisible();
    await page.mouse.move(0, 0);
    let fits = Math.floor((await box.boundingBox())!.width);
    let tight = 200;
    const at = async (w: number) => {
      await slot(page, l.id, w);
      await frames(page, 3);
      return !(await below());
    };
    while (fits - tight > 1) {
      const mid = Math.floor((fits + tight) / 2);
      if (await at(mid)) fits = mid;
      else tight = mid;
    }
    expect(await at(fits)).toBe(true);
    await list.locator(l.row).nth(3).hover();
    await frames(page, 5);
    const before = await list.boundingBox();
    const gate = { ...gateCards(1)[0], ticket: "th-10", label: "ledger#10", text: "Merge https://github.com/acme/ledger/pull/10 at d4db97c?" };
    await emit({ ...first, rev: 2, cards: [gate], tree: [item(99), ...first.tree] });
    await expect(page.getByRole("button", { name: `Show 1 new in ${l.title}` })).toBeVisible();
    await expect(box.locator(".pane-bar")).toContainText(l.id === "prs" ? "1 merge gate" : "1 needs you");
    await frames(page, 5);
    expect(await list.boundingBox()).toEqual(before);
  });
}
