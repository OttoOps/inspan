import { describe, expect, it } from "vitest";
import type { FlowView } from "../api/generated/FlowView";
import { flowView } from "../test/fixtures";
import { at, blocked, issue, ref, run, wait } from "../test/flow";
import { node } from "../test/tickets";
import { LEAD_OFF, leadOf, runStarts, type LeadInput } from "./queueLead";

const all: Pick<LeadInput, "filtering" | "match" | "count"> = { filtering: false, match: () => true, count: (n) => n };

function lead(v: FlowView | null, over: Partial<LeadInput> = {}) {
  return leadOf({ read: true, flowOn: true, v, error: null, ...all, ...over });
}

const starts = (n: number) => issue(n, { wait: wait("starts", [at.issue(n)], { next: "the next flow pass launches it while a slot stays free" }) });
const queued = (n: number, ahead = 1) => issue(n, { wait: wait("queued", [at.issue(ahead)], { next: "the issues picked ahead of it take the free slots" }) });
const offered = (n: number, id: string) => issue(n, { wait: wait("offered", [at.card(id)], { next: `a person answers launch card ${id}: it holds a free flow slot` }) });
const inRun = (kind: "runStarts" | "runSlot" | "runPaused" | "runHeld" | "runStalled", n: number, id: string, state: "active" | "paused" | "cancelled" = "active") =>
  issue(n, { wait: wait(kind, [at.run(id, state)], { next: `run ${id} moves on` }) });

describe("queue landing summary", () => {
  it("names the next ready issue and why it waits, in the server's words", () => {
    const v = flowView({ free: 1, maxTickets: 2, launch: "ask", queue: [starts(1), queued(2)], blocked: [blocked(4, { blockers: [ref(5)] })], runs: [run("r1", "active"), run("r2", "done")] });
    const l = lead(v);
    expect(l).toMatchObject({ kind: "next", line: "Ready. Moves on when the next flow pass launches it while a slot stays free.", ready: 2, waiting: 1, waitingShown: 1, openRuns: 1, runs: 2, card: null, slots: "1 of 2 flow slots free · launch: ask" });
    expect(l.next?.number).toBe(1);
    const full = issue(1, { wait: wait("flowFull", [at.setting("flow.maxTickets")], { next: "a flow ticket finishes or is paused: 2 of 2 flow slots are in use" }) });
    expect(lead({ ...v, queue: [full] }).line).toBe("Ready. Waits until a flow ticket finishes or is paused: 2 of 2 flow slots are in use.");
    expect(lead({ ...v, queue: [issue(1)] }).line).toBe("Ready. The flow gave no reason it waits.");
  });

  it("points an offered next issue at its launch card, ahead of the queue order", () => {
    const v = flowView({ free: 1, queue: [queued(1, 3), offered(3, "c9")] });
    const l = lead(v);
    expect(l).toMatchObject({ kind: "next", card: "c9", line: "Offered a free slot. Answer its launch card in Needs you." });
    expect(l.next?.number).toBe(3);
    const behind = issue(1, { wait: wait("queued", [at.card("c9")], { actor: "person", next: "a person answers launch card c9, which holds the free flow slots" }) });
    expect(lead(flowView({ queue: [behind] }))).toMatchObject({ card: null, line: "Ready. Waits until a person answers launch card c9, which holds the free flow slots." });
  });

  it("leads with what starts next, then the first waiting issue, past work runs hold", () => {
    const runFirst = lead(flowView({ queue: [starts(1), inRun("runStarts", 2, "a")], runs: [run("a", "active")] }));
    expect(runFirst).toMatchObject({ kind: "next", line: "Ready. Moves on when run a moves on." });
    expect(runFirst.next?.number).toBe(2);
    const slot = lead(flowView({ queue: [inRun("runSlot", 2, "a")], runs: [run("a", "active")] }));
    expect(slot).toMatchObject({ line: "Ready. Waits until run a moves on." });
    const past = lead(flowView({ queue: [inRun("runPaused", 1, "p", "paused"), queued(2)], runs: [run("p", "paused")] }));
    expect(past.next?.number).toBe(2);
    const launching = issue(4, { wait: wait("launching", [at.issue(4)], { next: "its launch is under way" }) });
    expect(lead(flowView({ queue: [queued(1), launching] })).line).toBe("Ready. Its launch is under way.");
    const off = issue(1, { wait: wait("manual", [at.setting("flow.launch")], { next: "a person launches it from Plan work" }) });
    expect(lead(flowView({ launch: "off", queue: [off] }))).toMatchObject({ kind: "manual", line: "Ready, but launch is off, so nothing starts on its own. Plan work launches it now.", card: null });
  });

  it("says when every ready issue is held by a paused, cancelled or stalled run", () => {
    expect(lead(flowView({ queue: [inRun("runPaused", 1, "p", "paused"), inRun("runPaused", 2, "p", "paused")] }))).toMatchObject({
      kind: "paused",
      line: "Nothing can start yet: all 2 ready issues are held by a paused flow run.",
      next: null,
    });
    expect(lead(flowView({ queue: [inRun("runHeld", 1, "c", "cancelled"), inRun("runHeld", 2, "c", "cancelled")] }))).toMatchObject({
      kind: "held",
      line: "Nothing can start yet: all 2 ready issues are held by a cancelled flow run.",
    });
    expect(lead(flowView({ queue: [inRun("runStalled", 1, "a")] }))).toMatchObject({ kind: "held", line: "Nothing can start yet: the ready issue is held by a flow run." });
    expect(lead(flowView({ queue: [inRun("runPaused", 1, "p", "paused"), inRun("runHeld", 2, "c", "cancelled")] }))).toMatchObject({
      kind: "held",
      line: "Nothing can start yet: all 2 ready issues are held by flow runs.",
    });
  });

  it("tells a filter that matches only paused work from no match", () => {
    const v = flowView({ free: 1, queue: [inRun("runPaused", 1, "p", "paused"), queued(2)], runs: [run("p", "paused")] });
    const only1: Partial<LeadInput> = { filtering: true, match: (i) => i.number === 1, count: (n, total) => `${n}/${total}` };
    expect(lead(v, only1)).toMatchObject({ kind: "paused", line: "Nothing can start yet: the ready issues that match the filter are held by a paused flow run." });
    expect(lead(v, { ...only1, match: () => false })).toMatchObject({ kind: "nomatch", line: "No ready issues match the filter. 2 issues are ready in all." });
  });

  it("marks a stale read", () => {
    expect(lead(flowView({ queue: [issue(1)], stale: true })).stale).toBe("Could not read the flow queue from GitHub, so this is the last read.");
    expect(lead(flowView({ queue: [issue(1)] })).stale).toBeNull();
    expect(lead(flowView({ queue: [issue(1)] }), { error: "HTTP 502" })).toMatchObject({ kind: "next", stale: "Could not read the flow queue from GitHub, so this is the last read." });
  });

  it("says why nothing can start while every issue waits", () => {
    const v = flowView({
      queue: [],
      blocked: [blocked(4, { blockers: [ref(5)] }), blocked(6, { blockers: [ref(5)] })],
      runs: [run("r1", "active"), run("r2", "paused"), run("r3", "cancelled")],
      graph: { nodes: [node(5, null)], edges: [], warnings: [] },
      topBottleneck: { issueId: "acme/widgets#5", initiativeId: "", directCount: 2, directIssues: [], transitiveCount: 2, transitiveIssues: [], crossScopeIssues: [] },
    });
    const l = lead(v);
    expect(l).toMatchObject({ kind: "blocked", line: "Nothing can start yet: 2 issues wait on other work, and 2 runs are open.", waiting: 2, openRuns: 2, runs: 3 });
    expect(l.bottleneck?.label).toBe("widgets#5");
    expect(lead({ ...v, blocked: [blocked(4)], runs: [] }).line).toBe("Nothing can start yet: 1 issue waits on other work.");
  });

  it("covers skipped work, open runs and an empty queue", () => {
    expect(lead(flowView({ skipped: [issue(7)] }))).toMatchObject({ kind: "skipped", line: "Nothing is ready. The flow skipped 1 issue." });
    expect(lead(flowView({ runs: [run("r1", "active")] }))).toMatchObject({ kind: "runs", line: "Nothing is queued, and 1 run is open." });
    const empty = lead(flowView({ runs: [run("r1", "done")] }));
    expect(empty.kind).toBe("empty");
    expect(empty.line).toMatch(/^The queue is empty\. .* Plan work launches one now\.$/);
    expect(empty).toMatchObject({ waiting: 0, openRuns: 0, runs: 1 });
  });

  it("tells a filter with no ready match from an empty queue", () => {
    const v = flowView({ queue: [issue(1), issue(2)], blocked: [blocked(4), blocked(5)] });
    const none: Partial<LeadInput> = { filtering: true, match: () => false, count: (n, total) => `${n}/${total}` };
    expect(lead(v, none)).toMatchObject({ kind: "nomatch", line: "No ready issues match the filter. 2 issues are ready in all.", next: null, waitingShown: "0/2" });
    expect(lead(flowView(), none).kind).toBe("empty");
    expect(lead(flowView({ skipped: [issue(7), issue(8)] }), none)).toMatchObject({ kind: "nomatch", line: "Nothing is ready, and the filter hides the 2 issues the flow skipped." });
    const second: Partial<LeadInput> = { filtering: true, match: (i) => i.number === 2, count: (n, total) => `${n}/${total}` };
    const l = lead({ ...v, queue: [starts(1), queued(2)] }, second);
    expect(l.next?.number).toBe(2);
    expect(l.line).toBe("Ready. Waits until the issues picked ahead of it take the free slots. First ready issue that matches the filter.");
  });

  it("explains a queue it cannot read", () => {
    expect(lead(null, { flowOn: false })).toMatchObject({ kind: "off", line: LEAD_OFF, waiting: null, openRuns: null });
    expect(lead(null, { read: false, flowOn: false })).toMatchObject({ kind: "loading", line: "Reading the flow queue." });
    expect(lead(null)).toMatchObject({ kind: "loading", line: "Reading the flow queue." });
    expect(lead(null, { error: "boom" })).toMatchObject({ kind: "error", line: "Could not read the flow queue from GitHub." });
    expect(lead(flowView({ enabled: false })).kind).toBe("disabled");
  });
});

describe("run starts", () => {
  it("names what each active run starts at the next pass, from the server's waits, in queue order", () => {
    const v = flowView({ queue: [inRun("runStarts", 3, "a"), inRun("runStarts", 1, "a"), inRun("runSlot", 2, "a"), inRun("runStarts", 4, "b"), queued(5)] });
    const labels = (m: Map<string, { label: string }[]>) => Object.fromEntries([...m].map(([k, xs]) => [k, xs.map((x) => x.label)]));
    expect(labels(runStarts(v))).toEqual({ a: ["widgets#3", "widgets#1"], b: ["widgets#4"] });
    expect(labels(runStarts(flowView({ queue: [queued(1)] })))).toEqual({});
  });
});
