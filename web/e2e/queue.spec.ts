import { expect, test, type Page, type Request } from "@playwright/test";
import { boardState, pane, serveBoard, watchCsp } from "./board";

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

const ref = (n: number, repo = "acme/widgets") => ({ repo, number: n, label: `${repo.split("/")[1]}#${n}`, url: `https://github.com/${repo}/issues/${n}`, title: null });

function issue(n: number, extra: Record<string, unknown> = {}) {
  return { ...ref(n), title: `Widget issue ${n}`, priority: null, milestone: null, createdAt: "2026-12-01T09:00:00Z", parent: null, unblockedBy: [], ...extra };
}

function node(n: number, extra: Record<string, unknown> = {}) {
  return {
    ...ref(n),
    id: `acme/widgets#${n}`,
    title: `Widget issue ${n}`,
    state: "open",
    tracked: true,
    labels: [],
    priority: null,
    milestone: null,
    track: "",
    trackBy: "",
    parent: null,
    subIssues: [],
    moreSubIssues: false,
    blockedBy: [],
    moreBlockers: false,
    unlocks: [],
    flowList: null,
    ready: false,
    external: false,
    ticket: null,
    warnings: [],
    ...extra,
  };
}

function flow(extra: Record<string, unknown> = {}) {
  return {
    enabled: true,
    launch: "ask",
    maxTickets: 2,
    maxTicketsTotal: 4,
    free: 1,
    running: [],
    queue: [issue(1, { priority: "high", unblockedBy: [ref(9)] }), issue(2)],
    blocked: [{ ...issue(4), blockers: [ref(5)], moreBlockers: false, external: false }],
    skipped: [issue(7)],
    graph: { nodes: [node(1, { ready: true, flowList: "queue" }), node(2, { ready: true, flowList: "queue" }), node(5)], edges: [], warnings: [] },
    runs: [
      {
        id: "r2",
        target: { kind: "epic", epic: "acme/widgets#5" },
        slots: 2,
        state: "active",
        startedAt: "",
        updatedAt: "",
        progress: { total: 4, running: 1, blocked: 0, ready: 1, waiting: 1, skipped: 0, stalled: 0, done: 1 },
        members: [{ ...ref(4), id: "acme/widgets#4", title: "Four", status: "running", why: "ticket open" }],
      },
    ],
    ...extra,
  };
}

const routing = {
  mode: "pool",
  pool: "claude",
  strategy: "weighted",
  shareBasis: "picks",
  picks: 3,
  window: "24h",
  error: null,
  runningError: null,
  running: [{ instanceId: "claude-a", threads: 1 }],
  members: [
    { instanceId: "claude-a", status: "ready", share: 0.67, reason: "", running: 1 },
    { instanceId: "claude-b", status: "limited", share: 0.33, reason: "", running: 0, limitedUntilLocal: "21:00 UTC" },
  ],
};

function usage(window: string) {
  return {
    mode: "pool",
    source: "pool",
    pool: "claude",
    strategy: "weighted",
    error: null,
    warnings: [],
    members: [
      { instanceId: "claude-a", status: "ready", share: 0.67, picks: 2, reasons: { weighted: 2 }, skips: {} },
      { instanceId: "claude-b", status: "limited", share: 0.33, picks: 1, reasons: { weighted: 1 }, skips: { limited: 1 } },
    ],
    window,
    since: null,
    sinceLocal: null,
    at: "2026-12-01T10:00:00Z",
    picks: 3,
    shareBasis: "picks",
    reasons: { weighted: 3 },
    series: { bucketMinutes: 60, buckets: [{ counts: { "claude-a": 1 } }, { counts: { "claude-a": 1, "claude-b": 1 } }] },
    recent: [{ at: "2026-12-01T09:55:00Z", atLocal: "09:55 UTC", instanceId: "claude-a", kind: "weighted" }],
    former: [],
    tokens: { input: 1200, output: 3400, runs: 2, byInstance: { "claude-a": { input: 1200, output: 3400, runs: 2 } }, byProvider: {} },
    tokenSeries: { bucketMinutes: 60, buckets: [{ input: { "claude-a": 200 }, output: { "claude-a": 400 } }, { input: { "claude-a": 1000 }, output: { "claude-a": 3000 } }] },
    running: [{ instanceId: "claude-a", threads: 1 }],
    runningError: null,
  };
}

async function serveQueue(page: Page, f = flow()): Promise<{ posts: Request[]; usageWindows: string[]; flowReads: () => number; forcedReads: () => number }> {
  const base = { ...boardState(), flow: true, routing };
  await serveBoard(page, base);
  let triage: unknown = null;
  await page.route("**/api/events", (route) =>
    route.fulfill({ status: 200, contentType: "text/event-stream", body: `event: state\ndata: ${JSON.stringify({ ...base, flowTriage: triage })}\n\n` }),
  );
  const posts: Request[] = [];
  const usageWindows: string[] = [];
  let reads = 0;
  let forced = 0;
  await page.route(/\/api\/flow(\?refresh=1)?$/, (route) => {
    reads++;
    if (new URL(route.request().url()).searchParams.get("refresh") === "1") forced++;
    return route.fulfill({ status: 200, json: f });
  });
  await page.route(/\/api\/usage-stats/, (route) => {
    const w = new URL(route.request().url()).searchParams.get("window") ?? "24h";
    usageWindows.push(w);
    return route.fulfill({ status: 200, json: usage(w) });
  });
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: { instanceLabels: { "claude-a": "Claude Max", "claude-b": "Claude Pro" } } }));
  await page.route(/\/api\/flow\/(runs|triage)/, (route) => {
    posts.push(route.request());
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/flow/triage") {
      triage = { id: "t1", status: "running", issueCount: 3, changes: [] };
      return route.fulfill({ status: 200, json: triage });
    }
    if (path.endsWith("/apply")) return route.fulfill({ status: 200, json: { ok: true, applied: 1, triage: { id: "t1", status: "ready", changes: [] } } });
    return route.fulfill({ status: 200, json: { run: { id: "r2", state: "paused" } } });
  });
  return { posts, usageWindows, flowReads: () => reads, forcedReads: () => forced };
}

const tabs = (page: Page) => page.getByRole("tablist", { name: "Board views" });

test("switches to Queue by tab, digit, g key and hash", async ({ page }) => {
  await serveQueue(page);
  await page.goto("");
  await expect(page.locator('[data-pane="needs"]')).toBeVisible();
  await tabs(page).getByRole("tab", { name: "Queue & graph, 2 ready to launch" }).click();
  await expect(page).toHaveURL(/#queue$/);
  await expect(pane(page, "flow")).toBeVisible();
  await page.goto("#dispatch");
  await expect(page.locator('[data-pane="needs"]')).toBeVisible();
  await page.locator("body").press("3");
  await expect(pane(page, "flow")).toBeVisible();
  await page.locator("body").press("1");
  await page.locator("body").press("g");
  await page.locator("body").press("q");
  await expect(pane(page, "flow")).toBeVisible();
  await page.reload();
  await expect(pane(page, "flow")).toBeVisible();
  await expect(page.locator("[data-pane]")).toHaveCount(4);
  await expect(pane(page, "graph").locator(".gnode")).toHaveCount(3);
});

test("lists the flow queue and refreshes it from GitHub", async ({ page }) => {
  const { flowReads, forcedReads } = await serveQueue(page);
  await page.goto("#queue");
  const p = pane(page, "flow");
  await expect(p.locator('[data-col="ready"] .fq-row')).toHaveCount(2);
  await expect(p.locator('[data-col="ready"] [data-part="slot"]')).toHaveText(["Slot free", "Waits for slot"]);
  await expect(p.locator('[data-key="acme/widgets#1"] [data-part="why"]')).toHaveText("priority: high · unblocked by #9");
  await expect(p.locator('[data-key="acme/widgets#4"]')).toContainText("blocked by #5");
  await expect(page.locator('[data-pane="flow"] .pane-summary-text')).toHaveText("1 of 2 flow slots free · launch: ask");
  const fold = p.getByRole("button", { name: /Skipped/ });
  await fold.click();
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  await expect(p.locator('[data-col="skipped"] .fq-row')).toBeHidden();
  const before = flowReads();
  await p.getByRole("button", { name: "Refresh the flow queue from GitHub" }).click();
  await expect.poll(flowReads).toBeGreaterThan(before);
  expect(forcedReads()).toBe(1);
  await p.locator('[data-key="acme/widgets#1"] .fq-t').click();
  await expect(page.getByRole("dialog", { name: /Widget issue 1/ })).toBeVisible();
});

test("pauses a flow run and confirms a cancel", async ({ page }) => {
  const { posts } = await serveQueue(page);
  await page.goto("#queue");
  const p = pane(page, "runs");
  await expect(p.getByRole("img", { name: "1 of 4 done · 1 running · 1 ready · 1 waiting" })).toBeVisible();
  await p.getByRole("button", { name: "Pause flow run r2 for epic widgets#5" }).click();
  await expect.poll(() => posts.map((r) => new URL(r.url()).pathname)).toEqual(["/api/flow/runs/r2/pause"]);
  await p.getByRole("button", { name: "Cancel flow run r2 for epic widgets#5" }).click();
  await expect(p.getByRole("button", { name: "Keep flow run r2 for epic widgets#5" })).toBeFocused();
  await p.getByRole("group", { name: "Cancel flow run r2 for epic widgets#5?" }).getByRole("button", { name: "Cancel flow run r2 for epic widgets#5" }).click();
  await expect.poll(() => posts.map((r) => new URL(r.url()).pathname)).toContain("/api/flow/runs/r2/cancel");
});

test("starts a DAG triage", async ({ page }) => {
  const { posts } = await serveQueue(page);
  await page.goto("#queue");
  await pane(page, "graph").getByRole("button", { name: "Triage DAG" }).click();
  await expect.poll(() => posts.map((r) => new URL(r.url()).pathname)).toEqual(["/api/flow/triage"]);
  await expect(pane(page, "graph").getByRole("region", { name: "DAG triage proposals" })).toContainText("Triaging DAG (3 open issues)...");
});

test("opens launch routing from the popover with named members and its charts", async ({ page }) => {
  const { usageWindows } = await serveQueue(page);
  await page.goto("");
  const btn = page.getByRole("button", { name: /^Launch routing/ });
  await expect(btn).toHaveText(/Claude Max 67%/);
  await btn.hover();
  const pop = page.getByRole("group", { name: "Launch routing" });
  await expect(pop).toContainText("Claude Pro · limited · 33%");
  await pop.getByRole("link", { name: "Launch routing panel in Queue" }).click();
  await expect(page).toHaveURL(/#queue$/);
  await expect(page.getByRole("heading", { name: "Launch routing" })).toBeFocused();
  const p = pane(page, "routing");
  await expect(p.getByRole("list", { name: "Members" })).toContainText("Claude Max");
  await expect(p.getByRole("img", { name: /^3 picks in the last 24h in 2 bars of 1 h/ })).toBeVisible();
  await expect(p.getByRole("img", { name: /^4.6k tokens in the last 24h/ })).toBeVisible();
  await expect(p.locator(".rp-series").first().locator(".rp-col").nth(1).locator("span")).toHaveCount(2);
  await p.getByRole("button", { name: "7d" }).click();
  await expect.poll(() => usageWindows).toContain("7d");
  await p.getByRole("button", { name: "Hide launch routing" }).click();
  await expect(p.locator(".rp-pane")).toHaveCount(0);
});

test("fits the phone width", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await serveQueue(page);
  await page.goto("#queue");
  await pane(page, "routing").getByRole("button", { name: "Show launch routing" }).click();
  await expect(pane(page, "routing").locator(".rp-pane")).toBeVisible();
  const wide = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(wide).toBeLessThanOrEqual(0);
});

for (const [name, extra] of [["alone", { blocked: [], skipped: [] }], ["beside Blocked and Skipped", {}]] as const) {
  test(`keeps the Ready list a third of the strip ${name}`, async ({ page, isMobile }) => {
    test.skip(isMobile, "resizes a desktop viewport");
    await page.setViewportSize({ width: 2000, height: 1250 });
    await serveQueue(page, flow(extra));
    await page.goto("#queue");
    const strip = pane(page, "flow").locator(".fq-strip");
    await expect(strip.locator(".fq-col")).toHaveCount(name === "alone" ? 1 : 3);
    const grid = await strip.evaluate((el) => ({ x: el.getBoundingClientRect().left, width: el.clientWidth, gap: parseFloat(getComputedStyle(el).columnGap) }));
    const third = (grid.width - 2 * grid.gap) / 3;
    const cols = await strip.locator(".fq-col").evaluateAll((els) => els.map((el) => el.getBoundingClientRect()).map((r) => ({ x: r.left, w: r.width })));
    cols.forEach((c, i) => {
      expect(c.w).toBeCloseTo(third, 0);
      expect(c.x).toBeCloseTo(grid.x + i * (third + grid.gap), 0);
    });
  });
}

test("wraps a long Ready reference inside a narrowed column", async ({ page, isMobile }) => {
  test.skip(isMobile, "resizes a desktop viewport");
  await page.setViewportSize({ width: 700, height: 900 });
  const long = { ...issue(1234), ...ref(1234, "acme/customer-identity-provider-integrations"), title: "Widget issue 1234" };
  await serveQueue(page, flow({ queue: [long], blocked: [], skipped: [] }));
  await page.goto("#queue");
  const col = pane(page, "flow").locator('.fq-col[data-col="ready"]');
  const label = col.locator(".fq-l");
  await expect(label).toHaveText("customer-identity-provider-integrations#1234");
  const fit = await label.evaluate((el) => {
    const c = el.closest(".fq-col")!.getBoundingClientRect();
    const strip = el.closest(".fq-strip")!.getBoundingClientRect();
    const r = el.getBoundingClientRect();
    const line = parseFloat(getComputedStyle(el).lineHeight);
    return { narrowed: c.width < strip.width * 0.6, inside: r.right <= c.right + 0.5, wrapped: r.height > line * 1.5 };
  });
  expect(fit).toEqual({ narrowed: true, inside: true, wrapped: true });
});
