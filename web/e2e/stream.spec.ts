import { expect, test, type Page } from "@playwright/test";
import { boardState, contrast, liveStream, pane, serveBoard, watchCsp } from "./board";

const SILENCE_MS = 55000;
const BOARD = {
  ...boardState(),
  routing: {
    mode: "pool",
    pool: "claude",
    strategy: "weighted",
    shareBasis: "picks",
    picks: 1,
    window: "24h",
    error: null,
    runningError: null,
    members: [{ instanceId: "claude-a", status: "ready", share: 1, reason: "", running: 0 }],
  },
};
const KEEPALIVE_MS = 25000;

interface StreamWindow {
  __speak: boolean;
  __streams: EventTarget[];
  __page: string;
}

async function silentStream(page: Page, state: unknown): Promise<void> {
  await page.addInitScript((data: string) => {
    const w = window as unknown as StreamWindow;
    w.__speak = true;
    w.__streams = [];
    class QuietEventSource extends EventTarget {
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
    Object.assign(window, { EventSource: QuietEventSource });
  }, JSON.stringify(state));
}

const speak = (page: Page, on: boolean) => page.evaluate((v) => ((window as unknown as StreamWindow).__speak = v), on);
const ping = (page: Page) =>
  page.evaluate(() => {
    const streams = (window as unknown as StreamWindow).__streams;
    streams[streams.length - 1]?.dispatchEvent(new MessageEvent("ping", { data: "ping" }));
  });
const status = (page: Page) => page.locator(".conn-short");

function hexToRgb(hex: string): string {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  return `rgb(${r}, ${g}, ${b})`;
}

function opensOn(page: Page, target: "window" | "document", type: string): Promise<number> {
  return page.evaluate(
    ([on, name]) => {
      const streams = (window as unknown as StreamWindow).__streams;
      const before = streams.length;
      (on === "window" ? window : document).dispatchEvent(new Event(name));
      return streams.length - before;
    },
    [target, type] as const,
  );
}

async function openLive(page: Page): Promise<void> {
  await page.clock.install();
  await silentStream(page, BOARD);
  await serveBoard(page, BOARD);
  await page.goto("./");
  await expect(status(page)).toHaveText("Live");
  await page.evaluate(() => ((window as unknown as StreamWindow).__page = "same"));
}

test("goes offline when an open stream falls silent, and reconnects when the network returns", async ({ page, isMobile }) => {
  const violations = await watchCsp(page);
  await openLive(page);
  const grey = await page.evaluate(() => getComputedStyle(document.body).getPropertyValue("--fg-3").trim()).then(hexToRgb);
  const routeDot = () => page.locator(".route-btn .rdot").evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(await routeDot()).not.toBe(grey);
  await speak(page, false);
  await page.clock.pauseAt((await page.evaluate(() => Date.now())) + 5000);
  await ping(page);
  await page.clock.runFor(SILENCE_MS - 1000);
  await expect(status(page)).toHaveText("Live");
  await page.clock.runFor(1000);
  await expect(status(page)).toHaveText("Offline, reconnecting");
  await expect(page.locator(".conn")).toHaveAttribute("title", /^Disconnected\. Reconnecting; showing data from \d{1,2}:\d{2}\.$/);
  await expect(page.locator(".conn-facts")).toBeVisible({ visible: !isMobile });
  await expect(page.locator(".conn-facts")).toHaveText(/^Data from \d{1,2}:\d{2}$/);
  await expect(page.locator(".app")).toHaveAttribute("data-offline", "");
  expect(await page.locator(".pane").first().evaluate((el) => getComputedStyle(el).borderTopStyle)).toBe("dashed");
  const dot = (sel: string) => page.locator(sel).evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(await dot(".t-slots .dot")).toBe(grey);
  expect(await routeDot()).toBe(grey);
  expect(await dot(".conn .dot")).not.toBe(await dot(".t-slots .dot"));
  for (const t of [page.locator(".conn-facts"), page.locator(".t-slots .num"), page.locator(".stale")]) expect(await contrast(t)).toBeGreaterThanOrEqual(4.5);

  await page.clock.runFor(5000);
  await expect(status(page)).toHaveText("Offline, reconnecting");
  await page.clock.resume();
  await speak(page, true);
  expect(await opensOn(page, "window", "online")).toBe(1);
  await expect(status(page)).toHaveText("Live");
  await expect(page.locator(".app")).not.toHaveAttribute("data-offline");
  expect(await page.evaluate(() => (window as unknown as StreamWindow).__page)).toBe("same");
  expect(await violations()).toEqual([]);
});

test("reconnects at once when the tab becomes visible again", async ({ page }) => {
  await openLive(page);
  await speak(page, false);
  await page.clock.runFor(SILENCE_MS);
  await expect(status(page)).toHaveText("Offline, reconnecting");
  await speak(page, true);
  expect(await opensOn(page, "document", "visibilitychange")).toBe(1);
  await expect(status(page)).toHaveText("Live");
  expect(await page.evaluate(() => (window as unknown as StreamWindow).__page)).toBe("same");
});

test("keeps the slots panel open when a reconnect slides Launch routing under the mouse", async ({ page, isMobile }) => {
  test.skip(isMobile, "a phone has no resting mouse");
  await openLive(page);
  const route = page.locator(".route-btn");
  const live = (await route.boundingBox())!;
  const spot = [live.x + live.width / 2, live.y + live.height / 2] as const;
  await speak(page, false);
  await page.clock.runFor(SILENCE_MS);
  await expect(status(page)).toHaveText("Offline, reconnecting");
  await page.mouse.move(...spot);
  await expect(page.locator(".route-btn:hover")).toHaveCount(0);
  await page.getByRole("button", { name: /^Capacity:/ }).press("Enter");
  const slots = page.getByRole("group", { name: "Capacity details" });
  await expect(slots).toBeVisible();
  await speak(page, true);
  await opensOn(page, "window", "online");
  await expect(status(page)).toHaveText("Live");
  await expect(page.locator(".route-btn:hover")).toHaveCount(1);
  await page.clock.runFor(1000);
  await expect(slots).toBeVisible();
  await expect(page.getByRole("group", { name: "Launch routing" })).toHaveCount(0);
  await page.mouse.move(spot[0], spot[1] - 60);
  await page.mouse.move(...spot);
  await expect(page.getByRole("group", { name: "Launch routing" })).toBeVisible();
  await expect(slots).toHaveCount(0);
});

test("stays live while the server keeps pinging", async ({ page }) => {
  await openLive(page);
  await speak(page, false);
  for (let i = 0; i < 5; i++) {
    await page.clock.runFor(KEEPALIVE_MS);
    await ping(page);
  }
  await expect(status(page)).toHaveText("Live");
  await expect(page.locator(".app")).not.toHaveAttribute("data-offline");
});

test("goes offline at once when the browser loses the network", async ({ page }) => {
  await openLive(page);
  await speak(page, false);
  await page.evaluate(() => window.dispatchEvent(new Event("offline")));
  await expect(status(page)).toHaveText("Offline, reconnecting");
});

const wref = (n: number) => ({ repo: "acme/widgets", number: n, label: `widgets#${n}`, url: `https://github.com/acme/widgets/issues/${n}`, title: null });
const wissue = (n: number) => ({ ...wref(n), title: `Widget issue ${n}`, priority: null, milestone: null, createdAt: "2026-12-01T09:00:00Z", parent: null, unblockedBy: [] });
const wnode = (n: number, ready: boolean) => ({
  ...wref(n),
  id: `acme/widgets#${n}`,
  title: `Widget issue ${n}`,
  state: "open",
  tracked: true,
  labels: [],
  priority: null,
  milestone: null,
  track: "core",
  trackBy: "label",
  parent: null,
  subIssues: [],
  moreSubIssues: false,
  blockedBy: [],
  moreBlockers: false,
  unlocks: [],
  flowList: ready ? "queue" : null,
  ready,
  external: false,
  ticket: null,
  warnings: [],
});

const why = (kind: string, next: string, targets: unknown[]) => ({ kind, actor: kind === "manual" ? "person" : "planner", hold: kind === "starts" ? "none" : "enforced", next, targets });
const toIssue = (n: number) => ({ kind: "issue", ...wref(n) });

function waitOf(ready: number[], k: number, free: number, launch: string) {
  if (launch === "off") return why("manual", "a person launches it from Plan work", [{ kind: "setting", key: "flow.launch" }]);
  if (k < free) return why("starts", "the next flow pass launches it while a slot stays free", [toIssue(ready[k]!)]);
  if (free > 0) return why("queued", "the issues picked ahead of it take the free slots", [toIssue(ready[0]!)]);
  return why("flowFull", "a flow ticket finishes or is paused: 2 of 2 flow slots are in use", [{ kind: "setting", key: "flow.maxTickets" }]);
}

function flowRead(ready: number[], extra: Record<string, unknown> = {}) {
  const free = typeof extra.free === "number" ? extra.free : 1;
  const launch = typeof extra.launch === "string" ? extra.launch : "ask";
  return {
    enabled: true,
    launch: "ask",
    maxTickets: 2,
    maxTicketsTotal: 4,
    active: 0,
    free: 1,
    running: [],
    queue: ready.map((n, k) => ({ ...wissue(n), wait: waitOf(ready, k, free, launch) })),
    blocked: [],
    skipped: [],
    graph: { nodes: [...ready.map((n) => wnode(n, true)), wnode(8, false), wnode(9, false)], edges: [], warnings: [] },
    syncedAt: "2026-12-16T10:02:00Z",
    stale: false,
    ...extra,
  };
}

const TREE = Array.from({ length: 12 }, (_, k) => ({ thread: `th-${k}`, label: `gadgets#${k + 20}`, issue: `acme/gadgets#${k + 20}`, repo: "acme/gadgets", title: `Ticket ${k}`, status: "running", done: false, workers: [] }));
const FLOW_BOARD = { ...boardState(), flow: true, tree: TREE, counts: { ...boardState().counts, tickets: TREE.length, running: TREE.length } };

type Reply = { status: number; json: unknown } | Promise<{ status: number; json: unknown }>;

async function serveFlowReads(page: Page, state: unknown, replies: Array<() => Reply>): Promise<{ push: (next: unknown) => Promise<void>; reads: () => number }> {
  await serveBoard(page, state);
  const push = await liveStream(page, state);
  let n = 0;
  await page.route(/\/api\/flow(\?refresh=1)?$/, async (route) => {
    const make = replies[Math.min(n, replies.length - 1)]!;
    n++;
    const r = await make();
    await route.fulfill({ status: r.status, json: r.json });
  });
  return { push, reads: () => n };
}

const behindPaused = (json: ReturnType<typeof flowRead>) => ({
  ...json,
  queue: [{ ...wissue(7), wait: { kind: "runPaused", actor: "person", hold: "enforced", next: "a person resumes flow run r1", targets: [] } }, ...json.queue],
});
const ok = (json: unknown) => () => ({ status: 200, json });
const qlead = (page: Page) => page.locator("main [data-lead]");

test("holds the first flow read in place, then fills it without moving the lead", async ({ page }) => {
  let release: () => void = () => {};
  const held = new Promise<void>((r) => (release = r));
  await serveFlowReads(page, FLOW_BOARD, [async () => (await held, { status: 200, json: flowRead([1, 2]) })]);
  await page.goto("#queue");
  const l = qlead(page);
  await expect(l).toHaveAttribute("data-read", "first");
  await expect(l).toHaveAttribute("aria-busy", "true");
  await expect(l.locator('[data-part="outcome"]')).toHaveText("Reading the flow queue.");
  await expect(page.getByRole("tablist", { name: "Board views" })).toBeVisible();
  const plan = l.getByRole("button", { name: /^Plan work/ });
  await expect(plan).toBeVisible();
  await expect(l.getByRole("list", { name: "Queue counts" })).toContainText("waiting on other work: unknown");

  const graph = pane(page, "graph");
  await expect(graph.locator('.g-wait[data-read="loading"]')).toHaveText("Reading the dependency graph.");
  await expect(graph.locator(".gnode")).toHaveCount(0);
  const reserved = (await graph.locator(".g-wait").boundingBox())!.height;
  expect(reserved).toBeLessThanOrEqual(page.viewportSize()!.height - 159);
  const flow = pane(page, "flow");
  await expect(flow.locator(".fq-pane")).toHaveAttribute("data-read", "first");
  await expect(flow.locator('[data-part="fresh"]')).toHaveText("Reading the flow queue.");
  await expect(flow.locator('[data-col="ready"] .fq-ph-row')).toHaveCount(3);
  const panes = () => page.locator("[data-pane]").evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.pane));
  const before = await panes();
  const planAt = (await plan.boundingBox())!;

  release();
  await expect(l).toHaveAttribute("data-read", "ready");
  await expect(l.locator('[data-part="outcome"]')).toHaveText("Ready. Moves on when the next flow pass launches it while a slot stays free.");
  await expect(l.locator('[data-part="fresh"]')).toHaveText(/^Read at \d{2}:\d{2}\.$/);
  await expect(flow.locator('[data-col="ready"] .fq-row')).toHaveCount(2);
  await expect(graph.locator('.gnode[data-id^="acme/widgets#"]')).toHaveCount(4);
  expect(await panes()).toEqual(before);
  const planNow = (await plan.boundingBox())!;
  expect(Math.abs(planNow.y - planAt.y)).toBeLessThanOrEqual(1);
  expect(Math.abs(planNow.x - planAt.x)).toBeLessThanOrEqual(1);
});

test("names a failed first read, retries it, then marks a stale read that cannot launch", async ({ page }) => {
  const { push, reads } = await serveFlowReads(page, FLOW_BOARD, [
    () => ({ status: 502, json: { error: "GitHub is down" } }),
    ok(flowRead([1, 2])),
    ok(flowRead([1, 2], { stale: true })),
  ]);
  await page.goto("#queue");
  const l = qlead(page);
  await expect(l).toHaveAttribute("data-read", "failed");
  await expect(l.locator('[data-part="outcome"]')).toHaveText("Could not read the flow queue from GitHub.");
  await expect(l.getByRole("button", { name: /^Plan work/ })).toBeVisible();
  const graph = pane(page, "graph");
  await expect(graph.locator('.g-wait[data-read="error"] .pane-note')).toHaveText("Could not read the dependency graph. Your open tickets are on Dispatch.");
  await expect(graph.locator(".gnode")).toHaveCount(0);
  const flow = pane(page, "flow");
  await expect(flow.locator(".fq-pane")).toHaveAttribute("data-read", "failed");
  await expect(flow.locator('[data-part="fresh"]')).toHaveText("Not read yet.");
  await expect(flow.locator('[data-col="ready"]')).toContainText("Unknown until the flow queue is read.");

  await l.getByRole("button", { name: "Retry" }).click();
  await expect(l).toHaveAttribute("data-read", "ready");
  await expect(flow.locator('[data-col="ready"] [data-part="slot"]')).toHaveText(["Starts next", "Queued"]);
  await expect(graph.getByRole("button", { name: /Launch lane/ })).toHaveCount(1);
  expect(reads()).toBe(2);

  await push({ ...FLOW_BOARD, rev: 2 });
  await expect(l).toHaveAttribute("data-read", "stale");
  await expect(l.locator('[data-part="outcome"]')).toHaveText("Order unconfirmed. Retry before launching.");
  await expect(l.locator('[data-part="stale"]')).toHaveText(/^GitHub read failed\. Last read \d{2}:\d{2}\.$/);
  await expect(l.getByRole("button", { name: "Retry" })).toBeVisible();
  await expect(flow.locator(".fq-pane")).toHaveAttribute("data-read", "stale");
  await expect(flow.locator('[data-part="fresh"]')).toHaveText(/^Last read \d{2}:\d{2}\.$/);
  await expect(flow.locator('[data-col="ready"] .fq-row')).toHaveCount(2);
  await expect(flow.locator('[data-part="slot"]')).toHaveCount(0);
  await expect(graph.locator('.gnode[data-id^="acme/widgets#"]')).toHaveCount(4);
  await expect(graph.getByRole("button", { name: /Launch lane/ })).toHaveCount(0);
});

test("tells a Flow with no queue from one whose automatic picks are off", async ({ page }) => {
  await serveFlowReads(page, { ...FLOW_BOARD, flow: false }, [ok({ ...flowRead([]), enabled: false, graph: null })]);
  await page.goto("#queue");
  const l = qlead(page);
  await expect(l).toHaveAttribute("data-read", "unconfigured");
  await expect(l.locator('[data-part="outcome"] .lead-h')).toHaveText("Flow is off");
  await expect(pane(page, "flow").locator(".fq-pane")).toHaveAttribute("data-read", "unconfigured");
  await expect(l.getByRole("button", { name: "Plan a manual launch" })).toBeVisible();

  await serveFlowReads(page, FLOW_BOARD, [ok(flowRead([1], { launch: "off" }))]);
  await page.reload();
  await expect(l).toHaveAttribute("data-read", "manual");
  await expect(l.locator('[data-part="outcome"]')).toHaveText("Auto-launch off. Start from Plan work.");
  await l.getByRole("button", { name: /^Plan work/ }).click();
  await expect(page.getByRole("dialog", { name: "Plan work" })).toBeVisible();
});

test("keeps the row under a finger through a refresh", async ({ page }) => {
  const { push } = await serveFlowReads(page, FLOW_BOARD, [ok(flowRead([1, 2])), ok(flowRead([3, 1, 2]))]);
  await page.goto("#queue");
  const flow = pane(page, "flow");
  const keys = () => flow.locator('[data-col="ready"] .fq-row').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.key));
  await expect.poll(keys).toEqual(["acme/widgets#1", "acme/widgets#2"]);
  await expect(pane(page, "graph").locator('.gnode[data-id="acme/widgets#1"]')).toBeVisible();
  const first = flow.getByRole("button", { name: "Inspect widgets#1: Widget issue 1" });
  await first.scrollIntoViewIfNeeded();
  const box = (await first.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await push({ ...FLOW_BOARD, rev: 2 });
  await expect(flow.locator(".fq-pane")).not.toHaveAttribute("data-refreshing");
  expect(await keys()).toEqual(["acme/widgets#1", "acme/widgets#2"]);
  expect((await first.boundingBox())!.y).toBeCloseTo(box.y, 0);
  await page.mouse.up();
  await expect(page.getByRole("dialog", { name: /Widget issue 1/ })).toBeVisible();
  await expect.poll(keys).toEqual(["acme/widgets#3", "acme/widgets#1", "acme/widgets#2"]);
});

test("keeps the row under a finger through a failed refresh", async ({ page }) => {
  const { push } = await serveFlowReads(page, FLOW_BOARD, [ok(flowRead([1, 2])), () => ({ status: 502, json: { error: "GitHub is down" } })]);
  await page.goto("#queue");
  const flow = pane(page, "flow");
  const first = flow.getByRole("button", { name: "Inspect widgets#1: Widget issue 1" });
  await expect(pane(page, "graph").locator('.gnode[data-id="acme/widgets#1"]')).toBeVisible();
  await first.scrollIntoViewIfNeeded();
  const box = (await first.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await push({ ...FLOW_BOARD, rev: 2 });
  await expect(flow.locator(".fq-pane")).toHaveAttribute("data-read", "partial");
  await expect(flow.getByRole("alert")).toHaveCount(0);
  expect((await first.boundingBox())!.y).toBeCloseTo(box.y, 0);
  await page.mouse.up();
  await expect(page.getByRole("dialog", { name: /Widget issue 1/ })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(flow.getByRole("alert")).toContainText("Could not read the flow queue");
  await expect(flow.locator('[data-part="slot"]')).toHaveCount(0);
});

test("drops the slot claims of a read that turns stale under keyboard focus", async ({ page }) => {
  const { push } = await serveFlowReads(page, FLOW_BOARD, [ok(flowRead([1, 2])), ok(flowRead([1, 2], { stale: true }))]);
  await page.goto("#queue");
  const flow = pane(page, "flow");
  const l = qlead(page);
  await expect(flow.locator('[data-part="slot"]').first()).toBeVisible();
  const second = flow.getByRole("button", { name: "Inspect widgets#2: Widget issue 2" });
  await second.focus();
  await push({ ...FLOW_BOARD, rev: 2 });
  await expect(l).toHaveAttribute("data-read", "stale");
  await expect(l.locator('[data-part="outcome"]')).toHaveText("Order unconfirmed. Retry before launching.");
  await expect(flow.locator('[data-part="slot"]')).toHaveCount(0);
  await expect(second).toBeFocused();
});

test("keeps the row under keyboard focus through a refresh", async ({ page }) => {
  const { push } = await serveFlowReads(page, FLOW_BOARD, [ok(flowRead([1, 2])), ok(flowRead([3, 1, 2]))]);
  await page.goto("#queue");
  const flow = pane(page, "flow");
  const keys = () => flow.locator('[data-col="ready"] .fq-row').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.key));
  await expect.poll(keys).toEqual(["acme/widgets#1", "acme/widgets#2"]);
  await expect(pane(page, "graph").locator('.gnode[data-id="acme/widgets#1"]')).toBeVisible();
  const second = flow.getByRole("button", { name: "Inspect widgets#2: Widget issue 2" });
  await second.focus();
  await push({ ...FLOW_BOARD, rev: 2 });
  await expect(flow.locator(".fq-pane")).not.toHaveAttribute("data-refreshing");
  expect(await keys()).toEqual(["acme/widgets#1", "acme/widgets#2"]);
  await expect(second).toBeFocused();
  await expect(flow.locator('[data-col="ready"] [data-part="slot"]')).toHaveText(["Queued", "Queued"]);
  await second.blur();
  await expect.poll(keys).toEqual(["acme/widgets#3", "acme/widgets#1", "acme/widgets#2"]);
});

test("keeps the Up next issue under keyboard focus through a refresh", async ({ page }) => {
  const { push } = await serveFlowReads(page, FLOW_BOARD, [ok(behindPaused(flowRead([1, 2]))), ok(behindPaused(flowRead([3, 1, 2])))]);
  await page.goto("#queue");
  const l = qlead(page);
  const inspect = l.getByRole("button", { name: "Inspect widgets#1: Widget issue 1" });
  await inspect.focus();
  await push({ ...FLOW_BOARD, rev: 2 });
  await expect(pane(page, "flow").locator(".fq-pane")).not.toHaveAttribute("data-refreshing");
  await expect.poll(() => page.evaluate(() => document.activeElement?.getAttribute("aria-label"))).toBe("Inspect widgets#1: Widget issue 1");
  await inspect.blur();
  await expect(l.getByRole("button", { name: "Inspect widgets#3: Widget issue 3" })).toBeVisible();
});

test("keeps the focused Up next issue when the read then turns stale", async ({ page }) => {
  const { push } = await serveFlowReads(page, FLOW_BOARD, [ok(behindPaused(flowRead([1, 2]))), ok(behindPaused(flowRead([3, 1, 2]))), ok(behindPaused(flowRead([3, 1, 2], { stale: true })))]);
  await page.goto("#queue");
  const l = qlead(page);
  const inspect = l.getByRole("button", { name: "Inspect widgets#1: Widget issue 1" });
  await inspect.focus();
  await push({ ...FLOW_BOARD, rev: 2 });
  await expect(pane(page, "flow").locator(".fq-pane")).toHaveAttribute("data-read", "ready");
  await push({ ...FLOW_BOARD, rev: 3 });
  await expect(pane(page, "flow").locator(".fq-pane")).toHaveAttribute("data-read", "stale");
  await expect(l.locator('[data-part="outcome"]')).toHaveText("Order unconfirmed. Retry before launching.");
  await expect(inspect).toBeFocused();
});

test("keeps focus on the waiting count when a good read folds the summary away", async ({ page, isMobile }) => {
  test.skip(isMobile, "a phone never folds the summary");
  const blocked = [{ ...wissue(4), blockers: [{ repo: "acme/widgets", number: 1, label: "widgets#1", url: "https://github.com/acme/widgets/issues/1" }], unresolved: [] }];
  const { push } = await serveFlowReads(page, FLOW_BOARD, [ok(flowRead([1, 2], { blocked, stale: true })), ok(flowRead([1, 2], { blocked }))]);
  await page.goto("#queue");
  const go = qlead(page).getByRole("button", { name: /^1 waiting on other work/ });
  await go.focus();
  await push({ ...FLOW_BOARD, rev: 2 });
  await expect(pane(page, "flow").locator(".fq-pane")).toHaveAttribute("data-read", "ready");
  await expect(go).toBeFocused();
  await go.blur();
  await expect(go).toBeHidden();
});

test("keeps a pressed Refresh in place while the first read answers with an empty graph", async ({ page }) => {
  let release: () => void = () => {};
  const held = new Promise<void>((r) => (release = r));
  const empty = flowRead([], { graph: { nodes: [], edges: [], warnings: [] } });
  await serveFlowReads(page, FLOW_BOARD, [async () => (await held, { status: 200, json: empty }), ok(empty)]);
  await page.goto("#queue");
  const flow = pane(page, "flow");
  await expect(flow.locator(".fq-pane")).toHaveAttribute("data-read", "first");
  await expect(pane(page, "graph").locator('.g-wait[data-read="loading"]')).toBeVisible();
  const refresh = flow.getByRole("button", { name: /^Refresh the flow queue/ });
  await refresh.scrollIntoViewIfNeeded();
  let y = NaN;
  await expect.poll(async () => y === (y = (await refresh.boundingBox())!.y), { intervals: [100] }).toBe(true);
  const box = (await refresh.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  release();
  await expect(flow.locator(".fq-pane")).toHaveAttribute("data-read", "empty");
  expect((await refresh.boundingBox())!.y).toBeCloseTo(box.y, 0);
  await page.mouse.up();
  await expect(pane(page, "graph").locator(".g-wait")).toHaveCount(0);
});

test("takes the slot pills of rows kept under focus from the recovered read", async ({ page }) => {
  const { push } = await serveFlowReads(page, FLOW_BOARD, [ok(flowRead([1, 2])), ok(flowRead([1, 2], { stale: true })), ok(flowRead([1, 2], { free: 0, active: 2 }))]);
  await page.goto("#queue");
  const flow = pane(page, "flow");
  const outcome = qlead(page).locator('[data-part="outcome"]');
  await expect(flow.locator('[data-col="ready"] [data-part="slot"]')).toHaveText(["Starts next", "Queued"]);
  await expect(outcome).toHaveText("Ready. Moves on when the next flow pass launches it while a slot stays free.");
  const second = flow.getByRole("button", { name: "Inspect widgets#2: Widget issue 2" });
  await second.focus();
  await push({ ...FLOW_BOARD, rev: 2 });
  await expect(flow.locator(".fq-pane")).toHaveAttribute("data-read", "stale");
  await push({ ...FLOW_BOARD, rev: 3 });
  await expect(flow.locator(".fq-pane")).toHaveAttribute("data-read", "ready");
  await expect(flow.locator('[data-col="ready"] [data-part="slot"]')).toHaveText(["Flow limit full", "Flow limit full"]);
  await expect(outcome).toHaveText("Ready. Waits until a flow ticket finishes or is paused: 2 of 2 flow slots are in use.");
  await expect(second).toBeFocused();
});

test("a later response cannot overwrite a newer selection", async ({ page }) => {
  let release: () => void = () => {};
  const held = new Promise<void>((r) => (release = r));
  const { push } = await serveFlowReads(page, FLOW_BOARD, [ok(flowRead([1, 2])), async () => (await held, { status: 200, json: flowRead([3, 1, 2]) })]);
  await page.goto("#queue");
  const graph = pane(page, "graph");
  const gnode = (n: number) => graph.locator(`.gnode[data-id="acme/widgets#${n}"]`);
  const picked = () => graph.locator('.gnode[data-selected="true"]').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.id).sort());
  await expect(gnode(2)).toBeVisible();
  await push({ ...FLOW_BOARD, rev: 2 });
  await expect(pane(page, "flow").locator(".fq-pane")).toHaveAttribute("data-refreshing", "");
  await graph.getByRole("button", { name: "Select" }).click();
  await gnode(1).click();
  await gnode(2).click();
  const bar = graph.getByRole("group", { name: "Selected issues" });
  await expect(bar).toContainText("2 selected");
  release();
  await expect(pane(page, "flow").locator(".fq-pane")).not.toHaveAttribute("data-refreshing");
  await expect(gnode(3)).toHaveCount(0);
  await page.mouse.move(0, 0);
  await expect(gnode(2)).toBeFocused();
  await expect(gnode(3)).toHaveCount(0);
  await qlead(page).focus();
  await expect(gnode(3)).toBeVisible();
  await expect(bar).toContainText("2 selected");
  expect(await picked()).toEqual(["acme/widgets#1", "acme/widgets#2"]);
});
