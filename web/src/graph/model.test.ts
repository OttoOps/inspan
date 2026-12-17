import { describe, expect, it } from "vitest";
import type { GraphEdge } from "../api/generated/GraphEdge";
import type { Ticket } from "../panes/tickets";
import { flowView } from "../test/fixtures";
import { node } from "../test/tickets";
import { GEO, graphLayout } from "./layout";
import { edgeActs, edgeTuple, epicRef, graphData, markGraph, type GNode } from "./model";

const n = (k: number, over: Partial<GNode> = {}): GNode => ({ ...node(k, null, { ticket: null }), ...over });
const blocks = (from: number, to: number): GraphEdge => ({ from: `acme/widgets#${from}`, to: `acme/widgets#${to}`, kind: "blockedBy", source: "github" });

describe("graph layout", () => {
  it("puts each issue one column right of its blockers and lanes linked tracks first", () => {
    const nodes = [n(1, { track: "core", trackBy: "label" }), n(2, { track: "core", trackBy: "label" }), n(3, { track: "core", trackBy: "label" }), n(9, { track: "acme/widgets", trackBy: "independent" })];
    const lay = graphLayout(nodes, [blocks(2, 1), blocks(3, 2)]);
    expect(lay.lanes.map((l) => [l.name, l.count])).toEqual([
      ["core", 3],
      ["acme/widgets", 1],
    ]);
    expect([1, 2, 3].map((k) => lay.pos.get(`acme/widgets#${k}`)?.col)).toEqual([0, 1, 2]);
    expect(lay.pos.get("acme/widgets#2")!.x - lay.pos.get("acme/widgets#1")!.x).toBe(GEO.W + GEO.GAP);
    expect(lay.routes.every((r) => typeof r === "string" && r.startsWith("M"))).toBe(true);
    expect(lay.seq[0]).toBe("acme/widgets#1");
  });

  it("routes an edge that skips columns through the gutters", () => {
    const nodes = [n(1), n(2), n(3), n(4)];
    const lay = graphLayout(nodes, [blocks(2, 1), blocks(3, 2), blocks(3, 1), blocks(4, 3)]);
    expect(lay.routes[2]).toMatch(/C/);
    expect(lay.height).toBeGreaterThan(GEO.H);
  });

  it("ignores advisory edges when placing columns", () => {
    const lay = graphLayout([n(1), n(2)], [{ from: "acme/widgets#2", to: "acme/widgets#1", kind: "fileConflict" }]);
    expect(lay.pos.get("acme/widgets#2")?.col).not.toBe(1);
  });
});

describe("graph model", () => {
  it("adds open tickets with no issue node and marks running nodes", () => {
    const tickets: Ticket[] = [
      { label: "widgets#1", thread: "th-1", status: "running", repo: "acme/widgets" },
      { label: "loose task", thread: "th-9", status: "running", repo: "acme/widgets" },
      { label: "pending one", status: "launching" },
    ];
    const v = flowView({ graph: { nodes: [node(1, null, { ticket: null, ready: true, flowList: "queue" })], edges: [], warnings: [] } });
    const d = graphData(v, tickets, false);
    expect(d.mode).toBe("flow");
    expect(d.nodes.map((x) => x.id)).toEqual(["acme/widgets#1", "t:th-9", "pending:pending one"]);
    expect(d.nodes[0]).toMatchObject({ ready: false, flowList: null, ticket: { thread: "th-1", status: "running" } });
    expect(graphData(flowView({ graph: null }), tickets, true).mode).toBe("tickets");
  });

  it("draws no ticket map in place of a graph it has not read", () => {
    const tickets: Ticket[] = [{ label: "widgets#1", thread: "th-1", status: "running", repo: "acme/widgets" }];
    expect(graphData(null, tickets, false)).toMatchObject({ mode: "loading", nodes: [] });
    expect(graphData(null, tickets, true)).toMatchObject({ mode: "error", nodes: [] });
    expect(graphData(flowView({ graph: null }), tickets, true)).toMatchObject({ mode: "tickets", nodes: [{ id: "t:th-1" }] });
    expect(graphData(flowView({ graph: { nodes: [], edges: [], warnings: [] } }), tickets, false)).toMatchObject({ mode: "tickets", nodes: [{ id: "t:th-1" }] });
  });

  it("traces upstream and downstream from the hot issue", () => {
    const nodes = new Map<string, GNode>([
      ["a#1", n(1, { id: "a#1", unlocks: ["a#2"] })],
      ["a#2", n(2, { id: "a#2", blockedBy: ["a#1"], unlocks: ["a#3"] })],
      ["a#3", n(3, { id: "a#3", blockedBy: ["a#2"] })],
      ["a#4", n(4, { id: "a#4" })],
    ]);
    const edges: GraphEdge[] = [
      { from: "a#2", to: "a#1", kind: "blockedBy", source: "github" },
      { from: "a#3", to: "a#2", kind: "blockedBy", source: "github" },
      { from: "a#4", to: "a#2", kind: "codeDep", source: "code" },
    ];
    const m = markGraph("a#2", nodes, edges, { fileConflict: false, codeDep: false });
    expect([...m.node.entries()]).toEqual([
      ["a#1", "up"],
      ["a#2", "hot"],
      ["a#3", "down"],
      ["a#4", null],
    ]);
    expect(m.edge).toEqual(["ge up", "ge down", "ge codedep src-code hot"]);
    expect(markGraph(null, nodes, edges, { fileConflict: false, codeDep: false }).edge[2]).toBe("ge codedep src-code off");
  });

  it("offers the edits each edge source allows", () => {
    const name = (id: string) => id.replace("acme/", "");
    expect(edgeActs(edgeTuple("acme/widgets#2", "blockedBy", "acme/widgets#1", () => false), "github", "widgets#1", name).map((a) => a.act)).toEqual(["remove"]);
    expect(edgeActs(edgeTuple("acme/widgets#2", "parent", "acme/widgets#1", () => false), "body", "widgets#1", name).map((a) => a.aria)).toEqual([
      "Confirm inferred parent link: set widgets#1 as parent of widgets#2",
      "Dismiss inferred parent link with widgets#1",
    ]);
    const fc = edgeActs(edgeTuple("acme/widgets#2", "fileConflict", "acme/widgets#1", (id) => id.endsWith("#1")), "code", "widgets#1", name);
    expect(fc[0]).toMatchObject({ act: "confirm", review: true, tup: { from: "acme/widgets#2", to: "acme/widgets#1" } });
    expect(fc.map((a) => [a.text, a.name, a.github])).toEqual([
      ["Review blocker for GitHub", "Review blocker for GitHub: mark widgets#2 blocked by widgets#1", true],
      ["Ignore (board only)", "Ignore (board only): file overlap with widgets#1", false],
    ]);
    expect(fc[1]?.hint).toBe("Board only: GitHub is not changed. Launch readiness skips an ignored link.");
    expect(fc.map((a) => a.title)).toEqual(["Review and confirm: mark acme/widgets#2 blocked by acme/widgets#1 on GitHub", "Dismiss advisory edge"]);
    const code = edgeActs(edgeTuple("acme/widgets#2", "codeDepBy", "acme/widgets#1", () => false), "code", "widgets#1", name);
    expect(code.map((a) => [a.name, a.aria, a.title])).toEqual([
      ["Make blocker on GitHub: mark widgets#1 blocked by widgets#2", "Confirm codeDep: mark widgets#1 blocked by widgets#2", "Confirm: mark widgets#1 blocked by widgets#2 on GitHub"],
      ["Ignore (board only): code dependency with widgets#1", "Dismiss advisory codeDep with widgets#1", "Dismiss advisory edge"],
    ]);
    expect(code[1]?.hint).toBe("Board only: GitHub is not changed.");
    expect(edgeActs(edgeTuple("acme/widgets#2", "parent", "acme/widgets#1", () => false), "body", "widgets#1", name).map((a) => a.text)).toEqual(["Set parent on GitHub", "Ignore (board only)"]);
    expect(edgeActs(edgeTuple("acme/widgets#2", "subIssues", "acme/widgets#1", () => false), "github", "widgets#1", name).map((a) => [a.name, a.github])).toEqual([["Remove GitHub link: parent link with widgets#1", true]]);
    expect(edgeActs(edgeTuple("acme/widgets#2", "prStack", "acme/widgets#1", () => false), "git", "widgets#1", name)).toEqual([]);
  });

  it("runs an epic only while it has an open sub-issue and the flow is on", () => {
    const nodes = new Map<string, GNode>([
      ["acme/widgets#4", n(4, { state: "open" })],
      ["acme/widgets#5", n(5, { state: "closed" })],
    ]);
    expect(epicRef(n(3, { subIssues: ["acme/widgets#4"] }), nodes, true)).toBe("acme/widgets#3");
    expect(epicRef(n(3, { subIssues: ["acme/widgets#5"] }), nodes, true)).toBeNull();
    expect(epicRef(n(3, { subIssues: ["acme/widgets#4"] }), nodes, false)).toBeNull();
  });
});
