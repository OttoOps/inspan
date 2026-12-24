import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { FlowTicket } from "../api/generated/FlowTicket";
import { boardState, card, flowView } from "../test/fixtures";
import { at, blocked, capacity, issue, ref, wait } from "../test/flow";
import { mountPane, minsAgo, node, NOW, pr, rollup, ticket } from "../test/tickets";
import { GraphPane } from "../graph/Graph";
import { FlowQueue } from "./FlowQueue";
import { PlanProvider } from "./PlanWork";
import { QueueLead } from "./QueueLead";
import { pathOf, releases, slotCounts, type Occupant } from "./queueMap";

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

  const using = (used: number, cap: number, free: number, running = [slot(1)]) =>
    ({ ...flow, active: used, maxTickets: cap, free, running, capacity: capacity({ flow: { used, cap, free: cap - used }, free }) });

  it("reports the mode as text without settings access and never guesses a missing mode", async () => {
    const { store, api } = await mountPane(<QueueLead />, state, { flow: { ...flow, launch: "auto" } });
    expect(screen.getByText("Auto launch")).toBeVisible();
    expect(screen.queryByRole("button", { name: /Launch mode/ })).toBeNull();
    vi.mocked(api.flow).mockResolvedValue({ ...flow, launch: null });
    await act(() => store.refreshFlow({ force: true }));
    expect(screen.queryByText(/^(Ask first|Auto launch|Launch off)$/)).toBeNull();
  });

  it("traces a slot to the right decision, skips paused tickets and keeps the real next issue", async () => {
    const { user, inspected } = await mountPane(<><QueueLead /><FlowQueue /></>, state, { flow });
    const slots = screen.getByRole("group", { name: "Tickets occupying flow slots" });
    expect(within(slots).getAllByRole("button")).toHaveLength(2);
    expect(screen.getByRole("button", { name: "View the decision for PR acme/widgets#81 in Needs you" })).toHaveAttribute("data-ask", "c1");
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
      capacity: capacity({ flow: { used: 2, cap: 1, free: 0 }, free: 0, heldBy: "flow" }),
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

  it("keeps the selected merge gate in step with the live PR, even when the request says green", async () => {
    const gate = card({ kind: "gate", ticket: "th-2", label: "widgets#2", text: "Merge gate: PR #152 at d4db97c is green. Merge?", prUrl: "https://github.com/acme/widgets/pull/152" });
    const update = (rev: number, checks: string, head = "d4db97c") => ({
      ...state, rev, cards: [gate],
      tree: [ticket(1), ticket(2, { pr: pr(152, { verdict: "ready", head, readiness: { checks, mergeStateStatus: "CLEAN" } }) }), ticket(3, { paused: true })],
    });
    const { emit, sources } = await mountPane(<QueueLead />, update(1, "pending"), { flow });
    const slot = screen.getByRole("button", { name: /Show acme\/widgets#2/ });
    expect(slot).toHaveTextContent("In CI #152");
    expect(slot).toHaveAttribute("data-ci", "pending");
    expect(slot.querySelector(".mark")).toHaveAttribute("data-mark", "need");
    expect(slot).toHaveAccessibleName(/PR acme\/widgets#152, Checks still running/);
    const link = screen.getByRole("button", { name: "View the decision for PR acme/widgets#152 in Needs you" });
    expect(link).toHaveTextContent("View the decision for PR acme/widgets#152");
    expect(link).toHaveAttribute("data-ask", gate.id);
    const status = () => document.querySelector(".qm-sig");
    expect(status()).toHaveTextContent("Checks still running");
    await emit(update(2, "failing"));
    expect(status()).toHaveTextContent("Checks failing");
    expect(slot).toHaveTextContent("CI fail #152");
    expect(slot).toHaveAttribute("data-ci", "failing");
    expect(slot.querySelector(".mark")).toHaveAttribute("data-mark", "need");
    await emit(update(3, "passing"));
    expect(status()).toHaveTextContent("Ready to merge");
    expect(slot).toHaveTextContent("Ready #152");
    expect(slot).not.toHaveAttribute("data-ci");
    await emit(update(4, "passing", "afa00ee"));
    expect(status()).toHaveTextContent("Changed since it asked");
    expect(slot).toHaveTextContent("PR #152");
    expect(document.querySelector(".qm-info .ask-link")).toHaveAttribute("data-ask", gate.id);
    await emit(update(5, "passing"));
    await act(async () => sources.last().fail());
    expect(status()).toHaveTextContent(/Was ready at \d\d:\d\d/);
    expect(status()?.querySelector(".qm-sig-age")).toHaveTextContent("reported 10m ago");
    expect(slot).toHaveTextContent("PR #152");
    expect(slot).not.toHaveTextContent("Ready");
  });

  it("says the next issue once, in its queue row, and shows what each blocker is doing", async () => {
    await mountPane(<><QueueLead /><FlowQueue /></>, state, { flow });
    const lead = document.querySelector<HTMLElement>(".ql-answer")!;
    expect(lead).toHaveAttribute("data-echo", "short");
    expect(lead.querySelector(".ql-main")).toHaveClass("sr");
    expect(lead.querySelector(".ql-main a, .ql-main button")).toBeNull();
    const row = document.querySelector<HTMLElement>(`.fq-row[data-key="${id(4)}"]`)!;
    expect(row).toHaveAttribute("data-first", "hold");
    expect(row.querySelector(".fq-first")).toHaveTextContent("Up next");
    expect(within(row).getByRole("button", { name: /Inspect widgets#4/ })).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: /^Dependencies/ })).toHaveLength(1);
    const live = (n: number) => [...document.querySelectorAll(`.fq-row[data-key="${id(n)}"] .fq-live`)].map((el) => el.textContent);
    expect(live(5)).toEqual(["PR #81"]);
    expect(live(6)).toEqual([]);
  });

  it("draws only the tickets that take a flow slot", async () => {
    const outside = (n: number, uncounted: FlowTicket["uncounted"]) => ({ ...slot(n), uncounted });
    const running = [slot(1), outside(2, "watchesRun"), outside(3, "notInFlow"), outside(4, "pullRequest"), outside(5, "paused")];
    await mountPane(<QueueLead />, boardState({ flow: true, tree: [1, 2, 3, 4, 5].map((n) => ticket(n)) }), { flow: { ...flow, active: 1, running } });
    const slots = screen.getByRole("group", { name: "Tickets occupying flow slots" });
    expect(within(slots).getAllByRole("button")).toHaveLength(1);
    expect(within(slots).getByRole("button", { name: /acme\/widgets#1/ })).toBeInTheDocument();
  });

  it("says what frees a slot while the limit is full, and which open tickets take none", async () => {
    const outside = (n: number, uncounted: FlowTicket["uncounted"]) => ({ ...slot(n), uncounted });
    const running = [slot(1), slot(2), outside(3, "idle"), outside(4, "idle"), outside(5, "paused")];
    const tree = [ticket(1, { status: "running" }), ticket(2, { lastProgressAt: minsAgo(30) }), ...[3, 4, 5].map((n) => ticket(n))];
    const { store, api } = await mountPane(<QueueLead />, boardState({ flow: true, tree }), { flow: using(2, 2, 0, running) });
    const note = () => document.querySelector(".qm-note")?.textContent ?? null;
    const none = "3 open tickets take no slot: 2 idle past the limit, 1 paused.";
    expect(screen.getByRole("group", { name: "Slot breakdown" })).toHaveTextContent("1 running 1 idle");
    expect(note()).toBe(`A slot frees when a flow ticket finishes, is paused or stays idle for 120 minutes. ${none}`);
    const show = async (v: typeof flow) => {
      vi.mocked(api.flow).mockResolvedValue(v);
      await act(() => store.refreshFlow({ force: true }));
    };
    const never = using(2, 2, 0, running);
    await show({ ...never, capacity: { ...never.capacity, idleReleaseMinutes: 0 } });
    expect(note()).toBe(`A slot frees when a flow ticket finishes or is paused. ${none}`);
    await show(using(3, 2, 0, running));
    expect(note()).toBe(`A slot frees when 2 flow tickets finish, are paused or stay idle for 120 minutes. ${none}`);
    await show(using(2, 3, 1, running));
    expect(note()).toBe(none);
    await show(using(2, 3, 1, [slot(1), slot(2)]));
    expect(note()).toBeNull();
    await show({ ...using(2, 2, 0, running), stale: true });
    expect(note()).toBeNull();
  });

  it("leaves what frees a slot to the panel when the next issue waits on the flow limit", async () => {
    const next = "a flow ticket finishes, is paused or stays idle for 120 minutes: 2 of 2 flow slots are in use";
    const waiting = { ...using(2, 2, 0, [slot(1), slot(2)]), queue: [issue(4, { wait: wait("flowFull", [at.setting("flow.maxTickets")], { next }) })] };
    await mountPane(<QueueLead />, state, { flow: waiting });
    expect(document.querySelector("#ql-line")).toHaveTextContent(`Ready. Waits until ${next}.`);
    expect(document.querySelector("#ql-line > :not(.sr)")).toBeNull();
    expect(document.querySelector(".qm-note")).toHaveTextContent("A slot frees when a flow ticket finishes, is paused or stays idle for 120 minutes.");
  });

  it("refocuses the selected flow ticket on expanding an initiative", async () => {
    const { user } = await mountPane(<><QueueLead /><GraphPane /></>, state, { flow });
    await act(() => vi.advanceTimersByTimeAsync(20));
    await user.click(screen.getByRole("button", { name: /^Grouped/ }));
    await user.click(document.querySelector<HTMLElement>('.gzn[data-group="one"]')!);
    expect(screen.getByRole("button", { name: /Show acme\/widgets#1/ })).toHaveAttribute("aria-pressed", "true");
  });

  it("opens the newly ready issue itself once a held failure is read again", async () => {
    const graph = (over: object) => ({ nodes: [node(8, "one", over)], edges: [], warnings: [] });
    const calm = { ...flow, running: [], queue: [], blocked: [], skipped: [] };
    const { user, inspected, store, api } = await mountPane(<><QueueLead /><button type="button" className="gnode">Graph node</button></>, boardState({ flow: true, tree: [ticket(8)] }), { flow: { ...calm, stale: true, graph: graph({}) } });
    act(() => screen.getByRole("button", { name: "Graph node" }).focus());
    vi.mocked(api.flow).mockResolvedValue({ ...calm, queue: [issue(8)], graph: graph({ ticket: null, ready: true, flowList: "queue" }) });
    await act(() => store.refreshFlow({ force: true }));
    act(() => screen.getByRole("button", { name: "Graph node" }).focus());
    await user.click(screen.getByRole("button", { name: /^Inspect widgets#8/ }));
    expect(inspected.at(-1)).toMatchObject({ kind: "issue", key: id(8) });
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

  it("reads a blocked slot's request as plain text", async () => {
    const board = boardState({
      flow: true,
      tree: [ticket(1)],
      cards: [card({ kind: "blocker", label: "widgets#1", ticket: "th-1", ask: "Fix `main`, or merge [[pr:widgets#81]]?", text: "**ACTION NEEDED:** Fix `main`, or merge [[pr:widgets#81]]?" })],
    });
    await mountPane(<QueueLead />, board, { flow: { ...flow, running: [slot(1)] } });
    expect(document.querySelector(".qm-detail")).toHaveTextContent(/^Fix main, or merge widgets#81\?$/);
  });

  it("hides the duplicate slot focus bar at rest when no decision or bottleneck exists, and opens it on click", async () => {
    const plain = flowView({
      active: 1, maxTickets: 2, free: 1, running: [slot(1)],
      queue: [], blocked: [], skipped: [],
      graph: { nodes: [node(1, "one", { title: "Plain running ticket" })], edges: [], warnings: [] },
    });
    const { user } = await mountPane(<QueueLead />, boardState({ flow: true, tree: [ticket(1, { status: "running", title: "Plain running ticket" })], cards: [] }), { flow: plain });
    expect(document.querySelector(".qm-focus-bar")).toBeNull();
    const tile = within(screen.getByRole("group", { name: "Tickets occupying flow slots" })).getByRole("button", { name: /Plain running ticket/ });
    expect(tile).toHaveAttribute("aria-pressed", "false");
    await user.click(tile);
    expect(tile).toHaveAttribute("aria-pressed", "true");
    expect(document.querySelector(".qm-focus-bar")).toHaveTextContent("Plain running ticket");
    await user.click(screen.getByRole("button", { name: "Close slot detail" }));
    expect(document.querySelector(".qm-focus-bar")).toBeNull();
    expect(tile).toHaveFocus();
  });

  it("offers no Close for the slot detail that is open by itself", async () => {
    const plain = flowView({
      active: 1, maxTickets: 2, free: 1, running: [slot(1)],
      queue: [], blocked: [], skipped: [],
      graph: { nodes: [node(1, "one", { title: "Asks a question" })], edges: [], warnings: [] },
    });
    const board = boardState({ flow: true, tree: [ticket(1, { title: "Asks a question" })], cards: [card({ kind: "question", label: "widgets#1", ticket: "th-1", text: "Which region should it use?" })] });
    const { user } = await mountPane(<QueueLead />, board, { flow: plain });
    const tile = within(screen.getByRole("group", { name: "Tickets occupying flow slots" })).getByRole("button", { name: /Asks a question/ });
    expect(tile).toHaveAttribute("aria-pressed", "true");
    await user.click(tile);
    expect(document.querySelector(".qm-focus-bar")).toHaveTextContent("Which region should it use?");
    expect(screen.queryByRole("button", { name: "Close slot detail" })).toBeNull();
  });

  it("names no change on a merge tile when the answers point at more than one", async () => {
    const gate = card({ kind: "gate", ticket: "th-2", label: "widgets#2", text: "Merge gate: PR #152 is green. Merge?", prUrl: "https://github.com/acme/widgets/pull/152", options: ["Merge #152", "Merge #153"] });
    await mountPane(<QueueLead />, { ...state, cards: [gate] }, { flow });
    const tile = screen.getByRole("button", { name: /Show acme\/widgets#2/ });
    expect(tile).toHaveTextContent("Merge");
    expect(tile).not.toHaveTextContent(/#15/);
    expect(document.querySelector(".qm-sig .dc-verdict")).toBeNull();
  });

  it("counts each state under the word its tile shows", () => {
    const row = (state: Occupant["state"], word: string, staleIdle = false, age = "") => ({ state, word, staleIdle, age }) as Occupant;
    const rows = [
      row("fail", "Blocked"), row("alert", "Attention"), row("need", "Needs you"), row("need", "Merge"), row("idle", "Idle", true, "5d"),
      row("pr-review", "In review"), row("wait", "Waiting"), row("run", "Running"), row("idle", "Idle"),
    ];
    expect(slotCounts(rows)).toEqual([
      { state: "fail", text: "1 blocked" },
      { state: "alert", text: "1 needs attention" },
      { state: "need", text: "2 need you" },
      { state: "pause", text: "2 idle (oldest 5d)" },
      { state: "pr-review", text: "1 in review" },
      { state: "wait", text: "1 waiting" },
      { state: "run", text: "1 running" },
    ]);
  });

  it("measures idle time from the last progress, not the last heartbeat", async () => {
    const quiet = ticket(1, { upAt: minsAgo(2), lastProgressAt: minsAgo(600) });
    const moved = ticket(2, { upAt: minsAgo(600), lastProgressAt: minsAgo(2) });
    await mountPane(<QueueLead />, boardState({ flow: true, stallThresholdMins: 240, tree: [quiet, moved] }), { flow: using(2, 2, 0, [slot(1), slot(2)]) });
    expect(screen.getByRole("button", { name: /Show acme\/widgets#1/ })).toHaveTextContent("Idle 10h");
    expect(screen.getByRole("button", { name: /Show acme\/widgets#1/ })).toHaveAttribute("data-stale");
    expect(screen.getByRole("button", { name: /Show acme\/widgets#2/ })).not.toHaveAttribute("data-stale");
  });

  it("accounts for slots it cannot name and for room another limit holds back", async () => {
    const { store, api } = await mountPane(<QueueLead />, state, { flow: using(3, 5, 0) });
    const rack = document.querySelector(".qm-rack")!;
    expect(rack).toHaveTextContent("2 more in use");
    expect(document.querySelector(".ql-used")).toHaveTextContent("3/5 0 free");
    expect(document.querySelector(".qm-open")).toBeNull();
    vi.mocked(api.flow).mockResolvedValue(using(0, 3, 3, []));
    await act(() => store.refreshFlow({ force: true }));
    expect(document.querySelectorAll(".qm-open")).toHaveLength(3);
    expect(document.querySelector(".qm-cell")).toBeNull();
    vi.mocked(api.flow).mockResolvedValue(using(2, 3, 1, []));
    await act(() => store.refreshFlow({ force: true }));
    expect(document.querySelector(".qm-rack")).toHaveTextContent("2 in use");
    vi.mocked(api.flow).mockResolvedValue(using(0, 0, 0, []));
    await act(() => store.refreshFlow({ force: true }));
    expect(document.querySelector(".ql-used")).toHaveTextContent("0/0 no slots");
    expect(document.querySelector(".qm-rack")).toBeNull();
  });

  it("keeps Plan work the same focused button while the first read lands and later goes stale", async () => {
    let land: (v: typeof flow) => void = () => {};
    const first = new Promise<typeof flow>((done) => { land = done; });
    const { store, api } = await mountPane(<PlanProvider><QueueLead /></PlanProvider>, state, { api: { flow: vi.fn(() => first) } });
    const plan = screen.getByRole("button", { name: /^Plan work/ });
    act(() => plan.focus());
    await act(async () => land(flow));
    expect(document.querySelector(".ql-used")).toBeInTheDocument();
    expect(plan).toHaveFocus();
    vi.mocked(api.flow).mockResolvedValue({ ...flow, stale: true });
    await act(() => store.refreshFlow({ force: true }));
    expect(document.querySelector(".ql-used")).toBeNull();
    expect(plan).toHaveFocus();
  });

  it("holds the tiles still under a press, then shows the new read", async () => {
    const { store, api } = await mountPane(<QueueLead />, state, { flow });
    const tile = screen.getByRole("button", { name: /Show acme\/widgets#1/ });
    fireEvent.pointerDown(tile, { pointerType: "touch" });
    vi.mocked(api.flow).mockResolvedValue({ ...flow, stale: true });
    await act(() => store.refreshFlow({ force: true }));
    expect(tile).toBeInTheDocument();
    fireEvent.pointerUp(tile, { pointerType: "touch" });
    await act(() => vi.advanceTimersByTimeAsync(20));
    expect(document.querySelector(".qm-cell")).toBeNull();
    expect(document.querySelector(".qm-head")).toHaveTextContent(/^Flow slots unknown$/);
  });

  it("moves focus to a tile that is still there when the focused ticket finishes", async () => {
    const { store, api } = await mountPane(<QueueLead />, state, { flow });
    act(() => screen.getByRole("button", { name: /Show acme\/widgets#1/ }).focus());
    vi.mocked(api.flow).mockResolvedValue(using(1, 2, 1, [slot(2)]));
    await act(() => store.refreshFlow({ force: true }));
    expect(screen.getByRole("button", { name: /Show acme\/widgets#2/ })).toHaveFocus();
  });

  it("keeps the focused Inspect button when the offer for the next issue goes away", async () => {
    const offered = issue(4, { wait: wait("offered", [at.card("c9")], { actor: "person" }) });
    const later = issue(4, { wait: wait("offerNext", [at.issue(4)]) });
    const cards = [card({ id: "c9", kind: "launch" })];
    const { store, api } = await mountPane(<QueueLead />, { ...state, cards }, { flow: { ...using(1, 2, 1), queue: [offered] } });
    const inspect = document.querySelector<HTMLElement>(".ql-item .ql-t")!;
    act(() => inspect.focus());
    vi.mocked(api.flow).mockResolvedValue({ ...using(1, 2, 1), queue: [later] });
    await act(() => store.refreshFlow({ force: true }));
    expect(inspect).toHaveFocus();
    act(() => inspect.blur());
    await act(() => vi.advanceTimersByTimeAsync(20));
    expect(document.querySelector(".ql-answer")).toHaveAttribute("data-echo", "short");
  });

  it.each([
    ["a person launches it", wait("manual", [], { actor: "person" })],
    ["the ticket cap is full too", wait("capFull", [at.setting("maxTicketsTotal")])],
  ])("marks no row as next while auto-launch is off and %s", async (_, why) => {
    const manual = { ...flow, launch: "off" as const, queue: [issue(4, { wait: why })] };
    await mountPane(<><QueueLead /><FlowQueue /></>, state, { flow: manual });
    expect(document.querySelector(".fq-row[data-first], .fq-first")).toBeNull();
    expect(document.querySelector(".qm-launch")).toHaveTextContent("Launch off");
    expect(document.querySelector(".ql")).toHaveAttribute("data-kind", "manual");
    expect(document.querySelector(".ql-answer")).not.toHaveAttribute("data-echo");
  });

  it("drops the next tag without moving the rows when another issue goes first under keyboard focus", async () => {
    const queue = [issue(4, { wait: wait("starts") }), issue(7, { wait: wait("queued") })];
    const { store, api } = await mountPane(<><QueueLead /><FlowQueue /></>, state, { flow: { ...using(1, 2, 1), queue } });
    expect(document.querySelector(`.fq-row[data-key="${id(4)}"]`)).toHaveAttribute("data-first", "next");
    act(() => screen.getByRole("button", { name: /^Inspect widgets#4/ }).focus());
    vi.mocked(api.flow).mockResolvedValue({ ...using(1, 2, 1), queue: [issue(8, { wait: wait("starts") }), issue(4, { wait: wait("queued") }), issue(7, { wait: wait("queued") })] });
    await act(() => store.refreshFlow({ force: true }));
    expect(document.querySelector(`.fq-row[data-key="${id(4)}"]`)).toHaveAttribute("data-first", "stale");
    expect(document.querySelector(".fq-first")).toBeNull();
    act(() => (document.activeElement as HTMLElement).blur());
    await act(() => vi.advanceTimersByTimeAsync(20));
    expect(document.querySelector(".fq-row[data-first]")).toHaveAttribute("data-key", id(8));
  });

  it("counts the slots from the same read as the tiles while a blocked row holds the summary", async () => {
    const blockedOnly = (used: number, running = [slot(1)]) => ({ ...using(used, 2, 2 - used, running), queue: [] });
    const { store, api } = await mountPane(<><QueueLead /><FlowQueue /></>, state, { flow: blockedOnly(1) });
    act(() => document.querySelector<HTMLElement>(`.fq-row[data-key="${id(5)}"] button`)!.focus());
    vi.mocked(api.flow).mockResolvedValue(blockedOnly(0, []));
    await act(() => store.refreshFlow({ force: true }));
    expect(document.querySelector(".ql-used")).toHaveTextContent("0/2 2 free");
    expect(document.querySelectorAll(".qm-open")).toHaveLength(2);
    expect(document.querySelector(".qm-cell")).toBeNull();
  });

  it("drops the next tag without moving the rows when launch goes off under keyboard focus", async () => {
    const { store, api } = await mountPane(<><QueueLead /><FlowQueue /></>, state, { flow });
    act(() => screen.getByRole("button", { name: /^Inspect widgets#4/ }).focus());
    vi.mocked(api.flow).mockResolvedValue({ ...flow, launch: "off", queue: [issue(4, { wait: wait("manual", [], { actor: "person" }) })] });
    await act(() => store.refreshFlow({ force: true }));
    expect(document.querySelector(".fq-row[data-first]")).toHaveAttribute("data-first", "stale");
    expect(document.querySelector(".fq-first")).toBeNull();
  });

  it("drops the limits and the next tag from a stale read but keeps the row its size", async () => {
    await mountPane(<><QueueLead /><FlowQueue /></>, state, { flow: { ...flow, stale: true } });
    expect(document.querySelector(".fq-limits summary")).toHaveTextContent(/^Limits from the last read$/);
    expect(document.querySelector(".fq-row[data-first]")).toHaveAttribute("data-first", "stale");
    expect(document.querySelector(".fq-first")).toBeNull();
  });

  it("puts what another limit leaves behind the last read once the read is stale", async () => {
    const caps = capacity({ flow: { used: 1, cap: 4, free: 3 }, free: 1, heldBy: "tickets" });
    const capped = { ...using(1, 4, 1), capacity: caps, queue: [issue(4, { wait: wait("offerNext", [at.issue(4)]) })] };
    const { store, api } = await mountPane(<><QueueLead /><FlowQueue /></>, state, { flow: capped });
    const cap = document.querySelector('[data-part="capacity"]')!;
    expect(cap.querySelector(":scope > .meta:not(.sr)")).toHaveTextContent("only 1 more ticket");
    expect(document.querySelector(".fq-why")).toHaveTextContent("1 offered next");
    vi.mocked(api.flow).mockResolvedValue({ ...capped, stale: true });
    await act(() => store.refreshFlow({ force: true }));
    expect(cap.querySelector(":scope > .meta:not(.sr)")).toBeNull();
    expect(cap.querySelector(".fq-limit-data")).toHaveTextContent(/^Last read · .*only 1 more ticket/);
    expect(document.querySelector(".fq-why")).toHaveTextContent("1 waiting");
  });

  it("shows what a blocker shared by several issues is doing", async () => {
    await mountPane(<><QueueLead /><FlowQueue /></>, state, { flow: { ...flow, blocked: [waits(5, 1), waits(6, 1), waits(7, 1)] } });
    expect(document.querySelector('[data-col="blocked"] .fq-share .fq-live')).toHaveTextContent("Run");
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
