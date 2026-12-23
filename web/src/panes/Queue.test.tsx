import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { StrictMode, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BoardApi } from "../api/board";
import { ApiError } from "../api/errors";
import type { FlowTicket } from "../api/generated/FlowTicket";
import type { FlowView } from "../api/generated/FlowView";
import type { RunChild } from "../api/generated/RunChild";
import type { RunTicket } from "../api/generated/RunTicket";
import type { RunView } from "../api/generated/RunView";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { boardState, card, flowView, usageStats } from "../test/fixtures";
import { at, blocked, capacity, issue, ref, run, wait } from "../test/flow";
import { mountPane, node, NOW, ticket } from "../test/tickets";
import { FLOW_OFF, FlowQueue, scopeLine, useFlowShown, useFlowSummary } from "./FlowQueue";
import { readyCount } from "./queue";
import { FlowRuns } from "./FlowRuns";
import { QueueLead } from "./QueueLead";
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
    queue: [
      issue(1, { priority: "high", unblockedBy: [ref(9)], wait: wait("offerNext", [at.issue(1)], { next: "the next flow pass offers it on a launch card while a slot stays free" }) }),
      issue(2, { wait: wait("offered", [at.card("c7")], { next: "a person answers launch card c7: it holds a free flow slot" }) }),
      issue(3, { repo: "acme/gizmo", label: "gizmo#3", url: "https://github.com/acme/gizmo/issues/3", wait: wait("queued", [at.card("c7"), at.issue(1)], { actor: "person", next: "a person answers launch card c7, which holds the free flow slots" }) }),
    ],
    blocked: [
      blocked(4, { blockers: [ref(5)], wait: wait("blocker", [at.issue(5)], { next: "widgets#5 closes" }) }),
      blocked(6, { external: true, wait: wait("external", [at.issue(6)], { next: "the outside work finishes, then a person removes the blocked: external label" }) }),
    ],
    skipped: [issue(7, { wait: wait("skipped", [at.issue(7)], { next: "its labels or blockers change, or a person launches it from Plan work" }) })],
    capacity: capacity({ offers: 1 }),
    graph: { nodes: [node(1, null, { ready: true, ticket: null }), node(4, null, { ticket: null }), node(5, null)], edges: [], warnings: [] },
    topBottleneck: { issueId: "acme/widgets#5", initiativeId: "", directCount: 1, directIssues: [], transitiveCount: 1, transitiveIssues: [], crossScopeIssues: [] },
    ...over,
  });
}

const flowState = (over: Parameters<typeof boardState>[0] = {}) => boardState({ flow: true, ...over });
const tk = (n: number, thread: string | null): FlowTicket => ({ ...ref(n), thread, link: thread ? `https://example.org/t/${n}` : null });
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

  it("lists ready, blocked and skipped issues with each wait, who acts and what to open", async () => {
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
    expect(document.querySelector(".fq-why")).toHaveTextContent("3 · 2 need you, 1 offered next");
    const slots = [...document.querySelectorAll('[data-col="ready"] [data-part="slot"]')].map((s) => s.textContent);
    expect(slots).toEqual(["Offered next", "Offered", "Queued"]);
    const first = document.querySelector<HTMLElement>('[data-key="acme/widgets#1"]')!;
    expect(first.querySelector(".fq-priority")).toHaveTextContent("High priority");
    expect(within(first).getByRole("link", { name: "#9" })).toHaveAttribute("href", "https://github.com/acme/widgets/issues/9");
    expect(first.querySelector('[data-part="wait"]')).toHaveTextContent("No action needed: the flow acts on its own · Moves on when the next flow pass offers it on a launch card while a slot stays free.");
    expect(within(first).queryByRole("group", { name: /^Act on/ })).toBeNull();
    const second = document.querySelector<HTMLElement>('[data-key="acme/widgets#2"]')!;
    expect(second.querySelector('[data-part="wait"]')).toHaveTextContent("You act · Waits until a person answers launch card c7: it holds a free flow slot.");
    expect(within(second).getByRole("button", { name: "Answer launch card c7 for widgets#2 in Needs you" })).toHaveAttribute("data-ask", "c7");
    const third = document.querySelector<HTMLElement>('[data-key="acme/gizmo#3"]')!;
    expect(within(third).getByRole("group", { name: "Act on gizmo#3" })).toHaveTextContent("Answer card c7Inspect widgets#1");
    const hot = document.querySelector<HTMLElement>('[data-key="acme/widgets#4"]')!;
    expect(hot).toHaveAttribute("data-hot");
    expect(hot).toHaveTextContent("No priority");
    const marked = [...document.querySelectorAll<HTMLElement>("[data-first]")].map((r) => [r.dataset.key, r.dataset.first, r.querySelector(".fq-first")?.textContent]);
    expect(marked).toEqual([["acme/widgets#2", "act", "Offered"]]);
    expect(hot).toHaveTextContent("Must close first");
    expect(within(hot).getByRole("button", { name: "Inspect acme/widgets#5" })).toHaveTextContent("Inspect widgets#5");
    expect(within(hot).getByRole("link", { name: "Open acme/widgets#5 on GitHub" })).toHaveAttribute("href", ref(5).url);
    expect(hot.querySelector('[data-part="wait"]')).toHaveTextContent("No action needed: other work has to finish · Waits until widgets#5 closes.");
    const ext = document.querySelector<HTMLElement>('[data-key="acme/widgets#6"]')!;
    expect(ext).toHaveTextContent("external");
    expect(ext.querySelector('[data-part="wait"]')).toHaveTextContent("You act · Waits until the outside work finishes, then a person removes the blocked: external label.");
    expect(within(ext).getByRole("link", { name: "Open acme/widgets#6 on GitHub" })).toHaveTextContent("Open #6");
    expect(document.querySelector('[data-key="acme/widgets#7"] [data-part="slot"]')).toHaveTextContent("Skipped");
    expect(document.querySelector('[data-part="capacity"]')).toHaveTextContent("1 of 2 flow slots free · launch: ask");
    expect(document.querySelector('[data-part="scope"]')).toHaveTextContent("3 ready issues in the flow queue, from every covered repository.");
    expect(screen.getByTestId("summary")).toHaveTextContent("shown 3 1 of 2 free");
  });

  it("shows the common release once, with its exact links, ahead of unrelated outside waits", async () => {
    const outside = [2, 4, 8].map((n) => blocked(n, {
      priority: n === 4 ? "high" : "low",
      external: true,
      wait: wait("external", [at.issue(n)], { next: "the outside work finishes, then a person removes the blocked: external label" }),
    }));
    const primary = [9, 10, 11].map((n) => blocked(n, {
      ...(n === 10 ? ref(n, "acme/gizmo") : {}),
      title: `Waiting issue ${n}`,
      blockers: [ref(5)],
      wait: wait("blocker", [at.issue(5)], { next: "widgets#5 closes" }),
    }));
    const flow = queueView({ blocked: [...outside, ...primary] });
    const { user, inspected } = await mountPane(<FlowQueue />, flowState(), { flow });
    const section = screen.getByRole("region", { name: "Waiting on other work" });
    const read = within(section);
    const main = section.querySelectorAll<HTMLElement>(":scope > .fq-list > .fq-row");
    expect([...main].map((row) => row.dataset.key)).toEqual(["acme/widgets#9", "acme/gizmo#10", "acme/widgets#11"]);
    for (const row of main) expect(row).toBeVisible();
    expect(read.getByRole("link", { name: "Open acme/widgets#5 on GitHub" })).toHaveAttribute("href", ref(5).url);
    const show = read.getByRole("button", { name: "Inspect acme/widgets#5" });
    expect(show).toHaveTextContent("acme/widgets#5");
    expect(section).toHaveTextContent("3 wait until widgets#5 closes.");
    expect(section).not.toHaveTextContent("All 3");
    await user.click(show);
    expect(inspected.at(-1)).toMatchObject({ key: "acme/widgets#5" });
    const summary = read.getByText(/3 waiting on outside work/);
    expect(summary).toHaveTextContent("1 high priority");
    const external = '[data-key="acme/widgets#4"]';
    expect(section.querySelector(external)).not.toBeVisible();
    await user.click(summary);
    expect(section.querySelector(external)).toBeVisible();
    expect(read.getByRole("link", { name: "Open acme/widgets#4 on GitHub" })).toHaveAttribute("href", ref(4).url);
  });

  it("keeps a distinct action on each outside issue if one also needs a person to open another target", async () => {
    const issues = [2, 4, 8].map((n) => blocked(n, {
      external: true,
      wait: wait("external", n === 4 ? [at.issue(n), at.issue(5)] : [at.issue(n)]),
    }));
    await mountPane(<FlowQueue />, flowState(), { flow: queueView({ blocked: [...issues, blocked(10)] }) });
    const ext = document.querySelector<HTMLElement>('[data-col="blocked"] [data-key="acme/widgets#4"]')!;
    expect(ext).toBeVisible();
    expect(within(ext).getByRole("button", { name: "Inspect acme/widgets#5" })).toBeVisible();
    expect(within(ext).getByRole("link", { name: "Open acme/widgets#4 on GitHub" })).toHaveAttribute("href", ref(4).url);
  });

  it("shows holding open PRs with number, URL, draft state and author", async () => {
    const draftPr = { repo: "acme/widgets", number: 77, url: "https://github.com/acme/widgets/pull/77", draft: true, author: "forker", title: "Draft fix from fork" };
    const readyPr = { repo: "acme/tools", number: 12, url: "https://github.com/acme/tools/pull/12", draft: false, author: "alice", title: "Cross-repo PR" };
    const held = blocked(9, {
      openPrs: [draftPr, readyPr],
      wait: wait("openPr", [at.pr(77, { draft: true, author: "forker", title: "Draft fix from fork" }), at.pr(12, { repo: "acme/tools", draft: false, author: "alice", title: "Cross-repo PR" })], {
        next: "open PR #77 (draft by @forker), acme/tools#12 (ready by @alice) are merged or closed",
      }),
    });
    await mountPane(<FlowQueue />, flowState(), { flow: queueView({ queue: [], blocked: [held], skipped: [] }) });
    await settle();
    const row = document.querySelector<HTMLElement>('[data-key="acme/widgets#9"]')!;
    expect(row.querySelector('[data-part="slot"]')).toHaveTextContent("Open PR");
    expect(row.querySelector('[data-part="why"]')).toHaveTextContent("open PR #77 (draft by @forker), PR acme/tools#12 (ready by @alice)");
    expect(row).toHaveTextContent("No priority");
    const pr77 = within(row.querySelector<HTMLElement>('[data-part="why"]')!).getByRole("link", { name: "PR #77" });
    expect(pr77).toHaveAttribute("href", "https://github.com/acme/widgets/pull/77");
    const pr12 = within(row.querySelector<HTMLElement>('[data-part="why"]')!).getByRole("link", { name: "PR acme/tools#12" });
    expect(pr12).toHaveAttribute("href", "https://github.com/acme/tools/pull/12");
    expect(within(row).getByRole("link", { name: "Open PR #77 (draft by @forker) on GitHub" })).toHaveAttribute("href", "https://github.com/acme/widgets/pull/77");
    expect(within(row).getByRole("link", { name: "Open PR acme/tools#12 (ready by @alice) on GitHub" })).toHaveAttribute("href", "https://github.com/acme/tools/pull/12");
  });

  it("says what holds a busy or capped queue and opens the setting that caps it", async () => {
    const flowFull = wait("flowFull", [at.setting("flow.maxTickets")], { next: "a flow ticket finishes or is paused: 2 of 2 flow slots are in use" });
    const capFull = wait("capFull", [at.setting("maxActiveWork")], { next: "a worker or ticket anywhere on the board finishes or is paused: the execution slots (maxActiveWork) are full" });
    const busy = capacity({ flow: { used: 2, cap: 2, free: 0 }, free: 0, heldBy: "flow" });
    await mountPane(<FlowQueue />, flowState(), { flow: queueView({ free: 0, queue: [issue(1, { wait: flowFull }), issue(2, { wait: capFull })], capacity: busy }) });
    await settle();
    const a = document.querySelector<HTMLElement>('[data-key="acme/widgets#1"]')!;
    expect(a.querySelector('[data-part="slot"]')).toHaveTextContent("Flow limit full");
    expect(a.querySelector('[data-part="wait"]')).toHaveTextContent("No action needed: other work has to finish · Waits until a flow ticket finishes or is paused: 2 of 2 flow slots are in use.");
    expect(a).toHaveTextContent("Flow ticket limit (flow.maxTickets) in Settings");
    const b = document.querySelector<HTMLElement>('[data-key="acme/widgets#2"]')!;
    expect(b.querySelector('[data-part="slot"]')).toHaveTextContent("Cap full");
    expect(b).toHaveTextContent("Execution slots (maxActiveWork) in Settings");
    expect(document.querySelector('[data-part="capacity"]')).toHaveTextContent("0 of 2 flow slots free · launch: ask");
    expect(document.querySelector('[data-part="capacity"]')).toHaveTextContent("The flow limit is full: 2 of 2 flow slots are in use, so the queue launches nothing until a flow ticket finishes, is paused or stays idle for 120 minutes.");
    const note = screen.getByText(/^The flow limit is full/);
    expect(note).not.toBeVisible();
    fireEvent.click(screen.getByText("Tickets and limits"));
    expect(note).toBeVisible();
  });

  it("lists the tickets in flow slots first, then the others with the reason each takes none", async () => {
    const reasons = ["idle", "watchesRun", "notInFlow", "pullRequest", "paused", "snoozed"] as const;
    const running = [
      ...reasons.map((uncounted, k) => ({ ...tk(20 + k, `th-${20 + k}`), uncounted }) as FlowTicket),
      tk(1, "th-1"),
      tk(2, null),
    ];
    await mountPane(<FlowQueue />, flowState(), { flow: queueView({ running }) });
    await settle();
    fireEvent.click(screen.getByText("Tickets and limits"));
    const said = (name: string) => within(screen.getByRole("list", { name })).getAllByRole("listitem").map((li) => li.textContent);
    expect(said("In flow slots")).toEqual(["acme/widgets#1", "acme/widgets#2"]);
    expect(said("Take no flow slot")).toEqual([
      "acme/widgets#20 idle past the limit",
      "acme/widgets#21 watching a run",
      "acme/widgets#22 not in the flow",
      "acme/widgets#23 for a pull request",
      "acme/widgets#24 paused",
      "acme/widgets#25 takes no slot",
    ]);
    expect(screen.getByRole("link", { name: "Open thread acme/widgets#20" })).toBeVisible();
  });

  it.each([
    [120, "Paused tickets, and tickets idle for 120 minutes, free theirs."],
    [0, "Paused tickets free theirs."],
  ])("explains which tickets give their slot back with an idle limit of %i", async (idleReleaseMinutes, says) => {
    await mountPane(<FlowQueue />, flowState(), { flow: queueView({ capacity: capacity({ idleReleaseMinutes }) }) });
    await settle();
    expect(document.querySelector(".fq-limit-data")).toHaveTextContent(says);
  });

  describe("with nothing queued", () => {
    const bare = (over: Partial<FlowView> = {}) => queueView({ queue: [], blocked: [], skipped: [], ...over });
    const stacked = (flow: FlowView, state: Parameters<typeof flowState>[0] = {}) =>
      mountPane(
        <div className="stack">
          <QueueLead />
          <FlowQueue />
          <button type="button">Graph</button>
        </div>,
        flowState(state),
        { flow },
      );
    const pane = () => document.querySelector<HTMLElement>(".fq-pane")!;
    const stack = () => document.querySelector<HTMLElement>(".stack")!;
    const read = async ({ store, api }: Awaited<ReturnType<typeof stacked>>, v: FlowView) => {
      vi.mocked(api.flow).mockResolvedValue(v);
      await act(() => store.refreshFlow({ force: true }));
    };

    it("folds to one line that says why, with the limits still a click away", async () => {
      await stacked(bare({ running: [tk(1, "th-1"), { ...tk(2, "th-2"), uncounted: "idle" }], runs: [run("r1", "active")] }));
      await settle();
      expect(pane()).toHaveAttribute("data-folded-empty");
      expect(pane()).toHaveTextContent("Nothing waitingMatching open issues join automatically.");
      expect(document.querySelector(".ql")).toHaveAttribute("data-empty-queue");
      expect(screen.getByRole("button", { name: "1 open run" })).toBeInTheDocument();
      fireEvent.click(screen.getByText("Tickets and limits"));
      expect(screen.getByRole("list", { name: "In flow slots" })).toHaveTextContent("acme/widgets#1");
      expect(screen.getByRole("list", { name: "Take no flow slot" })).toHaveTextContent("acme/widgets#2 idle past the limit");
    });

    it("stays folded while you use any part of the page, and offers what joined", async () => {
      const board = await stacked(bare());
      await settle();
      fireEvent.pointerEnter(stack());
      await read(board, queueView({ queue: [issue(9)], blocked: [], skipped: [] }));
      expect(pane()).toHaveAttribute("data-folded-empty");
      expect(document.querySelector(".fq-folded-say")).toHaveTextContent(/^Nothing was waiting$/);
      act(() => screen.getByRole("button", { name: "Show 1 new" }).focus());
      fireEvent.click(screen.getByRole("button", { name: "Show 1 new" }));
      expect(pane()).not.toHaveAttribute("data-folded-empty");
      expect(rows("ready")).toEqual(["acme/widgets#9"]);
      expect(document.activeElement?.closest(".fq-row")).toHaveAttribute("data-key", "acme/widgets#9");
    });

    it("keeps focus on Refresh when the first read folds the queue", async () => {
      let answer: (v: FlowView) => void = () => undefined;
      await mountPane(<div className="stack"><QueueLead /><FlowQueue /></div>, flowState(), { api: { flow: () => new Promise<FlowView>((ok) => { answer = ok; }) } });
      const refresh = () => screen.getByRole("button", { name: "Refresh the flow queue from GitHub" });
      act(() => refresh().focus());
      await act(async () => answer(bare()));
      expect(pane()).toHaveAttribute("data-folded-empty");
      expect(refresh()).toHaveFocus();
    });

    it("adds no button to the bar while a press on it is down", async () => {
      const board = await stacked(bare());
      await settle();
      const limits = document.querySelector(".fq-limits summary")!;
      fireEvent.pointerEnter(stack());
      fireEvent.pointerDown(limits);
      await read(board, queueView());
      expect(screen.queryByRole("button", { name: /^Show \d+ new$/ })).toBeNull();
      fireEvent.pointerUp(window);
      await settle();
      expect(screen.getByRole("button", { name: "Show 6 new" })).toBeInTheDocument();
    });

    it("changes no button in the bar while one of them is pressed", async () => {
      const board = await stacked(bare({ runs: [run("r1", "active")] }));
      await settle();
      fireEvent.pointerEnter(stack());
      const runs = screen.getByRole("button", { name: "1 open run" });
      fireEvent.pointerDown(runs);
      await read(board, queueView({ runs: [run("r1", "active")] }));
      await read(board, bare());
      expect(runs).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: /^Show \d+ new$/ })).toBeNull();
      fireEvent.pointerUp(window);
      await settle();
      expect(screen.queryByRole("button", { name: "1 open run" })).toBeNull();
    });

    it("keeps when the queue was read as it was while the bar is pressed", async () => {
      const board = await stacked(bare());
      await settle();
      const said = () => document.querySelector(".fq-fresh")!;
      const was = [said().textContent, said().className];
      fireEvent.pointerEnter(stack());
      fireEvent.pointerDown(screen.getByRole("button", { name: "Refresh the flow queue from GitHub" }));
      await read(board, bare({ stale: true }));
      expect([said().textContent, said().className]).toEqual(was);
      fireEvent.pointerUp(window);
      await settle();
      expect([said().textContent, said().className]).not.toEqual(was);
    });

    it("moves focus from the hidden Routing button to the one in the bar", async () => {
      let answer: (v: FlowView) => void = () => undefined;
      const routing = { mode: "pool", pool: "claude", strategy: "weighted", running: [], members: [{ instanceId: "claude-a" }] };
      await mountPane(<div className="stack"><QueueLead /><FlowQueue /></div>, flowState({ routing }), { api: { flow: () => new Promise<FlowView>((ok) => { answer = ok; }) } });
      act(() => document.querySelector<HTMLElement>(".ql-answer [data-act='routing']")!.focus());
      await act(async () => answer(bare()));
      expect(document.querySelector(".fq-folded-routing")).toHaveFocus();
    });

    it("describes the summary by the folded line, not by the outcome it hides", async () => {
      const board = await stacked(bare());
      await settle();
      act(() => screen.getByRole("button", { name: "Graph" }).focus());
      await read(board, queueView({ queue: [issue(9)], blocked: [], skipped: [] }));
      const summary = screen.getByRole("region", { name: "Flow slots" });
      expect(summary).toHaveAccessibleDescription("Nothing was waiting");
    });

    it("keeps a docked queue open while its rows are in use", async () => {
      const board = await mountPane(<div data-pane="flow"><FlowQueue /></div>, flowState(), { flow: queueView() });
      await settle();
      act(() => document.querySelector<HTMLElement>(".fq-row .fq-t")!.focus());
      await read(board, bare());
      expect(pane()).not.toHaveAttribute("data-folded-empty");
      expect(document.activeElement?.closest(".fq-row")).not.toBeNull();
      act(() => (document.activeElement as HTMLElement).blur());
      await settle();
      await settle();
      expect(pane()).toHaveAttribute("data-folded-empty");
    });

    it("keeps the way to Launch routing while folded", async () => {
      await stacked(bare(), { routing: { mode: "pool", pool: "claude", strategy: "weighted", running: [], members: [{ instanceId: "claude-a" }] } });
      await settle();
      expect(within(pane()).getByRole("button", { name: "Routing: go to Launch routing" })).toBeInTheDocument();
    });

    it("unfolds on its own once the page is left, and folds again only then", async () => {
      const board = await stacked(bare());
      await settle();
      fireEvent.pointerEnter(stack());
      await read(board, queueView({ queue: [issue(9)], blocked: [], skipped: [] }));
      fireEvent.pointerLeave(stack());
      await settle();
      expect(rows("ready")).toEqual(["acme/widgets#9"]);
      fireEvent.pointerEnter(stack());
      await read(board, bare());
      expect(pane()).not.toHaveAttribute("data-folded-empty");
      fireEvent.pointerLeave(stack());
      await settle();
      expect(pane()).toHaveAttribute("data-folded-empty");
    });

    it("never calls a queue empty from a stale read", async () => {
      await stacked(bare({ stale: true }));
      await settle();
      expect(pane()).not.toHaveAttribute("data-folded-empty");
      expect(pane()).toHaveTextContent("Nothing was ready at the last read.");
      expect(document.querySelector("#ql-line")).toHaveTextContent("Queue unconfirmed. It was empty at the last read.");
      expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
    });

    describe("on a board without a flow", () => {
      const graph = (over: Partial<FlowView["graph"]> = {}) => ({ nodes: [], edges: [], warnings: [], ...over });
      const off = (v: Partial<FlowView["graph"]>, state: Parameters<typeof boardState>[0] = {}) =>
        mountPane(<QueueLead />, boardState({ flow: false, tree: [], ...state }), { flow: bare({ enabled: false, graph: graph(v) }) });
      const virgin = () => document.querySelector(".ql")!.hasAttribute("data-virgin");

      it("shows only how to begin while the board is new", async () => {
        await off({});
        await settle();
        expect(virgin()).toBe(true);
      });

      it.each([
        ["the graph has a warning", { warnings: [{ kind: "read", message: "GitHub read failed", nodes: [] }] }, {}],
        ["DAG triage waits for you", {}, { flowTriage: { id: "t1", changes: [] } }],
      ])("keeps the graph while %s", async (_why, v, state) => {
        await off(v, state);
        await settle();
        expect(virgin()).toBe(false);
      });

      it("keeps the graph after its last issue leaves", async () => {
        const board = await off({ nodes: [node(1, null)] });
        await settle();
        await read(board, bare({ enabled: false, graph: graph() }));
        expect(virgin()).toBe(false);
      });
    });
  });

  it("opens a setting target in Settings at its field", async () => {
    const { SettingsProvider, useSettings } = await import("../settings/SettingsProvider");
    const shown: unknown[] = [];
    function Spy() {
      const s = useSettings();
      if (s.open) shown.push(s.section);
      return <dialog id="settings-dlg" open={s.open}><details><summary>Options</summary></details></dialog>;
    }
    const capped = wait("manual", [at.setting("flow.launch")], { next: "a person launches it from Plan work: flow.launch is off, so nothing starts on its own" });
    const { user } = await mountPane(
      <SettingsProvider loopback>
        <Spy />
        <FlowQueue />
      </SettingsProvider>,
      flowState(),
      { flow: queueView({ launch: "off", queue: [issue(1, { wait: capped })] }) },
    );
    await settle();
    const row = document.querySelector<HTMLElement>('[data-key="acme/widgets#1"]')!;
    expect(row.querySelector('[data-part="wait"]')).toHaveTextContent("You act · Waits until a person launches it from Plan work: flow.launch is off, so nothing starts on its own.");
    await user.click(within(row).getByRole("button", { name: "Open the Launch mode setting, flow.launch" }));
    expect(shown.at(-1)).toBe("flow");
    const late = document.createElement("input");
    late.dataset.uid = "flow|enum|flow.launch";
    const group = document.querySelector<HTMLDetailsElement>("#settings-dlg details")!;
    setTimeout(() => group.append(late), 2300);
    await waitFor(() => expect(late).toHaveFocus(), { timeout: 4000 });
    expect(group.open).toBe(true);
    expect(document.querySelector('[data-part="capacity"]')).toHaveTextContent("Nothing starts on its own: launch issues from Plan work.");
  });

  it("keeps references repository-qualified when two repositories share a number", async () => {
    const twin = (repo: string) => ({ repo, label: `${repo.split("/")[1]}#7`, url: `https://github.com/${repo}/issues/7` });
    const queue = [
      issue(7, { ...twin("acme/widgets"), wait: wait("starts", [at.issue(7)], { next: "the next flow pass launches it while a slot stays free" }) }),
      issue(7, { ...twin("acme/gizmo"), wait: wait("queued", [at.issue(7)], { next: "the issues picked ahead of it take the free slots" }) }),
      issue(7, { ...twin("other/widgets"), wait: wait("queued", [at.issue(7), at.issue(7, "acme/gizmo")], { next: "the issues picked ahead of it take the free slots" }) }),
    ];
    const graph = { nodes: [node(7, null, { ready: true })], edges: [], warnings: [] };
    const { user, inspected } = await mountPane(<FlowQueue />, flowState(), { flow: queueView({ queue, blocked: [], skipped: [], graph }) });
    await settle();
    expect(rows("ready")).toEqual(["acme/widgets#7", "acme/gizmo#7", "other/widgets#7"]);
    const gizmo = document.querySelector<HTMLElement>('[data-key="acme/gizmo#7"]')!;
    expect(within(gizmo).getByRole("group", { name: "Act on gizmo#7" })).toHaveTextContent("Inspect widgets#7");
    const other = document.querySelector<HTMLElement>('[data-key="other/widgets#7"]')!;
    expect(within(other).getByRole("group", { name: "Act on widgets#7" })).toHaveTextContent("Inspect acme/widgets#7Open gizmo#7");
    expect(within(other).getByRole("link", { name: "Open acme/gizmo#7 on GitHub" })).toHaveAttribute("href", "https://github.com/acme/gizmo/issues/7");
    await user.click(within(gizmo).getByRole("button", { name: "Inspect acme/widgets#7" }));
    expect(inspected).toEqual([{ kind: "issue", key: "acme/widgets#7" }]);
  });

  it("shows advisory edges apart from the hold, and a launch card that is gone", async () => {
    const held = wait("offered", [at.card("c9")], { next: "a person answers launch card c9: it holds a free flow slot", advisory: [at.issue(8, "acme/gizmo")] });
    await mountPane(<FlowQueue />, flowState(), { flow: queueView({ queue: [issue(1, { wait: held })] }) });
    await settle();
    const row = document.querySelector<HTMLElement>('[data-key="acme/widgets#1"]')!;
    expect(row.querySelector('[data-part="advisory"]')).toHaveTextContent("Advisory, holds nothing: gizmo#8");
    expect(row.querySelector('[data-part="next"]')).not.toHaveTextContent("gizmo#8");
    expect(row).toHaveTextContent("launch card c9, no longer open");
  });

  it("labels the filtered scope apart from the queue the tab counts", async () => {
    const { store } = await mountPane(
      <>
        <Summary />
        <FlowQueue />
      </>,
      flowState(),
      { flow: queueView() },
    );
    await settle();
    expect(readyCount(store.getState().flow.data)).toBe(3);
    expect(document.querySelector('[data-part="scope"]')).toHaveTextContent("3 ready issues in the flow queue, from every covered repository.");
    expect(scopeLine(queueView(), true, 1)).toBe("Filtered: 1 of 3 ready issues in the flow queue match. The Queue tab counts all 3.");
  });

  it("inspects a ready issue it can find in the graph", async () => {
    const { user, inspected } = await mountPane(<FlowQueue />, flowState(), { flow: queueView() });
    await settle();
    await user.click(screen.getByRole("button", { name: "Inspect widgets#1: Issue 1" }));
    expect(inspected).toEqual([{ kind: "issue", key: "acme/widgets#1" }]);
    expect(within(document.querySelector<HTMLElement>('[data-key="acme/widgets#2"]')!).queryByRole("button", { name: /^Inspect/ })).toBeNull();
  });

  it("inspects the ticket when a queued issue has one on the board", async () => {
    const graph = { nodes: [node(1, null, { ready: true }), node(4, null, { ticket: null }), node(5, null)], edges: [], warnings: [] };
    const { user, inspected } = await mountPane(<FlowQueue />, flowState({ tree: [ticket(1)] }), { flow: queueView({ graph }) });
    await settle();
    await user.click(screen.getByRole("button", { name: "Inspect widgets#1: Issue 1" }));
    fireEvent.contextMenu(document.querySelector<HTMLElement>('[data-key="acme/widgets#1"]')!);
    await user.click(screen.getByRole("menuitem", { name: "Inspect widgets#1" }));
    await user.click(screen.getByRole("button", { name: "Inspect widgets#4: Issue 4" }));
    expect(inspected).toEqual([
      { kind: "ticket", key: "th-1", worker: null },
      { kind: "ticket", key: "th-1", worker: null },
      { kind: "issue", key: "acme/widgets#4" },
    ]);
  });

  it("folds the blocked and skipped columns", async () => {
    const { user } = await mountPane(<FlowQueue />, flowState(), { flow: queueView() });
    await settle();
    const fold = screen.getByRole("button", { name: /Waiting on other work/ });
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
    expect(flow.mock.calls[0]?.[1]).toBeFalsy();
    expect(flow.mock.calls[1]?.[1]).toBe(true);
    expect(screen.getByRole("alert")).toHaveTextContent("Could not read the flow queue: GitHub said no");
    expect(rows("ready")).toHaveLength(3);
    await user.click(within(screen.getByRole("alert")).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Refresh the flow queue from GitHub" }));
  });

  it("replaces a pending read when Refresh is clicked", async () => {
    let late: (v: FlowView) => void = () => {};
    const flow = vi.fn<BoardApi["flow"]>().mockImplementationOnce(() => new Promise<FlowView>((r) => (late = r))).mockResolvedValue(queueView());
    const { user } = await mountPane(<FlowQueue />, flowState(), { api: { flow } });
    const button = screen.getByRole("button", { name: "Refresh the flow queue from GitHub" });
    expect(button).toHaveAttribute("aria-busy", "true");
    await user.click(button);
    expect(flow).toHaveBeenCalledTimes(2);
    expect(flow.mock.calls[0]?.[0]?.signal?.aborted).toBe(true);
    expect(flow.mock.calls[1]?.[1]).toBe(true);
    late(queueView());
    await settle();
    expect(button).not.toHaveAttribute("aria-busy");
  });

  it("warns when the queue is a stale read and claims no slot from it", async () => {
    await mountPane(
      <>
        <Summary />
        <FlowQueue />
      </>,
      flowState(),
      { flow: queueView({ stale: true, syncedAt: "2026-12-16T10:02:00Z" }) },
    );
    await settle();
    expect(screen.getByTestId("summary")).toHaveTextContent(/^shown 3 Last read \d{2}:\d{2}$/);
    expect(screen.getByRole("alert")).toHaveTextContent("GitHub read failed. Showing the last queue.");
    expect(document.querySelector(".fq-pane")).toHaveAttribute("data-read", "stale");
    expect(document.querySelector('[data-part="fresh"]')).toHaveTextContent(/^Last read \d{2}:\d{2}\.$/);
    expect(rows("ready")).toHaveLength(3);
    expect(document.querySelectorAll('[data-col="ready"] [data-part="slot"]')).toHaveLength(0);
    expect(document.querySelector("#fq-ready-h")).toHaveTextContent("3 · Wait reasons unknown");
    expect(screen.queryByText("Wait reason unknown.")).not.toBeInTheDocument();
  });

  it("keeps the Ready column while the first read runs, then names a failed read", async () => {
    let fail: (e: unknown) => void = () => {};
    const flow = vi
      .fn<BoardApi["flow"]>()
      .mockImplementationOnce(() => new Promise<FlowView>((_, reject) => (fail = reject)))
      .mockResolvedValue(queueView({ syncedAt: "2026-12-16T10:02:00Z" }));
    const { user } = await mountPane(
      <>
        <Summary />
        <FlowQueue />
      </>,
      flowState(),
      { api: { flow } },
    );
    const pane = () => document.querySelector(".fq-pane");
    const fresh = () => document.querySelector('[data-part="fresh"]');
    expect(pane()).toHaveAttribute("data-read", "first");
    expect(pane()).toHaveAttribute("aria-busy", "true");
    expect(fresh()).toHaveTextContent("Reading the flow queue.");
    expect(document.querySelector('[data-col="ready"]')).toHaveTextContent("Readyreading");
    expect(document.querySelectorAll('[data-col="ready"] [aria-hidden="true"] .fq-ph-row')).toHaveLength(3);
    expect(screen.getByTestId("summary")).toHaveTextContent("shown - Reading");

    await act(async () => fail(new ApiError("http", "GitHub said no", 502, null)));
    await settle();
    expect(pane()).toHaveAttribute("data-read", "failed");
    expect(pane()).not.toHaveAttribute("aria-busy");
    expect(fresh()).toHaveTextContent("Not read yet.");
    expect(screen.getByRole("alert")).toHaveTextContent("Could not read the flow queue: GitHub said no");
    expect(document.querySelector('[data-col="ready"]')).toHaveTextContent("Unknown until the flow queue is read.");
    expect(screen.getByTestId("summary")).toHaveTextContent("shown - Unread");

    await user.click(screen.getByRole("button", { name: "Refresh the flow queue from GitHub" }));
    await settle();
    expect(pane()).toHaveAttribute("data-read", "ready");
    expect(rows("ready")).toHaveLength(3);
    expect(fresh()).toHaveTextContent(/^Read at \d{2}:\d{2}\.$/);
  });

  it("suppresses redundant unknown wait text on blocked rows that already show their blocker", async () => {
    const noWait = blocked(12, { blockers: [ref(5)], wait: undefined });
    await mountPane(<FlowQueue />, flowState(), { flow: queueView({ queue: [], blocked: [noWait], skipped: [] }) });
    await settle();
    const row = document.querySelector<HTMLElement>('[data-key="acme/widgets#12"]')!;
    expect(row).toHaveTextContent("blocked by #5");
    expect(row).not.toHaveTextContent("Wait reason unknown.");
  });

  it("leaves DAG triage to the graph pane", async () => {
    await mountPane(<FlowQueue />, flowState(), { flow: queueView() });
    await settle();
    expect(screen.queryByRole("button", { name: "Triage DAG" })).toBeNull();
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
          progress: { total: 4, running: 1, blocked: 0, ready: 1, waiting: 1, skipped: 0, stalled: 0, done: 1 },
          members: [{ id: "acme/widgets#4", repo: "acme/widgets", number: 4, label: "widgets#4", url: "https://github.com/acme/widgets/issues/4", title: "Four", status: "running", why: "ticket open" }],
        }),
      ],
      graph: { nodes: [node(5, null)], edges: [], warnings: [] },
    });

  const member = (n: number, status: string, over: Record<string, unknown> = {}) => ({
    id: `acme/widgets#${n}`,
    repo: "acme/widgets",
    number: n,
    label: `widgets#${n}`,
    url: `https://github.com/acme/widgets/issues/${n}`,
    title: `Issue ${n}`,
    status,
    why: "",
    ...over,
  });
  const ids = (list: HTMLElement) => [...list.querySelectorAll<HTMLElement>(".run-row")].map((r) => r.dataset.run);

  it("lists open runs first with their progress and folds finished runs into History", async () => {
    const { user } = await mountPane(<FlowRuns />, flowState(), { flow: runsView() });
    await settle();
    const open = screen.getByRole("list", { name: "Open flow runs" });
    expect(ids(open)).toEqual(["r2"]);
    const r2 = open.querySelector<HTMLElement>('[data-run="r2"]')!;
    expect(r2).toHaveTextContent("Epic widgets#5 Issue 5");
    expect(within(r2).getByRole("img")).toHaveAccessibleName("1 of 4 done · 1 running · 1 ready · 1 waiting");
    expect(r2).toHaveTextContent("r2 · 2 slots");
    expect(r2.querySelector('[data-part="next"]')).toHaveTextContent("Next widgets#4 finishes.");
    expect(r2.querySelector('[data-part="need"]')).toBeNull();
    expect(screen.queryByRole("list", { name: "Finished flow runs" })).toBeNull();
    const fold = screen.getByRole("button", { name: /History/ });
    expect(fold).toHaveAttribute("aria-expanded", "false");
    expect(fold).toHaveTextContent("1 finished");
    await user.click(fold);
    expect(ids(screen.getByRole("list", { name: "Finished flow runs" }))).toEqual(["r1"]);
    expect(open.compareDocumentPosition(screen.getByRole("list", { name: "Finished flow runs" })) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("says what a paused or stuck run needs", async () => {
    const flow = flowView({
      runs: [
        run("p", "paused", { members: [member(1, "ready")] }),
        run("b", "active", {
          slots: 2,
          progress: { total: 3, running: 0, blocked: 1, ready: 0, waiting: 0, skipped: 0, stalled: 1, done: 1 },
          members: [member(2, "running"), member(3, "stalled"), member(4, "done")],
        }),
      ],
    });
    await mountPane(<FlowRuns />, flowState(), { flow });
    await settle();
    const p = document.querySelector<HTMLElement>('[data-run="p"]')!;
    expect(p.querySelector('[data-part="next"]')).toBeNull();
    expect(p.querySelector('[data-part="need"]')).toHaveTextContent("Resume to launch more.");
    expect(within(p).getByRole("button", { name: "Resume flow run p for lane a" })).toBeInTheDocument();
    const b = document.querySelector<HTMLElement>('[data-run="b"]')!;
    expect(b.querySelector('[data-part="need"]')).toHaveTextContent("Answer for widgets#2. Ticket closed. widgets#3 still open. Relaunch or close.");
  });

  it("tells apart two epics with the same short name in different repositories", async () => {
    const flow = flowView({
      runs: [run("e1", "active", { target: { kind: "epic", epic: "acme/widgets#5" } }), run("e2", "active", { target: { kind: "epic", epic: "beta/widgets#5" } })],
      graph: { nodes: [node(5, null), { ...node(5, null), id: "beta/widgets#5", repo: "beta/widgets", url: "https://github.com/beta/widgets/issues/5" }], edges: [], warnings: [] },
    });
    await mountPane(<FlowRuns />, flowState(), { flow });
    await settle();
    expect(screen.getByRole("button", { name: "Pause flow run e1 for epic acme/widgets#5" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Pause flow run e2 for epic beta/widgets#5" })).toBeInTheDocument();
    expect(document.querySelector('[data-run="e2"] .run-t')).toHaveTextContent("Epic beta/widgets#5");
  });

  it("keeps a run selected with its issues open when it finishes", async () => {
    const view = runsView();
    const flow = vi.fn(async () => view);
    const { user, store } = await mountPane(<FlowRuns />, flowState(), { api: { flow } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Show the issues of flow run r2 for epic widgets#5" }));
    const hide = screen.getByRole("button", { name: "Hide the issues of flow run r2 for epic widgets#5" });
    expect(document.activeElement).toBe(hide);
    flow.mockResolvedValue({ ...view, runs: view.runs?.map((r) => (r.id === "r2" ? { ...r, state: "done" as const } : r)) });
    await act(() => store.refreshFlow({ force: true }));
    await settle();
    expect(screen.queryByRole("list", { name: "Open flow runs" })).toBeNull();
    const done = screen.getByRole("list", { name: "Finished flow runs" });
    expect(ids(done)).toEqual(["r2", "r1"]);
    expect(screen.getByRole("button", { name: /History/ })).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("list", { name: "Issues of flow run r2 for epic widgets#5" })).toBeInTheDocument();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Hide the issues of flow run r2 for epic widgets#5" }));
    expect(screen.getByRole("status")).toHaveTextContent("Flow run r2 for epic widgets#5 is done and moved to History.");
  });

  it("lists pending label cleanup in History and offers a retry", async () => {
    const flow = flowView({
      runs: [run("c", "cancelled", { members: [member(1, "waiting"), member(2, "waiting")], held: ["acme/widgets#2"] }), run("d", "done")],
    });
    const runAction = vi.fn(async () => ({ optOut: [] }));
    const { user } = await mountPane(<FlowRuns />, flowState(), { flow, api: { runAction } });
    await settle();
    expect(screen.getByText("No run is open.")).toBeInTheDocument();
    const fold = screen.getByRole("button", { name: /History/ });
    expect(fold).toHaveTextContent("2 finished, 1 with label cleanup pending");
    await user.click(fold);
    const c = document.querySelector<HTMLElement>('[data-run="c"]')!;
    expect(c.querySelector('[data-part="cleanup"]')).toHaveTextContent("The opt-in label is still on widgets#2, so it stays out of the picks.");
    await user.click(within(c).getByRole("button", { name: "Retry removing the opt-in label for flow run c for lane a" }));
    await settle();
    expect(runAction).toHaveBeenCalledWith("c", "cancel");
    expect(document.querySelector('[data-run="d"]')!.querySelector('[data-act="cancel"]')).toBeNull();
  });

  it("marks a member whose ticket closed on an open issue as stalled", async () => {
    const why = "Its ticket closed while the issue is still open";
    const flow = flowView({
      runs: [
        run("r3", "active", {
          target: { kind: "lane", lane: "a" },
          progress: { total: 2, running: 0, blocked: 0, ready: 0, waiting: 1, skipped: 0, stalled: 1, done: 0 },
          members: [
            { id: "acme/widgets#4", repo: "acme/widgets", number: 4, label: "widgets#4", url: "https://github.com/acme/widgets/issues/4", title: "Four", status: "stalled", why },
            { id: "acme/widgets#6", repo: "acme/widgets", number: 6, label: "widgets#6", url: "https://github.com/acme/widgets/issues/6", title: "Six", status: "waiting", on: ["widgets#4"], why: "Waits on widgets#4" },
          ],
        }),
      ],
    });
    const { user } = await mountPane(<FlowRuns />, flowState(), { flow });
    await settle();
    const row = screen.getByRole("list", { name: "Open flow runs" }).querySelector<HTMLElement>('[data-run="r3"]')!;
    expect(within(row).getByRole("img")).toHaveAccessibleName("0 of 2 done · 0 running · 1 stalled · 0 ready · 1 waiting");
    expect(row.querySelector(".run-bar .b-stalled")).toHaveStyle({ width: "50.0%" });
    await user.click(screen.getByRole("button", { name: "Show the issues of flow run r3 for lane a" }));
    const stalled = screen.getByRole("list", { name: "Issues of flow run r3 for lane a" }).querySelector<HTMLElement>('[data-issue="acme/widgets#4"]')!;
    expect(stalled).toHaveAttribute("data-status", "stalled");
    expect(stalled.querySelector('[data-mark="need"]')).toHaveTextContent("stalled");
    expect(stalled).toHaveTextContent(why);
  });

  it("says why each member waits and links the existing decision, issue, ticket or Resume", async () => {
    const tk = (n: number, thread: string) => ({ ...ref(n), thread, link: `https://t3.example/thread/${thread}` });
    const flow = flowView({
      running: [tk(4, "th-4"), tk(5, "th-5")],
      blocked: [blocked(6, { blockers: [ref(4)] })],
      queue: [issue(1, { wait: wait("runSlot", [at.run("a")], { next: "one of the run's tickets finishes: run a uses 2 of its 2 slots" }) })],
      runs: [
        run("a", "active", {
          slots: 2,
          progress: { total: 5, running: 1, blocked: 1, ready: 1, waiting: 1, skipped: 0, stalled: 1, done: 0 },
          members: [member(4, "running"), member(5, "running"), member(1, "ready"), member(6, "waiting", { on: ["widgets#4"] }), member(7, "stalled")],
        }),
        run("p", "paused", { members: [member(2, "ready")] }),
      ],
    });
    const cards = [card({ id: "b7", ticket: "th-4", label: "widgets#4" }), card({ id: "o3", kind: "report", ticket: null, label: "widgets#7", openIssue: { issue: "acme/widgets#7", ticket: "th-7" } })];
    const runAction = vi.fn(async () => ({}));
    const { user } = await mountPane(<FlowRuns />, flowState({ cards }), { flow, api: { runAction } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Show the issues of flow run a for lane a" }));
    const list = screen.getByRole("list", { name: "Issues of flow run a for lane a" });
    const row = (n: number) => list.querySelector<HTMLElement>(`[data-issue="acme/widgets#${n}"]`)!;
    const line = (el: HTMLElement) => el.querySelector<HTMLElement>(".run-wait");

    expect(row(4)).toHaveAttribute("data-wait", "person");
    expect(row(4).querySelector('[data-mark="need"]')).toHaveTextContent("needs you");
    expect(line(row(4))).toHaveTextContent("Needs you Its ticket waits on you: View decision b7");
    expect(within(row(4)).getByRole("button", { name: "View the decision for widgets#4 in Needs you" })).toHaveAttribute("data-ask", "b7");
    expect(row(5)).not.toHaveAttribute("data-wait");

    expect(row(1)).toHaveAttribute("data-wait", "slot");
    expect(line(row(1))).toHaveTextContent("Slot Waits until one of the run's tickets finishes: run a uses 2 of its 2 slots. Running now: widgets#4 and widgets#5.");
    expect(within(line(row(1))!).getByRole("link", { name: "Open the ticket for widgets#4" })).toHaveAttribute("href", "https://t3.example/thread/th-4");

    expect(row(6)).toHaveAttribute("data-wait", "dependency");
    expect(line(row(6))).toHaveTextContent("Held Waits on widgets#4.");
    expect(within(line(row(6))!).getByRole("link")).toHaveAttribute("href", "https://github.com/acme/widgets/issues/4");

    expect(row(7)).toHaveAttribute("data-wait", "stalled");
    expect(within(row(7)).getByRole("button", { name: "View the report for widgets#7 in Needs you" })).toHaveAttribute("data-ask", "o3");

    await user.click(screen.getByRole("button", { name: "Show the issues of flow run p for lane a" }));
    const paused = screen.getByRole("list", { name: "Issues of flow run p for lane a" }).querySelector<HTMLElement>('[data-issue="acme/widgets#2"]')!;
    expect(paused).toHaveAttribute("data-wait", "paused");
    expect(paused.querySelector('[data-mark="pause"]')).toHaveTextContent("paused");
    await user.click(within(paused).getByRole("button", { name: "Go to Resume for flow run p for lane a" }));
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Resume flow run p for lane a" }));
    expect(runAction).not.toHaveBeenCalled();
    for (const li of document.querySelectorAll<HTMLElement>(".run-mem li")) {
      for (const b of li.querySelectorAll<HTMLElement>("button")) expect(b.dataset.ask ?? b.dataset.act).toMatch(/^(b7|o3|go-resume)$/);
    }
  });

  const jira = (key: string) => `https://jira.acme.example/browse/${key}`;
  const child = (key: string, status: string, over: Partial<RunChild> = {}): RunChild => ({ site: "jira.acme.example", key, url: jira(key), title: `Ticket ${key}`, status, why: "", ...over });
  const tix = (key: string, over: Partial<RunTicket> = {}): RunTicket => ({ label: key, thread: `th-${key}`, link: `https://t3.example/thread/th-${key}`, status: "running", ...over });
  const mapRun = (state: RunView["state"], children: RunChild[], watchers: RunTicket[] = [tix("PROJ-1", { status: "waiting", blocked: true })]) =>
    run("run-7", state, {
      target: { kind: "map", site: "jira.acme.example", key: "PROJ-1" },
      slots: 2,
      progress: { total: 5, running: 1, blocked: 1, ready: 1, waiting: 1, skipped: 1, stalled: 0, done: 0 },
      map: { url: jira("PROJ-1"), title: "Checkout revamp", watchers, children },
    });
  const mapChildren = () => [
    child("PROJ-2", "running", { why: "A ticket is running", ticket: tix("PROJ-2", { blocked: true }) }),
    child("PROJ-3", "running", { why: "A ticket is running", ticket: tix("PROJ-3") }),
    child("PROJ-4", "start", { why: "Launches at the next pick" }),
    child("PROJ-5", "waiting", { on: ["PROJ-2"], why: "Waits on PROJ-2" }),
    child("PROJ-6", "skipped", { reason: "unapproved", why: "Not among the children PROJ-1's run approved" }),
  ];

  it("shows a Jira map run's watcher with its decision and each child with its reason, ticket and Jira link", async () => {
    const cards = [card({ id: "g1", ticket: "th-PROJ-1", label: "PROJ-1" }), card({ id: "b2", kind: "blocker", ticket: "th-PROJ-2", label: "PROJ-2" })];
    const runAction = vi.fn(async () => ({}));
    const { user } = await mountPane(<FlowRuns />, flowState({ cards }), { flow: flowView({ runs: [mapRun("active", mapChildren())] }), api: { runAction } });
    await settle();
    const row = document.querySelector<HTMLElement>('[data-run="run-7"]')!;
    expect(row.querySelector(".run-t")).toHaveTextContent("Jira map PROJ-1 Checkout revamp");
    expect(within(row).getByRole("link", { name: "Open PROJ-1 in Jira" })).toHaveAttribute("href", jira("PROJ-1"));
    expect(within(row).getByRole("img")).toHaveAccessibleName("0 of 5 done · 1 running · 1 blocked · 1 ready · 1 waiting · 1 skipped");
    const watcher = row.querySelector<HTMLElement>('[data-part="watcher"]')!;
    expect(watcher).toHaveTextContent("Watcher PROJ-1 waiting waits on you: View decision g1");
    expect(within(watcher).getByRole("link", { name: "Open the ticket for PROJ-1" })).toHaveAttribute("href", "https://t3.example/thread/th-PROJ-1");
    expect(within(watcher).getByRole("button", { name: "View the decision for PROJ-1 in Needs you" })).toHaveAttribute("data-ask", "g1");
    expect(row.querySelector('[data-part="next"]')).toHaveTextContent("Next PROJ-4 launches.");
    expect(row.querySelector('[data-part="need"]')).toHaveTextContent("Answer for 1 ticket.");

    await user.click(within(row).getByRole("button", { name: "Show the children of flow run run-7 for Jira map PROJ-1" }));
    const list = screen.getByRole("list", { name: "Children of flow run run-7 for Jira map PROJ-1" });
    const kid = (k: string) => list.querySelector<HTMLElement>(`[data-issue="jira.acme.example/${k}"]`)!;
    expect([...list.querySelectorAll("li")].map((li) => li.getAttribute("data-status"))).toEqual(["running", "running", "start", "waiting", "skipped"]);
    expect(within(kid("PROJ-2")).getByRole("link", { name: "Open PROJ-2 in Jira" })).toHaveAttribute("href", jira("PROJ-2"));
    expect(kid("PROJ-2")).toHaveAttribute("data-wait", "person");
    expect(kid("PROJ-2").querySelector(".run-wait")).toHaveTextContent("Needs you Its ticket waits on you: View blocker b2");
    expect(within(kid("PROJ-3")).getByRole("link", { name: "Open the ticket for PROJ-3" })).toHaveAttribute("href", "https://t3.example/thread/th-PROJ-3");
    expect(kid("PROJ-3").querySelector(".why")).toHaveTextContent("A ticket is running");
    expect(kid("PROJ-4").querySelector(".why")).toHaveTextContent("Launches at the next pick");
    expect(kid("PROJ-5").querySelector(".why")).toHaveTextContent("Waits on PROJ-2");
    expect(kid("PROJ-6")).toHaveAttribute("data-reason", "unapproved");
    expect(kid("PROJ-6").querySelector(".why")).toHaveTextContent("Not among the children PROJ-1's run approved");

    await user.click(within(row).getByRole("button", { name: "Pause flow run run-7 for Jira map PROJ-1" }));
    await settle();
    expect(runAction).toHaveBeenCalledWith("run-7", "pause");
  });

  it("shows the open decision on a skipped Jira child's ticket beside the reason the run leaves it out", async () => {
    const cards = [card({ id: "g4", ticket: "th-PROJ-6", label: "PROJ-6" })];
    const skipped = child("PROJ-6", "skipped", { reason: "unapproved", why: "A ticket is running for it, but the run has not approved it", ticket: tix("PROJ-6", { blocked: true }) });
    const { user } = await mountPane(<FlowRuns />, flowState({ cards }), { flow: flowView({ runs: [mapRun("active", [skipped], [])] }) });
    await settle();
    const row = document.querySelector<HTMLElement>('[data-run="run-7"]')!;
    await user.click(within(row).getByRole("button", { name: "Show the children of flow run run-7 for Jira map PROJ-1" }));
    const kid = row.querySelector<HTMLElement>('[data-issue="jira.acme.example/PROJ-6"]')!;
    expect(kid).toHaveAttribute("data-status", "skipped");
    expect(kid).toHaveAttribute("data-reason", "unapproved");
    expect(kid).toHaveAttribute("data-wait", "person");
    expect(kid.querySelector(".run-wait")).toHaveTextContent("Needs you A ticket is running for it, but the run has not approved it. Its ticket waits on you: View decision g4");
  });

  it("points a paused Jira map run's ready children at Resume and cancels it after a confirm that names Jira", async () => {
    const runAction = vi.fn(async () => ({}));
    const { user } = await mountPane(<FlowRuns />, flowState(), { flow: flowView({ runs: [mapRun("paused", mapChildren(), [])] }), api: { runAction } });
    await settle();
    const row = document.querySelector<HTMLElement>('[data-run="run-7"]')!;
    expect(row.querySelector('[data-part="watcher"]')).toBeNull();
    expect(row.querySelector('[data-part="need"]')).toHaveTextContent("Resume to launch more.");
    await user.click(within(row).getByRole("button", { name: "Show the children of flow run run-7 for Jira map PROJ-1" }));
    const ready = row.querySelector<HTMLElement>('[data-issue="jira.acme.example/PROJ-4"]')!;
    expect(ready).toHaveAttribute("data-wait", "paused");
    await user.click(within(ready).getByRole("button", { name: "Go to Resume for flow run run-7 for Jira map PROJ-1" }));
    expect(document.activeElement).toBe(within(row).getByRole("button", { name: "Resume flow run run-7 for Jira map PROJ-1" }));
    await user.click(row.querySelector<HTMLElement>('[data-act="cancel"]')!);
    expect(row.querySelector(".run-confirm")).toHaveTextContent("Cancelling launches nothing more from this run. 2 running tickets carry on to the end");
    expect(row.querySelector(".run-confirm")).toHaveTextContent("changes nothing in Jira");
    expect(row.querySelector(".run-confirm")).not.toHaveTextContent("opt-in label");
    await user.click(row.querySelector<HTMLElement>('[data-act="cancel-yes"]')!);
    await settle();
    expect(runAction).toHaveBeenCalledWith("run-7", "cancel");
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
    expect(confirm).toHaveTextContent("1 running ticket carries on to the end, and cancelling leaves its issue as it is.");
    expect(confirm).toHaveTextContent("If the run added the opt-in label to issues, it takes the label off the ones without a running ticket, so they leave the flow.");
    expect(document.activeElement).toBe(within(confirm).getByRole("button", { name: "Keep flow run r2 for epic widgets#5" }));
    await user.click(within(confirm).getByRole("button", { name: "Cancel flow run r2 for epic widgets#5" }));
    await settle();
    expect(runAction).toHaveBeenLastCalledWith("r2", "cancel");
    expect(screen.getByRole("alert")).toHaveTextContent("the opt-in label is still on acme/widgets#4: no access");
    await user.click(within(screen.getByRole("alert")).getByRole("button", { name: "Close" }));
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Hide the issues of flow run r2 for epic widgets#5" }));
  });

  it("keeps Retry label removal after the pane remounts", async () => {
    const runAction = vi.fn(async () => ({ optOut: [{ issue: "acme/widgets#4", status: "error", error: "no access" }] }));
    const view = runsView();
    const done = { ...view, runs: view.runs?.map((r) => (r.id === "r2" ? { ...r, state: "cancelled" as const, held: ["acme/widgets#4"] } : r)) };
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

  it("closes only the confirmation of the run whose cancel returned", async () => {
    let finish: (v: unknown) => void = () => {};
    const runAction = vi.fn(() => new Promise((res) => (finish = res)));
    const flow = flowView({ runs: [run("a", "active"), run("b", "active", { target: { kind: "lane", lane: "b" } })] });
    const { user } = await mountPane(<FlowRuns />, flowState(), { flow, api: { runAction: runAction as never } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Cancel flow run a for lane a" }));
    await user.click(within(screen.getByRole("group", { name: "Cancel flow run a for lane a?" })).getByRole("button", { name: "Cancel flow run a for lane a" }));
    await user.click(screen.getByRole("button", { name: "Cancel flow run b for lane b" }));
    const keep = screen.getByRole("button", { name: "Keep flow run b for lane b" });
    expect(document.activeElement).toBe(keep);
    await act(async () => finish({ optOut: [] }));
    await settle();
    expect(screen.getByRole("group", { name: "Cancel flow run b for lane b?" })).toBeInTheDocument();
    expect(document.activeElement).toBe(keep);
  });

  it("follows pending cleanup to the next fresh read, not to another run's action", async () => {
    const runAction = vi.fn(async (id: string) =>
      id === "c" ? { run: { id: "c", state: "cancelled" }, optOut: [2, 3, 4, 5, 6].map((n) => ({ issue: `acme/widgets#${n}`, status: "error", error: "no access" })) } : { run: { id, state: "paused" } },
    );
    const members = [2, 3, 4, 5, 6].map((n) => member(n, "waiting"));
    const other = run("o", "active", { target: { kind: "lane", lane: "o" } });
    const flow = vi.fn(async () => flowView({ runs: [run("c", "active", { members }), other] }));
    const { user, store } = await mountPane(<FlowRuns />, flowState(), { api: { runAction, flow } });
    await settle();
    let gate: (v: FlowView) => void = () => {};
    const partial = flowView({ runs: [run("c", "cancelled", { members, held: ["acme/widgets#4"] }), { ...other, state: "paused" }] });
    flow.mockImplementationOnce(() => new Promise((res) => (gate = res)));
    flow.mockImplementation(async () => partial);
    await user.click(screen.getByRole("button", { name: "Cancel flow run c for lane a" }));
    await user.click(within(screen.getByRole("group", { name: "Cancel flow run c for lane a?" })).getByRole("button", { name: "Cancel flow run c for lane a" }));
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("the opt-in label is still on acme/widgets#2, acme/widgets#3, acme/widgets#4 and 2 more: no access");
    await user.click(screen.getByRole("button", { name: "Pause flow run o for lane o" }));
    await settle();
    expect(screen.getByRole("button", { name: "Retry removing the opt-in label for flow run c for lane a" })).toBeInTheDocument();
    await act(async () => {
      vi.advanceTimersByTime(1000);
      gate(partial);
    });
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("the opt-in label is still on acme/widgets#4: no access");
    expect(screen.getByRole("button", { name: /History/ })).toHaveTextContent("1 finished, 1 with label cleanup pending");
    flow.mockImplementation(async () => flowView({ runs: [run("c", "cancelled", { members }), { ...other, state: "paused" }] }));
    vi.advanceTimersByTime(1000);
    await act(() => store.refreshFlow({ force: true }));
    await settle();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByRole("button", { name: /History/ })).toHaveTextContent(/^History\s*1 finished$/);
    expect(screen.queryByRole("button", { name: /^Retry removing/ })).toBeNull();
  });

  it("keeps pending cleanup through a read that started before the cancel, and pairs each issue with its error", async () => {
    const why = (n: number) => (n === 4 ? "issue closed" : "no access");
    const runAction = vi.fn(async () => ({ run: { id: "c", state: "cancelled" }, optOut: [2, 3, 4, 5, 6].map((n) => ({ issue: `acme/widgets#${n}`, status: "error", error: why(n) })) }));
    const members = [2, 3, 4, 5, 6].map((n) => member(n, "waiting"));
    const before = flowView({ runs: [run("c", "active", { members })] });
    const flow = vi.fn(async () => before);
    const { user, store } = await mountPane(<FlowRuns />, flowState(), { api: { runAction, flow } });
    await settle();
    let early: (v: FlowView) => void = () => {};
    let late: (v: FlowView) => void = () => {};
    flow.mockImplementationOnce(() => new Promise((res) => (early = res)));
    flow.mockImplementationOnce(() => new Promise((res) => (late = res)));
    vi.advanceTimersByTime(1000);
    act(() => void store.refreshFlow({ force: true }));
    await user.click(screen.getByRole("button", { name: "Cancel flow run c for lane a" }));
    await user.click(within(screen.getByRole("group", { name: "Cancel flow run c for lane a?" })).getByRole("button", { name: "Cancel flow run c for lane a" }));
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("the opt-in label is still on acme/widgets#2, acme/widgets#3, acme/widgets#4 and 2 more. acme/widgets#2: no access.");
    await act(async () => {
      vi.advanceTimersByTime(1000);
      early(before);
    });
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("acme/widgets#2, acme/widgets#3, acme/widgets#4 and 2 more");
    expect(screen.getByRole("button", { name: "Retry removing the opt-in label for flow run c for lane a" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /History/ })).toHaveTextContent("1 finished, 1 with label cleanup pending");
    await act(async () => {
      vi.advanceTimersByTime(1000);
      late(flowView({ runs: [run("c", "cancelled", { members, held: ["acme/widgets#4"] })] }));
    });
    await settle();
    expect(screen.getByRole("alert")).toHaveTextContent("the opt-in label is still on acme/widgets#4: issue closed.");
  });

  it("hedges every launch forecast once two forecast starts change the same files", async () => {
    const lane = (id: string, n: number) => run(id, "active", { target: { kind: "lane", lane: id }, members: [member(n, "ready")] });
    const edge = { from: "acme/widgets#1", to: "acme/widgets#2", kind: "fileConflict", source: "files" };
    const base = boardState();
    const state = flowState({ capacity: { ...base.capacity, slotsFree: 3, activeWorkFree: 3 } });
    const starts = (n: number, id: string) => issue(n, { wait: wait("runStarts", [at.run(id)]) });
    const view = (edges: (typeof edge)[]) => flowView({ free: 3, queue: [starts(1, "a"), starts(2, "b"), starts(3, "c")], runs: [lane("a", 1), lane("b", 2), lane("c", 3)], graph: { nodes: [], edges, warnings: [] } });
    const next = (id: string) => document.querySelector(`[data-run="${id}"] [data-part="next"]`);
    const flow = vi.fn(async () => view([]));
    const { store } = await mountPane(<FlowRuns />, state, { api: { flow } });
    await settle();
    expect(next("c")).toHaveTextContent("widgets#3 launches.");
    flow.mockResolvedValue(view([edge]));
    vi.advanceTimersByTime(1000);
    await act(() => store.refreshFlow({ force: true }));
    await settle();
    for (const id of ["a", "b", "c"]) expect(next(id)).toHaveTextContent("Queue order as slots free up. File conflicts may delay launches.");
  });

  it("restores the selected control after a remount under StrictMode", async () => {
    const flow = vi.fn(async () => flowView({ runs: [run("a", "active", { members: [member(4, "running")] }), run("b", "active", { target: { kind: "lane", lane: "b" } })] }));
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
    const { user } = await mountPane(
      <StrictMode>
        <Toggle />
      </StrictMode>,
      flowState(),
      { api: { flow } },
    );
    await settle();
    await user.click(screen.getByRole("button", { name: "Show the issues of flow run b for lane b" }));
    const hide = () => screen.getByRole("button", { name: "Hide the issues of flow run b for lane b" });
    expect(hide()).toHaveFocus();
    fireEvent.click(screen.getByRole("button", { name: "Toggle" }));
    act(() => (document.activeElement as HTMLElement | null)?.blur());
    fireEvent.click(screen.getByRole("button", { name: "Toggle" }));
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(hide()).toHaveFocus();
  });

  it("never publishes a cancelled run as open from a read that returns in the same turn as the cancel", async () => {
    let ack: (v: unknown) => void = () => {};
    const runAction = vi.fn(() => new Promise((res) => (ack = res)));
    const before = flowView({ runs: [run("c", "active", { members: [member(2, "waiting")] })] });
    const flow = vi.fn(async () => before);
    const { user, store } = await mountPane(<FlowRuns />, flowState(), { api: { runAction: runAction as never, flow } });
    await settle();
    let old: (v: FlowView) => void = () => {};
    flow.mockImplementationOnce(() => new Promise((res) => (old = res)));
    vi.advanceTimersByTime(1000);
    act(() => void store.refreshFlow({ force: true }));
    flow.mockResolvedValue(flowView({ runs: [run("c", "cancelled", { members: [member(2, "waiting")] })] }));
    await user.click(screen.getByRole("button", { name: "Cancel flow run c for lane a" }));
    await user.click(within(screen.getByRole("group", { name: "Cancel flow run c for lane a?" })).getByRole("button", { name: "Cancel flow run c for lane a" }));
    const seen: string[] = [];
    const stop = store.subscribe(() => {
      const s = store.getState();
      if (s.flowAck) seen.push(s.flow.data?.runs?.find((r) => r.id === "c")?.state ?? "");
    });
    await act(async () => {
      ack({ run: { id: "c", state: "cancelled" }, optOut: [] });
      old(before);
    });
    await settle();
    stop();
    expect(seen.length).toBeGreaterThan(0);
    expect(seen).not.toContain("active");
  });

  it("keeps focus on the same issue link when its run finishes", async () => {
    const live = flowView({ runs: [run("a", "active", { members: [member(4, "running"), member(6, "waiting")] }), run("b", "active", { target: { kind: "lane", lane: "b" } })] });
    const flow = vi.fn(async () => live);
    const { user, store } = await mountPane(<FlowRuns />, flowState(), { api: { flow } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Show the issues of flow run a for lane a" }));
    const link = () => screen.getByRole("list", { name: "Issues of flow run a for lane a" }).querySelector<HTMLElement>('[data-issue="acme/widgets#6"] a')!;
    act(() => link().focus());
    flow.mockResolvedValue({ ...live, runs: live.runs!.map((r) => (r.id === "a" ? { ...r, state: "done" as const } : r)) });
    vi.advanceTimersByTime(1000);
    await act(() => store.refreshFlow({ force: true }));
    await settle();
    expect(screen.getByRole("list", { name: "Finished flow runs" })).toContainElement(link());
    expect(document.activeElement).toBe(link());
  });

  it("opens History when a late failure names a run that finished meanwhile", async () => {
    let fail: (e: Error) => void = () => {};
    const runAction = vi.fn(() => new Promise((_, rej) => (fail = rej)));
    const live = flowView({ runs: [run("a", "active"), run("b", "active", { target: { kind: "lane", lane: "b" } })] });
    const flow = vi.fn(async () => live);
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
    const { user, store } = await mountPane(<Toggle />, flowState(), { api: { flow, runAction: runAction as never } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Pause flow run a for lane a" }));
    await user.click(screen.getByRole("button", { name: "Show the issues of flow run b for lane b" }));
    await user.click(screen.getByRole("button", { name: "Toggle" }));
    flow.mockResolvedValue({ ...live, runs: live.runs!.map((r) => (r.id === "a" ? { ...r, state: "done" as const } : r)) });
    vi.advanceTimersByTime(1000);
    await act(() => store.refreshFlow({ force: true }));
    await user.click(screen.getByRole("button", { name: "Toggle" }));
    await settle();
    expect(screen.queryByRole("list", { name: "Finished flow runs" })).toBeNull();
    await act(async () => fail(new Error("run is done")));
    await settle();
    expect(screen.getByRole("button", { name: /History/ })).toHaveAttribute("aria-expanded", "true");
    await user.click(within(screen.getByRole("alert")).getByRole("button", { name: "Close" }));
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Show the issues of flow run a for lane a" }));
  });

  it("returns focus to the run whose action failed, after the pane remounts", async () => {
    const runAction = vi.fn(async (id: string) => {
      if (id === "b") throw new Error("run is gone");
      return {};
    });
    const flow = flowView({ runs: [run("a", "active"), run("b", "active", { target: { kind: "lane", lane: "b" } })] });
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
    const { user } = await mountPane(<Toggle />, flowState(), { flow, api: { runAction } });
    await settle();
    await user.click(screen.getByRole("button", { name: "Pause flow run b for lane b" }));
    await settle();
    await user.click(screen.getByRole("button", { name: "Toggle" }));
    await user.click(screen.getByRole("button", { name: "Toggle" }));
    await settle();
    await user.click(within(screen.getByRole("alert")).getByRole("button", { name: "Close" }));
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Pause flow run b for lane b" }));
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
    expect(document.activeElement).toBe(within(screen.getByRole("group", { name: "Time range" })).getByRole("button", { pressed: true }));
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
