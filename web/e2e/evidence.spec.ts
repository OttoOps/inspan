import { expect, test, type Page } from "@playwright/test";
import { FakeLayouts, liveStream, pane, pinFonts, serveBoard, serveLayouts, watchCsp } from "./board";
import { ASKS_BY_COUNT, BLOCKER, evidenceBoard, TARGETS } from "./evidence";
import { contrastMisses, setPrefs } from "./parity";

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

async function settled(page: Page) {
  await expect(page.locator(".nc-item[data-arrive]")).toHaveCount(0, { timeout: 10_000 });
}

async function shoot(page: Page, name: string) {
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/${name}.png`, scale: "css" });
}

interface Unread {
  id: string;
  line: string;
  shown: string[];
  over: string[];
  scrolls: boolean;
  more: boolean;
}

async function unreadTargets(page: Page): Promise<Unread[]> {
  return pane(page, "needs").evaluate((root, ids) => {
    function seen(el: Element) {
      for (let x: Element | null = el; x && x !== root; x = x.parentElement) {
        const s = getComputedStyle(x);
        if (s.visibility !== "visible" || Number(s.opacity) === 0) return false;
      }
      return true;
    }
    function readable(el: Element) {
      const range = document.createRange();
      const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      const words: string[] = [];
      for (let node = walk.nextNode(); node; node = walk.nextNode()) {
        if (!node.textContent?.trim() || !node.parentElement || !seen(node.parentElement)) continue;
        range.selectNodeContents(node);
        const rects = [...range.getClientRects()];
        const whole = rects.length > 0 && rects.every((r) => [r.left + 1, r.right - 1].every((x) => [r.top + 1, r.bottom - 1].every((y) => el.contains(document.elementFromPoint(x, y)))));
        if (whole && rects.every((r) => r.top >= 0 && r.bottom <= window.innerHeight)) words.push(node.textContent);
      }
      return words.join("").replace(/\s+/g, " ").trim();
    }
    return ids.map((id) => {
      const tile = root.querySelector<HTMLElement>(`article.nc[data-card="${id}"]`);
      if (!tile) return { id, line: "", shown: [], over: [], scrolls: false, more: false };
      const line = tile.querySelector(".nc-target-text");
      const answers = [...tile.querySelectorAll<HTMLElement>(".nc-opts > .nc-answer")];
      const label = (el: HTMLElement) => el.querySelector(".nc-opt-text")?.textContent?.trim() ?? "";
      const live = (el: HTMLElement) =>
        (el instanceof HTMLButtonElement ? !el.disabled : el instanceof HTMLAnchorElement && !!el.href) && !el.classList.contains("nc-over") && el.getAttribute("aria-disabled") !== "true" && seen(el);
      const scrolls = [tile, ...tile.querySelectorAll<HTMLElement>("*")].some((el) => {
        const s = getComputedStyle(el);
        return /auto|scroll/.test(s.overflowY) && el.scrollHeight > el.clientHeight + 1;
      });
      const more = [...tile.querySelectorAll<HTMLElement>(".nc-plus")].some((el) => el.getClientRects().length > 0 && seen(el) && !(el as HTMLButtonElement).disabled);
      return {
        id,
        line: line ? readable(line) : "",
        shown: answers.filter(live).map((el) => (readable(el) === label(el) ? label(el) : `unreadable: ${label(el)}`)),
        over: answers.filter((el) => el.classList.contains("nc-over")).map(label),
        scrolls,
        more,
      };
    });
  }, TARGETS.map(({ id }) => id));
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
      await expect.poll(() => unreadTargets(page)).toEqual(TARGETS.map(({ id, line, answers }) => ({ id, line, shown: answers, over: [], scrolls: false, more: false })));
      await expect(pane(page, "initiatives").getByRole("region", { name: /^Needs investigation/ }).locator(".ini-inv-row").first()).toBeInViewport({ ratio: 1 });
      await shoot(page, `overview-${size.width}x${size.height}-2-asks`);
    });
  }

  for (const zoom of [125, 150]) {
    test(`keep both targets readable and put only overflow answers in +N at ${zoom} percent zoom of 1440 by 900`, async ({ page }) => {
      await pinFonts(page);
      await open(page, { width: 1440, height: 900, zoom });
      await expect.poll(() => contrastMisses(page, ".nc")).toEqual([]);
      const expected = TARGETS.map(({ id, line, answers }) => {
        const count = zoom === 125 && id === "c1" ? 2 : 1;
        const over = answers.slice(count);
        return { id, line, shown: answers.slice(0, count), over, more: over.length > 0, scrolls: false };
      });
      await expect.poll(() => unreadTargets(page)).toEqual(expected);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
      await shoot(page, `overview-1440x900-2-asks-zoom-${zoom}`);
      for (const { id, shown, over } of expected) {
        const tile = pane(page, "needs").locator(`article.nc[data-card="${id}"]`);
        for (const answer of shown) await tile.getByRole("button", { name: `${answer}, reply to` }).click({ trial: true });
        if (!over.length) continue;
        await tile.locator(".nc-plus").click();
        const items = page.getByRole("menuitem");
        await expect(items.first()).toBeVisible();
        const lead = await items.evaluateAll(
          (els, n) =>
            els.slice(0, n).map((el) => {
              el.scrollIntoView({ block: "nearest" });
              const r = el.getBoundingClientRect();
              const box = (el.closest('[role="menu"]') ?? document.documentElement).getBoundingClientRect();
              const inside = r.top >= box.top - 0.5 && r.bottom <= box.bottom + 0.5 && r.left >= box.left - 0.5 && r.right <= box.right + 0.5;
              const hit = [r.top + 2, r.bottom - 2].every((y) => el.contains(document.elementFromPoint(r.left + r.width / 2, y)));
              const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
              let legible = true;
              for (let t = walk.nextNode(); t; t = walk.nextNode()) {
                if (!t.textContent?.trim()) continue;
                const range = document.createRange();
                range.selectNodeContents(t);
                const own = t.parentElement!.getBoundingClientRect();
                for (const g of range.getClientRects()) {
                  if (g.width === 0) continue;
                  legible &&= g.left >= Math.max(own.left, box.left) - 0.5 && g.right <= Math.min(own.right, box.right) + 0.5 && g.top >= Math.max(own.top, box.top) - 0.5 && g.bottom <= Math.min(own.bottom, box.bottom) + 0.5;
                }
              }
              return { text: (el as HTMLElement).innerText.trim(), whole: inside && hit && legible && r.height > 0, off: (el as HTMLButtonElement).disabled === true || el.getAttribute("aria-disabled") === "true" };
            }),
          over.length,
        );
        expect(lead).toEqual(over.map((text) => ({ text, whole: true, off: false })));
        await page.keyboard.press("Escape");
        await page.mouse.move(0, 0);
      }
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
    await settled(page);
    await shoot(page, "overview-1280x800-1-ask");
    await emit(evidenceBoard(ASKS_BY_COUNT[6]));
    await expect(pane(page, "needs").locator("article.nc")).toHaveCount(4);
    await settled(page);
    await shoot(page, "overview-1280x800-6-asks");
    await emit(evidenceBoard(ASKS_BY_COUNT[2], true));
    await expect(pane(page, "initiatives").getByText("T3 is not connected", { exact: false })).toBeVisible();
    await settled(page);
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

  test("captures the board guide's Dispatch screenshot", async ({ page, isMobile }) => {
    test.skip(isMobile, "desktop");
    await open(page, { width: 1640, height: 1040, state: evidenceBoard(ASKS_BY_COUNT[6]) });
    await expect(page.getByRole("navigation", { name: "Workspace" })).toHaveCount(0);
    await expect(pane(page, "needs").locator("article.nc")).toHaveCount(4);
    await shoot(page, "01-dispatch-board");
  });

  test("captures the board guide's Workspace screenshot", async ({ page, isMobile }) => {
    test.skip(isMobile, "desktop");
    await open(page, { width: 1640, height: 1040, state: evidenceBoard([BLOCKER, ...ASKS_BY_COUNT[2]]), skin: "workspace" });
    await expect(page.getByRole("navigation", { name: "Workspace" })).toHaveCount(1);
    await expect(pane(page, "needs").locator("article.nc")).toHaveCount(3);
    await shoot(page, "04-workspace-layout");
  });
});
