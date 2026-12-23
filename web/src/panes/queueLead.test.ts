import { describe, expect, it } from "vitest";
import type { FlowView } from "../api/generated/FlowView";
import { card, flowView } from "../test/fixtures";
import { at, blocked, issue, ref, run, wait } from "../test/flow";
import { node } from "../test/tickets";
import { commonBlocker, sharedSetting, sharedWait } from "./FlowQueue";
import { holdLine, lastRead, LEAD_OFF, LEAD_UNCONFIRMED, leadOf, runStarts, splitLine, type LeadInput } from "./queueLead";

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
    expect(l).toMatchObject({ kind: "next", line: "Ready. Moves on when the next flow pass launches it while a slot stays free.", ready: 2, waiting: 1, waitingShown: 1, openRuns: 1, runs: 2, card: null, slots: { label: "1 of 2 flow slots free · launch: ask", mode: "ask", free: 1, limit: 2 } });
    expect(l.next?.number).toBe(1);
    const full = issue(1, { wait: wait("flowFull", [at.setting("flow.maxTickets")], { next: "a flow ticket finishes or is paused: 2 of 2 flow slots are in use" }) });
    expect(lead({ ...v, queue: [full] }).line).toBe("Ready. Waits until a flow ticket finishes or is paused: 2 of 2 flow slots are in use.");
    expect(lead({ ...v, queue: [issue(1)] }).line).toBe("Ready. Wait reason unknown.");
  });

  it("points an offered next issue at its launch card, ahead of the queue order", () => {
    const v = flowView({ free: 1, queue: [queued(1, 3), offered(3, "c9")] });
    const l = lead(v);
    expect(l).toMatchObject({ kind: "next", card: "c9", line: "Offered a free slot. Answer its launch card in Needs you." });
    expect(l.next?.number).toBe(3);
    const behind = issue(1, { wait: wait("queued", [at.card("c9")], { actor: "person", next: "a person skips launch card c9, or the ticket it launches finishes: the card holds the free flow slots" }) });
    expect(lead(flowView({ queue: [behind] }))).toMatchObject({ card: null, line: "Ready. Waits until a person skips launch card c9, or the ticket it launches finishes: the card holds the free flow slots." });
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
    expect(lead(flowView({ launch: "off", queue: [off] }))).toMatchObject({ kind: "manual", line: "Auto-launch off. Start from Plan work.", card: null });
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

  it("marks a stale read and claims no slot from it", () => {
    const v = flowView({ free: 1, queue: [starts(1)] });
    expect(lead({ ...v, stale: true }).stale).toBe("GitHub read failed. Showing the last queue.");
    expect(lead({ ...v, stale: true }, { at: "10:02" })).toMatchObject({
      kind: "next",
      line: LEAD_UNCONFIRMED,
      slots: null,
      fresh: null,
      stale: "GitHub read failed. Last read 10:02.",
    });
    expect(lead(v)).toMatchObject({ stale: null, line: "Ready. Moves on when the next flow pass launches it while a slot stays free." });
    expect(lead(v, { error: "HTTP 502", at: "10:02" })).toMatchObject({ kind: "next", line: LEAD_UNCONFIRMED, stale: "Refresh failed (HTTP 502). Last read 10:02." });
    expect(lead(flowView({ stale: true, queue: [offered(1, "c9")] }))).toMatchObject({ card: null, line: LEAD_UNCONFIRMED });
    const off = issue(1, { wait: wait("manual", [at.setting("flow.launch")], { next: "a person launches it from Plan work" }) });
    expect(lead(flowView({ stale: true, launch: "off", queue: [off] })).line).toBe("Auto-launch off. Start from Plan work.");
  });

  it("says when the queue was read", () => {
    const v = flowView({ queue: [issue(1)] });
    expect(lead(v, { at: "10:02" }).fresh).toBe("Read at 10:02.");
    expect(lead(v, { at: "10:02", refreshing: true }).fresh).toBe("Refreshing. Read at 10:02.");
    expect(lead(v, { refreshing: true }).fresh).toBe("Refreshing.");
    expect(lead(v).fresh).toBeNull();
    expect(lead(null, { at: "10:02" }).fresh).toBeNull();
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
    expect(l).toMatchObject({ kind: "blocked", line: "No issues ready: 2 issues wait on other work, and 2 runs are open.", waiting: 2, openRuns: 2, runs: 3 });
    expect(l.bottleneck?.label).toBe("widgets#5");
    expect(l.holds).toBe("2 issues");
    const one = { ...v, topBottleneck: { ...v.topBottleneck!, directCount: 1, directIssues: ["acme/widgets#4"], transitiveCount: 1, transitiveIssues: ["acme/widgets#4"] } };
    expect(lead(one).holds).toBe("widgets#4");
    const pair = wait("blocker", [at.issue(5), at.issue(6)], { next: "widgets#5, widgets#6 close" });
    const row = blocked(4, { blockers: [ref(5), ref(6)], wait: pair });
    const several = { ...one, blocked: [row] };
    expect(lead(several).blockers).toBe(2);
    expect(holdLine([row, blocked(7, { external: true })])).toBe("1 waits on outside work, 1 on other issues.");
    expect(lead({ ...several, stale: true }).blockers).toBeNull();
    for (const extra of [
      { moreBlockers: true },
      { blockedLabel: true },
      { wait: { ...pair, next: "the issue is reviewed" } },
      { wait: { ...pair, targets: [at.issue(5), at.issue(6, "other/widgets")] } },
      { blockers: [{ ...ref(5), url: "" }, ref(6)] },
    ]) expect(lead({ ...one, blocked: [{ ...row, ...extra }] }).blockers).toBeNull();
    expect(lead({ ...v, blocked: [blocked(4)], runs: [] }).line).toBe("No issues ready: 1 issue waits on other work.");
  });

  it("keeps a held next issue but drops its slot promise when the read turns stale", () => {
    const held = lead(flowView({ queue: [starts(1)], free: 1 }));
    const stale = lead(flowView({ queue: [starts(3), starts(1)], free: 1, stale: true }));
    const shown = lastRead(held, stale, []);
    expect(shown).toMatchObject({ kind: "next", next: { number: 1 }, slots: null, fresh: null, stale: stale.stale, line: LEAD_UNCONFIRMED });
    expect(lastRead(held, held, [])).toBe(held);
    expect(lastRead(held, lead(flowView({ queue: [starts(3)], free: 1 })), [])).toMatchObject({ next: { number: 1 }, line: LEAD_UNCONFIRMED });
    const offer = lead(flowView({ queue: [offered(1, "c1")], free: 1 }));
    const open = card({ id: "c1", flow: { repo: "acme/widgets", number: 1, label: "widgets#1", url: "", title: "", priority: null } as never });
    const reordered = lead(flowView({ queue: [offered(3, "c3"), offered(1, "c1")], free: 1 }));
    expect(lastRead(offer, reordered, [open])).toMatchObject({ next: { number: 1 }, card: "c1", line: offer.line });
    expect(lastRead(offer, reordered, [])).toMatchObject({ next: { number: 1 }, card: null, line: LEAD_UNCONFIRMED });
  });

  it("takes a held next issue's slot claim from the newest read", () => {
    const held = lead(flowView({ queue: [starts(1), queued(2)], free: 1 }));
    const fullWait = wait("flowFull", [at.setting("flow.maxTickets")], { next: "a flow ticket finishes or is paused: 2 of 2 flow slots are in use" });
    const full = lead(flowView({ queue: [issue(1, { wait: fullWait }), queued(2)], free: 0 }));
    const waits = "Ready. Waits until a flow ticket finishes or is paused: 2 of 2 flow slots are in use.";
    expect(lastRead(held, full, [])).toMatchObject({ next: { number: 1 }, line: waits, slots: full.slots });
    const stale = lead(flowView({ queue: [starts(1), queued(2)], free: 1, stale: true }));
    expect(lastRead(lastRead(held, stale, []), full, [])).toMatchObject({ stale: null, line: waits });
  });

  it("stops calling a held screen empty once the read is unconfirmed", () => {
    const stale = lead(flowView({ stale: true }));
    expect(lastRead(lead(flowView()), stale, [])).toMatchObject({ kind: "error", line: "Queue unconfirmed. It was empty at the last read." });
    expect(lastRead(lead(flowView({ runs: [run("r1", "active")] })), stale, [])).toMatchObject({ kind: "error" });
    expect(lastRead(lead(flowView()), lead(flowView({ stale: true, queue: [starts(1)] })), [])).toMatchObject({ kind: "error", line: "Queue unconfirmed.", next: null });
  });

  it("drops a held failure once the queue is read again", () => {
    const stale = lead(flowView({ stale: true, runs: [run("r1", "active")] }));
    const good = lead(flowView({ runs: [run("r1", "active")] }));
    expect(lastRead(stale, good, [])).toBe(good);
    expect(lastRead(stale, lead(flowView({ stale: true })), [])).toBe(stale);
  });

  it("covers skipped work, open runs and an empty queue", () => {
    expect(lead(flowView({ stale: true, runs: [run("r1", "active")] }))).toMatchObject({ kind: "error", line: "Queue unconfirmed. It was empty at the last read, with 1 run open." });
    expect(lead(flowView({ skipped: [issue(7)] }))).toMatchObject({ kind: "skipped", line: "Nothing is ready. The flow skipped 1 issue." });
    expect(lead(flowView({ runs: [run("r1", "active")] }))).toMatchObject({ kind: "runs", line: "Nothing is queued, and 1 run is open." });
    const empty = lead(flowView({ runs: [run("r1", "done")] }));
    expect(empty.kind).toBe("empty");
    expect(empty.line).toBe("The queue is empty. Matching open issues in covered repositories join automatically.");
    expect(empty).toMatchObject({ waiting: 0, openRuns: 0, runs: 1 });
    expect(empty.line).not.toContain("Auto-launch is off");
    expect(lead(flowView({ launch: "off" })).line).toContain("Auto-launch is off.");
    expect(lead(flowView({ stale: true }))).toMatchObject({
      kind: "error",
      line: "Queue unconfirmed. It was empty at the last read.",
    });
  });

  it("tells a filter with no ready match from an empty queue", () => {
    const v = flowView({ queue: [issue(1), issue(2)], blocked: [blocked(4), blocked(5)] });
    const none: Partial<LeadInput> = { filtering: true, match: () => false, count: (n, total) => `${n}/${total}` };
    expect(lead(v, none)).toMatchObject({ kind: "nomatch", line: "No ready issues match the filter. 2 issues are ready in all.", next: null, readyShown: "0/2", waitingShown: "0/2" });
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

describe("what holds the queue", () => {
  const by = (n: number, kind: Parameters<typeof wait>[0]) => blocked(n, { wait: wait(kind, [at.issue(9)]) });

  it("counts blocked issues by the kind of work they wait on", () => {
    expect(holdLine([by(1, "blocker"), by(2, "cycle"), by(3, "openPr"), blocked(4, { external: true }), by(5, "blockedLabel")])).toBe("1 waits on outside work, 2 on other issues, 1 on an open PR, 1 on something else.");
    expect(holdLine([by(1, "blocker"), by(2, "openPr"), by(3, "prStack")])).toBe("1 waits on another issue, 2 on open PRs.");
  });

  it("stays silent when every issue waits the ordinary way", () => {
    expect(holdLine([])).toBe("");
    expect(holdLine([by(1, "blocker"), by(2, "blocker")])).toBe("");
    expect(holdLine([blocked(1, { external: true }), by(2, "external")])).toBe("All of them wait on outside work.");
  });

  it("splits a line into its headline and its reason without losing a character", () => {
    expect(splitLine("No issues ready: 3 issues wait on other work.")).toEqual(["No issues ready", ": ", "3 issues wait on other work."]);
    expect(splitLine("Ready. Waits until a ticket finishes: 2 of 2 in use.")).toEqual(["Ready", ". ", "Waits until a ticket finishes: 2 of 2 in use."]);
    expect(splitLine("Reading the flow queue.")).toEqual(["Reading the flow queue.", "", ""]);
  });

  it("shares a setting only across identical waits with a single matching destination", () => {
    const w = wait("flowFull", [at.setting("flow.maxTickets")]);
    const other = { ...w, targets: [at.setting("maxTicketsTotal")] };
    expect(sharedSetting([w, w, w])).toBe("flow.maxTickets");
    expect(sharedSetting([w, w])).toBeUndefined();
    expect(sharedSetting([w, other, w])).toBeUndefined();
    expect(sharedSetting([w, w, { ...w, targets: [...w.targets, at.card("c2")] }])).toBeUndefined();
    expect(sharedSetting([w, w, { ...w, next: "a different event" }])).toBeUndefined();
    expect(sharedSetting([w, w, null])).toBeUndefined();
  });

  it("shares only one identical blocker and never an action on the issue itself", () => {
    const row = (n: number, target = 5) => blocked(n, { wait: wait("blocker", [at.issue(target)]) });
    expect(commonBlocker([row(1), row(2), row(3)])?.ref.number).toBe(5);
    expect(commonBlocker([row(1), row(2), row(5)])).toBeUndefined();
    expect(commonBlocker([row(1), row(2), row(3, 9)])).toBeUndefined();
    expect(commonBlocker([row(1), row(2), blocked(3)])).toBeUndefined();
    for (const extra of [
      { moreBlockers: true },
      { unresolved: ["follow-up"] },
      { blockers: [ref(7)] },
      { wait: wait("blocker", [at.issue(5, "other/widgets")]) },
      { wait: wait("blocker", [at.issue(5)], { hold: "none" }) },
    ]) {
      expect(commonBlocker([row(1), row(2), { ...row(3), ...extra }])).toBeUndefined();
    }
  });

  it("says a wait once when at least three rows share it", () => {
    const full = wait("flowFull", [at.setting("flow.maxTickets")], { next: "a flow ticket finishes" });
    const other = wait("blocker", [at.issue(5)], { next: "widgets#5 closes" });
    expect(sharedWait([full, full])).toBeNull();
    expect(sharedWait([full, full, full])?.line).toMatch(/^All 3 wait until a flow ticket finishes/);
    expect(sharedWait([full, other, full, null, full])?.line).toMatch(/^3 wait until a flow ticket finishes/);
  });
});
