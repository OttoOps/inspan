import type { Page } from "@playwright/test";

export function boardState(cards: unknown[] = []) {
  return {
    rev: 1,
    cards,
    tree: [],
    feed: [],
    asks: [],
    settled: { tickets: [], asks: [] },
    contexts: [],
    newIssues: [],
    dismissedIssues: [],
    flow: false,
    flowTriage: null,
    counts: { cards: cards.length, tickets: 0, running: 0, settled: 0, newIssues: 0 },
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
}

export function gateCards(count: number, blockers = 0) {
  return Array.from({ length: count }, (_, i) => ({
    repo: "acme/widgets",
    project: null,
    id: `c${i}`,
    kind: i < blockers ? "blocker" : "gate",
    label: `widgets#${i + 10}`,
    ticket: `thread-${i}`,
    link: null,
    text: `Merge #${i + 80} at d4db97c?\nChecks are green.`,
    handle: `m${i}`,
    options: ["merge", "hold"],
    at: "2026-12-01T10:00:00Z",
    atLocal: "2026-12-01 03:00",
    token: `tok-${i}`,
  }));
}

export async function serveBoard(page: Page, state: unknown): Promise<void> {
  await page.route("**/api/events", (route) =>
    route.fulfill({ status: 200, contentType: "text/event-stream", body: `event: state\ndata: ${JSON.stringify(state)}\n\n` }),
  );
  await page.route(/\/api\/(state|flow|usage-stats|board\/layouts)/, (route) => route.fulfill({ status: 200, json: {} }));
}

export async function watchCsp(page: Page): Promise<() => Promise<string[]>> {
  const console: string[] = [];
  page.on("console", (m) => {
    if (/Content Security Policy/i.test(m.text())) console.push(m.text());
  });
  await page.addInitScript(() => {
    const seen: string[] = [];
    Object.assign(window, { __cspViolations: seen });
    document.addEventListener("securitypolicyviolation", (e) => seen.push(`${e.violatedDirective} ${e.blockedURI}`));
  });
  return async () => [
    ...console,
    ...(await page.evaluate(() => (window as unknown as { __cspViolations: string[] }).__cspViolations)),
  ];
}
