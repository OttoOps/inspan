import { describe, expect, it } from "vitest";
import type { FlowView } from "../api/generated/FlowView";
import type { RunEntry } from "../api/generated/RunEntry";
import { card, flowView } from "../test/fixtures";
import { blocked, issue, ref, run } from "../test/flow";
import { node } from "../test/tickets";
import { LEAD_OFF, leadOf, runStarts, type LeadInput } from "./queueLead";

const all: Pick<LeadInput, "filtering" | "match" | "count"> = { filtering: false, match: () => true, count: (n) => n };

function lead(v: FlowView | null, over: Partial<LeadInput> = {}) {
  return leadOf({ read: true, flowOn: true, v, error: null, cards: [], ...all, ...over });
}

const member = (n: number): RunEntry => ({ status: "ready", why: "Waits for a free run slot", id: `acme/widgets#${n}`, repo: "acme/widgets", number: n, label: `widgets#${n}`, url: "", title: "" });

describe("queue landing summary", () => {
  it("names the next ready issue and its slot", () => {
    const v = flowView({ free: 1, maxTickets: 2, launch: "ask", queue: [issue(1), issue(2)], blocked: [blocked(4, { blockers: [ref(5)] })], runs: [run("r1", "active"), run("r2", "done")] });
    const l = lead(v);
    expect(l).toMatchObject({ kind: "next", line: "Ready, with a flow slot free.", ready: 2, waiting: 1, waitingShown: 1, openRuns: 1, runs: 2, card: null, slots: "1 of 2 flow slots free · launch: ask" });
    expect(l.next?.number).toBe(1);
    expect(lead({ ...v, free: 0 }).line).toBe("Ready, and waits for a flow slot to open.");
  });

  it("points an offered next issue at its launch card", () => {
    const v = flowView({ free: 1, queue: [issue(3)] });
    const offer = card({ id: "c9", flow: { repo: "acme/widgets", number: 3, label: "widgets#3", url: "", title: "", priority: null } as never });
    expect(lead(v, { cards: [offer] })).toMatchObject({ kind: "next", card: "c9", line: "Offered a free slot. Answer its launch card in Needs you." });
  });

  it("follows the scheduler: active runs first, then free issues, past paused runs", () => {
    const v = flowView({ free: 1, launch: "auto", queue: [issue(1), issue(2), issue(3)] });
    const active = (members: RunEntry[], slots = 1) => run("a", "active", { slots, members });
    const runFirst = lead({ ...v, runs: [active([member(2)])] });
    expect(runFirst).toMatchObject({ kind: "next", line: "Ready, with a slot free in the lane a run." });
    expect(runFirst.next?.number).toBe(2);
    const full = lead({ ...v, runs: [active([member(2), { ...member(4), status: "running" }])] });
    expect(full).toMatchObject({ line: "Ready, with a flow slot free." });
    expect(full.next?.number).toBe(1);
    const none = lead({ ...v, free: 0, queue: [issue(2)], runs: [active([member(2)])] });
    expect(none).toMatchObject({ line: "Ready, and waits for a free slot in the lane a run." });
    const stalled = lead({ ...v, runs: [active([{ ...member(1), status: "stalled" }])] });
    expect(stalled.next?.number).toBe(2);
    const pausedFirst = lead({ ...v, runs: [run("p", "paused", { members: [member(1)] })] });
    expect(pausedFirst).toMatchObject({ kind: "next", line: "Ready, with a flow slot free." });
    expect(pausedFirst.next?.number).toBe(2);
    expect(lead({ ...v, runs: [run("p", "paused", { members: [member(1), member(2), member(3)] })] })).toMatchObject({
      kind: "paused",
      line: "Nothing can start yet: all 3 ready issues are held by a paused flow run.",
      next: null,
    });
    expect(lead({ ...v, runs: [run("d", "done", { members: [member(1)] })] }).next?.number).toBe(1);
    const cancelled = lead({ ...v, runs: [run("c", "cancelled", { members: [member(1), member(2)], held: ["acme/widgets#1"] })] });
    expect(cancelled).toMatchObject({ line: "Ready, with a flow slot free." });
    expect(cancelled.next?.number).toBe(2);
    const off = lead({ ...v, launch: "off" });
    expect(off).toMatchObject({ kind: "manual", line: "Ready, but launch is off, so nothing starts on its own. Plan work launches it now.", card: null });
    expect(off.next?.number).toBe(1);
  });

  it("budgets runs on the global room and ranks free issues ahead of a full run", () => {
    const v = flowView({ free: 1, launch: "ask", queue: [issue(1), issue(2), issue(3)] });
    const full = run("a", "active", { slots: 1, members: [member(1), { ...member(4), status: "running" }] });
    const behind = lead({ ...v, runs: [full] });
    expect(behind).toMatchObject({ line: "Ready, with a flow slot free." });
    expect(behind.next?.number).toBe(2);
    const flowFull = lead({ ...v, free: 0, runs: [run("a", "active", { members: [member(3)] })] }, { room: 2 });
    expect(flowFull).toMatchObject({ line: "Ready, with a slot free in the lane a run." });
    expect(flowFull.next?.number).toBe(3);
    expect(lead({ ...v, free: 0, runs: [run("a", "active", { members: [member(3)] })] }, { room: 0 }).next?.number).toBe(1);
    const nested = lead({ ...v, runs: [run("a", "active", { members: [member(2)], nested: [{ id: "acme/widgets#1", repo: "acme/widgets", number: 1, label: "widgets#1", url: "", title: "" }] })] });
    expect(nested).toMatchObject({ line: "Ready, with a slot free in the lane a run." });
    expect(nested.next?.number).toBe(2);
    const stale = card({ id: "c9", flow: { repo: "acme/widgets", number: 1, label: "widgets#1", url: "", title: "", priority: null } as never });
    expect(lead({ ...v, runs: [run("a", "active", { members: [member(1)] })] }, { cards: [stale] })).toMatchObject({ card: null, line: "Ready, with a slot free in the lane a run." });
  });

  it("leads with an open launch card, which holds its slot ahead of the queue order", () => {
    const v = flowView({ free: 1, launch: "ask", queue: [issue(1), issue(2)] });
    const offer = card({ id: "c2", flow: { repo: "acme/widgets", number: 2, label: "widgets#2", url: "", title: "", priority: null } as never });
    const offered = lead(v, { cards: [offer] });
    expect(offered).toMatchObject({ kind: "next", card: "c2", line: "Offered a free slot. Answer its launch card in Needs you." });
    expect(offered.next?.number).toBe(2);
    expect(lead({ ...v, free: 2 }, { cards: [offer] }).next?.number).toBe(2);
    const auto = lead({ ...v, launch: "auto" }, { cards: [offer] });
    expect(auto).toMatchObject({ kind: "next", card: null, line: "Ready, with a flow slot free." });
    expect(auto.next?.number).toBe(1);
    const own = card({ id: "c1", flow: { repo: "acme/widgets", number: 1, label: "widgets#1", url: "", title: "", priority: null } as never });
    expect(lead({ ...v, launch: "auto" }, { cards: [own] })).toMatchObject({ card: null, line: "Ready, with a flow slot free." });
  });

  it("marks work held by a cancelled run or a stalled member as held, apart from paused", () => {
    const v = flowView({ free: 1, queue: [issue(1), issue(2)] });
    const cancelled = lead({ ...v, runs: [run("c", "cancelled", { members: [member(1), member(2)], held: ["acme/widgets#1", "acme/widgets#2"] })] });
    expect(cancelled).toMatchObject({ kind: "held", line: "Nothing can start yet: all 2 ready issues are held by a cancelled flow run.", openRuns: 0 });
    const stalled = lead({ ...v, queue: [issue(1)], runs: [run("a", "active", { members: [{ ...member(1), status: "stalled" }] })] });
    expect(stalled).toMatchObject({ kind: "held", line: "Nothing can start yet: the ready issue is held by a flow run." });
    const mixed = lead({ ...v, runs: [run("p", "paused", { members: [member(1)] }), run("c", "cancelled", { members: [member(2)], held: ["acme/widgets#2"] })] });
    expect(mixed).toMatchObject({ kind: "held", line: "Nothing can start yet: all 2 ready issues are held by flow runs." });
  });

  it("tells a filter that matches only paused work from no match", () => {
    const v = flowView({ free: 1, queue: [issue(1), issue(2)], runs: [run("p", "paused", { members: [member(1)] })] });
    const only1: Partial<LeadInput> = { filtering: true, match: (i) => i.number === 1, count: (n, total) => `${n}/${total}` };
    expect(lead(v, only1)).toMatchObject({ kind: "paused", line: "Nothing can start yet: the ready issues that match the filter are held by a paused flow run." });
    expect(lead(v, { ...only1, match: () => false }).kind).toBe("nomatch");
    const allPaused = { ...v, runs: [run("p", "paused", { members: [member(1), member(2)] })] };
    expect(lead(allPaused, { ...only1, match: () => false })).toMatchObject({ kind: "nomatch", line: "No ready issues match the filter. 2 issues are ready in all." });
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
    const l = lead(v, second);
    expect(l.next?.number).toBe(2);
    expect(l.line).toBe("Ready, and waits for a flow slot to open. First ready issue that matches the filter.");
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
  it("names what each active run starts at the next pick, in queue order and within the shared room", () => {
    const v = flowView({
      free: 2,
      queue: [issue(3), issue(1), issue(2), issue(4)],
      runs: [run("a", "active", { slots: 2, members: [member(1), member(2), member(3)] }), run("b", "active", { slots: 1, members: [member(4)] }), run("p", "paused", { members: [] })],
    });
    const labels = (m: Map<string, { label: string }[]>) => Object.fromEntries([...m].map(([k, xs]) => [k, xs.map((x) => x.label)]));
    expect(labels(runStarts(v, null))).toEqual({ a: ["widgets#3", "widgets#1"] });
    expect(labels(runStarts(v, 3))).toEqual({ a: ["widgets#3", "widgets#1"], b: ["widgets#4"] });
    expect(labels(runStarts(v, 0))).toEqual({});
  });
});
