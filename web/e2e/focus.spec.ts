import { expect, test, type Page } from "@playwright/test";
import { boardState, FakeLayouts, gateCards, liveStream, pane, pickLayout, serveBoard, serveLayouts, showEveryDecision, watchCsp } from "./board";

const FOCUS = "Focus on Needs you";
const ISSUES_PRS = "Resize Issues in progress and PRs in progress";
const NEEDS_INIT = "Resize Needs you and Initiatives";

let violations: (() => Promise<string[]>) | null = null;

test.beforeEach(async ({ page, isMobile }, testInfo) => {
  test.skip(isMobile !== testInfo.title.startsWith("on a phone"), "focus mode runs on the desktop workbench");
  violations = await watchCsp(page);
});

test.afterEach(async ({}, testInfo) => {
  if (!violations || testInfo.status === "skipped") return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

interface Setup {
  layouts: FakeLayouts;
  emit: (next: unknown) => Promise<void>;
  state: ReturnType<typeof boardState>;
}

async function open(page: Page, cards: unknown[] = gateCards(6), layouts = new FakeLayouts(), size = { width: 1440, height: 900 }, extra = {}): Promise<Setup> {
  await page.setViewportSize(size);
  const state = { ...boardState(cards), ...extra };
  await serveBoard(page, state);
  await serveLayouts(page, layouts);
  const emit = await liveStream(page, state);
  await page.route(/\/api\/cards\/[^/]+\/(answer|dismiss)$/, (route) => route.fulfill({ status: 200, json: { ok: true } }));
  await page.goto("./");
  await expect(page.getByRole("heading", { name: "Needs you" })).toBeVisible();
  await expect(page.getByText("Live", { exact: true })).toBeVisible();
  await expect.poll(() => page.getByRole("separator", { name: ISSUES_PRS }).getAttribute("aria-valuenow")).toBe("55");
  return { layouts, emit, state };
}

const card = (page: Page, id: string) => page.locator(`article[data-card="${id}"]`);
const toggle = (page: Page) => page.getByRole("button", { name: FOCUS });
const docked = (page: Page) => page.locator(".insp[data-docked]");

type Box = { x: number; y: number; width: number; height: number };

async function boxes(page: Page): Promise<Record<string, Box | null>> {
  const out: Record<string, Box | null> = {};
  for (const id of ["needs", "initiatives", "issues", "prs"]) {
    const el = pane(page, id);
    out[id] = (await el.count()) ? await el.boundingBox() : null;
  }
  return out;
}

async function inFocus(page: Page) {
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".app")).toHaveAttribute("data-focus", "");
  await expect(docked(page)).toBeVisible();
  for (const id of ["initiatives", "issues", "prs"]) await expect(pane(page, id)).toBeHidden();
  const needs = (await pane(page, "needs").boundingBox())!;
  const side = (await docked(page).boundingBox())!;
  expect(needs.x + needs.width).toBeLessThanOrEqual(side.x + 1);
  await expect(page.getByRole("dialog")).toHaveCount(0);
}

async function inOverview(page: Page, before: Record<string, Box | null>) {
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "false");
  await expect(page.locator(".app")).not.toHaveAttribute("data-focus", "");
  await expect(docked(page)).toHaveCount(0);
  await expect.poll(() => boxes(page)).toEqual(before);
}

test("the Focus button and f each enter and leave focus, and the layout comes back exactly", async ({ page }) => {
  const s = await open(page);
  const before = await boxes(page);
  const puts = s.layouts.puts.length;

  await toggle(page).click();
  await inFocus(page);
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #80 /);
  await toggle(page).click();
  await inOverview(page, before);

  await card(page, "c1").focus();
  await page.keyboard.press("f");
  await inFocus(page);
  await expect(card(page, "c1")).toBeFocused();
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #81 /);
  await page.keyboard.press("f");
  await inOverview(page, before);
  await expect(card(page, "c1")).toBeFocused();
  expect(s.layouts.puts.length).toBe(puts);
});

test("Escape, Back to overview and the browser's Back each leave in one step", async ({ page }) => {
  await open(page);
  const before = await boxes(page);
  const depth = await page.evaluate(() => window.history.length);

  await card(page, "c0").focus();
  await page.keyboard.press("f");
  await inFocus(page);
  await page.keyboard.press("Escape");
  await inOverview(page, before);
  await expect(card(page, "c0")).toBeFocused();

  await page.keyboard.press("f");
  await inFocus(page);
  await docked(page).getByRole("button", { name: "Back to overview" }).click();
  await inOverview(page, before);
  await expect(card(page, "c0")).toBeFocused();

  await page.keyboard.press("f");
  await inFocus(page);
  await expect.poll(() => page.evaluate(() => window.history.length)).toBe(depth + 1);
  await page.goBack();
  await inOverview(page, before);
  await expect(page).toHaveURL(/:\d+\/(#.*)?$/);
  await expect(card(page, "c0")).toBeFocused();

  await page.keyboard.press("f");
  await inFocus(page);
  await docked(page).getByRole("heading", { level: 2 }).focus();
  await page.keyboard.press("Escape");
  await inOverview(page, before);
  await expect(card(page, "c0")).toBeFocused();
});

test("picking another card updates the details beside the queue and keeps that selection on the way out", async ({ page }) => {
  await open(page);
  const before = await boxes(page);
  await page.keyboard.press("f");
  await inFocus(page);
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #80 /);

  await card(page, "c0").focus();
  await page.keyboard.press("j");
  await expect(card(page, "c1")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #81 /);
  await expect(card(page, "c1")).toBeFocused();

  await card(page, "c2").locator(".nc-ask, .nc-q, p").first().click();
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #82 /);

  await card(page, "c0").focus();
  await docked(page).getByRole("button", { name: /^Go to card .* in Needs you$/ }).click();
  await expect(card(page, "c2")).toBeFocused();
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #82 /);

  await page.keyboard.press("Escape");
  await inOverview(page, before);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(card(page, "c2")).toBeFocused();
});

test("an open inspector docks on the way in and stays open on the way out", async ({ page }) => {
  await open(page);
  const before = await boxes(page);
  await card(page, "c1").focus();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("heading", { level: 2 })).toBeFocused();
  await page.keyboard.press("f");
  await inFocus(page);
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #81 /);
  await page.keyboard.press("f");
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "false");
  await expect(dialog.getByRole("heading", { level: 2 })).toHaveText(/PR #81 /);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect.poll(() => boxes(page)).toEqual(before);
});

test("drafts, scroll and the search filter survive the round trip", async ({ page }) => {
  await open(page, gateCards(12));
  const c0 = card(page, "c0");
  await c0.getByRole("button", { name: "Reply in your own words to c0 widgets#10" }).click();
  await c0.getByRole("textbox", { name: "Reply to c0 widgets#10" }).fill("hold until the canary passes");
  await pane(page, "needs").getByRole("button", { name: "Show all 12" }).click();
  const body = pane(page, "needs").locator(".pane-body");
  await body.evaluate((el) => (el.scrollTop = 120));
  await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBe(120);
  await page.getByRole("searchbox", { name: "Search the board" }).fill("widgets");
  await page.waitForTimeout(400);
  const before = await boxes(page);

  await toggle(page).click();
  await inFocus(page);
  await expect(c0.getByRole("textbox", { name: "Reply to c0 widgets#10" })).toHaveValue("hold until the canary passes");
  await toggle(page).click();
  await inOverview(page, before);
  await expect(c0.getByRole("textbox", { name: "Reply to c0 widgets#10" })).toHaveValue("hold until the canary passes");
  await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBe(120);
  await expect(page.getByRole("searchbox", { name: "Search the board" })).toHaveValue("widgets");
});

test("an empty queue and a filter that hides every card still enter focus and say so", async ({ page }) => {
  await open(page, []);
  const before = await boxes(page);
  await toggle(page).click();
  await inFocus(page);
  await expect(docked(page)).toContainText("Nothing needs you right now.");
  await page.keyboard.press("Escape");
  await inOverview(page, before);
});

test("a filter that hides every card leaves the details empty", async ({ page }) => {
  await open(page);
  await page.getByRole("searchbox", { name: "Search the board" }).fill("no-such-card");
  await expect(pane(page, "needs").locator("article.nc")).toHaveCount(0);
  await page.locator("main").click({ position: { x: 4, y: 4 } });
  await toggle(page).click();
  await inFocus(page);
  await expect(docked(page)).toContainText("No card in Needs you matches the filter.");
  await toggle(page).click();
  await expect(page.getByRole("searchbox", { name: "Search the board" })).toHaveValue("no-such-card");
});

test("new arrivals never switch modes, and a selected card resolved elsewhere stays in focus", async ({ page }) => {
  const s = await open(page, gateCards(3));
  const before = await boxes(page);
  const cards = gateCards(4);
  await s.emit({ ...s.state, rev: 2, cards, counts: { ...s.state.counts, cards: 4 } });
  await page.waitForTimeout(600);
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "false");
  await expect(docked(page)).toHaveCount(0);

  await card(page, "c1").focus();
  await page.keyboard.press("f");
  await inFocus(page);
  const more = [...cards, { ...cards[0]!, id: "c7", label: "widgets#17", ticket: "thread-7", token: "tok-7", text: "Merge #87?" }];
  await s.emit({ ...s.state, rev: 3, cards: more, counts: { ...s.state.counts, cards: 5 } });
  await page.waitForTimeout(600);
  await inFocus(page);
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #81 /);

  await s.emit({ ...s.state, rev: 4, cards: more.filter((c) => c.id !== "c1"), counts: { ...s.state.counts, cards: 4 } });
  await expect(docked(page).locator(".insp-gone")).toBeVisible();
  await inFocus(page);
  await page.keyboard.press("Escape");
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "false");
  await expect(docked(page)).toHaveCount(0);
  expect(before.needs).not.toBeNull();
});

test("a selected card answered elsewhere says so and keeps its running ticket, focus and buttons in place", async ({ page }) => {
  const tree = [{ thread: "thread-1", label: "widgets#11", title: "Widgets ticket 11", repo: "acme/widgets", status: "running", done: false, workers: [] }];
  const s = await open(page, gateCards(3), new FakeLayouts(), undefined, { tree });
  await card(page, "c1").focus();
  await page.keyboard.press("f");
  await inFocus(page);
  const heading = docked(page).getByRole("heading", { level: 2 });
  await expect(heading).toHaveText("Widgets ticket 11");
  const pause = docked(page).getByRole("button", { name: "Pause ticket widgets#11" });
  await pause.focus();
  const before = await pause.boundingBox();
  await s.emit({ ...s.state, rev: 2, cards: s.state.cards.filter((c) => (c as { id: string }).id !== "c1"), counts: { ...s.state.counts, cards: 2 } });
  await expect(docked(page).locator(".insp-gone")).toHaveText("Card c1 was resolved. This ticket's details are below.");
  await expect(page.locator("p.sr[role=status]").filter({ hasText: "Card c1 was resolved. This ticket's details are below." })).toHaveCount(1);
  await expect(pause).toBeInViewport({ ratio: 1 });
  expect(await pause.boundingBox()).toEqual(before);
  await expect(docked(page)).not.toHaveAttribute("data-gone");
  await expect(heading).toHaveText("Widgets ticket 11");
  await expect(pause).toBeFocused();
  await expect(pause).not.toHaveAttribute("aria-disabled");
  await inFocus(page);

  const rest = s.state.cards.filter((c) => (c as { id: string }).id !== "c1");
  const reused = { ...(s.state.cards[1] as object), token: "tok-99", text: "Merge #99?" };
  await s.emit({ ...s.state, rev: 3, cards: [...rest, reused], counts: { ...s.state.counts, cards: 3 } });
  await expect(docked(page).locator(".insp-gone")).toHaveText("Card c1 was resolved. This ticket's details are below.");
  await page.getByRole("searchbox", { name: "Search the board" }).fill("no-such-card");
  await expect(pane(page, "needs").locator("article.nc")).toHaveCount(0);
  await expect(heading).toHaveText("Widgets ticket 11");
  await expect(pause).toBeVisible();
});

test("an answer and its Undo in focus keep focus mode", async ({ page }) => {
  await open(page, gateCards(3));
  await card(page, "c0").focus();
  await page.keyboard.press("f");
  await inFocus(page);
  const c0 = card(page, "c0");
  await c0.getByRole("button", { name: "merge, reply to c0 widgets#10" }).click();
  const undo = c0.getByRole("button", { name: "Undo reply “merge” to c0" });
  await expect(undo).toBeFocused();
  await undo.click();
  await expect(c0.getByRole("button", { name: "merge, reply to c0 widgets#10" })).toBeFocused();
  await inFocus(page);
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #80 /);
});

test("a saved layout keeps its sizes and is never written by focus", async ({ page }) => {
  const s = await open(page);
  const sash = page.getByRole("separator", { name: NEEDS_INIT });
  await sash.focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect.poll(() => s.layouts.puts.length).toBeGreaterThan(0);
  await page.waitForTimeout(800);
  const saved = JSON.stringify(s.layouts.buckets.get("desktop")?.layout);
  const puts = s.layouts.puts.length;
  const before = await boxes(page);

  await page.keyboard.press("f");
  await inFocus(page);
  await page.keyboard.press("Escape");
  await inOverview(page, before);
  await page.waitForTimeout(400);
  expect(s.layouts.puts.length).toBe(puts);
  expect(JSON.stringify(s.layouts.buckets.get("desktop")?.layout)).toBe(saved);

  await page.reload();
  await expect(page.getByRole("heading", { name: "Needs you" })).toBeVisible();
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "false");
  await expect.poll(() => boxes(page)).toEqual(before);
});

test("a maximized pane comes back maximized, and its own Restore leaves focus", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Maximize PRs in progress" }).click();
  await expect(pane(page, "needs")).toBeHidden();
  await page.keyboard.press("f");
  await inFocus(page);
  await page.keyboard.press("Escape");
  await expect(pane(page, "prs")).toBeVisible();
  await expect(pane(page, "needs")).toBeHidden();
  await expect(page.getByRole("button", { name: "Restore PRs in progress" })).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press("Escape");
  const before = await boxes(page);

  await page.keyboard.press("f");
  await inFocus(page);
  await page.getByRole("button", { name: "Restore Needs you" }).click();
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "false");
  await expect(docked(page)).toHaveCount(0);
  await expect.poll(() => boxes(page)).toEqual(before);
});

test("the Workspace sidebar stays, and its Overview leaves focus", async ({ page }) => {
  await open(page);
  await pickLayout(page, "workspace");
  const nav = page.getByRole("navigation", { name: "Workspace" });
  await expect(nav).toBeVisible();
  const before = await boxes(page);
  await toggle(page).click();
  await inFocus(page);
  await expect(nav).toBeVisible();
  await nav.getByRole("button", { name: "Overview" }).click();
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "false");
  await expect(docked(page)).toHaveCount(0);
  await expect.poll(() => boxes(page)).toEqual(before);
});

test("Edit layout leaves focus and turns the control off", async ({ page }) => {
  await open(page);
  await page.keyboard.press("f");
  await inFocus(page);
  await page.getByRole("button", { name: "Menu", exact: true }).click();
  await page.getByRole("menu", { name: "Menu" }).getByRole("menuitemcheckbox", { name: /Edit layout/ }).click();
  await expect(page.locator(".app")).not.toHaveAttribute("data-focus", "");
  await expect(toggle(page)).toBeDisabled();
});

async function settled(page: Page) {
  await page.evaluate(
    () =>
      new Promise<void>((resolve) => {
        const rects = () => JSON.stringify([...document.querySelectorAll(".dv-groupview, .dv-tab")].map((el) => Object.values(el.getBoundingClientRect().toJSON())));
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

test("a stacked Needs you comes forward in focus and its stack's tab comes back", async ({ page }) => {
  const s = await open(page);
  await page.getByRole("button", { name: "Menu", exact: true }).click();
  await page.getByRole("menu", { name: "Menu" }).getByRole("menuitemcheckbox", { name: /Edit layout/ }).click();
  await settled(page);
  const tab = (title: string) => page.locator(".dv-tab").filter({ hasText: title });
  const from = (await tab("PRs in progress").boundingBox())!;
  const to = (await pane(page, "needs").boundingBox())!;
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(from.x + from.width / 2 + 10, from.y + from.height / 2 + 10, { steps: 4 });
  await page.mouse.move(to.x + to.width * 0.5, to.y + to.height * 0.6, { steps: 12 });
  await page.mouse.up();
  await settled(page);
  await page.getByRole("button", { name: "Done" }).click();
  await tab("PRs in progress").click();
  await expect(pane(page, "prs")).toBeVisible();
  await expect(pane(page, "needs")).toBeHidden();
  await settled(page);
  await page.waitForTimeout(800);
  const puts = s.layouts.puts.length;
  const before = await boxes(page);

  await page.keyboard.press("f");
  await expect(pane(page, "needs")).toBeVisible();
  await expect(pane(page, "prs")).toBeHidden();
  await expect(docked(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(docked(page)).toHaveCount(0);
  await expect(pane(page, "prs")).toBeVisible();
  await expect(pane(page, "needs")).toBeHidden();
  await expect.poll(() => boxes(page)).toEqual(before);
  await page.waitForTimeout(400);
  expect(s.layouts.puts.length).toBe(puts);
});

test("a folded Needs you opens with a selection in focus and folds again on the way out", async ({ page }) => {
  const s = await open(page);
  await page.getByRole("button", { name: "Collapse Needs you" }).click();
  await expect(pane(page, "needs")).toHaveAttribute("data-folded", "height");
  await settled(page);
  await page.waitForTimeout(800);
  const puts = s.layouts.puts.length;
  const before = await boxes(page);

  await page.getByRole("button", { name: FOCUS }).click();
  await inFocus(page);
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #80 /);
  await page.getByRole("button", { name: FOCUS }).click();
  await expect(pane(page, "needs")).toHaveAttribute("data-folded", "height");
  await inOverview(page, before);
  await page.waitForTimeout(400);
  expect(s.layouts.puts.length).toBe(puts);
});

const leaf = (id: string, n: string, size: number) => ({ type: "leaf", data: { views: [id], activeView: id, id: n, hideHeader: true }, size });
const NEEDS_BESIDE_PRS = {
  grid: {
    root: {
      type: "branch",
      data: [
        {
          type: "branch",
          data: [leaf("initiatives", "1", 96), leaf("issues", "2", 320), { type: "branch", data: [leaf("needs", "3", 768), leaf("prs", "4", 648)], size: 365 }],
          size: 1416,
        },
      ],
      size: 781,
    },
    width: 1416,
    height: 781,
    orientation: "HORIZONTAL",
  },
  panels: Object.fromEntries(
    [
      ["needs", "Needs you"],
      ["initiatives", "Initiatives"],
      ["issues", "Issues in progress"],
      ["prs", "PRs in progress"],
    ].map(([id, title]) => [id, { id, contentComponent: id, tabComponent: "props.defaultTabComponent", title }]),
  ),
  activeGroup: "4",
  inspan: { schema: 1, hidden: [] },
};

async function foldedRow(page: Page): Promise<FakeLayouts> {
  const layouts = new FakeLayouts();
  layouts.buckets.set("desktop", { bucket: "desktop", active: "stacked-dispatch", layout: NEEDS_BESIDE_PRS, updatedAt: "2026-12-03T10:00:00Z" });
  await page.setViewportSize({ width: 1440, height: 900 });
  const state = boardState(gateCards(6));
  await serveBoard(page, state);
  await serveLayouts(page, layouts);
  await liveStream(page, state);
  await page.goto("./");
  await expect(page.getByText("Live", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Collapse Needs you" }).click();
  await expect(pane(page, "needs")).toHaveAttribute("data-folded", "width");
  await page.getByRole("button", { name: "Collapse PRs in progress" }).click();
  for (const id of ["needs", "prs"]) await expect(pane(page, id)).toHaveAttribute("data-folded", "height");
  await settled(page);
  await page.waitForTimeout(800);
  return layouts;
}

test("a folded row holding Needs you folds back the same way", async ({ page }) => {
  const layouts = await foldedRow(page);
  const puts = layouts.puts.length;
  const before = await boxes(page);

  await toggle(page).click();
  await inFocus(page);
  await page.keyboard.press("Escape");
  for (const id of ["needs", "prs"]) await expect(pane(page, id)).toHaveAttribute("data-folded", "height");
  await inOverview(page, before);
  await page.waitForTimeout(400);
  expect(layouts.puts.length).toBe(puts);
  await page.getByRole("button", { name: "Expand PRs in progress" }).click();
  await expect(pane(page, "needs")).toHaveAttribute("data-folded", "width");
});

test("a folded row hidden behind a maximized pane keeps its sizes through focus", async ({ page }) => {
  const layouts = await foldedRow(page);
  const before = await boxes(page);
  await page.getByRole("button", { name: "Maximize Issues in progress" }).click();
  await settled(page);
  const puts = layouts.puts.length;

  await page.keyboard.press("f");
  await inFocus(page);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Restore Issues in progress" })).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "Restore Issues in progress" }).click();
  await expect.poll(() => boxes(page)).toEqual(before);
  await page.waitForTimeout(400);
  expect(layouts.puts.length).toBe(puts);
});

test("Escape in a reply draft stays in focus, and the next Escape brings back the maximized pane", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Maximize PRs in progress" }).click();
  await page.keyboard.press("f");
  await inFocus(page);
  const c0 = card(page, "c0");
  await c0.getByRole("button", { name: "Reply in your own words to c0 widgets#10" }).click();
  const box = c0.getByRole("textbox", { name: "Reply to c0 widgets#10" });
  await box.fill("not yet");
  await box.press("Escape");
  await inFocus(page);
  await expect(box).toHaveValue("not yet");
  await page.locator("body").evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.keyboard.press("Escape");
  await expect(docked(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Restore PRs in progress" })).toHaveAttribute("aria-pressed", "true");
  await expect(pane(page, "needs")).toBeHidden();
});

test("the queue keeps a scroll the taller focus pane had to clamp", async ({ page }) => {
  await open(page, gateCards(8));
  await pane(page, "needs").getByRole("button", { name: "Show all 8" }).click();
  const body = pane(page, "needs").locator(".pane-body");
  await body.evaluate((el) => (el.scrollTop = el.scrollHeight));
  await page.waitForTimeout(300);
  const top = await body.evaluate((el) => el.scrollTop);
  expect(top).toBeGreaterThan(0);
  await page.locator("main").click({ position: { x: 4, y: 4 } });
  await page.keyboard.press("f");
  await inFocus(page);
  await page.keyboard.press("Escape");
  await expect(docked(page)).toHaveCount(0);
  await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBe(top);
});

test("focus goes back to the control that had it when that control was hidden in focus", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Maximize PRs in progress" }).click();
  const restore = page.getByRole("button", { name: "Restore PRs in progress" });
  await restore.focus();
  await page.keyboard.press("f");
  await inFocus(page);
  await docked(page).getByRole("heading", { level: 2 }).focus();
  await page.keyboard.press("Escape");
  await expect(docked(page)).toHaveCount(0);
  await expect(restore).toBeFocused();
});

test("focus goes back to a control in the overview, not to the selected card", async ({ page }) => {
  await open(page);
  const max = page.getByRole("button", { name: "Maximize PRs in progress" });
  await max.focus();
  await page.keyboard.press("f");
  await inFocus(page);
  await docked(page).getByRole("button", { name: "Back to overview" }).focus();
  await page.keyboard.press("Escape");
  await expect(docked(page)).toHaveCount(0);
  await expect(max).toBeFocused();
});

test("focus entered from the Focus button goes back to it from Back to overview", async ({ page }) => {
  await open(page);
  await toggle(page).focus();
  await page.keyboard.press("Enter");
  await inFocus(page);
  await docked(page).getByRole("button", { name: "Back to overview" }).click();
  await expect(docked(page)).toHaveCount(0);
  await expect(toggle(page)).toBeFocused();
});

test("focus moved to a card by Focus goes back to the control, and a card picked in Focus keeps it", async ({ page }) => {
  await open(page);
  const max = page.getByRole("button", { name: "Maximize PRs in progress" });
  await max.focus();
  await page.keyboard.press("f");
  await inFocus(page);
  await expect(card(page, "c0")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(max).toBeFocused();

  await max.focus();
  await page.keyboard.press("f");
  await inFocus(page);
  await page.keyboard.press("j");
  await expect(card(page, "c1")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(docked(page)).toHaveCount(0);
  await expect(card(page, "c1")).toBeFocused();
});

test("a card resolved while its ticket runs keeps the ticket docked and says the queue is empty", async ({ page }) => {
  const at0 = "2026-12-01T10:00:00Z";
  const workers = Array.from({ length: 12 }, (_, n) => ({ thread: `w-${n}`, label: `widgets#10 PR ${n + 1}/12`, link: null, status: "running", done: false, upAt: at0 }));
  const tree = [{ thread: "thread-0", label: "widgets#10", issue: "acme/widgets#10", repo: "acme/widgets", title: "Widgets ticket 10", status: "running", done: false, workers, upAt: at0, lastProgressAt: at0, activeSlots: 1 }];
  const s = await open(page, gateCards(1), undefined, { width: 1280, height: 800 }, { tree });
  await page.keyboard.press("f");
  await inFocus(page);
  const back = docked(page).getByRole("button", { name: "Back to overview" });
  await back.focus();
  await s.emit({ ...s.state, rev: 2, cards: [], counts: { ...s.state.counts, cards: 0 } });
  await expect(docked(page).getByText("Nothing needs you right now.")).toBeVisible();
  await expect(docked(page)).not.toHaveAttribute("data-empty", "");
  await expect(docked(page).getByRole("heading", { level: 2 })).toBeVisible();
  await expect(back).toBeFocused();
  await inFocus(page);

  const pause = docked(page).getByRole("button", { name: /Pause/ }).first();
  const body = docked(page).locator(".insp-body");
  expect(await body.evaluate((el) => el.scrollHeight > el.clientHeight + 60)).toBe(true);
  await body.evaluate((el) => {
    el.scrollTop = el.scrollHeight;
  });
  const at = (await pause.boundingBox())!.y;
  await s.emit({ ...s.state, rev: 3, cards: [gateCards(2)[1]], counts: { ...s.state.counts, cards: 1 } });
  await expect(card(page, "c1")).toBeVisible();
  await expect(docked(page).getByText("Nothing needs you right now.")).toHaveCount(0);
  expect((await pause.boundingBox())!.y).toBe(at);
});

test("a card filtered out of the dock and then resolved into its running ticket keeps focus on Back to overview", async ({ page }) => {
  const tree = [{ thread: "thread-0", label: "widgets#10", issue: "acme/widgets#10", repo: "acme/widgets", title: "Widgets ticket 10", status: "running", done: false, workers: [], upAt: "2026-12-01T10:00:00Z", lastProgressAt: "2026-12-01T10:00:00Z", activeSlots: 1 }];
  const s = await open(page, gateCards(1), undefined, undefined, { tree });
  await page.keyboard.press("f");
  await inFocus(page);
  await page.getByRole("searchbox", { name: "Search the board" }).fill("no-such-card");
  await expect(docked(page)).toHaveAttribute("data-empty", "");
  const back = docked(page).getByRole("button", { name: "Back to overview" });
  await back.focus();
  await s.emit({ ...s.state, rev: 2, cards: [], counts: { ...s.state.counts, cards: 0 } });
  await expect(docked(page)).not.toHaveAttribute("data-empty", "");
  await expect(back).toBeFocused();
});

test("focus put on an empty Needs you by Focus goes back to the control", async ({ page }) => {
  await open(page, []);
  const max = page.getByRole("button", { name: "Maximize PRs in progress" });
  await max.focus();
  await page.keyboard.press("f");
  await inFocus(page);
  await page.keyboard.press("Escape");
  await expect(docked(page)).toHaveCount(0);
  await expect(max).toBeFocused();
});

test("the last matching card resolved elsewhere says the filter hides the rest", async ({ page }) => {
  const s = await open(page, gateCards(3));
  await page.getByRole("searchbox", { name: "Search the board" }).fill("widgets#11");
  await expect(card(page, "c0")).toHaveCount(0);
  await page.locator("body").evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.keyboard.press("f");
  await inFocus(page);
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #81 /);
  await s.emit({ ...s.state, rev: 2, cards: gateCards(3).filter((c) => c.id !== "c1"), counts: { ...s.state.counts, cards: 2 } });
  await expect(docked(page).locator(".insp-gone")).toBeVisible();
  await expect(docked(page).getByText("No card in Needs you matches the filter.")).toBeVisible();
});

test("the last card resolved elsewhere shows its notice and keeps focus on Back to overview", async ({ page }) => {
  const s = await open(page, gateCards(1));
  await page.keyboard.press("f");
  await inFocus(page);
  const back = docked(page).getByRole("button", { name: "Back to overview" });
  await back.focus();
  await s.emit({ ...s.state, rev: 2, cards: [], counts: { ...s.state.counts, cards: 0 } });
  await expect(docked(page).locator(".insp-gone")).toBeVisible();
  await expect(back).toBeFocused();
  await inFocus(page);
});

test("the card focused last is selected even behind Show all", async ({ page }) => {
  await open(page, gateCards(12));
  const needs = pane(page, "needs");
  await needs.getByRole("button", { name: "Show all 12" }).click();
  await card(page, "c10").focus();
  await needs.getByRole("button", { name: /^Show fewer/ }).click();
  await expect(card(page, "c10")).toHaveCount(0);
  await page.locator("body").evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.keyboard.press("f");
  await inFocus(page);
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #90 /);
});

test("a filter that hides the queue in focus empties the dock until the card is back", async ({ page }) => {
  await open(page);
  await card(page, "c0").focus();
  await page.keyboard.press("f");
  await inFocus(page);
  const search = page.getByRole("searchbox", { name: "Search the board" });
  await search.fill("no-such-card");
  await expect(docked(page)).toContainText("No card in Needs you matches the filter.");
  await search.fill("");
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #80 /);
  await inFocus(page);
});

test("g then d leaves focus like the other g keys", async ({ page }) => {
  await open(page);
  const before = await boxes(page);
  await page.keyboard.press("f");
  await inFocus(page);
  await page.keyboard.press("g");
  await page.keyboard.press("d");
  await inOverview(page, before);
});

test("an answer from Full message keeps the details docked", async ({ page }) => {
  await page.route(/\/api\/msg\/m0$/, (route) => route.fulfill({ status: 200, json: { body: "The whole ask.", from: "worker-0" } }));
  await open(page, gateCards(3));
  await card(page, "c0").focus();
  await page.keyboard.press("f");
  await inFocus(page);
  await card(page, "c0").getByRole("button", { name: "Open full message" }).click();
  const dialog = page.getByRole("dialog", { name: "widgets#10" });
  await dialog.getByRole("button", { name: "merge, reply to c0 widgets#10" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(card(page, "c0").getByRole("button", { name: "Undo reply “merge” to c0" })).toBeVisible();
  await inFocus(page);
  await expect(docked(page).getByRole("heading", { level: 2 })).toHaveText(/PR #80 /);
});

for (const size of [
  { width: 1280, height: 800 },
  { width: 1440, height: 900 },
  { width: 1920, height: 1080 },
]) {
  test(`at ${size.width} by ${size.height} the queue and its details sit side by side`, async ({ page }) => {
    await open(page, gateCards(6), new FakeLayouts(), size);
    const before = await boxes(page);
    await page.keyboard.press("f");
    await inFocus(page);
    const needs = (await pane(page, "needs").boundingBox())!;
    const side = (await docked(page).boundingBox())!;
    expect(needs.width).toBeGreaterThanOrEqual(340);
    expect(side.x + side.width).toBeLessThanOrEqual(size.width + 0.5);
    expect(side.y + side.height).toBeLessThanOrEqual(size.height + 0.5);
    const first = card(page, "c0");
    await expect(first.getByRole("button", { name: "merge, reply to c0 widgets#10" })).toBeInViewport();
    await expect(docked(page).getByRole("button", { name: "Back to overview" })).toBeInViewport();
    if (process.env.FOCUS_SHOTS) await page.screenshot({ path: `${process.env.FOCUS_SHOTS}/focus-${size.width}.png` });
    await page.keyboard.press("Escape");
    await inOverview(page, before);
  });
}

test("the shortcuts list names f", async ({ page }) => {
  await open(page);
  await page.keyboard.press("?");
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" }).getByText("Focus on Needs you and the selected card's details, or go back")).toBeVisible();
});

test("on a phone, where Dispatch shows one pane at a time, no focus control shows", async ({ page }) => {
  await serveBoard(page, boardState(gateCards(2)));
  await page.goto("./");
  await expect(pane(page, "needs").locator("article.nc").first()).toBeVisible();
  await showEveryDecision(page);
  await expect(pane(page, "needs").locator("article.nc")).toHaveCount(2);
  await expect(toggle(page)).toHaveCount(0);
  await page.keyboard.press("f");
  await expect(page.locator(".app")).not.toHaveAttribute("data-focus", "");
});
