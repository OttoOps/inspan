import { describe, expect, it } from "vitest";
import { card, flowView } from "../test/fixtures";
import { blocked, issue, ref, run } from "../test/flow";
import { node } from "../test/tickets";
import {
  applySaid,
  blockerSegs,
  cancelSays,
  dueOf,
  fileConflictDetail,
  hotBlocked,
  prStackDetail,
  readyCount,
  readyFacts,
  readySlots,
  readyWhy,
  refText,
  runCounts,
  runLeft,
  runName,
  runNames,
  runNext,
  runStuck,
  slotsHeldBy,
  slotsLine,
  slotsTitle,
  sortRuns,
  triageOf,
  triageTitle,
  type Seg,
} from "./queue";

const text = (segs: readonly Seg[] | null) => (segs ?? []).map((s) => (typeof s === "string" ? s : refText(s.ref, s.home))).join("");

describe("flow queue helpers", () => {
  it("shortens a ref in its own repository only", () => {
    expect(refText(ref(4), "acme/widgets")).toBe("#4");
    expect(refText(ref(4), "ACME/Widgets")).toBe("#4");
    expect(refText(ref(4, "acme/gizmo"), "acme/widgets")).toBe("gizmo#4");
    expect(refText(ref(4), null)).toBe("widgets#4");
  });

  it("states priority, unblockers and the milestone due date", () => {
    expect(text(readyFacts(issue(1)).flat())).toBe("priority: none");
    const i = issue(1, { priority: "high", unblockedBy: [ref(2), ref(3, "acme/gizmo")], milestone: { title: "M1", dueOn: "2026-12-09T00:00:00Z" } });
    expect(readyFacts(i).map((f) => text(f))).toEqual(["priority: high", "unblocked by #2, gizmo#3", "M1, due 2026-12-09"]);
    expect(dueOf(issue(1, { milestone: { title: "M2", dueOn: null } }))).toBe("M2");
  });

  it("gives offered issues their card, then free slots, then waits", () => {
    const queue = [issue(1), issue(2), issue(3), issue(4)];
    const offer = card({ id: "c9", flow: { repo: "acme/widgets", number: 3, label: "widgets#3", url: "", title: "", priority: null } as never });
    const slots = readySlots(queue, 2, [offer]);
    expect(slots.map((s) => s.text)).toEqual(["Slot free", "Waits for slot", "Offered free slot (c9)", "Waits for slot"]);
    expect(readyWhy(4, slots)).toBe("4 · 1 offered, 2 wait for slot");
    expect(readyWhy(0, [])).toBe("");
    expect(readySlots([issue(1)], Number.NaN, [])[0]!.wait).toBe(true);
  });

  it("names free flow slots and the launch mode", () => {
    expect(slotsLine(flowView({ free: 1, maxTickets: 2, launch: null }))).toBe("1 of 2 flow slots free · launch: ask");
    expect(slotsLine(flowView({ free: 0, maxTickets: 1, launch: "auto" }))).toBe("0 of 1 flow slot free (1 active) · launch: auto");
    expect(slotsHeldBy(flowView({ free: 1, maxTickets: 2, active: 1 }))).toBeNull();
  });

  it("says the flow cap, not the global caps, holds the queue", () => {
    const v = flowView({ free: 0, maxTickets: 8, maxTicketsTotal: 16, active: 12 });
    expect(slotsHeldBy(v)).toBe("flow");
    expect(slotsLine(v)).toBe("0 of 8 flow slots free (12 active) · launch: ask");
    expect(slotsTitle(v)).toBe(
      "Flow slots: the flow queue runs at most 8 tickets at once (flow.maxTickets). The telemetry bar counts the global caps, maxActiveWork and maxTicketsTotal, across every ticket. " +
        "The flow limit is full: 12 flow tickets count against it, so the queue launches nothing until fewer than 8 do, whatever room the global caps have. A paused ticket does not count.",
    );
  });

  it("says when the global caps hold the flow below its own limit", () => {
    const v = flowView({ free: 2, maxTickets: 8, active: 3 });
    expect(slotsHeldBy(v)).toBe("global");
    expect(slotsLine(v)).toBe("2 of 8 flow slots free (global cap) · launch: ask");
    expect(slotsTitle(v)).toMatch(/The flow limit leaves 5 free, but the global caps have room for only 2 more\.$/);
    expect(slotsTitle(flowView({ free: 5, maxTickets: 8, active: 3 }))).not.toMatch(/flow limit (is full|leaves)/);
  });

  it("explains every kind of blocker", () => {
    expect(blockerSegs(blocked(1))).toBeNull();
    expect(text(blockerSegs(blocked(1, { external: true })))).toBe("blocked: external");
    expect(text(blockerSegs(blocked(1, { blockers: [ref(2)], moreBlockers: true })))).toBe("blocked by #2, and more");
    expect(text(blockerSegs(blocked(1, { moreBlockers: true })))).toBe("blocked by more than GitHub lists");
    expect(text(blockerSegs(blocked(1, { blockedLabel: true })))).toBe("labelled blocked (no blocker linked)");
    const stacked = blocked(1, {
      blockers: [ref(2), ref(5)],
      prStack: [{ ...ref(2), branch: "feat/b", baseBranch: "feat/a", pr: 11, basePr: 10, part: "2/3" }],
      fileConflicts: [{ ...ref(6), files: ["a.rs", "b.rs", "c.rs", "d.rs"] }],
      unresolved: ["acme/x#1"],
    });
    expect(text(blockerSegs(stacked))).toBe(
      "blocked by #5; stacked on #2 (feat/b (PR #11) on feat/a (PR #10) · part 2/3); file conflict with #6 (a.rs, b.rs, c.rs (+1 more)); unresolved: acme/x#1",
    );
  });

  it("describes stacked PRs and file conflicts", () => {
    expect(prStackDetail({ ...ref(1), baseBranch: "main", basePr: 3 })).toBe("branch main (PR #3)");
    expect(prStackDetail({ ...ref(1), branch: "feat/x" })).toBe("branch feat/x");
    expect(prStackDetail({ ...ref(1), pr: 4 })).toBe("PR #4");
    expect(prStackDetail({ ...ref(1), basePr: 4 })).toBe("stacked on PR #4");
    expect(fileConflictDetail([])).toBe("");
    expect(fileConflictDetail(["a", "b"], 3)).toBe("a, b");
  });

  it("marks blocked issues held by the top bottleneck", () => {
    const v = flowView({ topBottleneck: { issueId: "acme/widgets#2", initiativeId: "", directCount: 1, directIssues: [], transitiveCount: 1, transitiveIssues: [], crossScopeIssues: [] } });
    expect(hotBlocked(v, blocked(1, { blockers: [ref(2)] }))).toBe(true);
    expect(hotBlocked(v, blocked(1, { blockers: [ref(3)] }))).toBe(false);
  });

  it("counts ready issues from the graph, else the queue", () => {
    expect(readyCount(null)).toBe(0);
    expect(readyCount(flowView({ enabled: false, queue: [issue(1)] }))).toBe(0);
    expect(readyCount(flowView({ queue: [issue(1), issue(2)] }))).toBe(2);
    expect(readyCount(flowView({ graph: { nodes: [node(1, null, { ready: true }), node(2, null)], edges: [], warnings: [] } }))).toBe(1);
  });
});

describe("flow run helpers", () => {
  it("lists open runs first, then finished runs newest first", () => {
    expect(sortRuns([run("r1", "done"), run("r2", "active"), run("r3", "cancelled"), run("r4", "paused")]).map((r) => r.id)).toEqual(["r2", "r4", "r3", "r1"]);
  });

  it("names lanes and epics", () => {
    const v = flowView({ graph: { nodes: [node(7, null)], edges: [], warnings: [] } });
    expect(runName({ kind: "lane", lane: "b" }, v)).toBe("lane b");
    expect(runName({ kind: "epic", epic: "acme/widgets#7" }, v)).toBe("epic widgets#7");
    expect(runName({ kind: "epic", epic: "acme/widgets#8" }, v)).toBe("epic acme/widgets#8");
  });

  it("names a run by its full epic id only when another run shares its short name", () => {
    const v = flowView({ graph: { nodes: [node(7, null), { ...node(7, null), id: "beta/widgets#7", repo: "beta/widgets" }], edges: [], warnings: [] } });
    const runs = [run("a", "active", { target: { kind: "epic", epic: "acme/widgets#7" } }), run("b", "done", { target: { kind: "epic", epic: "beta/widgets#7" } }), run("c", "active")];
    expect([...runNames(runs, v)]).toEqual([
      ["a", "epic acme/widgets#7"],
      ["b", "epic beta/widgets#7"],
      ["c", "lane a"],
    ]);
    expect(runNames([runs[0]!, run("d", "done", { target: { kind: "epic", epic: "ACME/widgets#7" } })], v).get("a")).toBe("epic widgets#7");
  });

  it("names the next event a run waits for", () => {
    const m = (n: number, status: string, over: Record<string, unknown> = {}) => ({ ...ref(n), id: `acme/widgets#${n}`, title: "", status, why: "", ...over });
    const at = (members: ReturnType<typeof m>[], slots = 1, starts: ReturnType<typeof ref>[] = []) => runNext(run("r", "active", { slots, members }), "ask", starts);
    expect(runNext(run("r", "paused", { members: [m(1, "ready")] }), "ask", [])).toBe("Launches nothing until you resume it.");
    expect(at([m(1, "ready"), m(2, "ready"), m(3, "ready")], 2, [ref(3), ref(1)])).toBe("The next pick launches widgets#3 and widgets#1.");
    expect(at([m(1, "running"), m(2, "ready")])).toBe("A running ticket finishes, and a ready issue takes its slot.");
    expect(runNext(run("r", "active", { slots: 2, members: [m(1, "ready"), m(2, "ready")] }), "ask", [ref(1), ref(2)], true)).toBe("The next pick launches ready issues in queue order as room allows, and one that changes the same files as another launch may wait.");
    expect(runNext(run("r", "active", { slots: 1, members: [m(1, "ready")] }), "ask", [], true)).toBe("The next pick launches ready issues in queue order as room allows, and one that changes the same files as another launch may wait.");
    expect(runNext(run("r", "active", { slots: 1, members: [m(1, "running"), m(2, "ready")] }), "ask", [], true)).toBe("A running ticket finishes, and a ready issue takes its slot.");
    expect(at([m(2, "ready")], 2)).toBe("The ticket caps have room again, and a ready issue launches.");
    expect(runNext(run("r", "active", { members: [m(2, "ready")] }), "off", [ref(2)])).toBe("Launch is off, so nothing starts until it is turned back on.");
    expect(at([m(1, "running"), m(2, "running")], 3)).toBe("One of 2 running tickets finishes.");
    const held = (n: number) => runNext(run("r", "active", { slots: 3, progress: { total: n, running: 0, blocked: n, ready: 0, waiting: 0, skipped: 0, stalled: 0, done: 0 }, members: [m(1, "running"), m(2, "running")].slice(0, n) }), "ask", []);
    expect(held(1)).toBe("An answer in Needs you lets the ticket for widgets#1 carry on.");
    expect(held(2)).toBe("An answer in Needs you lets its tickets carry on.");
    expect(at([m(2, "waiting", { on: ["widgets#5", "Phase 9"] })])).toBe("widgets#2 can start once widgets#5 and Phase 9 no longer hold it.");
    expect(at([m(2, "waiting", { why: "Labelled blocked" })])).toBe("The hold on widgets#2 clears (Labelled blocked).");
    expect(at([m(2, "stalled"), m(3, "done")])).toBe("Nothing more starts until the stalled issues are launched again or closed.");
    expect(at([m(2, "skipped")])).toBe("Nothing more starts: 1 issue is left skipped.");
    expect(at([m(2, "done")])).toBe("Every issue is done. A later pick closes the run once nothing it tracks is still open.");
    expect(runNext(run("r", "active", { members: [m(2, "done")] }), "off", [])).toBe("Every issue is done. Launch is off, so the run stays open until it is turned back on.");
  });

  it("says what a cancel does to running tickets and labels", () => {
    const m = (n: number, status: string) => ({ ...ref(n), id: `acme/widgets#${n}`, title: "", status, why: "" });
    expect(cancelSays(run("r", "active", { members: [m(1, "running"), m(2, "running")] }))).toContain("2 running tickets carry on to the end, and cancelling leaves their issues as they are.");
    expect(cancelSays(run("r", "active", { members: [m(1, "waiting")] }))).toContain("No ticket of this run is running.");
  });

  it("lists the labels a cancelled run could not remove", () => {
    const members = [{ ...ref(2), id: "acme/widgets#2", title: "", status: "waiting", why: "" }];
    expect(runLeft(run("c", "cancelled", { members, held: ["ACME/widgets#2", "acme/widgets#9"] }))).toEqual(["widgets#2", "acme/widgets#9"]);
    expect(runLeft(run("a", "active", { members, held: ["acme/widgets#2"] }))).toEqual([]);
  });

  it("reads progress counts", () => {
    expect(runCounts({ total: 5, running: 1, blocked: 0, ready: 1, waiting: 2, skipped: 0, stalled: 0, done: 1 })).toBe("1 of 5 done · 1 running · 1 ready · 2 waiting");
    expect(runCounts({ total: 5, running: 1, blocked: 1, ready: 0, waiting: 1, skipped: 1, stalled: 0, done: 1 })).toBe("1 of 5 done · 1 running · 1 blocked · 0 ready · 1 waiting · 1 skipped");
    expect(runCounts({ total: 3, running: 0, blocked: 0, ready: 0, waiting: 1, skipped: 0, stalled: 1, done: 1 })).toBe("1 of 3 done · 0 running · 1 stalled · 0 ready · 1 waiting");
  });

  it("treats a refusal for a running ticket as settled", () => {
    expect(runStuck({ status: "error" })).toBe(true);
    expect(runStuck({ status: "refused", error: "no access" })).toBe(true);
    expect(runStuck({ status: "refused", error: "A ticket is running" })).toBe(false);
    expect(runStuck({ status: "removed" })).toBe(false);
  });
});

describe("DAG triage helpers", () => {
  it("reads a triage record and counts its changes", () => {
    expect(triageOf(null)).toBeNull();
    expect(triageOf({ status: "ready" })).toBeNull();
    const t = triageOf({
      id: "t3",
      status: "ready",
      changes: [
        { id: "c1", kind: "parent", issue: "acme/widgets#1", issueLabel: "widgets#1", target: "acme/widgets#2", reason: "same epic", status: "pending" },
        { id: "c2", kind: "priority", issue: "acme/widgets#3", value: "high", status: "applied", reason: "" },
        { id: "c3", kind: "track", issue: "acme/widgets#4", value: "ui", status: "alreadySet", reason: "" },
        { kind: "track" },
      ],
    })!;
    expect(t.changes.map((c) => c.id)).toEqual(["c1", "c2", "c3"]);
    expect([t.pending, t.applied]).toEqual([1, 2]);
    expect(triageTitle(t)).toBe("Triage DAG proposals (1 pending, 2 confirmed)");
    expect(triageTitle({ ...t, pending: 0, applied: 0 })).toBe("Triage DAG proposals");
    expect(triageOf({ id: "t4", status: "ready", counts: { pending: 4, applied: 0 }, changes: [] })!.pending).toBe(4);
  });

  it("reports how an apply went", () => {
    expect(applySaid({ ok: true, applied: 1, alreadySet: 0 })).toBe("Confirmed 1 triage change.");
    expect(applySaid({ ok: true, applied: 1, alreadySet: 2 })).toBe("Confirmed 3 triage changes.");
    expect(applySaid({ ok: false, failed: 2 })).toBe("Triage apply finished with 2 failed.");
  });
});
