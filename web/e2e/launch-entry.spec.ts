import { expect, test, type Page } from "@playwright/test";
import { boardState, holdStream, serveBoard, watchCsp } from "./board";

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

async function serve(page: Page, state: unknown) {
  await serveBoard(page, state);
  await page.route(/\/api\/models$/, (route) => route.fulfill({ status: 200, json: { instanceLabels: {} } }));
}

const drawer = (page: Page) => page.getByRole("dialog", { name: /Launch tickets|Ask your agent/ });

test("opens Launch from a Flow queue row with its ref filled in", async ({ page }) => {
  const state = { ...boardState(), flow: true };
  await serve(page, state);
  const issue = { repo: "acme/widgets", number: 3, label: "widgets#3", url: "https://github.com/acme/widgets/issues/3", title: "Ready one", priority: null, milestone: null, createdAt: "", parent: null, unblockedBy: [] };
  await page.route(/\/api\/flow$/, (route) =>
    route.fulfill({ status: 200, json: { enabled: true, launch: "ask", maxTickets: 2, maxTicketsTotal: 4, free: 1, running: [], queue: [issue], blocked: [], skipped: [], graph: { nodes: [], edges: [], warnings: [] }, runs: [] } }),
  );
  await page.goto("#queue");
  const row = page.locator('.fq-row[data-key="acme/widgets#3"]');
  await row.scrollIntoViewIfNeeded();
  await row.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Launch a ticket for widgets#3" }).click();
  const d = drawer(page);
  await expect(d.getByRole("textbox", { name: "Issues to launch, one per line" })).toHaveValue("acme/widgets#3");
  await expect(d.locator("#launch-btn")).toBeFocused();
});

test("previews an epic run from its card", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const card = { repo: "acme/widgets", project: null, id: "c1", kind: "gate", label: "widgets#5", ticket: "thread-5", link: null, text: "Run the epic?", handle: "m1", options: ["run", "hold"], at: "2026-12-01T10:00:00Z", atLocal: "2026-12-01 03:00", token: "tok", run: { epic: "acme/widgets#5" } };
  const state = { ...boardState([card]), flow: true };
  await serve(page, state);
  await holdStream(page, state);
  await page.route(/\/api\/flow$/, (route) =>
    route.fulfill({ status: 200, json: { enabled: true, launch: "ask", maxTickets: 2, maxTicketsTotal: 4, free: 1, running: [], queue: [], blocked: [], skipped: [], graph: { nodes: [], edges: [], warnings: [] }, runs: [] } }),
  );
  await page.route(/\/api\/flow\/runs\/preview$/, (route) => route.fulfill({ status: 200, json: { slots: 1, free: 1, optIn: [], start: [], wait: [], skipped: [] } }));
  await page.goto("");
  await page.getByRole("button", { name: "Preview the run over widgets#5's sub-issues" }).click();
  await expect(page.getByRole("dialog", { name: "Launch epic acme/widgets#5" })).toBeVisible();
});
