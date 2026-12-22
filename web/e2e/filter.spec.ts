import { expect, test, type Page } from "@playwright/test";
import { contrast, openFilters, pane, phoneSection, showEveryDecision, watchCsp } from "./board";
import { filterBoard, serveFiltered } from "./filter-helpers";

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

const NO_MATCH: Record<string, string> = {
  needs: "No cards match the filter.",
  initiatives: "No initiatives match the filter.",
  issues: "No open tickets match the filter.",
  prs: "No pull requests match the filter.",
};
const TABS: Record<string, string> = { needs: "Needs you", initiatives: "Initiatives", issues: "Issues in progress", prs: "PRs in progress" };

const search = (page: Page) => page.getByRole("searchbox", { name: "Search the board" });

async function open(page: Page) {
  await page.goto("./");
  await expect(pane(page, "needs").or(page.getByRole("tablist", { name: "Board sections" })).first()).toBeVisible();
  await openFilters(page);
  await expect(search(page)).toBeVisible();
  await expect(pane(page, "needs").locator("article.nc").first()).toBeVisible();
}

async function leaveFilters(page: Page) {
  const sheet = page.getByRole("dialog", { name: "Search and filters" });
  if (await sheet.isVisible()) await sheet.getByRole("button", { name: "Done", exact: true }).click();
  await expect(sheet).toBeHidden();
}

async function showPane(page: Page, id: string, isMobile: boolean) {
  if (!isMobile) return pane(page, id);
  await leaveFilters(page);
  await phoneSection(page, new RegExp(`^${TABS[id]}`));
  if (id === "needs") await showEveryDecision(page);
  return pane(page, id);
}

test("a search reaches every pane and says when nothing matches", async ({ page, isMobile }) => {
  await serveFiltered(page, filterBoard());
  await open(page);
  await search(page).fill("zzzqqq");
  await expect(page.getByText("Nothing on the board matches “zzzqqq”.")).toBeVisible();
  for (const id of Object.keys(NO_MATCH)) {
    const p = await showPane(page, id, isMobile);
    await expect(p.getByText(NO_MATCH[id]!)).toBeVisible();
  }
  if (!isMobile) {
    await expect(pane(page, "needs").locator(".pane-count")).toHaveText("0/2");
    await expect(pane(page, "issues").locator(".pane-count")).toHaveText("0/3");
  }

  await openFilters(page);
  await search(page).fill("gizmo");
  await expect(page.getByText(/Nothing on the board matches/)).toBeHidden();
  const needs = await showPane(page, "needs", isMobile);
  await expect(needs.locator("article.nc")).toHaveCount(1);
  await expect(needs.locator("article.nc")).toHaveAttribute("data-card", "c2");
  const prs = await showPane(page, "prs", isMobile);
  await expect(prs.locator(".pr-row")).toHaveCount(1);
  const issues = await showPane(page, "issues", isMobile);
  await expect(issues.locator(".ix-row")).toHaveCount(1);
  if (!isMobile) await expect(pane(page, "prs").locator(".pane-count")).toHaveText("1/2");

  await openFilters(page);
  await search(page).fill("#605");
  await expect(page.getByText("Nothing on the board matches #605.")).toBeVisible();
  await search(page).fill("acme/widgets#605");
  await expect(page.getByRole("link", { name: "Open acme/widgets#605 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/605");

  await search(page).press("Escape");
  await expect(search(page)).toHaveValue("");
  await expect((await showPane(page, "needs", isMobile)).locator("article.nc")).toHaveCount(2);
});

test("/ focuses the search and a facet narrows the cards", async ({ page, isMobile }) => {
  await serveFiltered(page, filterBoard());
  await open(page);
  await page.locator("body").click({ position: { x: 1, y: 1 } });
  await page.keyboard.press("/");
  await expect(search(page)).toBeFocused();
  await search(page).press("Tab");

  await page.getByRole("button", { name: "Card kind filter" }).click();
  const pop = page.getByRole("group", { name: "Card kind filter" });
  await expect(pop.getByRole("textbox", { name: "Find a card kind" })).toBeFocused();
  await pop.getByRole("textbox", { name: "Find a card kind" }).fill("block");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Card kind filter, 1 selected" })).toHaveText("Card kind: blocker");
  await page.keyboard.press("Escape");
  await expect(pop).toBeHidden();
  await expect(pane(page, "needs").locator("article.nc")).toHaveCount(1);
  await page.getByRole("button", { name: /^Clear filters/ }).click();
  await expect((await showPane(page, "needs", isMobile)).locator("article.nc")).toHaveCount(2);
});

test("saves, restores and deletes a context", async ({ page, isMobile }) => {
  const contexts = await serveFiltered(page, filterBoard());
  await open(page);
  await search(page).fill("gizmo");
  const btn = page.getByRole("button", { name: /^Context:/ });
  await expect(btn).toHaveText("Context: Unsaved filter");
  await btn.click();
  const menu = page.getByRole("group", { name: "Contexts" });
  await menu.getByRole("button", { name: "Save filter as a new context" }).click();
  await menu.getByRole("textbox", { name: "Name for this filter" }).fill("All");
  await page.keyboard.press("Enter");
  await expect(menu.getByRole("alert")).toHaveText("A context cannot be named All.");
  await menu.getByRole("textbox", { name: "Name for this filter" }).fill("Gizmo");
  await page.keyboard.press("Enter");
  await expect(btn).toHaveText("Context: Gizmo");
  await expect(menu).toBeHidden();
  expect(contexts.calls.filter((c) => c.method === "PUT").at(-1)?.body).toEqual({
    name: "Gizmo",
    spec: { projects: [], statuses: [], kinds: [], q: "gizmo" },
  });

  await page.reload();
  if (isMobile) await expect(page.getByRole("button", { name: /^Search and filters/ })).toHaveAccessibleName(/^Search and filters, 1 on/);
  await openFilters(page);
  await expect(btn).toHaveText("Context: Gizmo");
  await expect(search(page)).toHaveValue("gizmo");
  await expect(pane(page, "needs").locator("article.nc")).toHaveCount(1);

  await btn.click();
  await menu.getByRole("button", { name: "Delete Gizmo" }).click();
  await menu.getByRole("button", { name: "Click again to delete Gizmo" }).click();
  await expect(btn).toHaveText("Context: All");
  expect(contexts.calls.at(-1)?.method).toBe("DELETE");
  await expect((await showPane(page, "needs", isMobile)).locator("article.nc")).toHaveCount(2);
});

for (const [theme, layout] of [["dark", "dispatch"], ["light", "dispatch"], ["dark", "workspace"], ["light", "workspace"]] as const) {
  test(`filter bar text keeps AA contrast in ${theme} ${layout}`, async ({ page }) => {
    await serveFiltered(page, filterBoard());
    await open(page);
    await page.evaluate(
      ([t, l]) => {
        document.documentElement.setAttribute("data-theme", t);
        document.documentElement.setAttribute("data-layout", l);
      },
      [theme, layout] as const,
    );
    await page.locator(".fb-search").evaluate((box) => {
      const q = box.querySelector("input");
      const probe = document.createElement("span");
      probe.className = "placeholder-probe";
      probe.textContent = q?.placeholder ?? "";
      probe.style.color = q ? getComputedStyle(q, "::placeholder").color : "";
      q?.parentElement?.insertBefore(probe, q);
      if (q) probe.style.background = getComputedStyle(q).backgroundColor;
    });
    expect(await contrast(page.locator(".placeholder-probe"))).toBeGreaterThanOrEqual(4.5);
    await page.locator(".placeholder-probe").evaluate((el) => el.remove());
    await search(page).fill("zzzqqq");
    const miss = page.locator(".fb-miss span");
    await expect(miss).toBeVisible();
    await page.getByRole("button", { name: "Status filter" }).click();
    const opt = page.getByRole("group", { name: "Status filter" }).locator(".fb-opt span").first();
    await expect(opt).toBeVisible();
    const checks = [
      page.getByRole("button", { name: /^Context:/ }),
      page.getByRole("button", { name: "Card kind filter" }),
      page.getByRole("button", { name: /^Clear filters/ }),
      search(page),
      miss,
      opt,
    ];
    for (const l of checks) expect(await contrast(l), await l.evaluate((el) => el.outerHTML.slice(0, 80))).toBeGreaterThanOrEqual(4.5);
    await page.keyboard.press("Escape");
    await search(page).fill("");
    await page.getByRole("button", { name: "Card kind filter" }).click();
    await page.getByRole("group", { name: "Card kind filter" }).getByRole("checkbox", { name: "blocker" }).check();
    const on = page.getByRole("button", { name: "Card kind filter, 1 selected" });
    expect(await contrast(on)).toBeGreaterThanOrEqual(4.5);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  });
}

test("the search and its results survive maximize, restore, collapse and expand", async ({ page, isMobile }) => {
  test.skip(isMobile, "dock controls run on desktop");
  await serveFiltered(page, filterBoard());
  await open(page);
  await search(page).fill("gizmo");
  const issues = pane(page, "issues");
  await expect(issues.locator(".ix-row")).toHaveCount(1);
  await issues.getByRole("button", { name: "Maximize Issues in progress" }).click();
  await expect(issues.locator(".ix-row")).toHaveCount(1);
  await page.locator("body").press("Escape");
  await expect(issues.getByRole("button", { name: "Maximize Issues in progress" })).toBeVisible();
  await expect(search(page)).toHaveValue("gizmo");
  await issues.getByRole("button", { name: "Collapse Issues in progress" }).click();
  await expect(issues.locator(".pane-count")).toHaveText("1/3");
  await issues.getByRole("button", { name: "Expand Issues in progress" }).click();
  await expect(issues.locator(".ix-row")).toHaveCount(1);
  await expect(search(page)).toHaveValue("gizmo");
});

test("a long context name and project label stay inside a phone-width bar", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await serveFiltered(page, filterBoard());
  await open(page);
  await search(page).fill("gizmo");
  const btn = page.getByRole("button", { name: /^Context:/ });
  await btn.click();
  const menu = page.getByRole("group", { name: "Contexts" });
  await menu.getByRole("button", { name: "Save filter as a new context" }).click();
  const name = "W".repeat(60);
  await menu.getByRole("textbox", { name: "Name for this filter" }).fill(name);
  await page.keyboard.press("Enter");
  await expect(btn).toHaveAccessibleName(`Context: ${name}`);
  await search(page).fill("gizmo crash");
  await btn.click();
  await expect(menu.getByRole("button", { name: `Save filter to ${name}` })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  const box = await btn.boundingBox();
  expect((box?.x ?? 0) + (box?.width ?? 0)).toBeLessThanOrEqual(390);
});
