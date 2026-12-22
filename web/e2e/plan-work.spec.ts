import type { BulkFlowArgs } from "../src/api/generated/BulkFlowArgs";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { boardState, serveBoard, watchCsp } from "./board";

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

const issue = (n: number, extra: Record<string, unknown> = {}) => ({ ...ref(n), title: `Widget issue ${n}`, priority: null, milestone: null, createdAt: "2026-12-01T09:00:00Z", parent: null, unblockedBy: [], ...extra });

function node(n: number, extra: Record<string, unknown> = {}) {
  return {
    ...ref(n),
    id: `acme/widgets#${n}`,
    title: `Widget issue ${n}`,
    state: "open",
    tracked: false,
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
    optIn: { on: false, inFlow: false },
    ...extra,
  };
}

const view = {
  enabled: true,
  launch: "auto",
  maxTickets: 2,
  maxTicketsTotal: 4,
  active: 0,
  free: 1,
  running: [],
  queue: [issue(1, { priority: "high" })],
  blocked: [{ ...issue(3), blockers: [ref(9)], moreBlockers: false, external: false }],
  skipped: [],
  runs: [],
  graph: {
    nodes: [
      node(1, { optIn: { on: true, inFlow: true }, flowList: "queue" }),
      node(3, { optIn: { on: true, inFlow: true }, flowList: "blocked", blockedBy: ["acme/widgets#9"] }),
      node(5, { title: "Polish the gizmo panel", priority: "medium", createdAt: "2026-12-05T09:00:00Z" }),
      node(6, { title: "Polish the gizmo docs", node: "I_six" }),
      node(8, { title: "Gizmo epic", subIssues: ["acme/widgets#5", "acme/widgets#6"] }),
      node(9, { title: "Blocking work" }),
    ],
    edges: [],
    warnings: [],
  },
};

async function serve(page: Page) {
  await serveBoard(page, { ...boardState(), flow: true });
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: view }));
  const sent: BulkFlowArgs[] = [];
  await page.route(/\/api\/flow\/bulk$/, (route) => {
    const body = route.request().postDataJSON() as BulkFlowArgs;
    sent.push(body);
    const fail = sent.length === 1 ? "acme/widgets#6" : null;
    const refs = body.issues.map((i) => (typeof i === "string" ? i : i.issue));
    const results = refs.map((i) => (i === fail ? { issue: i, ok: false, status: "error", error: "GitHub refused the label", permission: false } : { issue: i, ok: true, status: body.action === "launch" ? "launched" : "added", permission: false }));
    return route.fulfill({ status: 200, json: { ok: results.every((r) => r.ok), action: body.action, results, flow: view } });
  });
  return sent;
}

const lead = (page: Page) => page.locator("main [data-lead]");
const dialog = (page: Page) => page.getByRole("dialog", { name: "Plan work" });

const rules = (d: Locator) => d.getByRole("button", { name: /Rules$/ });

async function press(isMobile: boolean, target: Locator) {
  if (isMobile) await target.tap();
  else {
    await target.focus();
    await target.press("Enter");
  }
}

test("queues and launches issues from Queue with per-issue results and a retry of the failed ones", async ({ page, isMobile }) => {
  const sent = await serve(page);
  await page.goto("#queue");
  await press(isMobile, lead(page).getByRole("button", { name: /^Plan work/ }));
  const d = dialog(page);
  await expect(d).toBeVisible();
  const box = d.getByRole("searchbox", { name: "Issue, URL or search" });
  await expect(box).toBeFocused();
  const how = d.getByRole("region", { name: "How work starts" });
  await expect(how).toHaveCount(0);
  await expect(rules(d)).toHaveText(/^Auto launch/);
  await press(isMobile, rules(d));
  await expect(rules(d)).toHaveAttribute("aria-expanded", "true");
  await expect(how).toContainText("Launch is auto");
  await expect(how).toContainText("Adding an issue to the queue can start work on its own.");
  await press(isMobile, rules(d));
  await expect(how).toHaveCount(0);
  await box.fill("gizmo polish");
  const list = d.getByRole("list", { name: "Issues in the flow" });
  await expect(list.getByRole("button")).toHaveCount(2);
  await press(isMobile, list.getByRole("button", { name: /widgets#5/ }));
  await press(isMobile, list.getByRole("button", { name: /widgets#6/ }));
  await expect(list.getByRole("button", { name: /widgets#6/ })).toHaveAttribute("aria-pressed", "true");

  await box.fill("acme/widgets#3");
  await box.press("Enter");
  const waiting = d.locator('.pl-item[data-issue="acme/widgets#3"]');
  await expect(waiting.locator('[data-part="state"]')).toHaveText("In the queue, but held: blocked by widgets#9.");
  await expect(waiting.locator('[data-part="state"]').getByRole("link", { name: /widgets#9/ })).toBeVisible();
  await expect(d.locator('.pl-item[data-issue="acme/widgets#5"] [data-part="order"]')).toHaveText("priority medium · opened 2026-12-05");
  await expect(d.getByText(/These issues are not an epic or a run/)).toBeVisible();
  await expect(d.locator('[data-act="addToFlow"].pl-eff')).toContainText("auto-launches on a free slot");
  expect(sent).toEqual([]);

  const add = d.getByRole("button", { name: "Add 2 issues to the queue" });
  await add.scrollIntoViewIfNeeded();
  await press(isMobile, add);
  await expect(d.locator('.pl-item[data-issue="acme/widgets#6"] [data-part="result"]')).toHaveText("GitHub refused the label");
  await expect(d.locator('.pl-item[data-issue="acme/widgets#5"] [data-part="result"]')).toHaveText("Added the opt-in label.");
  expect(sent).toEqual([{ action: "addToFlow", issues: ["acme/widgets#5", { issue: "acme/widgets#6", node: "I_six" }] }]);

  await press(isMobile, d.getByRole("button", { name: "Retry 1 failed" }));
  await expect(d.locator('.pl-item[data-issue="acme/widgets#6"] [data-part="result"]')).toHaveText("Added the opt-in label.");
  expect(sent[1]).toEqual({ action: "addToFlow", issues: [{ issue: "acme/widgets#6", node: "I_six" }] });
  await expect(d.getByRole("button", { name: /^Retry/ })).toHaveCount(0);

  await press(isMobile, d.getByRole("button", { name: "Launch 3 issues now" }));
  await expect(d.locator('.pl-item[data-issue="acme/widgets#3"] [data-part="result"]')).toHaveText("Launched.");
  expect(sent[2]).toEqual({ action: "launch", issues: ["acme/widgets#5", { issue: "acme/widgets#6", node: "I_six" }, "acme/widgets#3"] });

  const vp = page.viewportSize()!;
  const frame = await d.boundingBox();
  expect(frame!.x).toBeGreaterThanOrEqual(0);
  expect(frame!.x + frame!.width).toBeLessThanOrEqual(vp.width + 0.5);
});

test("keeps the actions in view on a short window and gives touch a full-size remove button", async ({ page, isMobile }) => {
  await serve(page);
  await page.setViewportSize({ width: isMobile ? 390 : 800, height: 420 });
  await page.goto("#queue");
  await press(isMobile, lead(page).getByRole("button", { name: /^Plan work/ }));
  const d = dialog(page);
  await d.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
  await d.getByRole("searchbox", { name: "Issue, URL or search" }).fill("acme/widgets#3 acme/widgets#5");
  await press(isMobile, d.getByRole("button", { name: "Pick 2 typed issues" }));
  await press(isMobile, rules(d));
  for (const at of ["start", "end"] as const) {
    await d.evaluate((el, to) => el.scrollTo(0, to === "end" ? el.scrollHeight : 0), at);
    for (const name of ["Add 1 issue to the queue", "Launch 2 issues now"]) await expect(d.getByRole("button", { name }), `${name} at the ${at}`).toBeInViewport({ ratio: 1 });
  }
  expect(await d.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  const drop = d.getByRole("button", { name: "Remove acme/widgets#3 from the plan" });
  const size = (await drop.boundingBox())!;
  const row = (await d.locator('.pl-item[data-issue="acme/widgets#3"]').boundingBox())!;
  if (isMobile) expect(Math.min(size.width, size.height)).toBeGreaterThanOrEqual(44);
  expect(size.x + size.width).toBeLessThanOrEqual(row.x + row.width + 1);
  await drop.scrollIntoViewIfNeeded();
  await press(isMobile, drop);
  await expect(drop).toHaveCount(0);
});

test("explains an epic, an uncovered issue and a Jira ticket, and opens Launch for the ticket", async ({ page, isMobile }) => {
  const sent = await serve(page);
  await page.goto("#queue");
  const plan = lead(page).getByRole("button", { name: /^Plan work/ });
  await press(isMobile, plan);
  const d = dialog(page);
  const box = d.getByRole("searchbox", { name: "Issue, URL or search" });
  await box.fill("acme/widgets#8 https://github.com/acme/elsewhere/issues/4 PROJ-12");
  await press(isMobile, d.getByRole("button", { name: "Pick 3 typed issues" }));
  await expect(d.locator('.pl-item[data-issue="acme/widgets#8"] [data-part="epic"]')).toContainText("An epic with 2 sub-issues. Here it is one issue");
  const away = d.locator('.pl-item[data-issue="acme/elsewhere#4"]');
  await expect(away.locator('[data-part="state"]')).toContainText("the flow may not cover acme/elsewhere");
  await expect(away.locator('[data-gate="add"]')).toHaveText("Add to the queue: no. It is not in the flow's last read. Read the flow again first.");
  await expect(away.locator('[data-part="alt"]')).toContainText("flow.includeRepos");
  await expect(d.getByRole("button", { name: "Add 1 issue to the queue" })).toBeVisible();
  await expect(d.getByRole("button", { name: "Launch 2 issues now" })).toBeVisible();

  await press(isMobile, d.getByRole("button", { name: "Open PROJ-12 in Launch" }));
  await expect(d).toHaveCount(0);
  const launch = page.getByRole("dialog", { name: /Launch tickets/ });
  await expect(launch.getByRole("textbox", { name: "Issues to launch, one per line" })).toHaveValue("PROJ-12");
  expect(sent).toEqual([]);
});

test("closes on Escape with nothing written and focus back on Plan work", async ({ page }) => {
  const sent = await serve(page);
  await page.goto("#queue");
  const plan = lead(page).getByRole("button", { name: /^Plan work/ });
  await plan.focus();
  await plan.press("Enter");
  const d = dialog(page);
  await d.getByRole("searchbox", { name: "Issue, URL or search" }).fill("acme/widgets#5");
  await page.keyboard.press("Enter");
  await expect(d.locator(".pl-item")).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(d).toHaveCount(0);
  await expect(plan).toBeFocused();
  expect(sent).toEqual([]);
});

const at = (repo: string, n: number, extra: Record<string, unknown> = {}) => node(n, { ...ref(n, repo), id: `${repo}#${n}`, title: `${repo} issue ${n}`, ...extra });

const entry = (repo: string, n: number, status: string, why = "") => ({ ...ref(n, repo), id: `${repo}#${n}`, title: `${repo} issue ${n}`, status, why });

const runOf = (id: string, target: Record<string, string>, slots = 2, state = "active", members = [entry("acme/widgets", 5, "ready")]) => ({
  id,
  target,
  slots,
  state,
  startedAt: "2026-12-16T09:00:00Z",
  updatedAt: "2026-12-16T09:00:00Z",
  progress: { total: 1, running: 0, blocked: 0, ready: 1, waiting: 0, skipped: 0, stalled: 0, done: 0 },
  members,
});

function runView(runs: unknown[] = []) {
  return {
    ...view,
    launch: "ask",
    runs,
    graph: {
      nodes: [
        at("acme/widgets", 5, { track: "core" }),
        at("acme/widgets", 6),
        at("acme/gadgets", 2, { track: "core" }),
        at("acme/widgets", 7, { track: "Core" }),
        at("acme/widgets", 8, { title: "Gizmo epic", subIssues: ["acme/widgets#5", "acme/widgets#6"] }),
        at("beta/widgets", 8, { title: "Gizmo epic", subIssues: ["beta/widgets#9"] }),
        at("beta/widgets", 9),
      ],
      edges: [],
      warnings: [],
    },
  };
}

interface Sent {
  path: string;
  body: Record<string, unknown>;
}

async function serveRuns(page: Page, opts: { runs?: unknown[]; preview: (body: Record<string, unknown>) => Promise<unknown>; start?: (body: Record<string, unknown>) => { reply: unknown; run: unknown; status?: number } }) {
  await serveBoard(page, { ...boardState(), flow: true });
  let runs = opts.runs ?? [];
  const sent: Sent[] = [];
  await page.route(/\/api\/flow(\/.*)?$/, async (route) => {
    const req = route.request();
    const path = new URL(req.url()).pathname;
    if (req.method() === "GET") return route.fulfill({ status: 200, json: runView(runs) });
    const body = (req.postDataJSON() ?? {}) as Record<string, unknown>;
    sent.push({ path, body });
    if (path === "/api/flow/runs/preview") return route.fulfill({ status: 200, json: await opts.preview(body) });
    if (path === "/api/flow/runs" && opts.start) {
      const { reply, run, status } = opts.start(body);
      runs = [...runs, run];
      return route.fulfill({ status: status ?? 200, json: reply });
    }
    return route.fulfill({ status: 500, json: { error: `unexpected ${path}` } });
  });
  return sent;
}

const writes = (sent: Sent[]) => sent.filter((s) => s.path !== "/api/flow/runs/preview");

async function openPlan(page: Page, isMobile: boolean) {
  await page.goto("#queue");
  await press(isMobile, lead(page).getByRole("button", { name: /^Plan work/ }));
  const d = dialog(page);
  await expect(d).toBeVisible();
  return d;
}

test("picks one of two same-titled epics, previews it again on a slot change, ignores the stale reply, and lands on the run", async ({ page, isMobile }) => {
  let release = () => {};
  const firstPreview = new Promise<void>((done) => (release = done));
  const shown = (slots: number) => ({
    slots,
    free: 1,
    optIn: slots === 1 ? [] : [entry("beta/widgets", 9, "start")],
    start: [entry("beta/widgets", 9, "start")],
    wait: slots === 1 ? [] : [entry("beta/widgets", 10, "waiting", "waits on widgets#9")],
    skipped: [],
  });
  const sent = await serveRuns(page, {
    preview: async (b) => {
      if (b.slots === 2) await firstPreview;
      return shown(Number(b.slots));
    },
    start: (b) => ({ reply: { run: { id: "run-7", members: [1] }, optIn: [], preview: shown(Number(b.slots)) }, run: runOf("run-7", { kind: "epic", epic: "beta/widgets#8" }, 1) }),
  });
  const d = await openPlan(page, isMobile);
  await press(isMobile, rules(d));
  await expect(d.getByRole("region", { name: "How work starts" })).toContainText("A flow run takes one epic's open sub-issues or one lane's issues");
  await press(isMobile, rules(d));
  await d.getByRole("searchbox", { name: "Issue, URL or search" }).fill("gizmo epic");
  const runs = d.getByRole("list", { name: "Epics and lanes" });
  await expect(runs.getByRole("button", { name: /^Preview a run of/ })).toHaveCount(2);
  await expect(runs.getByRole("button", { name: /^Preview a run of epic acme\/widgets#8, Gizmo epic/ })).toBeVisible();
  await press(isMobile, runs.getByRole("button", { name: /^Preview a run of epic beta\/widgets#8, Gizmo epic/ }));

  const rd = page.getByRole("dialog", { name: "Launch epic widgets#8" });
  await expect(rd).toContainText("beta/widgets#8: Gizmo epic.");
  const slots = rd.getByRole("spinbutton", { name: "Run slots" });
  await expect.poll(() => sent.map((s) => s.body.slots)).toEqual([2]);
  await slots.fill("1");
  await expect(rd.getByRole("status")).toHaveText("Starts 1 now and 0 as they free.");
  const stale = page.waitForResponse(/\/api\/flow\/runs\/preview$/);
  release();
  const response = await stale;
  expect(response.ok()).toBe(true);
  await response.finished();
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  await expect(rd.getByRole("status")).toHaveText("Starts 1 now and 0 as they free.");
  await expect(rd.locator('[data-part="optin"]')).toHaveCount(0);
  expect(sent.map((s) => s.body)).toEqual([
    { epic: "beta/widgets#8", slots: 2 },
    { epic: "beta/widgets#8", slots: 1 },
  ]);

  await press(isMobile, rd.getByRole("button", { name: "Start run" }));
  await expect(rd).toHaveCount(0);
  await expect(d).toHaveCount(0);
  const row = page.locator('[data-pane="runs"] [data-run="run-7"]');
  await expect(row.locator('[data-act="members"]')).toBeFocused();
  await expect(row.locator('[data-act="members"]')).toHaveAttribute("aria-expanded", "true");
  expect(writes(sent)).toEqual([{ path: "/api/flow/runs", body: { epic: "beta/widgets#8", slots: 1 } }]);
});

test("runs a lane by name among same-named lanes, cancels with nothing written, and shows an open run", async ({ page, isMobile }) => {
  const sent = await serveRuns(page, {
    runs: [runOf("run-2", { kind: "lane", lane: "core" })],
    preview: async (b) => ({ slots: Number(b.slots), free: 1, optIn: [entry("acme/widgets", 7, "start")], start: [entry("acme/widgets", 7, "start")], wait: [], skipped: [] }),
  });
  const d = await openPlan(page, isMobile);
  const box = d.getByRole("searchbox", { name: "Issue, URL or search" });
  await box.fill("core");
  const runs = d.getByRole("list", { name: "Epics and lanes" });
  await expect(runs.locator('[data-target="lane:core"]')).toContainText(/2 open issues in acme\/gadgets and acme\/widgets\s*Run run-2 active/);
  await expect(runs.locator('[data-target="lane:Core"]')).toContainText("1 open issue in acme/widgets");

  await box.fill("Core");
  await box.press("Enter");
  const rd = page.getByRole("dialog", { name: "Launch lane Core" });
  await expect(rd.locator('[data-part="optin"]')).toContainText("acme/widgets issue 7");
  await expect(rd.getByRole("status")).toHaveText("Starts 1 now and 0 as they free. Opts in 1 first.");
  if (isMobile) await rd.getByRole("button", { name: "Close" }).tap();
  else await page.keyboard.press("Escape");
  await expect(rd).toHaveCount(0);
  await expect(d).toBeVisible();
  await expect(box).toBeFocused();

  await box.fill("core");
  await press(isMobile, runs.locator('[data-target="lane:core"]').getByRole("button", { name: "Show run run-2" }));
  await expect(d).toHaveCount(0);
  await expect(page.locator('[data-pane="runs"] [data-run="run-2"] [data-act="members"]')).toBeFocused();
  expect(sent.map((s) => s.body)).toEqual([{ lane: "Core", slots: 2 }]);
  expect(writes(sent)).toEqual([]);
});

test("shows a partial start when the flow changed and an opt-in failed, then lands on the run", async ({ page, isMobile }) => {
  const shown = { slots: 2, free: 1, optIn: [entry("acme/widgets", 5, "start")], start: [entry("acme/widgets", 5, "start")], wait: [entry("acme/gadgets", 2, "waiting", "waits on a free run slot")], skipped: [] };
  const got = { ...shown, start: [entry("acme/widgets", 5, "start"), entry("acme/gadgets", 2, "start")], wait: [] };
  const sent = await serveRuns(page, {
    preview: async () => shown,
    start: () => ({
      reply: { run: { id: "run-8", members: [{ repo: "acme/gadgets", number: 2 }] }, optIn: [{ issue: "acme/widgets#5", status: "error", error: "GitHub refused the label" }], preview: got },
      run: runOf("run-8", { kind: "lane", lane: "core" }, 2, "active", [entry("acme/gadgets", 2, "running")]),
    }),
  });
  const d = await openPlan(page, isMobile);
  await d.getByRole("searchbox", { name: "Issue, URL or search" }).fill("core");
  await press(isMobile, d.getByRole("list", { name: "Epics and lanes" }).getByRole("button", { name: /^Preview a run of lane core:/ }));
  const rd = page.getByRole("dialog", { name: "Launch lane core" });
  await expect(rd).toContainText("Its issues are in acme/gadgets, acme/widgets.");
  await expect(rd.getByRole("status")).toHaveText("Starts 1 now and 1 as it frees. Opts in 1 first.");
  await press(isMobile, rd.getByRole("button", { name: "Start run" }));
  const out = rd.locator('[data-part="outcome"]');
  await expect(out).toContainText("The flow changed after the preview: acme/gadgets#2 now starts at once.");
  await expect(out).toContainText("acme/widgets#5 could not be opted in, so it stays out of the run: GitHub refused the label.");
  await expect(rd.getByRole("status")).toHaveText("Started flow run run-8 for lane core with 1 issue. 1 could not be opted in and stay out of the run.");
  await expect(rd.getByRole("button", { name: "Start run" })).toHaveCount(0);
  await press(isMobile, rd.getByRole("button", { name: "Show run run-8" }));
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.locator('[data-pane="runs"] [data-run="run-8"] [data-act="members"]')).toBeFocused();
  await expect(page.locator('[data-pane="runs"] [data-run="run-8"] .run-mem')).toContainText("acme/gadgets issue 2");
  expect(writes(sent)).toEqual([{ path: "/api/flow/runs", body: { lane: "core", slots: 2 } }]);
});

test("keeps Start run off for an epic with no eligible sub-issue, picked by its URL", async ({ page, isMobile }) => {
  const sent = await serveRuns(page, {
    preview: async () => ({ slots: 2, free: 1, optIn: [], start: [], wait: [], skipped: [entry("acme/widgets", 5, "skipped", "A ticket is already running for it."), entry("acme/widgets", 6, "skipped", "Closed.")] }),
  });
  const d = await openPlan(page, isMobile);
  const box = d.getByRole("searchbox", { name: "Issue, URL or search" });
  await box.fill("https://github.com/acme/widgets/issues/8");
  await press(isMobile, d.getByRole("button", { name: "Pick https://github.com/acme/widgets/issues/8" }));
  const item = d.locator('.pl-item[data-issue="acme/widgets#8"]');
  await expect(item.locator('[data-part="epic"]')).toContainText("A flow run launches its open sub-issues instead.");
  await press(isMobile, item.getByRole("button", { name: "Preview a run of epic acme/widgets#8" }));
  const rd = page.getByRole("dialog", { name: "Launch epic widgets#8" });
  await expect(rd.getByRole("status")).toHaveText("Nothing here can run: every issue is skipped.");
  await expect(rd.locator('[data-part="skip"]')).toContainText("A ticket is already running for it.");
  const go = rd.getByRole("button", { name: "Start run" });
  await expect(go).toHaveAttribute("aria-disabled", "true");
  if (isMobile) await go.tap({ force: true });
  else await press(false, go);
  await expect(rd).toBeVisible();
  await press(isMobile, rd.getByRole("button", { name: "Close" }));
  await expect(rd).toHaveCount(0);
  await expect(d).toBeVisible();
  expect(writes(sent)).toEqual([]);
});

test("reports a start the service refused after every opt-in failed, previews again, and Back closes only the preview", async ({ page, isMobile }) => {
  const shown = { slots: 2, free: 1, optIn: [entry("acme/widgets", 5, "start")], start: [entry("acme/widgets", 5, "start")], wait: [], skipped: [] };
  const sent = await serveRuns(page, {
    preview: async () => shown,
    start: () => ({ status: 400, reply: { error: "nothing to run: no issue in lane core could be opted in" }, run: runOf("run-5", { kind: "lane", lane: "core" }, 2, "cancelled") }),
  });
  const d = await openPlan(page, isMobile);
  const box = d.getByRole("searchbox", { name: "Issue, URL or search" });
  await box.fill("core");
  await box.press("Enter");
  const rd = page.getByRole("dialog", { name: "Launch lane core" });
  await expect(rd.getByRole("status")).toHaveText("Starts 1 now and 0 as they free. Opts in 1 first.");
  await press(isMobile, rd.getByRole("button", { name: "Start run" }));
  await expect.poll(() => sent.filter((s) => s.path === "/api/flow/runs/preview").length).toBe(2);
  await expect(rd.getByRole("status")).toHaveText("Could not start the run: nothing to run: no issue in lane core could be opted in. The preview runs again first. Starts 1 now and 0 as they free. Opts in 1 first.");
  await expect(rd.getByRole("button", { name: "Start run" })).not.toHaveAttribute("aria-disabled", "true");
  await expect(page.locator('[data-pane="runs"] [data-act="history"]')).toContainText("1 finished");

  await page.goBack();
  await expect(rd).toHaveCount(0);
  await expect(d).toBeVisible();
  await page.goBack();
  await expect(d).toHaveCount(0);
  expect(writes(sent)).toEqual([{ path: "/api/flow/runs", body: { lane: "core", slots: 2 } }]);
});
