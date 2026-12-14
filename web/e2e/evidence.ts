import { boardState } from "./board";

const ago = (m: number) => new Date(Date.now() - m * 60000).toISOString();

const pr = (repo: string, number: number, verdict: string, state = "open") => ({
  url: `https://github.com/acme/${repo}/pull/${number}`,
  number,
  state,
  verdict,
});

function ticket(repo: string, n: number, title: string, extra: Record<string, unknown> = {}) {
  return {
    thread: `th-${repo}-${n}`,
    label: `${repo}#${n}`,
    issue: `acme/${repo}#${n}`,
    repo: `acme/${repo}`,
    title,
    status: "running",
    done: false,
    workers: [],
    upAt: ago(12),
    lastProgressAt: ago(12),
    activeSlots: 1,
    ...extra,
  };
}

function card(id: string, kind: string, repo: string, n: number, text: string, options: string[], waited: number) {
  return {
    repo: `acme/${repo}`,
    project: null,
    id,
    kind,
    label: `${repo}#${n}`,
    ticket: `th-${repo}-${n}`,
    link: null,
    text,
    handle: `m-${id}`,
    options,
    at: ago(waited),
    atLocal: "10:00",
    token: `tok-${id}`,
  };
}

export const DUPLICATE = "close console#985 as duplicate of console#982";

export const TWO_ASKS = [
  card(
    "c1",
    "gate",
    "catalog",
    48,
    `Checks are green.\n**ACTION NEEDED:** merge #807 at head abc1234: reply "merge", or review it first, here: https://github.com/acme/storefront/pull/807`,
    ["merge", "hold"],
    18 * 60 + 25,
  ),
  card(
    "c2",
    "question",
    "console",
    985,
    "Save-all tests time out on CI. Launching starts a second worker on the same tests. Does console#982 already cover this CI timeout?",
    [DUPLICATE, "launch anyway", "hold"],
    10,
  ),
];

export const BLOCKER = card("c3", "blocker", "themes", 120, "CI is red on the theme settings reader. Retry the run, or drop the ticket?", ["retry", "drop"], 25);

const MORE_ASKS = [
  BLOCKER,
  card("c4", "gate", "inventory", 114, "**ACTION NEEDED:** merge #212 at head 9f2e1d0: reply \"merge\", or review it first, here: https://github.com/acme/inventory/pull/212", ["merge", "hold"], 40),
  card("c5", "question", "jobs", 150, "Should the retry budget count cancelled runs?", ["yes", "no"], 55),
  card("c6", "question", "atlas", 349, "Pick the default layout for the dependency graph.", ["layered", "radial"], 70),
];

export const ASKS_BY_COUNT = {
  0: [],
  1: TWO_ASKS.slice(0, 1),
  2: TWO_ASKS,
  6: [...TWO_ASKS, ...MORE_ASKS],
} as const;

export const TARGETS = [
  { id: "c1", line: "Merge PR acme/storefront#807?", answers: ["merge", "hold"] },
  { id: "c2", line: "Your call on issue acme/console#985", answers: [DUPLICATE, "launch anyway", "hold"] },
];

export function evidenceTree() {
  const storefront = { ...pr("storefront", 807, "ready"), url: "https://github.com/acme/storefront/pull/807" };
  return [
    ticket("catalog", 48, "Move pricing rules into the storefront", {
      progress: { step: 7, of: 8, merged: 6 },
      workers: [{ thread: "w-48", label: "catalog#48 PR 7/8", status: "idle", gate: true, pr: storefront, upAt: ago(3), step: { n: 7, of: 8 } }],
    }),
    ticket("console", 985, "Save-all tests time out on CI", { status: "idle" }),
    ticket("atlas", 348, "Trace blockers in the dependency graph", { status: "idle", lastProgressAt: ago(90 * 60), upAt: ago(90 * 60) }),
    ticket("atlas", 349, "Pick the graph's default layout", { status: "idle", activeSlots: 0, lastProgressAt: ago(90 * 60), upAt: ago(90 * 60) }),
    ticket("jobs", 143, "Batch worker retries", { status: "idle", activeSlots: 0, lastProgressAt: ago(42 * 60), upAt: ago(42 * 60) }),
    ticket("jobs", 150, "Count cancelled runs in the retry budget", { status: "idle", activeSlots: 0, lastProgressAt: ago(42 * 60), upAt: ago(42 * 60) }),
    ticket("inventory", 21, "Reconcile outstanding orders", {
      activeSlots: 2,
      workers: [
        { thread: "w-21a", label: "inventory#21 PR 1/2", status: "running", pr: pr("inventory", 215, "open"), upAt: ago(4) },
        { thread: "w-21b", label: "inventory#21 PR 2/2", status: "running", pr: pr("inventory", 216, "draft"), upAt: ago(6) },
      ],
    }),
    ticket("inventory", 114, "Rebuild the inventory snapshot", {
      pr: pr("inventory", 212, "open"),
      workers: [{ thread: "w-114", label: "inventory#114 PR 1/1", status: "running", pr: pr("inventory", 212, "open"), upAt: ago(5) }],
    }),
    ticket("themes", 120, "Read saved theme settings", {
      workers: [{ thread: "w-120", label: "themes#120 PR 1/1", status: "failed", pr: pr("themes", 131, "checksFailing"), upAt: ago(25) }],
    }),
    ticket("themes", 121, "Theme the console header", {
      pr: pr("themes", 132, "draft"),
      workers: [{ thread: "w-121", label: "themes#121 PR 1/1", status: "running", pr: pr("themes", 132, "draft"), upAt: ago(12) }],
    }),
  ];
}

export function evidenceBoard(asks: readonly object[] = TWO_ASKS, degraded = false) {
  const tree = evidenceTree();
  const base = boardState([...asks]);
  return {
    ...base,
    tree,
    counts: { cards: asks.length, tickets: tree.length, running: 4, settled: 0, newIssues: 0 },
    openTickets: tree.length,
    maxTicketsTotal: 24,
    maxActiveWork: 24,
    capacity: {
      ...base.capacity,
      slotsUsed: tree.length,
      slotsCap: 24,
      slotsFree: 24 - tree.length,
      activeWorkUsed: tree.reduce((n, t) => n + t.activeSlots, 0),
      activeWorkCap: 24,
      activeWorkFree: 24 - tree.reduce((n, t) => n + t.activeSlots, 0),
      activeRunningWorkers: tree.flatMap((t) => t.workers as { status: string }[]).filter((w) => w.status === "running").length,
      waitingPersonOpenTickets: asks.length,
    },
    service: degraded ? { ...base.service, t3: { connected: false, lastError: "connection refused" } } : base.service,
  };
}
