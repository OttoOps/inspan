import { expect, test, type Page, type Request } from "@playwright/test";
import { boardState, pane, serveBoard, watchCsp } from "./board";
import { finger, longPress } from "./touch";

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

const id = (n: number) => `acme/widgets#${n}`;

function node(n: number, extra: Record<string, unknown> = {}) {
  return {
    id: id(n),
    repo: "acme/widgets",
    number: n,
    label: `widgets#${n}`,
    url: `https://github.com/acme/widgets/issues/${n}`,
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
    flowList: null,
    ready: false,
    external: false,
    ticket: null,
    warnings: [],
    ...extra,
  };
}

function graph(extraBlocker = false) {
  const nodes = [
    node(1, { node: "I_one", unlocks: [id(2)], ready: true, flowList: "queue" }),
    node(2, { blockedBy: extraBlocker ? [id(1), id(3)] : [id(1)], flowList: "blocked", optIn: { on: true, inFlow: true } }),
    node(3, { track: "epic-a", trackBy: "epic", subIssues: [id(4)] }),
    node(4, { track: "epic-a", trackBy: "epic", parent: id(3) }),
  ];
  const edges = [
    { from: id(2), to: id(1), kind: "blockedBy", source: "github" },
    { from: id(4), to: id(3), kind: "parent", source: "github" },
    { from: id(4), to: id(1), kind: "fileConflict", source: "code", files: ["src/a.rs"] },
    ...(extraBlocker ? [{ from: id(2), to: id(3), kind: "blockedBy", source: "github" }] : []),
  ];
  return { nodes, edges, warnings: [] };
}

function flow(extraBlocker = false) {
  return { enabled: true, launch: "ask", maxTickets: 2, maxTicketsTotal: 4, free: 1, running: [], queue: [], blocked: [], skipped: [], runs: [], graph: graph(extraBlocker) };
}

async function serveGraph(page: Page): Promise<Request[]> {
  const base = { ...boardState(), flow: true };
  await serveBoard(page, base);
  let linked = false;
  const posts: Request[] = [];
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: flow(linked) }));
  await page.route(/\/api\/usage-stats/, (route) => route.fulfill({ status: 200, json: { mode: "off", members: [], warnings: [], window: "24h" } }));
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: { instanceLabels: {} } }));
  await page.route(/\/api\/flow\/(edge|runs|runs\/preview|opt-in|bulk)$/, (route) => {
    posts.push(route.request());
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/flow/edge") {
      linked = true;
      return route.fulfill({ status: 200, json: { ok: true, action: "add", kind: "blockedBy", flow: flow(true) } });
    }
    if (path === "/api/flow/bulk") {
      const results = [
        { issue: id(1), ok: true, status: "added", permission: false },
        { issue: id(2), ok: false, status: "error", error: "Resource not accessible by integration", permission: false },
      ];
      return route.fulfill({ status: 200, json: { ok: false, action: "addToFlow", results, flow: flow(linked) } });
    }
    if (path === "/api/flow/runs/preview") {
      return route.fulfill({
        status: 200,
        json: { slots: 2, free: 1, optIn: [], start: [{ ...node(1), status: "start", why: "" }], wait: [{ ...node(2), status: "waiting", why: "waits on widgets#1" }], skipped: [] },
      });
    }
    return route.fulfill({ status: 200, json: { run: { id: "r7", members: [id(1), id(2)] }, optIn: [] } });
  });
  return posts;
}

const node$ = (page: Page, n: number) => pane(page, "graph").locator(`.gnode[data-id="${id(n)}"]`);
const edge$ = (page: Page, kind: string, from: number, to: number) => pane(page, "graph").locator(`path.ge[data-kind="${kind}"][data-from="${id(from)}"][data-to="${id(to)}"]`);

test("draws swimlanes, traces an issue and toggles advisory edges", async ({ page }) => {
  await serveGraph(page);
  await page.goto("#queue");
  const g = pane(page, "graph");
  await expect(g.locator(".glt")).toHaveText([/core/, /epic-a/]);
  await expect(g.locator(".gnode")).toHaveCount(4);
  await node$(page, 2).hover();
  await expect(node$(page, 2)).toHaveClass(/\bhot\b/);
  await expect(node$(page, 1)).toHaveClass(/\bup\b/);
  await expect(edge$(page, "blockedBy", 2, 1)).toHaveClass(/\bup\b/);
  await expect(edge$(page, "fileConflict", 4, 1)).toHaveClass(/\boff\b/);
  await g.getByRole("button", { name: "file conflict" }).click();
  await expect(edge$(page, "fileConflict", 4, 1)).not.toHaveClass(/\boff\b/);
  await expect(page.getByRole("tab", { name: "Queue & graph" })).toBeVisible();
});

test("opens a node's menu and its lane submenu from the keyboard", async ({ page }) => {
  await serveGraph(page);
  await page.goto("#queue");
  await node$(page, 3).focus();
  await expect(node$(page, 3)).toBeInViewport();
  await page.keyboard.press("Shift+F10");
  const menu = page.getByRole("menu", { name: "Actions for widgets#3" });
  await expect(menu.getByRole("menuitem", { name: "Launch epic widgets#3 as a flow run" })).toBeVisible();
  await menu.getByRole("menuitem", { name: "Lane epic-a…" }).click();
  await expect(page.getByRole("menu", { name: "Lane epic-a" }).getByRole("menuitem", { name: "Launch lane epic-a as a flow run" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(node$(page, 3)).toBeFocused();
});

test("previews and starts a flow run over a lane", async ({ page }) => {
  const posts = await serveGraph(page);
  await page.goto("#queue");
  await pane(page, "graph").getByRole("button", { name: "Launch lane core as a flow run" }).click();
  const dlg = page.getByRole("dialog", { name: "Launch lane core" });
  await expect(dlg.getByRole("status")).toHaveText("Starts 1 now and 1 as it frees.");
  await dlg.getByRole("button", { name: "Start run" }).click();
  await expect(dlg).toBeHidden();
  const sent = posts.map((r) => [new URL(r.url()).pathname, r.postDataJSON()]);
  expect(sent).toEqual([
    ["/api/flow/runs/preview", { lane: "core", slots: 2 }],
    ["/api/flow/runs", { lane: "core", slots: 2 }],
  ]);
});

test("returns focus to the epic after closing a run opened from the inspector", async ({ page }) => {
  await serveGraph(page);
  await page.goto("#queue");
  await node$(page, 3).click();
  await page.getByRole("dialog").getByRole("button", { name: "Launch epic widgets#3 as a flow run" }).click();
  const run = page.getByRole("dialog", { name: "Launch epic widgets#3" });
  await expect(run).toBeVisible();
  await run.getByRole("button", { name: "Close", exact: true }).click();
  await expect(run).toBeHidden();
  await expect(node$(page, 3)).toBeFocused();
});

test("adds a blocker from the inspector and draws it on the graph", async ({ page }) => {
  const posts = await serveGraph(page);
  await page.goto("#queue");
  await expect(edge$(page, "blockedBy", 2, 3)).toHaveCount(0);
  await node$(page, 2).click();
  const dlg = page.getByRole("dialog");
  const editor = dlg.getByRole("button", { name: "Edit flow, links, track and priority" });
  await expect(editor).toHaveAttribute("aria-expanded", "false");
  await editor.click();
  const blocker = dlg.getByRole("combobox", { name: "Add blocker" });
  await blocker.fill(id(3));
  await editor.click();
  await expect(blocker).toBeHidden();
  expect(posts).toHaveLength(0);
  await editor.press("Enter");
  await expect(blocker).toHaveValue(id(3));
  await dlg.getByRole("button", { name: "Add", exact: true }).click();
  await expect(dlg.getByText("Linked blockedBy link.")).toBeVisible();
  expect(posts.map((r) => r.postDataJSON())).toEqual([{ action: "add", from: id(2), to: id(3), kind: "blockedBy" }]);
  await dlg.getByRole("button", { name: "Close details" }).click();
  await expect(edge$(page, "blockedBy", 2, 3)).toHaveCount(1);
});

test("selects issues and lists a bulk change's failures by number", async ({ page }) => {
  const posts = await serveGraph(page);
  await page.goto("#queue");
  await node$(page, 1).click({ modifiers: ["ControlOrMeta"] });
  await node$(page, 2).click({ modifiers: ["ControlOrMeta"] });
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const bar = pane(page, "graph").getByRole("group", { name: "Selected issues" });
  await expect(bar).toContainText("2 selected");
  await bar.getByRole("button", { name: "Add 2 selected issues to the flow" }).click();
  const strip = pane(page, "graph").locator(".gbulk-res");
  await expect(strip).toContainText("Added 1 of 2 issues to the flow; 1 failed: widgets#2.");
  await expect(strip.getByRole("listitem")).toHaveText(["widgets#2: Resource not accessible by integration"]);
  expect(posts.map((r) => r.postDataJSON())).toEqual([{ action: "addToFlow", issues: [{ issue: id(1), node: "I_one" }, id(2)] }]);
  await expect(node$(page, 1)).toHaveClass(/\bsel\b/);
  await page.keyboard.press("Escape");
  await expect(bar).toBeHidden();
  await expect(node$(page, 2)).toBeFocused();
  await expect(pane(page, "graph").locator(".gnode.sel")).toHaveCount(0);
});

test("a touch long press opens a node's menu", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await serveGraph(page);
  await page.goto("#queue");
  await longPress(page, node$(page, 3));
  const menu = page.getByRole("menu", { name: "Actions for widgets#3" });
  await expect(menu.getByRole("menuitem", { name: "Launch epic widgets#3 as a flow run" })).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

function rollup(rid: string, extra: Record<string, unknown> = {}) {
  return {
    id: rid,
    name: `Initiative ${rid}`,
    kind: "epic_run",
    repo: "acme/widgets",
    runId: rid,
    epicId: null,
    progress: { done: 0, total: 3, running: 0, blocked: 0, failed: 0, needsYou: 0, idle: 0, paused: 0, waiting: 1, ready: 1, skipped: 0, graphWaiting: [], graphReady: [], graphDone: [], graphSkipped: [] },
    slots: { used: 0, activeWork: 0, activeWorkers: 0, includesWatcher: false },
    health: { state: "idle", reason: "" },
    ...extra,
  };
}

async function serveZoom(page: Page, extra: string[] = []): Promise<void> {
  await serveBoard(page, { ...boardState(), flow: true });
  const nodes = [
    node(1, { initiativeId: "run-a", unlocks: [id(2), id(3)] }),
    node(2, { initiativeId: "run-a", blockedBy: [id(1)], unlocks: [id(4)] }),
    node(3, { initiativeId: "run-b", blockedBy: [id(1)] }),
    node(4, { initiativeId: "run-a", blockedBy: [id(2)] }),
    node(5, { initiativeId: "run-b", ready: true }),
    ...extra.map((initiativeId, i) => node(i + 6, { initiativeId, ready: true })),
  ];
  const view = {
    ...flow(),
    initiatives: ["run-a", "run-b", ...extra].map(id => rollup(id)),
    topBottleneck: { issueId: id(1), initiativeId: "run-a", directCount: 2, directIssues: [], transitiveCount: 3, transitiveIssues: [], crossScopeIssues: [] },
    graph: { nodes, edges: [], warnings: [] },
  };
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: view }));
  await page.route(/\/api\/usage-stats/, (route) => route.fulfill({ status: 200, json: { mode: "off", members: [], warnings: [], window: "24h" } }));
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: { instanceLabels: {} } }));
}

test("groups the graph by initiative and expands the critical path", async ({ page }) => {
  await serveZoom(page);
  await page.goto("#queue");
  const g = pane(page, "graph");
  const seg = g.getByRole("group", { name: "Graph zoom level" });
  await seg.getByRole("button", { name: /^Grouped/ }).click();
  const tiles = g.getByRole("group", { name: "Initiatives in the graph" }).locator(".gzn");
  await expect(tiles).toHaveCount(2);
  await expect(g.locator(".gnode")).toHaveCount(0);
  await expect(g.locator(".gzbn")).toContainText("Critical holding edge: widgets#1 (Initiative run-a) blocks 2 direct");
  await tiles.first().focus();
  await page.keyboard.press("ArrowRight");
  await expect(tiles.nth(1)).toBeFocused();
  await g.getByRole("button", { name: "Critical path: widgets#1 (3 held)" }).click();
  const hot = g.locator(`.xnode[data-id="${id(1)}"]`);
  await expect(hot).toBeFocused();
  await expect(g.getByRole("heading", { name: /^Initiative run-a expanded/ })).toBeVisible();
  await page.keyboard.press("ArrowDown");
  await expect(g.locator(`.xnode[data-id="${id(2)}"]`)).toBeFocused();
  const wide = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(wide).toBeLessThanOrEqual(0);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog", { name: "Widget issue 2" })).toBeVisible();
  await page.keyboard.press("Escape");
  await g.getByRole("button", { name: "Collapse group" }).click();
  await expect(tiles.first()).toBeFocused();
  await seg.getByRole("button", { name: /^All issues/ }).click();
  await expect(g.locator(".gnode")).toHaveCount(5);
});

test("a swipe scrolls the expanded initiative strip without paging away from Queue", async ({ page, isMobile }) => {
  test.skip(!isMobile, "phone paging");
  await serveZoom(page, ["run-c", "run-d", "run-e", "run-f"]);
  await page.goto("#queue");
  const graph = pane(page, "graph");
  await graph.getByRole("button", { name: /^Grouped/ }).tap();
  await graph.locator(".gzn").first().tap();
  const strip = graph.locator(".gzsum.compact");
  await strip.scrollIntoViewIfNeeded();
  const box = (await strip.boundingBox())!;
  const y = box.y + box.height / 2;
  const touch = await finger(page);
  await touch.startSwipe(277, 225, y);
  await touch.move(93, y);
  await touch.up();
  await expect(page.locator("#vtab-queue")).toHaveAttribute("aria-selected", "true");
  await expect.poll(() => strip.evaluate(el => el.scrollLeft)).toBeGreaterThan(40);
});

test("fits the phone width", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await serveGraph(page);
  await page.goto("#queue");
  await expect(pane(page, "graph").locator(".gnode")).toHaveCount(4);
  const wide = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(wide).toBeLessThanOrEqual(0);
});
