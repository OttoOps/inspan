import { boardState, gateCards } from "./board";

const NOW = Date.now();
const ago = (m: number) => new Date(NOW - m * 60000).toISOString();
const later = (m: number) => new Date(NOW + m * 60000).toISOString();

type Verdict = "open" | "draft" | "ready" | "checksPending" | "checksFailing";

const READINESS: Record<Verdict, object | undefined> = {
  open: undefined,
  draft: { isDraft: true, mergeStateStatus: "DRAFT", reviewDecision: null, checks: null },
  ready: { isDraft: false, mergeStateStatus: "CLEAN", reviewDecision: null, checks: "passing" },
  checksPending: { isDraft: false, mergeStateStatus: "BLOCKED", reviewDecision: null, checks: "pending" },
  checksFailing: { isDraft: false, mergeStateStatus: "BLOCKED", reviewDecision: null, checks: "failing" },
};

const pr = (repo: string, number: number, verdict: Verdict) => ({
  url: `https://github.com/acme/${repo}/pull/${number}`,
  number,
  state: "open",
  verdict,
  ready: verdict === "ready",
  ...(READINESS[verdict] ? { readiness: READINESS[verdict] } : {}),
});

interface Worker {
  thread: string;
  label: string;
  status: string;
  done: boolean;
  upAt: string;
  pr?: ReturnType<typeof pr>;
}

const worker = (repo: string, n: number, part: string, status: string, up: number, change?: ReturnType<typeof pr>): Worker => ({
  thread: `w-${repo}-${n}-${part.replace("/", "of")}`,
  label: `${repo}#${n} PR ${part}`,
  status,
  done: false,
  upAt: ago(up),
  ...(change ? { pr: change } : {}),
});

export interface LoadTicket {
  thread: string;
  label: string;
  issue: string;
  repo: string;
  title: string;
  status: string;
  done: boolean;
  workers: Worker[];
  pr: ReturnType<typeof pr> | null;
  upAt: string;
  lastProgressAt: string;
  activeSlots: number;
  latest?: { handle: string; kind: string; head: string; iso: string; thread: string; label: string; role: string };
}

function ticket(repo: string, n: number, title: string, over: Partial<LoadTicket> = {}): LoadTicket {
  const workers = over.workers ?? [];
  return {
    thread: `th-${repo}-${n}`,
    label: `${repo}#${n}`,
    issue: `acme/${repo}#${n}`,
    repo: `acme/${repo}`,
    title,
    status: workers.some((w) => w.status === "running") ? "running" : "idle",
    done: false,
    workers,
    pr: workers.length === 1 ? (workers[0]?.pr ?? null) : null,
    upAt: ago(30),
    lastProgressAt: ago(8),
    activeSlots: Math.max(1, workers.length),
    ...over,
  };
}

const note = (t: string, head: string, mins: number) => ({ handle: `m-${t}`, kind: "note", head, iso: ago(mins), thread: t, label: t, role: "worker" });

const STALL_MINS = 6 * 60;

export function loadTree(): LoadTicket[] {
  const w = worker;
  return [
    ticket("ledger", 101, "Split the sync engine's write path", {
      workers: [w("ledger", 101, "1/2", "running", 3, pr("ledger", 150, "open")), w("ledger", 101, "2/2", "running", 5, pr("ledger", 153, "draft"))],
      latest: note("w-ledger-101-1of2", "Rebased on main, rerunning the sync tests", 3),
    }),
    ticket("ledger", 102, "Batch conflict resolution", { workers: [w("ledger", 102, "1/1", "running", 4, pr("ledger", 151, "draft"))] }),
    ticket("ledger", 103, "Retire the v1 sync endpoint", { workers: [w("ledger", 103, "1/1", "idle", 6, pr("ledger", 152, "ready"))] }),
    ticket("ledger", 104, "Backfill sync cursors", { status: "running", upAt: ago(9), lastProgressAt: ago(2) }),
    ticket("storefront", 201, "Move the cart into one column", { workers: [w("storefront", 201, "1/1", "running", 7, pr("storefront", 810, "checksPending"))] }),
    ticket("storefront", 202, "Show shipping before payment", { workers: [w("storefront", 202, "1/1", "idle", 11, pr("storefront", 811, "ready"))] }),
    ticket("storefront", 203, "Remember the last payment method", { upAt: ago(14) }),
    ticket("console", 310, "Invoice preview in the console", { workers: [w("console", 310, "1/1", "running", 6, pr("console", 990, "open"))] }),
    ticket("console", 311, "Prorate plan changes", { workers: [w("console", 311, "1/1", "idle", 12, pr("console", 991, "checksPending"))] }),
    ticket("console", 312, "Export invoices as CSV", { status: "running", lastProgressAt: ago(5) }),
    ticket("themes", 120, "Read saved theme settings", { workers: [w("themes", 120, "1/1", "running", 9, pr("themes", 131, "open"))] }),
    ticket("themes", 121, "Theme the console header", { workers: [w("themes", 121, "1/1", "running", 10, pr("themes", 132, "draft"))] }),
    ticket("atlas", 400, "Reindex search on deploy", { workers: [w("atlas", 400, "1/1", "failed", 50, pr("atlas", 410, "checksFailing"))], lastProgressAt: ago(50) }),
    ticket("atlas", 401, "Drop the stale search shards", { workers: [w("atlas", 401, "1/1", "running", 8, pr("atlas", 411, "open"))] }),
    ticket("atlas", 402, "Alert on reindex lag", { upAt: ago(20) }),
    ticket("jobs", 500, "Document the queue settings", { workers: [w("jobs", 500, "1/1", "idle", STALL_MINS, pr("jobs", 520, "open"))], lastProgressAt: ago(STALL_MINS), upAt: ago(STALL_MINS) }),
    ticket("jobs", 501, "Document worker retries", { lastProgressAt: ago(STALL_MINS), upAt: ago(STALL_MINS) }),
    ticket("jobs", 143, "Count cancelled runs in the retry budget", { workers: [w("jobs", 143, "1/1", "idle", 25, pr("jobs", 160, "ready"))] }),
    ticket("jobs", 144, "Cap retries per queue", { workers: [w("jobs", 144, "1/1", "idle", 30, pr("jobs", 161, "draft"))] }),
    ticket("atlas", 600, "Layered layout for the dependency graph", { workers: [w("atlas", 600, "1/1", "running", 4, pr("atlas", 620, "open"))] }),
    ticket("atlas", 601, "Keep graph positions across reloads", { workers: [w("atlas", 601, "1/1", "running", 6, pr("atlas", 621, "checksPending"))] }),
    ticket("atlas", 602, "Trace the critical path", { status: "running", upAt: ago(4), lastProgressAt: ago(3) }),
    ticket("atlas", 603, "Fold finished branches", { status: "launching", upAt: ago(1), lastProgressAt: ago(1) }),
  ];
}

export interface LoadInitiative {
  id: string;
  name: string;
  kind: "epic_run" | "epic" | "track" | "milestone";
  repo: string;
  done: number;
  total: number | null;
  ready: number;
  threads: string[];
}

export const INITIATIVES: LoadInitiative[] = [
  { id: "run-sync", name: "Sync engine v2", kind: "epic_run", repo: "acme/ledger", done: 5, total: 12, ready: 2, threads: ["th-ledger-101", "th-ledger-102", "th-ledger-103", "th-ledger-104"] },
  { id: "epic:acme/storefront#200", name: "Checkout redesign", kind: "epic", repo: "acme/storefront", done: 3, total: 7, ready: 0, threads: ["th-storefront-201", "th-storefront-202", "th-storefront-203"] },
  { id: "track:billing", name: "Billing", kind: "track", repo: "acme/console", done: 0, total: null, ready: 0, threads: ["th-console-310", "th-console-311", "th-console-312"] },
  { id: "milestone:2.0", name: "Milestone 2.0", kind: "milestone", repo: "acme/themes", done: 0, total: null, ready: 0, threads: ["th-themes-120", "th-themes-121"] },
  { id: "run-search", name: "Search reindex", kind: "epic_run", repo: "acme/atlas", done: 1, total: 6, ready: 0, threads: ["th-atlas-400", "th-atlas-401", "th-atlas-402"] },
  { id: "track:docs", name: "Docs refresh", kind: "track", repo: "acme/jobs", done: 0, total: null, ready: 0, threads: ["th-jobs-500", "th-jobs-501"] },
  { id: "epic:acme/jobs#140", name: "Retry budget", kind: "epic", repo: "acme/jobs", done: 2, total: 4, ready: 0, threads: ["th-jobs-143", "th-jobs-144"] },
  { id: "run-graph", name: "Graph layout", kind: "epic_run", repo: "acme/atlas", done: 0, total: 5, ready: 1, threads: ["th-atlas-600", "th-atlas-601", "th-atlas-602", "th-atlas-603"] },
];

export const STALLED = "track:docs";
export const SNOOZED_ON = "epic:acme/jobs#140";

function card(id: string, kind: string, repo: string, n: number, text: string, options: string[], waited: number, over: Record<string, unknown> = {}) {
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
    ...over,
  };
}

const merge = (id: string, repo: string, n: number, change: number, waited: number) =>
  card(id, "gate", repo, n, `Checks are green.\n**ACTION NEEDED:** merge #${change} at head d4db97c: reply "merge", or review it first, here: https://github.com/acme/${repo}/pull/${change}\n\n- "merge": lands PR #${change} on main\n- "hold": leaves it open`, ["merge", "hold"], waited);

export const SNOOZED = [
  card("s1", "gate", "jobs", 143, 'Merge #160 once the release branch is cut?\n\n- "merge": lands PR #160 on main\n- "hold": leaves it open', ["merge", "hold"], 40, { snoozedUntil: later(45), readyWhen: "after the release branch is cut" }),
  card("s2", "question", "jobs", 144, 'Should the per-queue cap count paused runs?\n\n- "yes": counts them\n- "no": skips them', ["yes", "no"], 55, { snoozedUntil: later(180) }),
];

export const MERGE_LEDGER = merge("c1", "ledger", 103, 152, 14);

export const URGENT = card("c9", "blocker", "console", 311, 'CI is red on main after the proration change. Retry the run, or revert #991?\n\n- "retry": reruns the failed checks\n- "revert": reverts PR #991', ["retry", "revert"], 0);

const MORE = [
  card("c2", "blocker", "atlas", 400, 'The reindex worker failed: the search cluster refused the bulk write. Retry, or drop the ticket?\n\n- "retry": relaunches the worker\n- "drop": closes atlas#400', ["retry", "drop"], 50),
  merge("c3", "storefront", 202, 811, 11),
  card("c4", "question", "themes", 121, 'Should the console header follow the system theme?\n\n- "yes": follows it\n- "no": keeps the saved theme', ["yes", "no"], 22),
  card("c5", "question", "ledger", 102, 'Batch size for conflict resolution?\n\n- "100": smaller batches\n- "500": fewer round trips', ["100", "500"], 33),
  merge("c6", "atlas", 601, 621, 6),
];

export const DUE = { 0: [], 1: [MERGE_LEDGER], 6: [MERGE_LEDGER, ...MORE] } as const;

export type DueCount = keyof typeof DUE;

export const asksFor = (due: DueCount, extra: object[] = []) => [...extra, ...DUE[due], ...SNOOZED];

interface Moved {
  id: string;
  kind: "merge" | "start";
  observedAt: string;
  mergedAt: string | null;
  pr: { forge: string; repo: string; number: number; reference: string; url: string } | null;
  tickets: { thread: string; missing: boolean; label: string; issue: string; part: null; initiative: null; done: boolean }[];
  repo: string;
  project: null;
}

const onBoard = (repo: string, n: number, done = false) => ({ thread: `th-${repo}-${n}`, missing: false, label: `${repo}#${n}`, issue: `acme/${repo}#${n}`, part: null, initiative: null, done });

function merged(repo: string, change: number, mins: number, by: [string, number]): Moved {
  return {
    id: `merge:github:acme/${repo}#${change}`,
    kind: "merge",
    observedAt: ago(mins),
    mergedAt: ago(mins + 2),
    pr: { forge: "github", repo: `acme/${repo}`, number: change, reference: `acme/${repo}#${change}`, url: `https://github.com/acme/${repo}/pull/${change}` },
    tickets: [onBoard(...by)],
    repo: `acme/${repo}`,
    project: null,
  };
}

function started(repo: string, n: number, mins: number): Moved {
  return { id: `start:th-${repo}-${n}`, kind: "start", observedAt: ago(mins), mergedAt: null, pr: null, tickets: [onBoard(repo, n)], repo: `acme/${repo}`, project: null };
}

export const MOVED: Moved[] = [
  started("atlas", 603, 1),
  started("atlas", 602, 4),
  merged("ledger", 149, 7, ["ledger", 101]),
  started("ledger", 104, 9),
  merged("storefront", 809, 18, ["storefront", 201]),
  started("storefront", 203, 14),
  merged("atlas", 619, 37, ["atlas", 600]),
];

export const MOVEMENT = { merges: 3, starts: 4 };

export function loadHistory(events: Moved[] = MOVED, over: Record<string, unknown> = {}) {
  const count = (kind: string) => events.filter((e) => e.kind === kind).length;
  return {
    status: "complete",
    windowMins: 60,
    from: ago(60),
    asOf: ago(0),
    recordedSince: ago(24 * 60),
    observedThrough: ago(1),
    staleAfter: later(30),
    gaps: [],
    merges: { total: count("merge"), shown: count("merge") },
    starts: { total: count("start"), shown: count("start") },
    truncated: false,
    events,
    error: null,
    ...over,
  };
}

const SLOT_CAP = 40;
const TICKET_CAP = 30;

export function loadBoard(asks: readonly object[] = asksFor(0), tree: LoadTicket[] = loadTree(), history: unknown = loadHistory()) {
  const base = boardState([...asks]);
  const slots = tree.reduce((n, t) => n + t.activeSlots, 0);
  const running = tree.filter((t) => t.status === "running").length;
  const workers = tree.flatMap((t) => t.workers).filter((x) => x.status === "running").length;
  return {
    ...base,
    flow: true,
    tree,
    history,
    counts: { cards: asks.length, tickets: tree.length, running, settled: 0, newIssues: 0 },
    openTickets: tree.length,
    maxTicketsTotal: TICKET_CAP,
    maxActiveWork: SLOT_CAP,
    stallThresholdMins: 240,
    capacity: {
      ...base.capacity,
      slotsUsed: tree.length,
      slotsCap: TICKET_CAP,
      slotsFree: TICKET_CAP - tree.length,
      activeWorkUsed: slots,
      activeWorkCap: SLOT_CAP,
      activeWorkFree: SLOT_CAP - slots,
      activeRunningWorkers: workers,
      waitingPersonOpenTickets: asks.length,
    },
  };
}

function rollup(e: LoadInitiative) {
  const ids = (from: number, n: number) => Array.from({ length: n }, (_, i) => `${e.repo}#${from + i}`);
  return {
    id: e.id,
    name: e.name,
    kind: e.kind,
    repo: e.repo,
    runId: e.kind === "epic_run" ? e.id : null,
    epicId: e.kind === "epic" ? e.id.slice(5) : null,
    progress: {
      done: e.done,
      total: e.total,
      running: 0,
      blocked: 0,
      failed: 0,
      needsYou: 0,
      idle: 0,
      paused: 0,
      waiting: 0,
      ready: e.ready,
      skipped: 0,
      graphWaiting: [],
      graphReady: ids(900, e.ready),
      graphDone: ids(800, e.done),
      graphSkipped: [],
      moreSubIssues: null,
    },
    slots: { used: 0, activeWork: 0, activeWorkers: 0, includesWatcher: false },
    health: { state: "idle", reason: "" },
    ticketThreads: e.threads,
  };
}

function queued(e: LoadInitiative, held: number) {
  const [owner = "acme", name = "widgets"] = e.repo.split("/");
  return Array.from({ length: e.ready }, (_, i) => ({
    repo: e.repo,
    number: 900 + i,
    label: `${name}#${900 + i}`,
    url: `https://github.com/${owner}/${name}/issues/${900 + i}`,
    title: `${e.name} issue ${900 + i}`,
    priority: null,
    milestone: null,
    createdAt: ago(60),
    parent: null,
    unblockedBy: [],
    wait: { kind: "flowFull", actor: "work", hold: "enforced", next: `a flow ticket finishes or is paused: ${held} of ${held} flow slots are in use`, targets: [{ kind: "setting", key: "flow.maxTickets" }] },
  }));
}

const FLOW_REPOS = new Set(INITIATIVES.filter((e) => e.ready > 0).map((e) => e.repo));

export function loadFlow(initiatives: LoadInitiative[] = INITIATIVES) {
  const budget = (used: number, cap: number) => ({ used, cap, free: Math.max(0, cap - used) });
  const tree = loadTree();
  const slots = tree.reduce((n, t) => n + t.activeSlots, 0);
  const workers = tree.flatMap((t) => t.workers).filter((x) => x.status === "running").length;
  const running = tree.filter((t) => FLOW_REPOS.has(t.repo)).map((t) => ({ label: t.label, repo: t.repo, number: Number(t.label.split("#")[1]), url: `https://github.com/${t.issue.replace("#", "/issues/")}`, thread: t.thread, link: null }));
  const tickets = budget(tree.length, TICKET_CAP);
  const execution = budget(slots, SLOT_CAP);
  return {
    enabled: true,
    launch: "auto",
    maxTickets: running.length,
    maxTicketsTotal: TICKET_CAP,
    active: running.length,
    free: 0,
    running,
    queue: initiatives.flatMap((e) => queued(e, running.length)),
    blocked: [],
    skipped: [],
    runs: [],
    capacity: { flow: budget(running.length, running.length), tickets, execution, room: Math.min(tickets.free, execution.free), free: 0, heldBy: "flow", runningWorkers: workers, pendingLaunches: 0, watchers: 0, offers: 0, eligible: 3, runs: [] },
    graph: { nodes: [], edges: [], warnings: [] },
    initiatives: initiatives.map(rollup),
    syncedAt: ago(1),
    stale: false,
  };
}

export const OPEN_PRS = loadTree().flatMap((t) => t.workers.flatMap((x) => (x.pr ? [x.pr.url] : [])));

export function pilotDecision() {
  const title = "Restore offline access to saved searches and reconcile edits made on other devices during the staged rollout";
  const status = "The compatibility checks passed on both mobile platforms. The release candidate is ready for the next group of testers.";
  const request = 'Reply "publish" to release the offline search changes in PR #81 to the pilot group, or "hold" to wait for the next window.';
  const card = { ...gateCards(1)[0]!, text: status, glanceText: `${status}\n\n${request}`, options: ["publish", "hold"], prUrl: "https://github.com/acme/widgets/pull/81" };
  const state = { ...boardState([card]), tree: [{ thread: card.ticket, label: card.label, issue: "acme/widgets#10", title, status: "idle", done: false }] };
  return { title, status, request, card, state };
}

export function mixedGlance() {
  const repo = "acme/widgets";
  const group = (name: string, threads: number[], ready = 0): LoadInitiative => ({
    id: "run-" + name, kind: "epic_run", name, repo, threads: threads.map(n => "th-widgets-" + n), done: 0, total: 3, ready,
  });
  const base = loadFlow([
    group("Accounts", [1, 2]), group("Billing", [3]), group("Catalog", [4]), group("Delivery", [5]),
    group("Queued", [], 1), group("Unstarted", []), { ...group("Released", []), done: 3 },
  ]);
  const dependency = (number: number, name: string) => ({
    id: repo + "#" + number, repo, number, label: "widgets#" + number, title: name + " dependency",
    state: "open", tracked: true, labels: [], track: "", subIssues: [], blockedBy: [repo + "#90"], unlocks: [],
    flowList: null, ready: false, external: false, ticket: null, warnings: [], initiativeId: "run-" + name,
  });
  const nodes = [dependency(51, "Delivery"), dependency(52, "Delivery"), dependency(61, "Unstarted")];
  const initiatives = base.initiatives.map(i => {
    const graphWaiting = nodes.filter(n => n.initiativeId === i.id).map(n => n.id);
    return { ...i, completed: i.name === "Released", progress: {
      ...i.progress, graphWaiting, waiting: graphWaiting.length, failed: Number(i.name === "Accounts"),
    } };
  });
  const flow = { ...base, initiatives, graph: { ...base.graph, nodes }, stale: true };
  const tree = [
    ticket("widgets", 1, "Balances", { workers: [worker("widgets", 1, "1/2", "running", 1), worker("widgets", 1, "2/2", "running", 1)] }),
    ticket("widgets", 2, "Imports", { workers: [worker("widgets", 2, "1/1", "failed", 1)] }),
    ticket("widgets", 3, "Fees", { workers: [worker("widgets", 3, "1/1", "running", 1)] }),
    ticket("widgets", 4, "Inventory", { status: "running" }),
    ticket("widgets", 5, "Shipping", { workers: [worker("widgets", 5, "1/1", "running", 1)] }),
    { ...ticket("widgets", 6, "Loose ends", { workers: [worker("widgets", 6, "1/1", "running", 1)] }), label: "Cleanup", repo: "", issue: "" },
  ];
  const board = loadBoard([], tree);
  const recovered = tree.map(t => t.label === "widgets#2" ? { ...t, workers: t.workers.map(w => ({ ...w, status: "running" })) } : t);
  const closed = recovered.map(t => t.label === "widgets#5" ? { ...t, done: true, status: "done" } : t);
  return { board, flow, recovered: { ...loadBoard([], recovered), rev: 2 }, closed: { ...loadBoard([], closed.filter(t => !t.done)), tree: closed, rev: 3 } };
}
