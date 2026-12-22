import { describe, expect, it } from "vitest";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphNode } from "../api/generated/GraphNode";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { ctxOf } from "../inspector/model";
import { FlowIndex } from "../panes/needs";
import { dispatchOf } from "../panes/tickets";
import { boardState, flowView } from "../test/fixtures";
import { node, NOW, rollup, ticket } from "../test/tickets";
import { graphData } from "./model";
import { quietGroups, zoomBanner, zoomEdgeText, zoomModeOf, zoomModel, zoomOpen, zoomTarget, zoomTile, zoomTop, type ZoomModel } from "./zoom";

const id = (n: number) => `acme/widgets#${n}`;
const free = (n: number, init: string | null, over: Partial<GraphNode> = {}) => node(n, init, { ticket: null, ...over });

function nodes(): GraphNode[] {
  return [
    node(1, "run-a", { unlocks: [id(2), id(3)], parent: id(7) }),
    free(2, "run-a", { blockedBy: [id(1)], unlocks: [id(4)], parent: id(7) }),
    free(3, "run-b", { blockedBy: [id(1)] }),
    free(4, "run-a", { blockedBy: [id(2)] }),
    free(5, "run-b", { ready: true }),
    free(6, null),
    free(7, "run-a", { subIssues: [id(1), id(2)], title: "Epic seven" }),
  ];
}

function setup(over: Partial<FlowView> = {}, tree: JsonValue[] = [ticket(1, { status: "running" })]) {
  const view = flowView({
    initiatives: [rollup("run-a", { epicId: id(7) }), rollup("run-b", { epicId: null, health: { state: "idle", reason: "" } })],
    graph: { nodes: nodes(), edges: [], warnings: [] },
    topBottleneck: { issueId: id(1), initiativeId: "run-a", directCount: 2, directIssues: [], transitiveCount: 3, transitiveIssues: [], crossScopeIssues: [] },
    ...over,
  });
  const board = boardState({ flow: true, tree });
  const fx = new FlowIndex(view);
  const d = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: NOW });
  const c = ctxOf(board, fx, d, NOW);
  const m = zoomModel(graphData(view, d.tickets, false), c) as ZoomModel;
  return { c, m };
}

const group = (m: ZoomModel, g: string) => m.groups.find((x) => x.id === g)!;

describe("graph zoom model", () => {
  it("groups issues by initiative and records the edges that cross groups", () => {
    const { m } = setup();
    expect(m.groups.map((g) => [g.id, g.nodes.map((n) => n.number)])).toEqual([
      ["run-a", [1, 2, 4, 7]],
      ["run-b", [3, 5]],
      ["ad_hoc", [6]],
    ]);
    expect(group(m, "run-a").out).toEqual([{ from: id(1), to: id(3), fromG: "run-a", toG: "run-b" }]);
    expect(group(m, "run-b").in).toHaveLength(1);
    expect([m.nodes, m.open, m.active]).toEqual([7, 7, 1]);
  });

  it("lists a finished epic after live work and leaves its closed issues out of the node count", () => {
    const done = rollup("epic:done", { epicId: id(8), completed: true, health: { state: "done", reason: "All 2 done · no open ticket" }, progress: { ...rollup("x").progress, done: 2, total: 2, running: 0, ready: 0, graphReady: [], graphDone: [id(9), id(10)] } });
    const { m, c } = setup({
      initiatives: [rollup("run-a", { epicId: id(7) }), rollup("run-b", { epicId: null }), done],
      graph: {
        nodes: [...nodes(), free(8, "epic:done", { subIssues: [id(9), id(10)] }), free(9, "epic:done", { state: "closed" }), free(10, "epic:done", { state: "closed" })],
        edges: [],
        warnings: [],
      },
    });
    expect(m.groups.map((g) => g.id)).toEqual(["run-a", "run-b", "epic:done", "ad_hoc"]);
    expect([m.nodes, m.open]).toEqual([10, 8]);
    const t = zoomTile(m, group(m, "epic:done"), c);
    expect([t.word, t.count, t.why, t.note]).toEqual(["Completed", 3, "", "No open ticket"]);
  });

  it("has no model outside the flow graph or without initiatives", () => {
    const { c } = setup();
    expect(zoomModel({ mode: "tickets", nodes: [], edges: [], warnings: [], dismissed: [] }, c)).toBeNull();
    const none = setup({ initiatives: [] });
    expect(none.m).toBeNull();
  });

  it("picks grouped on its own only for a big graph, and follows the saved choice and an open group", () => {
    const { m } = setup();
    const s = { pref: "auto" as const, view: null, open: null, trace: null };
    expect(zoomModeOf(m, s)).toBe("all");
    expect(zoomModeOf({ ...m, open: 21 }, s)).toBe("grouped");
    expect(zoomModeOf(m, { ...s, pref: "grouped" })).toBe("grouped");
    expect(zoomModeOf(m, { ...s, pref: "grouped", view: "all" })).toBe("all");
    expect(zoomModeOf(m, { ...s, open: "run-b" })).toBe("expanded");
    expect(zoomModeOf(m, { ...s, open: "gone" })).toBe("all");
    expect(zoomModeOf(null, { ...s, pref: "grouped" })).toBe("all");
  });

  it("names the critical holding edge and the group it crosses into", () => {
    const { m, c } = setup();
    const top = zoomTop(m, c);
    expect(top?.id).toBe(id(1));
    expect(zoomBanner(m, top, c)?.text).toBe(
      "widgets#1 (Initiative run-a) blocks 2 direct (widgets#2, widgets#3) and 1 transitive (+widgets#4, 3 total), crossing into Initiative run-b via widgets#3.",
    );
    expect(zoomTarget(m, "grouped", null, top)?.id).toBe("run-a");
    expect(zoomTarget(m, "expanded", "run-b", top)?.id).toBe("run-b");
  });

  it("describes the edges a group holds and waits on", () => {
    const { m, c } = setup();
    expect(zoomEdgeText(m, group(m, "run-a"), c)).toEqual(["→ Holds 1 cross-group edge to Initiative run-b (widgets#1 → widgets#3)"]);
    expect(zoomEdgeText(m, group(m, "run-b"), c)).toEqual(["← Waiting on Initiative run-a (widgets#1 blocks widgets#3)"]);
  });

  it("summarizes a live group and a group known only from the flow", () => {
    const { m, c } = setup();
    const a = zoomTile(m, group(m, "run-a"), c);
    expect(a.name).toBe("Initiative run-a");
    expect(a.count).toBe(4);
    expect(a.tone).toBe("a-blk");
    expect(a.note).toBe("→ Holds 1 cross-group edge to Initiative run-b (widgets#1 → widgets#3)");
    const b = zoomTile(m, group(m, "run-b"), c);
    expect([b.word, b.why, b.facts[0], b.tone]).toEqual(["Ready", "2 ready · not running", "2/5 done", "a-in"]);
    expect(b.facts).toEqual(["2/5 done", "0 slots", "1 run", "2 wait"]);
    expect(zoomTile(m, group(m, "ad_hoc"), c).name).toBe("Standalone");
  });

  it("lays an expanded group out around its critical path", () => {
    const { m, c } = setup();
    const o = zoomOpen(m, group(m, "run-a"), zoomTop(m, c), null, c);
    expect(o.head).toBe("Initiative run-a expanded (run-a · epic widgets#7 · 4 issues)");
    expect(o.note).toBe("Critical path: widgets#1 holds 2 direct + 1 transitive (3 total, incl. widgets#3 in another group)");
    expect(o.cols.map(([h, l]) => [h, l.map((n) => n.label)])).toEqual([
      ["Root & epic watcher", ["widgets#7"]],
      ["Top bottleneck", ["widgets#1"]],
      ["Direct unlocks (2)", ["widgets#2", "widgets#3"]],
      ["Transitive (+1)", ["widgets#4"]],
      ["Off the critical path (0)", []],
    ]);
    const all = o.cols.flatMap(([, l]) => l);
    const at = (n: number) => all.find((x) => x.id === id(n))!;
    expect(at(1)).toMatchObject({ hot: true, tag: "Top bottleneck" });
    expect(at(1).meta).toMatch(/ · Holds 2 direct \/ 3 total$/);
    expect(at(3)).toMatchObject({ down: true, cross: true, tag: "Cross-group (Initiative run-b)", meta: "Blocked by widgets#1" });
    expect(at(4)).toMatchObject({ tag: "Transitive", meta: "Blocked by widgets#2 (via #1)" });
    expect(at(7)).toMatchObject({ dim: true, meta: "Epic · Open" });
  });

  it("lays a group without a critical path out by state", () => {
    const { m, c } = setup();
    const o = zoomOpen(m, group(m, "run-b"), null, null, c);
    expect(o.cols.map(([h, l]) => [h, l.map((n) => n.label)])).toEqual([
      ["Root & epic watcher", []],
      ["Active", []],
      ["Waiting on dependencies", ["widgets#3"]],
      ["Ready", ["widgets#5"]],
      ["Not started", []],
    ]);
  });
});

describe("quiet groups", () => {
  const idle = (n: number, over = {}) => rollup(`idle-${n}`, { epicId: null, progress: { ...rollup("x").progress, running: 0, ready: 0, waiting: 0, graphReady: [], graphWaiting: [] }, health: { state: "idle", reason: "" }, ...over });
  const model = (count: number) =>
    setup({
      initiatives: [rollup("run-a", { epicId: id(7) }), ...Array.from({ length: count }, (_, i) => idle(i))],
      graph: { nodes: [...nodes(), ...Array.from({ length: count }, (_, i) => free(50 + i, `idle-${i}`))], edges: [], warnings: [] },
    }).m;

  it("folds idle groups once there are enough of them to crowd out live work", () => {
    expect(quietGroups(model(5)).map((g) => g.id)).toEqual(["idle-0", "idle-1", "idle-2", "idle-3", "idle-4"]);
    expect(quietGroups(model(4))).toEqual([]);
  });

  it("never folds a group with a ticket, ready work or work it holds up", () => {
    const ids = quietGroups(model(6)).map((g) => g.id);
    expect(ids).not.toContain("run-a");
    expect(ids).not.toContain("run-b");
  });
});
