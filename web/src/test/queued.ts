import type { FlowView } from "../api/generated/FlowView";
import type { InitiativeRollup } from "../api/generated/InitiativeRollup";
import { at, blocked, issue, ref, wait } from "./flow";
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
