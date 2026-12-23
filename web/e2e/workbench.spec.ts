import { expect, test, type Locator, type Page } from "@playwright/test";
import { fromMenu, gateCards, pickLayout, serveBoard, watchCsp } from "./board";
import { hierarchyBoard } from "./hierarchy";

const NEEDS_INIT = "Resize Needs you and Initiatives";
const INIT_ROW = "Resize Initiatives and Issues in progress, PRs in progress";
const ISSUES_PRS = "Resize Issues in progress and PRs in progress";
const COLLAPSED_FRAME = 42;

let violations: (() => Promise<string[]>) | null = null;

test.skip(({ isMobile }) => isMobile, "the workbench geometry runs at desktop width");

test.beforeEach(async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  violations = await watchCsp(page);
  await serveBoard(page, hierarchyBoard(gateCards(40, 1)));
  await page.goto("./");
  await expect(page.getByRole("heading", { name: "Needs you" })).toBeVisible();
  await expect.poll(() => sashValue(page.getByRole("separator", { name: ISSUES_PRS }))).toBe(55);
});

test.afterEach(async () => {
  if (!violations) return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

function pane(page: Page, id: string): Locator {
  return page.locator(`[data-pane="${id}"]`);
}

async function box(locator: Locator) {
  const b = await locator.boundingBox();
  if (!b) throw new Error("not laid out");
  return b;
}

async function sashValue(sash: Locator): Promise<number> {
  return Number(await sash.getAttribute("aria-valuenow"));
}

async function drag(page: Page, sash: Locator, dx: number, dy: number) {
  const b = await box(sash);
  const x = b.x + b.width / 2;
  const y = b.y + b.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx, y + dy, { steps: 5 });
  await page.mouse.up();
}

test("shows the stacked dispatch arrangement with no drag chrome", async ({ page }) => {
  const needs = await box(pane(page, "needs"));
  const initiatives = await box(pane(page, "initiatives"));
  const issues = await box(pane(page, "issues"));
  const prs = await box(pane(page, "prs"));
  expect(needs.y).toBeLessThan(initiatives.y);
  expect(initiatives.y).toBeLessThan(issues.y);
  expect(Math.round(issues.y)).toBe(Math.round(prs.y));
  expect(issues.x).toBeLessThan(prs.x);
  expect(issues.width).toBeGreaterThan(prs.width);
  await expect(page.locator(".dv-tabs-and-actions-container").first()).toBeHidden();
  for (const header of await page.locator(".dv-tabs-and-actions-container").all()) await expect(header).toBeHidden();
  await expect(page.locator("[draggable='true']")).toHaveCount(0);
});

test("every border resizes with the mouse", async ({ page }) => {
  const before = await box(pane(page, "needs"));
  await drag(page, page.getByRole("separator", { name: NEEDS_INIT }), 0, 60);
  expect((await box(pane(page, "needs"))).height).toBeCloseTo(before.height + 60, -1);

  const initiatives = await box(pane(page, "initiatives"));
  await drag(page, page.getByRole("separator", { name: INIT_ROW }), 0, 40);
  expect((await box(pane(page, "initiatives"))).height).toBeCloseTo(initiatives.height + 40, -1);

  const issues = await box(pane(page, "issues"));
  await drag(page, page.getByRole("separator", { name: ISSUES_PRS }), -120, 0);
  expect((await box(pane(page, "issues"))).width).toBeCloseTo(issues.width - 120, -1);
});

test("borders clamp at the panes' bounds", async ({ page }) => {
  const needs = await box(pane(page, "needs"));
  await drag(page, page.getByRole("separator", { name: INIT_ROW }), 0, 900);
  expect((await box(page.locator(".dv-groupview").filter({ has: pane(page, "issues") }))).height).toBeCloseTo(120, 0);
  expect((await box(pane(page, "needs"))).height).toBeCloseTo(needs.height, 0);
  await drag(page, page.getByRole("separator", { name: ISSUES_PRS }), 2000, 0);
  expect((await box(pane(page, "prs"))).width).toBeGreaterThanOrEqual(150);
});

test("borders nudge from the keyboard and reset on double-click or Enter", async ({ page }) => {
  const sash = page.getByRole("separator", { name: ISSUES_PRS });
  const start = await box(pane(page, "issues"));
  await sash.focus();
  await page.keyboard.press("ArrowRight");
  expect((await box(pane(page, "issues"))).width).toBeCloseTo(start.width + 16, 0);
  await page.keyboard.press("Shift+ArrowLeft");
  expect((await box(pane(page, "issues"))).width).toBeCloseTo(start.width - 48, 0);
  await expect(sash).toBeFocused();

  await sash.dblclick();
  expect((await box(pane(page, "issues"))).width).toBeCloseTo(start.width, -1);

  const needs = page.getByRole("separator", { name: NEEDS_INIT });
  const needsStart = await box(pane(page, "needs"));
  await needs.focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  expect((await box(pane(page, "needs"))).height).toBeCloseTo(needsStart.height + 32, 0);
  await page.keyboard.press("Enter");
  expect((await box(pane(page, "needs"))).height).toBeCloseTo(needsStart.height, -1);
});

test("a reset puts the border back even when the drag pushed past a neighbour's bound", async ({ page }) => {
  const start = await box(pane(page, "needs"));
  const sash = page.getByRole("separator", { name: NEEDS_INIT });
  await drag(page, sash, 0, 260);
  expect((await box(pane(page, "needs"))).height).toBeGreaterThan(start.height + 150);
  await sash.focus();
  await page.keyboard.press("Enter");
  expect((await box(pane(page, "needs"))).height).toBeCloseTo(start.height, -1);
});

test("a pane collapses to its summary bar and its siblings take the space", async ({ page }) => {
  const needs = pane(page, "needs");
  const before = await box(needs);
  const issuesBefore = await box(pane(page, "issues"));
  await page.getByRole("button", { name: "Collapse Needs you" }).click();
  await expect(needs).toHaveAttribute("data-folded", "height");
  expect((await box(needs)).height).toBe(COLLAPSED_FRAME);
  await expect(needs.locator(".pane-count")).toHaveText("40");
  await expect(needs.getByRole("img", { name: "1 blocker" })).toBeVisible();
  await expect(needs.getByRole("img", { name: "39 decisions" })).toBeVisible();
  expect((await box(pane(page, "issues"))).height).toBeGreaterThan(issuesBefore.height + before.height - COLLAPSED_FRAME - 4);

  await page.getByRole("button", { name: "Expand Needs you" }).click();
  await expect(needs).not.toHaveAttribute("data-folded");
  expect((await box(needs)).height).toBeCloseTo(before.height, 0);
});

test("a side-by-side pane collapses to a rail", async ({ page }) => {
  const prs = pane(page, "prs");
  const before = await box(prs);
  const issues = await box(pane(page, "issues"));
  await page.getByRole("button", { name: "Collapse PRs in progress" }).click();
  await expect(prs).toHaveAttribute("data-folded", "width");
  expect((await box(prs)).width).toBe(COLLAPSED_FRAME);
  expect((await box(pane(page, "issues"))).width).toBeGreaterThan(issues.width + before.width - COLLAPSED_FRAME - 4);
  await page.getByRole("button", { name: "Expand PRs in progress" }).click();
  expect((await box(prs)).width).toBeCloseTo(before.width, 0);
});

test("a pane maximizes in place and Esc restores it with its scroll kept", async ({ page }) => {
  await pane(page, "needs").getByRole("button", { name: "Show all 40" }).click();
  const body = pane(page, "needs").locator(".pane-body");
  await body.evaluate((el) => {
    el.scrollTop = 240;
  });
  const before = await box(pane(page, "needs"));

  await page.getByRole("button", { name: "Maximize Needs you" }).click();
  await expect(page.getByRole("button", { name: "Restore Needs you" })).toHaveAttribute("aria-pressed", "true");
  await expect(pane(page, "initiatives")).toBeHidden();
  await expect(pane(page, "prs")).toBeHidden();
  expect((await box(pane(page, "needs"))).height).toBeGreaterThan(before.height * 2);
  expect(await body.evaluate((el) => el.scrollTop)).toBe(240);

  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Maximize Needs you" })).toHaveAttribute("aria-pressed", "false");
  await expect(pane(page, "prs")).toBeVisible();
  expect((await box(pane(page, "needs"))).height).toBeCloseTo(before.height, 0);
  await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBe(240);
});

test("Initiatives fills the workbench when maximized and gets its height back on Restore", async ({ page }) => {
  const dock = await box(page.locator(".bench-dock"));
  const before = await box(pane(page, "initiatives"));
  await page.getByRole("button", { name: "Maximize Initiatives" }).click();
  expect((await box(pane(page, "initiatives"))).height).toBeGreaterThan(dock.height - 40);
  await page.keyboard.press("Escape");
  expect((await box(pane(page, "initiatives"))).height).toBeCloseTo(before.height, 0);
});

test("collapsing both panes of a row folds the row and returns its height", async ({ page }) => {
  const needs = await box(pane(page, "needs"));
  const initiatives = await box(pane(page, "initiatives"));
  const prs = await box(pane(page, "prs"));
  await page.getByRole("button", { name: "Collapse Issues in progress" }).click();
  await page.getByRole("button", { name: "Collapse PRs in progress" }).click();
  for (const id of ["issues", "prs"]) {
    await expect(pane(page, id)).toHaveAttribute("data-folded", "height");
    expect((await box(pane(page, id))).height).toBe(COLLAPSED_FRAME);
  }
  const grown = (await box(pane(page, "initiatives"))).height;
  expect(grown).toBeGreaterThan(initiatives.height + 20);
  expect((await box(pane(page, "needs"))).height).toBeGreaterThanOrEqual(needs.height - 1);
  expect(grown + (await box(pane(page, "needs"))).height).toBeGreaterThan(needs.height + initiatives.height + prs.height - COLLAPSED_FRAME - 8);
  expect((await box(pane(page, "needs"))).width).toBeCloseTo(needs.width, 0);

  await page.getByRole("button", { name: "Expand PRs in progress" }).click();
  await expect(pane(page, "issues")).toHaveAttribute("data-folded", "width");
  expect((await box(pane(page, "prs"))).height).toBeCloseTo(prs.height, 0);
});

test("a collapsed pane keeps its scroll when it expands", async ({ page }) => {
  const body = pane(page, "needs").locator(".pane-body");
  await body.evaluate((el) => {
    el.scrollTop = 200;
  });
  await page.getByRole("button", { name: "Collapse Needs you" }).click();
  await page.getByRole("button", { name: "Expand Needs you" }).click();
  await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBe(200);
});

test("a hidden pane keeps its scroll while another is maximized", async ({ page }) => {
  const body = pane(page, "needs").locator(".pane-body");
  await body.evaluate((el) => {
    el.scrollTop = 160;
  });
  await page.getByRole("button", { name: "Maximize PRs in progress" }).click();
  await expect(pane(page, "needs")).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(pane(page, "needs")).toBeVisible();
  await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBe(160);
});

test.describe("workspace sidebar", () => {
  test.beforeEach(async ({ page }) => {
    await pickLayout(page, "workspace");
    await expect(page.getByRole("navigation", { name: "Workspace" })).toBeVisible();
  });

  test("[ folds the sidebar to an icon rail and back, and the dock reclaims the width", async ({ page }) => {
    const nav = page.getByRole("navigation", { name: "Workspace" });
    const open = await box(nav);
    const dock = await box(pane(page, "needs"));
    await page.keyboard.press("[");
    await expect(nav).toHaveAttribute("data-rail", "");
    expect((await box(nav)).width).toBeLessThan(open.width / 2);
    await expect.poll(async () => (await box(pane(page, "needs"))).width).toBeGreaterThan(dock.width + 100);
    await expect(nav.getByRole("button", { name: "Needs you" })).toBeVisible();
    await page.keyboard.press("[");
    await expect(nav).not.toHaveAttribute("data-rail");
  });

  test("a sidebar entry brings back a collapsed pane", async ({ page }) => {
    await page.getByRole("button", { name: "Collapse Needs you" }).click();
    await page.getByRole("navigation", { name: "Workspace" }).getByRole("button", { name: /Needs you/ }).click();
    await expect(pane(page, "needs")).not.toHaveAttribute("data-folded");
  });
});

test("a pane reflows to its own width", async ({ page }) => {
  await pane(page, "prs").getByRole("button", { name: /^Merged,/ }).click();
  const summary = pane(page, "prs").locator(".pane-summary-text");
  await expect(summary).toContainText("Merged");
  await expect(summary).toBeVisible();
  await drag(page, page.getByRole("separator", { name: ISSUES_PRS }), 360, 0);
  expect((await box(pane(page, "prs"))).width).toBeLessThan(380);
  await expect(summary).toBeHidden();
  await expect(pane(page, "issues").locator(".pane-signal-word").first()).toBeVisible();
  await drag(page, page.getByRole("separator", { name: ISSUES_PRS }), -360, 0);
  await expect(summary).toBeVisible();
});

test("the light theme keeps the workbench styled", async ({ page }) => {
  await fromMenu(page, /^Theme: Dark/);
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  const bg = await pane(page, "needs").evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(bg).toBe("rgb(255, 255, 255)");
});
