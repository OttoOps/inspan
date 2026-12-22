import { expect, test, type Page } from "@playwright/test";
import { boardState, contrast, FakeLayouts, fits, fromMenu, pane, pinFonts, searchBox, serveBoard, serveLayouts, shown, slot, visibleWords, watchCsp } from "./board";
import { mixedGlance, pilotDecision } from "./load";

let violations: (() => Promise<string[]>) | null = null;

test.beforeEach(async ({ page, isMobile }) => {
  test.skip(isMobile, "These cases exercise the docked preset. The phone tab is covered by dispatch.spec.ts.");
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

interface Moved {
  id: string;
  kind: "merge" | "start";
  observedAt: string;
}

const minsAgo = (m: number) => new Date(Date.now() - m * 60000).toISOString();

function merged(n: number, mins: number, threads: string[] = []): Moved {
  return {
    id: `merge:github:acme/widgets#${n}`,
    kind: "merge",
    observedAt: minsAgo(mins),
    mergedAt: minsAgo(mins + 2),
    pr: { forge: "github", repo: "acme/widgets", number: n, reference: `acme/widgets#${n}`, url: `https://github.com/acme/widgets/pull/${n}` },
    tickets: threads.map((t) => ({ thread: t, missing: false, label: t.replace("th-", "widgets#"), issue: t.replace("th-", "acme/widgets#"), part: null, initiative: null, done: false })),
    repo: "acme/widgets",
    project: null,
  } as Moved;
}

function started(n: number, mins: number, repo = "widgets"): Moved {
  const label = `${repo}#${n}`;
  return {
    id: `start:th-${n}`,
    kind: "start",
    observedAt: minsAgo(mins),
    mergedAt: null,
    pr: null,
    tickets: [{ thread: `th-${n}`, missing: false, label, issue: `acme/${label}`, part: null, initiative: null, done: false }],
    repo: `acme/${repo}`,
    project: null,
  } as Moved;
}

function hour(events: Moved[] = [], over: Record<string, unknown> = {}) {
  const count = (kind: string) => events.filter((e) => e.kind === kind).length;
  return {
    status: "complete",
    windowMins: 60,
    from: minsAgo(60),
    asOf: minsAgo(0),
    recordedSince: minsAgo(240),
    observedThrough: minsAgo(1),
    staleAfter: minsAgo(-30),
    gaps: [],
    merges: { total: count("merge"), shown: count("merge") },
    starts: { total: count("start"), shown: count("start") },
    truncated: false,
    events,
    error: null,
    ...over,
  };
}

function board(cards: unknown[], tickets = 8, history: unknown = hour()) {
  const tree = Array.from({ length: tickets }, (_, i) => ticket(i));
  const base = boardState(cards);
  return { ...base, tree, history, counts: { cards: cards.length, tickets: tree.length, running: 4, settled: 0, newIssues: 0 } };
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
  return (next: object) =>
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
  overview?: boolean;
  width?: number;
  height?: number;
  theme?: "dark" | "light";
  layouts?: FakeLayouts;
  tickets?: number;
  state?: unknown;
  flow?: unknown;
}

async function open(page: Page, cards: unknown[], o: Open = {}) {
  await page.setViewportSize({ width: o.width ?? 1440, height: o.height ?? 900 });
  if (o.theme) await page.addInitScript((mode) => localStorage.setItem("t3board.theme", mode), o.theme);
  violations = await watchCsp(page);
  const state = o.state ?? board(cards, o.tickets);
  const emit = await stream(page, state);
  await serveBoard(page, state);
  const flow = { now: o.flow };
  if (o.flow) await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: flow.now }));
  const layouts = await serveLayouts(page, o.layouts ?? glanceLayouts());
  await page.goto("./");
  await expect(pane(page, "needs")).toBeVisible();
  if (!o.overview && !o.layouts) await boardDetails(page);
  return { emit, layouts, flow };
}

const dashboard = (page: Page) => page.getByRole("region", { name: "Initiative progress" });
async function boardDetails(page: Page) {
  await dashboard(page).getByRole("button", { name: /Board details/ }).click();
  await away(page);
  await expect(pane(page, "needs")).toBeInViewport();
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
  await page.getByRole("button", { name: "Done", exact: true }).click();
}

async function oneLine(page: Page) {
  const box = await line(page).boundingBox();
  expect(box?.height ?? 0).toBeLessThan(40);
}

async function away(page: Page) {
  await page.mouse.move(2, 2);
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
}

test("the Glance switch protects a customized layout when storage is full", async ({ page }) => {
  const { layouts } = await open(page, [], { layouts: new FakeLayouts() });
  await page.evaluate(() => localStorage.setItem("inspan.layout.choice.desktop", "classic-3-column"));
  await fromMenu(page, "Edit layout");
  await page.getByRole("group", { name: "Panes on the board" }).getByRole("button", { name: "Initiatives" }).click();
  await page.getByRole("button", { name: "Done", exact: true }).click();
  await expect.poll(() => layouts.buckets.get("desktop")?.layout ?? null).not.toBeNull();
  const saved = layouts.buckets.get("desktop");
  const fillStorage = () => {
    Storage.prototype.setItem = () => { throw new DOMException("full", "QuotaExceededError"); };
  };
  const toggle = page.getByRole("button", { name: "Glance", exact: true });
  const warning = page.getByRole("alert").filter({ hasText: /browser.*layout/i });
  await page.evaluate(fillStorage);
  await toggle.click();
  await expect(warning).toBeVisible();
  expect(layouts.buckets.get("desktop")).toEqual(saved);
  await page.reload();
  await expect(pane(page, "issues")).toBeVisible();
  await expect(pane(page, "initiatives")).toHaveCount(0);
  await page.evaluate(fillStorage);
  await toggle.click();
  await expect(warning).toBeVisible();
  await fromMenu(page, "Edit layout");
  await page.getByRole("button", { name: "Save preset" }).click();
  await page.getByLabel("Preset name").fill("My triage");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(warning).toHaveCount(0);
  await page.getByRole("button", { name: "Done", exact: true }).click();
  await toggle.click();
  await expect(toggle).toHaveAttribute("title", "Return to My triage");
  await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("glance");
  await page.reload();
  await expect(toggle).toHaveAttribute("title", "Return to My triage");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  await expect(pane(page, "initiatives")).toHaveCount(0);
  await pickPreset(page, "Classic 3-Column");
  await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("classic-3-column");
  await toggle.click();
  await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("glance");
  await page.reload();
  await expect(toggle).toHaveAttribute("title", "Return to Classic 3-Column");
});

for (const blocked of ["switch", "reload"]) {
  test(`Glance remembers the return preset when storage reads fail on ${blocked}`, async ({ page }) => {
    const { layouts } = await open(page, [], { layouts: new FakeLayouts("split-triage") });
    const toggle = page.getByRole("button", { name: "Glance", exact: true });
    await toggle.click();
    await expect(toggle).toHaveAttribute("title", "Return to Split Triage");
    await pickPreset(page, "Classic 3-Column");
    await page.evaluate((when) => {
      const denied = () => { throw new DOMException("blocked", "SecurityError"); };
      Storage.prototype.setItem = denied;
      if (when === "switch") Storage.prototype.getItem = denied;
    }, blocked);
    await toggle.click();
    await expect(toggle).toHaveAttribute("title", "Return to Classic 3-Column");
    await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("glance");
    if (blocked === "reload") await page.addInitScript(() => {
      Object.defineProperty(window, "localStorage", { get() { throw new DOMException("blocked", "SecurityError"); } });
    });
    await page.reload();
    await expect(toggle).toBeEnabled();
    await expect(toggle).toHaveAttribute("title", "Return to Classic 3-Column");
    await toggle.click();
    await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("classic-3-column");
  });
}

for (const move of [false, true]) {
  test(`Glance retry ${move ? "leaves focus where the user moved it" : "returns focus to Glance when layouts load"}`, async ({ page }) => {
    const layouts = new FakeLayouts();
    const handle = layouts.handle.bind(layouts);
    let release = () => {};
    const held = new Promise<void>((done) => (release = done));
    layouts.handle = (route) => route.fulfill({ status: 503, json: { error: "Restarting" } });
    await open(page, [], { layouts });
    const toggle = page.getByRole("button", { name: "Glance", exact: true });
    const retry = page.getByRole("button", { name: "Try again" });
    const menu = page.getByRole("button", { name: "Menu", exact: true });
    await expect(toggle).toBeDisabled();
    await expect(page.getByRole("alert").filter({ hasText: /Glance/ })).toBeVisible();
    layouts.handle = (route) => held.then(() => handle(route));
    await retry.press("Enter");
    await expect(retry).toBeDisabled();
    await expect(retry).toBeFocused();
    if (move) await menu.focus();
    release();
    await expect(toggle).toBeEnabled();
    await expect(move ? menu : toggle).toBeFocused();
    expect(layouts.puts).toEqual([]);
    await toggle.click();
    await expect(line(page)).toBeVisible();
  });
}

test("the visible Glance button returns to the previous preset after a reload", async ({ page }) => {
  const { layouts } = await open(page, [], { layouts: new FakeLayouts("classic-3-column") });
  const toggle = page.getByRole("button", { name: "Glance", exact: true });
  await expect(toggle).toBeInViewport();
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  await toggle.press("Space");
  await expect(toggle).toBeFocused();
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  await expect(line(page)).toContainText("Nothing needs you now");
  await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("glance");
  await page.reload();
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  await expect(toggle).toHaveAttribute("title", "Return to Classic 3-Column");
  await toggle.click();
  await expect(pane(page, "issues")).toBeVisible();
  await expect(pane(page, "initiatives")).toHaveCount(0);
  await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("classic-3-column");
});

test("Glance on a new tablet layout switches back to Stacked Dispatch", async ({ page }) => {
  const { layouts } = await open(page, [], { width: 721, layouts: new FakeLayouts(null) });
  const toggle = page.getByRole("button", { name: "Glance", exact: true });
  await expect(toggle).toBeInViewport();
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  await expect(toggle).toHaveAttribute("title", "Return to Stacked Dispatch");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  await expect(line(page)).toHaveCount(0);
  await expect.poll(() => layouts.buckets.get("tablet")?.active).toBe("stacked-dispatch");
});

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
  await page.getByRole("button", { name: "Done", exact: true }).click();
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
  await page.getByRole("button", { name: "Done", exact: true }).click();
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

function work(n: number, over: Record<string, unknown> = {}) {
  return { ...ticket(0), thread: `th-${n}`, label: `widgets#${n}`, issue: `acme/widgets#${n}`, title: `Widgets ticket ${n}`, status: "idle", pr: null, ...over };
}

const running = (n: number) => ({ thread: `w-${n}`, label: `widgets#${n} PR 1/1`, status: "running", done: false, upAt: ago(2) });

interface Effort {
  id: string;
  name: string;
  kind: string;
  done: number;
  total: number | null;
  more?: boolean;
  ready?: number;
  from?: number;
  threads: string[];
}

function rollupOf(e: Effort) {
  const ids = (from: number, n: number) => Array.from({ length: n }, (_, i) => `acme/widgets#${from + i}`);
  return {
    id: e.id,
    name: e.name,
    kind: e.kind,
    repo: "acme/widgets",
    runId: e.kind.endsWith("_run") ? e.id : null,
    epicId: e.kind === "epic" ? e.id.slice(5) : null,
    progress: {
      done: e.done,
      total: e.total,
      running: 0,
      blocked: 0,
      failed: 0,
      needsYou: 0,
      idle: 0,
      paused: 0,
      waiting: 0,
      ready: e.ready ?? 0,
      skipped: 0,
      graphWaiting: [],
      graphReady: ids(e.from ?? 900, e.ready ?? 0),
      graphDone: ids(800, e.done),
      graphSkipped: [],
      moreSubIssues: e.more ? true : null,
    },
    slots: { used: 0, activeWork: 0, activeWorkers: 0, includesWatcher: false },
    health: { state: "idle", reason: "" },
    ticketThreads: e.threads,
  };
}

const FILLER = 16;

function efforts(): { tree: unknown[]; rollups: Effort[] } {
  const tree = [
    work(12, { status: "running", workers: [running(12), running(112)], activeSlots: 2, lastProgressAt: ago(3) }),
    work(13, { activeSlots: 1 }),
    work(20, {
      status: "running",
      workers: [running(20)],
      activeSlots: 1,
      latest: { handle: "m20", kind: "note", head: "Pushed the fix, waiting for CI", activity: "waiting_for_ci", iso: ago(2), thread: "w-20", label: "widgets#20 PR 1/1", role: "worker" },
    }),
    work(41, { progress: { step: 2, of: 3, merged: 1 } }),
    work(50, { workers: [{ thread: "w-50", label: "widgets#50 PR 1/2", status: "failed", done: false, upAt: ago(90) }] }),
    work(60, { lastProgressAt: ago(300), upAt: ago(300) }),
    work(70, { repo: null, issue: null, label: "chore", title: "Tidy up", thread: "th-70" }),
    ...Array.from({ length: FILLER }, (_, i) => work(200 + i, { status: "running", workers: [running(200 + i)] })),
  ];
  const rollups: Effort[] = [
    { id: "run-1", name: "Sync engine v2", kind: "epic_run", done: 3, total: 8, ready: 2, threads: ["th-12", "th-13"] },
    { id: "track:billing", name: "Billing", kind: "track", done: 0, total: null, threads: ["th-20"] },
    { id: "epic:acme/widgets#40", name: "Export formats", kind: "epic", done: 2, total: 5, more: true, threads: ["th-41"] },
    { id: "run-2", name: "Search reindex", kind: "epic_run", done: 0, total: 3, threads: ["th-50"] },
    { id: "milestone:1.4", name: "Milestone 1.4", kind: "milestone", done: 0, total: null, threads: ["th-60"] },
    ...Array.from({ length: FILLER }, (_, i) => ({ id: `track:lane-${i}`, name: `Lane ${String(i).padStart(2, "0")}`, kind: "track", done: 0, total: null, threads: [`th-${200 + i}`] })),
  ];
  return { tree, rollups };
}

function effortBoard(cards: unknown[], tree = efforts().tree, history: unknown = hour()) {
  const base = board(cards, 0, history);
  return { ...base, flow: true, tree, counts: { ...base.counts, tickets: tree.length } };
}

function queued(e: Effort) {
  const at = e.from ?? 900;
  return Array.from({ length: e.ready ?? 0 }, (_, i) => ({
    repo: "acme/widgets",
    number: at + i,
    label: `widgets#${at + i}`,
    url: `https://github.com/acme/widgets/issues/${at + i}`,
    title: `Widgets issue ${at + i}`,
    priority: null,
    milestone: null,
    createdAt: ago(60),
    parent: null,
    unblockedBy: [],
    wait: { kind: "capFull", actor: "work", hold: "enforced", next: "a worker or ticket anywhere on the board finishes or is paused: the execution slots (maxActiveWork) are full", targets: [{ kind: "setting", key: "maxActiveWork" }] },
  }));
}

function effortFlow(rollups = efforts().rollups) {
  const budget = (used: number, cap: number) => ({ used, cap, free: Math.max(0, cap - used) });
  return {
    enabled: true,
    launch: "auto",
    maxTickets: 4,
    maxTicketsTotal: 30,
    active: 4,
    free: 0,
    running: [],
    queue: rollups.flatMap(queued),
    blocked: [],
    skipped: [],
    runs: [],
    capacity: { flow: budget(2, 4), tickets: budget(20, 30), execution: budget(24, 24), room: 0, free: 0, heldBy: "execution", runningWorkers: 19, pendingLaunches: 0, watchers: 0, offers: 0, eligible: 2, runs: [] },
    graph: { nodes: [], edges: [], warnings: [] },
    initiatives: rollups.map(rollupOf),
    syncedAt: ago(1),
    stale: false,
  };
}

const ini = (page: Page) => pane(page, "initiatives");
const effort = (page: Page, id: string) => ini(page).locator(`tr[data-init="${id}"]`);

async function openEfforts(page: Page, cards: unknown[] = [snoozed(0)], o: Open = {}) {
  const run = await open(page, cards, { state: effortBoard(cards), flow: effortFlow(), ...o });
  await expect(effort(page, "run-1")).toBeVisible();
  return run;
}

test("Glance gives each initiative one row with done over total, an explicit unknown total and its constraint", async ({ page }) => {
  await openEfforts(page, [snoozed(0), ask(29, { kind: "blocker", label: "widgets#41", ticket: "th-41", text: "Export fails on main.", options: ["retry"] })]);
  const rows = ini(page).locator("tr[data-init]");
  await expect(rows).toHaveCount(5 + FILLER + 1);
  const heights = await rows.evaluateAll((els) => els.map((el) => Math.round(el.getBoundingClientRect().height)));
  expect(new Set(heights)).toEqual(new Set([32]));

  const sync = effort(page, "run-1");
  await expect(sync.locator(".ini-g-name")).toContainText("Sync engine v2");
  await expect(sync.locator(".ini-g-done")).toContainText("3/8 done");
  await expect(sync.locator(".ini-g-done .sr")).toHaveText("3 of 8 done");
  await expect(sync.locator(".ini-g-done .ini-bar")).toBeVisible();
  await expect(sync.locator(".ini-g-state")).toContainText("2 ready · execution slots full");
  await expect(sync.locator(".ini-g-cap")).toContainText("2 workers · 3 slots");
  await expect(sync.locator(".ini-g-cap .sr")).toHaveText("2 workers running · 3 execution slots in use");

  const billing = effort(page, "track:billing");
  await expect(billing.locator(".ini-g-done")).toContainText("1 open · ? total");
  await expect(billing.locator(".ini-g-done .sr")).toHaveText("1 ticket open, done and total unknown");
  await expect(billing.locator(".ini-bar")).toHaveCount(0);
  await expect(billing.locator(".ini-att")).toContainText("widgets#20 running");
  await expect(billing.locator(".ini-g-phase")).toHaveText(", current activity Waiting for CI");
  await expect(billing.locator(".ini-g-phase")).toHaveAttribute("title", "Current activity of widgets#20, from its latest progress note");

  const exports = effort(page, "epic:acme/widgets#40");
  await expect(exports.locator(".ini-g-done")).toContainText("2/5+ done");
  await expect(exports).not.toContainText("Step 2/3");
  await expect(exports.locator(".ini-g-health")).toContainText("Blocked on you");
  await expect(exports.getByRole("button", { name: "View the blocker for widgets#41 in Needs you" })).toBeVisible();

  await expect(effort(page, "run-2").locator(".ini-g-sig")).toHaveText("Worker failed 1h");
  await expect(effort(page, "run-2").locator(".ini-g-ref")).toHaveText("widgets#50 PR 1/2");
  await expect(effort(page, "milestone:1.4").locator(".ini-g-sig")).toHaveText("Silent 5h");
  await expect(effort(page, "milestone:1.4").locator(".ini-g-ref")).toHaveText("widgets#60");
  await expect(ini(page).locator("tfoot tr[data-init]")).toContainText("1 open");
});

test("the investigation heading and the decision area stay in view while Initiatives scrolls", async ({ page }) => {
  await openEfforts(page, [ask(0), ask(1)], { height: 700 });
  const body = ini(page).locator(".pane-body");
  const head = ini(page).locator(".ini-inv-pin");
  await expect(head).toContainText("Needs investigation 2");
  await expect(head).toHaveAccessibleName("Needs investigation 2, 1 failed · 1 silent");
  await expect.poll(() => body.evaluate((el) => el.scrollHeight > el.clientHeight + 100)).toBe(true);
  await body.evaluate((el) => (el.scrollTop = el.scrollHeight));
  await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBeGreaterThan(100);
  const bottom = await body.evaluate(el => el.scrollTop);
  await body.hover();
  await page.mouse.wheel(0, -80);
  await expect.poll(() => body.evaluate(el => el.scrollTop)).toBeLessThan(bottom);
  await expect(dashboard(page).locator("h1")).not.toBeInViewport();
  await body.evaluate((el) => (el.scrollTop = el.scrollHeight));
  const inside = async (l: ReturnType<typeof pane>) => {
    const b = await body.boundingBox();
    const x = await l.boundingBox();
    return !!b && !!x && x.y >= b.y - 1 && x.y + x.height <= b.y + b.height + 1;
  };
  await expect.poll(() => inside(head)).toBe(true);
  await expect.poll(() => inside(ini(page).locator("tfoot tr[data-init]"))).toBe(true);
  await expect(line(page)).toBeInViewport();
  await expect(tiles(page).first().getByRole("button", { name: /^merge, reply to/ })).toBeInViewport();

  await ini(page).locator("tfoot tr[data-init]").evaluate((el) => {
    el.tabIndex = -1;
    el.focus();
  });
  const clear = () =>
    page.evaluate(() => {
      const row = document.activeElement?.closest("tr[data-init]");
      const top = document.querySelector('[data-pane="initiatives"] .ini-inv-pin');
      return !!row && !!top && row.getBoundingClientRect().top >= top.getBoundingClientRect().bottom - 1;
    });
  for (let i = 0; i < 8; i++) {
    await page.keyboard.press("k");
    await expect.poll(clear, `row ${i + 1} above the last`).toBe(true);
  }
});

test("a burst of asks leaves Initiatives in reach, and the keyboard walks its rows and opens one", async ({ page }) => {
  const burst = Array.from({ length: 12 }, (_, i) => ask(188 + i, i < 2 ? { kind: "blocker", text: "Tests fail on main.", options: ["retry"] } : {}));
  await openEfforts(page, burst);
  await expect(line(page)).toContainText("12 due");
  const dock = await dockHeight(page);
  const first = ini(page).locator("tbody tr[data-init]").first();
  await expect.poll(() => height(page, "initiatives")).toBeGreaterThan(dock * 0.35);
  await expect(first).toBeInViewport();
  await pane(page, "needs").getByRole("button", { name: "Show all 12" }).click();
  await expect(tiles(page)).toHaveCount(12);
  await away(page);
  await expect.poll(() => height(page, "initiatives")).toBeGreaterThan(dock * 0.35);
  await expect(first).toBeInViewport();

  const inv = ini(page).locator(".ini-inv-row[data-inv]");
  await expect(inv).toHaveCount(2);
  await page.getByRole("link", { name: "Skip to Initiatives" }).focus();
  await page.keyboard.press("Enter");
  await expect(inv.first()).toBeFocused();
  await page.keyboard.press("j");
  await expect(inv.nth(1)).toBeFocused();
  await page.keyboard.press("j");
  await expect(first).toBeFocused();
  await page.keyboard.press("j");
  const second = ini(page).locator("tbody tr[data-init]").nth(1);
  await expect(second).toBeFocused();
  await page.keyboard.press("k");
  await expect(first).toBeFocused();
  const name = await first.locator(".ini-name").innerText();
  await page.keyboard.press("Enter");
  const facts = page.getByRole("region", { name: name + " details" });
  await expect(facts).toBeVisible();
  await expect(first.locator(".ini-summary")).toBeFocused();
  const inspect = facts.getByRole("button", { name: "Open full inspector" });
  await inspect.click();
  const drawer = page.getByRole("dialog");
  await expect(drawer.getByRole("heading", { level: 2 })).toContainText(name);
  await expect(first).toHaveAttribute("data-inspected", "true");
  await page.keyboard.press("Escape");
  await expect(drawer).toHaveCount(0);
  await expect(inspect).toBeFocused();
  await page.keyboard.press("j");
  await expect(second).toBeFocused();
  await facts.getByRole("button", { name: "Collapse", exact: true }).press("k");
  await expect(inv.nth(1)).toBeFocused();
  await inspect.press("Escape");
  await expect(first.locator(".ini-summary")).toBeFocused();
});

test("a live refresh updates a row in place, and holds the rows while the pointer is on them", async ({ page }) => {
  const { emit, flow } = await openEfforts(page);
  const sync = effort(page, "run-1");
  const billing = effort(page, "track:billing");
  await expect(sync.locator(".ini-g-done")).toContainText("3/8 done");
  await away(page);
  const { tree, rollups } = efforts();
  const done = (n: number) => rollups.map((r) => (r.id === "run-1" ? { ...r, done: n, ready: 5 - n } : r));
  const asked = [snoozed(0), ask(8, { label: "widgets#20", ticket: "th-20" })];
  flow.now = effortFlow(done(4));
  await emit(effortBoard(asked, tree));
  await expect(sync.locator(".ini-g-done")).toContainText("4/8 done");
  await expect(billing.locator(".ini-g-health")).toContainText("Needs you");
  await expect(billing.getByRole("button", { name: "View the decision for widgets#20 in Needs you" })).toBeVisible();
  const box = await sync.boundingBox();

  await billing.locator(".ini-name").hover();
  const docs = { id: "track:docs", name: "Docs refresh", kind: "track", done: 0, total: null, threads: ["th-400"] };
  flow.now = effortFlow([...done(5), docs]);
  await emit(effortBoard(asked, [...tree, work(400, { status: "running", workers: [running(400)] })]));
  await expect(ini(page).getByRole("button", { name: "Show 1 new in Initiatives" })).toBeVisible();
  await expect(sync.locator(".ini-g-done")).toContainText("4/8 done");
  await expect(effort(page, "track:docs")).toHaveCount(0);
  expect(await sync.boundingBox()).toEqual(box);
  await away(page);
  await expect(effort(page, "track:docs")).toBeVisible();
  await expect(sync.locator(".ini-g-done")).toContainText("5/8 done");
  await expect(effort(page, "track:docs").locator(".ini-g-done")).toContainText("1 open · ? total");
});

test("an initiative with queued work and no ticket gets one row in Glance and the full table, opens, matches a search and holds like the rest", async ({ page }) => {
  const { tree, rollups } = efforts();
  const payouts: Effort = { id: "track:payouts", name: "Payouts", kind: "track", done: 0, total: null, ready: 2, from: 950, threads: [] };
  const { emit, flow } = await openEfforts(page, [snoozed(0)], { flow: effortFlow([...rollups, payouts]) });
  await expect(ini(page).locator("tr[data-init]")).toHaveCount(5 + FILLER + 2);
  const row = effort(page, "track:payouts");
  await expect(row.locator(".ini-g-name")).toContainText("Payouts");
  await expect(row.locator(".ini-g-done")).toContainText("2 open · ? total");
  await expect(row.locator(".ini-g-done .sr")).toHaveText("2 issues open with no ticket yet, done and total unknown");
  await expect(row.locator(".ini-g-state")).toContainText("2 ready · execution slots full");

  await effort(page, "run-1").locator(".ini-name").hover();
  const refunds: Effort = { ...payouts, id: "track:refunds", name: "Refunds", from: 960 };
  flow.now = effortFlow([...rollups, payouts, refunds]);
  await emit(effortBoard([snoozed(0)], tree.filter((t) => (t as { thread: string }).thread !== "th-70")));
  await expect(ini(page).getByRole("button", { name: "Show 1 new in Initiatives" })).toBeVisible();
  await expect(effort(page, "track:refunds")).toHaveCount(0);
  await away(page);
  await expect(effort(page, "track:refunds").locator(".ini-g-state")).toContainText("2 ready · execution slots full");

  await row.locator(".ini-go").click();
  const drawer = page.getByRole("dialog");
  await expect(drawer.getByRole("heading", { level: 2 })).toHaveText("Payouts");
  await page.keyboard.press("Escape");
  await expect(drawer).toHaveCount(0);

  const box = await searchBox(page);
  await box.fill("Payouts");
  await expect(ini(page).locator("tbody tr[data-init]")).toHaveCount(1);
  await expect(row).toBeVisible();
  await box.fill("");
  await away(page);
  await pickPreset(page, "Stacked Dispatch");
  await expect(ini(page).locator("table.ini-tab")).toBeVisible();
  await expect(row.locator(".ini-c-prog")).toHaveText("2 open · ? total · 2 ready");
  await expect(row.locator(".ini-why")).toHaveText("2 ready · execution slots full");
});

async function reasonBesideAsk(page: Page, label: string, whole = true) {
  const state = effort(page, "run-2").locator(".ini-g-state");
  const asked = state.getByRole("button", { name: "View the decision for widgets#50 in Needs you" });
  await asked.focus();
  expect(await state.evaluate((el) => el.scrollLeft), `${label} ask in its cell`).toBe(0);
  const [cell, button, sig] = await Promise.all([state.boundingBox(), asked.boundingBox(), state.locator(".ini-g-sig").boundingBox()]);
  expect(button!.x + button!.width, `${label} ask in its cell`).toBeLessThanOrEqual(cell!.x + cell!.width + 0.5);
  expect(button!.width, `${label} ask still shown`).toBeGreaterThan(20);
  const reason = state.locator(".ini-g-sig .mark-w");
  expect(await reason.evaluate((el) => el.scrollWidth <= el.clientWidth + 1), `${label} signal reason whole`).toBe(whole);
  const box = await reason.boundingBox();
  expect(box!.x + box!.width, `${label} signal reason beside the ask`).toBeLessThanOrEqual(sig!.x + sig!.width + 0.5);
  await asked.blur();
}

for (const theme of ["dark", "light"] as const) {
  test(`initiative rows stay one line and read clearly from wide to narrow in ${theme}`, async ({ page }, info) => {
    await openEfforts(page, [snoozed(0), ask(38)], { width: 1280, height: 800, theme });
    const rows = ini(page).locator("tr[data-init]");
    const sync = effort(page, "run-1");
    for (const width of [1200, 800, 600, 440, 400]) {
      await slot(page, "initiatives", width);
      await expect.poll(() => rows.evaluateAll((els) => els.every((el) => Math.round(el.getBoundingClientRect().height) === 32))).toBe(true);
      await fits(page, "initiatives");
      expect(await sync.locator(".ini-name").evaluate((el) => el.getBoundingClientRect().width)).toBeGreaterThan(70);
      await expect(sync.locator(".ini-g-n")).toBeVisible();
      await expect(sync.locator(".ini-g-n")).toContainText("3/8");
      expect(await shown(sync.locator(".ini-g-cap"))).toBe(width > 880);
      expect(await shown(sync.locator(".ini-g-state"))).toBe(width > 420);
      expect(await shown(sync.locator(".ini-g-done .ini-bar"))).toBe(width > 640);
      for (const el of [sync.locator(".ini-name"), sync.locator(".ini-g-n"), effort(page, "run-2").locator(".ini-g-health .mark")]) {
        expect(await contrast(el), `${theme} ${width}`).toBeGreaterThanOrEqual(4.5);
      }
      if (width > 420) {
        expect(await contrast(sync.locator(".ini-g-launch")), `${theme} ${width} state`).toBeGreaterThanOrEqual(4.5);
        const phase = await effort(page, "track:billing")
          .locator(".ini-att")
          .evaluate((att) => {
            const fact = att.querySelector(".ini-att-fact")!;
            const a = att.getBoundingClientRect();
            const c = att.querySelector(".ini-g-phase")!.getBoundingClientRect();
            return {
              whole: c.top >= a.top - 0.5 && c.bottom <= a.bottom + 0.5 && c.right <= a.right + 0.5,
              gone: c.top >= a.bottom - 0.5,
              factWhole: fact.scrollWidth <= fact.clientWidth + 1,
              factFits: fact.scrollWidth <= att.clientWidth + 1,
            };
          });
        expect(phase.whole !== phase.gone, `${theme} ${width} phase whole or gone`).toBe(true);
        expect(phase.factWhole, `${theme} ${width} fact keeps its room`).toBe(phase.factFits);
        if (width >= 1200) expect(phase.whole, `${theme} ${width} phase shown`).toBe(true);
        if (phase.whole) expect(await contrast(effort(page, "track:billing").locator(".ini-g-phase")), `${theme} ${width} phase`).toBeGreaterThanOrEqual(4.5);
        await reasonBesideAsk(page, `${theme} ${width}`);
      }
      expect(await contrast(ini(page).locator(".ini-inv-tally")), `${theme} ${width} tally`).toBeGreaterThanOrEqual(4.5);
      await ini(page).screenshot({ path: info.outputPath(`glance-initiatives-${width}.png`) });
    }
  });
}

for (const theme of ["dark", "light"] as const) {
  test(`an inferred wait sits beside its idle fact, marked as inferred, whole or gone in ${theme}`, async ({ page }) => {
    const legal = work(80, { gate: "waiting_for_the_legal_team_to_approve_the_license", gateSince: ago(20), inferredWait: { reason: "external_approval", provider: "typesafe" }, lastProgressAt: ago(20), upAt: ago(20) });
    const checks = work(81, { pr: { number: 81, state: "open", readiness: { checks: "pending" } }, lastProgressAt: ago(15), upAt: ago(15) });
    const tree = [...efforts().tree, legal, checks];
    const rollups = [
      ...efforts().rollups,
      { id: "track:legal", name: "Legal review", kind: "track", done: 0, total: null, threads: ["th-80"] },
      { id: "track:checks", name: "Checks", kind: "track", done: 0, total: null, threads: ["th-81"] },
    ];
    const cards = [snoozed(0)];
    await openEfforts(page, cards, { state: effortBoard(cards, tree), flow: effortFlow(rollups), width: 1280, height: 800, theme });
    const row = effort(page, "track:legal");
    const chip = row.locator(".ini-g-wait");
    await expect(row.locator(".ini-att-fact")).toHaveText("widgets#80 idle 20m");
    await expect(chip).toHaveText(", Likely waiting for approval");
    await expect(chip).toHaveAttribute("data-inferred", "");
    await expect(chip).toHaveAttribute("title", 'Wait of widgets#80, inferred by TypeSafe Jev from its open wait "waiting for the legal team to approve the license"');
    await expect(row.locator(".ini-g-state")).toHaveAttribute("title", "widgets#80 idle 20m, likely waiting for approval");
    await expect(row.locator(".ini-g-health")).toContainText("Idle");
    const fixed = effort(page, "track:checks").locator(".ini-g-wait");
    await expect(fixed).toHaveText(", Waiting for CI");
    expect(await fixed.getAttribute("data-inferred")).toBeNull();
    expect(await chip.evaluate((el) => getComputedStyle(el).borderTopStyle)).toBe("dashed");
    expect(await fixed.evaluate((el) => getComputedStyle(el).borderTopStyle)).toBe("solid");
    for (const width of [1200, 800, 600, 440]) {
      await slot(page, "initiatives", width);
      await fits(page, "initiatives");
      for (const id of ["track:legal", "track:checks"]) {
        const fit = await effort(page, id)
          .locator(".ini-att")
          .evaluate((att) => {
            const fact = att.querySelector(".ini-att-fact")!;
            const a = att.getBoundingClientRect();
            const c = att.querySelector(".ini-g-wait")!.getBoundingClientRect();
            return {
              whole: c.top >= a.top - 0.5 && c.bottom <= a.bottom + 0.5 && c.right <= a.right + 0.5,
              gone: c.top >= a.bottom - 0.5,
              factWhole: fact.scrollWidth <= fact.clientWidth + 1,
              factFits: fact.scrollWidth <= att.clientWidth + 1,
            };
          });
        expect(fit.whole !== fit.gone, `${theme} ${width} ${id} wait whole or gone`).toBe(true);
        expect(fit.factWhole, `${theme} ${width} ${id} fact keeps its room`).toBe(fit.factFits);
        if (width >= 1200) expect(fit.whole, `${theme} ${width} ${id} wait shown`).toBe(true);
        if (fit.whole) expect(await contrast(effort(page, id).locator(".ini-g-wait")), `${theme} ${width} ${id} wait`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });
}

test("a long investigation reason stays whole beside an ask, and the stop's issue gives way first", async ({ page }) => {
  const tree = efforts().tree.map((t) =>
    (t as { thread: string }).thread === "th-50" ? work(50, { workers: [{ thread: "w-50", label: "widgets#50 PR 1/2", status: "gone", done: false, upAt: ago(144 * 60) }] }) : t,
  );
  const cards = [snoozed(0), ask(38)];
  await openEfforts(page, cards, { state: effortBoard(cards, tree), width: 1280, height: 800 });
  await expect(effort(page, "run-2").locator(".ini-g-sig")).toHaveText("Worker thread gone 144h");
  const ref = effort(page, "run-2").locator(".ini-g-ref");
  for (const width of [1200, 786, 660]) {
    await slot(page, "initiatives", width);
    await fits(page, "initiatives");
    await reasonBesideAsk(page, `${width}`, width > 700);
    if (width < 1200) expect(await ref.evaluate((el) => el.clientWidth), `${width} issue gives way first`).toBe(0);
  }
});

test("switching to Stacked Dispatch and back keeps Initiatives' scroll and the filter, and brings back the full table", async ({ page }) => {
  await openEfforts(page, [snoozed(0)], { height: 700 });
  const body = ini(page).locator(".pane-body");
  await body.evaluate((el) => (el.scrollTop = 160));
  await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBe(160);
  await away(page);
  await pickPreset(page, "Stacked Dispatch");
  await expect(ini(page).locator("table.ini-tab")).toBeVisible();
  await expect(ini(page).locator(".ini-glance")).toHaveCount(0);
  await expect(effort(page, "track:lane-3").locator(".ini-c-prog")).toHaveText("1 open · 1 running");
  await pickPreset(page, "Glance");
  await expect(ini(page).locator(".ini-glance")).toBeVisible();
  await expect.poll(() => ini(page).locator(".pane-body").evaluate((el) => el.scrollTop)).toBe(160);

  const box = await searchBox(page);
  await box.fill("Lane 03");
  await expect(ini(page).locator("tbody tr[data-init]")).toHaveCount(1);
  await away(page);
  await pickPreset(page, "Stacked Dispatch");
  await expect(ini(page).locator("table.ini-tab tbody tr[data-init]")).toHaveCount(1);
  await expect(box).toHaveValue("Lane 03");
  await pickPreset(page, "Glance");
  await expect(ini(page).locator(".ini-glance tbody tr[data-init]")).toHaveCount(1);
  await expect(effort(page, "track:lane-3").locator(".ini-g-done")).toContainText("1 open · ? total");
});

const moves = (page: Page) => ini(page).getByRole("region", { name: "Last hour" });
const moveHead = (page: Page) => moves(page).locator(".mv-head");
const moveRows = (page: Page) => moves(page).locator("[data-move]");
const busyHour = () => hour([started(43, 6, "gadgets"), started(42, 12), merged(7, 20, ["th-41"])]);

test("the last hour sits on one line between the decision area and Initiatives and opens from the keyboard to linked evidence", async ({ page }) => {
  await openEfforts(page, [snoozed(0)], { state: effortBoard([snoozed(0)], efforts().tree, busyHour()) });
  await expect(moveHead(page)).toHaveText(/^▸Last hour · 1 PR merged · 2 tickets started\s· as of \d\d:\d\d$/);
  const [say, move, inv] = await Promise.all([line(page).boundingBox(), moves(page).boundingBox(), ini(page).locator(".ini-inv-pin").boundingBox()]);
  expect(move!.y).toBeGreaterThan(say!.y + say!.height);
  expect(move!.y + move!.height).toBeLessThanOrEqual(inv!.y + 1);
  expect(move!.height).toBeLessThan(40);

  await moveHead(page).focus();
  await page.keyboard.press("Enter");
  await expect(moveHead(page)).toHaveAttribute("aria-expanded", "true");
  const list = moves(page).getByRole("list", { name: "Changes in the last hour" });
  await expect(list.getByRole("listitem")).toHaveText([/^\d\d:\d\dStartedgadgets#43$/, /^\d\d:\d\dStartedwidgets#42$/, /^\d\d:\d\dMergedacme\/widgets#7 · widgets#41$/]);
  await expect(list.getByRole("link", { name: "PR acme/widgets#7 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/7");
  await expect(list.getByRole("link", { name: "Issue gadgets#43" })).toHaveAttribute("href", "https://github.com/acme/gadgets/issues/43");
  await page.keyboard.press("Tab");
  await expect(list.getByRole("link", { name: "Issue gadgets#43" })).toBeFocused();
  await moveHead(page).focus();
  await page.keyboard.press(" ");
  await expect(moveHead(page)).toHaveAttribute("aria-expanded", "false");
  await expect(list).toHaveCount(0);
  await expect(effort(page, "run-1")).toBeVisible();
});

test("each event leaves the last hour on time with no new push", async ({ page }) => {
  await page.clock.install();
  await open(page, [snoozed(0)], { state: board([snoozed(0)], 8, hour([started(42, 30), merged(7, 50)], { staleAfter: minsAgo(-90) })) });
  await expect(moveHead(page)).toContainText("Last hour · 1 PR merged · 1 ticket started");
  await moveHead(page).click();
  await away(page);
  await expect(moveRows(page)).toHaveCount(2);
  await page.clock.fastForward("10:05");
  await expect(moveHead(page)).toContainText("Last hour · 1 ticket started");
  await expect(moveRows(page)).toHaveCount(1);
  await page.clock.fastForward("20:00");
  await expect(moveHead(page)).toContainText("Last hour · No recorded changes");
  await expect(moves(page)).toContainText(/No merges or ticket starts recorded since \d\d:\d\d\./);
  await expect(line(page)).toBeVisible();
});

test("a late update lands by when inspan saw it, and an older response never rolls the hour back", async ({ page }) => {
  const { emit } = await open(page, [snoozed(0)], { state: board([snoozed(0)], 8, hour([started(42, 12)])) });
  await moveHead(page).click();
  await away(page);
  await emit(board([snoozed(0)], 8, hour([started(42, 12), merged(9, 25), merged(5, 61)])));
  await expect(moveRows(page)).toHaveText([/Startedwidgets#42$/, /Mergedacme\/widgets#9$/]);
  await expect(moveHead(page)).toContainText("Last hour · 1 PR merged · 1 ticket started");

  await emit(board([snoozed(0), snoozed(1)], 8, hour([started(42, 12)], { asOf: minsAgo(5) })));
  await expect(line(page).getByRole("button", { name: "2 snoozed" })).toBeVisible();
  await expect(moveHead(page)).toContainText("Last hour · 1 PR merged · 1 ticket started");
  await expect(moveRows(page)).toHaveCount(2);
});

test("the last hour counts only what the filter keeps", async ({ page }) => {
  await open(page, [snoozed(0)], { state: board([snoozed(0)], 8, busyHour()) });
  const box = await searchBox(page);
  await box.fill("gadgets");
  await expect(moveHead(page)).toContainText("Last hour · 1 ticket started");
  await moveHead(page).click();
  await expect(moveRows(page)).toHaveCount(1);
  await expect(moves(page)).toContainText("2 more hidden by the filter.");
  await box.fill("nothing-matches-this");
  await expect(moveHead(page)).toContainText("Last hour · No changes match the filter · 3 hidden");
  await box.fill("");
  await expect(moveHead(page)).toContainText("Last hour · 1 PR merged · 2 tickets started");
});

test("an arriving event holds the open list, its focus and the pane's scroll, then shows from N new", async ({ page }) => {
  const events = Array.from({ length: 8 }, (_, i) => started(300 + i, 5 + i * 5));
  const { emit } = await openEfforts(page, [snoozed(0)], { height: 700, state: effortBoard([snoozed(0)], efforts().tree, hour(events)) });
  await moveHead(page).click();
  await expect(moveRows(page)).toHaveCount(8);
  const body = ini(page).locator(".pane-body");
  await body.evaluate((el) => (el.scrollTop = 60));
  await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBe(60);
  const link = moveRows(page).nth(4).getByRole("link");
  await link.focus();
  const box = await link.boundingBox();

  await emit(effortBoard([snoozed(0)], efforts().tree, hour([started(400, 1), ...events])));
  const more = moves(page).getByRole("button", { name: "Show 1 new in Last hour" });
  await expect(more).toBeVisible();
  await expect(moveHead(page)).toContainText("Last hour · 9 tickets started");
  await expect(link).toBeFocused();
  expect(await link.boundingBox()).toEqual(box);
  expect(await body.evaluate((el) => el.scrollTop)).toBe(60);
  await expect(moveRows(page)).toHaveCount(8);

  await more.click();
  await expect(moveRows(page)).toHaveCount(9);
  await expect(moveRows(page).first()).toHaveAttribute("data-move", "start:th-400");
  await expect(moveRows(page).first().getByRole("link")).toBeFocused();
});

for (const width of [400, 524]) {
  test(`a partial hour with held arrivals keeps its whole summary in view, and its rows in place, at ${width} px`, async ({ page }) => {
    const cards = [snoozed(0)];
    const partial = { recordedSince: minsAgo(30), gaps: [{ kind: "recording", since: minsAgo(30) }] };
    const known = [started(42, 12), started(43, 20, "gadgets")];
    const { emit } = await openEfforts(page, cards, { width: 1280, height: 800, state: effortBoard(cards, efforts().tree, hour(known, partial)) });
    await slot(page, "initiatives", width);
    await moveHead(page).click();
    expect((await moveHead(page).boundingBox())?.height ?? 0, "room for a second line whatever the fonts").toBeGreaterThanOrEqual(43);
    const link = moveRows(page).first().getByRole("link");
    await link.focus();
    const box = await link.boundingBox();
    const batch = [...Array.from({ length: 50 }, (_, i) => merged(100 + i, 1, ["th-41"])), ...Array.from({ length: 48 }, (_, i) => started(500 + i, 2))];
    await emit(effortBoard(cards, efforts().tree, hour([...batch, ...known], partial)));
    const more = moves(page).getByRole("button", { name: "Show 98 new in Last hour" });
    await expect(more).toBeVisible();
    await expect(moveHead(page)).toHaveText(/^▸Last hour · 50 PRs merged · 50 tickets started\s· partial\s· as of \d\d:\d\d$/);
    await expect(link).toBeFocused();
    expect(await link.boundingBox()).toEqual(box);
    const whole = await moves(page).evaluate((el) => {
      const say = el.querySelector<HTMLElement>(".mv-say")!;
      const box = say.getBoundingClientRect();
      const head = el.querySelector(".mv-head")!.getBoundingClientRect();
      const next = el.querySelector(".mv-new")!.getBoundingClientRect();
      const inside = [...say.querySelectorAll("b, .mv-p")].every((c) => {
        const r = c.getBoundingClientRect();
        return r.width > 0 && r.left >= box.left - 0.5 && r.right <= box.right + 0.5;
      });
      return inside && say.scrollWidth <= say.clientWidth + 1 && box.right <= head.right && head.right <= next.left;
    });
    expect(whole).toBe(true);
  });
}

for (const theme of ["dark", "light"] as const) {
  test(`the last hour stays one readable line from wide to narrow in ${theme}, and Unknown leaves decisions and initiatives usable`, async ({ page }, info) => {
    const cards = [snoozed(0), ask(38)];
    const { emit } = await openEfforts(page, cards, { width: 1280, height: 800, theme, state: effortBoard(cards, efforts().tree, busyHour()) });
    for (const width of [1200, 600, 400]) {
      await slot(page, "initiatives", width);
      await expect.poll(async () => (await moves(page).boundingBox())?.height ?? 0).toBeLessThan(40);
      await fits(page, "initiatives");
      expect(await contrast(moveHead(page).locator(".mv-n")), `${theme} ${width}`).toBeGreaterThanOrEqual(4.5);
      expect(await shown(moveHead(page).locator(".mv-at"))).toBe(width > 520);
      await ini(page).screenshot({ path: info.outputPath(`glance-last-hour-${width}.png`) });
    }
    await slot(page, "initiatives", 1200);
    await moveHead(page).click();
    for (const el of [moveRows(page).first().locator(".mv-t"), moveRows(page).first().locator(".mv-a"), moveRows(page).last().locator(".mv-k")]) {
      expect(await contrast(el), `${theme} open`).toBeGreaterThanOrEqual(4.5);
    }
    await ini(page).screenshot({ path: info.outputPath("glance-last-hour-open.png") });

    await emit(effortBoard(cards, efforts().tree, hour([], { status: "unavailable", error: "store read failed" })));
    await expect(moveHead(page)).toContainText("Last hour · Unknown");
    await expect(moves(page)).toContainText("Inspan could not read what moved in the last hour: store read failed.");
    expect(await contrast(moveHead(page).locator(".mv-n")), `${theme} unknown`).toBeGreaterThanOrEqual(4.5);
    await expect(effort(page, "run-1").locator(".ini-g-done")).toContainText("3/8 done");
    await expect(tiles(page).first().getByRole("button", { name: /^merge, reply to/ })).toBeVisible();
    await page.screenshot({ scale: "css", path: info.outputPath("glance-last-hour-unknown.png") });
  });
}

test.describe("initiative details from a Glance row", () => {
  const drawer = (page: Page) => page.getByRole("dialog");
  const lane5 = (id: string, wake: number, text: string, over: Record<string, unknown> = {}) =>
    ask(193, { id, token: `tok-${id}`, snoozedUntil: new Date(Date.now() + wake * 60000).toISOString(), text: `${text}\n\n- "yes": goes ahead\n- "no": leaves it`, options: ["yes", "no"], ...over });

  test("Enter opens a row's details in place with each snooze apart and Needs you in view, and Escape leaves the board as it was", async ({ page }) => {
    const due = ask(8, { label: "widgets#20", ticket: "th-20" });
    const s5a = lane5("s5a", 60, "Turn on the export flag?", { readyWhen: "after the release" });
    const s5b = lane5("s5b", 120, "Ship the docs change?");
    const { emit } = await openEfforts(page, [due, s5a, s5b], { height: 760 });

    const tile = tiles(page).first();
    await tile.getByRole("button", { name: "Reply in your own words to c8 widgets#20" }).focus();
    await page.keyboard.press("Enter");
    await tile.getByRole("textbox", { name: "Reply to c8 widgets#20" }).fill("hold until Friday");
    const more = line(page).getByRole("button", { name: "2 snoozed" });
    await more.click();
    await expect(more).toHaveAttribute("aria-expanded", "true");
    await away(page);

    const row = effort(page, "track:lane-5");
    const body = ini(page).locator(".pane-body");
    await row.scrollIntoViewIfNeeded();
    const top = await body.evaluate((el) => el.scrollTop);
    expect(top).toBeGreaterThan(0);
    await row.locator(".ini-go").focus();
    await page.keyboard.press("Enter");

    const d = drawer(page);
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Lane 05");
    await expect(row).toHaveAttribute("data-inspected", "true");
    await expect(d.getByRole("button", { name: "Go to Needs you, 1 card" })).toBeVisible();
    const asks = d.getByRole("region", { name: /^Needs you/ });
    await expect(asks.getByRole("heading", { level: 3 })).toHaveText("Needs you2 snoozed");
    const items = asks.locator("[data-ask-item]");
    await expect(items).toHaveCount(2);
    await expect(items.nth(0)).toContainText("Turn on the export flag?");
    await expect(items.nth(0)).toContainText(/Snoozed, wakes in 1h 0m, at (?:\d{4}-\d{2}-\d{2} )?\d{2}:\d{2} · ready when after the release/);
    await expect(items.nth(1)).toContainText("Ship the docs change?");
    await expect(items.nth(1)).toContainText(/Snoozed, wakes in 2h 0m/);
    const tix = d.getByRole("region", { name: /Open tickets/ });
    await expect(tix.locator("li")).toHaveCount(1);
    await expect(tix.locator("li").first()).toContainText("widgets#205");

    await emit(effortBoard([due, ask(9, { label: "widgets#41", ticket: "th-41" }), s5a, s5b]));
    await expect(d.getByRole("button", { name: "Go to Needs you, 2 cards" })).toBeVisible();
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Lane 05");
    await expect(d.getByRole("heading", { level: 2 })).toBeFocused();

    await page.keyboard.press("Escape");
    await expect(drawer(page)).toHaveCount(0);
    await expect(row.locator(".ini-go")).toBeFocused();
    await expect(row).not.toHaveAttribute("data-inspected");
    expect(await body.evaluate((el) => el.scrollTop)).toBe(top);
    await expect(more).toHaveAttribute("aria-expanded", "true");
    await expect(pane(page, "needs").locator('article.nc[data-card="c8"]').getByRole("textbox", { name: "Reply to c8 widgets#20" })).toHaveValue("hold until Friday");

    await page.keyboard.press("Enter");
    await drawer(page).locator('[data-ask-item="s5b"]').getByRole("button", { name: "Go to card s5b widgets#205 in Needs you" }).click();
    await expect(drawer(page)).toHaveCount(0);
    const snz = pane(page, "needs").locator(".nc-snz").filter({ has: page.getByText("Ship the docs change?") });
    await expect(snz).toBeFocused();
  });

  test.describe("on a touch screen", () => {
    test.use({ hasTouch: true });

    test("a tap opens a row's details, its stop and the filter stay, and Close returns to the row", async ({ page }) => {
      await openEfforts(page, [snoozed(0)]);
      const box = await searchBox(page);
      await box.fill("Search reindex");
      await expect(ini(page).locator("tbody tr[data-init]")).toHaveCount(1);
      await away(page);
      const row = effort(page, "run-2");
      await row.locator(".ini-go").tap();
      const d = drawer(page);
      await expect(d.getByRole("heading", { level: 2 })).toHaveText("Search reindex");
      await expect(d.locator('[data-needs="quiet"]')).toHaveText("Nothing due");
      const inv = d.getByRole("region", { name: /Needs investigation/ });
      await expect(inv).toContainText("Worker failed 1h");
      await expect(inv).toContainText("widgets#50 PR 1/2");
      await d.getByRole("button", { name: "Close details" }).tap();
      await expect(drawer(page)).toHaveCount(0);
      await expect(row.locator(".ini-go")).toBeFocused();
      await expect(box).toHaveValue("Search reindex");
      await expect(ini(page).locator("tbody tr[data-init]")).toHaveCount(1);
    });
  });

  test("Go to card on an ask the filter hides says so and keeps the details and the filter", async ({ page }) => {
    await openEfforts(page, [ask(0, { label: "widgets#12", ticket: "th-12" })]);
    const box = await searchBox(page);
    await box.fill("Sync engine v2");
    await expect(ini(page).locator("tbody tr[data-init]")).toHaveCount(1);
    await away(page);
    await effort(page, "run-1").locator(".ini-go").click();
    const d = drawer(page);
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Sync engine v2");
    const go = d.getByRole("region", { name: /^Needs you/ }).getByRole("button", { name: "Go to card c0 widgets#12 in Needs you" });
    await go.click();
    await expect(page.locator('p.sr[role="status"]', { hasText: "c0 is hidden by the filter. Clear the filter to reach it." })).toHaveCount(1);
    await expect(drawer(page)).toBeVisible();
    await expect(go).toBeFocused();
    await expect(box).toHaveValue("Sync engine v2");
  });

  test("two repos with the same issue number keep their own tickets, pull requests and asks", async ({ page }) => {
    const gadget = work(12, {
      thread: "th-g12",
      label: "gadgets#12",
      issue: "acme/gadgets#12",
      repo: "acme/gadgets",
      title: "Gadgets ticket 12",
      status: "running",
      workers: [running(912)],
      pr: { url: "https://github.com/acme/gadgets/pull/81", number: 81, state: "open", verdict: "open" },
    });
    const widget = work(12, { status: "running", workers: [running(12)], pr: { url: "https://github.com/acme/widgets/pull/81", number: 81, state: "open", verdict: "open" } });
    const { tree, rollups } = efforts();
    const both = rollups.map((r) => (r.id === "run-1" ? { ...r, threads: ["th-12", "th-g12"] } : r));
    const cards = [
      ask(0, { label: "widgets#12", ticket: "th-12" }),
      ask(0, { id: "g0", token: "tok-g0", label: "gadgets#12", ticket: "th-g12", repo: "acme/gadgets", text: 'Merge https://github.com/acme/gadgets/pull/81 at e5f6a7b?\nChecks are green.\n\n- "merge": lands PR #81 on main\n- "hold": leaves it open' }),
    ];
    const state = effortBoard(cards, [widget, gadget, ...tree.slice(1)]);
    await openEfforts(page, cards, { state, flow: effortFlow(both) });
    const row = effort(page, "run-1");
    await row.locator(".ini-go").click();
    const d = drawer(page);
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Sync engine v2");
    const asks = d.getByRole("region", { name: /^Needs you/ });
    await expect(asks.locator("[data-ask-item]")).toHaveCount(2);
    await expect(asks.locator('[data-ask-item="c0"] .insp-zk')).toHaveText("widgets#12");
    await expect(asks.locator('[data-ask-item="g0"] .insp-zk')).toHaveText("gadgets#12");
    const tix = d.getByRole("region", { name: /Open tickets/ });
    await expect(tix.locator(".insp-zk")).toHaveText(["widgets#12", "gadgets#12"]);
    const prs = d.getByRole("region", { name: /PR chain/ });
    await expect(prs.getByRole("link", { name: "PR widgets#81" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
    await expect(prs.getByRole("link", { name: "PR gadgets#81" })).toHaveAttribute("href", "https://github.com/acme/gadgets/pull/81");

    await tix.getByRole("button", { name: /^gadgets#12/ }).click();
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Gadgets ticket 12");
    await d.getByRole("navigation", { name: "Breadcrumb" }).getByRole("button", { name: "Sync engine v2" }).click();
    await d.locator('[data-ask-item="g0"]').getByRole("button", { name: "Go to card g0 gadgets#12 in Needs you" }).click();
    await expect(drawer(page)).toHaveCount(0);
    await expect(pane(page, "needs").locator('article.nc[data-card="g0"]')).toBeFocused();
  });

  test("a ticket that leaves stays in place and refuses, and once the whole row leaves Escape lands on its neighbour", async ({ page }) => {
    const { emit, flow } = await openEfforts(page, [snoozed(0)]);
    const rows = ini(page).locator("tbody tr[data-init]");
    const order = await rows.evaluateAll((els) => els.map((el) => (el as HTMLElement).dataset.init ?? ""));
    const next = order[order.indexOf("run-1") + 1] ?? "";
    expect(next).not.toBe("");
    const row = effort(page, "run-1");
    await row.locator(".ini-go").click();
    await page.mouse.move(2, 2);
    const d = drawer(page);
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Sync engine v2");
    const tix = d.getByRole("region", { name: /Open tickets/ });
    await expect(tix.locator(".insp-zk")).toHaveText(["widgets#12", "widgets#13"]);
    const tall = (await tix.locator("li").nth(1).boundingBox())?.height;

    const { tree, rollups } = efforts();
    const left = tree.filter((t) => (t as { thread: string }).thread !== "th-13");
    flow.now = effortFlow(rollups.map((r) => (r.id === "run-1" ? { ...r, threads: ["th-12"] } : r)));
    await emit(effortBoard([snoozed(0)], left));
    const gone = tix.locator("li[data-gone]");
    await expect(gone).toHaveCount(1);
    await expect(gone).toContainText("widgets#13 left the board.");
    expect((await gone.boundingBox())?.height).toBe(tall);
    await expect(tix.locator(".insp-zk")).toHaveText(["widgets#12", "widgets#13"]);
    const refused = gone.getByRole("button", { name: /widgets#13/ });
    await expect(refused).toHaveAttribute("aria-disabled", "true");
    await refused.focus();
    await page.keyboard.press("Enter");
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Sync engine v2");
    await expect(page.locator('p.sr[role="status"]').filter({ hasText: "widgets#13 left the board." })).toHaveCount(1);

    flow.now = effortFlow(rollups.filter((r) => r.id !== "run-1"));
    await emit(effortBoard([snoozed(0)], left.filter((t) => (t as { thread: string }).thread !== "th-12")));
    await expect(d).toHaveAttribute("data-gone", "");
    await expect(d).toContainText("This initiative has no open tickets or queued work now.");
    await expect(effort(page, "run-1")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(drawer(page)).toHaveCount(0);
    await expect(effort(page, next).locator(".ini-go")).toBeFocused();
  });

  test("a stop and a pull request that leave keep their size and the focused link", async ({ page }) => {
    const { tree } = efforts();
    const failing = { thread: "w-50", label: "widgets#50 PR 1/2", status: "failed", done: false, upAt: ago(90) };
    const pr95 = { url: "https://github.com/acme/widgets/pull/95", number: 95, state: "open", verdict: "open" };
    const with50 = (t50: unknown) => tree.map((t) => ((t as { thread: string }).thread === "th-50" ? t50 : t));
    const { emit } = await openEfforts(page, [snoozed(0)], { state: effortBoard([snoozed(0)], with50(work(50, { workers: [failing], pr: pr95 }))) });
    await effort(page, "run-2").locator(".ini-go").click();
    await page.mouse.move(2, 2);
    const d = drawer(page);
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Search reindex");
    const stop = d.getByRole("region", { name: /Needs investigation/ }).locator("li").first();
    const pr = d.getByRole("region", { name: /PR chain/ }).locator("li").first();
    const link = pr.getByRole("link", { name: "PR widgets#95" });
    await expect(link).toBeVisible();
    const heights = () => Promise.all([stop, pr].map(async (l) => Math.round((await l.boundingBox())!.height)));
    const sizes = await heights();
    await link.focus();

    await emit(effortBoard([snoozed(0)], with50(work(50, { workers: [{ ...failing, status: "running", upAt: ago(1) }], pr: null }))));
    await expect(stop).toHaveAttribute("data-gone", "");
    await expect(pr).toHaveAttribute("data-gone", "");
    expect(await heights()).toEqual(sizes);
    await expect(link).toBeFocused();
    await expect(link).not.toHaveAttribute("href");
    await page.keyboard.press("Enter");
    await expect(page.locator('p.sr[role="status"]').filter({ hasText: "PR widgets#95 left the chain." })).toHaveCount(1);
    await expect(link).toBeFocused();
  });
});

test.describe("every issue and pull request from Glance", () => {
  const tab = (page: Page, name: string) => page.getByRole("tab", { name, exact: true });
  const issues = (page: Page) => pane(page, "issues");
  const prs = (page: Page) => pane(page, "prs");
  const loose = {
    url: "https://github.com/acme/gadgets/pull/77",
    number: 77,
    state: "open",
    verdict: "open",
    title: "ci: split the gate by event",
    source: "standalone",
    thread: null,
    threadLink: null,
    threadTitle: null,
    issue: null,
    issueRef: null,
    issueTitle: null,
    at: ago(30),
  };
  const docs = work(71, { repo: null, issue: null, label: "docs", title: "Refresh the guide", thread: "th-71", status: "running", workers: [running(71)], activeSlots: 1 });
  const looseRow = (page: Page) => prs(page).locator(`[data-group="ad_hoc"] .pr-row[data-key="pr:${loose.url}"]`);
  const withLoose = () => ({ ...effortBoard([snoozed(0)], [...efforts().tree, docs]), loosePrs: [loose] });
  const listScroller = (page: Page) =>
    issues(page).evaluate((el) => (getComputedStyle(el.querySelector<HTMLElement>(".ix-list")!).overflowY === "visible" ? "pane" : "list"));
  const listTop = (page: Page) =>
    issues(page).evaluate((el) => {
      const list = el.querySelector<HTMLElement>(".ix-list")!;
      if (getComputedStyle(list).overflowY !== "visible") return list.scrollTop;
      return Math.round(el.querySelector<HTMLElement>(".pane-body")!.getBoundingClientRect().top - list.getBoundingClientRect().top);
    });
  const scrollList = (page: Page, top: number) =>
    issues(page).evaluate((el, top) => {
      const list = el.querySelector<HTMLElement>(".ix-list")!;
      if (getComputedStyle(list).overflowY !== "visible") {
        list.scrollTop = top;
        return;
      }
      const body = el.querySelector<HTMLElement>(".pane-body")!;
      body.scrollTop += top + list.getBoundingClientRect().top - body.getBoundingClientRect().top;
    }, top);

  async function pauses(page: Page): Promise<string[]> {
    const paused: string[] = [];
    await page.route(/\/api\/links\/[^/]+\/pause$/, (route) => {
      paused.push(decodeURIComponent(new URL(route.request().url()).pathname.split("/")[3] ?? ""));
      return route.fulfill({ status: 200, json: { ok: true } });
    });
    return paused;
  }

  test("standalone tickets are two actions away from their Glance row and from the Issues tab, and Escape brings Initiatives back to the tab", async ({ page }) => {
    const paused = await pauses(page);
    const { layouts } = await openEfforts(page, [snoozed(0)], { state: withLoose() });
    await expect(tab(page, "Initiatives")).toHaveAttribute("aria-selected", "true");
    await expect(issues(page)).toHaveCount(0);
    await expect(prs(page)).toHaveCount(0);

    const solo = effort(page, "ad_hoc");
    await expect(solo).toContainText("Standalone");
    await solo.locator(".ini-go").click();
    const d = page.getByRole("dialog");
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Standalone");
    await d.getByRole("region", { name: /Open tickets/ }).getByRole("button", { name: /^chore/ }).click();
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Tidy up");
    await d.getByRole("button", { name: "Pause ticket chore" }).click();
    await expect.poll(() => paused).toEqual(["th-70"]);
    await page.keyboard.press("Escape");
    await expect(d).toHaveCount(0);
    await expect(solo.locator(".ini-go")).toBeFocused();

    await tab(page, "Initiatives").focus();
    await page.keyboard.press("ArrowRight");
    await expect(tab(page, "Issues in progress")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(tab(page, "Issues in progress")).toHaveAttribute("aria-selected", "true");
    await expect(ini(page)).toHaveCount(0);
    await expect(line(page)).toBeVisible();
    const group = issues(page).locator('[data-group="ad_hoc"]');
    await group.getByRole("button", { name: /^Standalone, 2 tickets/ }).click();
    const row = group.locator('.ix-row[data-thread="th-71"]');
    await expect(row).toContainText("docs");
    await row.getByRole("button", { name: "Unfold docs", exact: true }).click();
    await row.getByRole("button", { name: "Pause ticket docs", exact: true }).click();
    await expect.poll(() => paused).toEqual(["th-70", "th-71"]);
    const open = row.getByRole("button", { name: "Inspect docs: Refresh the guide" });
    await open.focus();
    await page.keyboard.press("Enter");
    await expect(d.getByRole("heading", { level: 2 })).toHaveText("Refresh the guide");
    await page.keyboard.press("Escape");
    await expect(d).toHaveCount(0);
    await expect(open).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(tab(page, "Initiatives")).toHaveAttribute("aria-selected", "true");
    await expect(tab(page, "Issues in progress")).toBeFocused();
    await expect(issues(page)).toHaveCount(0);
    await expect(solo).toBeVisible();
    expect(layouts.buckets.get("desktop")?.layout ?? null).toBeNull();
  });

  test("a lone loose pull request is two actions away and keeps its own repo", async ({ page }) => {
    await openEfforts(page, [snoozed(0)], { state: { ...effortBoard([snoozed(0)], efforts().tree), loosePrs: [loose] } });
    await tab(page, "PRs in progress").click();
    const head = prs(page).locator('[data-group="ad_hoc"] .pr-hd');
    await expect(head).toHaveAttribute("aria-expanded", "false");
    await expect(head).toHaveAccessibleName(/collapsed: PR acme\/gadgets#77/);
    await head.click();
    const link = looseRow(page).getByRole("link", { name: "Open PR acme/gadgets#77", exact: true });
    await expect(link).toBeVisible();
    await expect(link).toHaveAttribute("href", loose.url);
    await page.keyboard.press("Escape");
    await expect(tab(page, "Initiatives")).toHaveAttribute("aria-selected", "true");
    await expect(tab(page, "PRs in progress")).toBeFocused();
    await expect(prs(page)).toHaveCount(0);
  });

  test.describe("on a touch screen", () => {
    test.use({ hasTouch: true });

    test("a tap on a tab opens the pull requests and a tap on Initiatives brings it back", async ({ page }) => {
      await openEfforts(page, [snoozed(0)], { state: withLoose() });
      await tab(page, "PRs in progress").tap();
      await expect(looseRow(page)).toBeVisible();
      await expect(looseRow(page)).toContainText("ci: split the gate by event");
      await tab(page, "Initiatives").tap();
      await expect(effort(page, "ad_hoc")).toBeVisible();
      await expect(prs(page)).toHaveCount(0);
    });
  });

  test("Back and reload keep the latest Glance return preset after storage recovers", async ({ page }) => {
    const { layouts } = await open(page, [ask(0)], { layouts: new FakeLayouts("split-triage") });
    const toggle = page.getByRole("button", { name: "Glance", exact: true });
    await toggle.click();
    await expect(toggle).toHaveAttribute("title", "Return to Split Triage");
    await pickPreset(page, "Classic 3-Column");
    await page.evaluate(() => {
      Storage.prototype.setItem = () => { throw new DOMException("full", "QuotaExceededError"); };
    });
    await toggle.click();
    await expect(toggle).toHaveAttribute("title", "Return to Classic 3-Column");
    await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("glance");
    await page.reload();
    await expect(toggle).toHaveAttribute("title", "Return to Classic 3-Column");
    await tab(page, "Issues in progress").click();
    const link = issues(page).locator('[data-ask="c0"]');
    await link.click();
    await expect(tiles(page).first()).toBeFocused();
    await pickPreset(page, "Split Triage");
    await toggle.click();
    await expect(toggle).toHaveAttribute("title", "Return to Split Triage");
    await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("glance");
    await page.goBack();
    await expect(link).toBeFocused();
    await page.reload();
    await expect(toggle).toHaveAttribute("title", "Return to Split Triage");
    await page.addInitScript(() => {
      Object.defineProperty(window, "localStorage", { get() { throw new DOMException("blocked", "SecurityError"); } });
    });
    await page.reload();
    await expect(toggle).toBeEnabled();
    await expect(toggle).toHaveAttribute("title", "Return to Split Triage");
    await toggle.click();
    await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("split-triage");
  });

  test("Forward cannot revive a Glance return preset after the clock moves back", async ({ page }) => {
    const { layouts } = await open(page, [ask(0)]);
    const toggle = page.getByRole("button", { name: "Glance", exact: true });
    await tab(page, "Issues in progress").click();
    const link = issues(page).locator('[data-ask="c0"]');
    await link.click();
    await expect(tiles(page).first()).toBeFocused();
    await pickPreset(page, "Classic 3-Column");
    await page.evaluate(() => {
      const denied = () => { throw new DOMException("blocked", "SecurityError"); };
      Storage.prototype.getItem = denied;
      Storage.prototype.setItem = denied;
    });
    await toggle.click();
    await expect(toggle).toHaveAttribute("title", "Return to Classic 3-Column");
    await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("glance");
    await page.reload();
    await expect(toggle).toHaveAttribute("title", "Return to Classic 3-Column");
    await page.goBack();
    await page.clock.setFixedTime(Date.now() - 3600000);
    await pickPreset(page, "Stacked Dispatch");
    await toggle.click();
    await expect(toggle).toHaveAttribute("title", "Return to Stacked Dispatch");
    await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("glance");
    await page.goForward();
    await page.reload();
    await expect(toggle).toBeEnabled();
    await expect(toggle).toHaveAttribute("title", "Return to Stacked Dispatch");
    await toggle.click();
    await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("stacked-dispatch");
  });

  test("switching to Stacked Dispatch shows both lists with their filters, and Glance puts them back behind Initiatives", async ({ page }) => {
    const { layouts } = await openEfforts(page, [snoozed(0)], { state: withLoose(), height: 600 });
    await tab(page, "PRs in progress").click();
    const all = (p: Page) => prs(p).getByRole("button", { name: /^All, / });
    await all(page).click();
    await expect(all(page)).toHaveAttribute("aria-pressed", "true");
    await tab(page, "Issues in progress").click();
    expect(await listScroller(page)).toBe("list");
    await scrollList(page, 120);
    await expect.poll(() => listTop(page)).toBe(120);
    await tab(page, "Initiatives").click();
    await expect(issues(page)).toHaveCount(0);
    await tab(page, "Issues in progress").click();
    await expect.poll(() => listTop(page)).toBe(120);

    await pickPreset(page, "Stacked Dispatch");
    await expect(page.locator(".bench-dock").getByRole("tab")).toHaveCount(0);
    expect(await listScroller(page)).toBe("pane");
    await expect.poll(() => listTop(page)).toBe(120);
    await scrollList(page, 200);
    await expect.poll(() => listTop(page)).toBe(200);
    await pickPreset(page, "Glance");
    await tab(page, "Issues in progress").click();
    await expect.poll(() => listTop(page)).toBe(200);
    await scrollList(page, 0);
    await expect.poll(() => listTop(page)).toBe(0);
    await tab(page, "Initiatives").click();

    const box = await searchBox(page);
    await box.fill("acme");
    await away(page);
    await pickPreset(page, "Stacked Dispatch");
    await expect(page.locator(".bench-dock").getByRole("tab")).toHaveCount(0);
    await expect.poll(() => issues(page).locator(".pane-body").evaluate((el) => el.scrollTop)).toBe(0);
    await expect(ini(page)).toBeVisible();
    await expect(issues(page).locator('[data-group="run-1"]')).toBeVisible();
    await expect(all(page)).toHaveAttribute("aria-pressed", "true");
    await expect(looseRow(page)).toContainText("ci: split the gate by event");
    await expect(box).toHaveValue("acme");
    await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("stacked-dispatch");

    await pickPreset(page, "Glance");
    await expect(tab(page, "Initiatives")).toHaveAttribute("aria-selected", "true");
    await expect(issues(page)).toHaveCount(0);
    await expect(prs(page)).toHaveCount(0);
    await expect(box).toHaveValue("acme");
    await tab(page, "PRs in progress").click();
    await expect(all(page)).toHaveAttribute("aria-pressed", "true");
    await expect(looseRow(page)).toContainText("ci: split the gate by event");
    await expect.poll(() => layouts.buckets.get("desktop")?.active).toBe("glance");
    expect(layouts.buckets.get("desktop")?.layout ?? null).toBeNull();
  });
});

const mile = (page: Page, id: string) => effort(page, id).locator("td.ini-g-mile");
const milestoneHour = () => hour([started(12, 4), started(43, 6, "gadgets"), started(13, 9), merged(81, 15, ["th-41"]), started(20, 25), merged(90, 30, ["th-60"])]);
const milestoneCards = () => [snoozed(0), ask(29, { kind: "blocker", label: "widgets#41", ticket: "th-41", text: "Export fails on main.", options: ["retry"] })];

async function inCell(l: ReturnType<typeof pane>, cell: ReturnType<typeof pane>) {
  const [a, b] = await Promise.all([l.boundingBox(), cell.boundingBox()]);
  return !!a && !!b && a.width > 0 && a.x >= b.x - 0.5 && a.x + a.width <= b.x + b.width + 0.5;
}

test("each initiative row names its milestone beside its ask, stall or wait, links it to its evidence, and keeps done over total", async ({ page }) => {
  const cards = milestoneCards();
  const { emit } = await openEfforts(page, cards, { width: 1280, height: 800, state: effortBoard(cards, efforts().tree, milestoneHour()) });
  await slot(page, "initiatives", 1200);
  await expect(moveHead(page)).toContainText("Last hour · 2 PRs merged · 4 tickets started");

  await expect(mile(page, "run-1")).toHaveText(/^Startedwidgets#12\+1, 1 more change on this initiative in the last hour,\d\d:\d\d$/);
  await expect(effort(page, "run-1").locator(".ini-g-done")).toContainText("3/8 done");
  await expect(effort(page, "run-1").locator(".ini-g-state")).toContainText("2 ready · execution slots full");

  const exports = effort(page, "epic:acme/widgets#40");
  const pr = mile(page, "epic:acme/widgets#40").getByRole("link", { name: "PR acme/widgets#81 on GitHub" });
  await expect(pr).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
  await expect(mile(page, "epic:acme/widgets#40")).toHaveText(/^Mergedwidgets#81\d\d:\d\d$/);
  const blocker = exports.getByRole("button", { name: "View the blocker for widgets#41 in Needs you" });
  await expect(blocker).toBeVisible();
  expect(await inCell(blocker, exports.locator(".ini-g-state"))).toBe(true);
  expect(await inCell(pr, mile(page, "epic:acme/widgets#40"))).toBe(true);
  await expect(exports.locator(".ini-g-done")).toContainText("2/5+ done");

  await expect(effort(page, "milestone:1.4").locator(".ini-g-sig")).toHaveText("Silent 5h");
  await expect(mile(page, "milestone:1.4")).toHaveText(/^Mergedwidgets#90\d\d:\d\d$/);
  await expect(effort(page, "track:billing").locator(".ini-g-phase")).toHaveText(", current activity Waiting for CI");
  await expect(mile(page, "track:billing")).toHaveText(/^Startedwidgets#20\d\d:\d\d$/);
  await expect(mile(page, "track:billing").getByRole("link", { name: "Issue widgets#20" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/20");
  await expect(ini(page).locator("tfoot td.ini-g-mile")).toHaveText("");
  await expect(ini(page).locator("table.ini-glance")).not.toContainText("gadgets#43");

  const rest = () =>
    ini(page)
      .locator("tr[data-init]")
      .evaluateAll((rows) => rows.map((r) => [...r.querySelectorAll("td:not(.ini-g-mile)")].map((td) => td.textContent)));
  const busy = await rest();
  await away(page);
  await emit(effortBoard(cards, efforts().tree, hour()));
  await expect(mile(page, "run-1")).toHaveText("");
  expect(await rest()).toEqual(busy);
});

async function keepsRoom(page: Page, label: string) {
  const [state, content] = await effort(page, "run-1").evaluate((tr) => [tr.querySelector(".ini-g-state")!.getBoundingClientRect().width, tr.getBoundingClientRect().width - parseFloat(getComputedStyle(tr).paddingLeft)]);
  expect(state, `${label} constraint as wide as with no milestone`).toBeCloseTo(((content! - 136 - 132 - 120 - 32 - 5 * 8) * 1.25) / 2.25, 0);
}

const whole = (l: ReturnType<typeof pane>) =>
  l.evaluate((el) => {
    const r = el.getBoundingClientRect();
    const within = (box: Element | null) => {
      const b = box?.getBoundingClientRect();
      return !b || (r.left >= b.left - 0.5 && r.right <= b.right + 0.5 && r.top >= b.top - 0.5 && r.bottom <= b.bottom + 0.5);
    };
    return r.width > 0 && el.scrollWidth <= el.clientWidth + 1 && within(el.closest(".ini-att")) && within(el.closest("td"));
  });

function milestoneForm(cell: ReturnType<typeof pane>) {
  return cell.evaluate((td) => {
    const box = td.getBoundingClientRect();
    const link = td.querySelector(".ini-g-ev")!.getBoundingClientRect();
    const num = td.querySelector(".ini-g-num")!.getBoundingClientRect();
    const repo = td.querySelector<HTMLElement>(".ini-g-repo")!;
    return {
      mark: getComputedStyle(td.querySelector(".mark-ico")!).display !== "none",
      word: td.querySelector(".mark-w")!.getBoundingClientRect().width > 1,
      num: num.width > 0 && num.left >= box.left - 0.5 && num.right <= Math.min(box.right, link.right) + 0.5,
      repo: repo.scrollWidth <= repo.clientWidth + 1,
    };
  });
}

for (const theme of ["dark", "light"] as const) {
  test(`milestones keep rows one line and read clearly in ${theme}, shorten in a narrow pane and give way at 880 px`, async ({ page }, info) => {
    const cards = [...milestoneCards(), ask(38)];
    const busy = hour([merged(88, 10, ["th-50"]), ...(milestoneHour().events as Moved[])]);
    await openEfforts(page, cards, { width: 1600, height: 800, theme, state: effortBoard(cards, efforts().tree, busy) });
    const rows = ini(page).locator("tr[data-init]");
    const exports = mile(page, "epic:acme/widgets#40");
    for (const width of [1440, 1200, 1000, 900, 800]) {
      await slot(page, "initiatives", width);
      await expect.poll(() => rows.evaluateAll((els) => els.every((el) => Math.round(el.getBoundingClientRect().height) === 32))).toBe(true);
      await fits(page, "initiatives");
      expect(await shown(mile(page, "run-1")), `${theme} ${width}`).toBe(width > 880);
      if (width > 880) {
        const link = exports.getByRole("link", { name: "PR acme/widgets#81 on GitHub" });
        expect(await inCell(link, exports), `${theme} ${width} link`).toBe(true);
        const full = width >= 1440;
        expect(await milestoneForm(exports), `${theme} ${width} form`).toEqual({ mark: !full, word: full, num: true, repo: true });
        await expect(exports.locator(".ini-g-mk")).toHaveText("Merged");
        for (const el of [exports.locator(".ini-g-mk"), mile(page, "run-1").locator(".ini-g-mk"), link, mile(page, "run-1").locator(".ini-g-mt")]) {
          expect(await contrast(el), `${theme} ${width}`).toBeGreaterThanOrEqual(4.5);
        }
        await expect(mile(page, "run-2")).toHaveText(/^Mergedwidgets#88\d\d:\d\d$/);
        await reasonBesideAsk(page, `${theme} ${width}`);
        await keepsRoom(page, `${theme} ${width}`);
        await ini(page).screenshot({ path: info.outputPath(`glance-milestones-${width}.png`) });
      }
    }
  });
}

test("a milestone takes its room from the name, so the constraint keeps an ask, a launch wait, a stall and a wait whole where it did without one", async ({ page }) => {
  const checks = work(82, { readyWait: { pr: "acme/widgets#82", head: "abc1234", since: ago(5) }, lastProgressAt: ago(15), upAt: ago(15) });
  const tree = [...efforts().tree, checks];
  const rollups = [...efforts().rollups, { id: "track:checks", name: "Checks", kind: "track", done: 0, total: null, threads: ["th-82"] }];
  const cards = [...milestoneCards(), ask(1), ask(38)];
  const jira = { ...started(82, 20), tickets: [{ thread: "th-82", missing: false, label: "PLATFORM-1234567 (2)", issue: null, part: null, initiative: null, done: false }] };
  const gitlab = { ...started(13, 2), id: "start:th-13:again", tickets: [{ thread: "th-13", missing: false, label: "https://gitlab.example.test:8443/team/widgets/-/issues/13 (2)", issue: "acme/widgets#13", part: null, initiative: null, done: false }] };
  const busy = hour([gitlab, merged(1234567, 5, ["th-60"]), merged(88, 10, ["th-50"]), jira, ...(milestoneHour().events as Moved[])]);
  await openEfforts(page, cards, { width: 1600, height: 800, state: effortBoard(cards, tree, busy), flow: effortFlow(rollups) });
  const sync = effort(page, "run-1");
  await expect(sync.locator(".ini-g-launch")).toHaveText("2 ready · execution slots full");
  await expect(sync.locator(".ini-ask")).toHaveText("widgets#13 decision");
  for (let width = 890; width <= 1340; width += 10) {
    await slot(page, "initiatives", width);
    await keepsRoom(page, `${width}`);
    expect((await milestoneForm(mile(page, "track:checks"))).num, `${width} a seven-digit number and its suffix shown`).toBe(true);
  }
  for (const width of [1300, 1240, 1200, 1160]) {
    await slot(page, "initiatives", width);
    await fits(page, "initiatives");
    expect(await whole(sync.locator(".ini-ask")), `${width} ask whole`).toBe(true);
    expect(await whole(sync.locator(".ini-g-launch")), `${width} launch wait whole`).toBe(true);
    expect((await milestoneForm(mile(page, "run-1"))).num, `${width} milestone shown`).toBe(true);
  }
  await expect(mile(page, "milestone:1.4").locator(".ini-g-num")).toHaveText("#1234567");
  await expect(mile(page, "track:checks").locator(".ini-g-num")).toHaveText("-1234567 (2)");
  await expect(mile(page, "run-1").locator(".ini-g-num")).toHaveText("/13 (2)");
  for (const width of [1100, 1000, 900, 883]) {
    await slot(page, "initiatives", width);
    await fits(page, "initiatives");
    if (width === 883) {
      expect(await ini(page).evaluate((el) => el.clientWidth), "the narrowest width that shows milestones").toBe(881);
      expect((await milestoneForm(mile(page, "milestone:1.4"))).repo, "the repository gives way before the number").toBe(false);
    }
    for (const id of ["run-1", "run-2", "epic:acme/widgets#40", "milestone:1.4", "track:billing", "track:checks"]) {
      expect((await milestoneForm(mile(page, id))).num, `${width} ${id} milestone shown`).toBe(true);
    }
    expect(await whole(sync.locator(".ini-ask")), `${width} ask whole`).toBe(true);
    expect(await whole(effort(page, "epic:acme/widgets#40").locator(".ini-ask")), `${width} blocker whole`).toBe(true);
    expect(await whole(effort(page, "run-2").locator(".ini-g-sig .mark-w")), `${width} failed worker whole`).toBe(true);
    expect(await whole(effort(page, "milestone:1.4").locator(".ini-g-sig .mark-w")), `${width} silence whole`).toBe(true);
    expect(await whole(effort(page, "track:checks").locator(".ini-g-wait")), `${width} wait whole`).toBe(true);
  }
});

test("a milestone holds its place and focus through a live refresh, then shows the newer one", async ({ page }) => {
  const cards = milestoneCards();
  const { emit } = await openEfforts(page, cards, { width: 1280, height: 800, state: effortBoard(cards, efforts().tree, milestoneHour()) });
  await slot(page, "initiatives", 1200);
  const cell = mile(page, "epic:acme/widgets#40");
  const link = cell.getByRole("link", { name: "PR acme/widgets#81 on GitHub" });
  await link.focus();
  const box = await link.boundingBox();
  await emit(effortBoard(cards, efforts().tree, hour([merged(95, 1, ["th-41"]), ...milestoneHour().events as Moved[]])));
  await expect(moveHead(page)).toContainText("Last hour · 3 PRs merged · 4 tickets started");
  await expect(link).toBeFocused();
  expect(await link.boundingBox()).toEqual(box);
  await expect(cell).toHaveText(/^Mergedwidgets#81\+1, 1 more change on this initiative in the last hour,\d\d:\d\d$/);
  await away(page);
  await expect(cell).toHaveText(/^Mergedwidgets#95\+1, 1 more change on this initiative in the last hour,\d\d:\d\d$/);
  await expect(cell.getByRole("link", { name: "PR acme/widgets#95 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/95");
});

test("a milestone follows the filter and leaves its row on time with no new push", async ({ page }) => {
  await page.clock.install();
  const cards = [snoozed(0)];
  await openEfforts(page, cards, { width: 1280, height: 800, state: effortBoard(cards, efforts().tree, hour([started(12, 30), started(13, 50)], { staleAfter: minsAgo(-90) })) });
  await slot(page, "initiatives", 1200);
  await away(page);
  await expect(mile(page, "run-1")).toHaveText(/^Startedwidgets#12\+1, 1 more change on this initiative in the last hour,\d\d:\d\d$/);
  const box = await searchBox(page);
  await box.fill("widgets#13");
  await expect(mile(page, "run-1")).toHaveText(/^Startedwidgets#13\d\d:\d\d$/);
  await box.fill("");
  await away(page);
  await page.clock.fastForward("10:05");
  await expect(mile(page, "run-1")).toHaveText(/^Startedwidgets#12\d\d:\d\d$/);
  await page.clock.fastForward("20:00");
  await expect(mile(page, "run-1")).toHaveText("");
  await expect(effort(page, "run-1").locator(".ini-g-done")).toContainText("3/8 done");
});

for (const [width, height] of [[1024, 768], [1280, 800]] as const) {
  test(`Glance shows the full arriving request and target above Board details at ${width} by ${height}`, async ({ page }) => {
    const { state, request, card } = pilotDecision();
    const { emit } = await open(page, [], { overview: true, width, height, state: { ...state, cards: [], counts: { ...state.counts, cards: 0 } } });
    await expect(line(page)).toContainText("Nothing needs you now");
    await emit(state);
    const preview = dashboard(page).locator(".pg-question");
    await expect.poll(() => visibleWords(preview.locator("strong"))).toBe(request.toLowerCase());
    expect(await visibleWords(preview.locator(".pg-meta b"))).toBe("pr acme/widgets#81");
    await expect(preview).toBeInViewport({ ratio: 1 });
    const target = tiles(page).locator(".nc-target");
    if (width === 1024) await boardDetails(page);
    await expect.poll(() => visibleWords(target.locator(".nc-request"))).toBe(request.toLowerCase());
    const link = target.getByRole("link");
    await expect(link).toHaveAttribute("href", card.prUrl);
    expect(await visibleWords(link)).toBe("pr acme/widgets#81");
    await expect(target).toBeInViewport({ ratio: 1 });
  });
}

test("turning on desktop Glance keeps both decisions reachable during a quiet hour", async ({ page }, info) => {
  const cards = [ask(0, { options: [], text: "Which release should we publish?" }), ask(1, { options: [], text: "Which build should we submit for review?" })];
  await openEfforts(page, cards, { width: 1366, height: 735, theme: "dark", layouts: new FakeLayouts("stacked-dispatch") });
  const toggle = page.getByRole("button", { name: "Glance", exact: true });
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  await expect(line(page)).toContainText("2 due");
  await expect(dashboard(page).locator(".pg-question")).toHaveCount(2);
  await expect(dashboard(page).locator(".pg-question").last()).toBeInViewport({ ratio: 1 });
  await expect(dashboard(page).locator(".pg-hour")).toContainText("No recorded changes");
  await page.screenshot({ path: info.outputPath("two-due.png") });
  await boardDetails(page);
  await expect(tiles(page).getByRole("button", { name: /Reply with decision/ })).toBeInViewport();
  await expect(moveHead(page)).toContainText("No recorded changes");
  await expect(moves(page).locator(".pg-bars i")).toHaveCount(0);
  const all = line(page).getByRole("button", { name: "Show all 2" });
  await expect(all).toBeInViewport({ ratio: 1 });
  await all.click();
  await expect(tiles(page)).toHaveCount(2);
  await expect(tiles(page).locator("button", { hasText: "Reply with decision" })).toHaveCount(2);
  await expect(dashboard(page).locator(".pg-question")).toHaveCount(2);
  const fewer = line(page).getByRole("button", { name: "Show fewer" });
  await expect(fewer).toBeEnabled();
  await fewer.click();
  await expect(tiles(page)).toHaveCount(1);
  await pane(page, "needs").getByRole("button", { name: "Back to overview" }).click();
  await expect(dashboard(page).locator(".pg-summary")).toBeInViewport({ ratio: 1 });
});

test("desktop Glance shows live progress beside the decision and drills into the last hour", async ({ page }, info) => {
  const cards = [ask(0), ask(1)];
  const { emit } = await openEfforts(page, cards, { overview: true, width: 1280, height: 720, theme: "dark", state: effortBoard(cards, efforts().tree, busyHour()) });
  const toggle = page.getByRole("button", { name: "Glance", exact: true });
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  await expect(line(page)).toContainText("2 due");
  await expect(tiles(page)).toHaveCount(1);
  const progress = page.getByRole("region", { name: "Initiative progress" });
  const chart = moves(page).getByRole("button", { name: /Inspect two-minute intervals/ });
  await expect(progress.locator(".pg-summary")).toBeInViewport({ ratio: 1 });
  await expect(progress.getByRole("button", { name: /Current work 21/ })).toBeVisible();
  await expect(progress.locator(".pg-summary")).toContainText("1 blocked");
  await expect(progress.getByRole("button", { name: /Search reindex/ })).toContainText("Blocked");
  await expect(progress.locator(".pg-question").last()).toBeInViewport({ ratio: 1 });
  await page.screenshot({ path: info.outputPath("desktop.png") });
  await progress.getByRole("button", { name: /^Sync engine v2/ }).click();
  await page.getByRole("button", { name: "Open full inspector" }).click();
  await expect(page.getByRole("dialog").getByRole("heading", { level: 2 })).toContainText("Sync engine v2");
  await page.keyboard.press("Escape");
  await progress.locator(".pg-hour").click();
  await expect(chart).toBeInViewport({ ratio: 1 });
  await expect(line(page).getByRole("button", { name: "Show all 2" })).toBeInViewport();
  await chart.press("End");
  await chart.press("Enter");
  await expect(moves(page)).toContainText("No listed changes in this interval");
  await chart.press("Escape");
  await expect(moves(page).locator(".mv-body")).toHaveCount(0);
  await expect(moveHead(page)).toHaveAttribute("aria-expanded", "false");
  const stop = ini(page).locator(".ini-inv-go").first();
  await stop.hover();
  await chart.blur();
  const before = await stop.boundingBox();
  const recovered = efforts().tree.map((t) => (t as { thread: string }).thread === "th-50" ? work(50) : t);
  await emit(effortBoard([], recovered, busyHour()));
  await expect(line(page)).toContainText("Nothing needs you now");
  expect(await stop.boundingBox()).toEqual(before);
  await away(page);
  await pane(page, "needs").getByRole("button", { name: "Back to overview" }).click();
  await away(page);
  await expect(progress.locator(".pg-summary")).toBeInViewport({ ratio: 1 });
  await expect(progress.locator(".pg-clear")).toContainText("No blocks");
  await page.screenshot({ path: info.outputPath("quiet.png") });
  await progress.getByRole("button", { name: "Initiative details" }).click();
  await expect(ini(page).locator("tbody tr[data-init]").first()).toBeFocused();
  await toggle.click();
  await expect(progress).toHaveCount(0);
  await expect(chart).toHaveCount(0);
});

test("desktop Glance matches the edge bars to their evidence and holds new arrivals", async ({ page }) => {
  const events = [started(12, 59), merged(81, 1)];
  const { emit } = await open(page, [], { state: board([], 8, hour(events)) });
  const chart = moves(page).getByRole("button", { name: /Inspect two-minute intervals/ });
  await chart.locator(".pg-bars > span").first().click();
  await expect(moveRows(page)).toHaveCount(1);
  await expect(moveRows(page).getByRole("link")).toHaveAttribute("href", "https://github.com/acme/widgets/issues/12");
  await chart.press("End");
  await chart.press("Enter");
  await expect(moveRows(page).getByRole("link")).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
  await page.keyboard.press("Tab");
  await expect(moveRows(page).getByRole("link")).toBeFocused();
  await emit(board([], 8, hour([started(14, 1), ...events])));
  const more = moves(page).getByRole("button", { name: "Show 1 new in Last hour" });
  await expect(more).toBeVisible();
  await expect(chart.locator(".pg-bars > span").last().locator("i")).toHaveCount(1);
  await more.click();
  await expect(moveRows(page)).toHaveCount(3);
  await expect(moveRows(page).getByRole("link", { name: /widgets#14/ })).toBeFocused();
});

test("desktop Glance keeps the selected evidence focused when the hour rolls past it", async ({ page }) => {
  await page.clock.install();
  await open(page, [], { state: board([], 8, hour([started(12, 59), merged(81, 1)])) });
  const chart = moves(page).getByRole("button", { name: /Inspect two-minute intervals/ });
  await chart.press("Home");
  await chart.press("Enter");
  const issue = moveRows(page).getByRole("link", { name: "Issue widgets#12" });
  await issue.focus();
  await page.clock.fastForward("01:05");
  await expect(moveHead(page)).toContainText("Last hour · 1 PR merged");
  await expect(issue).toBeFocused();
  await expect(moveRows(page)).toContainText("no longer in the last hour");
  await away(page);
  await expect(moveRows(page)).toHaveCount(0);
});

test("desktop Glance distinguishes a capped list from a recording gap", async ({ page }) => {
  const events = Array.from({ length: 50 }, (_, i) => merged(i + 1, i + 1));
  const history = hour(events, { merges: { total: 51, shown: 50 }, truncated: true });
  const { emit } = await open(page, [], { state: board([], 8, history) });
  await expect(moveHead(page)).toContainText("list capped");
  await expect(moveHead(page)).not.toContainText("partial");
  await emit(board([], 8, { ...history, status: "partial", gaps: [{ kind: "watcher", since: null }] }));
  await expect(moveHead(page)).toContainText("partial");
  await expect(moveHead(page)).toContainText("list capped");
  await moveHead(page).click();
  await expect(moves(page)).toContainText("Listing the newest 50");
});

test("status filters lead to every matching initiative and return focus to the work", async ({ page }) => {
  await openEfforts(page, [ask(0), ask(8)], { overview: true });
  const chart = dashboard(page);
  const blocked = chart.getByRole("button", { name: "1 blocked" });
  await blocked.click();
  await expect(chart.locator(".pg-work")).toHaveCount(1);
  await expect(chart.locator(".pg-work")).toContainText("Search reindex");
  await blocked.click();
  for (const name of ["Search reindex", "Billing", "Sync engine v2"]) {
    const button = chart.getByRole("button", { name: new RegExp(`^${name} `) });
    await button.hover();
    await expect(button).not.toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
    await button.click();
    await page.getByRole("button", { name: "Open full inspector" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByRole("heading", { level: 2 })).toHaveText(name);
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
    await expect(button).toBeFocused();
  }
  await chart.getByRole("button", { name: "Initiative details" }).press("Enter");
  const first = ini(page).locator("tbody tr[data-init]").first();
  await expect(first).toBeFocused();
  await expect(first).toHaveCSS("outline-style", "solid");
});

test("desktop Glance reveals the table from a different tab and keeps progress after a resized decision clears", async ({ page }) => {
  const { emit } = await openEfforts(page, [ask(0)]);
  const details = dashboard(page).getByRole("button", { name: "Initiative details" });
  await expect(details).toBeVisible();
  await page.getByRole("tab", { name: "Issues in progress", exact: true }).click();
  await expect(pane(page, "issues")).toBeVisible();
  await details.click();
  await expect(ini(page).locator("tbody tr[data-init]").first()).toBeFocused();
  const sash = page.getByRole("separator", { name: "Resize Needs you and Initiatives" });
  await sash.press("ArrowDown");
  await away(page);
  await emit(effortBoard([]));
  await expect(line(page)).toContainText("Nothing needs you now");
  await expect(dashboard(page).locator(".pg-summary")).toBeVisible();
});

test("desktop Glance keeps the full list on Escape and clears the interval when the chart no longer fits", async ({ page }) => {
  await open(page, [], { state: board([], 8, hour([merged(81, 1)])) });
  const chart = moves(page).getByRole("button", { name: /Inspect two-minute intervals/ });
  await moveHead(page).click();
  await chart.press("Escape");
  await expect(moveHead(page)).toHaveAttribute("aria-expanded", "true");
  await chart.press("End");
  await chart.press("Enter");
  await expect(moves(page).locator(".mv-period")).toBeVisible();
  await expect(chart).toBeFocused();
  await slot(page, "initiatives", 750);
  await expect(chart).toBeHidden();
  await expect(moves(page).locator(".mv-body")).toHaveCount(0);
  await expect(moveHead(page)).toBeFocused();
});

test("desktop Glance keeps keyboard focus on the overview when the window gets shorter", async ({ page }) => {
  await openEfforts(page, [ask(0)]);
  const status = dashboard(page).getByRole("button", { name: "1 blocked" });
  await expect(status).toBeVisible();
  await status.focus();
  await page.setViewportSize({ width: 1440, height: 400 });
  await expect.poll(() => height(page, "needs")).toBeLessThan(200);
  await expect(status).toBeFocused();
  await away(page);
  await expect(dashboard(page).locator(".pg-summary")).toBeVisible();
});

test("desktop Glance keeps progress steady when the decision wraps below the fold", async ({ page }) => {
  const options = Array.from({ length: 14 }, (_, i) => `https://github.com/acme/release-tools/pull/${120 + i}`);
  await openEfforts(page, [ask(0, { options })], { width: 1040 });
  const needs = pane(page, "needs");
  const target = needs.locator(".nc-target");
  await expect(dashboard(page).locator(".pg-summary")).toBeVisible();
  await expect(target).toContainText("Which one");
  await needs.locator(".pane-body").evaluate((el) => {
    const target = el.querySelector(".nc-target")!.getBoundingClientRect();
    el.style.maxHeight = `${target.top - el.getBoundingClientRect().top + target.height / 2}px`;
  });
  await expect(line(page).locator(".nc-glance-jump")).toBeVisible();
  const widths = await target.evaluate(async (el) => {
    const samples = new Set<number>();
    for (let i = 0; i < 12; i++) {
      await new Promise(requestAnimationFrame);
      samples.add(el.clientWidth);
    }
    return [...samples];
  });
  expect(widths).toHaveLength(1);
  await expect(dashboard(page).locator(".pg-summary")).toBeVisible();
});

test("desktop Glance uses clock times for the whole chart while a selected interval ages", async ({ page }) => {
  await page.clock.install({ time: Date.now() - 10_000 });
  const history = hour([merged(81, 1)]);
  await open(page, [], { state: board([], 8, history) });
  const chart = moves(page).locator(".pg-timeline");
  await chart.press("End");
  await chart.press("Enter");
  const selected = moves(page).locator(".mv-period");
  await expect(selected).toHaveText("Last 2 minutes");
  const { before, start, end } = await page.evaluate((from) => {
    const time = (min: number) => new Date(Date.parse(from) + min * 60_000).toTimeString().slice(0, 5);
    return { before: time(56), start: time(58), end: time(60) };
  }, history.from);
  await page.clock.fastForward(240_000);
  await expect(selected).toHaveText(`${start} to ${end}`);
  await expect(chart.locator(".pg-scale")).toContainText(end);
  await chart.press("ArrowLeft");
  await expect(chart.getByRole("status")).toContainText(`${before} to ${start}`);
  await expect(moveRows(page).getByRole("link")).toHaveAttribute("href", "https://github.com/acme/widgets/pull/81");
});

test("desktop Glance opens completed progress when there are no active initiatives", async ({ page }) => {
  const done = rollupOf({ id: "epic:acme/widgets#40", name: "Export formats", kind: "epic", done: 5, total: 5, threads: [] });
  const flow = { ...effortFlow([]), initiatives: [{ ...done, completed: true }] };
  await open(page, [], { state: effortBoard([], []), flow });
  const progress = dashboard(page);
  await expect(progress.getByRole("button", { name: /All groups 1/ })).toHaveAttribute("aria-pressed", "true");
  await expect(progress.locator(".pg-summary")).toContainText("1 done");
  const complete = progress.locator(".pg-work");
  await expect(complete).toContainText("Export formats");
  await expect(complete.locator(".pg-progress")).toContainText("5/5");
  await expect(progress.getByRole("button", { name: "Current work 0" })).toBeDisabled();
  await complete.click();
  await page.getByRole("button", { name: "Open full inspector" }).click();
  await expect(page.getByRole("dialog")).toContainText("Export formats");
  await expect(page.getByRole("dialog").locator(".insp-zhead")).toContainText("Completed");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await expect(complete).toBeFocused();
  await progress.getByRole("button", { name: "Initiative details" }).click();
  await expect(ini(page).locator("tr[data-init]")).toBeFocused();
});

test("Board details keeps an Overview return when Needs you is hidden", async ({ page }) => {
  await open(page, [], { overview: true });
  await fromMenu(page, "Edit layout");
  await page.getByRole("group", { name: "Panes on the board" }).getByRole("button", { name: "Needs you" }).click();
  await page.getByRole("button", { name: "Done", exact: true }).click();
  await expect(pane(page, "needs")).toHaveCount(0);
  await dashboard(page).getByRole("button", { name: /Board details/ }).click();
  const back = page.getByRole("button", { name: "Back to overview", exact: true });
  await expect(back).toBeInViewport();
  await back.press("Enter");
  await expect(dashboard(page).locator("h2")).toBeInViewport();
});

test("keyboard status selection reveals Initiatives behind the Issues tab", async ({ page }) => {
  const { board, flow } = mixedGlance();
  await open(page, [], { state: { ...board, cards: [ask(0, { ticket: "th-widgets-3" })] }, flow });
  const blocked = page.locator('.pg-summary button[data-state="blocked"]');
  await page.getByRole("tab", { name: "Issues in progress", exact: true }).click();
  await expect(ini(page)).toBeHidden();
  await blocked.press("Enter");
  await expect(ini(page).getByRole("heading", { name: "Blocked groups · 2" })).toBeVisible();
  await expect(blocked).toBeFocused();
});

test("portfolio counts reveal only the work they count and return to the full list", async ({ page }) => {
  const { board, flow } = mixedGlance();
  await open(page, [], { state: board, flow });
  const hero = page.getByRole("region", { name: "Initiative progress" });
  const rows = ini(page).locator("tr[data-init]");
  await hero.getByRole("button", { name: "All groups 8" }).click();
  await hero.getByRole("button", { name: "3 blocked" }).click();
  await expect(hero.getByRole("button", { name: "3 blocked" })).toBeFocused();
  await expect(ini(page).getByRole("heading", { name: "Blocked groups · 3" })).toBeVisible();
  await expect(rows.locator(".ini-name")).toHaveText(["Accounts", "Delivery", "Unstarted"]);
  await rows.last().getByRole("button", { name: "Inspect Unstarted" }).click();
  await expect(page.getByRole("dialog").locator(".insp-zhead")).toContainText("Blocked");
  await page.keyboard.press("Escape");
  await expect(rows.last().locator(".ini-go")).toBeFocused();
  await hero.getByRole("button", { name: "Current work 5" }).click();
  await expect(rows).toHaveCount(5);
  await expect(rows.filter({ hasText: "Delivery" })).toContainText("Blocked");
  await hero.getByRole("button", { name: "5 workers running" }).click();
  const workers = ini(page).getByRole("list", { name: "Running workers" }).getByRole("button");
  await expect(workers).toHaveCount(5);
  await workers.filter({ hasText: "PR 2/2" }).click();
  await expect(page.getByRole("dialog").locator('[data-worker="w-widgets-1-2of2"]')).toHaveAttribute("data-inspected", "true");
  await page.keyboard.press("Escape");
  await expect(workers.filter({ hasText: "PR 2/2" })).toBeFocused();
  await hero.getByRole("button", { name: "6 open tickets" }).click();
  const tickets = ini(page).getByRole("list", { name: "Open tickets" }).getByRole("button");
  await expect(tickets).toHaveCount(6);
  await tickets.filter({ hasText: "Cleanup" }).click();
  await expect(page.getByRole("dialog")).toContainText("Loose ends");
  await page.keyboard.press("Escape");
  await ini(page).getByRole("button", { name: "All groups", exact: true }).click();
  await expect(rows.first()).toBeFocused();
  await expect(rows).toHaveCount(8);
});
