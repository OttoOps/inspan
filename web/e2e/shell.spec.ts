import { expect, test } from "@playwright/test";

const state = {
  rev: 1,
  cards: [],
  tree: [],
  feed: [],
  asks: [],
  settled: { tickets: [], asks: [] },
  contexts: [],
  newIssues: [],
  dismissedIssues: [],
  flow: false,
  flowTriage: null,
  counts: { cards: 0, tickets: 0, running: 0, settled: 0, newIssues: 0 },
  flowMaxTickets: null,
  maxTicketsTotal: 4,
  maxActiveWork: 4,
  openTickets: 0,
  capacity: {
    slotsUsed: 0,
    slotsCap: 2,
    slotsFree: 2,
    activeWorkUsed: 0,
    activeWorkCap: 4,
    activeWorkFree: 4,
    activeRunningWorkers: 0,
    waitingPersonOpenTickets: 0,
    waitingPersonLaunchOffers: 0,
  },
  stallThresholdMins: 240,
  service: { undoSecs: 5 },
  routing: null,
};

test.beforeEach(async ({ page }) => {
  await page.route("**/api/events", (route) =>
    route.fulfill({ status: 200, contentType: "text/event-stream", body: `event: state\ndata: ${JSON.stringify(state)}\n\n` }),
  );
  await page.route(/\/api\/(state|flow|usage-stats|board\/layouts)/, (route) => route.fulfill({ status: 200, json: {} }));
});

test("renders the shell from the event stream with no external requests", async ({ page }) => {
  const external: string[] = [];
  page.on("request", (req) => {
    if (!req.url().startsWith("http://127.0.0.1")) external.push(req.url());
  });
  await page.goto("./");
  await expect(page.getByText("All clear. Nothing is waiting on you.")).toBeVisible();
  await expect(page.getByText("0 / 2 slots")).toBeVisible();
  expect(external).toEqual([]);
});
