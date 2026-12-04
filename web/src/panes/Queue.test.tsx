import { act, screen, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { FlowView } from "../api/generated/FlowView";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardState, card, flowView, usageStats } from "../test/fixtures";
import { blocked, issue, ref, run } from "../test/flow";
import { mountPane, node, NOW } from "../test/tickets";
import { FLOW_OFF, FlowQueue, useFlowShown, useFlowSummary } from "./FlowQueue";
import { FlowRuns } from "./FlowRuns";
import { LaunchRouting, RoutingFold } from "./LaunchRouting";
import { useRevealRouting } from "./routingReveal";

const settle = () => act(() => vi.advanceTimersByTimeAsync(0));

function Summary() {
  const s = useFlowSummary();
  const shown = useFlowShown();
  return <p data-testid="summary">{`${shown ? "shown" : "hidden"} ${s.count ?? "-"} ${s.text}`}</p>;
}

function queueView(over: Partial<FlowView> = {}): FlowView {
  return flowView({
    free: 1,
    maxTickets: 2,
    launch: "ask",
    queue: [issue(1, { priority: "high", unblockedBy: [ref(9)] }), issue(2), issue(3, { repo: "acme/gizmo", label: "gizmo#3" })],
    blocked: [blocked(4, { blockers: [ref(5)] }), blocked(6, { external: true })],
    skipped: [issue(7)],
    graph: { nodes: [node(1, null, { ready: true, ticket: null }), node(4, null, { ticket: null }), node(5, null)], edges: [], warnings: [] },
    topBottleneck: { issueId: "acme/widgets#5", initiativeId: "", directCount: 1, directIssues: [], transitiveCount: 1, transitiveIssues: [], crossScopeIssues: [] },
    ...over,
  });
}

const flowState = (over: Parameters<typeof boardState>[0] = {}) => boardState({ flow: true, ...over });
const rows = (col: string) => [...document.querySelectorAll<HTMLElement>(`[data-col="${col}"] .fq-row`)].map((r) => r.dataset.key);

describe("Flow queue pane", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("says the flow is off when the board runs without it", async () => {
    await mountPane(
      <>
        <Summary />
        <FlowQueue />
      </>,
      boardState({ flow: false }),
    );
    expect(screen.getByText(FLOW_OFF)).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("shown - Off");
  });

  it("lists ready, blocked and skipped issues with their slots and blockers", async () => {
    const offer = card({ id: "c7", flow: { repo: "acme/widgets", number: 2 } as never });
    await mountPane(
      <>
        <Summary />
        <FlowQueue />
      </>,
      flowState({ cards: [offer] }),
      { flow: queueView({ free: 2 }) },
    );
    await settle();
    expect(rows("ready")).toEqual(["acme/widgets#1", "acme/widgets#2", "acme/gizmo#3"]);
    expect(rows("blocked")).toEqual(["acme/widgets#4", "acme/widgets#6"]);
    expect(rows("skipped")).toEqual(["acme/widgets#7"]);
    expect(document.querySelector(".fq-why")).toHaveTextContent("3 · 1 offered, 1 wait for slot");
    const slots = [...document.querySelectorAll('[data-col="ready"] [data-part="slot"]')].map((s) => s.textContent);
    expect(slots).toEqual(["Slot free", "Offered free slot (c7)", "Waits for slot"]);
    const first = document.querySelector<HTMLElement>('[data-key="acme/widgets#1"]')!;
    expect(within(first).getByText("priority: high")).toBeInTheDocument();
    expect(within(first).getByRole("link", { name: "#9" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/9");
    const hot = document.querySelector<HTMLElement>('[data-key="acme/widgets#4"]')!;
    expect(hot).toHaveAttribute("data-hot");
    expect(hot.querySelector('[data-part="why"]')).toHaveTextContent("blocked by #5 · priority: none");
    expect(document.querySelector('[data-key="acme/widgets#6"]')).toHaveTextContent("external");
    expect(screen.getByTestId("summary")).toHaveTextContent("shown 3 2 of 2 slots free · launch: ask");
  });

  it("inspects a ready issue it can find in the graph", async () => {
    const { user, inspected } = await mountPane(<FlowQueue />, flowState(), { flow: queueView() });
    await settle();
    await user.click(screen.getByRole("button", { name: "Inspect widgets#1: Issue 1" }));
    expect(inspected).toEqual([{ kind: "issue", key: "acme/widgets#1" }]);
    expect(within(document.querySelector<HTMLElement>('[data-key="acme/widgets#2"]')!).queryByRole("button", { name: /^Inspect/ })).toBeNull();
  });

  it("folds the blocked and skipped columns", async () => {
    const { user } = await mountPane(<FlowQueue />, flowState(), { flow: queueView() });
    await settle();
    const fold = screen.getByRole("button", { name: /Blocked by dependency/ });
    expect(fold).toHaveAttribute("aria-expanded", "true");
    await user.click(fold);
    expect(fold).toHaveAttribute("aria-expanded", "false");
    expect(document.getElementById("fq-blocked-list")).not.toBeVisible();
  });

  it("refreshes from GitHub and reports a failed read", async () => {
    const flow = vi.fn<BoardApi["flow"]>().mockResolvedValueOnce(queueView()).mockRejectedValueOnce(new ApiError("http", "GitHub said no", 502, null));
    const { user } = await mountPane(<FlowQueue />, flowState(), { api: { flow } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Refresh the flow queue from GitHub" }));
    await settle();
    expect(flow).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("alert")).toHaveTextContent("Could not read the flow queue: GitHub said no");
    expect(rows("ready")).toHaveLength(3);
    await user.click(within(screen.getByRole("alert")).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("warns when the queue is a stale read", async () => {
    await mountPane(<FlowQueue />, flowState(), { flow: queueView({ stale: true }) });
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("Could not read the flow queue from GitHub, so this is the last read.");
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
    const { user, emit } = await mountPane(<FlowQueue />, flowState(), { flow: queueView(), api: { startTriage, applyTriage, dismissTriage } });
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

  it("shows why triage could not start", async () => {
    const startTriage = vi.fn(async () => {
      throw new Error("a triage is already running");
    });
    const { user } = await mountPane(<FlowQueue />, flowState(), { flow: queueView(), api: { startTriage } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Triage DAG" }));
    await settle();
    expect(screen.getByRole("region", { name: "DAG triage proposals" })).toHaveTextContent("Could not start DAG triage: a triage is already running");
  });

  it("keeps a start failure in view beside an open review", async () => {
    const startTriage = vi.fn(async () => {
      throw new Error("a triage is already running");
    });
    const triage = { id: "t3", status: "ready", summary: "", pending: 0, changes: [] };
    const { user } = await mountPane(<FlowQueue />, flowState({ flowTriage: triage }), { flow: queueView(), api: { startTriage } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Triage DAG" }));
    await settle();
    const box = screen.getByRole("region", { name: "DAG triage proposals" });
    expect(box).toHaveTextContent("Could not start DAG triage: a triage is already running");
    await user.click(within(box).getByRole("button", { name: "Close" }));
    expect(box).not.toHaveTextContent("Could not start");
  });

  it("shows a triage review while the flow queue is off", async () => {
    const triage = { id: "t3", status: "ready", summary: "One link", pending: 1, changes: [{ id: "c1", kind: "blockedBy", issue: "acme/widgets#1", target: "acme/widgets#5", status: "pending" }] };
    await mountPane(<FlowQueue />, boardState({ flow: false, flowTriage: triage }), { flow: queueView({ enabled: false }) });
    await settle();
    expect(screen.getByRole("region", { name: "DAG triage proposals" })).toHaveTextContent("One link");
    expect(screen.queryByRole("button", { name: "Refresh" })).toBeNull();
  });
});

describe("Flow runs pane", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const runsView = () =>
    flowView({
      runs: [
        run("r1", "done", { target: { kind: "lane", lane: "a" } }),
        run("r2", "active", {
          target: { kind: "epic", epic: "acme/widgets#5" },
          slots: 2,
          progress: { total: 4, running: 1, blocked: 0, ready: 1, waiting: 1, skipped: 0, done: 1 },
          members: [{ id: "acme/widgets#4", repo: "acme/widgets", number: 4, label: "widgets#4", url: "https://github.com/acme/widgets/issues/4", title: "Four", status: "running", why: "ticket open" }],
        }),
      ],
      graph: { nodes: [node(5, null)], edges: [], warnings: [] },
    });

  it("lists open runs first with their progress", async () => {
    await mountPane(<FlowRuns />, flowState(), { flow: runsView() });
    await settle();
    const list = screen.getByRole("list", { name: "Flow runs" });
    expect([...list.querySelectorAll<HTMLElement>(".run-row")].map((r) => r.dataset.run)).toEqual(["r2", "r1"]);
    const r2 = list.querySelector<HTMLElement>('[data-run="r2"]')!;
    expect(r2).toHaveTextContent("Epic widgets#5 Issue 5");
    expect(within(r2).getByRole("img")).toHaveAccessibleName("1 of 4 done · 1 running · 1 ready · 1 waiting");
    expect(r2).toHaveTextContent("r2 · 2 slots");
  });

  it("pauses, shows its issues, and cancels after a confirm", async () => {
    const runAction = vi.fn(async () => ({ optOut: [{ issue: "acme/widgets#4", status: "error", error: "no access" }] }));
    const { user } = await mountPane(<FlowRuns />, flowState(), { flow: runsView(), api: { runAction } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Pause flow run r2 for epic widgets#5" }));
    await settle();
    expect(runAction).toHaveBeenCalledWith("r2", "pause");
    await user.click(screen.getByRole("button", { name: "Show the issues of flow run r2 for epic widgets#5" }));
    expect(screen.getByRole("list", { name: "Issues of flow run r2 for epic widgets#5" })).toHaveTextContent(/running\s*widgets#4 Four\s*ticket open/);
    await user.click(screen.getByRole("button", { name: "Cancel flow run r2 for epic widgets#5" }));
    const confirm = screen.getByRole("group", { name: "Cancel flow run r2 for epic widgets#5?" });
    expect(document.activeElement).toBe(within(confirm).getByRole("button", { name: "Keep flow run r2 for epic widgets#5" }));
    await user.click(within(confirm).getByRole("button", { name: "Cancel flow run r2 for epic widgets#5" }));
    await settle();
    expect(runAction).toHaveBeenLastCalledWith("r2", "cancel");
    expect(screen.getByRole("alert")).toHaveTextContent("the opt-in label is still on acme/widgets#4: no access");
  });

  it("keeps Retry label removal after the pane remounts", async () => {
    const runAction = vi.fn(async () => ({ optOut: [{ issue: "acme/widgets#4", status: "error", error: "no access" }] }));
    const view = runsView();
    const done = { ...view, runs: view.runs?.map((r) => (r.id === "r2" ? { ...r, state: "cancelled" as const } : r)) };
    const flow = vi.fn(async () => view);
    function Toggle() {
      const [on, setOn] = useState(true);
      return (
        <>
          <button type="button" onClick={() => setOn((x) => !x)}>
            Toggle
          </button>
          {on ? <FlowRuns /> : null}
        </>
      );
    }
    const { user } = await mountPane(<Toggle />, flowState(), { api: { runAction, flow } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Cancel flow run r2 for epic widgets#5" }));
    flow.mockResolvedValue(done);
    await user.click(within(screen.getByRole("group", { name: "Cancel flow run r2 for epic widgets#5?" })).getByRole("button", { name: "Cancel flow run r2 for epic widgets#5" }));
    await settle();
    expect(screen.getByRole("button", { name: "Retry removing the opt-in label for flow run r2 for epic widgets#5" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Toggle" }));
    await user.click(screen.getByRole("button", { name: "Toggle" }));
    await settle();
    expect(screen.getByRole("button", { name: "Retry removing the opt-in label for flow run r2 for epic widgets#5" })).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("the opt-in label is still on acme/widgets#4");
  });

  it("reports a failed action", async () => {
    const runAction = vi.fn(async () => {
      throw new Error("run is gone");
    });
    const { user } = await mountPane(<FlowRuns />, flowState(), { flow: runsView(), api: { runAction } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Pause flow run r2 for epic widgets#5" }));
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("Could not pause flow run r2 for epic widgets#5: run is gone");
  });
});

describe("Launch routing pane", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
    localStorage.clear();
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const routing: JsonValue = { mode: "pool", pool: "claude", strategy: "weighted", running: [{ instanceId: "claude-a", threads: 1 }], members: [{ instanceId: "claude-a" }] };
  const stats = usageStats({
    mode: "pool",
    pool: "claude",
    picks: 2,
    members: [{ instanceId: "claude-a", status: "ready", share: 1, picks: 2 }],
    series: { bucketMinutes: 60, buckets: [{ counts: { "claude-a": 2 } }] },
  });

  function Reveal() {
    const reveal = useRevealRouting();
    return (
      <button type="button" onClick={reveal}>
        Reveal
      </button>
    );
  }

  it("stays folded until shown, then reads usage for the picked window", async () => {
    const usage = vi.fn(async () => stats);
    const models = vi.fn(async () => ({ instanceLabels: { "claude-a": "Claude Max" } }));
    const { user } = await mountPane(
      <>
        <RoutingFold />
        <div id="pane-routing-body">
          <LaunchRouting />
        </div>
      </>,
      boardState({ routing }),
      { api: { usageStats: usage, models } },
    );
    await settle();
    expect(document.querySelector(".rp-pane")).toBeNull();
    const calls = usage.mock.calls.length;
    await user.click(screen.getByRole("button", { name: "Show launch routing" }));
    await settle();
    expect(usage).toHaveBeenCalledTimes(calls + 1);
    expect(usage).toHaveBeenLastCalledWith("24h");
    expect(screen.getByRole("list", { name: "Members" })).toHaveTextContent("Claude Max100%ready · 2 picks · 1 running");
    expect(screen.getByRole("img", { name: /2 picks in the last 24h in 1 bars of 1 h/ })).toBeInTheDocument();
    expect(screen.getByText("Claude Max 1")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "7d" }));
    await settle();
    expect(usage).toHaveBeenLastCalledWith("7d");
    expect(localStorage.getItem("t3board.routing.window")).toBe("7d");
    expect(screen.getByRole("button", { name: "7d" })).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "Hide launch routing" }));
    expect(document.querySelector(".rp-pane")).toBeNull();
  });

  it("offers a retry when usage cannot be read", async () => {
    const usage = vi.fn<BoardApi["usageStats"]>(async () => {
      throw new ApiError("http", "store locked", 500, null);
    });
    const { user } = await mountPane(
      <>
        <RoutingFold />
        <LaunchRouting />
      </>,
      boardState({ routing }),
      { api: { usageStats: usage } },
    );
    await user.click(screen.getByRole("button", { name: "Show launch routing" }));
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("Could not read launch routing: store locked");
    usage.mockResolvedValue(stats);
    await user.click(screen.getByRole("button", { name: "Retry" }));
    await settle();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByRole("list", { name: "Members" })).toBeInTheDocument();
  });

  it("drops the last window's data when a new window cannot be read", async () => {
    const usage = vi.fn<BoardApi["usageStats"]>(async () => stats);
    const { user } = await mountPane(
      <>
        <RoutingFold />
        <LaunchRouting />
      </>,
      boardState({ routing }),
      { api: { usageStats: usage } },
    );
    await user.click(screen.getByRole("button", { name: "Show launch routing" }));
    await settle();
    expect(screen.getByRole("list", { name: "Members" })).toBeInTheDocument();
    usage.mockRejectedValue(new ApiError("http", "store locked", 500, null));
    await user.click(screen.getByRole("button", { name: "7d" }));
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("Could not read launch routing: store locked");
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
    expect(screen.queryByRole("list", { name: "Members" })).toBeNull();
  });

  it("opens and focuses its heading when revealed from elsewhere", async () => {
    const { user } = await mountPane(
      <>
        <Reveal />
        <h2 id="pane-routing-title">Launch routing</h2>
        <RoutingFold />
        <LaunchRouting />
      </>,
      boardState({ routing }),
      { api: { usageStats: vi.fn(async () => stats) } },
    );
    await user.click(screen.getByRole("button", { name: "Reveal" }));
    await settle();
    expect(screen.getByRole("button", { name: "Hide launch routing" })).toHaveAttribute("aria-expanded", "true");
    expect(document.activeElement).toBe(screen.getByRole("heading", { name: "Launch routing" }));
    await user.click(screen.getByRole("button", { name: "Hide launch routing" }));
    await user.click(screen.getByRole("button", { name: "Show launch routing" }));
    await settle();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Hide launch routing" }));
  });
});
