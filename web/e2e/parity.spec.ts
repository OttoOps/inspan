import { expect, test, type Page } from "@playwright/test";
import { pane, watchCsp } from "./board";
import { contrastMisses, overflow, overlaps, serveParity, setPrefs } from "./parity";

let violations: (() => Promise<string[]>) | null = null;

test.afterEach(async ({}, testInfo) => {
  if (!violations || testInfo.status === "skipped") return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

const SIZES = [
  { width: 1440, height: 900, phone: false },
  { width: 1280, height: 800, phone: false },
  { width: 390, height: 844, phone: true },
] as const;
const THEMES = ["dark", "light"] as const;
const SKINS = ["dispatch", "workspace"] as const;

const VIEWS = [
  { id: "dispatch", digit: "1", panes: ["needs", "issues", "prs"] },
  { id: "issues", digit: "2", panes: ["newIssues"] },
  { id: "queue", digit: "3", panes: ["flow", "graph"] },
  { id: "activity", digit: "4", panes: ["activity", "finished"] },
] as const;

async function open(page: Page, width: number, height: number, theme: string, skin: string): Promise<void> {
  violations = await watchCsp(page);
  await page.setViewportSize({ width, height });
  await setPrefs(page, theme, skin);
  await serveParity(page);
  await page.goto("./");
  await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
  await expect(page.locator("html")).toHaveAttribute("data-layout", skin);
}

async function goView(page: Page, id: string): Promise<void> {
  await page.locator("body").evaluate((b) => b.focus());
  await page.goto(`./#${id}`);
  await expect(page.locator(".app")).toHaveAttribute("data-view", id);
}

async function checkView(page: Page, label: string): Promise<void> {
  await page.waitForTimeout(150);
  expect.soft(await overflow(page), `${label} overflow`).toEqual([]);
  expect.soft(await overlaps(page, ".top, .tele"), `${label} chrome overlap`).toEqual([]);
  expect.soft(await contrastMisses(page, ".app"), `${label} contrast`).toEqual([]);
}

for (const size of SIZES) {
  for (const theme of THEMES) {
    for (const skin of SKINS) {
      const name = `${size.width}x${size.height} ${theme} ${skin}`;
      test(`every view fits and keeps AA contrast at ${name}`, async ({ page, isMobile }, testInfo) => {
        test.skip(isMobile !== size.phone, size.phone ? "phone size runs on the phone project" : "desktop sizes run on the desktop project");
        await open(page, size.width, size.height, theme, skin);
        for (const v of VIEWS) {
          await goView(page, v.id);
          if (size.phone) await expect(page.locator("[data-pane]").first()).toBeVisible();
          else for (const id of v.panes) await expect(pane(page, id)).toBeVisible();
          await checkView(page, `${name} ${v.id}`);
          await testInfo.attach(`${v.id}-${size.width}-${theme}-${skin}`, { body: await page.screenshot(), contentType: "image/png" });
        }
      });
    }
  }
}

for (const size of [SIZES[0], SIZES[2]]) {
  for (const theme of THEMES) {
    const name = `${size.width}x${size.height} ${theme}`;
    test(`dialogs and drawers keep AA contrast at ${name}`, async ({ page, isMobile }) => {
      test.skip(isMobile !== size.phone, size.phone ? "phone size runs on the phone project" : "desktop sizes run on the desktop project");
      await open(page, size.width, size.height, theme, "dispatch");
      await expect(page.locator("article.nc").first()).toBeVisible();

      await page.locator("article.nc").first().focus();
      await page.keyboard.press("Enter");
      const insp = page.getByRole("dialog").filter({ has: page.locator(".insp-crumb") });
      await expect(insp).toBeVisible();
      expect.soft(await contrastMisses(page, ".insp"), `${name} inspector`).toEqual([]);
      await page.keyboard.press("Escape");
      await expect(insp).toBeHidden();

      await page.getByRole("button", { name: "Launch", exact: true }).click();
      await expect(page.locator("#composer")).toBeVisible();
      expect.soft(await contrastMisses(page, "#composer"), `${name} Launch`).toEqual([]);
      await page.keyboard.press("Escape");
      await expect(page.locator("#composer")).toBeHidden();

      if (!size.phone) {
        await page.getByRole("button", { name: "Keyboard shortcuts" }).click();
        await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
        expect.soft(await contrastMisses(page, ".keys-dlg"), `${name} shortcuts`).toEqual([]);
        await page.keyboard.press("Escape");
      }

      await page.getByRole("button", { name: "Settings" }).click();
      const settings = page.locator("dialog[open]").filter({ hasText: "Settings" });
      await expect(settings).toBeVisible();
      expect.soft(await contrastMisses(page, "dialog[open]"), `${name} Settings`).toEqual([]);
    });
  }
}

test("every shortcut on the full board has a key here", async ({ page, isMobile }) => {
  test.skip(isMobile, "keyboard shortcuts are a desktop check");
  await open(page, 1440, 900, "dark", "dispatch");
  await page.getByRole("button", { name: "Keyboard shortcuts" }).click();
  const terms = await page.getByRole("dialog", { name: "Keyboard shortcuts" }).getByRole("term").allTextContents();
  for (const key of ["j / k", "1 to 4", "g t, g p", "g i, g s, g r", "Arrows", "Home, End", "l", "a", "t", "d", "/", "r", "1 to 9 on a card", "Enter, Space", "Shift+F10", "Esc", "Esc while dictating", "?"]) {
    expect(terms).toContain(key);
  }
});
