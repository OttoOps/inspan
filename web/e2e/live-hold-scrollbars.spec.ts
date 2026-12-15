import { expect, test, type Page } from "@playwright/test";
import { liveStream, pane, serveBoard, slot, watchCsp } from "./board";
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
