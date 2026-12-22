import { act, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { FlowTicket } from "../api/generated/FlowTicket";
import { boardState, card, flowView } from "../test/fixtures";
import { at, blocked, issue, ref, wait } from "../test/flow";
import { mountPane, minsAgo, node, NOW, rollup, ticket } from "../test/tickets";
import { GraphPane } from "../graph/Graph";
import { FlowQueue } from "./FlowQueue";
import { QueueLead } from "./QueueLead";
import { pathOf, releases } from "./queueMap";

const id = (n: number) => `acme/widgets#${n}`;
const slot = (n: number) => ({ ...ref(n), thread: `th-${n}`, link: null });
const waits = (n: number, by: number) => blocked(n, {
  blockers: [ref(by)],
  wait: wait("blocker", [at.issue(by)], { next: `widgets#${by} closes` }),
});

describe("Queue paths", () => {
  it("counts only sole, enforced blockers, separates downstream work and stops at cycles", () => {
    const map = releases(flowView({
      blocked: [
        waits(2, 1), waits(3, 1), waits(4, 2),
        { ...waits(5, 1), moreBlockers: true },
        { ...waits(6, 1), external: true },
        { ...waits(7, 1), blockers: [ref(1), ref(3)] },
        { ...waits(8, 1), blockedLabel: true },
        { ...waits(9, 1), unresolved: ["unknown"] },
      ],
      graph: {
        nodes: [node(1, null), node(2, null), node(3, null), node(4, null, { unlocks: [id(1)] })],
        edges: [], warnings: [],
      },
      topBottleneck: { issueId: id(2), initiativeId: "", directCount: 1, directIssues: [id(4)], transitiveCount: 2, transitiveIssues: [], crossScopeIssues: [] },
    }));
    expect(map.best?.id).toBe(id(1));
    const path = pathOf(map, id(1));
    expect([...path.free]).toEqual([id(2), id(3)]);
    expect(path.direct).toEqual([2, 3, 5, 6, 7, 8, 9].map(id));
    expect(path.later).toEqual([id(4)]);
  });

  it("keeps closed issues and duplicate links out of release counts", () => {
    const map = releases(flowView({
      blocked: [waits(3, 1), waits(4, 1)],
      graph: {
        nodes: [
          node(1, null, { unlocks: [id(3), id(4)] }),
          node(3, null, { blockedBy: [id(1).toUpperCase()] }),
          node(4, null, { state: "closed" }),
        ],
        edges: [], warnings: [],
      },
    }));
    expect(pathOf(map, id(1))).toMatchObject({ direct: [id(3)], free: new Set([id(3)]) });
  });

  it("does not promise a release when a base PR or another open issue still stands in the way", () => {
    const map = releases(flowView({
      blocked: [waits(2, 1), waits(3, 1)],
      graph: {
        nodes: [node(1, null), node(2, null), node(3, null), node(4, null)],
        edges: [
          { kind: "prStack", source: "github", from: id(2), to: id(1), basePr: 18 },
          { kind: "blockedBy", source: "github", from: id(3), to: id(4) },
        ],
        warnings: [],
      },
    }));
    expect(pathOf(map, id(1))).toMatchObject({ direct: [id(2), id(3)], free: new Set() });
    expect(pathOf(map, id(3)).upstream).toEqual([id(4), id(1)]);
  });
});

describe("Queue map", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const flow = flowView({
    active: 2, free: 0, running: [slot(1), slot(2), slot(3)],
    queue: [issue(4, { wait: wait("flowFull", [at.setting("flow.maxTickets")], { next: "a flow ticket finishes or is paused: 2 of 2 flow slots are in use" }) })],
    blocked: [waits(5, 2), waits(6, 5)],
    initiatives: [rollup("one"), rollup("two")],
    graph: {
      nodes: [
        node(1, "one"), node(2, "two"), node(3, "one"),
        node(4, "two", { ticket: null, ready: true, flowList: "queue" }),
        node(5, "two", { ticket: null }), node(6, "two", { ticket: null }),
      ],
      edges: [], warnings: [],
    },
  });

  const state = boardState({
    flow: true,
    tree: [ticket(1, { status: "running" }), ticket(2), ticket(3, { paused: true })],
    cards: [card({ ticket: "th-2", label: "widgets#2" })],
  });

  it("traces a slot to the right decision, skips paused tickets and keeps the real next issue", async () => {
    const { user, inspected } = await mountPane(<><QueueLead /><FlowQueue /></>, state, { flow });
    const slots = screen.getByRole("group", { name: "Tickets occupying flow slots" });
    expect(within(slots).getAllByRole("button")).toHaveLength(2);
    expect(screen.getByRole("button", { name: /View the decision for acme\/widgets#2/ })).toHaveAttribute("data-ask", "c1");
    await user.click(within(slots).getByRole("button", { name: /Show acme\/widgets#1/ }));
    await user.click(screen.getByRole("button", { name: "Ticket 1" }));
    expect(inspected.at(-1)).toMatchObject({ kind: "ticket", key: "th-1" });
    await user.click(screen.getByRole("button", { name: "Trace acme/widgets#5 in the queue" }));
    const path = screen.getByRole("region", { name: "Issue dependencies" });
    expect(path).toHaveTextContent("Waits on widgets#2");
    expect(path).toHaveTextContent("1 unblocked on close");
    expect(path).toHaveTextContent("widgets#6");
    expect(document.querySelector(".ql-item")).toHaveAttribute("data-key", id(4));
    await user.click(within(path).getByRole("button", { name: /Trace acme\/widgets#2/ }));
    expect(path).toHaveTextContent("1 downstream");
  });

  it("marks idle slots past the stall threshold in violet and sorts longest idle ahead of active slots", async () => {
    const oldIdle = ticket(1, { status: "idle", workers: [], upAt: minsAgo(5 * 24 * 60), lastProgressAt: minsAgo(5 * 24 * 60) });
    const freshRun = ticket(2, { status: "running", workers: [], upAt: minsAgo(10), lastProgressAt: minsAgo(2) });
    const overFlow = flowView({
      active: 2, maxTickets: 1, free: 0, running: [slot(1), slot(2)],
      queue: [], blocked: [],
      capacity: { ...flow.capacity!, flow: { used: 2, cap: 1, free: 0 }, free: 0, heldBy: "flow" },
      graph: { nodes: [node(1, "one"), node(2, "two")], edges: [], warnings: [] },
    });
    await mountPane(<QueueLead />, boardState({ flow: true, stallThresholdMins: 240, tree: [oldIdle, freshRun], cards: [] }), { flow: overFlow });
    const buttons = within(screen.getByRole("group", { name: "Tickets occupying flow slots" })).getAllByRole("button");
    expect(buttons[0]).toHaveAttribute("data-stale");
    expect(buttons[0]).toHaveClass("s-pause");
    expect(buttons[0]).toHaveTextContent(/Idle \d+d/);
    expect(buttons[1]).toHaveTextContent("Run");
    expect(document.querySelector(".qm")).toHaveAttribute("data-over");
    expect(document.querySelector(".ql-used")).toHaveTextContent("2/1 1 over");
  });

  it("does not repeat the selected slot title in the bottleneck strip when both are the same issue", async () => {
    const solo = flowView({
      active: 1, maxTickets: 2, free: 1, running: [slot(1)],
      queue: [], blocked: [waits(2, 1)],
      graph: { nodes: [node(1, "one", { title: "Split sync engine" }), node(2, "one", { ticket: null })], edges: [], warnings: [] },
    });
    await mountPane(<QueueLead />, boardState({ flow: true, tree: [ticket(1, { status: "running", title: "Split sync engine" })], cards: [] }), { flow: solo });
    const focus = document.querySelector(".qm-focus-bar")!;
    expect(within(focus.querySelector<HTMLElement>(".qm-info")!).getAllByText("Split sync engine")).toHaveLength(1);
    expect(within(focus.querySelector<HTMLElement>(".qp")!).getByText("Split sync engine")).toHaveClass("qp-own-t");
    expect(within(screen.getByRole("region", { name: "Issue dependencies" })).getByText("1 unblocked on close")).toBeInTheDocument();
  });

  it("names the change a merge gate waits on", async () => {
    const gate = card({ kind: "gate", ticket: "th-2", label: "widgets#2", text: "Merge gate: PR #152 is green. Merge?", prUrl: "https://github.com/acme/widgets/pull/152" });
    await mountPane(<QueueLead />, { ...state, cards: [gate] }, { flow });
    expect(screen.getByRole("button", { name: /Show acme\/widgets#2/ })).toHaveTextContent("Merge #152");
  });

  it("says the next issue once, in its queue row, and shows what each blocker is doing", async () => {
    await mountPane(<><QueueLead /><FlowQueue /></>, state, { flow });
    const lead = document.querySelector<HTMLElement>(".ql-answer")!;
    expect(lead).toHaveAttribute("data-echo");
    expect(lead.querySelector(".ql-main")).toHaveClass("sr");
    expect(lead.querySelector(".ql-main a, .ql-main button")).toBeNull();
    const row = document.querySelector<HTMLElement>(`.fq-row[data-key="${id(4)}"]`)!;
    expect(row).toHaveAttribute("data-first", "hold");
    expect(row.querySelector(".fq-first")).toHaveTextContent("Up next");
    expect(within(row).getByRole("button", { name: /Inspect widgets#4/ })).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: /^Dependencies/ })).toHaveLength(1);
  });

  it("draws only the tickets that take a flow slot", async () => {
    const outside = (n: number, uncounted: FlowTicket["uncounted"]) => ({ ...slot(n), uncounted });
    const running = [slot(1), outside(2, "watchesRun"), outside(3, "notInFlow"), outside(4, "pullRequest"), outside(5, "paused")];
    await mountPane(<QueueLead />, boardState({ flow: true, tree: [1, 2, 3, 4, 5].map((n) => ticket(n)) }), { flow: { ...flow, active: 1, running } });
    const slots = screen.getByRole("group", { name: "Tickets occupying flow slots" });
    expect(within(slots).getAllByRole("button")).toHaveLength(1);
    expect(within(slots).getByRole("button", { name: /acme\/widgets#1/ })).toBeInTheDocument();
  });

  it("refocuses the selected flow ticket on expanding an initiative", async () => {
    const { user } = await mountPane(<><QueueLead /><GraphPane /></>, state, { flow });
    await act(() => vi.advanceTimersByTimeAsync(20));
    await user.click(screen.getByRole("button", { name: /^Grouped/ }));
    await user.click(document.querySelector<HTMLElement>('.gzn[data-group="one"]')!);
    expect(screen.getByRole("button", { name: /Show acme\/widgets#1/ })).toHaveAttribute("aria-pressed", "true");
  });

  it("keeps a second ticket for the same issue linked to its own failure and thread", async () => {
    const board = boardState({
      flow: true,
      tree: [ticket(1), ticket(2, { issue: id(1), label: "widgets#1" })],
      cards: [card({ kind: "blocker", label: "widgets#1", ticket: "th-2", text: "The upload failed. Retry, or drop the ticket?" })],
    });
    const { user, inspected } = await mountPane(<QueueLead />, board, {
      flow: { ...flow, running: [slot(1), { ...slot(1), thread: "th-2" }] },
    });
    const group = screen.getByRole("group", { name: "Tickets occupying flow slots" });
    await user.click(within(group).getByRole("button", { name: /Ticket 1/ }));
    expect(document.querySelector(".qm-info .ask-link")).toBeNull();
    await user.click(within(group).getByRole("button", { name: /Ticket 2/ }));
    expect(document.querySelector(".qm-info")).toHaveTextContent("The upload failed");
    await user.click(screen.getByRole("button", { name: "Ticket 2" }));
    expect(inspected.at(-1)).toMatchObject({ kind: "ticket", key: "th-2" });
  });

  it("makes no capacity or release prediction from a stale read", async () => {
    await mountPane(<QueueLead />, state, { flow: { ...flow, stale: true } });
    expect(screen.getByText(/Order unconfirmed/)).toBeInTheDocument();
    expect(document.querySelector(".qm-cell, .qp, .ql-used")).toBeNull();
    expect(document.querySelector(".qm-head")).toHaveTextContent(/^Flow slots unknown$/);
  });

  it("keeps a bottleneck with many dependents to a few names until you ask for the rest", async () => {
    const held = Array.from({ length: 20 }, (_, k) => k + 10);
    const wide = flowView({
      active: 1, maxTickets: 2, free: 1, running: [slot(1)],
      queue: [], blocked: held.map((n) => waits(n, 1)),
      graph: { nodes: [node(1, "one"), ...held.map((n) => node(n, "one", { ticket: null }))], edges: [], warnings: [] },
    });
    const { user } = await mountPane(<QueueLead />, state, { flow: wide });
    const path = screen.getByRole("region", { name: "Issue dependencies" });
    const names = () => within(path).getAllByRole("button", { name: /^Trace / });
    expect(path).toHaveTextContent("20 unblocked on close");
    expect(names()).toHaveLength(2);
    await user.click(within(path).getByRole("button", { name: "Show 18 more" }));
    expect(names()).toHaveLength(20);
    expect(path).toHaveFocus();
  });
});
