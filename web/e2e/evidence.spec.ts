import { expect, test, type Page } from "@playwright/test";
import { FakeLayouts, liveStream, pane, serveBoard, serveLayouts, watchCsp } from "./board";
import { ASKS_BY_COUNT, BLOCKER, evidenceBoard, TARGETS } from "./evidence";
import { setPrefs } from "./parity";

const SHOTS = process.env.EVIDENCE_SHOTS;

let violations: (() => Promise<string[]>) | null = null;

test.afterEach(async ({}, testInfo) => {
  if (!violations || testInfo.status === "skipped") return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

interface Open {
  width: number;
  height: number;
  state?: object;
  theme?: "dark" | "light";
  skin?: "dispatch" | "workspace";
  zoom?: number;
}

async function open(page: Page, { width, height, state = evidenceBoard(), theme = "dark", skin = "dispatch", zoom = 100 }: Open) {
  violations = await watchCsp(page);
  await page.setViewportSize({ width: Math.round((width * 100) / zoom), height: Math.round((height * 100) / zoom) });
  await setPrefs(page, theme, skin);
  await serveBoard(page, state);
  await serveLayouts(page, new FakeLayouts());
  await page.route(/\/api\/(message|cards)\//, (route) => route.fulfill({ status: 200, json: { body: "Checks are **green**.", message: "" } }));
  const emit = await liveStream(page, state);
  await page.goto("./");
  await expect(pane(page, "needs")).toBeVisible();
  await page.evaluate(() => document.fonts.ready);
  await page.mouse.move(0, 0);
  return emit;
}

async function shoot(page: Page, name: string) {
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/${name}.png`, scale: "css" });
}

interface Unread {
  id: string;
  missing: string[];
  scrolls: boolean;
  more: boolean;
}

async function unreadTargets(page: Page, scroll = false): Promise<Unread[]> {
  return pane(page, "needs").evaluate((root, { expected, scroll }) => {
    function readable(el: Element) {
      const range = document.createRange();
      const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      const words: string[] = [];
      for (let node = walk.nextNode(); node; node = walk.nextNode()) {
        if (!node.textContent?.trim()) continue;
        range.selectNodeContents(node);
        const rects = [...range.getClientRects()];
        const seen = rects.length > 0 && rects.every((r) => [r.left + 1, r.right - 1].every((x) => [r.top + 1, r.bottom - 1].every((y) => el.contains(document.elementFromPoint(x, y)))));
        if (seen && rects.every((r) => r.top >= 0 && r.bottom <= window.innerHeight)) words.push(node.textContent);
      }
      return words.join(" ").replace(/\s+/g, " ");
    }
    return expected.map(({ id, target, answers }) => {
      const tile = root.querySelector<HTMLElement>(`article.nc[data-card="${id}"]`);
      if (!tile) return { id, missing: ["tile"], scrolls: false, more: false };
      if (scroll) tile.scrollIntoView({ block: "nearest" });
      const line = tile.querySelector(".nc-target");
      const shown = [...tile.querySelectorAll(".nc-answer")].map(readable);
      const missing = [
        ...(line && readable(line).includes(target) ? [] : [target]),
        ...answers.filter((a) => !shown.some((s) => s.includes(a))),
      ];
      const scrolls = [tile, ...tile.querySelectorAll<HTMLElement>("*")].some((el) => {
        const s = getComputedStyle(el);
        return /auto|scroll/.test(s.overflowY) && el.scrollHeight > el.clientHeight + 1;
      });
      const more = [...tile.querySelectorAll<HTMLElement>(".nc-plus")].some((el) => el.getClientRects().length > 0);
      return { id, missing, scrolls, more };
    });
  }, { expected: TARGETS, scroll });
}

const DESKTOP = [
  { width: 1280, height: 800 },
  { width: 1440, height: 900 },
  { width: 1920, height: 1080 },
] as const;

test.describe("the prototype's two representative asks", () => {
  test.skip(({ isMobile }) => isMobile, "desktop sizes run on the desktop project");

  for (const size of DESKTOP) {
    test(`show both targets and every answer without hover or a scroll at ${size.width} by ${size.height}`, async ({ page }) => {
      await open(page, size);
      await expect(pane(page, "needs").locator("article.nc")).toHaveCount(2);
      await expect.poll(() => unreadTargets(page)).toEqual(TARGETS.map(({ id }) => ({ id, missing: [], scrolls: false, more: false })));
      await expect(pane(page, "initiatives").getByRole("region", { name: /^Needs investigation/ }).locator(".ini-inv-row").first()).toBeInViewport();
      await shoot(page, `overview-${size.width}x${size.height}-2-asks`);
    });
  }

  for (const zoom of [125, 150]) {
    test(`keep both targets and the first answer readable, the rest behind a +N chip, at ${zoom} percent zoom of 1440 by 900`, async ({ page }) => {
      await open(page, { width: 1440, height: 900, zoom });
      await expect
        .poll(async () => (await unreadTargets(page, true)).map(({ id, missing, scrolls, more }) => ({ id, target: !missing.includes(TARGETS.find((t) => t.id === id)!.target), first: !missing.includes(TARGETS.find((t) => t.id === id)!.answers[0]!), rest: missing.length === 0 || more, scrolls })))
        .toEqual(TARGETS.map(({ id }) => ({ id, target: true, first: true, rest: true, scrolls: false })));
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
      await pane(page, "needs").locator(".pane-body").evaluate((el) => el.scrollTo(0, 0));
      await shoot(page, `overview-1440x900-2-asks-zoom-${zoom}`);
    });
  }
});

test.describe("evidence captures", () => {
  test.skip(!SHOTS, "set EVIDENCE_SHOTS to a folder to capture the evidence screenshots");

  test("captures the overview with 0, 1 and 6 asks and with T3 down at 1280 by 800", async ({ page, isMobile }) => {
    test.skip(isMobile, "desktop");
    const emit = await open(page, { width: 1280, height: 800, state: evidenceBoard(ASKS_BY_COUNT[0]) });
    await expect(pane(page, "needs").locator(".all-clear")).toBeVisible();
    await shoot(page, "overview-1280x800-0-asks");
    await emit(evidenceBoard(ASKS_BY_COUNT[1]));
    await expect(pane(page, "needs").locator("article.nc")).toHaveCount(1);
    await page.waitForTimeout(2000);
    await shoot(page, "overview-1280x800-1-ask");
    await emit(evidenceBoard(ASKS_BY_COUNT[6]));
    await expect(pane(page, "needs").locator("article.nc")).toHaveCount(4);
    await page.waitForTimeout(2000);
    await shoot(page, "overview-1280x800-6-asks");
    await emit(evidenceBoard(ASKS_BY_COUNT[2], true));
    await expect(pane(page, "initiatives").getByText("T3 is not connected", { exact: false })).toBeVisible();
    await page.waitForTimeout(2000);
    await shoot(page, "overview-1280x800-t3-down");
  });

  test("captures a held arrival while the pointer rests on an answer", async ({ page, isMobile }) => {
    test.skip(isMobile, "desktop");
    const emit = await open(page, { width: 1440, height: 900 });
    const answer = pane(page, "needs").locator('article[data-card="c2"] .nc-answer').first();
    await answer.hover();
    const before = await answer.boundingBox();
    await emit(evidenceBoard([BLOCKER, ...ASKS_BY_COUNT[2]]));
    await expect(pane(page, "needs").getByRole("button", { name: /^Show 1 new/ })).toBeVisible();
    expect(await answer.boundingBox()).toEqual(before);
    await shoot(page, "held-arrival-1440x900");
  });

  test("captures focused triage with six asks and the first selected", async ({ page, isMobile }) => {
    test.skip(isMobile, "desktop");
    await open(page, { width: 1280, height: 800, state: evidenceBoard(ASKS_BY_COUNT[6]) });
    await page.keyboard.press("f");
    await expect(page.locator(".app")).toHaveAttribute("data-focus", "");
    await expect(page.locator(".insp[data-docked]")).toContainText("themes#120");
    await pane(page, "needs").locator(".pane-body").evaluate((el) => el.scrollTo(0, 0));
    await page.mouse.move(0, 0);
    await shoot(page, "focus-1280x800-6-asks");
  });

  test("captures the phone overview with two asks", async ({ page, isMobile }) => {
    test.skip(!isMobile, "phone");
    await open(page, { width: 390, height: 844 });
    await expect(pane(page, "needs").locator("article.nc")).toHaveCount(2);
    await shoot(page, "phone-390x844-2-asks");
  });

  test("captures the board guide's Dispatch and Workspace screenshots", async ({ page, isMobile }) => {
    test.skip(isMobile, "desktop");
    await open(page, { width: 1640, height: 1040, state: evidenceBoard(ASKS_BY_COUNT[6]) });
    await shoot(page, "01-dispatch-board");
    await page.unrouteAll({ behavior: "ignoreErrors" });
    await open(page, { width: 1640, height: 1040, state: evidenceBoard([BLOCKER, ...ASKS_BY_COUNT[2]]), skin: "workspace" });
    await shoot(page, "04-workspace-layout");
  });
});
