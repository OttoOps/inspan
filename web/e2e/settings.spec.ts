import { expect, test, type Page, type Request } from "@playwright/test";
import { choice, role, target } from "../src/test/launchOverrides";
import type { LaunchChoice } from "../src/api/generated/LaunchChoice";
import { boardState, fromMenu, gateCards, liveStream, menuItem, serveBoard, watchCsp } from "./board";

const DEFAULTS = {
  board: { feed: 200, undoSecs: 5, settleAfterHours: 24, layout: "dispatch", openLinks: "desktop", remote: { mode: "off", allowUsers: [], requirePairing: false, settingsUsers: [] } },
  maxTicketsTotal: 6,
  maxConcurrentRuns: 4,
  link: { down: 10, miss: 3, stall: 30 },
  wake: ["event", "gate"],
  deny: [],
  upstreams: [],
};
const FILE = { board: { feed: 150 }, maxConcurrentRuns: 8 };
const SETTINGS = { path: "/home/me/.config/inspan/config.json", revision: "r1", file: FILE, values: FILE, defaults: DEFAULTS, running: FILE, restart: null, errors: [] };
const MODELS = {
  instanceLabels: { "codex-a": "Codex A" },
  providers: [{ id: "codex-a", driver: "codex", models: [{ id: "gpt-5", efforts: ["low", "high"] }] }],
  pools: [],
  ticket: { mode: "model", instanceId: "codex-a", provider: "codex-a", model: "gpt-5", effort: "high", source: "default" },
  worker: null,
  ask: { mode: "model", instanceId: "codex-a", provider: "codex-a", model: "gpt-5", source: "default" },
};
const WORKFLOW = {
  configPath: "/home/me/.config/inspan/workflow.json",
  configError: null,
  configProblems: [],
  slots: {
    review: { set: true, value: "code-review", line: "review: code-review [user]" },
    passes: { set: false, value: [], line: "passes: none" },
    credentials: { set: false, value: [], line: "credentials: none" },
    delivery: { set: false, value: "merge", line: "delivery: merge" },
    reviewer: {
      set: false,
      value: null,
      line: "model reviewer: unset (the review skill's own default) [default]",
      skillDefault: "gpt-6.2-sol effort high on codex",
    },
    reviewArgs: { set: false, value: null, line: "args: none [user]", skill: "code-review" },
  },
  skills: [{ name: "code-review" }, { name: "sol-loop" }],
  repoOverrides: [],
};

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

type Sent = { method: string; path: string; body: unknown }[];
const record = (sent: Sent, req: Request) => sent.push({ method: req.method(), path: new URL(req.url()).pathname, body: req.postDataJSON() });

async function serve(page: Page) {
  const sent: Sent = [];
  await serveBoard(page, boardState());
  await page.route(/\/api\/models(\/\w+)?$/, (route) => {
    if (route.request().method() === "GET") return route.fulfill({ status: 200, json: MODELS });
    record(sent, route.request());
    return route.fulfill({ status: 200, json: { ...MODELS, ticket: { ...MODELS.ticket, effort: "low", source: "user" } } });
  });
  await page.route(/\/api\/settings$/, (route) => {
    if (route.request().method() === "GET") return route.fulfill({ status: 200, json: SETTINGS });
    record(sent, route.request());
    return route.fulfill({ status: 200, json: { revision: "r2", restart: ["maxConcurrentRuns"], warnings: [] } });
  });
  await page.route(/\/api\/settings\/pools$/, (route) => route.fulfill({ status: 200, json: { pools: [] } }));
  await page.route(/\/api\/settings\/workflow(\/\w+)?$/, (route) => {
    if (route.request().method() !== "GET") record(sent, route.request());
    return route.fulfill({ status: 200, json: WORKFLOW });
  });
  return sent;
}

async function section(page: Page, isMobile: boolean, name: string, value: string) {
  const dlg = page.getByRole("dialog", { name: "Settings" });
  if (!isMobile) return dlg.getByRole("tab", { name, exact: true }).click();
  const index = dlg.getByRole("navigation", { name: "All settings" });
  const picker = dlg.getByRole("combobox", { name: "Settings section" });
  await expect(index.or(picker)).toBeVisible();
  if (await picker.isVisible()) return picker.selectOption(value);
  const row = index.locator(`[data-settings-destination="${value}"]`);
  if (!await row.isVisible()) await index.locator("summary").click();
  await row.click();
}

test("starts with choices, goes straight to a setting and returns to the same place", async ({ page, isMobile }) => {
  const sent = await serve(page);
  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  const home = dlg.getByRole("navigation", { name: isMobile ? "All settings" : "Settings shortcuts" });
  await expect(home).toBeVisible();
  await expect(dlg.locator("#settings-panels :is(input, select, textarea):visible")).toHaveCount(0);
  await expect(dlg.getByRole("button", { name: /Save|Reset/ })).toHaveCount(0);
  const back = dlg.getByRole("button", { name: "Back to all settings" });
  const overview = dlg.getByRole("tab", { name: "Overview" });
  if (isMobile) {
    await expect(dlg.getByRole("heading", { name: "Settings", exact: true })).toBeFocused();
    await home.getByRole("button", { name: /^Board defaults/ }).tap();
  } else {
    await expect(overview).toBeFocused();
    await home.getByRole("button", { name: /^Undo window 5 seconds/ }).click();
    await expect(dlg.getByRole("spinbutton", { name: "Undo window" })).toBeFocused();
  }
  const undo = dlg.getByRole("spinbutton", { name: "Undo window" });
  await undo.fill("9");
  await (isMobile ? back : overview).click();
  if (isMobile) {
    const board = home.getByRole("button", { name: /^Board defaults.*Unsaved/ });
    await expect(board).toBeFocused();
    await board.tap();
  } else {
    await home.getByRole("button", { name: /^Undo window 9 seconds/ }).click();
  }
  await expect(undo).toHaveValue("9");
  await dlg.getByRole("button", { name: "Discard changes" }).click();
  await expect(dlg.locator("#settings-status")).toBeFocused();
  await (isMobile ? back : overview).click();
  if (isMobile) {
    await home.locator("summary").tap();
    const tools = home.getByRole("button", { name: /^Tools & upstreams/ });
    await tools.tap();
    await expect(dlg.getByRole("combobox", { name: "Settings section" })).toHaveValue("upstreams");
    await back.tap();
    await expect(tools).toBeFocused();
    await expect(tools).toBeInViewport();
  } else {
    await home.getByRole("button", { name: /^Ticket launches Codex A/ }).click();
    await expect(dlg.getByRole("region", { name: "Ticket launches" }).locator('[aria-pressed="true"]')).toBeFocused();
    await overview.click();
    await home.getByRole("button", { name: /^Compact rows/ }).click();
    await expect(dlg.getByRole("switch", { name: "Compact rows" })).toBeFocused();
  }
  expect(sent).toEqual([]);
});

test("keeps overview and a pending edit across phone and desktop navigation", async ({ page }) => {
  await serve(page);
  await page.setViewportSize({ width: 390, height: 775 });
  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  const index = dlg.getByRole("navigation", { name: "All settings" });
  await index.getByRole("button", { name: /^Launch models/ }).click();
  const ticket = dlg.getByRole("region", { name: "Ticket launches" });
  await ticket.getByRole("button", { name: "Change" }).click();
  const effort = ticket.getByRole("combobox", { name: "Effort" });
  await effort.selectOption("low");
  await dlg.getByRole("button", { name: "Back to all settings" }).click();
  await expect(index.getByRole("button", { name: /^Launch models.*Unsaved/ })).toBeFocused();
  await page.setViewportSize({ width: 1180, height: 810 });
  await expect(dlg.getByRole("tab", { name: "Launches" })).toHaveAccessibleDescription("Unsaved changes");
  await dlg.getByRole("button", { name: /^Ticket launches Codex A/ }).click();
  await expect(effort).toHaveValue("low");
});

test("reveals a matched field and keeps drafts and errors visible when collapsed", async ({ page, isMobile }) => {
  const sent = await serve(page);
  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await section(page, isMobile, "Board", "board");
  const summary = dlg.locator("summary").filter({ hasText: "Move to Settled" });
  await expect(summary).toContainText("24 hours");
  const settle = dlg.getByRole("spinbutton", { name: "Settle after" });
  await expect(settle).toBeHidden();
  const search = dlg.getByRole("combobox", { name: "Search settings" });
  await search.fill("board.settleAfterHours");
  await search.press("Enter");
  await expect(settle).toBeFocused();
  await settle.fill("0");
  await summary.click();
  await expect(summary).toContainText("Never");
  await expect(summary).toContainText("Unsaved");
  await dlg.getByRole("button", { name: "Change only this browser" }).click();
  await expect(dlg.locator("#pref-layout")).toBeFocused();
  await dlg.getByRole("button", { name: "Change the board default" }).click();
  await expect(dlg.getByRole("radio", { name: "Dispatch" })).toBeFocused();
  await expect(settle).toBeHidden();
  await expect(summary).toContainText("Unsaved");
  await summary.click();
  await expect(settle).toHaveValue("0");
  await settle.fill("-1");
  await summary.click();
  await expect(summary).toContainText("Needs attention");
  await dlg.getByRole("button", { name: "Save settings" }).click();
  await expect(settle).toBeFocused();
  await expect(settle).toHaveAttribute("aria-invalid", "true");
  await settle.fill("12");
  await dlg.getByRole("button", { name: "Save settings" }).click();
  await expect.poll(() => sent[0]?.body).toMatchObject({ file: { board: { feed: 150, settleAfterHours: 12 } } });
  expect(sent).toHaveLength(1);
});

test("changes short choices by keyboard, returns focus on reset and opens active permissions", async ({ page, isMobile }) => {
  const sent = await serve(page);
  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await section(page, isMobile, "Board", "board");
  const layout = dlg.getByRole("group", { name: "Default layout" });
  const dispatch = layout.getByRole("radio", { name: "Dispatch" });
  await dispatch.press("ArrowRight");
  await expect(layout.getByRole("radio", { name: "Workspace" })).toBeChecked();
  await dlg.getByRole("button", { name: "Reset Default layout to Dispatch" }).click();
  await expect(dispatch).toBeFocused();
  await expect(dispatch).toBeChecked();
  await expect(dlg.getByRole("button", { name: "Save settings" })).toBeHidden();
  const search = dlg.getByRole("combobox", { name: "Search settings" });
  await search.fill("board.remote.mode");
  await search.press("Enter");
  const mode = dlg.getByRole("group", { name: "Remote access mode" });
  await expect(mode.getByRole("radio", { name: "Off" })).toBeFocused();
  const active = dlg.getByText(/Only allowed logins/);
  await expect(active).toBeHidden();
  await mode.getByRole("radio", { name: "Tailscale" }).check();
  await expect(active).toBeVisible();
  await expect(dlg.getByText(/Removed users keep access/)).toBeVisible();
  expect(sent).toHaveLength(0);
});

test("finds a nested reviewer, preserves edits and clears search before closing Settings", async ({ page, isMobile }) => {
  const sent = await serve(page);
  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  const search = dlg.getByRole("combobox", { name: "Search settings" });
  await expect(search).toBeVisible();
  await expect(dlg.getByRole("button", { name: "Save settings" })).toBeHidden();
  if (isMobile) await search.tap();
  else await page.keyboard.press("/");
  await expect(search).toBeFocused();
  await search.fill("reviewer model");
  const match = dlg.getByRole("option", { name: /Reviewer model.*Workflow/ });
  if (isMobile) await match.tap();
  else await search.press("Enter");
  const reviewer = dlg.getByRole("heading", { name: "Reviewer model" });
  await expect(reviewer).toBeFocused();
  await expect(reviewer).toBeInViewport();
  await expect(dlg.getByRole("button", { name: "Add reviewer" })).toBeVisible();
  const skill = dlg.getByRole("combobox", { name: "Review skill" });
  await skill.selectOption("sol-loop");
  await dlg.getByRole("button", { name: "Expand all" }).click();
  await dlg.getByRole("button", { name: "Collapse all" }).click();
  await expect(skill).toBeHidden();
  await expect(dlg.getByRole("region", { name: "Review" }).getByText("Unsaved")).toBeVisible();
  await search.fill("board.feed");
  await search.press("Enter");
  const feed = dlg.getByRole("spinbutton", { name: "Activity feed" });
  await expect(feed).toBeFocused();
  await feed.fill("52");
  await search.fill("review");
  await search.press("Enter");
  await expect(skill).toBeFocused();
  await expect(skill).toHaveValue("sol-loop");
  await expect(dlg.locator("#settings-status")).toContainText("Unsaved changes");
  await search.fill("activity feed");
  await search.press("Enter");
  await expect(feed).toHaveValue("52");
  await search.fill("no matches for this");
  await expect(dlg.getByText(/No matches/)).toBeVisible();
  await search.press("Escape");
  await expect(search).toHaveValue("");
  await expect(dlg).toBeVisible();
  await search.press("Escape");
  await expect(dlg.getByRole("button", { name: "Keep editing" })).toBeFocused();
  expect(sent).toEqual([]);
});

test("can compare all saved launch choices and jump to the worker without dropping a draft", async ({ page, isMobile }) => {
  const sent = await serve(page);
  const pool = { name: "primary", model: "gpt-5", effort: "high", driver: "codex", members: [{ instanceId: "codex-a" }] };
  const workerModel = { mode: "pool", pool: pool.name, model: pool.model, effort: pool.effort, source: "user", members: [{ instanceId: "codex-a", status: "ready" }] };
  await page.route(/\/api\/models$/, (r) => r.fulfill({ json: { ...MODELS, pools: [pool], worker: workerModel } }));
  await page.goto("./");
  await fromMenu(page, "Settings");
  await section(page, isMobile, "Launches", "launches");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  const worker = dlg.getByRole("region", { name: "Worker launches" });
  const ticket = dlg.getByRole("region", { name: "Ticket launches" });
  const ask = dlg.getByRole("region", { name: "Ask box" });
  const search = dlg.getByRole("combobox", { name: "Search settings" });
  await expect(worker.getByText("pool primary (gpt-5 · high)")).toBeVisible();
  await expect(worker.getByText("Codex A")).toBeVisible();
  for (const row of [ticket, worker, ask]) {
    await expect(row.getByRole("button", { name: "Change" })).toBeInViewport();
    await expect(row.getByRole("button", { name: "Pool", exact: true })).toBeHidden();
  }
  await ticket.getByRole("button", { name: "Change" }).click();
  const effort = ticket.getByRole("combobox", { name: "Effort" });
  await effort.selectOption("low");
  await search.fill("models.worker");
  await search.press("Enter");
  const mode = worker.getByRole("button", { name: "Pool", exact: true });
  await expect(mode).toBeFocused();
  await expect(mode).toBeInViewport();
  await expect(worker.getByText(/Source: user config\.$/)).toBeVisible();
  await worker.getByRole("button", { name: "Manage pools" }).click();
  await expect(dlg.getByRole("textbox", { name: "New pool name" })).toBeVisible();
  await search.fill("models.worker");
  await search.press("Enter");
  await expect(mode).toBeFocused();
  await expect(mode).toBeVisible();
  await expect(effort).toHaveValue("low");
  await expect(effort).toBeVisible();
  const unsaved = ticket.getByRole("region", { name: "Unsaved change" });
  await expect(unsaved).toContainText("Codex A · gpt-5 · high");
  await expect(unsaved).toContainText("Codex A · gpt-5 · low");
  await expect(ticket.getByRole("button", { name: "Editing" })).toBeDisabled();
  await worker.getByRole("button", { name: "Done" }).click();
  await expect(mode).toBeHidden();
  await expect(effort).toBeVisible();
  await unsaved.getByRole("button", { name: "Discard" }).click();
  await expect(effort).toHaveValue("high");
  await ticket.getByRole("button", { name: "Done" }).click();
  await expect(effort).toBeHidden();
  expect(sent).toEqual([]);
});

test("keeps a model edit through a narrow window and a return to desktop", async ({ page }) => {
  const sent = await serve(page);
  await page.setViewportSize({ width: 1280, height: 850 });
  await page.goto("./");
  await fromMenu(page, "Settings");
  await section(page, false, "Launches", "launches");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  const ticket = dlg.getByRole("region", { name: "Ticket launches" });
  const worker = dlg.getByRole("region", { name: "Worker launches" });
  await ticket.getByRole("button", { name: "Change" }).click();
  const effort = ticket.getByRole("combobox", { name: "Effort" });
  await effort.selectOption("low");
  await page.setViewportSize({ width: 820, height: 850 });
  await expect(ticket.getByRole("region", { name: "Unsaved change" })).toBeVisible();
  await expect(effort).toHaveValue("low");
  await worker.getByRole("button", { name: "Change" }).click();
  await expect(effort).toBeVisible();
  await page.setViewportSize({ width: 1280, height: 850 });
  await expect(effort).toHaveValue("low");
  await expect(worker.getByRole("button", { name: "Specific model" })).toBeVisible();
  expect(sent).toEqual([]);
});

test("finds an exact pool member and opens only its pool", async ({ page }) => {
  const sent = await serve(page);
  const pool = { driver: "codex", model: "gpt-5", members: [{ instanceId: "codex-a" }] };
  const file = { ...FILE, pools: { fast: pool, spare: pool } };
  await page.route(/\/api\/settings$/, (r) => r.fulfill({ json: { ...SETTINGS, file, values: file, running: file } }));
  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  const search = dlg.getByRole("combobox", { name: "Search settings" });
  await search.fill("spare reserve");
  await dlg.getByRole("option", { name: /Reserve.*spare · Member 1/ }).click();
  const selected = dlg.getByRole("region", { name: "spare" });
  const reserve = selected.getByLabel("Reserve", { exact: true });
  await expect(reserve).toBeFocused();
  await expect(reserve).toBeInViewport();
  await expect(dlg.getByRole("region", { name: "fast" }).getByLabel("Reserve", { exact: true })).toBeHidden();
  await reserve.fill("27");
  await selected.locator("summary").click();
  await expect(selected.getByText("Unsaved")).toBeVisible();
  await search.fill("pools.spare.members.0.reserve");
  await search.press("Enter");
  await expect(reserve).toHaveValue("27");
  await expect(reserve).toBeFocused();
  await dlg.getByRole("button", { name: "New pool" }).click();
  await expect(dlg.getByLabel("New pool name")).toBeFocused();
  await dlg.getByRole("button", { name: "Instance reserves" }).click();
  await expect(dlg.getByRole("heading", { name: "Instance reserves" })).toBeFocused();
  expect(sent).toEqual([]);
});

test("saves a ticket model, a service setting and a workflow slot from Settings", async ({ page, isMobile }) => {
  const sent = await serve(page);
  await page.goto("./");
  const open = page.getByRole("button", { name: "Menu", exact: true });
  await fromMenu(page, "Settings");
  await section(page, isMobile, "Launches", "launches");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await expect(dlg).toBeVisible();
  await expect(dlg.locator("#settings-path")).toHaveText("Shared launch defaults");

  const ticket = dlg.getByRole("region", { name: "Ticket launches" });
  await ticket.getByRole("button", { name: "Change" }).click();
  await ticket.getByRole("combobox", { name: "Effort" }).selectOption("low");
  await ticket.getByRole("button", { name: "Save ticket model" }).click();
  await expect(ticket.getByText("Saved.")).toBeVisible();
  expect(sent.find((s) => s.path === "/api/models/ticket")).toEqual({
    method: "PUT",
    path: "/api/models/ticket",
    body: { mode: "model", provider: "codex-a", model: "gpt-5", effort: "low" },
  });

  await section(page, isMobile, "Board", "board");
  if (isMobile) {
    await expect(dlg.getByText("Shared board · Save to apply")).toBeVisible();
    await section(page, isMobile, "All keys", "json");
    await expect(dlg.getByText(SETTINGS.path, { exact: true })).toBeVisible();
    await section(page, isMobile, "Board", "board");
  } else await expect(dlg.getByText(SETTINGS.path, { exact: true })).toBeVisible();
  const feed = dlg.getByRole("spinbutton", { name: "Activity feed" });
  await feed.fill("120");
  await expect(dlg.getByRole("status").filter({ hasText: "Unsaved changes" })).toBeVisible();
  await dlg.getByRole("button", { name: "Save settings" }).click();
  await expect(dlg.getByRole("status").filter({ hasText: "Saved. Waiting for a restart: maxConcurrentRuns." })).toBeVisible();
  await expect(dlg.locator("#settings-status")).toBeFocused();
  const put = sent.find((s) => s.path === "/api/settings");
  expect(put?.method).toBe("PUT");
  expect(put?.body).toMatchObject({ revision: "r1", file: { board: { feed: 120 }, maxConcurrentRuns: 8 } });

  await section(page, isMobile, "Workflow", "workflow");
  const review = dlg.getByRole("region", { name: "Review" });
  await review.locator("summary").first().click();
  await review.getByRole("combobox", { name: "Review skill" }).selectOption("sol-loop");
  await review.getByRole("button", { name: "Save review", exact: true }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/review")).toEqual({
    method: "PUT",
    path: "/api/settings/workflow/review",
    body: { value: "sol-loop" },
  });

  await expect(review.getByText("Reviewer · Skill default")).toBeVisible();
  await review.getByText("View resolved configuration").click();
  await expect(review.getByText(/model reviewer: unset/)).toBeVisible();
  const reviewer = review.getByRole("group", { name: "Reviewer model" });
  await reviewer.getByRole("button", { name: "Add reviewer" }).click();
  await reviewer.getByRole("group", { name: "Reviewer 1" }).getByRole("combobox", { name: "Effort" }).selectOption("low");
  await reviewer.getByRole("button", { name: "Save reviewer model" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/reviewer")).toEqual({
    method: "PUT",
    path: "/api/settings/workflow/reviewer",
    body: { value: [{ mode: "model", provider: "codex-a", model: "gpt-5", effort: "low" }] },
  });

  const args = review.getByRole("group", { name: "Review arguments" });
  await args.getByRole("textbox", { name: "Arguments" }).fill("--strict");
  await args.getByRole("button", { name: "Save review arguments" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/reviewArgs")).toEqual({
    method: "PUT",
    path: "/api/settings/workflow/reviewArgs",
    body: { value: { skill: "code-review", args: "--strict" } },
  });

  await page.keyboard.press("Escape");
  await expect(dlg).toBeHidden();
  await expect(open).toBeFocused();
});

test("saves how long a ticket may sit idle before it frees its slots", async ({ page, isMobile }) => {
  const sent = await serve(page);
  const file = { flow: { maxTickets: 2, idleReleaseMinutes: 45 } };
  const defaults = { ...DEFAULTS, flow: null };
  await page.route(/\/api\/settings$/, (route) =>
    route.request().method() === "GET" ? route.fulfill({ status: 200, json: { ...SETTINGS, file, values: file, defaults } }) : route.fallback());
  await page.goto("./");
  await fromMenu(page, "Settings");
  await section(page, isMobile, "Flow queue", "flow");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  const minutes = dlg.getByRole("spinbutton", { name: "Release idle slots after" });
  await expect(minutes).toHaveValue("45");

  await minutes.fill("90");
  await dlg.getByRole("button", { name: "Save settings" }).click();

  await expect.poll(() => sent.find((s) => s.path === "/api/settings")).toEqual({
    method: "PUT",
    path: "/api/settings",
    body: { revision: "r1", file: { flow: { maxTickets: 2, idleReleaseMinutes: 90 } } },
  });
});

test("adds a per-repo override from Settings > Workflow", async ({ page, isMobile }) => {
  const sent = await serve(page);
  const withRepos = {
    ...WORKFLOW,
    modelsRev: 4,
    modelsSession: "s1",
    repoOverrides: [{ slot: "passes", source: ".inspan.json", layer: "repo", title: "widgets", repo: "acme/widgets", line: "passes: sol-loop [.inspan.json]" }],
    shadowedOverrides: [],
    userRepos: [{ key: "acme/gizmo", value: { passes: "code-review" }, errors: [{ slot: "passes", error: 'workflow.json.repos["acme/gizmo"].passes: must be a list' }] }],
    repoChoices: [
      { key: "acme/widgets", title: "widgets", kind: "project" },
      { key: "acme/gadgets", title: null, kind: "ticket" },
    ],
  };
  await page.route(/\/api\/settings\/workflow$/, (route) => route.fulfill({ status: 200, json: withRepos }));
  await page.route(/\/api\/settings\/workflow\/repos\/\w+$/, (route) => {
    record(sent, route.request());
    return route.fulfill({ status: 200, json: { ...withRepos, modelsRev: 5 } });
  });
  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await section(page, isMobile, "Workflow", "workflow");
  const passes = dlg.getByRole("region", { name: "Passes" });
  await expect(passes.getByText("Needs attention", { exact: true })).toBeVisible();
  await expect(passes.getByText("Per-repo overrides (2)")).toBeVisible();
  await expect(passes.getByText('workflow.json.repos["acme/gizmo"].passes: must be a list')).toBeVisible();
  await expect(passes.getByText(".inspan.json (read-only)")).toBeVisible();
  await passes.getByRole("button", { name: "Add override" }).click();
  const editor = passes.getByRole("group", { name: "Add a repository override" });
  await editor.getByRole("combobox", { name: "Repository" }).selectOption("acme/gadgets");
  await editor.getByRole("combobox", { name: "Pass to add" }).selectOption("sol-loop");
  await editor.getByRole("button", { name: "Add pass" }).click();
  await editor.getByRole("button", { name: "Save override" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/repos/passes")).toEqual({
    method: "PUT",
    path: "/api/settings/workflow/repos/passes",
    body: { repo: "acme/gadgets", value: ["sol-loop"], rev: 4, session: "s1" },
  });
  await expect(passes.getByText("Saved the passes override for acme/gadgets.")).toBeVisible();
});

test("edits tiers and repo role bindings from Settings > Workflow", async ({ page, isMobile }) => {
  const sent = await serve(page);
  const modelsWithPool = {
    ...MODELS,
    pools: [{ name: "opus", driver: "claudeAgent", model: "claude-opus-5-5", effort: "high", strategy: "round-robin", members: [{ instanceId: "claude-a" }] }],
  };
  let rev = 4;
  let tiers: Record<string, unknown>[] = [
    {
      name: "senior",
      builtin: true,
      set: false,
      editable: true,
      value: null,
      default: { model: "claude-opus-5-5", effort: "high" },
      defaultLine: "claude-opus-5-5 effort high",
      source: "built-in tier",
      target: "claude-opus-5-5 effort high",
      line: "claude-opus-5-5 effort high",
      problems: [],
    },
    {
      name: "mid",
      builtin: true,
      set: false,
      editable: true,
      value: null,
      default: { model: "claude-sonnet-5-5" },
      defaultLine: "claude-sonnet-5-5",
      source: "built-in tier",
      target: "claude-sonnet-5-5",
      line: "claude-sonnet-5-5",
      problems: [],
    },
    {
      name: "fast",
      builtin: true,
      set: false,
      editable: true,
      value: null,
      default: { model: "claude-haiku-5-5" },
      defaultLine: "claude-haiku-5-5",
      source: "built-in tier",
      target: "claude-haiku-5-5",
      line: "claude-haiku-5-5",
      problems: [],
    },
  ];
  let roles: Record<string, unknown>[] = [
    {
      projectId: "p-widgets",
      title: "Widgets",
      repo: "acme/widgets",
      key: "acme/widgets",
      editable: true,
      catalog: ".inspan.json",
      roles: [
        {
          role: "design",
          description: "System architect",
          side: "worker",
          needs: ["long-context"],
          tier: "senior",
          seats: 1,
          minFamilies: 1,
          binding: null,
          source: "default",
          via: "models.worker",
          target: "gpt-5 effort high on codex-a",
          line: "role design: worker side, tier senior; models.worker: gpt-5 effort high on codex-a [default]",
          info: ["role design: the built-in default for tier senior cannot run, so it resolves through models.worker"],
          problems: ["role design: needs long-context"],
          warnings: [],
        },
      ],
      unusedBindings: [
        {
          role: "legacy",
          binding: { tier: "fast" },
          editable: true,
          unused: true,
          warning: 'workflow.json.repos["acme/widgets"].roles.legacy: .inspan.json declares no role \'legacy\', so this binding is unused',
          problems: [],
        },
      ],
      problems: [],
    },
  ];
  const currentView = () => ({ ...WORKFLOW, modelsRev: rev, modelsSession: "s1", tiers, tiersProblems: [], roles });

  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: modelsWithPool }));
  await page.route(/\/api\/settings\/workflow$/, (route) => route.fulfill({ status: 200, json: currentView() }));
  await page.route(/\/api\/settings\/workflow\/tiers$/, (route) => {
    record(sent, route.request());
    const body = route.request().postDataJSON() as { tier: string; value?: unknown };
    rev += 1;
    if (route.request().method() === "PUT" && body.tier === "deep") {
      tiers = [
        ...tiers,
        {
          name: "deep",
          builtin: false,
          set: true,
          editable: true,
          value: { pool: "opus" },
          default: null,
          defaultLine: null,
          source: "user tier",
          target: "pool opus",
          line: "pool opus",
          problems: [],
        },
      ];
    }
    return route.fulfill({ status: 200, json: currentView() });
  });
  await page.route(/\/api\/settings\/workflow\/repos\/roles$/, (route) => {
    record(sent, route.request());
    const body = route.request().postDataJSON() as { repo: string; role: string; value?: unknown };
    rev += 1;
    if (route.request().method() === "PUT" && body.role === "design") {
      roles = [
        {
          ...roles[0],
          roles: [
            {
              ...(roles[0]!.roles as Record<string, unknown>[])[0],
              binding: { tier: "deep" },
              source: "user tier",
              via: "tiers.deep",
              target: "pool opus",
              info: [],
              problems: [],
            },
          ],
        },
      ];
    } else if (route.request().method() === "DELETE" && body.role === "legacy") {
      roles = [{ ...roles[0], unusedBindings: [] }];
    }
    return route.fulfill({ status: 200, json: currentView() });
  });

  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await section(page, isMobile, "Workflow", "workflow");

  // Add a custom tier pointing at pool "opus".
  const tiersSec = dlg.getByRole("region", { name: "Tiers" });
  await dlg.getByRole("button", { name: "Expand all" }).click();
  await expect(tiersSec.getByText("claude-opus-5-5 effort high")).toBeVisible();
  await tiersSec.getByRole("button", { name: "Add tier" }).click();
  const tierEd = tiersSec.getByRole("group", { name: "Add a custom tier" });
  await tierEd.getByRole("textbox", { name: "Tier name" }).fill("deep");
  await tierEd.getByRole("button", { name: "Pool" }).click();
  await tierEd.getByRole("button", { name: "Save tier" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/tiers")).toEqual({
    method: "PUT",
    path: "/api/settings/workflow/tiers",
    body: { tier: "deep", value: { mode: "pool", pool: "opus" }, rev: 4, session: "s1" },
  });
  await expect(tiersSec.getByText("Saved tier deep.")).toBeVisible();

  // Inspect declared role metadata, fallback info, doctor problem, and bind it to the new "deep" tier.
  const rolesSec = dlg.getByRole("region", { name: "Roles" });
  await expect(rolesSec.getByText("System architect")).toBeVisible();
  await expect(rolesSec.getByText("Fallback to models.worker")).toBeVisible();
  await expect(rolesSec.getByText("role design: needs long-context")).toBeVisible();
  await rolesSec.getByRole("button", { name: "Bind role design for acme/widgets" }).click();
  const roleEd = rolesSec.getByRole("group", { name: "Edit role design for acme/widgets" });
  await roleEd.getByRole("button", { name: "Tier" }).click();
  await roleEd.getByRole("combobox", { name: "Tier" }).selectOption("deep");
  await roleEd.getByRole("button", { name: "Save role binding" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/repos/roles" && s.method === "PUT")).toEqual({
    method: "PUT",
    path: "/api/settings/workflow/repos/roles",
    body: { repo: "acme/widgets", role: "design", value: { tier: "deep" }, rev: 5, session: "s1" },
  });
  await expect(rolesSec.getByText("Saved role design for acme/widgets.")).toBeVisible();
  await expect(rolesSec.getByText("user tier · via tiers.deep")).toBeVisible();

  // Clear the unused legacy binding.
  await rolesSec.getByRole("button", { name: "Clear binding legacy for acme/widgets" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings/workflow/repos/roles" && s.method === "DELETE")).toEqual({
    method: "DELETE",
    path: "/api/settings/workflow/repos/roles",
    body: { repo: "acme/widgets", role: "legacy", rev: 6, session: "s1" },
  });
  await expect(rolesSec.getByText("Cleared role legacy for acme/widgets.")).toBeVisible();
});

test("asks before discarding unsaved settings", async ({ page, isMobile }) => {
  await serve(page);
  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await section(page, isMobile, "Board", "board");
  await dlg.getByRole("spinbutton", { name: "Activity feed" }).fill("90");
  await page.keyboard.press("Escape");
  const confirm = dlg.getByRole("group", { name: "Discard your unsaved changes?" });
  await expect(confirm).toBeVisible();
  await confirm.getByRole("button", { name: "Keep editing" }).click();
  await expect(dlg.getByRole("spinbutton", { name: "Activity feed" })).toHaveValue("90");
  await dlg.getByRole("button", { name: "Close" }).click();
  await dlg.getByRole("button", { name: "Discard and close" }).click();
  await expect(dlg).toBeHidden();
});

test("opens the model pickers from the Launch drawer's Change link", async ({ page }) => {
  await serve(page);
  await page.goto("./");
  await page.keyboard.press("l");
  await page.getByRole("button", { name: "Change the launch model in Settings" }).click();
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await expect(dlg.getByRole("region", { name: "Ticket launches" }).getByRole("button", { name: "Specific model" })).toBeFocused();
});

test("notifies on a new card once the board is hidden and notifications are on", async ({ page, context }) => {
  await context.grantPermissions(["notifications"]);
  await page.addInitScript(() => {
    const shown: { title: string; body: string; tag: string }[] = [];
    class FakeNotification {
      static permission = "granted";
      static requestPermission = async () => "granted";
      constructor(title: string, opts: { body: string; tag: string }) {
        shown.push({ title, body: opts.body, tag: opts.tag });
      }
    }
    Object.assign(window, { Notification: FakeNotification, __shown: shown });
    Object.defineProperty(document, "hidden", { configurable: true, get: () => true });
  });
  await serve(page);
  const emit = await liveStream(page, boardState(gateCards(1)));
  await page.goto("./");
  await expect(await menuItem(page, "Notifications on")).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Escape");
  await emit(boardState(gateCards(2)));
  await expect.poll(() => page.evaluate(() => (window as unknown as { __shown: unknown[] }).__shown)).toEqual([
    { title: "widgets#11 gate (c1)", body: "Merge #81 at d4db97c?\nChecks are green.", tag: "inspan-c1" },
  ]);
});

async function serveOverrides(page: Page) {
  const sent = await serve(page);
  let rev = 1;
  let session = "before";
  const remote = { host: "github.com", path: "acme/widgets" };
  const projects = [
    { id: "main", title: "Widgets", remote },
    { id: "next", title: "Widgets", remote },
    { id: "loose", title: "Tools", githubRepo: "acme/tools" },
  ];
  const saved = new Map<string, LaunchChoice>([
    ["project:loose:worker", choice({ source: "user project override", error: "Old worker unavailable" })],
    ["project:gone:ticket", choice({ source: "user project override", error: "Retired model unavailable" })],
  ]);
  const defaults = { ticket: choice(MODELS.ticket), worker: choice() };
  const checked = choice({ ...MODELS.ticket, effort: "low", source: ".inspan.json", status: "reserve", usageLeft: 6, reserve: 10, reason: "inside its 10% reserve with 6% left" });
  function view() {
    const repo = target("repo", remote.path, { projects: projects.slice(0, 2) });
    const targets = projects.map(({ id, title, remote }) => target("project", id, {
      title, label: remote ? `${title} (${remote.path}) · ${id}` : title, repo: remote?.path ?? null,
    }));
    for (const name of ["ticket", "worker"] as const) {
      const base = name === "ticket" ? checked : defaults.worker;
      repo[name] = role(base, saved.get(`${repo.id}:${name}`));
      if (name === "ticket") repo.ticket.checkedIn = checked;
      for (const t of targets) {
        t[name] = role(t.repo ? repo[name].effective : defaults[name], saved.get(`${t.id}:${name}`));
        if (name === "ticket" && t.repo) t.ticket.checkedIn = checked;
      }
    }
    targets[1]!.worker.profiles = [{ name: "docs", source: "user", choice: checked }];
    const gone = saved.get("project:gone:ticket");
    if (gone) targets.push(target("project", "gone", { missing: true, label: "gone (not a T3 project)", ticket: role(defaults.ticket, gone) }));
    targets.push(repo, target("repo", "other/widgets"), target("repo", "gitlab.example/acme/widgets"));
    for (const t of targets) t.overridden = t.ticket.saved || t.worker.saved || (t.kind === "repo" && !!t.ticket.checkedIn);
    return {
      ...MODELS, ...defaults, projects, modelsRev: rev, modelsSession: session,
      repoOverrides: targets.slice(0, 2).map((t) => ({ ...t.ticket.effective, projectId: t.key, title: t.title, repo: t.repo })),
      pools: [{ name: "fast", strategy: "first", members: [{ instanceId: "codex-a" }] }],
      launchOverrides: { targets, problems: [] },
    };
  }
  await page.route(/\/api\/models(\/(repos|projects)\/(ticket|worker))?$/, (route) => {
    const req = route.request();
    if (req.method() === "GET") return route.fulfill({ json: view() });
    record(sent, req);
    const body = req.postDataJSON();
    if (body.rev !== rev || body.session !== session) return route.fulfill({ status: 409, json: { error: "stale revision" } });
    const [, kind, name] = req.url().match(/\/(repo|project)s\/(ticket|worker)$/)!;
    const id = `${kind}:${body[kind!]}:${name}`;
    if (req.method() === "DELETE") saved.delete(id);
    else saved.set(id, choice({ ...body.value, instanceId: body.value.provider ?? null, source: `user ${kind} override` }));
    rev++;
    return route.fulfill({ json: view() });
  });
  return { sent, restart() { session = "after"; rev = 1; } };
}

test("refreshes a profile-only reserve warning while editing a project", async ({ page, isMobile }) => {
  await page.clock.install();
  await serve(page);
  let left = 40;
  await page.route(/\/api\/models$/, (route) => {
    const profile = choice({
      ...MODELS.ticket, instanceId: "codex-b", provider: "codex-b", source: "profile docs",
      reserve: 10, usageLeft: left, status: left <= 10 ? "reserve" : null,
    });
    const worker = role(choice({ mode: "pool", pool: "fast" }));
    worker.profiles = [{ name: "docs", source: "user", choice: profile }];
    const project = target("project", "widgets", { ticket: role(choice(MODELS.ticket)), worker });
    return route.fulfill({ json: {
      ...MODELS, modelsRev: 1, pools: [{ name: "fast" }],
      launchOverrides: { targets: [project], problems: [] },
    } });
  });
  await page.goto("./");
  await fromMenu(page, "Settings");
  await section(page, isMobile, "Launches", "launches");
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await dialog.getByText("Repository and project overrides").click();
  await dialog.getByRole("button", { name: /^widgets Project/ }).click();
  const profile = dialog.getByText(/Profile docs/);
  const effort = dialog.getByRole("group", { name: "Ticket", exact: true }).getByLabel("Effort");
  await effort.selectOption("low");
  await expect(profile).not.toContainText("At reserve");
  left = 6;
  await page.clock.fastForward(60_000);
  await expect(profile).toContainText("At reserve: 6% left, 10% reserve");
  left = 40;
  await page.clock.fastForward(60_000);
  await expect(profile).not.toContainText("At reserve");
  await expect(effort).toHaveValue("low");
});

test("edits launch defaults by origin and project and updates both badges live", async ({ page }) => {
  const api = await serveOverrides(page);
  await page.goto("./");
  await page.keyboard.press("l");
  const input = page.locator("#issues");
  await input.fill("next issue 3");
  const dialog = page.getByRole("dialog", { name: "Settings" });
  const summary = dialog.locator("summary").filter({ hasText: "Repository and project overrides" });
  const row = (name: RegExp) => dialog.getByRole("button", { name });
  const ticket = dialog.getByRole("group", { name: "Ticket", exact: true });
  const worker = dialog.getByRole("group", { name: "Worker", exact: true });
  const badges = async (t: string, w: string) => {
    await expect(page.getByRole("button", { name: `Ticket model: ${t}`, exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: `Worker model: ${w}`, exact: true })).toBeVisible();
  };
  async function edit() {
    await page.getByRole("button", { name: "Change the launch model in Settings" }).click();
    await expect(row(/· next/)).toBeHidden();
    await expect(summary).toContainText("Needs attention");
    await summary.press("Enter");
    await row(/· next/).press("Space");
  }
  await badges("gpt-5 · low", "provider default");
  await edit();
  await expect(summary).toContainText("3 of 7 configured");
  await expect(row(/^acme\/widgets Repository/)).toContainText("Preview for Widgets (acme/widgets) · main");
  await expect(row(/^other\/widgets/)).toBeVisible();
  await expect(row(/^gitlab.example\/acme\/widgets/)).toBeVisible();
  await expect(ticket.getByText(/Checked in .*read-only/)).toBeVisible();
  await expect(row(/· next/).getByText("At reserve")).toBeVisible();
  await expect(ticket.getByText("At reserve: 6% left, 10% reserve")).toBeVisible();
  await expect(worker.getByText(/Profile docs/)).toBeVisible();
  await expect(ticket.getByText("Clear ticket")).toHaveCount(0);
  await ticket.getByLabel("Effort").selectOption("high");
  await summary.click();
  await expect(summary).toContainText("Unsaved");
  await summary.click();
  await expect(ticket.getByLabel("Effort")).toHaveValue("high");
  await ticket.getByText("Save ticket").click();
  await expect(ticket.getByText(/After clearing .*low · .inspan.json/)).toBeVisible();
  await expect(summary).not.toContainText("Unsaved");
  await worker.getByRole("button", { name: "Pool" }).click();
  await worker.getByText("Save worker").click();
  await expect(worker.getByText(/Personal · pool fast/)).toBeVisible();
  expect(api.sent.map((s) => s.body)).toEqual([
    { project: "next", value: { mode: "model", provider: "codex-a", model: "gpt-5", effort: "high" }, rev: 1, session: "before" },
    { project: "next", value: { mode: "pool", pool: "fast" }, rev: 2, session: "before" },
  ]);
  await expect(row(/^Widgets .*· main/)).toContainText("gpt-5 · low");
  await expect(row(/^Widgets .*· main/)).toContainText("provider default");
  await expect(row(/^Tools/)).toContainText("error");
  await page.keyboard.press("Escape");
  await badges("gpt-5 · high", "pool fast");
  await input.fill("acme/widgets#1");
  await badges("gpt-5 · low", "provider default");
  await input.fill("acme/widgets#1\nnext issue 3");
  await badges("mixed", "mixed");
  api.restart();
  await page.reload();
  await page.keyboard.press("l");
  await input.fill("next issue 3");
  await badges("gpt-5 · high", "pool fast");
  await edit();
  await ticket.getByText("Clear ticket").click();
  await expect(ticket.getByText(/Inherited .*low · .inspan.json/)).toBeVisible();
  expect(api.sent.at(-1)).toEqual({ method: "DELETE", path: "/api/models/projects/ticket", body: { project: "next", rev: 1, session: "after" } });
  await page.keyboard.press("Escape");
  await badges("gpt-5 · low", "pool fast");
  await edit();
  await row(/^acme\/widgets Repository/).click();
  await ticket.getByRole("button", { name: "Pool" }).click();
  await ticket.getByText("Save ticket").click();
  await expect(row(/^Widgets .*· main/)).toContainText("pool fast");
  await expect(row(/· next/)).toContainText("pool fast");
  await page.keyboard.press("Escape");
  await badges("pool fast", "pool fast");
  await edit();
  await row(/^acme\/widgets Repository/).click();
  await ticket.getByText("Clear ticket").click();
  await expect(row(/· next/)).toContainText("gpt-5 · low");
  await row(/^Tools/).click();
  await expect(dialog.getByText(/loose · no origin/)).toBeVisible();
  await expect(worker.getByText(/Old worker unavailable/)).toBeVisible();
  await expect(worker.getByText("Save worker")).toBeDisabled();
  await ticket.getByLabel("Effort").selectOption("low");
  await ticket.getByText("Save ticket").click();
  await expect(ticket.getByText(/Personal .*low/)).toBeVisible();
  await page.keyboard.press("Escape");
  await input.fill("acme/tools#2");
  await badges("gpt-5 · low", "error");
  await edit();
  await row(/^Tools/).click();
  await worker.getByText("Clear worker").click();
  await expect(worker.getByText(/Inherited · provider default/)).toBeVisible();
  await ticket.getByLabel("Effort").selectOption("high");
  await ticket.getByText("Save ticket").click();
  await expect(ticket.getByText(/Personal .*high/)).toBeVisible();
  await page.keyboard.press("Escape");
  await badges("gpt-5 · high", "provider default");
});

test("clears a missing project and retries a stale edit without replacing the draft", async ({ page, isMobile }) => {
  const api = await serveOverrides(page);
  await page.goto("./");
  await fromMenu(page, "Settings");
  await section(page, isMobile, "Launches", "launches");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  const summary = dlg.locator("summary").filter({ hasText: "Repository and project overrides" });
  await summary.click();
  await dlg.getByRole("button", { name: /gone .*Missing project/ }).click();
  await expect(dlg.getByText(/Retired model unavailable/)).toBeVisible();
  await expect(dlg.getByText("Save ticket", { exact: true })).toHaveCount(0);
  await dlg.getByText("Clear ticket").click();
  await expect(summary).toContainText("2 of 6 configured");
  await expect(summary).toContainText("Needs attention");
  await dlg.getByRole("button", { name: /· next/ }).click();
  const ticket = dlg.getByRole("group", { name: "Ticket", exact: true });
  await ticket.getByLabel("Effort").selectOption("high");
  api.restart();
  await ticket.getByText("Save ticket").click();
  await expect(dlg.getByText(/changed since Settings loaded it/)).toBeVisible();
  await expect(ticket.getByLabel("Effort")).toHaveValue("high");
  await ticket.getByText("Save ticket").click();
  await expect(ticket.getByText(/Personal .*high/)).toBeVisible();
  expect(api.sent.at(-1)?.body).toMatchObject({ session: "after", rev: 1, project: "next" });
});

test("goes from Off to a tested, ready local model without a terminal", async ({ page, isMobile }) => {
  const sent = await serve(page);
  const decisions = { ...DEFAULTS, typesafe: { enabled: false, sandbox: false }, decisions: { activity: false } };
  await page.route(/\/api\/settings$/, (route) => {
    if (route.request().method() === "GET") return route.fulfill({ status: 200, json: { ...SETTINGS, defaults: decisions } });
    record(sent, route.request());
    return route.fulfill({ status: 200, json: { revision: "r2", restart: [], warnings: [] } });
  });
  const hosted: string[] = [];
  await page.route(/\/api\/settings\/typesafe-key/, (route) => {
    hosted.push(route.request().url());
    return route.fulfill({ status: 500, json: { error: "unexpected" } });
  });
  const ud = {
    file: "e4b.gguf",
    shards: [],
    size: 5_126_306_944,
    required: 6_000_000_000,
    license: "Apache-2.0",
    source: "https://models.example/e4b.gguf",
    sha256: "a".repeat(64),
    memory: null,
    refused: null,
    downloads: [{ id: "model-e4b", url: "https://models.example/e4b.gguf", size: 5_126_306_944, license: "Apache-2.0" }],
  };
  const small = {
    id: "e4b",
    name: "Gemma 4 E4B",
    quant: "ud-q4-k-xl",
    recommended: "ud-q4-k-xl",
    quants: [{ id: "ud-q4-k-xl", name: "UD-Q4_K_XL", ...ud, runs: true, installed: false }],
    ...ud,
    hardware: "The smaller, faster option.",
    installed: false,
    active: false,
  };
  const base = { machine: "acme-desktop", platform: "linux-x64", supported: true, refused: null, folder: "/srv/inspan/unridden", version: "0.4.0", flavor: "cpu", free: 100_000_000_000, memory: null, runtime: null, active: null, models: [small], job: null, removable: false, buildsRuntime: true, server: "linked" };
  const done = { ...base, removable: true, buildsRuntime: false, runtime: { version: "0.4.0", flavor: "cpu" }, active: "e4b", models: [{ ...small, downloads: [], installed: true, active: true }] };
  const job = { id: "j1", model: "e4b", quant: "ud-q4-k-xl", stage: "downloading", artifact: "model-e4b", done: 2_565_000_000, total: 5_130_000_000, error: null, note: null };
  let polls = -1;
  let starts = -1;
  const worker = (state: string) => ({ state, reason: state === "unavailable" ? "Sidepull is not installed" : null, model: "e4b", weights: "a".repeat(64), device: state === "ready" ? "cpu" : null, pid: state === "ready" ? 4242 : null, limits: null });
  await page.route(/\/api\/settings\/unridden(\/.*)?$/, (route) => {
    const req = route.request();
    const path = new URL(req.url()).pathname;
    if (req.method() !== "GET") record(sent, req);
    if (path === "/api/settings/unridden/install") {
      polls = 0;
      return route.fulfill({ status: 202, json: { ...base, job } });
    }
    if (path === "/api/settings/unridden") {
      if (polls < 0) return route.fulfill({ status: 200, json: base });
      polls += 1;
      return route.fulfill({ status: 200, json: polls < 3 ? { ...base, job } : { ...done, job: { ...job, stage: "done", artifact: null, done: job.total } } });
    }
    if (path === "/api/settings/unridden/worker/start") {
      starts = 0;
      return route.fulfill({ status: 202, json: worker("starting") });
    }
    if (path === "/api/settings/unridden/worker") {
      if (polls < 3) return route.fulfill({ status: 200, json: worker("unavailable") });
      if (starts < 0) return route.fulfill({ status: 200, json: worker("installed") });
      starts += 1;
      return route.fulfill({ status: 200, json: worker(starts < 2 ? "starting" : "ready") });
    }
    if (path === "/api/settings/unridden/test") {
      return route.fulfill({ status: 200, json: { ok: true, code: null, message: null, latencyMs: 120, answers: {}, worker: worker("ready") } });
    }
    return route.fulfill({ status: 404, json: { error: "not found" } });
  });

  await page.goto("./");
  await fromMenu(page, "Settings");
  const dlg = page.getByRole("dialog", { name: "Settings" });
  await section(page, isMobile, "Decisions & provider", "decisions");
  await dlg.getByRole("combobox", { name: "Provider" }).selectOption("unridden");
  const local = dlg.getByRole("region", { name: "Local model (Sidepull)" });
  await expect(local.getByRole("status")).toHaveText("No model installed.");
  await expect(local.getByText(/acme-desktop \(linux-x64\)/)).toBeVisible();
  await local.getByRole("button", { name: "Download and install Gemma 4 E4B" }).click();
  await expect(local.getByRole("progressbar", { name: "Install progress for Gemma 4 E4B" })).toBeVisible();
  await expect(local.getByText("Gemma 4 E4B is installed.")).toBeVisible();
  await local.getByRole("button", { name: "Start" }).click();
  await expect(local.getByText("Ready, running Gemma 4 E4B on cpu.").first()).toBeVisible();
  await local.getByRole("button", { name: "Test" }).click();
  await expect(local.getByText("The local model answered the made-up test question in 120 ms. Nothing left this machine.")).toBeVisible();
  await dlg.getByRole("button", { name: "Save settings" }).click();
  await expect.poll(() => sent.find((s) => s.path === "/api/settings")?.body).toMatchObject({ file: { decisions: { provider: "unridden" } } });
  expect(sent.filter((s) => s.path.startsWith("/api/settings/unridden")).map((s) => s.path)).toEqual([
    "/api/settings/unridden/install",
    "/api/settings/unridden/worker/start",
    "/api/settings/unridden/test",
  ]);
  expect(hosted).toEqual([]);
});

test("components show the host, compatibility and stale checks without opting in", async ({ page, isMobile }) => {
  const sent = await serve(page);
  const stamp = "2026-12-22T18:04:27Z";
  const common = { checkedAt: stamp, required: null, running: null, error: null, reason: null, automatic: false };
  const components = [
    { ...common, id: "inspan", installed: "1.6.0", running: "1.6.0", latest: "1.6.1", action: "update" },
    { ...common, id: "sidepull", installed: "0.6.1", required: "0.6.1", running: "0.6.1", latest: "0.10.2", action: "paired", reason: "Waiting for a compatible Inspan release." },
    { ...common, id: "drawbar", installed: "0.36.2", latest: "0.36.3", action: "blocked", reason: "This version is read-only." },
  ];
  const view = { machine: "lab-box", user: "tester", checksEnabled: true, components, routes: ["git", "cargo"], drawbar: { capable: false, result: null, busy: false } };
  await page.route("**/api/settings/components", (route) => route.fulfill({ json: view }));
  await page.route("**/api/settings/components/check", (route) => {
    record(sent, route.request());
    return route.fulfill({ json: { ...view, components: components.map((item) => item.id === "drawbar"
      ? { ...item, action: "unavailable", error: "Drawbar could not be reached.", reason: null } : item) } });
  });
  await page.goto("./");
  await fromMenu(page, "Settings");
  await section(page, isMobile, "Components & updates", "components");
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await expect(dialog.getByText(/lab-box/)).toBeVisible();
  await expect(dialog.getByText("Waiting for a compatible Inspan release.")).toBeVisible();
  await expect(dialog.getByText("This version is read-only.")).toBeVisible();
  await expect(dialog.getByRole("button", { name: /update sidepull/i })).toHaveCount(0);
  await expect(dialog.getByRole("button", { name: /update drawbar/i })).toHaveCount(0);
  expect(sent).toEqual([]);
  await dialog.getByRole("button", { name: "Check all" }).click();
  await expect(dialog.getByText(/Drawbar could not be reached/)).toBeVisible();
  await expect(dialog.getByText(/0\.36\.3/)).toBeVisible();
  expect(sent.map(({ path }) => path)).toEqual(["/api/settings/components/check"]);
  expect(await dialog.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);
});

test("Drawbar changes require a review, a matching request and host approval", async ({ page, isMobile }) => {
  const sent = await serve(page);
  const requests: unknown[] = [];
  const row = { id: "drawbar", installed: null as string | null, running: null, latest: "0.42.0",
    required: null, automatic: false, action: "install", reason: null, error: null, checkedAt: null };
  const view = { machine: "test-desktop", user: "tester", checksEnabled: true, components: [row], routes: [] as string[],
    drawbar: { capable: false, result: null as string | null, busy: false } };
  let declined = true;
  await page.route("**/api/settings/components", (route) => route.fulfill({ json: view }));
  await page.route("**/api/settings/components/drawbar", (route) => {
    const request = route.request().postDataJSON();
    requests.push(request);
    if (request.operation === "preview") return route.fulfill({ json: {
      id: "only-this-plan", version: row.latest, changes: ["Link ~/.local/bin/git to Drawbar", "Leave Cargo and browser routing unchanged"],
    }});
    if (request.operation === "apply") {
      if (declined) {
        declined = false;
        return route.fulfill({ status: 409, json: { error: "Host approval was declined." } });
      }
      row.installed = row.latest;
      row.action = "current";
      view.routes = ["git"];
      view.drawbar.capable = true;
      view.drawbar.result = "Drawbar passed its installation checks.";
    } else if (request.operation === "automatic") {
      row.automatic = request.enabled;
    }
    return route.fulfill({ status: 200, contentType: "application/json", body: "null" });
  });
  await page.goto("./");
  await fromMenu(page, "Settings");
  await section(page, isMobile, "Components & updates", "components");
  const dialog = page.getByRole("dialog", { name: "Settings" });
  const preview = dialog.getByRole("button", { name: "Review Drawbar installation" });
  const approve = dialog.getByRole("button", { name: "Request host approval" });
  await expect(preview).toBeVisible();
  expect(requests).toEqual([]);
  await preview.click();
  await expect(dialog.getByText("Link ~/.local/bin/git to Drawbar")).toBeVisible();
  await expect(dialog.getByText("Leave Cargo and browser routing unchanged")).toBeVisible();
  await dialog.locator(".component-review").getByRole("button", { name: "Cancel" }).click();
  await expect(preview).toBeEnabled();
  expect(requests).toEqual([{ operation: "preview", version: row.latest }, { operation: "cancel", id: "only-this-plan" }]);
  await preview.click();
  await approve.click();
  await expect(dialog.getByText(/Host approval was declined/)).toBeVisible();
  expect(row.installed).toBeNull();
  await preview.click();
  await approve.click();
  await expect(dialog.getByText(/passed its installation checks/)).toBeVisible();
  expect(requests.at(-1)).toEqual({ operation: "apply", id: "only-this-plan" });
  await expect(dialog.getByText(/Automatic Drawbar updates are off/)).toBeVisible();
  await dialog.getByRole("button", { name: /Allow automatic Drawbar updates/ }).click();
  await expect(dialog.getByText(/Automatic Drawbar updates are on/)).toBeVisible();
  expect(requests.at(-1)).toEqual({ operation: "automatic", enabled: true });
  expect(sent).toEqual([]);
  expect(await dialog.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);
});

test("Components shows the step that clears a refused update", async ({ page, isMobile }) => {
  await serve(page);
  const item = { id: "inspan", installed: "1.7.0", running: "1.7.0", latest: "1.8.0",
    required: null, automatic: false, action: "update", reason: null, error: null, checkedAt: null };
  const at = new Date().toISOString();
  const view = { machine: "lab-box", user: "tester", checksEnabled: true, components: [item], routes: [],
    drawbar: { capable: false, result: null, busy: false } };
  await page.route("**/api/settings/components", (route) => route.fulfill({ json: view }));
  await page.route("**/api/settings/components/inspan", (route) => route.fulfill({ status: 202, json: { progress: {
    id: "refused", stage: "failed", from: item.running, to: item.latest, at, windowStart: at, automatic: false,
    error: "Local is checking its new worker", note: null, nextStep: "Update again when the check finishes.",
  } } }));
  await page.goto("./");
  await fromMenu(page, "Settings");
  await section(page, isMobile, "Components & updates", "components");
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await dialog.getByRole("button", { name: "Review update" }).click();
  await dialog.getByRole("button", { name: "Update Inspan to 1.8.0" }).click();
  await expect(dialog.locator(".component-review")).toContainText(
    "Inspan 1.8.0 · failed. Local is checking its new worker. Update again when the check finishes.",
  );
});

test("Components binds the maintenance window and cancellation to the reviewed update", async ({ page, isMobile }) => {
  const sent = await serve(page);
  const item = { id: "inspan", installed: "1.7.0", running: "1.7.0", latest: "1.8.0",
    required: null, automatic: false, action: "update", reason: null, error: null, checkedAt: null };
  const view = { machine: "lab-box", user: "tester", checksEnabled: true, components: [item], routes: [],
    drawbar: { capable: false, result: null, busy: false } };
  const path = "/api/settings/components/inspan";
  await page.route("**/api/settings/components", (route) => route.fulfill({ json: view }));
  await page.route("**" + path, (route) => {
    const request = route.request();
    record(sent, request);
    return route.fulfill({ status: 202, json: { progress: {
      id: "only-this-job", stage: "waiting", from: item.running, to: item.latest, at: new Date().toISOString(),
      windowStart: request.postDataJSON().windowStart, automatic: false, error: null, note: "Waiting for the window.",
    } } });
  });
  await page.route("**" + path + "/cancel", (route) => {
    record(sent, route.request());
    return route.fulfill({ json: {} });
  });
  await page.goto("./");
  await fromMenu(page, "Settings");
  await section(page, isMobile, "Components & updates", "components");
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await dialog.getByRole("button", { name: "Review update" }).click();
  const windowInput = dialog.getByLabel("Restart window starts");
  await windowInput.fill("2000-01-01T12:00");
  const install = dialog.getByRole("button", { name: "Update Inspan to 1.8.0" });
  await install.click();
  await expect(dialog.getByText(/Choose a start in the next 24 hours/)).toBeVisible();
  expect(sent).toEqual([]);
  const time = await page.evaluate(() => {
    const start = new Date(Date.now() + 3 * 3600000);
    const local = new Date(start.getTime() - start.getTimezoneOffset() * 60000).toISOString().slice(0, 16);
    return { local, instant: new Date(local).toISOString() };
  });
  await windowInput.fill(time.local);
  await install.click();
  await expect(dialog.getByText(/Waiting for the window/)).toBeVisible();
  expect(await dialog.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);
  await dialog.getByRole("button", { name: "Cancel update" }).click();
  await expect(dialog.getByText(/Cancelled before installation/)).toBeVisible();
  expect(sent).toEqual([
    { method: "POST", path, body: { version: "1.8.0", windowStart: time.instant } },
    { method: "POST", path: path + "/cancel", body: { id: "only-this-job" } },
  ]);
});
