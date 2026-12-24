import { expect, test, type Page, type Request } from "@playwright/test";
import { boardState, gateCards, holdStream, liveStream, pane, pinFonts, searchBox, searchFor, serveBoard, watchCsp } from "./board";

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

type Target =
  | { kind: "card"; id: string }
  | { kind: "run"; id: string; state: string }
  | { kind: "setting"; key: string }
  | { kind: "issue"; repo: string; number: number; label: string; url: string }
  | { kind: "pr"; repo: string; number: number; url: string; draft: boolean; author: string | null; title?: string };

const to = {
  card: (id: string): Target => ({ kind: "card", id }),
  run: (id: string, state = "active"): Target => ({ kind: "run", id, state }),
  setting: (key: string): Target => ({ kind: "setting", key }),
  issue: (n: number, repo = "acme/widgets"): Target => ({ kind: "issue", ...ref(n, repo) }),
  pr: (n: number, opts: { repo?: string; draft?: boolean; author?: string | null; title?: string } = {}): Target => {
    const repo = opts.repo ?? "acme/widgets";
    return {
      kind: "pr",
      repo,
      number: n,
      url: `https://github.com/${repo}/pull/${n}`,
      draft: opts.draft ?? false,
      author: opts.author === undefined ? "octocat" : opts.author,
      ...(opts.title !== undefined ? { title: opts.title } : {}),
    };
  },
};

function why(kind: string, actor: string, next: string, targets: Target[] = [], extra: Record<string, unknown> = {}) {
  return { kind, actor, hold: ["starts", "offerNext", "runStarts", "launching"].includes(kind) ? "none" : "enforced", next, targets, ...extra };
}

const capOf = (extra: Record<string, unknown> = {}) => ({
  flow: { used: 1, cap: 2, free: 1 },
  tickets: { used: 2, cap: 4, free: 2 },
  execution: { used: 2, cap: 4, free: 2 },
  room: 2,
  free: 1,
  heldBy: null,
  runningWorkers: 1,
  pendingLaunches: 0,
  watchers: 0,
  offers: 0,
  eligible: 2,
  runs: [],
  idleReleaseMinutes: 120,
  ...extra,
});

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
    active: 1,
    free: 1,
    running: [] as Array<ReturnType<typeof ref> & { thread: string | null; link: string | null }>,
    queue: [
      issue(1, { priority: "high", unblockedBy: [ref(9)], wait: why("offerNext", "planner", "the next flow pass offers it on a launch card while a slot stays free", [to.issue(1)]) }),
      issue(2, { wait: why("queued", "work", "the issues picked ahead of it take the free slots: widgets#1", [to.issue(1)]) }),
    ],
    blocked: [{ ...issue(4), blockers: [ref(5)], moreBlockers: false, external: false, wait: why("blocker", "work", "widgets#5 closes", [to.issue(5)]) }],
    skipped: [issue(7, { wait: why("skipped", "person", "its labels or blockers change, or a person launches it from Plan work", [to.issue(7)]) })],
    capacity: capOf(),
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

async function serveQueue(
  page: Page,
  f = flow(),
  cards: unknown[] = [],
  extra: Record<string, unknown> = {},
): Promise<{ posts: Request[]; usageWindows: string[]; flowReads: () => number; forcedReads: () => number }> {
  const base = { ...boardState(cards), flow: true, routing, ...extra };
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
  await tabs(page).getByRole("tab", { name: "Queue & graph, 2 ready in the flow queue" }).click();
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

test("moves only a newly taken flow slot, with no motion on a refresh, a freed slot or reduced motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.addInitScript(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...args) {
      if (this instanceof HTMLElement && this.matches(".qm-cell")) document.documentElement.dataset.slotMoves = `${document.documentElement.dataset.slotMoves ?? ""}${this.dataset.key} `;
      return animate.apply(this, args);
    };
  });
  const held = [8, 9].map((n) => ({ ...ref(n), thread: null, link: null }));
  const state = { ...flow(), running: held.slice(0, 1) };
  const { forcedReads } = await serveQueue(page, state);
  await page.goto("#queue");
  const cells = page.locator(".qm-cell");
  const moves = () => page.evaluate(() => document.documentElement.dataset.slotMoves?.trim() ?? "");
  const frames = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  await expect(cells).toHaveCount(1);
  await expect(page.locator(".ql-used")).toHaveText("1/2 1 free");
  expect(await moves()).toBe("");
  const set = async (used: number) => {
    state.running = held.slice(0, used);
    state.active = state.capacity.flow.used = used;
    state.free = state.capacity.flow.free = state.capacity.free = 2 - used;
    const before = forcedReads();
    await pane(page, "flow").getByRole("button", { name: "Refresh the flow queue from GitHub" }).click();
    await expect.poll(forcedReads).toBe(before + 1);
    await expect(cells).toHaveCount(used);
    await expect(page.locator(".qm-open")).toHaveCount(2 - used);
    await expect(page.locator(".ql-used")).toHaveText(used === 2 ? "2/2 full" : "1/2 1 free");
  };
  await set(2);
  await expect.poll(moves).toBe("acme/widgets#9");
  await set(2);
  await set(1);
  await frames();
  expect(await moves()).toBe("acme/widgets#9");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await set(2);
  await frames();
  expect(await moves()).toBe("acme/widgets#9");
});

test("slots show their issue titles and the selected title inspects the right issue", async ({ page, isMobile }) => {
  if (isMobile) await page.setViewportSize({ width: 320, height: 600 });
  const ids = [2, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14];
  const running = ids.map(n => ({ ...ref(n), thread: null, link: null }));
  const capacity = capOf({ flow: { used: 11, cap: 11, free: 0 }, free: 0, heldBy: "flow" });
  const graph = { nodes: ids.map(n => node(n)), edges: [], warnings: [] };
  await serveQueue(page, flow({ active: 11, free: 0, maxTickets: 11, running, capacity, graph, queue: [] }));
  await page.goto("#queue");
  const rack = page.getByRole("group", { name: "Tickets occupying flow slots" });
  await expect(rack.getByRole("button")).toHaveCount(ids.length);
  await expect(rack.locator(".qm-cell-t")).toHaveCount(ids.length);
  expect(await rack.locator(".qm-cell-t").evaluateAll(titles =>
    titles.every(el => el.clientHeight >= parseFloat(getComputedStyle(el).lineHeight)),
  )).toBe(true);
  for (const n of [2, 5]) {
    const cell = rack.getByRole("button", { name: new RegExp(`^Show acme/widgets#${n},`) });
    await expect(cell.getByText(`Widget issue ${n}`)).toBeInViewport({ ratio: 1 });
  }
  if (isMobile) {
    await page.emulateMedia({ reducedMotion: "reduce" });
    const more = lead(page).getByRole("button", { name: /^Show \d+ more slots? below$/ });
    await page.evaluate(() => document.fonts.ready);
    const below = () => rack.getByRole("button").evaluateAll(items => {
      const bottom = items[0]!.parentElement!.getBoundingClientRect().bottom;
      return items.filter(el => el.getBoundingClientRect().bottom > bottom + el.clientHeight * 0.2).length;
    });
    await expect(more).toHaveText(`${await below()} more`);
    await more.tap();
    await expect(rack.getByRole("button").last()).toBeInViewport({ ratio: 1 });
    await lead(page).getByRole("button", { name: /^Back to first slot/ }).tap();
    await expect(rack.getByRole("button").first()).toBeInViewport({ ratio: 1 });
    await page.setViewportSize({ width: 430, height: 844 });
    await expect(more).toHaveCount(0);
    await page.setViewportSize({ width: 320, height: 600 });
    await expect(more).toBeVisible();
    const hidden = await below();
    await expect(more).toHaveText(`${hidden} more`);
    await more.press("Enter");
    await expect(rack.getByRole("button").nth(ids.length - hidden)).toBeFocused();
    await lead(page).getByRole("button", { name: /^Back to first slot/ }).press("Enter");
    await expect(rack.getByRole("button").first()).toBeFocused();
  }
  const slot = rack.getByRole("button", { name: /^Show acme\/widgets#2,/ });
  await slot.click();
  await expect(slot).toHaveAttribute("aria-pressed", "true");
  const inspect = lead(page).getByRole("button", { name: "Widget issue 2", exact: true });
  await inspect.click();
  await expect(page.getByRole("dialog", { name: /Widget issue 2/ })).toBeVisible();
  await page.goBack();
  await expect(inspect).toBeFocused();
  expect(await rack.evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
});

test("counts every unnamed slot and lets the keyboard reach their summary", async ({ page, isMobile }) => {
  test.skip(!isMobile, "narrow flow rack");
  await page.setViewportSize({ width: 320, height: 600 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  const ids = [2, 5, 6, 7, 8, 9];
  const running = ids.map(n => ({ ...ref(n), thread: null, link: null }));
  const capacity = capOf({ flow: { used: 9, cap: 9, free: 0 }, free: 0, heldBy: "flow" });
  const graph = { nodes: ids.map(n => ({ ...node(n), title: `Resolve duplicate updates for widget ${n}` })), edges: [], warnings: [] };
  await serveQueue(page, flow({ active: 9, free: 0, maxTickets: 9, running, capacity, graph, queue: [] }));
  await page.goto("#queue");
  const rack = page.getByRole("group", { name: "Tickets occupying flow slots" });
  const summary = rack.getByText("3 more in use");
  await expect(rack.getByRole("button").last()).toBeInViewport({ ratio: 1 });
  await expect(summary).not.toBeInViewport({ ratio: 0.8 });
  await lead(page).getByRole("button", { name: "Show 3 more slots below" }).press("Enter");
  await expect(summary).toBeFocused();
  await expect(summary).toBeInViewport({ ratio: 1 });
  await lead(page).getByRole("button", { name: /^Back to first slot/ }).press("Enter");
  await expect(rack.getByRole("button").first()).toBeFocused();
});

test("scrolls a long rack to the slot it explains", async ({ page }) => {
  const used = 60;
  const picked = 130;
  const running = Array.from({ length: used }, (_, k) => ({ ...ref(101 + k), thread: null, link: null }));
  const blocked = [4, 5].map((n) => ({ ...issue(n), blockers: [ref(picked)], moreBlockers: false, external: false, wait: why("blocker", "work", `widgets#${picked} closes`, [to.issue(picked)]) }));
  const state = flow({ active: used, free: 0, maxTickets: used, running, blocked, capacity: capOf({ flow: { used, cap: used, free: 0 }, free: 0 }), graph: { nodes: [node(picked), node(4), node(5)], edges: [], warnings: [] } });
  await serveQueue(page, state);
  await page.goto("#queue");
  const tile = page.locator('.qm-cell[aria-pressed="true"]');
  await expect(tile).toHaveAttribute("data-key", `acme/widgets#${picked}`);
  const offCentre = () => tile.evaluate((el) => {
    const a = el.getBoundingClientRect();
    const b = el.parentElement!.getBoundingClientRect();
    return Math.abs(a.top + a.height / 2 - b.top - b.height / 2);
  });
  await expect.poll(offCentre).toBeLessThan(8);
  expect(await page.locator(".qm-cells").evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  const scrolled = await tile.evaluate(el => el.parentElement!.scrollTop = (el as HTMLElement).offsetTop);
  state.running.pop();
  await pane(page, "flow").getByRole("button", { name: "Refresh the flow queue from GitHub" }).click();
  await expect(page.locator(".qm-unnamed")).toHaveText("1 more in use");
  await expect(tile).toHaveAttribute("data-key", `acme/widgets#${picked}`);
  expect(await page.locator(".qm-cells").evaluate(el => el.scrollTop)).toBe(scrolled);
});

test("draws free slots at every width, with or without a ticket in the rack", async ({ page }) => {
  const state = flow({ running: [{ ...ref(8), thread: null, link: null }] });
  await serveQueue(page, state);
  await page.goto("#queue");
  await expect(page.locator(".qm-cell")).toBeVisible();
  await expect(page.locator(".qm-open")).toBeVisible();
  Object.assign(state, { running: [], active: 0, free: 2, capacity: capOf({ flow: { used: 0, cap: 2, free: 2 }, free: 2 }) });
  await pane(page, "flow").getByRole("button", { name: "Refresh the flow queue from GitHub" }).click();
  await expect(page.locator(".qm-cell")).toHaveCount(0);
  await expect(page.locator(".qm-open")).toHaveCount(2);
  await expect(page.locator(".qm-open").last()).toBeVisible();
});

test("lists the flow queue and refreshes it from GitHub", async ({ page }) => {
  const { flowReads, forcedReads } = await serveQueue(page);
  await page.goto("#queue");
  const p = pane(page, "flow");
  await expect(p.locator('[data-col="ready"] .fq-row')).toHaveCount(2);
  await expect(p.locator('[data-col="ready"] [data-part="slot"]')).toHaveText(["Offered next", "Queued"]);
  await expect(p.locator('[data-key="acme/widgets#1"] [data-part="why"]')).toHaveText("unblocked by #9");
  await expect(p.locator('[data-key="acme/widgets#1"] .fq-priority')).toHaveText("High priority");
  await expect(p.locator('[data-key="acme/widgets#1"] .fq-first')).toHaveText("Offered next");
  await expect(p.locator('[data-key="acme/widgets#4"] [data-part="wait"]')).toContainText("Waits until widgets#5 closes.");
  await expect(p.locator('[data-key="acme/widgets#4"] .fq-closure')).toHaveText("Must close first");
  await expect(page.locator('[data-pane="flow"] .pane-summary-text')).toHaveText("1 of 2 free");
  await expect(p.locator('[data-part="capacity"] .fq-cap-line')).toHaveText("1 of 2 flow slots free · launch: ask");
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

const PROGRESS = { total: 3, running: 1, blocked: 0, ready: 0, waiting: 1, skipped: 0, stalled: 0, done: 1 };

function epicRun(id: string, repo: string, state = "active", extra: Record<string, unknown> = {}) {
  const m = (n: number, status: string, why: string) => ({ ...ref(n, repo), id: `${repo}#${n}`, title: `${repo} issue ${n}`, status, why });
  return {
    id,
    target: { kind: "epic", epic: `${repo}#5` },
    slots: 1,
    state,
    startedAt: "",
    updatedAt: "",
    progress: PROGRESS,
    members: [m(4, "running", "A ticket is running"), m(6, "waiting", `Waits on ${repo.split("/")[1]}#4`), m(7, "done", "")],
    ...extra,
  };
}

const finished = { ...epicRun("d1", "acme/widgets", "done"), target: { kind: "lane", lane: "docs" }, progress: { ...PROGRESS, running: 0, waiting: 0, done: 3 } };

function twinRuns(runs: unknown[]) {
  return flow({
    graph: {
      nodes: [node(1, { ready: true, flowList: "queue" }), node(2, { ready: true, flowList: "queue" }), node(5, { title: "Search rework" }), { ...node(5), ...ref(5, "beta/widgets"), id: "beta/widgets#5", title: "Search rework" }],
      edges: [],
      warnings: [],
    },
    runs,
  });
}

async function serveRuns(page: Page, runs: unknown[]) {
  const base = { ...boardState(), flow: true, routing };
  const emit = await liveStream(page, base);
  const served = await serveQueue(page, twinRuns(runs));
  let now = twinRuns(runs);
  await page.route(/\/api\/flow(\?refresh=1)?$/, (route) => route.fulfill({ status: 200, json: now }));
  let rev = 1;
  const update = async (next: unknown[]) => {
    now = twinRuns(next);
    await emit({ ...base, rev: ++rev });
  };
  return { ...served, update, set: (next: unknown[]) => (now = twinRuns(next)) };
}

const runsPane = (page: Page) => pane(page, "runs");
const openRuns = (page: Page) => runsPane(page).getByRole("list", { name: "Open flow runs" });
const pastRuns = (page: Page) => runsPane(page).getByRole("list", { name: "Finished flow runs" });
const rowIds = (l: ReturnType<Page["locator"]>) => l.locator(":scope > .run-row").evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.run));

test.describe("Flow runs", () => {
  test("reaches open runs from Queue in one action and tells twin epics apart", async ({ page }) => {
    const { update } = await serveRuns(page, [finished, epicRun("e1", "acme/widgets"), epicRun("e2", "beta/widgets")]);
    await page.goto("#queue");
    await lead(page).getByRole("button", { name: "2 open runs, go to Flow runs" }).click();
    await expect(page.locator("#pane-runs-title")).toBeFocused();
    const first = openRuns(page).locator('[data-run="e1"]');
    await expect(first).toBeInViewport();
    expect(await rowIds(openRuns(page))).toEqual(["e1", "e2"]);
    await expect(first.locator(".run-t")).toHaveText("Epic acme/widgets#5 Search rework");
    await expect(openRuns(page).locator('[data-run="e2"] .run-t')).toHaveText("Epic beta/widgets#5 Search rework");
    await expect(first.locator('[data-part="next"]')).toHaveText("Next widgets#4 finishes.");
    await expect(first.getByRole("button", { name: "Pause flow run e1 for epic acme/widgets#5" })).toBeVisible();
    await expect(openRuns(page).getByRole("button", { name: "Pause flow run e2 for epic beta/widgets#5" })).toBeVisible();
    const fold = runsPane(page).getByRole("button", { name: /^History/ });
    await expect(fold).toHaveAttribute("aria-expanded", "false");
    await expect(fold).toContainText("1 finished");
    await expect(pastRuns(page)).toHaveCount(0);
    const below = await runsPane(page).evaluate((el) => {
      const open = el.querySelector('[data-part="open"]')!;
      const past = el.querySelector('[data-part="history"]')!;
      return !!(open.compareDocumentPosition(past) & Node.DOCUMENT_POSITION_FOLLOWING);
    });
    expect(below).toBe(true);
    await fold.click();
    expect(await rowIds(pastRuns(page))).toEqual(["d1"]);

    await first.getByRole("button", { name: "Show the issues of flow run e1 for epic acme/widgets#5" }).click();
    await page.locator("body").press("1");
    await expect(pane(page, "needs")).toBeVisible();
    await page.evaluate(() => {
      const seen: string[] = [];
      (window as unknown as { __focus: string[] }).__focus = seen;
      document.addEventListener("focusin", (e) => seen.push((e.target as HTMLElement).closest("[data-run]") ? "run" : "other"));
    });
    await page.locator("body").press("3");
    await expect(lead(page)).toBeFocused();
    await page.waitForTimeout(100);
    expect(await page.evaluate(() => (window as unknown as { __focus: string[] }).__focus)).not.toContain("run");

    await fold.click();
    await expect(fold).toHaveAttribute("aria-expanded", "false");
    await first.getByRole("button", { name: "Hide the issues of flow run e1 for epic acme/widgets#5" }).focus();
    await page.locator("body").press("1");
    await expect(pane(page, "needs")).toBeVisible();
    await update([finished, epicRun("e1", "acme/widgets", "done", { progress: { ...PROGRESS, running: 0, waiting: 0, done: 3 } }), epicRun("e2", "beta/widgets")]);
    await page.evaluate(() => (window as unknown as { __focus: string[] }).__focus.splice(0));
    await page.locator("body").press("3");
    await expect(lead(page)).toBeFocused();
    await expect(runsPane(page).getByRole("button", { name: /^History/ })).toHaveAttribute("aria-expanded", "true");
    await page.waitForTimeout(100);
    expect(await page.evaluate(() => (window as unknown as { __focus: string[] }).__focus)).not.toContain("run");
    await expect(lead(page)).toBeFocused();
  });

  test("shows a Jira map run's watcher and each child with its reason and Jira link, and pauses it", async ({ page }) => {
    const jira = (key: string) => `https://jira.acme.example/browse/${key}`;
    const kid = (key: string, status: string, why: string, extra: Record<string, unknown> = {}) => ({ site: "jira.acme.example", key, url: jira(key), title: `Ticket ${key}`, status, why, ...extra });
    const ticket = (key: string) => ({ label: key, thread: `th-${key}`, link: `https://t3.example/thread/th-${key}`, status: "running" });
    const map = {
      id: "run-7",
      target: { kind: "map", site: "jira.acme.example", key: "PROJ-1" },
      slots: 2,
      state: "active",
      startedAt: "",
      updatedAt: "",
      progress: { total: 3, running: 1, blocked: 0, ready: 0, waiting: 1, skipped: 1, stalled: 0, done: 0 },
      members: [],
      map: {
        url: jira("PROJ-1"),
        title: "Checkout revamp",
        watchers: [ticket("PROJ-1")],
        children: [kid("PROJ-2", "running", "A ticket is running", { ticket: ticket("PROJ-2") }), kid("PROJ-3", "waiting", "Waits on PROJ-2", { on: ["PROJ-2"] }), kid("PROJ-4", "skipped", "Its launch failed, so the run leaves it out: no project", { reason: "launchFailed" })],
      },
    };
    const { posts } = await serveRuns(page, [map]);
    await page.goto("#queue");
    const row = openRuns(page).locator('[data-run="run-7"]');
    await expect(row.locator(".run-t")).toHaveText("Jira map PROJ-1 Checkout revamp");
    await expect(row.getByRole("link", { name: "Open PROJ-1 in Jira" })).toHaveAttribute("href", jira("PROJ-1"));
    await expect(row.locator('[data-part="watcher"]')).toContainText("Watcher PROJ-1 running");
    await expect(row.getByRole("img", { name: "0 of 3 done · 1 running · 0 ready · 1 waiting · 1 skipped" })).toBeVisible();
    await row.getByRole("button", { name: "Show the children of flow run run-7 for Jira map PROJ-1" }).click();
    const list = runsPane(page).getByRole("list", { name: "Children of flow run run-7 for Jira map PROJ-1" });
    await expect(list.locator("li")).toHaveCount(3);
    await expect(list.locator('[data-issue="jira.acme.example/PROJ-3"] .why')).toHaveText("Waits on PROJ-2");
    await expect(list.locator('[data-issue="jira.acme.example/PROJ-4"] .why')).toHaveText("Its launch failed, so the run leaves it out: no project");
    await expect(list.getByRole("link", { name: "Open the ticket for PROJ-2" })).toHaveAttribute("href", "https://t3.example/thread/th-PROJ-2");
    await expect(list.getByRole("link", { name: "Open PROJ-4 in Jira" })).toHaveAttribute("href", jira("PROJ-4"));
    await row.getByRole("button", { name: "Pause flow run run-7 for Jira map PROJ-1" }).click();
    await expect.poll(() => posts.map((r) => new URL(r.url()).pathname)).toEqual(["/api/flow/runs/run-7/pause"]);
  });

  test("keeps a run selected with its issues open when it completes, and after Back", async ({ page }) => {
    const finish = (id: string, repo: string) => epicRun(id, repo, "done", { progress: { ...PROGRESS, running: 0, waiting: 0, done: 3 } });
    const { update } = await serveRuns(page, [finished, epicRun("e1", "acme/widgets"), epicRun("e2", "beta/widgets")]);
    await page.goto("#queue");
    await openRuns(page).getByRole("button", { name: "Show the issues of flow run e1 for epic acme/widgets#5" }).click();
    const hide = runsPane(page).getByRole("button", { name: "Hide the issues of flow run e1 for epic acme/widgets#5" });
    await expect(hide).toBeFocused();
    await update([finished, finish("e1", "acme/widgets"), epicRun("e2", "beta/widgets")]);
    await expect(pastRuns(page).locator('[data-run="e1"]')).toBeVisible();
    expect(await rowIds(openRuns(page))).toEqual(["e2"]);
    expect(await rowIds(pastRuns(page))).toEqual(["e1", "d1"]);
    await expect(runsPane(page).getByRole("button", { name: /^History/ })).toHaveAttribute("aria-expanded", "true");
    await expect(runsPane(page).getByRole("list", { name: "Issues of flow run e1 for epic acme/widgets#5" })).toBeVisible();
    await expect(hide).toBeFocused();
    await expect(hide).toBeInViewport();
    await expect(runsPane(page).getByRole("status")).toHaveText("Flow run e1 for epic acme/widgets#5 is done and moved to History.");

    await runsPane(page).getByRole("button", { name: /^History/ }).click();
    await openRuns(page).getByRole("button", { name: "Show the issues of flow run e2 for epic beta/widgets#5" }).click();
    const hide2 = runsPane(page).getByRole("button", { name: "Hide the issues of flow run e2 for epic beta/widgets#5" });
    await expect(hide2).toBeFocused();
    await page.goto("#dispatch");
    await expect(pane(page, "needs")).toBeVisible();
    await expect(runsPane(page)).toHaveCount(0);
    await update([finished, finish("e1", "acme/widgets"), finish("e2", "beta/widgets")]);
    await page.goBack();
    await expect(page).toHaveURL(/#queue$/);
    await expect(runsPane(page).getByRole("button", { name: /^History/ })).toHaveAttribute("aria-expanded", "true");
    expect(await rowIds(pastRuns(page))).toEqual(["e2", "e1", "d1"]);
    await expect(runsPane(page).getByRole("list", { name: "Issues of flow run e2 for epic beta/widgets#5" })).toBeVisible();
    await expect(hide2).toBeFocused();
  });

  test("cancels a run whose label cleanup only partly succeeds and retries it", async ({ page }) => {
    const live = [finished, epicRun("e1", "acme/widgets"), epicRun("e2", "beta/widgets")];
    const served = await serveRuns(page, live);
    const cancelled = (held: string[]) => [finished, epicRun("e1", "acme/widgets"), epicRun("e2", "beta/widgets", "cancelled", { held })];
    const calls: string[] = [];
    await page.route(/\/api\/flow\/runs\/e2\/cancel$/, (route) => {
      calls.push("cancel");
      const first = calls.length === 1;
      served.set(cancelled(first ? ["beta/widgets#6", ...Array.from({ length: 40 }, (_, k) => `beta/widgets#${100 + k}`)] : []));
      const optOut = first
        ? [
            { issue: "beta/widgets#7", status: "removed" },
            { issue: "beta/widgets#4", status: "refused", error: "A ticket is running" },
            { issue: "beta/widgets#6", status: "error", error: "Resource not accessible by integration" },
            ...Array.from({ length: 40 }, (_, k) => ({ issue: `beta/widgets#${100 + k}`, status: "error", error: "Resource not accessible by integration" })),
          ]
        : [{ issue: "beta/widgets#6", status: "removed" }];
      return route.fulfill({ status: 200, json: { run: { id: "e2", state: "cancelled" }, optOut } });
    });
    await page.goto("#queue");
    const said = "flow run e2 for epic beta/widgets#5";
    await openRuns(page).getByRole("button", { name: `Cancel ${said}` }).click();
    const confirm = runsPane(page).getByRole("group", { name: `Cancel ${said}?` });
    await expect(confirm).toContainText("1 running ticket carries on to the end, and cancelling leaves its issue as it is.");
    await expect(confirm).toContainText("If the run added the opt-in label to issues, it takes the label off the ones without a running ticket, so they leave the flow.");
    await expect(confirm.getByRole("button", { name: `Keep ${said}` })).toBeFocused();
    await confirm.getByRole("button", { name: `Cancel ${said}` }).click();

    const alert = runsPane(page).getByRole("alert");
    await expect(alert).toContainText(`Cancelled ${said}, but the opt-in label is still on beta/widgets#6, beta/widgets#100, beta/widgets#101 and 38 more: Resource not accessible by integration.`);
    expect(await rowIds(openRuns(page))).toEqual(["e1"]);
    const row = pastRuns(page).locator('[data-run="e2"]');
    await expect(row.locator('[data-part="cleanup"]')).toHaveText("cleanup The opt-in label is still on widgets#6, beta/widgets#100, beta/widgets#101 and 38 more, so they stay out of the picks.");
    await expect(runsPane(page).getByRole("button", { name: /^History/ })).toContainText("2 finished, 1 with label cleanup pending");
    await expect(row.getByRole("button", { name: `Show the issues of ${said}` })).toBeFocused();
    await lead(page).evaluate((el) => el.scrollIntoView());
    await lead(page).getByRole("button", { name: "1 open run, go to Flow runs" }).click();
    await expect(openRuns(page).locator('[data-run="e1"]')).toBeInViewport();
    await row.getByRole("button", { name: `Show the issues of ${said}` }).focus();
    await alert.getByRole("button", { name: "Close" }).click();
    await expect(row.getByRole("button", { name: `Show the issues of ${said}` })).toBeFocused();

    await row.getByRole("button", { name: `Retry removing the opt-in label for ${said}` }).click();
    await expect.poll(() => calls.length).toBe(2);
    await expect(row.locator('[data-part="cleanup"]')).toHaveCount(0);
    await expect(row.getByRole("button", { name: /^Retry removing/ })).toHaveCount(0);
    await expect(row.getByRole("button", { name: `Show the issues of ${said}` })).toBeFocused();
    await expect(runsPane(page).getByRole("button", { name: /^History/ })).toContainText("2 finished");
    expect(await rowIds(pastRuns(page))).toEqual(["e2", "d1"]);
  });
});

test.describe("Flow run member waits", () => {
  const m = (n: number, status: string, extra: Record<string, unknown> = {}) => ({ ...ref(n), id: `acme/widgets#${n}`, title: `Widget issue ${n}`, status, why: "", ...extra });
  const tk = (n: number, thread: string) => ({ ...ref(n), thread, link: `https://t3.example/thread/${thread}` });
  const runs = [
    {
      id: "e1",
      target: { kind: "epic", epic: "acme/widgets#5" },
      slots: 2,
      state: "active",
      startedAt: "",
      updatedAt: "",
      progress: { total: 5, running: 1, blocked: 1, ready: 1, waiting: 1, skipped: 0, stalled: 1, done: 0 },
      nested: [{ ...ref(8), id: "acme/widgets#8", title: "Nested epic" }],
      members: [m(4, "running"), m(9, "running"), m(1, "ready"), m(10, "waiting", { on: ["widgets#8"] }), m(7, "stalled")],
    },
    { id: "p1", target: { kind: "lane", lane: "docs" }, slots: 1, state: "paused", startedAt: "", updatedAt: "", progress: { total: 1, running: 0, blocked: 0, ready: 1, waiting: 0, skipped: 0, stalled: 0, done: 0 }, members: [m(2, "ready")] },
  ];
  const view = () =>
    flow({
      free: 0,
      running: [tk(5, "th-epic"), tk(4, "th-4"), tk(9, "th-9")],
      queue: [{ ...issue(1), wait: why("runSlot", "work", "one of the run's tickets finishes: run e1 uses 2 of its 2 slots", [to.run("e1")]) }, issue(2)],
      blocked: [{ ...issue(10), blockers: [ref(8)], moreBlockers: false, external: false }],
      graph: { nodes: [node(5, { title: "Search rework" }), node(8, { title: "Nested epic", parent: "acme/widgets#5" })], edges: [], warnings: [] },
      runs,
    });
  const cards = () => {
    const [base] = gateCards(1);
    return [
      { ...base, id: "b7", label: "widgets#4", ticket: "th-4", text: "Which schema should widgets#4 keep?", options: ["old", "new"] },
      { ...base, id: "w1", label: "widgets#5", ticket: "th-epic", text: "Watcher check-in?", options: ["ok"] },
      { ...base, id: "o3", kind: "report", label: "widgets#7", ticket: null, openIssue: { issue: "acme/widgets#7", ticket: "th-7" }, text: "acme/widgets#7 is still open", options: ["closed it", "launch again"] },
    ];
  };

  test("opens the exact reply from a run and returns to it without pausing or answering", async ({ page, isMobile }) => {
    const one = {
      ...runs[0],
      members: [m(4, "running")],
      progress: { ...PROGRESS, running: 0, waiting: 0, blocked: 1, done: 0, total: 1 },
    };
    const writes: string[] = [];
    page.on("request", r => { if (r.method() !== "GET") writes.push(new URL(r.url()).pathname); });
    await serveQueue(page, flow({ runs: [one], running: [tk(4, "th-4")] }), cards());
    await page.goto("#queue");
    const row = openRuns(page).locator('[data-run="e1"]');
    const link = row.getByRole("button", { name: "View the decision for widgets#4 in Needs you" });
    await expect(link).toHaveAttribute("data-ask", "b7");
    await expect(row.locator('[data-part="need"]')).toContainText("Reply due");
    expect((await link.boundingBox())?.height).toBeGreaterThanOrEqual(isMobile ? 44 : 24);
    if (isMobile) await link.tap();
    else await link.click();
    await expect(pane(page, "needs").locator('article.nc[data-card="b7"]')).toBeFocused();
    await page.goBack();
    await expect(link).toBeFocused();
    await row.locator('[data-act="members"]').click();
    await expect(row.locator(".run-need .ask-link")).toHaveCount(0);
    await expect(row.locator('.run-mem [data-ask="b7"]')).toBeVisible();
    expect(writes).toEqual([]);
  });

  test("names why each member waits and links the existing decision, issue, ticket or Resume", async ({ page }) => {
    const posts: string[] = [];
    page.on("request", (r) => {
      if (r.method() !== "GET") posts.push(new URL(r.url()).pathname);
    });
    await serveQueue(page, view(), cards(), { capacity: { ...boardState().capacity, slotsFree: 0, activeWorkFree: 0 } });
    await page.goto("#queue");
    const said = "flow run e1 for epic widgets#5";
    await openRuns(page).getByRole("button", { name: `Show the issues of ${said}` }).click();
    const list = runsPane(page).getByRole("list", { name: `Issues of ${said}` });
    const row = (n: number) => list.locator(`[data-issue="acme/widgets#${n}"]`);

    await expect(row(4)).toHaveAttribute("data-wait", "person");
    await expect(row(4).locator(".run-wait")).toHaveText("Needs you Its ticket waits on you: View decision b7");
    await expect(row(9)).not.toHaveAttribute("data-wait", /./);
    await expect(row(9).getByRole("button", { name: /View the/ })).toHaveCount(0);

    await expect(row(1)).toHaveAttribute("data-wait", "slot");
    await expect(row(1).locator(".run-wait")).toHaveText("Slot Waits until one of the run's tickets finishes: run e1 uses 2 of its 2 slots. Running now: widgets#4 and widgets#9.");
    await expect(row(1).getByRole("link", { name: "Open the ticket for widgets#9" })).toHaveAttribute("href", "https://t3.example/thread/th-9");

    await expect(row(10)).toHaveAttribute("data-wait", "dependency");
    await expect(row(10).locator(".run-wait")).toHaveText("Held Waits on widgets#8. widgets#8 is a nested epic of this run, and the epic's watcher widgets#5 closes it once its sub-issues are done.");
    await expect(row(10).locator(".run-wait a").first()).toHaveAttribute("href", "https://github.com/acme/widgets/issues/8");
    await expect(row(10).getByRole("link", { name: "Open the ticket for widgets#5" })).toHaveAttribute("href", "https://t3.example/thread/th-epic");
    await expect(list.locator('[data-ask="w1"]')).toHaveCount(0);

    await expect(row(7)).toHaveAttribute("data-wait", "stalled");
    await expect(row(7).getByRole("button", { name: "View the report for widgets#7 in Needs you" })).toBeVisible();

    await openRuns(page).getByRole("button", { name: "Show the issues of flow run p1 for lane docs" }).click();
    const paused = runsPane(page).getByRole("list", { name: "Issues of flow run p1 for lane docs" }).locator('[data-issue="acme/widgets#2"]');
    await expect(paused).toHaveAttribute("data-wait", "paused");
    await paused.getByRole("button", { name: "Go to Resume for flow run p1 for lane docs" }).click();
    await expect(openRuns(page).getByRole("button", { name: "Resume flow run p1 for lane docs" })).toBeFocused();

    const ask = row(4).getByRole("button", { name: "View the decision for widgets#4 in Needs you" });
    await ask.click();
    await expect(page).toHaveURL(/#dispatch$/);
    await expect(pane(page, "needs").locator('article.nc[data-card="b7"]')).toBeFocused();
    await expect(pane(page, "needs").locator("article.nc, .nc-jump")).toHaveCount(3);
    await page.goBack();
    await expect(page).toHaveURL(/#queue$/);
    await expect(ask).toBeFocused();

    await row(7).getByRole("button", { name: "View the report for widgets#7 in Needs you" }).click();
    await expect(pane(page, "needs").locator('article.nc[data-card="o3"]')).toBeFocused();
    expect(posts).toEqual([]);
  });
});

test("starts a DAG triage", async ({ page }) => {
  const { posts } = await serveQueue(page);
  await page.goto("#queue");
  await pane(page, "graph").getByRole("button", { name: "Triage DAG" }).click();
  await expect.poll(() => posts.map((r) => new URL(r.url()).pathname)).toEqual(["/api/flow/triage"]);
  await expect(pane(page, "graph").getByRole("region", { name: "DAG triage proposals" })).toContainText("Triaging DAG (3 open issues)...");
});

test("opens launch routing from the popover with named members and its charts", async ({ page, isMobile }) => {
  const { usageWindows } = await serveQueue(page);
  await holdStream(page, { ...boardState([]), flow: true, routing });
  await page.goto("");
  const btn = page.getByRole("button", { name: /^Launch routing/ });
  await expect(btn).toHaveText(/Claude Max 67%/);
  if (isMobile) await btn.tap();
  else await btn.hover();
  const pop = page.getByRole("group", { name: "Launch routing" });
  await expect(pop).toContainText("Claude Pro · limited · 33%");
  const panel = pop.getByRole("link", { name: "Launch routing panel in Queue" });
  if (isMobile) await panel.tap();
  else await panel.click();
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

const LONG =
  "Reconcile the customer identity provider integration retries with the regional failover runbook before the quarterly audit window closes for every tenant";

function rollup(n: number) {
  return {
    id: `run-${n}`,
    name: `Initiative ${n} ${LONG}`,
    kind: "epic_run",
    repo: "acme/widgets",
    runId: `run-${n}`,
    epicId: null,
    progress: { done: 0, total: 3, running: 0, blocked: 1, failed: 0, needsYou: 0, idle: 0, paused: 0, waiting: 1, ready: 0, skipped: 0, graphWaiting: [], graphReady: [], graphDone: [], graphSkipped: [] },
    slots: { used: 0, activeWork: 0, activeWorkers: 0, includesWatcher: false },
    health: { state: "idle", reason: "" },
  };
}

function run(id: string, state: string, n: number) {
  return {
    id,
    target: { kind: "lane", lane: `lane-${n}` },
    slots: 1,
    state,
    startedAt: "",
    updatedAt: "",
    progress: { total: 4, running: 1, blocked: 2, ready: 0, waiting: 1, skipped: 0, stalled: 0, done: 0 },
    members: [],
  };
}

const FULL = "a flow ticket finishes or is paused: 3 of 3 flow slots are in use";

function busy({ ready = 2, blocked = 19, groups = 22, open = 3, offered = false, extra = {} }: { ready?: number; blocked?: number; groups?: number; open?: number; offered?: boolean; extra?: Record<string, unknown> } = {}) {
  const at = (n: number) => `run-${(n % Math.max(groups, 1)) + 1}`;
  const off = (extra as { launch?: string }).launch === "off";
  const waitOf = (n: number) =>
    off
      ? why("manual", "person", "a person launches it from Plan work: flow.launch is off, so nothing starts on its own", [to.setting("flow.launch")])
      : offered && n === 1
        ? why("offered", "person", "a person answers launch card a5: it holds a free flow slot", [to.card("a5")])
        : offered
          ? why("queued", "person", "a person answers launch card a5, which holds the free flow slots", [to.card("a5")])
          : why("flowFull", "work", FULL, [to.setting("flow.maxTickets")]);
  const queue = Array.from({ length: ready }, (_, k) => issue(1 + k, { title: `${LONG} ${1 + k}`, wait: waitOf(1 + k) }));
  const held = Array.from({ length: blocked }, (_, k) => ({
    ...issue(100 + k, { title: `${LONG} ${100 + k}` }),
    blockers: [ref(5), ref(6)],
    moreBlockers: false,
    external: false,
    wait: why("blocker", "work", "widgets#5, widgets#6 close", [to.issue(5), to.issue(6)]),
  }));
  const nodes = [
    ...queue.map((i) => node(i.number, { title: i.title, ready: true, flowList: "queue", initiativeId: at(i.number) })),
    ...held.map((i) => node(i.number, { title: i.title, flowList: "blocked", blockedBy: ["acme/widgets#5"], initiativeId: at(i.number) })),
    node(5, { title: `${LONG} bottleneck`, unlocks: held.map((i) => `acme/widgets#${i.number}`), initiativeId: at(5) }),
    node(6, { initiativeId: at(6) }),
  ];
  return flow({
    free: 0,
    maxTickets: 3,
    active: 3,
    capacity: capOf({ flow: { used: 3, cap: 3, free: 0 }, free: 0, heldBy: "flow", offers: offered ? 1 : 0 }),
    queue,
    blocked: held,
    skipped: [],
    graph: { nodes, edges: [], warnings: [] },
    initiatives: Array.from({ length: groups }, (_, k) => rollup(k + 1)),
    topBottleneck: { issueId: "acme/widgets#5", initiativeId: "run-1", directCount: blocked, directIssues: [], transitiveCount: blocked, transitiveIssues: [], crossScopeIssues: [] },
    runs: [...Array.from({ length: open }, (_, k) => run(`r${k + 1}`, k ? "active" : "paused", k + 1)), ...Array.from({ length: 10 }, (_, k) => run(`d${k + 1}`, "done", k + 10))],
    ...extra,
  });
}

const lead = (page: Page) => page.locator("main [data-lead]");

const offer = (n: number, id = "a5") => ({ ...gateCards(1)[0], id, kind: "flow", label: `widgets#${n}`, flow: { repo: "acme/widgets", number: n }, text: `Launch widgets#${n}?`, options: ["launch", "skip"] });

async function inView(page: Page, name: string, l: ReturnType<Page["locator"]>) {
  await expect(l, name).toBeVisible();
  const box = await l.boundingBox();
  const vp = page.viewportSize()!;
  expect(box, name).not.toBeNull();
  expect(box!.y, `${name} top`).toBeGreaterThanOrEqual(0);
  expect(box!.y + box!.height, `${name} bottom`).toBeLessThanOrEqual(vp.height);
  expect(box!.x, `${name} left`).toBeGreaterThanOrEqual(0);
  expect(box!.x + box!.width, `${name} right`).toBeLessThanOrEqual(vp.width + 0.5);
  return box!;
}

async function landing(page: Page) {
  const l = lead(page);
  return {
    outcome: await inView(page, "outcome", l.locator('[data-part="outcome"]')),
    waiting: await inView(page, "waiting count", l.getByRole("button", { name: /waiting on other work/ })),
    runs: await inView(page, "open run count", l.getByRole("button", { name: /open runs?, go to Flow runs/ })),
    plan: await inView(page, "planning entry", l.getByRole("button", { name: /^Plan work/ })),
  };
}

const SIZES = [
  { width: 390, height: 844, touch: true },
  { width: 820, height: 1180, touch: true },
  { width: 1024, height: 768, touch: true },
  { width: 1440, height: 900, touch: false },
] as const;

for (const size of SIZES) {
  test.describe(`Queue landing at ${size.width} by ${size.height}`, () => {
    test.use({ viewport: { width: size.width, height: size.height }, hasTouch: size.touch, isMobile: size.touch });

    test("shows the next item, waiting and run counts and Plan work without scrolling", async ({ page }, testInfo) => {
      test.skip(testInfo.project.name !== "desktop", "sets its own viewport and touch");
      await pinFonts(page);
      await serveQueue(page, busy({ offered: true }), [offer(1)]);
      await page.goto("#queue");
      const l = lead(page);
      await expect(l.locator(".ql-item")).toContainText(`widgets#1${LONG} 1`);
      await expect(l.locator('[data-part="outcome"]')).toHaveText("Offered a free slot. Answer its launch card in Needs you.");
      await inView(page, "launch card jump", l.getByRole("button", { name: "Answer in Needs you: launch card a5" }));
      await expect(l.getByRole("button", { name: /waiting on other work/ })).toHaveText("19 waiting on other work");
      await expect(l.getByRole("button", { name: /go to Flow runs/ })).toHaveText("3 open runs");
      const first = await landing(page);
      const tall = await page.locator(".stack").evaluate((el) => el.scrollHeight > el.clientHeight);
      expect(tall).toBe(true);

      await serveQueue(page, busy({ blocked: 80, groups: 60, offered: true }), [offer(1)]);
      await page.reload();
      await expect(l.getByRole("button", { name: /waiting on other work/ })).toHaveText("80 waiting on other work");
      const more = await landing(page);
      for (const k of ["outcome", "waiting", "runs", "plan"] as const) expect(more[k].y, k).toBeCloseTo(first[k].y, 0);
    });

    test("says why nothing can start while every issue waits and runs are open", async ({ page }, testInfo) => {
      test.skip(testInfo.project.name !== "desktop", "sets its own viewport and touch");
      await pinFonts(page);
      await serveQueue(page, busy({ ready: 0 }));
      await page.goto("#queue");
      const l = lead(page);
      await expect(l.locator('[data-part="outcome"]')).toHaveText("No issues ready: 19 issues wait on other work, and 3 runs are open.");
      await expect(l.getByRole("button", { name: "Top bottleneck widgets#5: inspect it" })).toBeVisible();
      await landing(page);
      await l.getByRole("button", { name: /waiting on other work/ }).click();
      const head = pane(page, "flow").getByRole("button", { name: /^Waiting on other work/ });
      await expect(head).toBeFocused();
      await expect(head).toHaveAttribute("aria-expanded", "true");
      await expect(head).toBeInViewport();
      await l.evaluate((el) => el.scrollIntoView());
      await l.getByRole("button", { name: /go to Flow runs/ }).click();
      await expect(page.locator("#pane-runs-title")).toBeFocused();
      await expect(page.locator("#pane-runs-title")).toBeInViewport();
    });
  });
}

const outsideWaits = () => {
  const outside = Array.from({ length: 6 }, (_, k) => ({
    ...issue(100 + k),
    blockers: [ref(40 + k, "acme/gadgets")],
    moreBlockers: false,
    external: true,
    wait: why("external", "outside", `gadgets#${40 + k} closes`, [to.issue(40 + k, "acme/gadgets")]),
  }));
  const plugin = ref(103, "acme/gadgets-plugins");
  const behind = {
    ...issue(106),
    blockers: [plugin],
    moreBlockers: false,
    external: false,
    wait: why("blocker", "work", "gadgets-plugins#103 closes", [to.issue(103, "acme/gadgets-plugins")]),
  };
  return busy({
    ready: 0,
    open: 2,
    groups: 0,
    extra: {
      blocked: [...outside, behind],
      graph: { nodes: [node(103, { ...plugin, id: "acme/gadgets-plugins#103", unlocks: ["acme/widgets#106"] }), node(106, { flowList: "blocked", blockedBy: ["acme/gadgets-plugins#103"] })], edges: [], warnings: [] },
      topBottleneck: { issueId: "acme/gadgets-plugins#103", initiativeId: "", directCount: 1, directIssues: ["acme/widgets#106"], transitiveCount: 1, transitiveIssues: ["acme/widgets#106"], crossScopeIssues: [] },
    },
  });
};

const textLines = (l: ReturnType<Page["locator"]>) =>
  l.evaluate((el) => {
    const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    const rects: DOMRect[] = [];
    while (walk.nextNode()) {
      const range = document.createRange();
      range.selectNodeContents(walk.currentNode);
      rects.push(...[...range.getClientRects()].filter((r) => r.width > 0));
    }
    let lines = 0;
    let bottom = -Infinity;
    for (const r of rects.sort((a, b) => a.top - b.top)) {
      if (r.top + r.height / 2 > bottom) lines++;
      bottom = Math.max(bottom, r.bottom);
    }
    return lines;
  });

for (const { width, ownRow } of [
  { width: 360, ownRow: true },
  { width: 390, ownRow: true },
  { width: 412, ownRow: true },
  { width: 820, ownRow: false },
]) {
  test.describe(`Queue counts beside a long Inspect label at ${width}`, () => {
    test.use({ viewport: { width, height: 844 }, hasTouch: true, isMobile: true });

    test(`keeps each count on one line with the actions ${ownRow ? "on their own row" : "beside them"}`, async ({ page }, testInfo) => {
      test.skip(testInfo.project.name !== "desktop", "sets its own viewport and touch");
      await pinFonts(page);
      await serveQueue(page, outsideWaits());
      await page.goto("#queue");
      const l = lead(page);
      await expect(l.locator('[data-part="hold"]')).toHaveText("6 wait on outside work, 1 on another issue.");
      const blocked = l.getByRole("button", { name: /waiting on other work/ });
      const runs = l.getByRole("button", { name: /go to Flow runs/ });
      const inspect = l.getByRole("button", { name: /Top bottleneck gadgets-plugins#103: inspect it$/ });
      await expect(blocked).toHaveText("7 waiting on other work");
      await expect(runs).toHaveText("2 open runs");
      await expect(inspect).toHaveText("Inspect gadgets-plugins#103 · holds up widgets#106");
      expect(await textLines(blocked), "blocked count lines").toBe(1);
      expect(await textLines(runs), "run count lines").toBe(1);

      const controls = {
        blocked,
        runs,
        inspect,
        dependencies: l.getByRole("button", { name: /^Dependencies/ }),
        routing: l.getByRole("button", { name: /^Routing/ }),
      };
      for (const [name, control] of Object.entries(controls)) {
        const box = await inView(page, name, control);
        expect(box.height, `${name} touch height`).toBeGreaterThanOrEqual(44);
        await control.click({ trial: true });
        expect(await control.evaluate((el) => el.scrollWidth - el.clientWidth), `${name} clipped`).toBeLessThanOrEqual(0);
      }
      const counts = (await l.locator(".ql-stats").boundingBox())!;
      const actions = (await l.locator(".ql-plan").boundingBox())!;
      if (ownRow) expect(actions.y).toBeGreaterThanOrEqual(counts.y + counts.height);
      else expect(actions.x).toBeGreaterThanOrEqual(counts.x + counts.width);
      for (const box of [page.locator("html"), page.locator(".stack")]) {
        expect(await box.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
      }
    });
  });
}

test("lands keyboard entry on the summary at the top of Queue", async ({ page }) => {
  await serveQueue(page, busy());
  await page.goto("#dispatch");
  await expect(page.locator('[data-pane="needs"]')).toBeVisible();
  for (const keys of [["3"], ["g", "q"]]) {
    await page.locator("body").press("1");
    await expect(page.locator('[data-pane="needs"]')).toBeVisible();
    for (const k of keys) await page.locator("body").press(k);
    await expect(lead(page)).toBeFocused();
    expect(await page.locator(".stack").evaluate((el) => el.scrollTop)).toBe(0);
  }
  await page.goto("#queue");
  await page.reload();
  await expect(lead(page)).toBeVisible();
  expect(await page.locator(".stack").evaluate((el) => el.scrollTop)).toBe(0);
});

test("opens the planner from Plan work, and Back returns to it", async ({ page }) => {
  await serveQueue(page, busy());
  await page.goto("#queue");
  const plan = lead(page).getByRole("button", { name: /^Plan work/ });
  await plan.click();
  const drawer = page.getByRole("dialog", { name: "Plan work" });
  await expect(drawer).toBeVisible();
  await page.goBack();
  await expect(drawer).toHaveCount(0);
  await expect(page).toHaveURL(/#queue$/);
  await expect(plan).toBeFocused();
});

test("jumps from an offered next item to its launch card in Needs you", async ({ page }) => {
  await serveQueue(page, busy({ offered: true }), [offer(1)]);
  await page.goto("#queue");
  const l = lead(page);
  await expect(l.locator('[data-part="outcome"]')).toHaveText("Offered a free slot. Answer its launch card in Needs you.");
  const answer = l.getByRole("button", { name: "Answer in Needs you: launch card a5" });
  await answer.click();
  await expect(page).toHaveURL(/#dispatch$/);
  await expect(pane(page, "needs").locator('article.nc[data-card="a5"]')).toBeFocused();
  await page.goBack();
  await expect(page).toHaveURL(/#queue$/);
  await expect(answer).toBeFocused();
});

test("returns through a chained jump on Dispatch before it returns to Queue, after Forward too", async ({ page, isMobile }) => {
  test.skip(isMobile, "Issues in progress sits beside Needs you on the desktop workbench");
  const gate = { ...gateCards(1)[0], id: "c1", label: "widgets#13", ticket: "th-widgets-13", text: "Merge https://github.com/acme/widgets/pull/82 at d4db97c?" };
  const at = new Date().toISOString();
  const tree = [{ thread: "th-widgets-13", label: "widgets#13", issue: "acme/widgets#13", repo: "acme/widgets", title: "Widgets ticket 13", status: "idle", done: false, workers: [], upAt: at, lastProgressAt: at, activeSlots: 1 }];
  await serveQueue(page, busy({ offered: true }), [offer(1), gate], { tree });
  await page.goto("#queue");
  const answer = lead(page).getByRole("button", { name: "Answer in Needs you: launch card a5" });
  await answer.click();
  await expect(pane(page, "needs").locator('article.nc[data-card="a5"]')).toBeFocused();
  const view = pane(page, "issues").getByRole("button", { name: "View the decision for widgets#13 in Needs you" });
  await view.click();
  await expect(pane(page, "needs").locator('article.nc[data-card="c1"]')).toBeFocused();
  await page.goBack();
  await expect(page).toHaveURL(/#dispatch$/);
  await expect(view).toBeFocused();
  await page.goForward();
  await page.goBack();
  await expect(view).toBeFocused();
  await page.goBack();
  await expect(page).toHaveURL(/#queue$/);
  await expect(answer).toBeFocused();
});

test("puts focus on the summary when Back returns after the offer is gone", async ({ page }) => {
  await serveQueue(page, busy({ offered: true }), [offer(1)]);
  await page.goto("#queue");
  await lead(page).getByRole("button", { name: "Answer in Needs you: launch card a5" }).click();
  await expect(pane(page, "needs").locator('article.nc[data-card="a5"]')).toBeFocused();
  await searchFor(page, "every tenant 2");
  await page.goBack();
  await expect(page).toHaveURL(/#queue$/);
  const l = lead(page);
  await expect(l.locator(".ql-item")).toHaveAttribute("data-key", "acme/widgets#2");
  await expect(l.getByRole("button", { name: /Answer in Needs you/ })).toHaveCount(0);
  await expect(l).toBeFocused();
});

test("says so when the filter hides the offered launch card", async ({ page, isMobile }) => {
  await serveQueue(page, busy({ offered: true }), [offer(1)]);
  await page.goto("#queue");
  await searchFor(page, "quarterly audit");
  const l = lead(page);
  await expect(l.getByRole("button", { name: /waiting on other work/ })).toHaveText("19/19 waiting on other work");
  await expect(l.locator('[data-part="outcome"]')).toHaveText("Offered a free slot. Answer its launch card in Needs you.");
  await l.getByRole("button", { name: "Answer in Needs you: launch card a5" }).click();
  await expect(page).toHaveURL(/#queue$/);
  await expect(page.getByRole("button", { name: isMobile ? "Search and filters, 1 on" : /^Clear filters/ })).toBeFocused();
  await expect(page.getByText("The filter hides the decision for widgets#1 in Needs you. Clear the filter to answer it.")).toBeAttached();
});

test("offers Retry on a stale read and says launch is off", async ({ page }) => {
  await serveQueue(page, busy({ extra: { stale: true, launch: "off" } }));
  await page.goto("#queue");
  const l = lead(page);
  await expect(l.locator('[data-part="outcome"]')).toHaveText("Auto-launch off. Start from Plan work.");
  await expect(l.locator('[data-part="stale"]')).toHaveText("GitHub read failed. Showing the last queue.");
  await expect(l.getByRole("button", { name: "Retry" })).toBeVisible();
});

test("opens dependencies and routing on demand", async ({ page, isMobile }) => {
  await serveQueue(page, busy());
  if (!isMobile) await page.setViewportSize({ width: 1000, height: 800 });
  await page.goto("#queue");
  const l = lead(page);
  await l.getByRole("button", { name: "Dependencies: go to the Dependency graph" }).click();
  await expect(page.locator("#pane-graph-title")).toBeFocused();
  await l.evaluate((el) => el.scrollIntoView());
  await l.getByRole("button", { name: "Routing: go to Launch routing" }).click();
  await expect(page.getByRole("heading", { name: "Launch routing" })).toBeFocused();
  await expect(pane(page, "routing").getByRole("button", { name: "Hide launch routing" })).toBeVisible();
});

test("opens the tickets behind the flow limit and keeps shared settings in one place", async ({ page }) => {
  const running = [
    { ...ref(9), thread: "thread9", link: "https://example.org/ticket/9" },
    { ...ref(10), thread: null, link: null },
  ];
  await serveQueue(page, busy({ ready: 3, extra: { running } }));
  await page.goto("#queue");
  const flow = pane(page, "flow");
  await expect(flow.locator('[data-setting="flow.maxTickets"]')).toHaveCount(1);
  await expect(lead(page).locator(".ql-stat")).toHaveText(["19 waiting on other work", "3 open runs"]);
  await expect(flow.locator(".fq-cap-line")).toBeHidden();
  const limits = flow.locator(".fq-limits summary");
  await expect(limits).toHaveText("Tickets and limits");
  await limits.click();
  await expect(flow.locator(".fq-cap-line")).toBeVisible();
  await expect(flow.getByText("Flow 3/3 · Tickets 2/4 · Slots 2/4")).toBeVisible();
  await expect(flow.locator(".fq-limit-data")).toContainText("3 ready · 19 blocked");
  const tickets = flow.getByRole("list", { name: "In flow slots" });
  await expect(tickets.getByRole("link", { name: "Open thread acme/widgets#9" })).toHaveAttribute("href", running[0]!.link!);
  await expect(tickets.getByRole("link", { name: /Open issue acme.*10/ })).toHaveAttribute("href", running[1]!.url);
  await page.keyboard.press("Enter");
  await expect(tickets).toBeHidden();
});

test("says what frees a full flow's slots and why other open tickets take none", async ({ page }) => {
  const slot = (n: number, uncounted?: string) => ({ ...ref(n), thread: `thread${n}`, link: `https://example.org/ticket/${n}`, ...(uncounted ? { uncounted } : {}) });
  const running = [slot(9), slot(10), slot(11, "idle"), slot(12, "paused"), slot(13, "watchesRun"), slot(14, "notInFlow")];
  const full = (idleReleaseMinutes: number) => capOf({ flow: { used: 2, cap: 2, free: 0 }, free: 0, heldBy: "flow", eligible: 0, idleReleaseMinutes });
  const state = flow({ active: 2, free: 0, running, queue: [], blocked: [], skipped: [], capacity: full(90) });
  await serveQueue(page, state);
  await page.goto("#queue");
  const note = lead(page).locator(".qm-note");
  await expect(note).toBeInViewport();
  await expect(note).toHaveText(
    "A slot frees when a flow ticket finishes, is paused or stays idle for 90 minutes. 4 open tickets take no slot: 1 idle past the limit, 1 paused, 1 watching a run, 1 not in the flow.",
  );
  const p = pane(page, "flow");
  await expect(p.locator(".fq-folded-bar")).toContainText("Nothing waiting");
  await expect(p.locator('[data-col="ready"]')).toHaveCount(0);
  await p.locator(".fq-limits summary").click();
  await expect(p.getByRole("list", { name: "In flow slots" }).getByRole("listitem")).toHaveText(["acme/widgets#9", "acme/widgets#10"]);
  await expect(p.getByRole("list", { name: "Take no flow slot" }).getByRole("listitem")).toHaveText([
    "acme/widgets#11 idle past the limit",
    "acme/widgets#12 paused",
    "acme/widgets#13 watching a run",
    "acme/widgets#14 not in the flow",
  ]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  state.capacity = full(0);
  await p.getByRole("button", { name: "Refresh the flow queue from GitHub" }).click();
  await expect(note).toContainText("A slot frees when a flow ticket finishes or is paused.");
  await expect(p.locator(".fq-limit-data")).not.toContainText("idle for");
});

test("shows how to begin on an empty board", async ({ page }) => {
  await serveQueue(page, flow({ queue: [], blocked: [], skipped: [], runs: [], graph: { nodes: [], edges: [], warnings: [] } }));
  await page.goto("#queue");
  const l = lead(page);
  await expect(l.locator('[data-part="outcome"]')).toHaveText(
    "The queue is empty. Matching open issues in covered repositories join automatically.",
  );
  await expect(l.locator(".ql-stat")).toHaveCount(0);
  await expect(l.getByRole("button", { name: /^Plan work/ })).toBeVisible();
  const queue = pane(page, "flow");
  await expect(queue.locator(".fq-folded-say")).toHaveText("Nothing waitingMatching open issues join automatically.");
  await expect(queue.getByRole("button", { name: "Refresh the flow queue from GitHub" })).toBeVisible();
});

for (const [where, width, pinned] of [["on a narrow screen", 320, null], ["in a narrow pane on a wide screen", 1280, "260px"]] as const) test(`keeps the folded queue's controls apart ${where}`, async ({ page }) => {
  await page.setViewportSize({ width, height: 700 });
  const state = flow({ queue: [], blocked: [], skipped: [], runs: [run("r1", "active", 1)] });
  await serveQueue(page, state);
  await page.goto("#queue");
  const bar = pane(page, "flow").locator(".fq-folded-bar");
  await expect(bar.getByRole("button", { name: "1 open run" })).toBeVisible();
  if (pinned) await pane(page, "flow").evaluate((el, w) => { el.style.width = w; }, pinned);
  const refresh = bar.getByRole("button", { name: "Refresh the flow queue from GitHub" });
  await refresh.focus();
  Object.assign(state, { queue: [issue(1)] });
  await refresh.click();
  await expect(bar.getByRole("button", { name: "Show 1 new" })).toBeVisible();
  await expect(bar.locator(".fq-folded-say")).toHaveText("Nothing was waiting");
  const apart = () =>
    bar.locator(".fq-folded-say, .fq-folded-meta .ni-btn, .fq-limits summary").evaluateAll((els) => {
      const at = els.filter((el) => el.getClientRects().length).map((el) => ({ name: el.textContent, r: el.getBoundingClientRect() }));
      const edge = els[0]!.closest(".fq-folded-bar")!.getBoundingClientRect();
      return at.flatMap((a, i) => [
        ...(a.r.right > edge.right + 1 || a.r.left < edge.left - 1 || edge.right > innerWidth ? [`${a.name} runs off the bar`] : []),
        ...at.slice(i + 1).filter((b) => a.r.left < b.r.right - 1 && b.r.left < a.r.right - 1 && a.r.top < b.r.bottom - 1 && b.r.top < a.r.bottom - 1).map((b) => `${a.name} covers ${b.name}`),
      ]);
    });
  expect(await apart()).toEqual([]);
  await bar.locator(".fq-limits summary").click();
  expect(await apart()).toEqual([]);
  await bar.getByRole("button", { name: "Show 1 new" }).click();
  await expect(pane(page, "flow").locator(".fq-row :focus")).toHaveCount(1);
});

test("tells a filter with no ready match from an empty queue", async ({ page }) => {
  await serveQueue(page, busy());
  await page.goto("#queue");
  await searchFor(page, "bottleneck-that-matches-nothing");
  const l = lead(page);
  await expect(l.locator('[data-part="outcome"]')).toHaveText("No ready issues match the filter. 2 issues are ready in all.");
  await expect(l.getByRole("button", { name: /waiting on other work/ })).toHaveText("0/19 waiting on other work");
  await l.getByRole("button", { name: "Clear filters" }).click();
  await expect(l.locator('[data-part="outcome"]')).toHaveText(`Ready. Waits until ${FULL}.`);
  await expect(l).toBeFocused();

  await serveQueue(page, busy({ ready: 0, blocked: 0, open: 0 }));
  await page.reload();
  await searchFor(page, "bottleneck-that-matches-nothing");
  await expect(l.locator('[data-part="outcome"]')).toHaveText(/^The queue is empty\./);
});
test("explains a flow queue that is off and still offers Plan work", async ({ page }) => {
  await serveBoard(page, boardState());
  await page.goto("#queue");
  const l = lead(page);
  await expect(l.locator('[data-part="outcome"] .lead-h')).toHaveText("Flow is off");
  await expect(l.locator('[data-part="outcome"]')).toContainText("Tickets start by hand.");
  await expect(pane(page, "flow")).toBeHidden();
  await expect(l.getByRole("list", { name: "Queue counts" })).toHaveCount(0);
  await expect(l.getByRole("button", { name: /waiting|open runs?/ })).toHaveCount(0);
  await expect(l.getByRole("button", { name: "Routing: go to Launch routing" })).toHaveCount(0);
  await l.getByRole("button", { name: "Plan a manual launch" }).click();
  const dlg = page.getByRole("dialog", { name: "Plan work" });
  await expect(dlg.getByRole("button", { name: /^Flow off/ })).toBeVisible();
  await dlg.getByRole("button", { name: /Rules$/ }).click();
  await expect(dlg.getByRole("region", { name: "How work starts" })).toHaveText(/The flow queue is off, so there is no queue to add to/);
});

test.describe("Wait rows", () => {
  const press = (l: ReturnType<Page["locator"]>, touch: boolean) => (touch ? l.tap() : l.click());
  const row = (page: Page, key: string) => pane(page, "flow").locator(`.fq-row[data-key="${key}"]`);
  const SETTINGS = {
    path: "config.json",
    revision: "r1",
    file: { flow: { maxTickets: 2, launch: "ask" }, maxTicketsTotal: 4, maxActiveWork: 4 },
    values: { flow: { maxTickets: 2, launch: "ask" }, maxTicketsTotal: 4, maxActiveWork: 4 },
    defaults: { maxTicketsTotal: 6 },
    running: {},
    restart: null,
    errors: [],
  };

  test("names the reason and who acts, and jumps from a launch card to Needs you and back to the row", async ({ page, isMobile }) => {
    const f = flow({
      queue: [
        issue(1, { wait: why("starts", "planner", "the next flow pass launches it while a slot stays free", [to.issue(1)]) }),
        issue(2, { wait: why("offered", "person", "a person answers launch card a5: it holds a free flow slot", [to.card("a5")]) }),
        issue(3, { wait: why("queued", "person", "a person answers launch card a5, which holds the free flow slots", [to.card("a5")]) }),
      ],
    });
    await serveQueue(page, f, [offer(2)]);
    await page.goto("#queue");
    const first = row(page, "acme/widgets#1");
    await expect(first.locator('[data-part="slot"]')).toHaveText("Starts next");
    await expect(first.locator('[data-part="wait"]')).toContainText("No action needed: the flow acts on its own");
    await expect(first.getByRole("group", { name: /^Act on/ })).toHaveCount(0);
    const second = row(page, "acme/widgets#2");
    await expect(second.locator('[data-part="wait"]')).toContainText("You act · Waits until a person answers launch card a5: it holds a free flow slot.");
    const go = second.getByRole("button", { name: "Answer launch card a5 for widgets#2 in Needs you" });
    await go.scrollIntoViewIfNeeded();
    await press(go, isMobile);
    await expect(page).toHaveURL(/#dispatch$/);
    await expect(pane(page, "needs").locator('article.nc[data-card="a5"]')).toBeFocused();
    await page.goBack();
    await expect(page).toHaveURL(/#queue$/);
    await expect(go).toBeFocused();
    await expect(go).toBeInViewport();
    const behind = row(page, "acme/widgets#3").getByRole("button", { name: "Answer launch card a5 for widgets#3 in Needs you" });
    await behind.scrollIntoViewIfNeeded();
    await press(behind, isMobile);
    await expect(page).toHaveURL(/#dispatch$/);
    await page.goBack();
    await expect(behind).toBeFocused();
  });

  test("says on screen why a launch card the filter hides does not open", async ({ page, isMobile }) => {
    const f = flow({ queue: [issue(2, { title: "Rename the cache", wait: why("offered", "person", "a person answers launch card a5: it holds a free flow slot", [to.card("a5")]) })] });
    await serveQueue(page, f, [offer(2)]);
    await page.goto("#queue");
    await searchFor(page, "cache");
    await expect(pane(page, "flow").locator('[data-part="scope"]')).toHaveText(/^Filtered: 1 of 1/);
    const go = row(page, "acme/widgets#2").getByRole("button", { name: "Answer launch card a5 for widgets#2 in Needs you" });
    await press(go, isMobile);
    await expect(page).toHaveURL(/#queue$/);
    await expect(pane(page, "flow").locator('[data-part="refused"]')).toHaveText("The filter hides the decision for widgets#2 in Needs you. Clear the filter to answer it.");
    await expect(row(page, "acme/widgets#2").locator('[data-part="refused"]')).toBeVisible();
    await searchFor(page, "");
    await expect(pane(page, "flow").locator('[data-part="refused"]')).toHaveCount(0);
  });

  test("returns to the same row when its card is gone by the time Back lands", async ({ page }) => {
    const card = why("queued", "person", "a person answers launch card a5, which holds the free flow slots", [to.card("a5")]);
    const f = flow({ queue: [issue(1, { wait: why("queued", "work", "the issues picked ahead of it take the free slots", [to.issue(2)]) }), issue(2, { wait: card }), issue(3, { wait: card })] });
    await serveQueue(page, f, [offer(2)]);
    await page.goto("#queue");
    const go = row(page, "acme/widgets#3").getByRole("button", { name: "Answer launch card a5 for widgets#3 in Needs you" });
    await go.focus();
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/#dispatch$/);
    const full = why("flowFull", "work", "a flow ticket finishes or is paused: 2 of 2 flow slots are in use", [to.setting("flow.maxTickets")]);
    const later = flow({ queue: [issue(1, { wait: full }), issue(2, { wait: full }), issue(3, { wait: full })] });
    await page.route(/\/api\/flow(\?refresh=1)?$/, (route) => route.fulfill({ status: 200, json: later }));
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await page.goBack();
    await expect(page).toHaveURL(/#queue$/);
    await expect.poll(() => page.evaluate(() => document.activeElement?.closest("[data-key]")?.getAttribute("data-key") ?? null), { timeout: 5000 }).toBe("acme/widgets#3");
    await expect(row(page, "acme/widgets#3").getByRole("button", { name: /^Answer launch card/ })).toHaveCount(0);
    await expect(page.locator(":focus")).toBeInViewport();
  });

  test("opens the run that holds a row from the keyboard, and Back returns to the row", async ({ page }) => {
    const f = flow({ queue: [issue(1, { wait: why("runSlot", "work", "one of the run's tickets finishes: run r2 uses 2 of its 2 slots", [to.run("r2")]) })] });
    await serveQueue(page, f);
    await page.goto("#queue");
    const go = row(page, "acme/widgets#1").getByRole("button", { name: "Open run r2 in Flow runs" });
    await go.focus();
    await page.keyboard.press("Enter");
    const run = pane(page, "runs").locator('[data-run="r2"]');
    await expect(run.locator(":focus")).toHaveCount(1);
    await expect(run).toBeInViewport();
    await page.goBack();
    await expect(page).toHaveURL(/#queue$/);
    await expect(go).toBeFocused();
  });

  test("lands on Resume when the run that holds a row is paused", async ({ page }) => {
    const base = flow();
    const paused = { ...(base.runs as Record<string, unknown>[])[0], state: "paused" };
    const f = flow({ runs: [paused], queue: [issue(1, { wait: why("runPaused", "person", "a person resumes run r2", [to.run("r2", "paused")]) })] });
    await serveQueue(page, f);
    await page.goto("#queue");
    const go = row(page, "acme/widgets#1").getByRole("button", { name: "Open run r2 in Flow runs" });
    await go.focus();
    await page.keyboard.press("Enter");
    await expect(pane(page, "runs").getByRole("button", { name: "Resume flow run r2 for epic widgets#5" })).toBeFocused();
  });

  test("inspects the blocker of a blocked row, and Back returns to the row", async ({ page, isMobile }) => {
    await serveQueue(page);
    await page.goto("#queue");
    const blockedRow = row(page, "acme/widgets#4");
    await expect(blockedRow.locator('[data-part="wait"]')).toContainText("No action needed: other work has to finish · Waits until widgets#5 closes.");
    const go = blockedRow.getByRole("button", { name: "Inspect acme/widgets#5" });
    await go.scrollIntoViewIfNeeded();
    await press(go, isMobile);
    await expect(page.getByRole("dialog", { name: /Widget issue 5/ })).toBeVisible();
    await page.goBack();
    await expect(page.getByRole("dialog", { name: /Widget issue 5/ })).toHaveCount(0);
    await expect(go).toBeFocused();
  });

  for (const [mode, word, choice] of [["ask", "Ask first", "Ask first"], ["auto", "Auto launch", "Automatic"], ["off", "Launch off", "Off"]] as const) {
    test(`the ${word} button beside Plan work opens the current setting without saving or starting work`, async ({ page, isMobile }) => {
      if (isMobile) await page.setViewportSize({ width: 320, height: 600 });
      const { posts } = await serveQueue(page, flow({ launch: mode }));
      await holdStream(page, { ...boardState(), flow: true, routing });
      const file = { flow: { launch: mode, maxTickets: 2 } };
      await page.route(/\/api\/settings$/, (route) => route.fulfill({ json: { ...SETTINGS, file, values: file } }));
      await page.route(/\/api\/settings\/(pools|workflow)/, (route) => route.fulfill({ json: { pools: [] } }));
      const writes: string[] = [];
      page.on("request", r => {
        if (r.method() !== "GET" && /\/api\/(settings|flow|launch)\b/.test(r.url())) writes.push(`${r.method()} ${r.url()}`);
      });
      await page.goto("#queue");
      const button = lead(page).getByRole("button", { name: `${word}, open Launch mode settings` });
      await expect(button).toHaveText(word);
      const modeBox = await inView(page, word, button);
      const planBox = await inView(page, "Plan work", lead(page).getByRole("button", { name: /^Plan work/ }));
      expect(modeBox.y).toBeCloseTo(planBox.y, 0);
      expect(modeBox.x + modeBox.width).toBeLessThanOrEqual(planBox.x);
      if (isMobile) expect(Math.min(modeBox.height, planBox.height)).toBeGreaterThanOrEqual(44);
      await press(button, isMobile);
      const dlg = page.getByRole("dialog", { name: "Settings" });
      const current = dlg.getByRole("radio", { name: choice, exact: true });
      await expect(current).toBeFocused();
      await expect(current).toBeChecked();
      await page.keyboard.press("Escape");
      await expect(button).toBeFocused();
      await page.evaluate(() => window.dispatchEvent(new Event("offline")));
      await expect(button).toHaveCount(0);
      await expect(lead(page).locator(".qm-acts").getByText(word, { exact: true })).toBeVisible();
      expect(writes).toEqual([]);
      expect(posts).toEqual([]);
    });
  }

  test("opens Launch mode on the selected choice and returns to the waiting row", async ({ page, isMobile }) => {
    const manual = why("manual", "person", "a person launches it from Plan work", [to.setting("flow.launch")]);
    await serveQueue(page, flow({ launch: "off", queue: [issue(1, { wait: manual })] }));
    const file = { flow: { launch: "off" } };
    await page.route(/\/api\/settings$/, (route) => route.fulfill({ json: { ...SETTINGS, file, values: file } }));
    await page.route(/\/api\/settings\/(pools|workflow)/, (route) => route.fulfill({ json: { pools: [] } }));
    await page.goto("#queue");
    const go = row(page, "acme/widgets#1").getByRole("button", { name: "Open the Launch mode setting, flow.launch" });
    await press(go, isMobile);
    const dlg = page.getByRole("dialog", { name: "Settings" });
    const off = dlg.getByRole("radio", { name: "Off", exact: true });
    await expect(off).toBeFocused();
    await expect(off).toBeChecked();
    await page.keyboard.press("Escape");
    await expect(go).toBeFocused();
  });

  test("opens the queue setting from an unconfigured flow and restores focus without saving", async ({ page }) => {
    await serveBoard(page, boardState());
    const file = { maxTicketsTotal: 4, maxActiveWork: 4 };
    await page.route(/\/api\/settings$/, (route) => route.fulfill({ status: 200, json: { ...SETTINGS, file, values: file } }));
    await page.route(/\/api\/settings\/(pools|workflow)/, (route) => route.fulfill({ status: 200, json: { pools: [] } }));
    await page.goto("#queue");
    const setup = lead(page).getByRole("button", { name: "Set the flow ticket limit" });
    await setup.click();
    const dlg = page.getByRole("dialog", { name: "Settings" });
    await expect(dlg.locator('[data-uid$="|flow.maxTickets"]')).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(setup).toBeFocused();
  });

  test("opens a full cap's setting at its field, and closing Settings returns to the row", async ({ page, isMobile }) => {
    const capped = why("capFull", "work", "a worker or ticket anywhere on the board finishes or is paused: the execution slots (maxActiveWork) are full", [to.setting("maxActiveWork")]);
    await serveQueue(page, flow({ free: 0, queue: [issue(1, { wait: capped })], capacity: capOf({ free: 0, heldBy: "execution", execution: { used: 4, cap: 4, free: 0 } }) }));
    await page.route(/\/api\/settings$/, (route) => route.fulfill({ status: 200, json: SETTINGS }));
    await page.route(/\/api\/settings\/(pools|workflow)/, (route) => route.fulfill({ status: 200, json: { pools: [] } }));
    await page.goto("#queue");
    const r = row(page, "acme/widgets#1");
    await expect(r.locator('[data-part="slot"]')).toHaveText("Cap full");
    await expect(pane(page, "flow").locator('[data-part="capacity"]')).toContainText("The execution slots leave room for only 0 more tickets");
    const go = r.getByRole("button", { name: "Open the Execution slots setting, maxActiveWork" });
    await press(go, isMobile);
    const dlg = page.getByRole("dialog", { name: "Settings" });
    await expect(dlg).toBeVisible();
    await expect(dlg.locator('[data-uid$="|maxActiveWork"]')).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(dlg).toHaveCount(0);
    await expect(go).toBeFocused();
  });

  test("keeps equal issue numbers in two repositories apart and lands back on the right row", async ({ page, isMobile }) => {
    const gizmo = { ...ref(7, "acme/gizmo"), title: "Gizmo issue 7", priority: null, milestone: null, createdAt: "2026-12-01T09:00:00Z", parent: null, unblockedBy: [] };
    const f = flow({
      queue: [
        issue(7, { wait: why("starts", "planner", "the next flow pass launches it while a slot stays free", [to.issue(7)]) }),
        { ...gizmo, wait: why("queued", "work", "the issues picked ahead of it take the free slots: widgets#7", [to.issue(7)]) },
      ],
      blocked: [],
      skipped: [],
      graph: { nodes: [node(7, { ready: true, flowList: "queue" }), { ...node(7, { ready: true, flowList: "queue" }), ...ref(7, "acme/gizmo"), id: "acme/gizmo#7", title: "Gizmo issue 7" }], edges: [], warnings: [] },
    });
    await serveQueue(page, f);
    await page.goto("#queue");
    await expect(pane(page, "flow").locator('[data-col="ready"] .fq-row')).toHaveCount(2);
    const r = row(page, "acme/gizmo#7");
    const go = r.getByRole("button", { name: "Inspect acme/widgets#7" });
    await expect(go).toHaveText("Inspect widgets#7");
    await press(go, isMobile);
    await expect(page.getByRole("dialog", { name: /Widget issue 7/ })).toBeVisible();
    await page.goBack();
    await expect(go).toBeFocused();
    await expect(row(page, "acme/widgets#7").getByRole("button", { name: /^Inspect acme\/gizmo#7/ })).toHaveCount(0);
  });

  test("agrees on one labelled scope across the tab count, the pane summary and the rows", async ({ page }) => {
    await serveQueue(page);
    await page.goto("#queue");
    const flowPane = pane(page, "flow");
    await expect(tabs(page).getByRole("tab", { name: "Queue & graph, 2 ready in the flow queue" })).toBeVisible();
    await expect(flowPane.locator(".pane-count")).toHaveText("2");
    await expect(flowPane.locator('[data-col="ready"] .fq-row')).toHaveCount(2);
    await expect(flowPane.locator('[data-part="scope"]')).toHaveText("2 ready issues in the flow queue, from every covered repository.");
    await (await searchBox(page)).fill("Widget issue 2");
    await expect(flowPane.locator('[data-col="ready"] .fq-row')).toHaveCount(1);
    await expect(flowPane.locator(".pane-count")).toHaveText("1/2");
    await expect(flowPane.locator('[data-part="scope"]')).toHaveText("Filtered: 1 of 2 ready issues in the flow queue match. The Queue tab counts all 2.");
    await expect(tabs(page).getByRole("tab", { name: "Queue & graph, 2 ready in the flow queue" })).toBeVisible();
  });

  test("explains the slots readout without hover, and leaves the flow out while it is off", async ({ page, isMobile }) => {
    const capacity = capOf({ flow: { used: 1, cap: 3, free: 2 }, tickets: { used: 3, cap: 4, free: 1 }, free: 1, heldBy: "tickets", offers: 1 });
    await serveQueue(page, flow({ capacity }));
    await page.goto("#queue");
    const btn = page.getByRole("button", { name: /^Capacity:/ });
    await press(btn, isMobile);
    const pop = page.getByRole("group", { name: "Capacity details" });
    const every = page.getByText("Every count, explained");
    await press(every, isMobile);
    await expect(pop.getByRole("heading", { name: "Flow queue" })).toBeVisible();
    const start = pop.locator('[data-cap="free"]');
    await expect(start.locator("dt")).toHaveText("Free flow slots");
    await expect(start.locator("dd").first()).toHaveText("1");
    await expect(start.locator(".cap-note")).toHaveText("The ticket cap leaves room for only 1 more ticket, fewer than the 2 the flow limit leaves.");
    await expect(start.locator(".cap-note")).toBeVisible();
    await expect(pop.locator('[data-cap="flow.launch"] .cap-note')).toHaveText("A free slot raises a launch card for you to answer in Needs you.");
    await expect(pop.locator("[title]")).toHaveCount(0);

    await serveBoard(page, boardState());
    await page.reload();
    await press(page.getByRole("button", { name: /^Capacity:/ }), isMobile);
    const off = page.getByRole("group", { name: "Capacity details" });
    await expect(off).toBeVisible();
    await press(every, isMobile);
    await expect(off.locator("dt", { hasText: "Execution slots" })).toBeVisible();
    await expect(off.getByRole("heading", { name: "Flow queue" })).toHaveCount(0);
    await expect(off.locator('[data-cap="free"]')).toHaveCount(0);
  });

  test("shows holding open PR details on the queue row and in the inspector", async ({ page, isMobile }) => {
    const f = flow({
      queue: [],
      blocked: [
        {
          ...issue(8, { title: "Issue with open draft PR" }),
          blockers: [],
          moreBlockers: false,
          external: false,
          openPrs: [{ repo: "acme/widgets", number: 55, url: "https://github.com/acme/widgets/pull/55", draft: true, author: "contributor", title: "Draft fork PR" }],
          wait: why("openPr", "person", "open PR #55 (draft by @contributor) is merged or closed", [to.pr(55, { draft: true, author: "contributor", title: "Draft fork PR" })]),
        },
      ],
      skipped: [],
      graph: { nodes: [node(8, { title: "Issue with open draft PR", flowList: "blocked" })], edges: [], warnings: [] },
    });
    await serveQueue(page, f);
    await page.goto("#queue");
    const r = row(page, "acme/widgets#8");
    await expect(r.locator('[data-part="slot"]')).toHaveText("Open PR");
    await expect(r.locator('[data-part="why"]')).toContainText("open PR #55 (draft by @contributor)");
    await expect(r.getByRole("link", { name: "PR #55", exact: true })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/55");
    await expect(r.getByRole("link", { name: "Open PR #55 (draft by @contributor) on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/55");

    await press(r.getByRole("button", { name: /Inspect widgets#8/ }), isMobile);
    const dlg = page.getByRole("dialog", { name: /Issue with open draft PR/ });
    await expect(dlg).toBeVisible();
    await expect(dlg).toContainText("Held by open PR #55 (draft by @contributor) until it merges or closes.");
    await expect(dlg.getByRole("link", { name: "Open PR #55 (draft by @contributor) on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/55");
  });
});
