import { describe, expect, it } from "vitest";
import type { GraphNode } from "../api/generated/GraphNode";
import { node } from "../test/tickets";
import { graphLayout } from "./layout";
import type { GNode } from "./model";
import { addSel, bulkArgs, bulkPending, bulkSummary, laneIds, launchable, liveSel, rangeSel, selectable, toggleSel } from "./select";

const id = (n: number) => `acme/widgets#${n}`;
const free = (n: number, over: Partial<GraphNode> = {}) => node(n, null, { ticket: null, ...over }) as GNode;

function graph() {
  const ns = [
    free(1, { track: "core", trackBy: "label" }),
    free(2, { track: "core", trackBy: "label" }),
    free(3, { track: "core", trackBy: "label" }),
    free(4, { track: "core", trackBy: "label" }),
    free(5, { track: "epic-a", trackBy: "epic" }),
    free(6, { track: "epic-a", trackBy: "epic" }),
  ];
  const nodes = new Map(ns.map((n) => [n.id, n]));
  return { nodes, lay: graphLayout(ns, []) };
}

describe("graph selection", () => {
  it("toggles an issue in and out of the selection", () => {
    expect(toggleSel([], id(1))).toEqual([id(1)]);
    expect(toggleSel([id(1), id(2)], id(1))).toEqual([id(2)]);
  });

  it("adds without duplicates and keeps the order", () => {
    expect(addSel([id(2)], [id(1), id(2), id(3), id(1)])).toEqual([id(2), id(1), id(3)]);
  });

  it("adds a range within the anchor's lane", () => {
    const { nodes, lay } = graph();
    const core = laneIds(lay, lay.pos.get(id(1))!.lane, nodes);
    expect(core).toHaveLength(4);
    const a = core[0]!;
    const b = core[2]!;
    expect(rangeSel([], lay, nodes, a, b)).toEqual(core.slice(0, 3));
    expect(rangeSel([], lay, nodes, b, a)).toEqual(core.slice(0, 3));
  });

  it("adds only the clicked issue when the anchor is in another lane", () => {
    const { nodes, lay } = graph();
    expect(rangeSel([id(5)], lay, nodes, id(5), id(3))).toEqual([id(5), id(3)]);
    expect(rangeSel([], lay, nodes, null, id(3))).toEqual([id(3)]);
  });

  it("keeps the selected issues still drawn and drops those that left", () => {
    const { nodes } = graph();
    expect(liveSel([{ id: id(9) }, { id: id(2) }, { id: id(1) }], nodes)).toEqual([{ id: id(2) }, { id: id(1) }]);
  });

  it("selects only GitHub issues and launches only open issues with no ticket", () => {
    expect(selectable(free(1))).toBe(true);
    expect(selectable({ ...free(2), repo: null, number: null } as unknown as GNode)).toBe(false);
    expect(launchable(free(1))).toBe(true);
    expect(launchable(free(2, { state: "closed" }))).toBe(false);
  });

  it("builds the bulk request body", () => {
    expect(bulkArgs({ action: "setTrack", track: null }, [{ ref: id(1) }])).toEqual({ action: "setTrack", track: null, issues: [id(1)] });
    expect(bulkPending({ action: "addToFlow" }, 1)).toBe("Adding 1 issue to the flow...");
  });
});

describe("bulk summary", () => {
  const sent = new Map([1, 2, 3].map((n) => [id(n), { id: id(n), name: `widgets#${n}` }]));
  const ok = (n: number, status = "added") => ({ issue: id(n), ok: true, status, permission: false });

  it("says how many issues changed", () => {
    const s = bulkSummary({ action: "addToFlow" }, { ok: true, action: "addToFlow", results: [ok(1), ok(2), ok(3, "unchanged")], flow: null }, sent);
    expect(s).toEqual({ text: "Added 3 issues to the flow (1 already in it).", ok: true, failed: [], refreshError: null });
  });

  it("lists each failed issue by number and keeps the rest applied", () => {
    const s = bulkSummary(
      { action: "setPriority", priority: "high" },
      {
        ok: false,
        action: "setPriority",
        results: [ok(1, "updated"), { issue: id(2), ok: false, status: "error", error: "label write refused", permission: true }, ok(3, "updated")],
        flow: null,
      },
      sent,
    );
    expect(s).toEqual({
      text: "Set priority high on 2 of 3 issues; 1 failed: widgets#2.",
      ok: false,
      failed: [{ id: id(2), name: "widgets#2", error: "[permission] label write refused" }],
      refreshError: null,
    });
  });

  it("names a failure the board did not send and a failed refresh", () => {
    const s = bulkSummary(
      { action: "launch" },
      { ok: false, action: "launch", results: [ok(1, "launched"), { issue: "acme/other#4", ok: false, status: "invalid", permission: false }], flow: null, refreshError: "GitHub timed out" },
      sent,
    );
    expect("err" in s).toBe(false);
    if ("err" in s) return;
    expect(s.text).toBe("Launched 1 of 2 issues; 1 failed: acme/other#4. Refreshing the graph failed: GitHub timed out");
    expect(s.failed).toEqual([{ id: "acme/other#4", name: "acme/other#4", error: "invalid" }]);
  });

  it("words clearing a track", () => {
    const s = bulkSummary({ action: "setTrack", track: null }, { ok: true, action: "setTrack", results: [ok(1, "updated")], flow: null }, sent);
    expect("text" in s && s.text).toBe("Cleared the track on 1 issue.");
  });
});
