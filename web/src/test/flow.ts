import type { BlockedIssue } from "../api/generated/BlockedIssue";
import type { FlowCapacity } from "../api/generated/FlowCapacity";
import type { FlowIssue } from "../api/generated/FlowIssue";
import type { IssueRef } from "../api/generated/IssueRef";
import type { RunView } from "../api/generated/RunView";
import type { WaitReason } from "../api/generated/WaitReason";
import type { WaitTarget } from "../api/generated/WaitTarget";

export function issue(n: number, over: Partial<FlowIssue> = {}): FlowIssue {
  return {
    repo: "acme/widgets",
    number: n,
    label: `widgets#${n}`,
    url: `https://github.com/acme/widgets/issues/${n}`,
    title: `Issue ${n}`,
    priority: null,
    milestone: null,
    createdAt: "2026-12-01T09:00:00Z",
    parent: null,
    unblockedBy: [],
    ...over,
  };
}

export function blocked(n: number, over: Partial<BlockedIssue> = {}): BlockedIssue {
  return { ...issue(n), blockers: [], moreBlockers: false, external: false, ...over };
}

export function ref(n: number, repo = "acme/widgets"): IssueRef {
  return { repo, number: n, label: `${repo.split("/")[1]}#${n}`, url: `https://github.com/${repo}/issues/${n}`, title: null };
}

export function run(id: string, state: RunView["state"], over: Partial<RunView> = {}): RunView {
  return {
    id,
    target: { kind: "lane", lane: "a" },
    slots: 1,
    state,
    startedAt: "",
    updatedAt: "",
    progress: { total: 0, running: 0, blocked: 0, ready: 0, waiting: 0, skipped: 0, stalled: 0, done: 0 },
    members: [],
    ...over,
  };
}

const ACTOR: Partial<Record<WaitReason["kind"], WaitReason["actor"]>> = {
  starts: "planner",
  offerNext: "planner",
  runStarts: "planner",
  conflict: "planner",
  offered: "person",
  manual: "person",
  runPaused: "person",
  openPr: "person",
  unresolved: "person",
  blockedLabel: "person",
  external: "person",
  cycle: "person",
  skipped: "person",
  launching: "nobody",
};

const FREE: ReadonlySet<WaitReason["kind"]> = new Set(["starts", "offerNext", "runStarts", "launching"]);

export function wait(kind: WaitReason["kind"], targets: WaitTarget[] = [], over: Partial<WaitReason> = {}): WaitReason {
  return { kind, actor: ACTOR[kind] ?? "work", hold: FREE.has(kind) ? "none" : "enforced", next: `the ${kind} wait ends`, targets, ...over };
}

export const at = {
  card: (id: string): WaitTarget => ({ kind: "card", id }),
  run: (id: string, state: RunView["state"] = "active"): WaitTarget => ({ kind: "run", id, state }),
  issue: (n: number, repo = "acme/widgets"): WaitTarget => ({ kind: "issue", repo, number: n, label: `${repo.split("/")[1]}#${n}`, url: `https://github.com/${repo}/issues/${n}` }),
  pr: (n: number, over: { repo?: string; draft?: boolean; author?: string | null; title?: string } = {}): WaitTarget => {
    const repo = over.repo ?? "acme/widgets";
    return {
      kind: "pr",
      repo,
      number: n,
      url: `https://github.com/${repo}/pull/${n}`,
      draft: over.draft ?? false,
      author: over.author === undefined ? "octocat" : over.author,
      ...(over.title !== undefined ? { title: over.title } : {}),
    };
  },
  setting: (key: Extract<WaitTarget, { kind: "setting" }>["key"]): WaitTarget => ({ kind: "setting", key }),
};

export function capacity(over: Partial<FlowCapacity> = {}): FlowCapacity {
  return {
    flow: { used: 1, cap: 2, free: 1 },
    tickets: { used: 2, cap: 4, free: 2 },
    execution: { used: 2, cap: 4, free: 2 },
    room: 2,
    free: 1,
    heldBy: null,
    runningWorkers: 1,
    pendingLaunches: 0,
    watchers: 0,
    offers: 0,
    eligible: 2,
    runs: [],
    idleReleaseMinutes: 120,
    ...over,
  };
}
