import type { BlockedIssue } from "../api/generated/BlockedIssue";
import type { FlowIssue } from "../api/generated/FlowIssue";
import type { IssueRef } from "../api/generated/IssueRef";
import type { RunView } from "../api/generated/RunView";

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
