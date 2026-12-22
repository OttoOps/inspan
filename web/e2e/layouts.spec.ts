import { expect, test, type Locator, type Page } from "@playwright/test";
import { boardState, FakeLayouts, fromMenu, gateCards, holdStream, liveStream, menuItem, phoneSection, PICKED_AT, pickLayout, sectionSheet, serveBoard, serveLayouts, watchCsp } from "./board";
import { flowOf } from "./flow";

let violations: (() => Promise<string[]>) | null = null;
let layouts = new FakeLayouts();

async function open(page: Page, width = 1400) {
  await page.setViewportSize({ width, height: 900 });
  violations = await watchCsp(page);
  await serveBoard(page, boardState(gateCards(3)), layouts);
  await page.goto("./");
}

test.beforeEach(() => {
  layouts = new FakeLayouts();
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

function group(page: Page, id: string): Locator {
  return page.locator(".dv-groupview").filter({ has: pane(page, id) });
}

function tab(page: Page, title: string): Locator {
  return page.locator(".dv-tab").filter({ hasText: title });
}

function stack(page: Page, title: string): Locator {
  return page.locator(".dv-groupview").filter({ has: tab(page, title) });
}

async function box(locator: Locator) {
  const b = await locator.boundingBox();
  if (!b) throw new Error("not laid out");
  return b;
}

async function ready(page: Page) {
  await expect(page.getByRole("heading", { name: "Needs you" })).toBeVisible();
}

async function settled(page: Page) {
  await page.evaluate(
    () =>
      new Promise<void>((resolve) => {
        const rects = () =>
          JSON.stringify([...document.querySelectorAll(".dv-groupview, .dv-tab")].map((el) => {
            const r = el.getBoundingClientRect();
            return [r.x, r.y, r.width, r.height];
          }));
        let last = rects();
        let still = 0;
        const tick = () => {
          const now = rects();
          still = now === last ? still + 1 : 0;
          last = now;
          if (still >= 3) resolve();
          else requestAnimationFrame(tick);
        };
        requestAnimationFrame(tick);
      }),
  );
}

async function editLayout(page: Page) {
  await fromMenu(page, "Edit layout");
  await expect(page.getByRole("toolbar", { name: "Edit layout" })).toBeVisible();
  await settled(page);
}

async function dragTab(page: Page, title: string, target: Locator, fx: number, fy: number) {
  const from = await box(tab(page, title));
  const to = await box(target);
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(from.x + from.width / 2 + 10, from.y + from.height / 2 + 10, { steps: 4 });
  await page.mouse.move(to.x + to.width * fx, to.y + to.height * fy, { steps: 12 });
  await page.mouse.up();
  await settled(page);
}

async function openFlow(page: Page, width: number, options: Record<string, string[]> = {}) {
  await page.setViewportSize({ width, height: 900 });
  violations = await watchCsp(page);
  const cards = gateCards(4).map((c, i) => ({ ...c, link: `https://app.t3.codes/threads/p/t${i}`, options: options[c.id] ?? c.options }));
  const state = { ...boardState(cards), flow: true };
  await serveBoard(page, state);
  await holdStream(page, state);
  await serveLayouts(page, layouts);
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: flowOf([0, 0, 0, 0], 1) }));
  await page.goto("./");
}

async function fourColumns(page: Page, workspace: boolean, needsLast = false) {
  if (workspace) await pickLayout(page, "workspace");
  await editLayout(page);
  await page.getByLabel("Presets").selectOption({ label: "Classic 3-Column" });
  await page.getByRole("group", { name: "Panes on the board" }).getByRole("button", { name: "Initiatives" }).click();
  await expect(tab(page, "Initiatives")).toBeVisible();
  await dragTab(page, "Initiatives", pane(page, "prs"), 0.95, 0.5);
  if (needsLast) await dragTab(page, "Needs you", pane(page, "initiatives"), 0.95, 0.5);
  await page.getByRole("toolbar", { name: "Edit layout" }).getByRole("button", { name: "Done" }).click();
}

function inDock(page: Page, label: string): Promise<boolean> {
  return page.evaluate((name) => {
    const d = document.querySelector<HTMLElement>(".bench-dock")!;
    const left = d.getBoundingClientRect().left + d.clientLeft;
    const r = document.querySelector(`button[aria-label="${name}"]`)?.getBoundingClientRect();
    return !!r && r.left >= left && r.right <= left + d.clientWidth;
  }, label);
}

function savedDesktop() {
  return layouts.buckets.get("desktop");
}

async function savedLast(page: Page) {
  const shown = () => page.evaluate(() => JSON.stringify(JSON.parse(localStorage.getItem("inspan.layout.desktop") ?? "{}").layout ?? null));
  await expect.poll(async () => JSON.stringify(savedDesktop()?.layout ?? null) === (await shown())).toBe(true);
}

async function hiddenHeaders(page: Page) {
  for (const header of await page.locator(".dv-tabs-and-actions-container").all()) await expect(header).toBeHidden();
  await expect(page.locator("[draggable='true']")).toHaveCount(0);
}

test.describe("desktop", () => {
  test.skip(({ isMobile }) => isMobile, "Edit Layout runs at desktop width");

  for (const theme of ["dark", "light"] as const) {
    test(`Edit Layout shows drag tabs and pane toggles, and Done hides them in ${theme}`, async ({ page }) => {
      await open(page);
      await ready(page);
      if (theme === "light") {
        await fromMenu(page, /^Theme: Dark/);
        await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
      }
      await hiddenHeaders(page);
      await editLayout(page);
      for (const title of ["Needs you", "Initiatives", "Issues in progress", "PRs in progress"]) {
        await expect(tab(page, title)).toBeVisible();
        await expect(page.getByRole("group", { name: "Panes on the board" }).getByRole("button", { name: title })).toHaveAttribute(
          "aria-pressed",
          "true",
        );
      }
      await expect(page.getByRole("button", { name: "Maximize Needs you" })).toBeDisabled();
      await expect(page.locator(".dv-default-tab-action").first()).toBeHidden();
      await page.getByRole("button", { name: "Done" }).click();
      await expect(page.getByRole("toolbar", { name: "Edit layout" })).toBeHidden();
      await hiddenHeaders(page);
      expect(layouts.puts).toEqual([]);
    });
  }

  test("a dragged pane stacks as a tab and the stack comes back after a reload", async ({ page }) => {
    await open(page);
    await ready(page);
    await editLayout(page);
    await dragTab(page, "PRs in progress", pane(page, "needs"), 0.5, 0.6);
    await expect(stack(page, "Needs you").locator(".dv-tab")).toHaveCount(2);
    await expect(stack(page, "Needs you")).toContainText("PRs in progress");
    await expect.poll(() => JSON.stringify(savedDesktop()?.layout ?? null)).toContain('"prs"');

    await page.getByRole("button", { name: "Done" }).click();
    await expect(stack(page, "Needs you").locator(".dv-tabs-and-actions-container")).toBeVisible();
    await expect(group(page, "issues").locator(".dv-tabs-and-actions-container")).toBeHidden();
    await expect(page.locator("[draggable='true']")).toHaveCount(0);

    await page.reload();
    await expect(tab(page, "PRs in progress")).toBeVisible();
    await expect(group(page, "issues").locator(".dv-tab")).toHaveCount(1);
    await expect(stack(page, "Needs you").locator(".dv-tab")).toHaveCount(2);
    await tab(page, "Needs you").click();
    await expect(pane(page, "needs")).toBeVisible();
  });

  test("a pane dropped on an edge splits beside its target", async ({ page }) => {
    await open(page);
    await ready(page);
    await editLayout(page);
    await dragTab(page, "Initiatives", pane(page, "needs"), 0.95, 0.5);
    const needs = await box(pane(page, "needs"));
    const initiatives = await box(pane(page, "initiatives"));
    expect(initiatives.x).toBeGreaterThan(needs.x + needs.width - 10);
    expect(Math.abs(initiatives.y - needs.y)).toBeLessThan(4);
    await expect.poll(() => savedDesktop() !== undefined).toBe(true);
  });

  test("hides and shows panes, and a hidden pane stays hidden after a reload", async ({ page }) => {
    await open(page);
    await ready(page);
    await editLayout(page);
    const toggles = page.getByRole("group", { name: "Panes on the board" });
    await toggles.getByRole("button", { name: "Initiatives" }).click();
    await expect(pane(page, "initiatives")).toHaveCount(0);
    await expect(toggles.getByRole("button", { name: "Initiatives" })).toHaveAttribute("aria-pressed", "false");
    await expect.poll(() => JSON.stringify(savedDesktop()?.layout ?? null)).toContain('"hidden":["initiatives"]');

    await page.reload();
    await ready(page);
    await expect(pane(page, "initiatives")).toHaveCount(0);
    await editLayout(page);
    await toggles.getByRole("button", { name: "Initiatives" }).click();
    await expect(pane(page, "initiatives")).toBeVisible();
    await expect.poll(() => JSON.stringify(savedDesktop()?.layout ?? null)).toContain('"hidden":[]');
  });

  test("a pane hidden just before a reload stays hidden", async ({ page }) => {
    await open(page);
    await ready(page);
    await editLayout(page);
    await page.getByRole("group", { name: "Panes on the board" }).getByRole("button", { name: "Initiatives" }).click();
    await page.reload();
    await ready(page);
    await expect(pane(page, "initiatives")).toHaveCount(0);
    expect(JSON.stringify(savedDesktop()?.layout ?? null)).toContain('"hidden":["initiatives"]');
  });

  test("a restored pane fits a narrow window", async ({ page }) => {
    await open(page, 800);
    await ready(page);
    await editLayout(page);
    await page.getByLabel("Presets").selectOption({ label: "Classic 3-Column" });
    await expect(pane(page, "initiatives")).toHaveCount(0);
    await page.getByRole("group", { name: "Panes on the board" }).getByRole("button", { name: "Initiatives" }).click();
    await expect(pane(page, "initiatives")).toBeVisible();
    const restored = await box(pane(page, "initiatives"));
    expect(restored.x + restored.width).toBeLessThanOrEqual(800);
  });

  for (const [coarse, workspace, narrow] of [[false, false, 760], [true, true, 852]] as const) {
    test(`scrolls a four-column dock sideways to every pane when it outgrows the window, ${coarse ? "coarse" : "fine"} pointer, ${workspace ? "Workspace" : "Dispatch"}`, async ({ page, context }) => {
      await open(page, 1000);
      await ready(page);
      if (coarse) {
        const cdp = await context.newCDPSession(page);
        await cdp.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
        await expect.poll(() => page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(true);
      }
      await fourColumns(page, workspace);
      const dock = page.locator(".bench-dock");
      const titles = ["Needs you", "Issues in progress", "PRs in progress", "Initiatives"];
      const xs = await Promise.all(["needs", "issues", "prs", "initiatives"].map(async (id) => (await box(pane(page, id))).x));
      expect(xs, "four columns, left to right").toEqual([...xs].sort((a, b) => a - b));
      expect(await dock.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
      await page.setViewportSize({ width: narrow, height: 900 });
      if (workspace) await expect(page.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
      await expect.poll(() => dock.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeGreaterThan(0);
      const tappable = (title: string) =>
        page.evaluate((name) => {
          const b = document.querySelector(`button[aria-label="${name}"]`)?.getBoundingClientRect();
          return !!b && document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2)?.closest("button")?.getAttribute("aria-label") === name;
        }, `Maximize ${title}`);
      const middle = await box(dock);
      await page.mouse.move(middle.x + middle.width / 2, middle.y + middle.height / 2);
      for (const [delta, reached] of [[2000, titles.slice(2)], [-2000, titles.slice(0, 2)]] as const) {
        await page.mouse.wheel(delta, 0);
        for (const title of reached) await expect.poll(() => tappable(title), `${title}: its Maximize button takes a tap after a sideways scroll`).toBe(true);
      }
      expect((await box(group(page, "needs"))).width).toBeGreaterThanOrEqual(coarse ? 260 : 240);
      if (workspace) {
        await dock.evaluate((el) => (el.scrollLeft = 0));
        await page.getByRole("navigation", { name: "Workspace" }).getByRole("button", { name: /^Initiatives/ }).click();
        await expect.poll(() => inDock(page, "Maximize Initiatives"), "picking Initiatives in the rail scrolls it into view").toBe(true);
      }
      await page.setViewportSize({ width: 1000, height: 900 });
      await expect.poll(() => dock.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
      await expect(dock).not.toHaveAttribute("data-overflow");
    });
  }

  test("scrolls a pane picked in the rail into view when the pick restores a maximized pane and folds the sidebar", async ({ page }) => {
    await open(page, 1090);
    await ready(page);
    await fourColumns(page, true);
    await page.getByRole("button", { name: "Maximize Needs you" }).click();
    await expect(page.getByRole("button", { name: "Restore Needs you" })).toBeVisible();
    await page.setViewportSize({ width: 830, height: 900 });
    await expect(page.getByRole("button", { name: "Collapse sidebar" })).toBeVisible();
    await page.getByRole("navigation", { name: "Workspace" }).getByRole("button", { name: /^Initiatives/ }).click();
    await expect(page.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
    await expect.poll(() => inDock(page, "Maximize Initiatives")).toBe(true);
  });

  test("hides the bottleneck tooltip once a sideways scroll takes its badge out of the dock, and leaves Escape to Edit layout", async ({ page }) => {
    await openFlow(page, 1000);
    await ready(page);
    await fourColumns(page, true);
    await page.setViewportSize({ width: 760, height: 900 });
    const expand = page.getByRole("button", { name: "Expand sidebar" });
    await expect(expand).toBeVisible();
    await expand.click();
    await expect(page.getByRole("button", { name: "Collapse sidebar" })).toBeVisible();
    await editLayout(page);
    const badge = pane(page, "needs").locator('article[data-card="c1"] .nc-bn');
    const tip = page.locator(".nc-bn-tip");
    await page.keyboard.press("Shift");
    await badge.focus();
    await expect(tip).toBeVisible();
    const issues = await box(pane(page, "issues"));
    await page.mouse.move(issues.x + issues.width / 2, issues.y + issues.height / 2);
    await page.mouse.wheel(2000, 0);
    const outside = () =>
      badge.evaluate((el) => {
        const d = document.querySelector<HTMLElement>(".bench-dock")!;
        return el.getBoundingClientRect().right <= d.getBoundingClientRect().left + d.clientLeft;
      });
    await expect.poll(outside).toBe(true);
    await expect(badge).toBeFocused();
    await expect(tip).toBeHidden();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("toolbar", { name: "Edit layout" }), "one Escape ends Edit layout").toBeHidden();
  });

  test("closes a card's More menu and hides its answer preview once a sideways scroll takes them out of the dock, and leaves Escape to Edit layout", async ({ page }) => {
    const long = "make the task files an input instead, rerun every suite against them, then ask for the merge again";
    await openFlow(page, 1000, { c1: ["merge", long] });
    await ready(page);
    await fourColumns(page, true);
    await page.setViewportSize({ width: 760, height: 900 });
    const expand = page.getByRole("button", { name: "Expand sidebar" });
    await expect(expand).toBeVisible();
    await expand.click();
    await expect(page.getByRole("button", { name: "Collapse sidebar" })).toBeVisible();
    const dock = page.locator(".bench-dock");
    const card = pane(page, "needs").locator('article[data-card="c1"]');
    const issues = await box(pane(page, "issues"));
    const sideways = async (dx: number) => {
      await page.mouse.move(issues.x + issues.width / 2, issues.y + issues.height / 2);
      await page.mouse.wheel(dx, 0);
    };
    const outside = () =>
      card.evaluate((el) => {
        const d = document.querySelector<HTMLElement>(".bench-dock")!;
        return el.getBoundingClientRect().right <= d.getBoundingClientRect().left + d.clientLeft;
      });

    const more = card.getByRole("button", { name: "More for c1 widgets#11" });
    await more.focus();
    await page.keyboard.press("ArrowDown");
    const menu = page.getByRole("menu", { name: "More for c1 widgets#11" });
    await expect(menu).toBeVisible();
    await sideways(2000);
    await expect.poll(outside).toBe(true);
    await expect(menu, "the More menu closes with its card out of the dock").toBeHidden();

    await sideways(-2000);
    await expect.poll(() => dock.evaluate((el) => el.scrollLeft)).toBe(0);
    await editLayout(page);
    const answer = card.locator(`[data-answer="${long}"]`);
    await expect(answer).toHaveClass(/nc-clamp/);
    const tip = page.getByRole("tooltip").filter({ hasText: long });
    await page.keyboard.press("Shift");
    await answer.focus();
    await expect(tip).toBeVisible();
    await sideways(2000);
    await expect.poll(outside).toBe(true);
    await expect(answer).toBeFocused();
    await expect(tip, "the answer preview hides with its answer out of the dock").toBeHidden();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("toolbar", { name: "Edit layout" }), "one Escape ends Edit layout").toBeHidden();
  });

  test("hides the bottleneck tooltip when expanding the sidebar pushes its badge out of the dock", async ({ page }) => {
    await openFlow(page, 1000);
    await ready(page);
    await fourColumns(page, true, true);
    await page.setViewportSize({ width: 760, height: 900 });
    await expect(page.getByRole("button", { name: "Expand sidebar" })).toBeVisible();
    const dock = page.locator(".bench-dock");
    await expect(dock).toHaveAttribute("data-overflow", "");
    const issues = await box(pane(page, "issues"));
    await page.mouse.move(issues.x + issues.width / 2, issues.y + issues.height / 2);
    await page.mouse.wheel(2000, 0);
    await expect.poll(() => dock.evaluate((el) => el.scrollLeft)).toBeGreaterThan(0);
    const badge = pane(page, "needs").locator('article[data-card="c1"] .nc-bn');
    const tip = page.locator(".nc-bn-tip");
    await page.keyboard.press("Shift");
    await badge.focus();
    await expect(tip).toBeVisible();
    await page.keyboard.press("[");
    await expect(page.getByRole("button", { name: "Collapse sidebar" })).toBeVisible();
    const outside = () =>
      badge.evaluate((el) => {
        const d = document.querySelector<HTMLElement>(".bench-dock")!;
        return el.getBoundingClientRect().left >= d.getBoundingClientRect().left + d.clientLeft + d.clientWidth;
      });
    await expect.poll(outside).toBe(true);
    await expect(badge).toBeFocused();
    await expect(tip).toBeHidden();
  });

  test("the Workspace sidebar highlight follows the tab shown in a stack", async ({ page }) => {
    await open(page);
    await ready(page);
    await pickLayout(page, "workspace");
    const nav = page.getByRole("navigation", { name: "Workspace" });
    await expect(nav).toBeVisible();
    await editLayout(page);
    await dragTab(page, "PRs in progress", pane(page, "needs"), 0.5, 0.6);
    await expect(stack(page, "Needs you").locator(".dv-tab")).toHaveCount(2);
    await page.getByRole("button", { name: "Done" }).click();
    const current = nav.locator('[aria-current="page"]');
    await nav.getByRole("button", { name: /^PRs in progress/ }).click();
    await expect(current).toHaveAccessibleName(/^PRs in progress/);
    await page.getByRole("link", { name: "Skip to Needs you" }).focus();
    await page.keyboard.press("Enter");
    await expect(pane(page, "needs")).toBeVisible();
    await expect(current).toHaveAccessibleName(/^Needs you/);
    await tab(page, "PRs in progress").click();
    await expect(current).toHaveAccessibleName(/^PRs in progress/);
    await nav.getByRole("button", { name: "Overview" }).click();
    await tab(page, "Needs you").click();
    await expect(current).toHaveAccessibleName("Overview");
  });

  test("Restore follows the tab shown in a maximized stack", async ({ page }) => {
    await open(page);
    await ready(page);
    await editLayout(page);
    await dragTab(page, "PRs in progress", pane(page, "needs"), 0.5, 0.6);
    await expect(stack(page, "Needs you").locator(".dv-tab")).toHaveCount(2);
    await page.getByRole("button", { name: "Done" }).click();
    await tab(page, "Needs you").click();
    await page.getByRole("button", { name: "Maximize Needs you" }).click();
    await expect(pane(page, "issues")).toBeHidden();
    await tab(page, "PRs in progress").click();
    await page.getByRole("button", { name: "Restore PRs in progress" }).click();
    await expect(pane(page, "issues")).toBeVisible();
  });

  test("keeps the last pane on the board", async ({ page }) => {
    await open(page);
    await ready(page);
    await editLayout(page);
    const toggles = page.getByRole("group", { name: "Panes on the board" });
    for (const title of ["Needs you", "Initiatives", "Issues in progress"]) await toggles.getByRole("button", { name: title }).click();
    await expect(toggles.getByRole("button", { name: "PRs in progress" })).toBeDisabled();
    await expect(pane(page, "prs")).toBeVisible();
  });

  test("switches between built-in presets and remembers the choice", async ({ page }) => {
    await open(page);
    await ready(page);
    await editLayout(page);
    const presets = page.getByLabel("Presets");
    await expect(presets).toHaveValue("stacked-dispatch");

    await presets.selectOption({ label: "Classic 3-Column" });
    const dock = await box(page.locator(".bench-dock"));
    await expect(pane(page, "initiatives")).toHaveCount(0);
    const needs = await box(pane(page, "needs"));
    const issues = await box(pane(page, "issues"));
    const prs = await box(pane(page, "prs"));
    expect(needs.height).toBeGreaterThan(dock.height * 0.9);
    expect(needs.x).toBeLessThan(issues.x);
    expect(issues.x).toBeLessThan(prs.x);
    expect(Math.round(issues.y)).toBe(Math.round(needs.y));
    await expect.poll(() => savedDesktop()?.active).toBe("classic-3-column");

    await page.reload();
    await ready(page);
    await expect(pane(page, "initiatives")).toHaveCount(0);
    expect((await box(pane(page, "needs"))).height).toBeGreaterThan(dock.height * 0.9);

    await editLayout(page);
    await presets.selectOption({ label: "Split Triage" });
    await expect(pane(page, "prs")).toHaveCount(0);
    const left = await box(pane(page, "needs"));
    const right = await box(pane(page, "issues"));
    expect(left.x).toBeLessThan(right.x);
    expect(right.height).toBeGreaterThan(dock.height * 0.9);
    await expect.poll(() => savedDesktop()?.active).toBe("split-triage");
  });

  test("a resized border comes back after a reload and Reset returns to the preset", async ({ page }) => {
    await open(page);
    await ready(page);
    const start = await box(pane(page, "needs"));
    const sash = page.getByRole("separator", { name: "Resize Needs you and Initiatives" });
    await sash.focus();
    for (let i = 0; i < 4; i += 1) await page.keyboard.press("ArrowDown");
    expect((await box(pane(page, "needs"))).height).toBeCloseTo(start.height + 64, 0);
    await savedLast(page);

    await page.reload();
    await ready(page);
    await expect.poll(async () => Math.round((await box(pane(page, "needs"))).height)).toBe(Math.round(start.height + 64));

    await editLayout(page);
    await page.getByRole("toolbar", { name: "Edit layout" }).getByRole("button", { name: "Reset", exact: true }).click();
    await page.getByRole("button", { name: "Done" }).click();
    await expect.poll(async () => Math.abs((await box(pane(page, "needs"))).height - start.height)).toBeLessThan(4);
    await expect.poll(() => layouts.puts.at(-1)?.body.layout).toBeNull();
  });

  test("saves a named preset and switches back to it", async ({ page }) => {
    await open(page);
    await ready(page);
    await editLayout(page);
    await page.getByRole("group", { name: "Panes on the board" }).getByRole("button", { name: "PRs in progress" }).click();
    await page.getByRole("button", { name: "Save preset" }).click();
    await page.getByLabel("Preset name").fill("Focus");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page.getByLabel("Preset name")).toBeHidden();
    await expect.poll(() => [...layouts.presets.values()].find((p) => p.name === "Focus")?.id).toMatch(/^focus-[a-z0-9]{5}$/);
    const id = [...layouts.presets.values()].find((p) => p.name === "Focus")?.id ?? "";
    await expect.poll(() => savedDesktop()?.active).toBe(id);

    const presets = page.getByLabel("Presets");
    await expect(presets).toHaveValue(id);
    await presets.selectOption({ label: "Stacked Dispatch" });
    await expect(pane(page, "prs")).toBeVisible();
    await expect.poll(() => savedDesktop()?.active).toBe("stacked-dispatch");
    await presets.selectOption({ label: "Focus" });
    await expect(pane(page, "prs")).toHaveCount(0);
    await expect.poll(() => savedDesktop()?.active).toBe(id);

    await page.reload();
    await ready(page);
    await expect(pane(page, "prs")).toHaveCount(0);
    await editLayout(page);
    await expect(presets).toHaveValue(id);
  });

  test("an unreadable saved layout falls back to Stacked Dispatch", async ({ page }) => {
    layouts.buckets.set("desktop", {
      bucket: "desktop",
      active: "stacked-dispatch",
      layout: { grid: { root: { type: "branch", data: [] } }, panels: { ghost: {} }, inspan: { schema: 0 } },
      updatedAt: null,
    });
    await open(page);
    await ready(page);
    for (const id of ["needs", "initiatives", "issues", "prs"]) await expect(pane(page, id)).toBeVisible();
    expect((await box(pane(page, "needs"))).y).toBeLessThan((await box(pane(page, "issues"))).y);
  });

  test("opens Glance when nothing is saved, and Stacked Dispatch is one pick away and stays after a reload", async ({ page }) => {
    layouts = new FakeLayouts(null);
    await open(page);
    await ready(page);
    await expect(page.locator(".bench")).toHaveAttribute("data-preset", "glance");
    await expect(pane(page, "initiatives")).toBeVisible();
    for (const name of ["Issues in progress", "PRs in progress"]) await expect(page.getByRole("tab", { name, exact: true })).toBeVisible();
    await expect(pane(page, "issues")).toHaveCount(0);
    expect(layouts.puts).toEqual([]);

    await editLayout(page);
    const presets = page.getByLabel("Presets");
    await expect(presets).toHaveValue("glance");
    await presets.selectOption({ label: "Stacked Dispatch" });
    for (const id of ["needs", "initiatives", "issues", "prs"]) await expect(pane(page, id)).toBeVisible();
    await expect.poll(() => savedDesktop()?.active).toBe("stacked-dispatch");

    await page.reload();
    await ready(page);
    await expect(page.locator(".bench")).toHaveAttribute("data-preset", "stacked-dispatch");
    for (const id of ["needs", "initiatives", "issues", "prs"]) await expect(pane(page, id)).toBeVisible();
  });

  test("Reset keeps a desktop with nothing saved on Glance, and a Stacked Dispatch pick on Stacked Dispatch", async ({ page }) => {
    layouts = new FakeLayouts(null);
    await open(page);
    await ready(page);
    await editLayout(page);
    const reset = page.getByRole("toolbar", { name: "Edit layout" }).getByRole("button", { name: "Reset", exact: true });
    await reset.click();
    await expect(page.locator(".bench")).toHaveAttribute("data-preset", "glance");
    await expect.poll(() => layouts.puts.at(-1)).toEqual({ id: "desktop", body: { version: 1, preset: "glance", layout: null } });

    await page.getByLabel("Presets").selectOption({ label: "Stacked Dispatch" });
    await expect.poll(() => savedDesktop()?.active).toBe("stacked-dispatch");
    await reset.click();
    await expect(page.locator(".bench")).toHaveAttribute("data-preset", "stacked-dispatch");
    await expect(pane(page, "prs")).toBeVisible();
    await expect.poll(() => layouts.puts.at(-1)).toEqual({ id: "desktop", body: { version: 1, preset: "stacked-dispatch", layout: null } });

    await page.reload();
    await ready(page);
    await expect(page.locator(".bench")).toHaveAttribute("data-preset", "stacked-dispatch");
  });

  test("keeps the Stacked Dispatch pick an older build saved and cached, and opens a width class it never saved in Glance", async ({ page }) => {
    layouts = new FakeLayouts(null);
    layouts.buckets.set("desktop", { bucket: "desktop", active: "stacked-dispatch", layout: null, updatedAt: PICKED_AT });
    await page.addInitScript(() => {
      for (const bucket of ["tablet", "desktop"]) {
        const key = `inspan.layout.${bucket}`;
        if (localStorage.getItem(key) === null) localStorage.setItem(key, JSON.stringify({ preset: "stacked-dispatch", layout: null }));
      }
    });
    await open(page);
    await ready(page);
    const bench = page.locator(".bench");
    await expect(bench).toHaveAttribute("data-preset", "stacked-dispatch");
    for (const id of ["needs", "initiatives", "issues", "prs"]) await expect(pane(page, id)).toBeVisible();

    await page.setViewportSize({ width: 1000, height: 900 });
    await expect(bench).toHaveAttribute("data-preset", "glance");
    await expect.poll(() => page.evaluate(() => localStorage.getItem("inspan.layout.tablet"))).toBe(JSON.stringify({ preset: "glance", layout: null }));
    await page.setViewportSize({ width: 1400, height: 900 });
    await expect(bench).toHaveAttribute("data-preset", "stacked-dispatch");

    await page.reload();
    await ready(page);
    await expect(bench).toHaveAttribute("data-preset", "stacked-dispatch");
    expect(layouts.puts).toEqual([]);
  });

  test("a phone-width window shows the tab bar and leaves the desktop layout alone", async ({ page }) => {
    await open(page);
    await ready(page);
    await editLayout(page);
    await page.getByLabel("Presets").selectOption({ label: "Classic 3-Column" });
    await expect.poll(() => savedDesktop()?.active).toBe("classic-3-column");
    const saved = JSON.stringify(savedDesktop());
    const puts = layouts.puts.length;

    await page.setViewportSize({ width: 390, height: 844 });
    await expect(page.locator("nav.phone-bar")).toBeVisible();
    await expect((await menuItem(page, "Show text labels"))).toBeVisible();
    await expect(page.getByRole("menuitemcheckbox", { name: "Edit layout" })).toHaveCount(0);
    await page.keyboard.press("Escape");
    await phoneSection(page, /^Initiatives/);
    await expect(page.locator("[role=tabpanel][data-pane]")).toHaveAttribute("data-pane", "initiatives");

    await page.setViewportSize({ width: 1400, height: 900 });
    await ready(page);
    await expect(pane(page, "initiatives")).toHaveCount(0);
    expect(layouts.puts.length).toBe(puts);
    expect(JSON.stringify(savedDesktop())).toBe(saved);
  });
});

const REFERENCE: readonly [number, number][] = [
  [1280, 800],
  [1440, 900],
  [1920, 1080],
];

async function firstRowWhole(page: Page) {
  const needs = pane(page, "needs");
  const view = await box(needs.locator(".pane-body"));
  const tiles = await needs.locator("article.nc").evaluateAll((els) => els.map((el) => el.getBoundingClientRect().toJSON() as DOMRect));
  const top = Math.min(...tiles.map((t) => t.top));
  const row = tiles.filter((t) => Math.abs(t.top - top) < 1);
  return row.length > 0 && row.every((t) => t.top >= view.y - 0.5 && t.bottom <= view.y + view.height + 0.5);
}

async function needsFits(page: Page) {
  return pane(page, "needs").locator(".pane-body").evaluate((el) => {
    const content = el.querySelector<HTMLElement>("[data-fit]");
    const style = getComputedStyle(el);
    const natural = (content?.getBoundingClientRect().height ?? 0) + parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
    return Math.abs(el.clientHeight - natural) <= 1.5;
  });
}

async function openLive(page: Page, width: number, height: number, cards: unknown[]) {
  await page.setViewportSize({ width, height });
  violations = await watchCsp(page);
  const state = boardState(cards);
  const emit = await liveStream(page, state);
  await serveBoard(page, state);
  await serveLayouts(page, layouts);
  await page.goto("./");
  await expect(pane(page, "needs")).toBeVisible();
  let rev = 1;
  return (next: unknown[]) => emit({ ...boardState(next), rev: (rev += 1) });
}

test.describe("Needs you fits its asks", () => {
  test.skip(({ isMobile }) => isMobile, "Stacked Dispatch runs at desktop width");

  for (const [width, height] of REFERENCE) {
    for (const layout of ["dispatch", "workspace"] as const) {
      test(`at ${width} x ${height} ${layout === "workspace" ? "with" : "without"} the sidebar, the first row stays whole for 0, 1, 2 and 6 asks`, async ({ page }) => {
        const emit = await openLive(page, width, height, []);
        await pickLayout(page, layout);
        await expect(page.getByRole("navigation", { name: "Workspace" })).toHaveCount(layout === "workspace" ? 1 : 0);
        await page.mouse.move(0, 0);
        const needs = pane(page, "needs");
        await expect(needs.locator(".all-clear")).toBeVisible();
        await expect.poll(() => needsFits(page)).toBe(true);
        expect((await box(group(page, "needs"))).height).toBeLessThan(120);

        for (const count of [1, 2]) {
          await emit(gateCards(count));
          await expect(needs.locator("article.nc")).toHaveCount(count);
          await expect.poll(() => needsFits(page)).toBe(true);
          expect(await firstRowWhole(page)).toBe(true);
        }

        await emit(gateCards(6));
        await expect(needs.locator("article.nc")).toHaveCount(4);
        await expect(needs.getByRole("button", { name: "Show all 6" })).toBeAttached();
        await expect.poll(() => firstRowWhole(page)).toBe(true);
        expect((await box(pane(page, "issues"))).height).toBeGreaterThanOrEqual(120);

        await emit([]);
        await expect(needs.locator(".all-clear")).toBeVisible();
        await expect.poll(async () => (await box(group(page, "needs"))).height).toBeLessThan(120);
      });
    }
  }

  test("Show all keeps the first row whole without shrinking the pane, and Show fewer fits again", async ({ page }) => {
    await openLive(page, 1920, 1080, gateCards(6));
    await page.mouse.move(0, 0);
    const needs = pane(page, "needs");
    await expect.poll(() => needsFits(page)).toBe(true);
    const short = (await box(group(page, "needs"))).height;
    await needs.getByRole("button", { name: "Show all 6" }).click();
    await expect(needs.locator("article.nc")).toHaveCount(6);
    await settled(page);
    expect((await box(group(page, "needs"))).height).toBeGreaterThanOrEqual(short - 0.5);
    expect(await firstRowWhole(page)).toBe(true);
    await needs.getByRole("button", { name: "Show fewer" }).click();
    await expect(needs.locator("article.nc")).toHaveCount(4);
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await page.mouse.move(0, 0);
    await expect.poll(async () => Math.round((await box(group(page, "needs"))).height)).toBe(Math.round(short));
  });

  const asked = [{ id: "ask-1", text: "Do we need a second pass?\nPlease check the batch.\nAny concerns?", at: "2026-12-01T10:20:00Z", atLocal: "", answer: null }];

  test("keeps a taller tile whole when it shares the first row with a shorter one", async ({ page }) => {
    const [tall, short] = gateCards(2);
    await openLive(page, 1440, 900, [{ ...tall, asked }, short]);
    await page.mouse.move(0, 0);
    await expect(pane(page, "needs").locator(".nc-asked")).toBeVisible();
    await expect.poll(() => firstRowWhole(page)).toBe(true);
    await expect.poll(() => needsFits(page)).toBe(true);
  });

  test("fits again when a live update moves a taller tile into the first row", async ({ page }) => {
    const cards = gateCards(7);
    const emit = await openLive(page, 1920, 1080, [...cards.slice(0, 5), { ...cards[5], asked }]);
    await pane(page, "needs").getByRole("button", { name: "Show all 6" }).click();
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await page.mouse.move(0, 0);
    await expect.poll(() => firstRowWhole(page)).toBe(true);
    await emit([...cards.slice(1, 5), { ...cards[5], asked }, cards[6]]);
    await expect(pane(page, "needs").locator('article[data-card="c6"]')).toBeAttached();
    await expect.poll(() => firstRowWhole(page)).toBe(true);
  });

  test("lets Initiatives give up room so a narrow dock shows the first row whole", async ({ page }) => {
    await openLive(page, 850, 800, gateCards(2));
    await page.mouse.move(0, 0);
    await expect.poll(() => firstRowWhole(page)).toBe(true);
    expect((await box(group(page, "issues"))).height).toBeGreaterThanOrEqual(120);
  });

  test("a preset saved while asks arrive keeps the height it was saved with", async ({ page }) => {
    const emit = await openLive(page, 1440, 900, []);
    await page.mouse.move(0, 0);
    await expect.poll(() => needsFits(page)).toBe(true);
    const saved = Math.round((await box(group(page, "needs"))).height);
    let release = () => {};
    const held = new Promise<void>((done) => (release = done));
    await page.route(/\/api\/board\/layouts\/quiet-/, async (route) => {
      await held;
      await layouts.handle(route);
    });
    await editLayout(page);
    await page.getByRole("button", { name: "Save preset" }).click();
    await page.getByLabel("Preset name").fill("Quiet");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await page.getByRole("button", { name: "Done" }).click();
    await page.mouse.move(0, 0);
    await emit(gateCards(2));
    await expect(pane(page, "needs").locator("article.nc")).toHaveCount(2);
    await settled(page);
    expect(Math.round((await box(group(page, "needs"))).height)).toBe(saved);
    release();
    await expect.poll(() => [...layouts.presets.values()].find((p) => p.name === "Quiet")?.id).toBeTruthy();
    const id = [...layouts.presets.values()].find((p) => p.name === "Quiet")?.id;
    await expect.poll(() => savedDesktop()?.active).toBe(id);
    await page.reload();
    await expect(pane(page, "needs").locator(".all-clear")).toBeVisible();
    await settled(page);
    expect((await box(group(page, "needs"))).height).toBeLessThan(saved + 40);
  });

  test("a resized Needs you keeps its height when asks arrive", async ({ page }) => {
    const emit = await openLive(page, 1440, 900, gateCards(1));
    await page.mouse.move(0, 0);
    await expect.poll(() => needsFits(page)).toBe(true);
    const sash = page.getByRole("separator", { name: "Resize Needs you and Initiatives" });
    await sash.focus();
    for (let i = 0; i < 4; i += 1) await page.keyboard.press("ArrowUp");
    await sash.blur();
    await settled(page);
    const sized = (await box(group(page, "needs"))).height;
    await emit([]);
    await expect(pane(page, "needs").locator(".all-clear")).toBeVisible();
    await emit(gateCards(2));
    await expect(pane(page, "needs").locator("article.nc")).toHaveCount(2);
    await settled(page);
    expect((await box(group(page, "needs"))).height).toBeCloseTo(sized, 0);
  });

  test("a saved layout keeps its Needs you height", async ({ page }) => {
    const emit = await openLive(page, 1440, 900, gateCards(1));
    await page.mouse.move(0, 0);
    const sash = page.getByRole("separator", { name: "Resize Needs you and Initiatives" });
    await sash.focus();
    for (let i = 0; i < 3; i += 1) await page.keyboard.press("ArrowDown");
    await savedLast(page);
    const saved = (await box(group(page, "needs"))).height;
    await page.reload();
    await ready(page);
    await page.mouse.move(0, 0);
    await expect.poll(async () => Math.round((await box(group(page, "needs"))).height)).toBe(Math.round(saved));
    await emit([]);
    await expect(pane(page, "needs").locator(".all-clear")).toBeVisible();
    await settled(page);
    expect(Math.round((await box(group(page, "needs"))).height)).toBe(Math.round(saved));
  });

  test("a collapsed Needs you stays folded through new asks and fits them when expanded", async ({ page }) => {
    const emit = await openLive(page, 1440, 900, []);
    await page.mouse.move(0, 0);
    await page.getByRole("button", { name: "Collapse Needs you" }).click();
    await page.mouse.move(0, 0);
    const folded = (await box(group(page, "needs"))).height;
    await emit(gateCards(2));
    await settled(page);
    expect((await box(group(page, "needs"))).height).toBeCloseTo(folded, 0);
    await page.getByRole("button", { name: "Expand Needs you" }).click();
    await page.mouse.move(0, 0);
    await expect(pane(page, "needs").locator("article.nc")).toHaveCount(2);
    await expect.poll(() => needsFits(page)).toBe(true);
    expect(await firstRowWhole(page)).toBe(true);
  });

  test("a maximized Needs you fills the dock and fits again on Restore", async ({ page }) => {
    const emit = await openLive(page, 1440, 900, gateCards(1));
    await page.mouse.move(0, 0);
    await page.getByRole("button", { name: "Maximize Needs you" }).click();
    await page.mouse.move(0, 0);
    const dock = await box(page.locator(".bench-dock"));
    await emit(gateCards(2));
    await settled(page);
    expect((await box(group(page, "needs"))).height).toBeGreaterThan(dock.height * 0.9);
    await page.getByRole("button", { name: "Restore Needs you" }).click();
    await page.mouse.move(0, 0);
    await expect.poll(() => needsFits(page)).toBe(true);
    await expect(pane(page, "issues")).toBeVisible();
  });
});

test.describe("Initiatives takes the height you give it", () => {
  test.skip(({ isMobile }) => isMobile, "Stacked Dispatch runs at desktop width");

  const INIT_ROW = "Resize Initiatives and Issues in progress, PRs in progress";
  const WORK_MIN = 120;
  const at = new Date().toISOString();
  const work = (n: number) => ({
    thread: `th-repo${n}`,
    label: `repo${n}#${n}`,
    issue: `acme/repo${n}#${n}`,
    repo: `acme/repo${n}`,
    title: `Synthetic ticket ${n}`,
    status: "running",
    done: false,
    workers: [],
    upAt: at,
    lastProgressAt: at,
    activeSlots: 1,
    pr: { url: `https://github.com/acme/repo${n}/pull/${n}`, number: n, state: "open", verdict: "review" },
  });

  async function openWork(page: Page, width: number, height: number, asks = 1) {
    await page.setViewportSize({ width, height });
    violations = await watchCsp(page);
    const tree = Array.from({ length: 18 }, (_, i) => work(i + 10));
    const state = { ...boardState(gateCards(asks)), tree, counts: { cards: asks, tickets: tree.length, running: tree.length, settled: 0, newIssues: 0 } };
    await serveBoard(page, state);
    await holdStream(page, state);
    await serveLayouts(page, layouts);
    await page.goto("./");
    await ready(page);
    await expect(pane(page, "initiatives").locator("tr[data-init]")).toHaveCount(18);
    await page.mouse.move(0, 0);
    await settled(page);
  }

  async function dragDown(page: Page, dy: number) {
    const b = await box(page.getByRole("separator", { name: INIT_ROW }));
    const x = b.x + b.width / 2;
    const y = b.y + b.height / 2;
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x, y + dy, { steps: 8 });
    await page.mouse.up();
    await page.mouse.move(0, 0);
    await settled(page);
  }

  const height = async (page: Page, id: string) => (await box(group(page, id))).height;

  for (const [width, tall, asks] of [
    [1400, 900, 1],
    [1280, 720, 0],
  ] as const) {
    test(`a drag at ${width} x ${tall} grows Initiatives past 320 px until the work row reaches its minimum, and a reload keeps it`, async ({ page }) => {
      await openWork(page, width, tall, asks);
      const needs = await height(page, "needs");
      const start = await height(page, "initiatives");
      expect(start).toBeLessThanOrEqual(170);
      const spare = (await height(page, "issues")) - WORK_MIN;
      expect(start + spare).toBeGreaterThan(330);

      await dragDown(page, spare - 8);
      expect(await height(page, "initiatives")).toBeCloseTo(start + spare - 8, 0);
      expect(await height(page, "initiatives")).toBeGreaterThan(320);
      expect(await height(page, "needs")).toBeCloseTo(needs, 0);

      await dragDown(page, 200);
      expect(await height(page, "issues")).toBeCloseTo(WORK_MIN, 0);
      expect(await height(page, "prs")).toBeCloseTo(WORK_MIN, 0);
      expect(await height(page, "initiatives")).toBeCloseTo(start + spare, 0);
      expect(await height(page, "needs")).toBeCloseTo(needs, 0);
      const grown = await height(page, "initiatives");
      await savedLast(page);

      await page.reload();
      await ready(page);
      await page.mouse.move(0, 0);
      await settled(page);
      expect(await height(page, "initiatives")).toBeCloseTo(grown, 0);
      expect(await height(page, "needs")).toBeCloseTo(needs, 0);
    });
  }

  test("Initiatives takes the room folded lower panes free, with Needs you kept, and gets its size back", async ({ page }) => {
    await openWork(page, 1400, 900);
    const start = await height(page, "initiatives");
    await dragDown(page, 400 - start);
    const sized = await height(page, "initiatives");
    expect(sized).toBeGreaterThan(320);
    const needs = await height(page, "needs");
    const row = await height(page, "issues");
    await page.getByRole("button", { name: "Collapse Issues in progress" }).click();
    await page.getByRole("button", { name: "Collapse PRs in progress" }).click();
    await page.mouse.move(0, 0);
    await settled(page);
    await expect(pane(page, "issues")).toHaveAttribute("data-folded", "height");
    expect(await height(page, "initiatives")).toBeGreaterThan(sized + row - 60);
    expect(await height(page, "needs")).toBeCloseTo(needs, 0);
    await expect(pane(page, "needs").locator("article.nc")).toBeInViewport();

    await page.getByRole("button", { name: "Expand PRs in progress" }).click();
    await page.getByRole("button", { name: "Expand Issues in progress" }).click();
    await page.mouse.move(0, 0);
    await settled(page);
    expect(await height(page, "initiatives")).toBeCloseTo(sized, 0);
    expect(await height(page, "needs")).toBeCloseTo(needs, 0);
  });

  async function drag(page: Page, name: string, dx: number, dy: number) {
    const b = await box(page.getByRole("separator", { name }));
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    await page.mouse.down();
    await page.mouse.move(b.x + b.width / 2 + dx, b.y + b.height / 2 + dy, { steps: 8 });
    await page.mouse.up();
    await page.mouse.move(0, 0);
    await settled(page);
  }

  test("a canceled divider drag saves nothing and leaves automatic fitting on", async ({ page }) => {
    await openWork(page, 1400, 900, 0);
    const start = { needs: await height(page, "needs"), initiatives: await height(page, "initiatives") };
    const b = await box(page.getByRole("separator", { name: "Resize Needs you and Initiatives" }));
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    await page.mouse.down({ button: "right" });
    await page.setViewportSize({ width: 1400, height: 800 });
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2 + 120, { steps: 8 });
    await page.mouse.up({ button: "right" });
    await page.keyboard.press("Escape");
    await page.mouse.move(0, 0);
    await settled(page);
    await page.setViewportSize({ width: 1400, height: 900 });
    await settled(page);
    expect(await height(page, "needs")).toBeCloseTo(start.needs, 0);
    expect(await height(page, "initiatives")).toBeCloseTo(start.initiatives, 0);
    await page.waitForTimeout(500);
    expect(layouts.puts).toEqual([]);
  });

  test("a middle-button press on a divider leaves the panes alone", async ({ page }) => {
    await openWork(page, 1400, 900, 0);
    const start = { needs: await height(page, "needs"), initiatives: await height(page, "initiatives") };
    const b = await box(page.getByRole("separator", { name: "Resize Needs you and Initiatives" }));
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    await page.mouse.down({ button: "middle" });
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2 + 120, { steps: 8 });
    await page.mouse.up({ button: "middle" });
    await page.mouse.move(0, 0);
    await settled(page);
    expect(await height(page, "needs")).toBeCloseTo(start.needs, 0);
    expect(await height(page, "initiatives")).toBeCloseTo(start.initiatives, 0);
    await page.waitForTimeout(500);
    expect(layouts.puts).toEqual([]);
  });

  for (const shrunk of [0, 720]) {
    test(`a drag while Issues and PRs are folded saves the heights their expand gives back${shrunk ? ` after the window shrinks to ${shrunk} px` : ""}`, async ({ page }) => {
      await openWork(page, 1400, 1200, 0);
      await page.getByRole("button", { name: "Collapse Issues in progress" }).click();
      await page.getByRole("button", { name: "Collapse PRs in progress" }).click();
      await page.mouse.move(0, 0);
      await settled(page);
      const before = layouts.puts.length;
      if (shrunk) {
        await page.setViewportSize({ width: 1400, height: shrunk });
        await settled(page);
        await drag(page, "Resize Needs you and Initiatives", 0, 120);
      } else {
        await drag(page, "Resize Needs you and Initiatives", 0, 600);
        expect(await height(page, "needs")).toBeGreaterThan(await height(page, "initiatives"));
      }
      await expect.poll(() => layouts.puts.length).toBeGreaterThan(before);
      await savedLast(page);
      await page.getByRole("button", { name: "Expand PRs in progress" }).click();
      await page.getByRole("button", { name: "Expand Issues in progress" }).click();
      await page.mouse.move(0, 0);
      await settled(page);
      const shown = { needs: await height(page, "needs"), initiatives: await height(page, "initiatives"), issues: await height(page, "issues") };

      await page.reload();
      await ready(page);
      await page.mouse.move(0, 0);
      await settled(page);
      await expect(pane(page, "issues")).not.toHaveAttribute("data-folded");
      expect(await height(page, "needs")).toBeCloseTo(shown.needs, 0);
      expect(await height(page, "initiatives")).toBeCloseTo(shown.initiatives, 0);
      expect(await height(page, "issues")).toBeCloseTo(shown.issues, 0);
    });
  }

  test("maximize, restore, a saved preset and Reset keep or drop a deliberate Initiatives height as they should", async ({ page }) => {
    await openWork(page, 1400, 900, 0);
    const start = await height(page, "initiatives");
    await dragDown(page, 480 - start);
    const sized = await height(page, "initiatives");
    expect(sized).toBeCloseTo(480, 0);

    for (const id of ["Initiatives", "Needs you"]) {
      await page.getByRole("button", { name: `Maximize ${id}` }).click();
      await page.keyboard.press("Escape");
      await page.mouse.move(0, 0);
      await settled(page);
      expect(await height(page, "initiatives")).toBeCloseTo(sized, 0);
    }

    await editLayout(page);
    await page.getByRole("button", { name: "Save preset" }).click();
    await page.getByLabel("Preset name").fill("Tall initiatives");
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await page.getByLabel("Presets").selectOption({ label: "Stacked Dispatch" });
    await page.getByRole("button", { name: "Done" }).click();
    await page.mouse.move(0, 0);
    await expect.poll(() => height(page, "initiatives")).toBeLessThan(sized / 2);

    await editLayout(page);
    await page.getByLabel("Presets").selectOption({ label: "Tall initiatives" });
    await page.getByRole("button", { name: "Done" }).click();
    await page.mouse.move(0, 0);
    await expect.poll(() => height(page, "initiatives")).toBeGreaterThan(400);

    await editLayout(page);
    await page.getByLabel("Presets").selectOption({ label: "Stacked Dispatch" });
    await page.getByRole("toolbar", { name: "Edit layout" }).getByRole("button", { name: "Reset", exact: true }).click();
    await page.getByRole("button", { name: "Done" }).click();
    await page.mouse.move(0, 0);
    await expect.poll(() => height(page, "initiatives")).toBeCloseTo(start, 0);
  });
});

test.describe("phone", () => {
  test.skip(({ isMobile }) => !isMobile, "the phone tab bar runs at 390 px");

  test("shows one pane at a time above the bar", async ({ page }) => {
    await open(page, 390);
    await expect(page.locator("nav.phone-bar")).toBeVisible();
    await expect((await sectionSheet(page)).getByRole("tab", { name: /^Needs you/ })).toHaveAttribute("aria-selected", "true");
    await expect(page.locator("[role=tabpanel][data-pane]")).toHaveAttribute("data-pane", "needs");
    await expect(page.locator(".dv-dockview")).toHaveCount(0);

    await phoneSection(page, /^Issues in progress/);
    await expect(page.locator("[role=tabpanel][data-pane]")).toHaveAttribute("data-pane", "issues");
    const sheet = await sectionSheet(page);
    await expect(sheet.getByRole("tab", { name: /^Issues in progress/ })).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(sheet.getByRole("tab", { name: /^PRs in progress/ })).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(sheet).toBeHidden();
    await expect(page.locator("[role=tabpanel][data-pane]")).toHaveAttribute("data-pane", "prs");

    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    expect(layouts.puts).toEqual([]);
  });

  test("keeps the bar when nothing is saved for any width class", async ({ page }) => {
    layouts = new FakeLayouts(null);
    await open(page, 390);
    await expect(page.locator("nav.phone-bar")).toBeVisible();
    await expect(page.locator("[role=tabpanel][data-pane]")).toHaveAttribute("data-pane", "needs");
    await expect(page.locator(".dv-dockview")).toHaveCount(0);
    await expect(page.locator(".nc-glance")).toHaveCount(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    expect(layouts.puts).toEqual([]);
  });

  test("shows the first Needs you tile whole for 0, 1, 2 and 6 asks", async ({ page }) => {
    const emit = await openLive(page, 390, 844, []);
    const needs = pane(page, "needs");
    await expect(needs.locator(".all-clear")).toBeVisible();
    for (const count of [1, 2, 6]) {
      await emit(gateCards(count));
      await expect(needs.locator("article.nc")).toHaveCount(1);
      const jumps = count - 1;
      await expect(needs.locator(".nc-jump")).toHaveCount(jumps);
      for (const jump of await needs.locator(".nc-jump").all()) await expect(jump).toBeVisible();
      expect(await firstRowWhole(page)).toBe(true);
    }
  });
});
