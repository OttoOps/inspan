import type { BoardLayouts } from "../api/generated/BoardLayouts";
import type { BucketLayout } from "../api/generated/BucketLayout";
import type { BoardState } from "../api/generated/BoardState";
import type { DispatchHistory } from "../api/generated/DispatchHistory";
import type { FlowView } from "../api/generated/FlowView";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { PlanModel } from "../api/generated/PlanModel";
import type { PlanPr } from "../api/generated/PlanPr";
import type { SplitPlan } from "../api/generated/SplitPlan";
import type { UsageStats } from "../api/generated/UsageStats";
import served from "../api/fixtures/board-layouts.json";
import { BUCKETS, defaultPresetFor, STACKED_DISPATCH } from "../api/layouts";
import { CACHE_PREFIX } from "../layout/document";

export function card(overrides: Partial<PlacedCard> = {}): PlacedCard {
  return {
    repo: "acme/widgets",
    project: null,
    id: "c1",
    kind: "gate",
    label: "widgets#12",
    ticket: "thread-1",
    link: null,
    text: "Merge #81 at d4db97c?\nChecks are green.",
    handle: "m1",
    options: ["merge", "hold"],
    at: "2026-12-01T10:00:00Z",
    atLocal: "2026-12-01 03:00",
    token: "tok-1",
    ...overrides,
  };
}

export function exceptionCard(thread: string, overrides: Partial<PlacedCard> = {}): PlacedCard {
  return card({
    kind: "exception", ticket: null, label: "One-time exception", options: [], handle: null,
    text: "Allow once? Run the smoke test early",
    exception: {
      thread, project: null, request: "one", expiresAt: "2026-12-01T11:30:00Z",
      scope: { kind: "process", action: "Run the smoke test early", target: "staging at build 284", reason: "The deployment window closes soon." },
    },
    ...overrides,
  });
}

export function boardState(overrides: Partial<BoardState> = {}): BoardState {
  return {
    rev: 1,
    cards: [],
    causes: [],
    tree: [],
    feed: [],
    asks: [],
    settled: { tickets: [], asks: [] },
    contexts: [],
    newIssues: [],
    dismissedIssues: [],
    loosePrs: [],
    flow: false,
    flowTriage: null,
    counts: { cards: 0, tickets: 2, running: 1, settled: 0, newIssues: 0, closedAsks: 0 },
    flowMaxTickets: null,
    maxTicketsTotal: 4,
    maxActiveWork: 4,
    openTickets: 2,
    capacity: {
      slotsUsed: 1,
      slotsCap: 2,
      slotsFree: 1,
      activeWorkUsed: 1,
      activeWorkCap: 4,
      activeWorkFree: 3,
      activeRunningWorkers: 1,
      waitingPersonOpenTickets: 0,
      waitingPersonLaunchOffers: 0,
    },
    stallThresholdMins: 240,
    service: {
      version: "0.35.0",
      t3: { connected: true, lastError: null },
      tokenExpiresAt: null,
      tokenExpiresIso: null,
      watcher: { lastPass: null, lastPassAt: null, alive: true },
      openLinks: "tab",
      undoSecs: 5,
      update: null,
      restart: { calls: 0, drainSecs: 40 },
      skills: null,
      modelsRev: 0,
      modelsSession: "s",
    },
    routing: null,
    themeSessions: [],
    history: dispatchHistory(),
    ...overrides,
  };
}

export function dispatchHistory(overrides: Partial<DispatchHistory> = {}): DispatchHistory {
  return {
    status: "complete",
    windowMins: 60,
    from: "2026-12-01T09:00:00Z",
    asOf: "2026-12-01T10:00:00Z",
    recordedSince: "2026-12-01T08:00:00Z",
    observedThrough: "2026-12-01T09:58:00Z",
    staleAfter: "2026-12-01T10:28:00Z",
    gaps: [],
    merges: { total: 0, shown: 0 },
    starts: { total: 0, shown: 0 },
    truncated: false,
    events: [],
    error: null,
    ...overrides,
  };
}

export function flowView(overrides: Partial<FlowView> = {}): FlowView {
  return {
    enabled: true,
    launch: null,
    maxTickets: 2,
    maxTicketsTotal: 4,
    active: 1,
    free: 1,
    running: [],
    queue: [],
    blocked: [],
    skipped: [],
    ...overrides,
  };
}

export function usageStats(overrides: Partial<UsageStats> = {}): UsageStats {
  return {
    mode: "pool",
    source: null,
    pool: null,
    strategy: null,
    error: null,
    warnings: [],
    members: [],
    window: "24h",
    since: null,
    sinceLocal: null,
    at: "2026-12-01T10:00:00Z",
    picks: 0,
    shareBasis: "picks",
    reasons: null,
    series: null,
    recent: [],
    former: [],
    tokens: null,
    tokenSeries: null,
    running: null,
    runningError: null,
    ...overrides,
  };
}

export function boardLayouts(overrides: Partial<BoardLayouts> = {}): BoardLayouts {
  return {
    version: 1,
    defaultPreset: served.defaultPreset,
    maxBytes: served.maxBytes,
    buckets: [],
    presets: structuredClone(served.presets),
    discarded: [],
    ...overrides,
  };
}

export const PICKED_AT = "2026-12-03T10:00:00Z";

export function pickedBuckets(preset: string = STACKED_DISPATCH): BucketLayout[] {
  return BUCKETS.map((bucket) => ({ bucket, active: preset, defaultPreset: defaultPresetFor(bucket), layout: null, updatedAt: PICKED_AT }));
}

export function pickedCache(preset: string = STACKED_DISPATCH): Record<string, string> {
  return Object.fromEntries(BUCKETS.map((bucket) => [CACHE_PREFIX + bucket, JSON.stringify({ preset, layout: null })]));
}

export interface Call {
  url: string;
  init: RequestInit;
}

export type Reply = { status: number; body?: unknown; text?: string } | { throws: unknown };

export function fakeFetch(reply: (call: Call) => Reply) {
  const calls: Call[] = [];
  const fn = async (input: RequestInfo | URL, init: RequestInit = {}): Promise<Response> => {
    const call = { url: String(input), init };
    calls.push(call);
    const r = reply(call);
    if ("throws" in r) throw r.throws;
    const text = r.text ?? (r.body === undefined ? "" : JSON.stringify(r.body));
    return new Response(text, { status: r.status, headers: { "Content-Type": "application/json" } });
  };
  return { fetch: fn as typeof fetch, calls };
}

export function headersOf(call: Call | undefined): Record<string, string> {
  return (call?.init.headers ?? {}) as Record<string, string>;
}

export function newIssue(id: string, repo = "acme/widgets", number = 21, overrides: Partial<NewIssueView> = {}): NewIssueView {
  const short = repo.split("/")[1] ?? repo;
  return {
    id,
    url: `https://github.com/${repo}/issues/${number}`,
    repo,
    number,
    label: `${short}#${number}`,
    title: `${short} issue ${number}`,
    note: null,
    thread: "th-a",
    threadLink: "https://app.t3.codes/threads/p/th-a",
    threadTitle: "Fix flaky sync",
    at: "2026-12-01T10:00:00Z",
    atLocal: "03:00 MST",
    dismissed: false,
    dismissedAt: null,
    dismissedAtLocal: null,
    checkedAtLocal: null,
    restoredAt: null,
    github: { state: "unknown", checkedAt: null, stale: null, nodeId: null, repoId: null, repo: null, number: null, closedAt: null, history: [] },
    coveredBy: [],
    disposition: "triage",
    reason: "unchecked",
    why: "Not checked on GitHub yet, and nothing on the board covers it.",
    route: null,
    ...overrides,
  };
}

export function planModel(overrides: Partial<PlanModel> = {}): PlanModel {
  return { state: "planned", model: "opus", effort: "high", instance: "claude", pool: null, source: "default", detail: null, fallback: null, warning: null, ...overrides };
}

export function splitPlan(overrides: Partial<SplitPlan> = {}): SplitPlan {
  const pr = (n: number, title: string, extra: Partial<PlanPr> = {}): PlanPr => ({
    n,
    title,
    branch: `feat/12-part-${n}`,
    scope: `Scope of part ${n}`,
    acceptance: `Part ${n} passes its tests`,
    subIssue: null,
    dependsOn: [],
    profile: null,
    worker: planModel(),
    reviewer: planModel({ model: "sol", instance: "codex", effort: null }),
    review: "review-loop",
    passes: [],
    publishing: [],
    differs: [],
    ...extra,
  });
  return {
    id: "p7",
    ticket: "th-12",
    label: "widgets#12",
    issue: "acme/widgets#12",
    at: "2026-12-01T10:00:00Z",
    atLocal: "2026-12-01 03:00",
    prs: [
      pr(1, "Store the plan", { profile: { name: "backend", source: "named for this PR" }, worker: planModel({ source: "profile backend (named for this PR)" }), differs: ["worker"] }),
      pr(2, "Show the plan", { dependsOn: ["PR 1"], worker: planModel({ pool: "fleet", model: null, effort: null, instance: null, source: "repo setting (.inspan.json)", detail: "mixed pool: one member picked at launch" }), differs: ["worker"] }),
    ],
    lead: planModel({ state: "running", source: "user setting", effort: "xhigh" }),
    worker: null,
    reviewer: planModel({ model: "sol", instance: "codex", effort: null, source: "repo setting (.inspan.json)" }),
    settings: [
      { label: "Tracker", value: "github-issues", how: "explicit" },
      { label: "Merge method", value: "rebase", how: "inferred" },
    ],
    approval: ["starts PR 1 of 2: Store the plan"],
    warnings: [],
    launches: [],
    ...overrides,
  };
}
