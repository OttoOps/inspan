import type { Page, Route } from "@playwright/test";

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
  await page.route(/\/api\/state/, (route) => route.fulfill({ status: 200, json: state }));
  await page.route(/\/api\/(flow|usage-stats)/, (route) => route.fulfill({ status: 200, json: {} }));
  const layouts = new FakeLayouts();
  await page.route(/\/api\/board\/layouts/, (route) => layouts.handle(route));
}

const BUILTINS = [
  ["stacked-dispatch", "Stacked Dispatch"],
  ["classic-3-column", "Classic 3-Column"],
  ["split-triage", "Split Triage"],
] as const;

export interface SavedBucket {
  bucket: string;
  active: string;
  layout: unknown;
  updatedAt: string | null;
}

export interface SavedPreset {
  id: string;
  name: string;
  builtin: boolean;
  bucket: string | null;
  layout: unknown;
  updatedAt: string | null;
}

export class FakeLayouts {
  readonly buckets = new Map<string, SavedBucket>();
  readonly presets = new Map<string, SavedPreset>();
  readonly puts: { id: string; body: Record<string, unknown> }[] = [];

  list() {
    return {
      version: 1,
      defaultPreset: "stacked-dispatch",
      maxBytes: 262144,
      buckets: [...this.buckets.values()],
      presets: [
        ...BUILTINS.map(([id, name]) => ({ id, name, builtin: true, bucket: null, layout: null, updatedAt: null })),
        ...this.presets.values(),
      ],
      discarded: [],
    };
  }

  async handle(route: Route): Promise<void> {
    const req = route.request();
    const id = decodeURIComponent(new URL(req.url()).pathname.split("/").pop() ?? "");
    if (req.method() === "GET") return route.fulfill({ status: 200, json: this.list() });
    if (req.method() !== "PUT") return route.fulfill({ status: 405, json: { error: "method" } });
    const body = req.postDataJSON() as Record<string, unknown>;
    this.puts.push({ id, body });
    const at = "2026-12-03T10:00:00Z";
    if (["phone", "tablet", "desktop", "ultrawide"].includes(id)) {
      const bucket = { bucket: id, active: String(body.preset), layout: body.layout ?? null, updatedAt: at };
      this.buckets.set(id, bucket);
      return route.fulfill({ status: 200, json: { bucket } });
    }
    const preset = { id, name: String(body.name), builtin: false, bucket: (body.bucket as string | null) ?? null, layout: body.layout, updatedAt: at };
    this.presets.set(id, preset);
    return route.fulfill({ status: 201, json: { preset } });
  }
}

export async function serveLayouts(page: Page, layouts = new FakeLayouts()): Promise<FakeLayouts> {
  await page.route(/\/api\/board\/layouts/, (route) => layouts.handle(route));
  return layouts;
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

export async function holdStream(page: Page, state: unknown): Promise<void> {
  await page.addInitScript((data: string) => {
    class HeldEventSource extends EventTarget {
      onerror: ((event: Event) => void) | null = null;
      readyState = 1;
      constructor(readonly url: string) {
        super();
        setTimeout(() => this.dispatchEvent(new MessageEvent("state", { data })), 0);
      }
      close(): void {
        this.readyState = 2;
      }
    }
    Object.assign(window, { EventSource: HeldEventSource });
  }, JSON.stringify(state));
}
