import { expect, test, type Locator, type Page } from "@playwright/test";
import { boardState, contrast, fromMenu, gateCards, liveStream, menuItem, phoneSection, pinFonts, serveBoard, watchCsp } from "./board";

const OFFER = { current: "0.35.0", latest: "0.36.0", available: true, notes: null, command: "inspan update" };

const state = (version: string | null = "0.35.0", update: object | null = OFFER) => ({
  ...boardState(gateCards(3, 1)),
  ...(version ? { service: { version, t3: { connected: true, lastError: null }, undoSecs: 5, update, modelsRev: 0, modelsSession: "s" } } : {}),
});

const logo = (page: Page) => page.getByRole("button", { name: "Inspan version" });
const shown = (page: Page) => page.locator(".ver-pop:visible");

let violations: (() => Promise<string[]>) | null = null;

async function open(page: Page, { layout = "dispatch", theme = "dark", hash = "", board = state() as unknown } = {}) {
  violations = await watchCsp(page);
  await pinFonts(page);
  await page.addInitScript(
    (p) => {
      localStorage.setItem("t3board.layout", p.layout);
      localStorage.setItem("t3board.theme", p.theme);
    },
    { layout, theme },
  );
  const emit = await liveStream(page, board);
  await serveBoard(page, board);
  await page.goto(`./${hash}`);
  await expect(page.locator('.conn[data-tone="ok"], .conn[data-tone="info"]').first()).toBeAttached();
  return emit;
}

test.afterEach(async () => {
  if (!violations) return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

async function onScreen(page: Page, pop: Locator) {
  const b = (await pop.boundingBox())!;
  const view = page.viewportSize()!;
  expect(b.x).toBeGreaterThanOrEqual(0);
  expect(b.y).toBeGreaterThanOrEqual(0);
  expect(b.x + b.width).toBeLessThanOrEqual(view.width);
  expect(b.y + b.height).toBeLessThanOrEqual(view.height);
  for (const [x, y] of [
    [b.x + 3, b.y + 3],
    [b.x + b.width - 3, b.y + 3],
    [b.x + 3, b.y + b.height - 3],
    [b.x + b.width - 3, b.y + b.height - 3],
    [b.x + b.width / 4, b.y + b.height / 2],
    [b.x + b.width / 2, b.y + b.height / 2],
  ]) {
    expect(await pop.evaluate((el, [px, py]) => el.contains(document.elementFromPoint(px!, py!)), [x, y])).toBe(true);
  }
}

for (const layout of ["dispatch", "workspace"] as const) {
  test.describe(`the logo in ${layout === "workspace" ? "the Workspace sidebar" : "the top bar"}`, () => {
    test.skip(({ isMobile }) => isMobile, "a desktop width with a mouse");

    const home = (page: Page) => page.locator(layout === "workspace" ? ".side-brand" : ".top .brand");

    test("is one button over the mark and the name, and the header looks the same without it", async ({ page }) => {
      await open(page, { layout });
      await expect(page.locator(".glance-toggle")).toBeVisible();
      await expect(logo(page)).toHaveCount(1);
      await expect(home(page).getByRole("button", { name: "Inspan version" })).toBeVisible();
      for (const part of [home(page).locator(".brand-mark"), home(page).getByText("Inspan", { exact: true })]) {
        const b = (await part.boundingBox())!;
        expect(await logo(page).evaluate((el, [x, y]) => document.elementFromPoint(x!, y!) === el, [b.x + b.width / 2, b.y + b.height / 2])).toBe(true);
      }
      await expect(page.getByRole("heading", { level: 1, name: "Inspan" })).toHaveCount(1);
      const head = page.locator(layout === "workspace" ? ".side-head" : "header.top");
      const boxes = () =>
        head.evaluate((el) =>
          [el, ...el.querySelectorAll("*")]
            .filter((x) => !x.closest(".ver"))
            .map((x) => x.getBoundingClientRect())
            .map((r) => [r.x, r.y, r.width, r.height]),
        );
      const withButton = await boxes();
      const paint = await logo(page).evaluate((el) => {
        const c = getComputedStyle(el);
        return [c.backgroundColor, c.backgroundImage, c.borderTopWidth, c.boxShadow, c.outlineStyle, el.textContent];
      });
      expect(paint).toEqual(["rgba(0, 0, 0, 0)", "none", "0px", "none", "none", ""]);
      await home(page)
        .locator(".ver")
        .evaluate((el: HTMLElement) => (el.hidden = true));
      await expect(logo(page)).toHaveCount(0);
      expect(await boxes()).toEqual(withButton);
    });

    test("shows the running version after a hover, and hides it when the pointer leaves", async ({ page }) => {
      await open(page, { layout });
      await page.clock.install();
      await logo(page).hover();
      await page.clock.runFor(1500);
      await expect(shown(page)).toHaveCount(0);
      await page.clock.runFor(700);
      await expect(shown(page)).toHaveText("Running Inspan 0.35.0");
      await onScreen(page, shown(page));
      const tip = (await shown(page).boundingBox())!;
      const from = (await logo(page).boundingBox())!;
      await page.mouse.move(tip.x + 10, from.y + from.height - 1);
      await page.mouse.move(tip.x + 10, tip.y + tip.height / 2, { steps: 12 });
      await expect(shown(page)).toHaveText("Running Inspan 0.35.0");
      await page.mouse.move(700, 600);
      await expect(shown(page)).toHaveCount(0);
      await expect(logo(page)).toHaveAttribute("aria-expanded", "false");
    });

    test("opens the same version at once from a click and the keyboard, and follows an update", async ({ page }) => {
      const emit = await open(page, { layout });
      await logo(page).click();
      await expect(shown(page)).toHaveText("Running Inspan 0.35.0");
      await onScreen(page, shown(page));
      await logo(page).click();
      await expect(shown(page)).toHaveCount(0);
      for (const key of ["Enter", "Space"]) {
        await page.keyboard.press(key);
        await expect(shown(page)).toHaveText("Running Inspan 0.35.0");
        await page.keyboard.press("Escape");
        await expect(shown(page)).toHaveCount(0);
        await expect(logo(page)).toBeFocused();
      }
      await logo(page).click();
      await page.evaluate(() => {
        sessionStorage.setItem("t3board.update.reloaded", "0.36.0");
        Object.assign(window, { __samePage: true });
      });
      await emit(state("0.36.0", { ...OFFER, latest: "0.37.0" }));
      await expect(shown(page)).toHaveText("Running Inspan 0.36.0");
      expect(await page.evaluate(() => "__samePage" in window)).toBe(true);
      await page.mouse.click(700, 600);
      await expect(shown(page)).toHaveCount(0);
    });

    for (const theme of ["dark", "light"]) {
      test(`the version text meets AA in ${theme}`, async ({ page }) => {
        await open(page, { layout, theme });
        await logo(page).click();
        expect(await contrast(shown(page))).toBeGreaterThanOrEqual(4.5);
      });
    }

    test("says so while the version is not known", async ({ page }) => {
      await open(page, { layout, board: state(null) });
      await logo(page).click();
      await expect(shown(page)).toHaveText("The running version is not known yet.");
      await onScreen(page, shown(page));
    });
  });
}

test("the version button stays inside the header when text labels wrap it", async ({ page, isMobile }) => {
  test.skip(isMobile, "the logo has a taller row of its own on a phone");
  const board = state();
  const skills = { present: true, release: "0.35.0", installed: "0.34.0", fix: "inspan skills update", fixes: ["inspan skills update"], missingSteps: [] };
  await open(page, { board: { ...board, service: { ...board.service, skills } } });
  await fromMenu(page, "Show text labels");
  await expect(page.locator("html")).toHaveAttribute("data-labels", "on");
  let shortest = Infinity;
  for (let width = 1400; width >= 740; width -= 20) {
    await page.setViewportSize({ width, height: 900 });
    const { bar, button, tools } = await page.evaluate(() => {
      const at = (selector: string) => document.querySelector(selector)!.getBoundingClientRect().toJSON() as DOMRect;
      return { bar: at("header.top"), button: at(".top .ver-btn"), tools: at(".top .tools") };
    });
    if (tools.top > bar.top) shortest = Math.min(shortest, tools.top - bar.top);
    expect(button.top, `top at ${width}`).toBeGreaterThanOrEqual(bar.top);
    expect(button.bottom, `bottom at ${width}`).toBeLessThanOrEqual(bar.bottom);
  }
  expect(shortest, "the logo's row once the tools wrap below it").toBeLessThan(40);
});

test("in Focus the version sits over the strip's Needs you button, and Escape closes it without leaving Focus", async ({ page, isMobile }) => {
  test.skip(isMobile, "Focus runs at a desktop width");
  await open(page);
  await expect(page.locator(".glance-toggle")).toBeVisible();
  await page.keyboard.press("f");
  await expect(page.locator(".app[data-focus]")).toBeVisible();
  await expect(page.locator(".t-need")).toBeVisible();
  await logo(page).click();
  await onScreen(page, shown(page));
  await page.keyboard.press("Escape");
  await expect(shown(page)).toHaveCount(0);
  await expect(page.locator(".app[data-focus]")).toBeVisible();
});

test("the Workspace rail hides the logo and leaves no version button behind", async ({ page, isMobile }) => {
  test.skip(isMobile, "the sidebar shows above 720 px");
  await open(page, { layout: "workspace" });
  await expect(logo(page)).toHaveCount(1);
  await page.getByRole("button", { name: "Collapse sidebar" }).click();
  await expect(logo(page)).toHaveCount(0);
  await page.getByRole("tab", { name: /^Queue/ }).click();
  await expect(page.locator(".top .brand").getByRole("button", { name: "Inspan version" })).toBeVisible();
});

test.describe("the version on a phone", () => {
  test.skip(({ isMobile }) => !isMobile, "a phone with touch");

  test("the last line of the Menu names the running version, and a tap on it changes nothing", async ({ page }) => {
    await open(page, { hash: "#needs" });
    await expect(page.getByRole("button", { name: "Update to 0.36.0" })).toBeVisible();
    await expect(logo(page)).toHaveCount(0);
    const line = await menuItem(page, "Running Inspan 0.35.0");
    const menu = page.getByRole("menu", { name: "Menu" });
    await expect(menu.getByRole("menuitem").last()).toHaveText("Running Inspan 0.35.0");
    await expect(line).toBeDisabled();
    await onScreen(page, line);
    expect(await contrast(line)).toBeGreaterThanOrEqual(4.5);
    await line.tap({ force: true });
    await expect(line).toBeVisible();
  });

  test("the Menu says so while the version is not known", async ({ page }) => {
    await open(page, { hash: "#needs", board: state(null) });
    await expect(await menuItem(page, "The running version is not known yet.")).toBeVisible();
  });

  test("Glance keeps the version line in the Menu", async ({ page }) => {
    await open(page, { hash: "#needs" });
    await phoneSection(page, "Glance");
    await expect(logo(page)).toHaveCount(0);
    await expect(await menuItem(page, "Running Inspan 0.35.0")).toBeVisible();
  });
});
