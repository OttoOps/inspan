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
      node(5, { title: "Polish the gizmo panel", priority: "medium" }),
      node(6, { title: "Polish the gizmo docs" }),
      node(8, { title: "Gizmo epic", subIssues: ["acme/widgets#5", "acme/widgets#6"] }),
      node(9, { title: "Blocking work" }),
    ],
    edges: [],
    warnings: [],
  },
};

interface Bulk {
  action: string;
  issues: string[];
}

async function serve(page: Page) {
  await serveBoard(page, { ...boardState(), flow: true });
  await page.route(/\/api\/flow$/, (route) => route.fulfill({ status: 200, json: view }));
  const sent: Bulk[] = [];
  await page.route(/\/api\/flow\/bulk$/, (route) => {
    const body = route.request().postDataJSON() as Bulk;
    sent.push(body);
    const fail = sent.length === 1 ? "acme/widgets#6" : null;
    const results = body.issues.map((i) => (i === fail ? { issue: i, ok: false, status: "error", error: "GitHub refused the label", permission: false } : { issue: i, ok: true, status: body.action === "launch" ? "launched" : "added", permission: false }));
    return route.fulfill({ status: 200, json: { ok: results.every((r) => r.ok), action: body.action, results, flow: view } });
  });
  return sent;
}

const lead = (page: Page) => page.locator("main [data-lead]");
const dialog = (page: Page) => page.getByRole("dialog", { name: "Plan work" });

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
  await expect(d.getByRole("region", { name: "How work starts" })).toContainText("Launch is auto");
  await expect(d.getByRole("region", { name: "How work starts" })).toContainText("Adding an issue to the queue can start work on its own.");

  const box = d.getByRole("searchbox", { name: "Issue, URL or search" });
  await expect(box).toBeFocused();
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
  await expect(waiting.locator('[data-part="blockers"]')).toHaveText("Blocked by acme/widgets#9.");
  await expect(d.locator('.pl-item[data-issue="acme/widgets#5"] [data-part="order"]')).toHaveText("Ordering: priority medium · no milestone.");
  await expect(d.getByText(/These issues are not an epic or a run/)).toBeVisible();
  await expect(d.locator('[data-act="addToFlow"].pl-eff')).toContainText("the flow launches it on its own");
  expect(sent).toEqual([]);

  const add = d.getByRole("button", { name: "Add 2 issues to the queue" });
  await add.scrollIntoViewIfNeeded();
  await press(isMobile, add);
  await expect(d.locator('.pl-item[data-issue="acme/widgets#6"] [data-part="result"]')).toHaveText("GitHub refused the label");
  await expect(d.locator('.pl-item[data-issue="acme/widgets#5"] [data-part="result"]')).toHaveText("Added the opt-in label.");
  expect(sent).toEqual([{ action: "addToFlow", issues: ["acme/widgets#5", "acme/widgets#6"] }]);

  await press(isMobile, d.getByRole("button", { name: "Retry 1 failed" }));
  await expect(d.locator('.pl-item[data-issue="acme/widgets#6"] [data-part="result"]')).toHaveText("Added the opt-in label.");
  expect(sent[1]).toEqual({ action: "addToFlow", issues: ["acme/widgets#6"] });
  await expect(d.getByRole("button", { name: /^Retry/ })).toHaveCount(0);

  await press(isMobile, d.getByRole("button", { name: "Launch 3 issues now" }));
  await expect(d.locator('.pl-item[data-issue="acme/widgets#3"] [data-part="result"]')).toHaveText("Launched.");
  expect(sent[2]).toEqual({ action: "launch", issues: ["acme/widgets#5", "acme/widgets#6", "acme/widgets#3"] });

  const vp = page.viewportSize()!;
  const frame = await d.boundingBox();
  expect(frame!.x).toBeGreaterThanOrEqual(0);
  expect(frame!.x + frame!.width).toBeLessThanOrEqual(vp.width + 0.5);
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
