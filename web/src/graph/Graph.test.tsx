import { act, fireEvent, screen, within } from "@testing-library/react";
import { useState, type ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BulkFlowArgs } from "../api/generated/BulkFlowArgs";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphEdge } from "../api/generated/GraphEdge";
import type { GraphNode } from "../api/generated/GraphNode";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { ApiError } from "../api/errors";
import { InspectorDrawer } from "../inspector/InspectorDrawer";
import { boardState, flowView } from "../test/fixtures";
import { mountPane, node, NOW, rollup, ticket } from "../test/tickets";
import { PRESS_MS } from "../shell/RowMenu";
import { stamp } from "../shell/time";
import { GraphPane } from "./Graph";
import { useGraphSummary } from "./summary";
import { ADVISORY_KEY } from "./model";
import { ZOOM_KEY } from "./zoom";
import { RunProvider } from "./RunDialog";
import { useTraceOnGraph } from "./trace";

const settle = () => act(() => vi.advanceTimersByTimeAsync(20));
const flowState = (over: Parameters<typeof boardState>[0] = {}) => boardState({ flow: true, ...over });
const free = (n: number, over: Partial<GraphNode> = {}) => node(n, null, { ticket: null, ...over });
const btn = (id: number) => document.querySelector<HTMLElement>(`.gnode[data-id="acme/widgets#${id}"]`)!;
const edge = (kind: string, from: number, to: number) => document.querySelector<SVGPathElement>(`path.ge[data-kind="${kind}"][data-from="acme/widgets#${from}"][data-to="acme/widgets#${to}"]`);

const EDGES: GraphEdge[] = [
  { from: "acme/widgets#2", to: "acme/widgets#1", kind: "blockedBy", source: "github" },
  { from: "acme/widgets#4", to: "acme/widgets#3", kind: "parent", source: "github" },
  { from: "acme/widgets#4", to: "acme/widgets#1", kind: "fileConflict", source: "code", files: ["src/a.rs"] },
  { from: "acme/widgets#5", to: "acme/widgets#1", kind: "blockedBy", source: "body" },
];

function nodes(): GraphNode[] {
  return [
    free(1, { track: "core", trackBy: "label", unlocks: ["acme/widgets#2", "acme/widgets#5"], ready: true, flowList: "queue" }),
    free(2, { track: "core", trackBy: "label", blockedBy: ["acme/widgets#1"], flowList: "blocked", optIn: { on: true, inFlow: true } }),
    free(3, { track: "epic-a", trackBy: "epic", subIssues: ["acme/widgets#4"] }),
    free(4, { track: "epic-a", trackBy: "epic", parent: "acme/widgets#3" }),
    free(5, { track: "core", trackBy: "label", blockedBy: ["acme/widgets#1"] }),
  ];
}

function graphView(over: Partial<FlowView> = {}): FlowView {
  return flowView({ maxTickets: 2, graph: { nodes: nodes(), edges: EDGES, warnings: [] }, ...over });
}

function Tracer({ id }: { id: string }) {
  const trace = useTraceOnGraph();
  return (
    <button type="button" onClick={() => trace(id)}>
      trace
    </button>
  );
}

function Summary() {
  const s = useGraphSummary();
  return <p data-testid="summary" title={s.title}>{s.text}</p>;
}

describe("Dependency graph pane", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
    localStorage.removeItem(ADVISORY_KEY);
    localStorage.removeItem(ZOOM_KEY);
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  describe("grouped zoom", () => {
    const zid = (n: number) => `acme/widgets#${n}`;
    const zoomView = () =>
      flowView({
        maxTickets: 2,
        initiatives: [rollup("run-a", { epicId: zid(7) }), rollup("run-b", { epicId: null, health: { state: "idle", reason: "" } })],
        topBottleneck: { issueId: zid(1), initiativeId: "run-a", directCount: 2, directIssues: [], transitiveCount: 3, transitiveIssues: [], crossScopeIssues: [] },
        graph: {
          nodes: [
            free(1, { initiativeId: "run-a", unlocks: [zid(2), zid(3)], parent: zid(7) }),
            free(2, { initiativeId: "run-a", blockedBy: [zid(1)], unlocks: [zid(4)], parent: zid(7) }),
            free(3, { initiativeId: "run-b", blockedBy: [zid(1)] }),
            free(4, { initiativeId: "run-a", blockedBy: [zid(2)] }),
            free(5, { initiativeId: "run-b", ready: true }),
            free(6),
            free(7, { initiativeId: "run-a", subIssues: [zid(1), zid(2)] }),
          ],
          edges: [],
          warnings: [],
        },
      });
    const xnode = (n: number) => document.querySelector<HTMLElement>(`.xnode[data-id="${zid(n)}"]`);
    const tile = (g: string) => document.querySelector<HTMLElement>(`.gzn[data-group="${g}"]`)!;

    it("shows a triage failure while grouped", async () => {
      const startTriage = vi.fn(async () => {
        throw new Error("a triage is already running");
      });
      const { user } = await mountPane(<GraphPane />, flowState(), { flow: zoomView(), api: { startTriage } });
      await settle();
      await user.click(within(screen.getByRole("group", { name: "Graph zoom level" })).getByRole("button", { name: "Grouped3" }));
      await user.click(screen.getByRole("button", { name: "Triage DAG" }));
      await settle();
      expect(screen.getByRole("region", { name: "DAG triage proposals" })).toHaveTextContent("Could not start DAG triage: a triage is already running");
    });

    it("puts focus on the zoom level after a grouped sync takes its button away", async () => {
      const v = zoomView();
      const withBody = { ...v, graph: { nodes: v.graph?.nodes ?? [], edges: [{ from: zid(4), to: zid(2), kind: "blockedBy" as const, source: "body" }], warnings: [] } };
      const syncLinks = vi.fn(async () => ({ ok: true, total: 1, synced: 1, alreadyLinked: 0, failed: 0, errors: [], flow: zoomView() }));
      const { user } = await mountPane(<GraphPane />, flowState(), { flow: withBody, api: { syncLinks } });
      await settle();
      const grouped = within(screen.getByRole("group", { name: "Graph zoom level" })).getByRole("button", { name: "Grouped3" });
      await user.click(grouped);
      await user.click(screen.getByRole("button", { name: "Sync 1 parsed link to GitHub" }));
      await settle();
      expect(screen.queryByRole("button", { name: /^Sync / })).toBeNull();
      await user.click(within(document.querySelector<HTMLElement>(".gsync-res")!).getByRole("button", { name: "Close" }));
      expect(document.activeElement).toBe(within(screen.getByRole("group", { name: "Graph zoom level" })).getByRole("button", { name: "Grouped3" }));
    });

    it("keeps an expanded issue under keyboard focus until focus moves on", async () => {
      const v = zoomView();
      const without = { ...v, graph: { ...v.graph!, nodes: v.graph!.nodes.filter((n) => n.number !== 5) } };
      let read = v;
      const flow = vi.fn(async () => read);
      const { user, store } = await mountPane(<GraphPane />, flowState(), { flow: v, api: { flow } });
      await settle();
      await user.click(within(screen.getByRole("group", { name: "Graph zoom level" })).getByRole("button", { name: "Grouped3" }));
      await user.click(tile("run-b"));
      act(() => xnode(5)!.focus());
      read = without;
      await act(() => store.refreshFlow({ force: true }));
      await settle();
      expect(xnode(5)).not.toBeNull();
      expect(document.activeElement).toBe(xnode(5));
      act(() => screen.getByRole("button", { name: "Collapse group" }).focus());
      await settle();
      expect(xnode(5)).toBeNull();
    });

    it("switches between grouped, an expanded initiative and every issue", async () => {
      const { user, inspected } = await mountPane(<GraphPane />, flowState(), { flow: zoomView() });
      await settle();
      const seg = screen.getByRole("group", { name: "Graph zoom level" });
      expect(within(seg).getByRole("button", { name: "All issues7" })).toHaveAttribute("aria-pressed", "true");
      expect(btn(1)).not.toBeNull();

      await user.click(within(seg).getByRole("button", { name: "Grouped3" }));
      expect(localStorage.getItem(ZOOM_KEY)).toBe("grouped");
      expect(btn(1)).toBeNull();
      const tiles = screen.getByRole("group", { name: "Initiatives in the graph" });
      expect(within(tiles).getAllByRole("button").map((b) => b.dataset.group)).toEqual(["run-a", "run-b", "ad_hoc"]);
      expect(document.querySelector(".gzbn")).toHaveTextContent("Critical holding edge: widgets#1 (Initiative run-a) blocks 2 direct");
      expect(tile("run-a")).toHaveTextContent("→ Holds 1 cross-group edge to Initiative run-b");
      expect(document.querySelector('p.sr[role="status"]')).toHaveTextContent("Grouped by initiative.");

      await user.click(tile("run-b"));
      expect(tile("run-b")).toHaveAttribute("aria-expanded", "true");
      expect(screen.getByRole("heading", { name: /^Initiative run-b expanded/ })).toBeInTheDocument();
      expect(within(seg).getByRole("button", { name: "Expanded: Initiative run-b" })).toHaveAttribute("aria-pressed", "true");
      await user.click(xnode(5)!);
      expect(inspected).toEqual([{ kind: "issue", key: zid(5) }]);

      await user.click(screen.getByRole("button", { name: "Collapse group" }));
      expect(document.activeElement).toBe(tile("run-b"));
      expect(tile("run-b")).toHaveAttribute("aria-expanded", "false");

      await user.click(within(seg).getByRole("button", { name: "All issues7" }));
      expect(btn(1)).not.toBeNull();
      expect(localStorage.getItem(ZOOM_KEY)).toBe("all");
    });

    it("jumps to the critical path and moves between issues and initiatives with the keys", async () => {
      localStorage.setItem(ZOOM_KEY, "grouped");
      const { user } = await mountPane(<GraphPane />, flowState(), { flow: zoomView() });
      await settle();
      tile("run-a").focus();
      await user.keyboard("{ArrowRight}");
      expect(document.activeElement).toBe(tile("run-b"));
      await user.keyboard("{End}");
      expect(document.activeElement).toBe(tile("ad_hoc"));

      const cp = screen.getByRole("button", { name: "Critical path: widgets#1 (3 held)" });
      await user.click(cp);
      expect(cp).toHaveAttribute("aria-pressed", "true");
      expect(document.activeElement).toBe(xnode(1));
      expect(xnode(1)).toHaveClass("hot");
      expect(xnode(3)).toHaveAccessibleName(/^widgets#3, Cross-group \(Initiative run-b\)/);
      await user.keyboard("{ArrowDown}");
      expect(document.activeElement).toBe(xnode(2));
      await user.keyboard("{ArrowUp}{ArrowUp}");
      expect(document.activeElement).toBe(xnode(7));
      await user.keyboard("{Shift>}{F10}{/Shift}");
      expect(screen.getByRole("menu", { name: "Actions for widgets#7" })).toBeInTheDocument();
    });

    it("expands an issue's group when another view asks to trace it", async () => {
      localStorage.setItem(ZOOM_KEY, "grouped");
      await mountPane(
        <>
          <Tracer id="acme/widgets#4" />
          <GraphPane />
        </>,
        flowState(),
        { flow: zoomView() },
      );
      await settle();
      await act(async () => screen.getByRole("button", { name: "trace" }).click());
      await settle();
      expect(tile("run-a")).toHaveAttribute("aria-expanded", "true");
      expect(document.activeElement).toBe(xnode(4));
    });
  });

  it("titles a stale GitHub sync with its time", async () => {
    const syncedAt = new Date(NOW - 18 * 60000).toISOString();
    await mountPane(
      <>
        <Summary />
        <GraphPane />
      </>,
      flowState(),
      { flow: graphView({ stale: true, syncedAt }) },
    );
    await settle();
    expect(screen.getByTestId("summary")).toHaveTextContent("GitHub sync 18m ago");
    expect(screen.getByTestId("summary")).toHaveAttribute("title", `Last GitHub sync ${stamp(syncedAt)}. Live ticket state is current.`);
  });

  it("draws a swimlane per track with its issues", async () => {
    await mountPane(<GraphPane />, flowState(), { flow: graphView() });
    await settle();
    const lanes = [...document.querySelectorAll(".glt")].map((t) => t.getAttribute("aria-label"));
    expect(lanes).toEqual(["Lane core, by track label, 3 issues", "Lane epic-a, by epic, 2 issues"]);
    expect([...document.querySelectorAll<HTMLElement>(".gnode")].map((b) => b.dataset.id)).toHaveLength(5);
    expect(btn(2)).toHaveAccessibleName(/widgets#2, Issue 2, blocked, lane core, blocked by 1/);
    expect(screen.getByText(/2 lanes by track, epic, milestone or links/)).toBeInTheDocument();
    expect(edge("blockedBy", 2, 1)).toHaveAttribute("marker-end");
  });

  it("traces an issue's blockers and unlocks on hover and pins the trace on click", async () => {
    const { user, inspected } = await mountPane(<GraphPane />, flowState(), { flow: graphView() });
    await settle();
    await user.hover(btn(2));
    expect(btn(2)).toHaveClass("hot");
    expect(btn(1)).toHaveClass("up");
    expect(btn(3)).toHaveClass("dim");
    expect(edge("blockedBy", 2, 1)).toHaveClass("up");
    await user.click(btn(2));
    expect(inspected).toEqual([{ kind: "issue", key: "acme/widgets#2" }]);
    await user.unhover(btn(2));
    fireEvent.blur(btn(2));
    await settle();
    expect(btn(2)).toHaveClass("hot");
    await user.click(screen.getByRole("button", { name: "Clear trace of widgets#2" }));
    expect(screen.queryByRole("button", { name: /Clear trace/ })).toBeNull();
    expect(document.activeElement).toHaveClass("gscroll");
    await settle();
    expect(btn(2)).not.toHaveClass("hot");
    expect(btn(3)).not.toHaveClass("dim");
  });

  it("releases the held layout when the focused issue leaves the graph", async () => {
    let next = false;
    const moved = () => graphView({ graph: { nodes: [...nodes().filter((n) => n.number !== 2), free(6, { track: "core", trackBy: "label" })], edges: EDGES.filter((e) => e.from !== "acme/widgets#2"), warnings: [] } });
    const { store } = await mountPane(<GraphPane />, flowState(), { flow: graphView(), api: { flow: async () => (next ? moved() : graphView()) } });
    await settle();
    act(() => btn(2).focus());
    next = true;
    await act(() => store.refreshFlow());
    await settle();
    expect(btn(2)).toBeNull();
    expect(btn(6)).not.toBeNull();
    expect(document.activeElement).toHaveClass("gscroll");
  });

  it("draws issues that return after the graph emptied under the pointer", async () => {
    let shown: "all" | "none" | "new" = "all";
    const graphs = { all: () => graphView(), none: () => graphView({ graph: { nodes: [], edges: [], warnings: [] } }), new: () => graphView({ graph: { nodes: [free(6, { track: "core", trackBy: "label" })], edges: [], warnings: [] } }) };
    const { store } = await mountPane(<GraphPane />, flowState(), { flow: graphView(), api: { flow: async () => graphs[shown]() } });
    await settle();
    fireEvent.pointerEnter(document.querySelector(".gscroll")!);
    shown = "none";
    await act(() => store.refreshFlow());
    await settle();
    expect(document.querySelector(".gscroll")).toBeNull();
    shown = "new";
    await act(() => store.refreshFlow());
    await settle();
    expect(btn(6)).not.toBeNull();
  });

  it("draws an edit's reply while an issue holds the layout", async () => {
    const linked = () => graphView({ graph: { nodes: nodes(), edges: [...EDGES, { from: "acme/widgets#2", to: "acme/widgets#3", kind: "blockedBy", source: "github" }], warnings: [] } });
    let saved = false;
    const editEdge = async () => {
      saved = true;
      return { ok: true, flow: linked() };
    };
    const { store } = await mountPane(<GraphPane />, flowState(), { flow: graphView(), api: { editEdge, flow: async () => (saved ? linked() : graphView()) } });
    await settle();
    expect(edge("blockedBy", 2, 3)).toBeNull();
    act(() => btn(2).focus());
    expect(btn(2)).toHaveClass("hot");
    await act(() => store.editEdge({ action: "add", from: "acme/widgets#2", to: "acme/widgets#3", kind: "blockedBy" }));
    expect(document.activeElement).toBe(btn(2));
    expect(edge("blockedBy", 2, 3)).not.toBeNull();
  });

  it("shows advisory edges only when their key is pressed", async () => {
    const { user } = await mountPane(<GraphPane />, flowState(), { flow: graphView() });
    await settle();
    expect(edge("fileConflict", 4, 1)).toHaveClass("off");
    const key = screen.getByRole("button", { name: "file conflict" });
    expect(key).toHaveAttribute("aria-pressed", "false");
    await user.click(key);
    expect(key).toHaveAttribute("aria-pressed", "true");
    expect(edge("fileConflict", 4, 1)).not.toHaveClass("off");
    expect(localStorage.getItem(ADVISORY_KEY)).toBe("fileConflict");
    await user.hover(btn(4));
    expect(edge("fileConflict", 4, 1)).toHaveClass("hot");
  });

  it("moves between issues with the arrow keys and opens a node's actions", async () => {
    const { user } = await mountPane(<GraphPane />, flowState(), { flow: graphView() });
    await settle();
    const first = document.querySelector<HTMLElement>('.gnode[tabindex="0"]')!;
    first.focus();
    await user.keyboard("{ArrowDown}");
    expect(document.activeElement).not.toBe(first);
    expect(document.activeElement).toHaveClass("gnode");
    btn(3).focus();
    await user.keyboard("{Shift>}{F10}{/Shift}");
    const menu = screen.getByRole("menu", { name: "Actions for widgets#3" });
    const items = within(menu).getAllByRole("menuitem").map((i) => i.textContent);
    expect(items).toEqual(expect.arrayContaining(["Inspect", "Open on GitHub", "Launch epic…", "Add blocker…", "Set parent…", "Set track…", "Set priority…", "Copy reference", "Sub-issue widgets#4…", "Lane epic-a…"]));
    await user.click(within(menu).getByRole("menuitem", { name: "Lane epic-a…" }));
    expect(screen.getByRole("menu", { name: "Lane epic-a" })).toBeInTheDocument();
  });

  it("opens a node's actions on a touch long press without inspecting it", async () => {
    const { inspected } = await mountPane(<GraphPane />, flowState(), { flow: graphView() });
    await settle();
    fireEvent.pointerDown(btn(3), { pointerType: "touch", clientX: 30, clientY: 30 });
    await act(() => vi.advanceTimersByTimeAsync(PRESS_MS + 10));
    expect(screen.getByRole("menu", { name: "Actions for widgets#3" })).toBeInTheDocument();
    fireEvent.pointerUp(btn(3), { pointerType: "touch" });
    fireEvent.click(btn(3), { detail: 1 });
    expect(inspected).toEqual([]);
  });

  it("confirms a parsed link from its edge menu", async () => {
    const editEdge = vi.fn(async () => ({ ok: true, action: "confirm", kind: "blockedBy", flow: graphView() }));
    const { user } = await mountPane(<GraphPane />, flowState(), { flow: graphView(), api: { editEdge } });
    await settle();
    const hit = document.querySelector<SVGPathElement>(`path.geh[data-ei="3"]`)!;
    fireEvent.contextMenu(hit);
    const menu = screen.getByRole("menu");
    await user.click(within(menu).getByRole("menuitem", { name: "Confirm inferred blockedBy link: mark widgets#5 blocked by widgets#1" }));
    await settle();
    expect(editEdge).toHaveBeenCalledWith({ action: "confirm", from: "acme/widgets#5", to: "acme/widgets#1", kind: "blockedBy" });
    expect(document.querySelector('p.sr[role="status"]')).toHaveTextContent("Confirmed blockedBy link.");
  });

  it("syncs parsed links to GitHub and reports the result", async () => {
    const syncLinks = vi.fn(async () => ({ ok: true, total: 1, synced: 1, alreadyLinked: 0, failed: 0, errors: [], flow: graphView() }));
    const { user } = await mountPane(<GraphPane />, flowState(), { flow: graphView(), api: { syncLinks } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Sync 1 parsed link to GitHub" }));
    await settle();
    expect(syncLinks).toHaveBeenCalledOnce();
    expect(document.querySelector(".gsync-res")).toHaveTextContent("Synced 1 parsed link to GitHub.");
    await user.click(within(document.querySelector<HTMLElement>(".gsync-res")!).getByRole("button", { name: "Close" }));
    expect(document.querySelector(".gsync-res")).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Sync 1 parsed link to GitHub" }));
  });

  it("lists graph diagnostics", async () => {
    await mountPane(<GraphPane />, flowState(), {
      flow: graphView({ graph: { nodes: nodes(), edges: EDGES, warnings: [{ kind: "cycle", message: "widgets#1 and widgets#2 block each other", nodes: [] }] } }),
    });
    await settle();
    expect(document.querySelector(".gwarn")).toHaveTextContent("Graph diagnostics: 1 cycle");
  });

  it("draws the open tickets when the graph has not loaded", async () => {
    await mountPane(<GraphPane />, flowState({ tree: [ticket(9, { status: "running", repo: "acme/widgets" }) as unknown as JsonValue] }), { flow: flowView({ graph: { nodes: [], edges: [], warnings: [] } }) });
    await settle();
    expect(screen.getByText(/No GitHub repositories found for the graph/)).toBeInTheDocument();
    expect(document.querySelectorAll(".gnode")).toHaveLength(1);
  });

  it("previews and starts a flow run over a lane, retrying a failed start", async () => {
    const runPreview = vi.fn(async () => ({
      slots: 2,
      free: 1,
      optIn: [],
      start: [{ id: "acme/widgets#1", repo: "acme/widgets", number: 1, label: "widgets#1", url: "https://github.com/acme/widgets/issues/1", title: "Issue 1", status: "start", why: "" }],
      wait: [{ id: "acme/widgets#2", repo: "acme/widgets", number: 2, label: "widgets#2", url: "https://github.com/acme/widgets/issues/2", title: "Issue 2", status: "waiting", why: "waits on widgets#1" }],
      skipped: [],
    }));
    let tries = 0;
    const runStart = vi.fn(async () => {
      if (!tries++) throw new Error("GitHub timed out");
      return { run: { id: "r9", members: [1, 2] }, optIn: [] };
    });
    const { user } = await mountPane(
      <RunProvider>
        <GraphPane />
      </RunProvider>,
      flowState(),
      { flow: graphView(), api: { runPreview, runStart } },
    );
    await settle();
    await user.click(screen.getByRole("button", { name: "Launch lane core as a flow run" }));
    await settle();
    expect(runPreview).toHaveBeenCalledWith({ lane: "core", slots: 2 });
    const dlg = screen.getByRole("dialog", { name: "Launch lane core" });
    expect(within(dlg).getByRole("status")).toHaveTextContent("Starts 1 now and 1 as it frees.");
    expect(dlg.querySelector('[data-part="wait"]')).toHaveTextContent("waits on widgets#1");
    await user.click(within(dlg).getByRole("button", { name: "Start run" }));
    await settle();
    expect(within(dlg).getByRole("status")).toHaveTextContent("Could not start the run");
    expect(dlg.querySelector('[data-part="wait"]')).toHaveTextContent("waits on widgets#1");
    await user.click(within(dlg).getByRole("button", { name: "Start run" }));
    await settle();
    expect(runStart).toHaveBeenCalledTimes(2);
    expect(runStart).toHaveBeenCalledWith({ lane: "core", slots: 2 });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.body).toHaveTextContent("Started flow run r9 for lane core with 2 issues.");
  });

  it("previews the run again when the slot cap changes while it is open", async () => {
    const runPreview = vi.fn(async () => ({ slots: 2, free: 1, optIn: [], start: [], wait: [], skipped: [] }));
    const { user, emit } = await mountPane(
      <RunProvider>
        <GraphPane />
      </RunProvider>,
      flowState(),
      { flow: graphView(), api: { runPreview } },
    );
    await settle();
    await user.click(screen.getByRole("button", { name: "Launch lane core as a flow run" }));
    await settle();
    const dlg = screen.getByRole("dialog", { name: "Launch lane core" });
    expect(runPreview).toHaveBeenCalledTimes(1);
    await emit(flowState({ maxTicketsTotal: 3, maxActiveWork: 3 }));
    await settle();
    expect(runPreview).toHaveBeenCalledTimes(2);
    await emit(flowState({ maxTicketsTotal: 3, maxActiveWork: 1 }));
    await settle();
    expect(runPreview).toHaveBeenCalledTimes(2);
    expect(within(dlg).getByRole("status")).toHaveTextContent("Enter a whole number of run slots, from 1 to 1, the board's execution slots.");
  });

  it("closes the run dialog when the board refuses the session", async () => {
    const runPreview = vi.fn(async () => {
      throw new ApiError("auth", "Pair this device again.", 401);
    });
    const { user } = await mountPane(
      <RunProvider>
        <GraphPane />
      </RunProvider>,
      flowState(),
      { flow: graphView(), api: { runPreview } },
    );
    await settle();
    await user.click(screen.getByRole("button", { name: "Launch lane core as a flow run" }));
    await settle();
    expect(runPreview).toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("disables the inspector's epic launch once the epic leaves the graph", async () => {
    let gone = false;
    const runPreview = vi.fn(async () => ({ slots: 1, free: 1, optIn: [], start: [], wait: [], skipped: [] }));
    const left = () => graphView({ graph: { nodes: nodes().filter((n) => n.number !== 3 && n.number !== 4), edges: EDGES.filter((e) => e.from !== "acme/widgets#4"), warnings: [] } });
    const { user, store } = await mountPane(
      <RunProvider>
        <GraphPane />
        <InspectorDrawer onGoToCard={() => {}} />
      </RunProvider>,
      flowState(),
      { flow: graphView(), api: { runPreview, flow: async () => (gone ? left() : graphView()) } },
    );
    await settle();
    await user.click(btn(3));
    await settle();
    const launch = within(screen.getByRole("dialog")).getByRole("button", { name: "Launch epic widgets#3 as a flow run" });
    gone = true;
    await act(() => store.refreshFlow());
    await settle();
    expect(launch).toHaveAttribute("aria-disabled", "true");
    await user.click(launch);
    await settle();
    expect(runPreview).not.toHaveBeenCalled();
  });

  it("starts a flow run over an epic from the node menu", async () => {
    const runPreview = vi.fn(async () => ({ slots: 2, free: 1, optIn: [], start: [], wait: [], skipped: [] }));
    const { user } = await mountPane(
      <RunProvider>
        <GraphPane />
      </RunProvider>,
      flowState(),
      { flow: graphView(), api: { runPreview } },
    );
    await settle();
    fireEvent.contextMenu(btn(3));
    await user.click(screen.getByRole("menuitem", { name: "Launch epic widgets#3 as a flow run" }));
    await settle();
    expect(runPreview).toHaveBeenCalledWith({ epic: "acme/widgets#3", slots: 2 });
    const dlg = screen.getByRole("dialog", { name: "Launch epic widgets#3" });
    expect(within(dlg).getByRole("button", { name: "Start run" })).toHaveAttribute("aria-disabled", "true");
    expect(within(dlg).getByRole("status")).toHaveTextContent("Nothing here can run: every issue is skipped.");
  });

  it("pins and focuses an issue another view asks to trace", async () => {
    const { user } = await mountPane(
      <>
        <Tracer id="acme/widgets#4" />
        <GraphPane />
      </>,
      flowState(),
      { flow: graphView() },
    );
    await settle();
    await user.click(screen.getByRole("button", { name: "trace" }));
    await settle();
    expect(screen.getByRole("button", { name: "Clear trace of widgets#4" })).toBeInTheDocument();
    expect(document.activeElement).toBe(btn(4));
  });

  it("adds a blocker from the inspector and draws it on the graph", async () => {
    const after = () => {
      const list = nodes();
      list[1] = { ...list[1]!, blockedBy: ["acme/widgets#1", "acme/widgets#3"] };
      return graphView({ graph: { nodes: list, edges: [...EDGES, { from: "acme/widgets#2", to: "acme/widgets#3", kind: "blockedBy", source: "github" }], warnings: [] } });
    };
    let linked = false;
    const editEdge = vi.fn(async () => {
      linked = true;
      return { ok: true, action: "add", kind: "blockedBy", flow: after() };
    });
    const { user } = await mountPane(
      <>
        <GraphPane />
        <InspectorDrawer onGoToCard={() => {}} />
      </>,
      flowState(),
      { flow: graphView(), api: { editEdge, flow: async () => (linked ? after() : graphView()) } },
    );
    await settle();
    expect(edge("blockedBy", 2, 3)).toBeNull();
    await user.click(btn(2));
    await settle();
    const dlg = screen.getByRole("dialog");
    expect(within(dlg).queryByRole("combobox", { name: "Add blocker" })).toBeNull();
    await user.click(within(dlg).getByRole("button", { name: "Edit flow, links, track and priority" }));
    await user.type(within(dlg).getByRole("combobox", { name: "Add blocker" }), "acme/widgets#3");
    await user.click(within(dlg).getByRole("button", { name: "Add" }));
    await settle();
    expect(editEdge).toHaveBeenCalledWith({ action: "add", from: "acme/widgets#2", to: "acme/widgets#3", kind: "blockedBy" });
    expect(within(dlg).getByText("Linked blockedBy link.")).toBeInTheDocument();
    expect(within(dlg).getByRole("combobox", { name: "Add blocker" })).toHaveValue("");
    expect(edge("blockedBy", 2, 3)).not.toBeNull();
  });

  it("removes a native link and opts an issue out from the inspector", async () => {
    const editEdge = vi.fn(async () => ({ ok: true, action: "remove", kind: "blockedBy" }));
    const optIn = vi.fn(async () => ({ ok: true, label: "flow", status: "removed" }));
    const { user } = await mountPane(
      <>
        <GraphPane />
        <InspectorDrawer onGoToCard={() => {}} />
      </>,
      flowState(),
      { flow: graphView(), api: { editEdge, optIn } },
    );
    await settle();
    await user.click(btn(2));
    await settle();
    const dlg = screen.getByRole("dialog");
    await user.click(within(dlg).getByRole("button", { name: "Edit flow, links, track and priority" }));
    await user.click(within(dlg).getByRole("button", { name: "Remove GitHub link: blocked-by link with widgets#1" }));
    await settle();
    expect(editEdge).toHaveBeenCalledWith({ action: "remove", from: "acme/widgets#2", to: "acme/widgets#1", kind: "blockedBy" });
    await user.click(within(dlg).getByRole("switch", { name: "In flow" }));
    await settle();
    expect(optIn).toHaveBeenCalledWith("acme/widgets#2", false);
    expect(within(dlg).getByText("Removed \u201cflow\u201d on GitHub.")).toBeInTheDocument();
  });

  it("opens the inspector's edit field from the node menu", async () => {
    const { user } = await mountPane(
      <>
        <GraphPane />
        <InspectorDrawer onGoToCard={() => {}} />
      </>,
      flowState(),
      { flow: graphView() },
    );
    await settle();
    fireEvent.contextMenu(btn(2));
    await user.click(screen.getByRole("menuitem", { name: "Set track…" }));
    await settle();
    expect(document.activeElement).toBe(within(screen.getByRole("dialog")).getByRole("combobox", { name: "Track" }));
  });

  it("starts DAG triage and confirms or skips its proposals", async () => {
    const triage = (status: string, extra: Record<string, JsonValue> = {}): JsonValue => ({
      id: "t3",
      status,
      issueCount: 4,
      changes: [
        { id: "c1", kind: "parent", issue: "acme/widgets#4", issueLabel: "widgets#4", target: "acme/widgets#5", targetLabel: "widgets#5", reason: "Same epic", status: "pending" },
        { id: "c2", kind: "priority", issue: "acme/widgets#1", issueLabel: "widgets#1", value: "high", reason: "", status: "pending" },
      ],
      ...extra,
    });
    const startTriage = vi.fn(async () => triage("running"));
    const applyTriage = vi.fn(async () => ({ ok: true, applied: 1, triage: triage("ready", { changes: [{ id: "c1", kind: "parent", issue: "acme/widgets#4", issueLabel: "widgets#4", target: "acme/widgets#5", reason: "", status: "applied" }] }) }));
    const dismissTriage = vi.fn(async () => ({ dismissed: false, triage: triage("ready") }));
    const { user, emit } = await mountPane(<GraphPane />, flowState(), { flow: graphView(), api: { startTriage, applyTriage, dismissTriage } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Triage DAG" }));
    await settle();
    expect(startTriage).toHaveBeenCalledOnce();
    expect(screen.getByText("Triaging DAG (4 open issues)...")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Triaging DAG..." })).toHaveAttribute("aria-disabled", "true");
    await emit(flowState({ flowTriage: triage("ready") }));
    const box = screen.getByRole("region", { name: "DAG triage proposals" });
    expect(within(box).getByText("Triage DAG proposals (2 pending)")).toBeInTheDocument();
    expect(box.querySelector('[data-change-id="c1"]')).toHaveTextContent("widgets#4 parent: widgets#5");
    await user.click(box.querySelector<HTMLElement>('[data-change-id="c1"] [data-act="apply"]')!);
    await settle();
    expect(applyTriage).toHaveBeenCalledWith("t3", { changeIds: ["c1"] });
    expect(screen.getByRole("region", { name: "DAG triage proposals" }).querySelector('[data-change-id="c1"]')).toHaveTextContent("applied");
    await emit(flowState({ flowTriage: triage("ready") }));
    await user.click(screen.getByRole("region", { name: "DAG triage proposals" }).querySelector<HTMLElement>('[data-change-id="c2"] [data-act="dismiss"]')!);
    await settle();
    expect(dismissTriage).toHaveBeenCalledWith("t3", { changeIds: ["c2"] });
    await user.click(screen.getByRole("button", { name: "Confirm all (2)" }));
    await settle();
    expect(applyTriage).toHaveBeenLastCalledWith("t3", { all: true });
  });

  it("inspects a triage chip's ticket when its issue has one", async () => {
    const flowTriage: JsonValue = {
      id: "t3",
      status: "ready",
      issueCount: 4,
      changes: [{ id: "c1", kind: "blockedBy", issue: "acme/widgets#1", issueLabel: "widgets#1", target: "acme/widgets#2", targetLabel: "widgets#2", reason: "", status: "pending" }],
    };
    const { user, inspected } = await mountPane(<GraphPane />, flowState({ flowTriage, tree: [ticket(2)] }), { flow: graphView({ graph: { nodes: nodes().map((n) => (n.number === 2 ? { ...n, ticket: { thread: "th-2", link: null, status: "running" } } : n)), edges: EDGES, warnings: [] } }) });
    await settle();
    const box = screen.getByRole("region", { name: "DAG triage proposals" });
    await user.click(within(box).getByRole("button", { name: /^Inspect widgets#2/ }));
    await user.click(within(box).getByRole("button", { name: /^Inspect widgets#1/ }));
    expect(inspected).toEqual([
      { kind: "ticket", key: "th-2", worker: null },
      { kind: "issue", key: "acme/widgets#1" },
    ]);
  });

  it("moves focus to the same action on the next pending change after Confirm or Skip", async () => {
    const change = (id: string, n: number, status = "pending"): JsonValue => ({ id, kind: "priority", issue: `acme/widgets#${n}`, issueLabel: `widgets#${n}`, value: "high", reason: "", status });
    const triage = (...changes: JsonValue[]): JsonValue => ({ id: "t3", status: "ready", issueCount: 3, changes });
    const applyTriage = vi.fn(async () => ({ ok: true, applied: 1, triage: triage(change("c1", 1, "applied"), change("c2", 2), change("c3", 3)) }));
    const dismissTriage = vi.fn(async () => ({ dismissed: false, triage: triage(change("c1", 1, "applied"), change("c2", 2, "dismissed"), change("c3", 3)) }));
    const { user } = await mountPane(<GraphPane />, flowState({ flowTriage: triage(change("c1", 1), change("c2", 2), change("c3", 3)) }), {
      flow: graphView(),
      api: { applyTriage, dismissTriage },
    });
    await settle();
    const act = (id: string, a: string) => document.querySelector<HTMLElement>(`[data-change-id="${id}"] [data-act="${a}"]`);
    await user.click(act("c1", "apply")!);
    await settle();
    expect(act("c1", "apply")).toBeNull();
    expect(document.activeElement).toBe(act("c2", "apply"));
    await user.click(act("c2", "dismiss")!);
    await settle();
    expect(document.activeElement).toBe(act("c3", "dismiss"));
  });

  it("moves focus to Dismiss after the last pending change", async () => {
    const change = (status: string): JsonValue => ({ id: "c1", kind: "priority", issue: "acme/widgets#1", issueLabel: "widgets#1", value: "high", reason: "", status });
    const triage = (c: JsonValue): JsonValue => ({ id: "t3", status: "ready", issueCount: 1, changes: [c] });
    const applyTriage = vi.fn(async () => ({ ok: true, applied: 1, triage: triage(change("applied")) }));
    const { user } = await mountPane(<GraphPane />, flowState({ flowTriage: triage(change("pending")) }), { flow: graphView(), api: { applyTriage } });
    await settle();
    await user.click(document.querySelector<HTMLElement>('[data-change-id="c1"] [data-act="apply"]')!);
    await settle();
    expect(document.activeElement).toBe(within(screen.getByRole("region", { name: "DAG triage proposals" })).getByRole("button", { name: "Dismiss" }));
  });

  it("holds Confirm, Confirm all and Replace parent while another graph change saves", async () => {
    let done: (v: never) => void = () => {};
    const editEdge = vi.fn(() => new Promise<never>((r) => (done = r)));
    const flowTriage: JsonValue = {
      id: "t3",
      status: "ready",
      issueCount: 2,
      changes: [{ id: "c1", kind: "parent", issue: "acme/widgets#4", issueLabel: "widgets#4", target: "acme/widgets#5", targetLabel: "widgets#5", reason: "", status: "pending", conflict: true }],
    };
    const applyTriage = vi.fn(async () => ({ ok: true }));
    const { user, store } = await mountPane(<GraphPane />, flowState({ flowTriage }), { flow: graphView(), api: { editEdge, applyTriage } });
    await settle();
    const box = screen.getByRole("region", { name: "DAG triage proposals" });
    const btn = (name: string) => within(box).getByRole("button", { name });
    act(() => void store.editEdge({ action: "add", from: "acme/widgets#2", to: "acme/widgets#3", kind: "blockedBy" }));
    for (const name of ["Confirm", "Confirm all (1)", "Replace parent"]) expect(btn(name)).toHaveAttribute("aria-disabled", "true");
    expect(btn("Skip")).not.toHaveAttribute("aria-disabled");
    await user.click(btn("Confirm"));
    expect(applyTriage).not.toHaveBeenCalled();
    await act(async () => done({ ok: true } as never));
    await settle();
    expect(btn("Confirm")).not.toHaveAttribute("aria-disabled");
  });

  it("shows why triage could not start", async () => {
    const startTriage = vi.fn(async () => {
      throw new Error("a triage is already running");
    });
    const { user } = await mountPane(<GraphPane />, flowState(), { flow: graphView(), api: { startTriage } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Triage DAG" }));
    await settle();
    expect(screen.getByRole("region", { name: "DAG triage proposals" })).toHaveTextContent("Could not start DAG triage: a triage is already running");
    await user.click(within(screen.getByRole("region", { name: "DAG triage proposals" })).getByRole("button", { name: "Close" }));
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Triage DAG" }));
  });

  it("keeps a start failure in view beside an open review", async () => {
    const startTriage = vi.fn(async () => {
      throw new Error("a triage is already running");
    });
    const triage = { id: "t3", status: "ready", summary: "", pending: 0, changes: [] };
    const { user } = await mountPane(<GraphPane />, flowState({ flowTriage: triage }), { flow: graphView(), api: { startTriage } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Triage DAG" }));
    await settle();
    const box = screen.getByRole("region", { name: "DAG triage proposals" });
    expect(box).toHaveTextContent("Could not start DAG triage: a triage is already running");
    await user.click(within(box).getByRole("button", { name: "Close" }));
    expect(box).not.toHaveTextContent("Could not start");
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Triage DAG" }));
  });

  it("shows a triage review while the flow queue is off", async () => {
    const triage = { id: "t3", status: "ready", summary: "One link", pending: 1, changes: [{ id: "c1", kind: "blockedBy", issue: "acme/widgets#1", target: "acme/widgets#5", status: "pending" }] };
    await mountPane(<GraphPane />, boardState({ flow: false, flowTriage: triage }), { flow: graphView({ enabled: false }) });
    await settle();
    expect(screen.getByRole("region", { name: "DAG triage proposals" })).toHaveTextContent("One link");
  });
  describe("multi-select", () => {
    const ids = Array.from({ length: 10 }, (_, i) => i + 1);
    const ten = (inFlow: boolean) =>
      graphView({
        queue: inFlow ? ids.map((n) => ({ repo: "acme/widgets", number: n, label: `widgets#${n}`, url: `https://github.com/acme/widgets/issues/${n}`, title: `Issue ${n}`, priority: null, milestone: null, createdAt: "", parent: null, unblockedBy: [] })) : [],
        graph: { nodes: ids.map((n) => free(n, { node: `I_${n}`, track: n > 6 ? "ops" : "core", trackBy: "label", ready: inFlow, flowList: inFlow ? "queue" : null, optIn: { on: inFlow, inFlow } })), edges: [], warnings: [] },
      });
    const bar = () => screen.getByRole("group", { name: "Selected issues" });
    const lane = (name: string) => [...document.querySelectorAll<SVGTextElement>(".glt")].find((t) => t.getAttribute("aria-label")?.startsWith(`Lane ${name},`))!;
    const res = (n: number, ok = true, error?: string) => ({ issue: `acme/widgets#${n}`, ok, status: ok ? "added" : "error", permission: false, ...(error ? { error } : {}) });
    const selectedIds = () => [...document.querySelectorAll<HTMLElement>(".gnode.sel")].map((b) => b.dataset.id);

    it("toggles with Ctrl or Cmd, adds a lane range with Shift and clears with Escape", async () => {
      const { user, inspected } = await mountPane(<GraphPane />, flowState(), { flow: ten(false) });
      await settle();
      fireEvent.click(btn(1), { ctrlKey: true });
      expect(btn(1)).toHaveClass("sel");
      expect(btn(1)).toHaveAccessibleName(/^widgets#1, selected, /);
      expect(bar()).toHaveTextContent("1 selected");
      fireEvent.click(btn(2), { shiftKey: true });
      expect(selectedIds().sort()).toEqual([1, 2, 3, 5].map((n) => `acme/widgets#${n}`));
      expect(btn(7)).not.toHaveClass("sel");
      fireEvent.click(btn(3), { metaKey: true });
      expect(btn(3)).not.toHaveClass("sel");
      expect(bar()).toHaveTextContent("3 selected");
      expect(inspected).toEqual([]);
      btn(2).focus();
      await user.keyboard("{Escape}");
      expect(selectedIds()).toEqual([]);
      expect(screen.queryByRole("group", { name: "Selected issues" })).toBeNull();
      expect(document.querySelector('p.sr[role="status"]')).toHaveTextContent("Selection cleared.");
      await user.click(btn(4));
      expect(inspected).toEqual([{ kind: "issue", key: "acme/widgets#4" }]);
    });

    it("selects a lane from its header menu and toggles the focused issue with x", async () => {
      const { user } = await mountPane(<GraphPane />, flowState(), { flow: ten(false) });
      await settle();
      fireEvent.contextMenu(lane("ops"));
      await user.click(within(screen.getByRole("menu", { name: "Lane ops" })).getByRole("menuitem", { name: "Select the issues in lane ops" }));
      expect(selectedIds().sort()).toEqual([10, 7, 8, 9].map((n) => `acme/widgets#${n}`));
      btn(1).focus();
      await user.keyboard("x");
      expect(btn(1)).toHaveClass("sel");
      expect(bar()).toHaveTextContent("5 selected");
      await user.keyboard("x");
      expect(btn(1)).not.toHaveClass("sel");
    });

    it("adds ten issues to the flow in one request and draws the reply without another read", async () => {
      const bulkFlow = vi.fn(async (args: BulkFlowArgs) => ({ ok: true, action: args.action, results: ids.map((n) => res(n)), flow: ten(true) }));
      const flow = vi.fn(async () => ten(false));
      const { user, store } = await mountPane(<GraphPane />, flowState(), { flow: ten(false), api: { bulkFlow, flow } });
      await settle();
      fireEvent.contextMenu(lane("core"));
      await user.click(screen.getByRole("menuitem", { name: "Select the issues in lane core" }));
      fireEvent.contextMenu(lane("ops"));
      await user.click(screen.getByRole("menuitem", { name: "Select the issues in lane ops" }));
      expect(bar()).toHaveTextContent("10 selected");
      expect(document.querySelectorAll(".gnode .go")).toHaveLength(10);
      const reads = flow.mock.calls.length;
      await user.click(within(bar()).getByRole("button", { name: "Add 10 selected issues to the flow" }));
      await settle();
      expect(bulkFlow).toHaveBeenCalledTimes(1);
      expect(bulkFlow.mock.calls[0]).toEqual([{ action: "addToFlow", issues: expect.arrayContaining(ids.map((n) => ({ issue: `acme/widgets#${n}`, node: `I_${n}` }))) }]);
      expect(bulkFlow.mock.calls[0]![0].issues).toHaveLength(10);
      expect(flow.mock.calls.length).toBe(reads);
      expect(store.getState().flow.data?.queue).toHaveLength(10);
      expect(document.querySelectorAll(".gnode .go")).toHaveLength(0);
      expect(document.querySelector(".gbulk-res")).toHaveTextContent("Added 10 issues to the flow.");
      expect(document.querySelector(".gbulk-res")).toHaveAttribute("data-tone", "ok");
      expect(selectedIds()).toHaveLength(10);
    });

    it("reports a failed issue by number and leaves the rest applied", async () => {
      const bulkFlow = vi.fn(async () => ({ ok: false, action: "addToFlow", results: [res(1), res(2, false, "Resource not accessible"), res(3)], flow: null }));
      const { user } = await mountPane(<GraphPane />, flowState(), { flow: ten(false), api: { bulkFlow } });
      await settle();
      for (const n of [1, 2, 3]) fireEvent.click(btn(n), { ctrlKey: true });
      await user.click(within(bar()).getByRole("button", { name: "Add 3 selected issues to the flow" }));
      await settle();
      const strip = document.querySelector<HTMLElement>(".gbulk-res")!;
      expect(strip).toHaveAttribute("data-tone", "err");
      expect(strip).toHaveTextContent("Added 2 of 3 issues to the flow; 1 failed: widgets#2.");
      expect(within(strip).getAllByRole("listitem").map((li) => li.textContent)).toEqual(["widgets#2: Resource not accessible"]);
      await user.click(within(strip).getByRole("button", { name: "Select failed" }));
      expect(selectedIds()).toEqual(["acme/widgets#2"]);
      await user.click(within(strip).getByRole("button", { name: "Close" }));
      expect(document.querySelector(".gbulk-res")).toBeNull();
      expect(bar()).toContainElement(document.activeElement as HTMLElement);
    });

    it("keeps the selection across a background refresh", async () => {
      const { store } = await mountPane(<GraphPane />, flowState(), { flow: ten(false) });
      await settle();
      fireEvent.click(btn(2), { ctrlKey: true });
      fireEvent.click(btn(8), { ctrlKey: true });
      await act(() => store.refreshFlow());
      await settle();
      expect(selectedIds().sort()).toEqual(["acme/widgets#2", "acme/widgets#8"]);
      expect(bar()).toHaveTextContent("2 selected");
    });

    it("forgets a selected issue that leaves the graph, even when it comes back", async () => {
      const v = ten(false);
      const without8 = { ...v, graph: { ...v.graph!, nodes: v.graph!.nodes.filter((n) => n.number !== 8) } };
      const flow = vi.fn(async () => ten(false));
      const { store } = await mountPane(<GraphPane />, flowState(), { flow: ten(false), api: { flow } });
      await settle();
      fireEvent.click(btn(2), { ctrlKey: true });
      fireEvent.click(btn(8), { ctrlKey: true });
      flow.mockResolvedValueOnce(without8);
      await act(() => store.refreshFlow());
      await settle();
      expect(selectedIds()).toEqual(["acme/widgets#2"]);
      await act(() => store.refreshFlow());
      await settle();
      expect(btn(8)).not.toHaveClass("sel");
      expect(selectedIds()).toEqual(["acme/widgets#2"]);
      expect(bar()).toHaveTextContent("1 selected");
    });

    it("offers no flow opt-in when every selected issue's opt-in is locked", async () => {
      const v = ten(false);
      const noLabel = { ...v, graph: { ...v.graph!, nodes: v.graph!.nodes.map((n) => ({ ...n, optIn: { on: false, inFlow: false, locked: "flow.optIn sets no label to toggle" } })) } };
      await mountPane(<GraphPane />, flowState(), { flow: noLabel });
      await settle();
      fireEvent.click(btn(1), { ctrlKey: true });
      fireEvent.click(btn(2), { ctrlKey: true });
      expect(within(bar()).queryByRole("button", { name: /to the flow$|from the flow$/ })).toBeNull();
      expect(within(bar()).getByRole("button", { name: "Set the track on 2 selected issues" })).toBeInTheDocument();
    });

    it("runs a bulk action from the menu of a selected issue", async () => {
      const bulkFlow = vi.fn(async () => ({ ok: true, action: "setPriority", results: [res(4), res(5)], flow: null }));
      const { user } = await mountPane(<GraphPane />, flowState(), { flow: ten(false), api: { bulkFlow } });
      await settle();
      fireEvent.click(btn(4), { ctrlKey: true });
      fireEvent.click(btn(5), { ctrlKey: true });
      fireEvent.contextMenu(btn(5));
      const menu = screen.getByRole("menu", { name: "Actions for 2 selected issues" });
      expect(within(menu).getAllByRole("menuitem").map((i) => i.textContent)).toEqual(["Add to flow", "Remove from flow", "Set track…", "Set priority…", "Launch now", "Deselect widgets#5", "Clear selection", "widgets#5…"]);
      await user.click(within(menu).getByRole("menuitem", { name: "Set the priority on 2 selected issues" }));
      const pick = within(bar()).getByRole("combobox", { name: "Priority for 2 selected issues" });
      expect(document.activeElement).toBe(pick);
      await user.selectOptions(pick, "high");
      await user.click(within(bar()).getByRole("button", { name: "Set priority" }));
      await settle();
      expect(bulkFlow).toHaveBeenCalledWith({ action: "setPriority", priority: "high", issues: [{ issue: "acme/widgets#4", node: "I_4" }, { issue: "acme/widgets#5", node: "I_5" }] });
      expect(document.querySelector(".gbulk-res")).toHaveTextContent("Set priority high on 2 issues.");
      expect(document.activeElement).toBe(within(bar()).getByRole("button", { name: "Set the priority on 2 selected issues" }));
    });

    it("launches only the selected issues with no ticket", async () => {
      const bulkFlow = vi.fn(async () => ({ ok: true, action: "launch", results: [res(2)], flow: null }));
      const v = ten(false);
      const withTicket = { ...v, graph: { ...v.graph!, nodes: v.graph!.nodes.map((n) => (n.number === 1 ? { ...n, ticket: { thread: "th-1", link: null, status: "running" } } : n)) } };
      const { user } = await mountPane(<GraphPane />, flowState(), { flow: withTicket, api: { bulkFlow } });
      await settle();
      fireEvent.click(btn(1), { ctrlKey: true });
      fireEvent.click(btn(2), { ctrlKey: true });
      await user.click(within(bar()).getByRole("button", { name: "Launch 1 of the 2 selected issues now" }));
      await settle();
      expect(bulkFlow).toHaveBeenCalledWith({ action: "launch", issues: [{ issue: "acme/widgets#2", node: "I_2" }] });
    });

    it("launches nothing in bulk from a stale graph", async () => {
      const bulkFlow = vi.fn(async () => ({ ok: true, action: "launch", results: [res(1)], flow: null }));
      await mountPane(<GraphPane />, flowState(), { flow: { ...ten(false), stale: true }, api: { bulkFlow } });
      await settle();
      fireEvent.click(btn(1), { ctrlKey: true });
      fireEvent.click(btn(2), { ctrlKey: true });
      const launch = within(bar()).getByRole("button", { name: "Launch 0 of the 2 selected issues now" });
      expect(launch).toHaveAttribute("aria-disabled", "true");
      fireEvent.click(launch);
      await settle();
      expect(bulkFlow).not.toHaveBeenCalled();
    });

    it("drops a replaced issue from the selection until explicitly picked again", async () => {
      const bulkFlow = vi.fn(async () => ({ ok: true, action: "launch", results: [res(2)], flow: null }));
      const v = ten(false);
      let read = v;
      const { user, store } = await mountPane(<GraphPane />, flowState(), { flow: v, api: { bulkFlow, flow: async () => read } });
      await settle();
      fireEvent.click(btn(2), { ctrlKey: true });
      read = { ...v, graph: { ...v.graph!, nodes: v.graph!.nodes.map((n) => (n.number === 2 ? { ...n, node: "I_new" } : n)) } };
      await act(() => store.refreshFlow({ force: true }));
      await settle();
      expect(selectedIds()).toEqual([]);
      expect(screen.queryByRole("group", { name: "Selected issues" })).toBeNull();
      fireEvent.click(btn(2), { ctrlKey: true });
      await user.click(within(bar()).getByRole("button", { name: /Launch 1 of/ }));
      expect(bulkFlow).toHaveBeenCalledWith({ action: "launch", issues: [{ issue: "acme/widgets#2", node: "I_new" }] });
    });

    it("starts a new range when a refresh replaces the anchor", async () => {
      const v = ten(false);
      let read = v;
      const bulkFlow = vi.fn(async () => ({ ok: true, action: "addToFlow", results: [res(2)], flow: null }));
      const { user, store } = await mountPane(<GraphPane />, flowState(), { flow: v, api: { bulkFlow, flow: async () => read } });
      await settle();
      fireEvent.click(btn(1), { ctrlKey: true });
      read = { ...v, graph: { ...v.graph!, nodes: v.graph!.nodes.map((n) => (n.number === 1 ? { ...n, node: "I_new" } : n)) } };
      await act(() => store.refreshFlow({ force: true }));
      await settle();
      fireEvent.click(btn(2), { shiftKey: true });
      await user.click(within(bar()).getByRole("button", { name: /Add .*selected .* to the flow/ }));
      expect(bulkFlow).toHaveBeenCalledWith({ action: "addToFlow", issues: [{ issue: "acme/widgets#2", node: "I_2" }] });
    });

    it("keeps matching lane picks and skips a replacement when selecting failed issues", async () => {
      const v = ten(false);
      const flow = { ...v, graph: { ...v.graph!, nodes: v.graph!.nodes.map((n) => (n.number === 2 ? { ...n, node: "I_new" } : n)) } };
      const bulkFlow = vi.fn(async () => ({ ok: false, action: "addToFlow", results: [res(1, false, "Try again"), res(2, false, "Another issue")], flow }));
      const { user } = await mountPane(<GraphPane />, flowState(), { flow: v, api: { bulkFlow } });
      await settle();
      fireEvent.contextMenu(lane("core"));
      await user.click(screen.getByRole("menuitem", { name: "Select the issues in lane core" }));
      await user.click(within(bar()).getByRole("button", { name: /Add .*selected issues to the flow/ }));
      await settle();
      expect(selectedIds()).not.toContain("acme/widgets#2");
      await user.click(screen.getByRole("button", { name: "Select failed" }));
      expect(selectedIds()).toEqual(["acme/widgets#1"]);
    });

    it("asks again when a refresh changes which selected issues Launch now starts", async () => {
      const bulkFlow = vi.fn(async () => ({ ok: true, action: "launch", results: [res(2)], flow: null }));
      const v = ten(false);
      const ticketOn = (n: number) => ({ ...v, graph: { ...v.graph!, nodes: v.graph!.nodes.map((x) => (x.number === n ? { ...x, ticket: { thread: `th-${n}`, link: null, status: "running" } } : x)) } });
      let read = ticketOn(2);
      const flow = vi.fn(async () => read);
      const { user, store } = await mountPane(<GraphPane />, flowState(), { flow: ticketOn(2), api: { bulkFlow, flow } });
      await settle();
      fireEvent.click(btn(1), { ctrlKey: true });
      fireEvent.click(btn(2), { ctrlKey: true });
      const launch = within(bar()).getByRole("button", { name: "Launch 1 of the 2 selected issues now" });
      launch.focus();
      read = ticketOn(1);
      await act(() => store.refreshFlow({ force: true }));
      await settle();
      await user.keyboard("{Enter>3/}");
      expect(bulkFlow).not.toHaveBeenCalled();
      expect(document.querySelector(".gbulk-res")).toHaveTextContent("A refresh changed the issues to launch: widgets#2. Press Launch again to start them.");
      await user.keyboard("{Enter}");
      await settle();
      expect(bulkFlow).toHaveBeenCalledWith({ action: "launch", issues: [{ issue: "acme/widgets#2", node: "I_2" }] });
    });

    it("asks again when a refresh drops the issue Launch now would start and frees another", async () => {
      const bulkFlow = vi.fn(async () => ({ ok: true, action: "launch", results: [res(2)], flow: null }));
      const v = ten(false);
      const ticketOn = (n: number) => ({ ...v, graph: { ...v.graph!, nodes: v.graph!.nodes.map((x) => (x.number === n ? { ...x, ticket: { thread: `th-${n}`, link: null, status: "running" } } : x)) } });
      let read = ticketOn(2);
      const flow = vi.fn(async () => read);
      const { user, store } = await mountPane(<GraphPane />, flowState(), { flow: ticketOn(2), api: { bulkFlow, flow } });
      await settle();
      fireEvent.click(btn(1), { ctrlKey: true });
      fireEvent.click(btn(2), { ctrlKey: true });
      within(bar()).getByRole("button", { name: "Launch 1 of the 2 selected issues now" }).focus();
      read = { ...v, graph: { ...v.graph!, nodes: v.graph!.nodes.filter((x) => x.number !== 1) } };
      await act(() => store.refreshFlow({ force: true }));
      await settle();
      expect(selectedIds()).toEqual(["acme/widgets#2"]);
      await user.keyboard("{Enter}");
      expect(bulkFlow).not.toHaveBeenCalled();
      expect(document.querySelector(".gbulk-res")).toHaveTextContent("A refresh changed the issues to launch: widgets#2.");
      await user.click(within(bar()).getByRole("button", { name: /^Launch 1 of the 1 selected issue now$/ }));
      await settle();
      expect(bulkFlow).toHaveBeenCalledWith({ action: "launch", issues: [{ issue: "acme/widgets#2", node: "I_2" }] });
    });

    it("asks again when a refresh changes which issues Launch now starts while the graph is closed", async () => {
      const bulkFlow = vi.fn(async () => ({ ok: true, action: "launch", results: [res(2)], flow: null }));
      const v = ten(false);
      const ticketOn = (n: number) => ({ ...v, graph: { ...v.graph!, nodes: v.graph!.nodes.map((x) => (x.number === n ? { ...x, ticket: { thread: `th-${n}`, link: null, status: "running" } } : x)) } });
      let read = ticketOn(2);
      const flow = vi.fn(async () => read);
      function Away({ children }: { children: ReactNode }) {
        const [on, setOn] = useState(true);
        return (
          <>
            <button type="button" onClick={() => setOn((o) => !o)}>
              Switch view
            </button>
            {on ? children : null}
          </>
        );
      }
      const { user, store } = await mountPane(
        <Away>
          <GraphPane />
        </Away>,
        flowState(),
        { flow: ticketOn(2), api: { bulkFlow, flow } },
      );
      await settle();
      fireEvent.click(btn(1), { ctrlKey: true });
      fireEvent.click(btn(2), { ctrlKey: true });
      expect(within(bar()).getByRole("button", { name: "Launch 1 of the 2 selected issues now" })).toBeInTheDocument();
      await user.click(screen.getByRole("button", { name: "Switch view" }));
      read = ticketOn(1);
      await act(() => store.refreshFlow({ force: true }));
      await user.click(screen.getByRole("button", { name: "Switch view" }));
      await settle();
      await user.click(within(bar()).getByRole("button", { name: "Launch 1 of the 2 selected issues now" }));
      expect(bulkFlow).not.toHaveBeenCalled();
      expect(document.querySelector(".gbulk-res")).toHaveTextContent("A refresh changed the issues to launch: widgets#2. Press Launch again to start them.");
      await user.click(within(bar()).getByRole("button", { name: "Launch 1 of the 2 selected issues now" }));
      await settle();
      expect(bulkFlow).toHaveBeenCalledWith({ action: "launch", issues: [{ issue: "acme/widgets#2", node: "I_2" }] });
    });

    it("asks again from the issue menu when a refresh changes which issues it launches", async () => {
      const bulkFlow = vi.fn(async () => ({ ok: true, action: "launch", results: [res(2)], flow: null }));
      const v = ten(false);
      const ticketOn = (n: number) => ({ ...v, graph: { ...v.graph!, nodes: v.graph!.nodes.map((x) => (x.number === n ? { ...x, ticket: { thread: `th-${n}`, link: null, status: "running" } } : x)) } });
      let read = ticketOn(2);
      const flow = vi.fn(async () => read);
      const { user, store } = await mountPane(<GraphPane />, flowState(), { flow: ticketOn(2), api: { bulkFlow, flow } });
      await settle();
      fireEvent.click(btn(1), { ctrlKey: true });
      fireEvent.click(btn(2), { ctrlKey: true });
      read = ticketOn(1);
      await act(() => store.refreshFlow({ force: true }));
      await settle();
      fireEvent.contextMenu(btn(2));
      await user.click(within(screen.getByRole("menu", { name: "Actions for 2 selected issues" })).getByRole("menuitem", { name: "Launch 1 of the 2 selected issues now" }));
      expect(bulkFlow).not.toHaveBeenCalled();
      expect(document.querySelector(".gbulk-res")).toHaveTextContent("A refresh changed the issues to launch: widgets#2.");
      fireEvent.contextMenu(btn(2));
      await user.click(within(screen.getByRole("menu", { name: "Actions for 2 selected issues" })).getByRole("menuitem", { name: "Launch 1 of the 2 selected issues now" }));
      await settle();
      expect(bulkFlow).toHaveBeenCalledWith({ action: "launch", issues: [{ issue: "acme/widgets#2", node: "I_2" }] });
    });

    it("toggles issues with a plain tap in select mode", async () => {
      const { user, inspected } = await mountPane(<GraphPane />, flowState(), { flow: ten(false) });
      await settle();
      const mode = screen.getByRole("button", { name: "Select" });
      await user.click(mode);
      expect(mode).toHaveAttribute("aria-pressed", "true");
      expect(bar()).toHaveTextContent("Click or tap issues to select them");
      await user.click(btn(6));
      await user.click(btn(7));
      expect(selectedIds().sort()).toEqual(["acme/widgets#6", "acme/widgets#7"]);
      expect(inspected).toEqual([]);
      await user.click(within(bar()).getByRole("button", { name: "Done" }));
      expect(mode).toHaveAttribute("aria-pressed", "false");
      await user.click(btn(6));
      expect(inspected).toEqual([{ kind: "issue", key: "acme/widgets#6" }]);
    });
  });
});
