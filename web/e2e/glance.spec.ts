import { expect, test, type Page } from "@playwright/test";
import { boardState, contrast, FakeLayouts, fromMenu, pane, pinFonts, searchBox, serveBoard, serveLayouts, watchCsp } from "./board";

let violations: (() => Promise<string[]>) | null = null;

test.beforeEach(async ({ page, isMobile }) => {
  test.skip(isMobile, "Glance is a desktop Dispatch preset; phones show one pane at a time");
  await pinFonts(page);
});

test.afterEach(async ({}, info) => {
  if (!violations || info.status === "skipped") return;
  const seen = await violations();
  violations = null;
  expect(seen).toEqual([]);
});

const NOW = Date.now();
const ago = (m: number) => new Date(NOW - m * 60000).toISOString();
const later = (m: number) => new Date(NOW + m * 60000).toISOString();

function ticket(i: number) {
  const n = 12 + i;
  return {
    thread: `th-${n}`,
    label: `widgets#${n}`,
    issue: `acme/widgets#${n}`,
    repo: "acme/widgets",
    title: `Widgets ticket ${n}`,
    status: i % 2 ? "running" : "idle",
    done: false,
    workers: [],
    pr: { url: `https://github.com/acme/widgets/pull/${80 + i}`, number: 80 + i, state: "open", verdict: "open" },
    upAt: ago(12),
    lastProgressAt: ago(12),
    activeSlots: 1,
  };
}

function ask(i: number, over: Record<string, unknown> = {}) {
  const n = 12 + i;
  return {
    repo: "acme/widgets",
    project: null,
    id: `c${i}`,
    kind: "gate",
    label: `widgets#${n}`,
    ticket: `th-${n}`,
    link: null,
    text: `Merge https://github.com/acme/widgets/pull/${80 + i} at d4db97c?\nChecks are green.\n\n- "merge": lands PR #${80 + i} on main\n- "hold": leaves it open`,
    handle: `m${i}`,
    options: ["merge", "hold"],
    at: ago(5 + i),
    atLocal: "03:25",
    token: `tok-${i}`,
    ...over,
  };
}

const snoozed = (i: number) => ask(i, { snoozedUntil: later(60), readyWhen: "after the release" });

function board(cards: unknown[], tickets = 8) {
  const tree = Array.from({ length: tickets }, (_, i) => ticket(i));
  const base = boardState(cards);
  return { ...base, tree, counts: { cards: cards.length, tickets: tree.length, running: 4, settled: 0, newIssues: 0 } };
}

interface StreamWindow {
  __streams: EventTarget[];
  __speak: boolean;
}

async function stream(page: Page, state: unknown) {
  await page.addInitScript((data: string) => {
    const w = window as unknown as StreamWindow;
    w.__streams = [];
    w.__speak = true;
    class TestEventSource extends EventTarget {
      onerror: ((event: Event) => void) | null = null;
      readyState = 1;
      constructor(readonly url: string) {
        super();
        w.__streams.push(this);
        if (w.__speak) setTimeout(() => this.dispatchEvent(new MessageEvent("state", { data })), 0);
      }
      close(): void {
        this.readyState = 2;
      }
    }
    Object.assign(window, { EventSource: TestEventSource });
  }, JSON.stringify(state));
  let rev = 1;
  return (next: ReturnType<typeof board>) =>
    page.evaluate((data: string) => {
      const streams = (window as unknown as StreamWindow).__streams;
      streams[streams.length - 1]?.dispatchEvent(new MessageEvent("state", { data }));
    }, JSON.stringify({ ...next, rev: (rev += 1) }));
}

function glanceLayouts(): FakeLayouts {
  const layouts = new FakeLayouts();
  for (const bucket of ["tablet", "desktop", "ultrawide"]) layouts.buckets.set(bucket, { bucket, active: "glance", layout: null, updatedAt: ago(60) });
  return layouts;
}

interface Open {
  width?: number;
  height?: number;
  theme?: "dark" | "light";
  layouts?: FakeLayouts;
  tickets?: number;
}

async function open(page: Page, cards: unknown[], o: Open = {}) {
  await page.setViewportSize({ width: o.width ?? 1440, height: o.height ?? 900 });
  if (o.theme) await page.addInitScript((mode) => localStorage.setItem("t3board.theme", mode), o.theme);
  violations = await watchCsp(page);
  const state = board(cards, o.tickets);
  const emit = await stream(page, state);
  await serveBoard(page, state);
  const layouts = await serveLayouts(page, o.layouts ?? glanceLayouts());
  await page.goto("./");
  await expect(pane(page, "needs")).toBeVisible();
  return { emit, layouts };
}

const line = (page: Page) => pane(page, "needs").locator(".nc-glance");
const tiles = (page: Page) => pane(page, "needs").locator("article.nc");

async function height(page: Page, id: string): Promise<number> {
  const box = await page.locator(".dv-groupview").filter({ has: pane(page, id) }).boundingBox();
  if (!box) throw new Error(`${id} is not laid out`);
  return box.height;
}

async function dockHeight(page: Page): Promise<number> {
  const box = await page.locator(".bench-dock .workbench").boundingBox();
  if (!box) throw new Error("no dock");
  return box.height;
}

async function pickPreset(page: Page, name: string) {
  await fromMenu(page, "Edit layout");
  const presets = page.getByLabel("Presets");
  await presets.focus();
  await presets.selectOption({ label: name });
  await expect(presets).toBeFocused();
  await page.getByRole("button", { name: "Done" }).click();
}

async function oneLine(page: Page) {
  const box = await line(page).boundingBox();
  expect(box?.height ?? 0).toBeLessThan(40);
}

async function away(page: Page) {
  await page.mouse.move(2, 2);
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
}

test("Glance is picked under Edit layout and its decision area takes one line when nothing is due", async ({ page }) => {
  const { layouts } = await open(page, [snoozed(0), snoozed(1)], { layouts: new FakeLayouts() });
  await expect(pane(page, "issues")).toBeVisible();
  await pickPreset(page, "Glance");
  await expect(pane(page, "issues")).toHaveCount(0);
  await expect(pane(page, "prs")).toHaveCount(0);
  await expect(line(page)).toContainText("Nothing needs you now");
  await expect(line(page).getByRole("button", { name: "2 snoozed" })).toHaveAttribute("aria-expanded", "false");
  await oneLine(page);
  await expect.poll(() => height(page, "needs")).toBeLessThan(120);
  const dock = await dockHeight(page);
  await expect.poll(async () => (await height(page, "needs")) + (await height(page, "initiatives"))).toBeGreaterThan(dock - 2);
  await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("glance");
});

test("the snoozed disclosure opens and closes from the keyboard and Needs you grows to fit it", async ({ page }) => {
  await open(page, [snoozed(0), snoozed(1)]);
  const more = line(page).getByRole("button", { name: "2 snoozed" });
  const before = await height(page, "needs");
  await more.focus();
  await page.keyboard.press("Enter");
  await expect(more).toHaveAttribute("aria-expanded", "true");
  await expect(pane(page, "needs").getByRole("list", { name: "Snoozed" }).getByRole("button", { name: /^Wake / })).toHaveCount(2);
  await expect(more).toBeFocused();
  await away(page);
  await expect.poll(() => height(page, "needs")).toBeGreaterThan(before + 40);
  await more.focus();
  await page.keyboard.press("Enter");
  await expect(more).toHaveAttribute("aria-expanded", "false");
  await away(page);
  await expect.poll(() => height(page, "needs")).toBeLessThan(before + 2);
});

test("with work due it shows the top ask, its target, age and the total, and Show all reaches every ask from the keyboard", async ({ page }) => {
  await open(page, [ask(0), ask(1), ask(2), ask(3, { kind: "blocker", text: "Tests fail on main.", options: ["retry", "skip"] }), snoozed(4)]);
  await expect(line(page)).toContainText("4 due");
  await expect(line(page).getByRole("button", { name: "1 snoozed" })).toBeVisible();
  await expect(tiles(page)).toHaveCount(1);
  const top = tiles(page).first();
  await expect(top).toHaveAttribute("data-card", "c3");
  await expect(top.locator(".nc-top")).toContainText("15");
  await expect(top.locator(".nc-age")).toBeVisible();
  await expect(top.getByRole("button", { name: "retry, reply to c3 widgets#15" })).toBeVisible();
  const all = pane(page, "needs").getByRole("button", { name: "Show all 4" });
  await all.focus();
  await page.keyboard.press("Enter");
  await expect(tiles(page)).toHaveCount(4);
  await expect(pane(page, "needs").locator("article.nc:focus")).not.toHaveAttribute("data-card", "c3");
  const fewer = pane(page, "needs").getByRole("button", { name: "Show fewer" });
  await expect(fewer).toHaveAttribute("aria-expanded", "true");
  await fewer.focus();
  await page.keyboard.press("Enter");
  await expect(tiles(page)).toHaveCount(1);
  await expect(pane(page, "needs").getByRole("button", { name: "Show all 4" })).toBeFocused();
  await pane(page, "needs").getByRole("button", { name: "Focus on Needs you" }).click();
  await expect(line(page)).toHaveCount(0);
  await expect(tiles(page)).toHaveCount(4);
  await page.keyboard.press("Escape");
  await expect(line(page)).toContainText("4 due");
  await expect(tiles(page)).toHaveCount(1);
});

test("a reply waiting to send leaves the next ask's answers in the decision area in a short window", async ({ page }) => {
  await open(page, [ask(0, { kind: "blocker", text: "Tests fail on main.", options: ["retry", "skip"] }), ask(1), ask(2)], { width: 820, height: 570 });
  await page.route(/\/api\/cards\/[^/]+\/answer$/, (route) => route.fulfill({ status: 200, json: { ok: true } }));
  await tiles(page).first().getByRole("button", { name: /^retry, reply to c0/ }).click();
  await expect(line(page)).toContainText("1 reply pending");
  await expect(tiles(page)).toHaveCount(2);
  await expect(tiles(page).first()).toHaveAttribute("data-card", "c0");
  await expect(pane(page, "needs").getByRole("button", { name: /^Undo reply “retry” to c0/ })).toBeVisible();
  await away(page);
  await expect(tiles(page).first()).not.toHaveAttribute("data-card", "c0", { timeout: 10000 });
  const answer = tiles(page).first().getByRole("button", { name: /^merge, reply to/ });
  await expect
    .poll(async () => {
      const body = await pane(page, "needs").locator(".pane-body").boundingBox();
      const box = await answer.boundingBox();
      return body && box ? body.y + body.height - (box.y + box.height) : -1;
    })
    .toBeGreaterThanOrEqual(0);
});

test("a live refresh grows the decision area for a new ask without moving the ask under the pointer, then gives the room back", async ({ page }) => {
  const { emit } = await open(page, [snoozed(5)]);
  await expect(line(page)).toContainText("Nothing needs you now");
  const quiet = await height(page, "needs");
  await emit(board([ask(1), snoozed(5)]));
  await expect(line(page)).toContainText("1 due");
  await expect(tiles(page)).toHaveCount(1);
  await expect.poll(() => height(page, "needs")).toBeGreaterThan(quiet + 60);
  await tiles(page).first().locator(".nc-target").hover();
  await emit(board([ask(0, { kind: "blocker", text: "Tests fail on main.", options: ["retry"] }), ask(1), snoozed(5)]));
  await expect(pane(page, "needs").getByRole("button", { name: /Show 1 new/ })).toBeVisible();
  await expect(tiles(page).first()).toHaveAttribute("data-card", "c1");
  await away(page);
  await expect(tiles(page).first()).toHaveAttribute("data-card", "c0");
  await expect(line(page)).toContainText("2 due");
  await emit(board([snoozed(5)]));
  await expect(line(page)).toContainText("Nothing needs you now");
  await expect.poll(() => height(page, "needs")).toBeLessThan(quiet + 2);
});

test("never says nothing needs you while a search hides due asks or the board is offline", async ({ page }) => {
  await open(page, [ask(0), ask(1), snoozed(2)]);
  const box = await searchBox(page);
  await box.fill("zzzqqq");
  await expect(line(page)).toContainText("2 due, hidden by the filter");
  await expect(line(page)).not.toContainText("Nothing needs you now");
  await box.fill("");
  await expect(line(page)).toContainText("2 due");
  await page.evaluate(() => {
    (window as unknown as StreamWindow).__speak = false;
    window.dispatchEvent(new Event("offline"));
  });
  await expect(line(page)).toContainText("Board offline");
  await expect(tiles(page).first().getByRole("button", { name: /^merge, reply to/ })).toHaveAttribute("aria-disabled", "true");
});

test("switching between Glance and Stacked Dispatch keeps the search, a reply draft, a hidden pane and each pane's scroll", async ({ page }) => {
  const { layouts } = await open(page, [ask(0), ask(1), ask(2)], { layouts: new FakeLayouts(), tickets: 30, height: 800 });
  await fromMenu(page, "Edit layout");
  await page.getByRole("group", { name: "Panes on the board" }).getByRole("button", { name: "PRs in progress" }).click();
  await page.getByRole("button", { name: "Done" }).click();
  await expect(pane(page, "prs")).toHaveCount(0);
  await expect.poll(() => layouts.buckets.get("desktop")?.layout ?? null).not.toBeNull();
  const box = await searchBox(page);
  await box.fill("widgets");
  const second = tiles(page).filter({ has: page.locator('[data-card="c1"]') }).or(pane(page, "needs").locator('article.nc[data-card="c1"]'));
  await second.getByRole("button", { name: "Reply in your own words to c1 widgets#13" }).focus();
  await page.keyboard.press("Enter");
  await second.getByRole("textbox", { name: "Reply to c1 widgets#13" }).fill("hold until Friday");
  const issues = pane(page, "issues").locator(".pane-body");
  await issues.evaluate((el) => (el.scrollTop = 240));
  await expect.poll(() => issues.evaluate((el) => el.scrollTop)).toBe(240);
  await away(page);

  await pickPreset(page, "Glance");
  await expect(line(page)).toContainText("3 due");
  await expect(box).toHaveValue("widgets");
  await expect(pane(page, "needs").locator('article.nc[data-card="c1"]').getByRole("textbox", { name: "Reply to c1 widgets#13" })).toHaveValue("hold until Friday");
  await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("glance");

  await pickPreset(page, "Stacked Dispatch");
  await expect(line(page)).toHaveCount(0);
  await expect(box).toHaveValue("widgets");
  await expect(pane(page, "needs").locator('article.nc[data-card="c1"]').getByRole("textbox", { name: "Reply to c1 widgets#13" })).toHaveValue("hold until Friday");
  await expect.poll(() => pane(page, "issues").locator(".pane-body").evaluate((el) => el.scrollTop)).toBe(240);
  await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("stacked-dispatch");
  await expect(pane(page, "prs")).toHaveCount(0);
  await expect(pane(page, "issues")).toBeVisible();
  await expect.poll(() => layouts.buckets.get("desktop")?.layout ?? null).not.toBeNull();
  expect(layouts.presets.size).toBe(0);
});

test("a preset name Glance already has is refused, and the decision area still grows for a new ask", async ({ page }) => {
  const { emit } = await open(page, [snoozed(5)]);
  const quiet = await height(page, "needs");
  await fromMenu(page, "Edit layout");
  await page.getByRole("button", { name: "Save preset" }).click();
  await page.getByLabel("Preset name").fill("Glance");
  await page.keyboard.press("Enter");
  await expect(page.locator(".edit-problem")).toContainText('a layout preset named "Glance" exists');
  await page.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Done" }).click();
  await away(page);
  await emit(board([ask(1), snoozed(5)]));
  await expect(line(page)).toContainText("1 due");
  await expect.poll(() => height(page, "needs")).toBeGreaterThan(quiet + 60);
});

for (const theme of ["dark", "light"] as const) {
  for (const [width, h] of [
    [1440, 900],
    [820, 700],
  ] as const) {
    test(`reads clearly at ${width} by ${h} in ${theme}, quiet and with an ask due`, async ({ page }, info) => {
      const { emit } = await open(page, [snoozed(2)], { width, height: h, theme });
      await expect(line(page)).toContainText("Nothing needs you now");
      await oneLine(page);
      expect(await contrast(line(page).locator(".nc-glance-say"))).toBeGreaterThanOrEqual(4.5);
      expect(await pane(page, "needs").locator(".pane-body").evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
      await page.screenshot({ scale: "css", path: info.outputPath("glance-quiet.png") });

      await emit(board([ask(0), ask(1), snoozed(2)]));
      await expect(line(page)).toContainText("2 due");
      const top = tiles(page).first();
      await expect(top.locator(".nc-target")).toBeInViewport();
      await expect(top.getByRole("button", { name: /^merge, reply to c\d widgets#1\d$/ })).toBeInViewport();
      expect(await contrast(line(page).locator(".nc-glance-say"))).toBeGreaterThanOrEqual(4.5);
      expect(await pane(page, "needs").locator(".pane-body").evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
      await expect.poll(() => height(page, "initiatives")).toBeGreaterThan(96);
      await page.screenshot({ scale: "css", path: info.outputPath("glance-due.png") });
    });
  }
}
