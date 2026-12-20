import type { FlowView } from "../api/generated/FlowView";
import type { InitiativeRollup } from "../api/generated/InitiativeRollup";
import { at, blocked, issue, ref, run, wait } from "./flow";
import { flowWith, node, rollup } from "./tickets";

const id = (n: number) => `acme/widgets#${n}`;

export const noProgress = { ...rollup("x").progress, done: 0, total: null, running: 0, ready: 0, graphReady: [], graphDone: [] };

export const billing = rollup("track:billing", {
  kind: "track",
  name: "Billing",
  runId: null,
  epicId: null,
  progress: { ...noProgress, ready: 2, graphReady: [id(30), id(31)] },
  health: { state: "idle", reason: "No open ticket" },
});

export const exportsEpic = rollup("epic:acme/widgets#40", {
  kind: "epic",
  name: "Export formats",
  runId: null,
  epicId: id(40),
  progress: { ...noProgress, done: 1, total: 3, waiting: 2, graphDone: [id(41)], graphWaiting: [id(42), id(43)] },
  health: { state: "idle", reason: "No open ticket" },
});

export function queuedFlow(rollups: InitiativeRollup[] = [billing, exportsEpic], over: Partial<FlowView> = {}): FlowView {
  const run = rollup("run-1", { ticketThreads: ["th-12"], progress: { ...rollup("x").progress, ready: 0, graphReady: [] } });
  const nodes = [
    node(12, "run-1"),
    node(30, "track:billing", { ticket: null, flowList: "queue", ready: true, title: "Invoice export" }),
    node(31, "track:billing", { ticket: null, flowList: "queue", ready: true }),
    node(42, "epic:acme/widgets#40", { ticket: null, flowList: "blocked", blockedBy: [id(12)], parent: id(40) }),
    node(43, "epic:acme/widgets#40", { ticket: null, parent: id(40) }),
  ];
  return flowWith([run, ...rollups], nodes, {
    queue: [issue(30, { wait: wait("capFull", [at.setting("maxActiveWork")]) }), issue(31, { wait: wait("queued") })],
    blocked: [blocked(42, { blockers: [ref(12)], wait: wait("blocker", [at.issue(12)]) })],
    ...over,
  });
}

export const importsEpic = rollup("epic:acme/widgets#50", {
  kind: "epic",
  name: "Import formats",
  runId: null,
  epicId: id(50),
  progress: { ...noProgress, done: 1, total: 1, graphDone: [id(51)] },
  health: { state: "idle", reason: "No open ticket" },
});

export const opsRun = rollup("run-7", {
  kind: "lane_run",
  name: "Ops",
  runId: "run-7",
  epicId: null,
  progress: { ...noProgress, total: 2, waiting: 2, graphWaiting: [id(70), id(71)] },
  health: { state: "idle", reason: "No open ticket" },
});

export function rootedFlow(): FlowView {
  const base = queuedFlow([importsEpic, opsRun]);
  const nodes = [
    ...(base.graph?.nodes ?? []),
    node(50, "epic:acme/widgets#50", { ticket: null, flowList: "queue", ready: true, subIssues: [id(51)] }),
    node(51, "epic:acme/widgets#50", { ticket: null, state: "closed", parent: id(50) }),
    node(70, "run-7", { ticket: null, flowList: "skipped" }),
    node(71, "run-7", { ticket: null, flowList: "queue", ready: true }),
  ];
  const stalled = (n: number) => ({ status: "stalled", why: "Its ticket closed while the issue is still open", id: id(n), repo: "acme/widgets", number: n, label: `widgets#${n}`, url: "", title: `Issue ${n}` });
  return {
    ...base,
    graph: { nodes, edges: [], warnings: [] },
    runs: [run("run-7", "active", { members: [stalled(70), stalled(71)] })],
    queue: [issue(50, { wait: wait("capFull", [at.setting("maxActiveWork")]) }), issue(71, { wait: wait("runStalled", [at.run("run-7")]) })],
    skipped: [issue(70, { wait: wait("runStalled", [at.run("run-7")]) })],
  };
}
