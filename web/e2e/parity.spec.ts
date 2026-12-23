import { expect, test, type Page } from "@playwright/test";
import { fromMenu, pane, phoneSection, watchCsp } from "./board";
import { contrastMisses, overflow, overlaps, serveCrossRepo, serveParity, setPrefs } from "./parity";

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
        await fromMenu(page, "Keyboard shortcuts");
        await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
        expect.soft(await contrastMisses(page, ".keys-dlg"), `${name} shortcuts`).toEqual([]);
        await page.keyboard.press("Escape");
      }

      await fromMenu(page, "Settings");
      const settings = page.locator("dialog[open]").filter({ hasText: "Settings" });
      await expect(settings).toBeVisible();
      expect.soft(await contrastMisses(page, "dialog[open]"), `${name} Settings`).toEqual([]);
    });
  }
}

test("every shortcut on the full board has a key here", async ({ page, isMobile }) => {
  test.skip(isMobile, "keyboard shortcuts are a desktop check");
  await open(page, 1440, 900, "dark", "dispatch");
  await fromMenu(page, "Keyboard shortcuts");
  const terms = await page.getByRole("dialog", { name: "Keyboard shortcuts" }).getByRole("term").allTextContents();
  for (const key of ["j / k", "1, g d", "4, g a", "g t, g p", "g i, g s, g r", "Arrows", "Home, End", "l", "a", "t", "/", "r", "1 to 9", "Enter, Space", "Shift+F10", "Esc", "?"]) {
    expect(terms).toContain(key);
  }
});

for (const [by, epic] of [
  ["initiative", "acme/catalog#40"],
  ["state", null],
] as const) {
  test(`a cross-repo merge gate asks once and links back from every other pane, ${epic ? "grouped under an epic" : "ungrouped"}, issues by ${by}`, async ({ page, isMobile }) => {
    test.skip(isMobile, "the four panes sit side by side on a desktop");
    violations = await watchCsp(page);
    await page.setViewportSize({ width: 1440, height: 900 });
    await setPrefs(page, "dark", "dispatch");
    await page.addInitScript((b) => {
      try {
        localStorage.setItem("t3board.tixBy", b);
      } catch {
        return;
      }
    }, by);
    await serveCrossRepo(page, epic);
    await page.goto("./");

    const needs = pane(page, "needs");
    await expect(needs.locator('[data-card="c9"]')).toHaveCount(1);
    await expect(needs.locator('[data-card="c9"]')).toContainText("Merge PR acme/storefront#807");
    await expect(needs.locator('[data-card="c9"]')).not.toContainText("PR #807");
    await expect(page.locator("[data-pane]").filter({ hasText: "abc1234" })).toHaveCount(1);
    await expect(page.locator('[data-pane]:not([data-pane="needs"])').getByText(/Merge PR|Merge gate/)).toHaveCount(0);

    const SUMS = [
      ["initiatives", "Initiatives", "2", ["1 blocked", "1 needs you"]],
      ["issues", "Issues in progress", "4", ["1 blocked", "3 need you"]],
      ["prs", "PRs in progress", "3", ["2 need you"]],
    ] as const;
    const oriented = async (id: string, title: string, count: string, words: readonly string[]) => {
      const bar = pane(page, id).locator(".pane-bar");
      await expect(bar.getByRole("heading")).toHaveAccessibleName(title);
      await expect(bar.locator(".pane-count")).toHaveText(count);
      await expect.poll(() => bar.locator(".pane-signal, .pane-summary-text").evaluateAll((els) => els.map((el) => el.getAttribute("aria-label") ?? el.textContent))).toEqual(words);
    };
    for (const [id, title, count, words] of SUMS) await oriented(id, title, count, words);
    const seg = pane(page, "prs").locator(".pr-seg-btn");
    await expect(seg).toHaveText(["Active", "Merged", "All"]);
    await pane(page, "prs").getByRole("button", { name: /^Merged,/ }).click();
    await oriented("prs", "PRs in progress", "0", ["Merged"]);
    await expect(seg).toHaveText(["Active3", "Merged", "All3"]);
    await pane(page, "prs").getByRole("button", { name: /^All,/ }).click();
    await oriented("prs", "PRs in progress", "3", ["2 need you", "All"]);
    await expect(seg).toHaveText(["Active", "Merged", "All"]);
    await pane(page, "prs").getByRole("button", { name: /^Active,/ }).click();
    await oriented("prs", "PRs in progress", "3", ["2 need you"]);
    const home = epic ? `epic:${epic}` : "repo:acme/catalog";
    const urgent = pane(page, "prs").locator(".pr-row[data-priority]");
    await expect(urgent).toHaveCount(2);
    await expect(pane(page, "prs").locator(`[data-priority="${home}"]`)).toHaveCount(1);
    const total = async (sel: string) => (await pane(page, sel.startsWith(".ix") ? "issues" : "prs").locator(sel).allTextContents()).reduce((n, t) => n + Number(/^(\d+) (?:tickets?|(?:more )?PRs?)$/.exec(t)?.[1] ?? NaN), 0);
    expect(await total(".ix-hd-r")).toBe(4);
    expect(await total(".pr-hd-r") + await urgent.count()).toBe(3);
    await expect(pane(page, "issues").locator('.ix-row[data-key="th-48"] .ix-chip')).toHaveCount(0);
    if (epic) {
      for (const id of ["initiatives", "issues", "prs"]) await expect(pane(page, id)).not.toContainText("epic catalog#40");
      await expect(pane(page, "issues").locator(`[data-group="${home}"] .ix-hd-sub`)).toHaveText("epic");
    }

    await page.getByRole("button", { name: "Collapse Issues in progress" }).click();
    await expect(pane(page, "issues")).toHaveAttribute("data-folded", /.+/);
    await oriented("issues", "Issues in progress", "4", ["1 blocked", "3 need you"]);
    await page.getByRole("button", { name: "Expand Issues in progress" }).click();

    const name = (target: string) => `View the decision for ${target} in Needs you`;
    const init = pane(page, "initiatives").locator(`tr[data-init="${epic ? `epic:${epic}` : "repo:acme/catalog"}"]`);
    const fromInit = init.getByRole("button", { name: name("catalog#48") });
    await expect(fromInit).toBeVisible();
    const widgets = pane(page, "initiatives").locator('tr[data-init="repo:acme/widgets"] .ask-link');
    await expect(widgets).toHaveCount(2);
    expect(new Set(await widgets.evaluateAll((els) => els.map((el) => (el as HTMLElement).dataset.ask))).size).toBe(2);

    const issue = pane(page, "issues").locator('.ix-row[data-key="th-48"]');
    await expect(issue.getByText("Step 7/8")).toBeVisible();
    await expect(issue.locator(".ix-pr")).toContainText("acme/storefront#807");
    const fromIssue = issue.getByRole("button", { name: name("catalog#48") });
    await expect(fromIssue).toHaveText("Merge?");

    const pr = pane(page, "prs").locator('[data-key="pr:https://github.com/acme/storefront/pull/807"]');
    await expect(pr.locator(".pr-b")).toHaveText("PR acme/storefront#807");
    await expect(pr.locator(".pr-p")).toContainText("catalog#48");
    const fromPr = pr.getByRole("button", { name: name("PR acme/storefront#807") });
    await expect(fromPr).toBeVisible();

    for (const from of [fromInit, fromIssue, fromPr]) {
      const url = page.url();
      await from.click();
      await expect(needs.locator('[data-card="c9"]')).toBeFocused();
      await page.goBack();
      await expect(from).toBeFocused();
      expect(page.url()).toBe(url);
    }

    await page.getByRole("button", { name: "Maximize PRs in progress" }).click();
    await fromPr.click();
    await expect(needs.locator('[data-card="c9"]')).toBeFocused();
    await page.goBack();
    await expect(fromPr).toBeFocused();
    await expect(page.getByRole("button", { name: "Restore PRs in progress" })).toHaveAttribute("aria-pressed", "true");
    await oriented("prs", "PRs in progress", "3", ["2 need you"]);
  });
}

test("a link back on the phone switches to Needs you, and Back returns to the row", async ({ page, isMobile }) => {
  test.skip(!isMobile, "the phone tab bar runs at 390 px");
  violations = await watchCsp(page);
  await setPrefs(page, "dark", "dispatch");
  await serveCrossRepo(page);
  await page.goto("./");
  await phoneSection(page, /^PRs in progress/);
  const from = pane(page, "prs").getByRole("button", { name: "View the decision for PR acme/storefront#807 in Needs you" });
  await from.click();
  await expect(page.locator("[role=tabpanel][data-pane]")).toHaveAttribute("data-pane", "needs");
  await expect(page.locator('[data-card="c9"]')).toBeFocused();
  await page.goBack();
  await expect(page.locator("[role=tabpanel][data-pane]")).toHaveAttribute("data-pane", "prs");
  await expect(from).toBeFocused();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});
