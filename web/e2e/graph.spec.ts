import { expect, test, type Page, type Request } from "@playwright/test";
import { boardState, pane, serveBoard, watchCsp } from "./board";
import { longPress } from "./touch";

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
    node(1, { unlocks: [id(2)], ready: true, flowList: "queue" }),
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
  await page.route(/\/api\/flow\/(edge|runs|runs\/preview|opt-in)$/, (route) => {
    posts.push(route.request());
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/flow/edge") {
      linked = true;
      return route.fulfill({ status: 200, json: { ok: true, action: "add", kind: "blockedBy", flow: flow(true) } });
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
  await dlg.getByRole("combobox", { name: "Add blocker" }).fill(id(3));
  await dlg.getByRole("button", { name: "Add", exact: true }).click();
  await expect(dlg.getByText("Linked blockedBy link.")).toBeVisible();
  expect(posts.map((r) => r.postDataJSON())).toEqual([{ action: "add", from: id(2), to: id(3), kind: "blockedBy" }]);
  await dlg.getByRole("button", { name: "Close details" }).click();
  await expect(edge$(page, "blockedBy", 2, 3)).toHaveCount(1);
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

test("fits the phone width", async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== "phone");
  await serveGraph(page);
  await page.goto("#queue");
  await expect(pane(page, "graph").locator(".gnode")).toHaveCount(4);
  const wide = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(wide).toBeLessThanOrEqual(0);
});
