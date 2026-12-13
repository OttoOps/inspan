import { describe, expect, it } from "vitest";
import { card, flowView } from "../test/fixtures";
import { blocked, issue, ref, run } from "../test/flow";
import { node } from "../test/tickets";
import {
  applySaid,
  blockerSegs,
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
  runName,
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
