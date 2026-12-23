import { useState, type ReactNode } from "react";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { act, cleanup, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { FlowView } from "../api/generated/FlowView";
import type { WaitReason } from "../api/generated/WaitReason";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import { boardState, card } from "../test/fixtures";
import { at, capacity, issue, wait } from "../test/flow";
import { flowWith, minsAgo, mountPane, node, NOW, pr, rollup, ticket, worker } from "../test/tickets";
import { GlanceContext, GlanceOverviewSlot, PhoneTabsContext } from "../layout/context";
import { Initiatives, useInitiativesSummary } from "./Initiatives";
import { glanceState } from "./glance";
import { glanceRows, initRows, investigations, keepSlots, launchOf, placerOf } from "./initiatives";
import { FlowIndex } from "./needs";
import { issueLayout, tixTally } from "./issues";
import { dispatchOf, healthCtx, type LatestActivity } from "./tickets";
import { stamp } from "../shell/time";
import { history, merge, start, tix } from "../test/history";
import { billing, exportsEpic, noProgress, opsRun, queuedFlow, rootedFlow } from "../test/queued";

function TestOverview({ children }: { children: ReactNode }) {
  const [target, setTarget] = useState<HTMLDivElement | null>(null);
  return (
    <GlanceOverviewSlot.Provider value={{ target }}>
      <div ref={setTarget} />
      {children}
    </GlanceOverviewSlot.Provider>
  );
}

function Summary() {
  const s = useInitiativesSummary();
  return <p data-testid="summary">{`${s.count ?? "-"} ${s.text} ${s.urgency ?? ""}${s.folded ? ` (folded: ${s.folded.n} ${s.folded.word})` : ""}`}</p>;
}

const mount = (...args: Parameters<typeof boardState>) => (opts: { flow?: FlowView } = {}) =>
  mountPane(
    <>
      <Summary />
      <Initiatives />
    </>,
    boardState(...args),
    opts,
  );

const row = (id: string) => document.querySelector<HTMLElement>(`tr[data-init="${id}"]`)!;
const cells = (id: string) => [...row(id).querySelectorAll("td")].map((td) => td.textContent);

describe("Initiatives pane", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("says so when no initiative is active", async () => {
    await mount()();
    expect(screen.getByText("No active initiatives")).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("0 None active");
  });

  it("rolls flow initiatives up with health, progress, keys, slots and attention", async () => {
    const tree = [
      ticket(12, { status: "running", workers: [worker("w-12", { status: "running" })] }),
      ticket(13, { status: "idle", lastProgressAt: minsAgo(50) }),
      ticket(40, { issue: "acme/ledger#40", label: "ledger#40", repo: "acme/ledger" }),
    ];
    const flow = flowWith([rollup("run-1")], [node(12, "run-1"), node(13, "run-1")]);
    await mount({ flow: true, tree })({ flow });
    expect(cells("run-1")).toEqual([
      "Initiative run-1run-1 · epic widgets#100Ticket 12",
      "Advancing",
      "2/6 done · 1 running · 1 idle · 2 ready",
      "widgets#12#13",
      "2",
      "widgets#13 idle 50m",
      "›",
    ]);
    expect(row("run-1").querySelector(".ini-bar .g-done")).toHaveStyle({ transform: `scaleX(${2 / 6})` });
    expect(cells("repo:acme/ledger").slice(0, 3)).toEqual(["acme/ledgerrepoTicket 40 · idle 10m", "Idle", "1 open · 1 idle"]);
    expect(screen.getByTestId("summary")).toHaveTextContent(/^2$/);
  });

  it("marks partial totals as lower bounds and never fills a bar for an unknown total", async () => {
    const progress = { ...rollup("x").progress, moreSubIssues: true, total: 3 };
    const tree = [ticket(12), ticket(13), ticket(40, { repo: "acme/ledger", issue: "acme/ledger#40" })];
    const flow = flowWith([rollup("run-1", { progress })], [node(12, "run-1"), node(13, "run-1")]);
    await mount({ flow: true, tree })({ flow });
    expect(cells("run-1")[2]).toContain("2/6+ done");
    expect(row("repo:acme/ledger").querySelector(".ini-bar")).toBeNull();
  });

  it.each([
    [81, "a", "PR 1/1", 1],
    [81, "b", "PR 1/1", 2],
    [82, "a", "PR 1/1", 2],
    [81, "a", "PR 2/2", 2],
  ] as const)("shows a shared CI wait once only for an identical PR (%s, %s, %s)", async (number, head, step, count) => {
    const readiness = { checks: "pending" };
    const tree = [
      ticket(12, {
        pr: pr(81, { head: "a", readiness }),
        workers: [worker("w", { label: "widgets#12 " + step, pr: pr(number, { head, readiness }) })],
      }),
      ticket(13, { status: "running" }),
    ];
    await mount({ tree })();
    const reason = row("repo:acme/widgets").querySelector<HTMLElement>(".ini-why")!;
    expect(reason.textContent?.match(/Waiting for CI/g)).toHaveLength(count);
    expect(reason.title.match(/Waiting for CI/g)).toHaveLength(2);
    expect(reason).toHaveTextContent("Ticket 13");
  });

  it("counts a run's skipped members apart from its waiting ones", async () => {
    const graphDone = Array.from({ length: 10 }, (_, i) => `acme/widgets#${i + 1}`);
    const progress = { done: 10, total: 12, running: 0, blocked: 0, failed: 0, needsYou: 0, idle: 1, paused: 0, waiting: 0, ready: 0, skipped: 1, graphWaiting: [], graphReady: [], graphDone, graphSkipped: ["acme/widgets#11"] };
    const flow = flowWith([rollup("run-1", { progress })], [node(12, "run-1")]);
    await mount({ flow: true, tree: [ticket(12)] })({ flow });
    expect(cells("run-1")[2]).toBe("10/12 done · 1 idle · 1 skipped");
    expect(row("run-1").querySelector(".ini-bar .g-done")).toHaveStyle({ transform: `scaleX(${10 / 12})` });
  });

  it("flags a blocked initiative first and raises a blocker in the summary bar", async () => {
    const tree = [ticket(12), ticket(30, { issue: "acme/gizmo#30", label: "gizmo#30", repo: "acme/gizmo" })];
    const cards = [card({ id: "c1", kind: "blocker", text: "Sign in again", ticket: "th-30", label: "gizmo#30" })];
    await mount({ tree, cards })();
    const ids = [...document.querySelectorAll<HTMLElement>("tbody tr[data-init]")].map((r) => r.dataset.init);
    expect(ids).toEqual(["repo:acme/gizmo", "repo:acme/widgets"]);
    expect(within(row("repo:acme/gizmo")).getByText("Blocked on you")).toBeInTheDocument();
    const ask = within(row("repo:acme/gizmo")).getByRole("button", { name: "View the blocker for gizmo#30 in Needs you" });
    expect(ask).toHaveTextContent("gizmo#30 blocker");
    expect(ask).toHaveAttribute("data-tone", "fail");
    expect(row("repo:acme/gizmo").querySelector(".ini-c-att")).not.toHaveTextContent("Sign in again");
    expect(screen.getByTestId("summary")).toHaveTextContent("2 1 blocked blocker");
  });

  it("links each ask on one initiative back to Needs you without repeating its prompt", async () => {
    const tree = [ticket(12), ticket(14)];
    const cards = [
      card({ id: "c1", ticket: "th-12", label: "widgets#12", text: "Merge https://github.com/acme/widgets/pull/81 at d4db97c?" }),
      card({ id: "c2", ticket: "th-14", label: "widgets#14", text: "Which export format should ship?", options: ["csv", "json"] }),
    ];
    await mount({ tree, cards })();
    const att = row("repo:acme/widgets").querySelector<HTMLElement>(".ini-c-att")!;
    const links = within(att).getAllByRole("button");
    expect(links.map((b) => b.getAttribute("aria-label"))).toEqual(["View the decision for widgets#12 in Needs you", "View the decision for widgets#14 in Needs you"]);
    expect(links.map((b) => b.dataset.ask)).toEqual(["c1", "c2"]);
    expect(att).not.toHaveTextContent("Merge");
    expect(att).not.toHaveTextContent("export format");
  });

  it("lists only the tickets its ask links do not already name", async () => {
    const cards = [card({ id: "c1", ticket: "th-12", label: "widgets#12", text: "Which export format should ship?", options: ["csv", "json"] })];
    await mount({ tree: [ticket(12), ticket(14), ticket(15)], cards })();
    const open = row("repo:acme/widgets").querySelector<HTMLElement>(".ini-c-open")!;
    expect([...open.querySelectorAll(".ini-key")].map((k) => k.textContent)).toEqual(["widgets#14", "#15"]);
    expect(open).toHaveAttribute("title", "widgets#12, #14, #15");
  });

  it("numbers two asks on one ticket so each link names its own card", async () => {
    const cards = [
      card({ id: "c1", ticket: "th-12", label: "widgets#12", text: "Merge https://github.com/acme/widgets/pull/81 at d4db97c?" }),
      card({ id: "c2", ticket: "th-12", label: "widgets#12", text: "Which export format should ship?", options: ["csv", "json"] }),
    ];
    await mount({ tree: [ticket(12)], cards })();
    const links = within(row("repo:acme/widgets").querySelector<HTMLElement>(".ini-c-att")!).getAllByRole("button");
    expect(links.map((b) => b.getAttribute("aria-label"))).toEqual(["View the decision for widgets#12 (1) in Needs you", "View the decision for widgets#12 (2) in Needs you"]);
    expect(links.map((b) => b.textContent)).toEqual(["widgets#12 decision 1", "widgets#12 decision 2"]);
  });

  it("shows a stall badge once every ticket has been silent past the threshold", async () => {
    const tree = [ticket(12, { lastProgressAt: minsAgo(300) }), ticket(13, { lastProgressAt: minsAgo(320), parentIssue: "acme/widgets#12" })];
    await mount({ tree })();
    const r = row("epic:acme/widgets#12");
    expect(within(r).getByText("Stalled")).toBeInTheDocument();
    expect(r.querySelector(".ini-c-health")).toHaveTextContent(/^Stalled 5h$/);
    expect(r.querySelector(".ini-why")).toHaveTextContent("widgets#12 (5h), widgets#13 (5h) · no workers");
    expect(r.querySelector(".ini-why")).not.toHaveClass("peek");
    expect(r.querySelector(".ini-c-att")).toHaveTextContent("Silent 5h (widgets#12/#13) · no card");
    expect(r.querySelector(".ini-att")).toHaveClass("a-stall");
    expect(screen.getByTestId("summary")).toHaveTextContent(/^1 1 stalled$/);
  });

  it.each([
    ["a waiting worker as waiting", { workers: [worker("w-12", { status: "waiting" })] }, "Waiting", "1 open · 1 waiting"],
    ["a waiting ticket thread as waiting", { status: "waiting" }, "Waiting", "1 open · 1 waiting"],
    ["a launching ticket thread as advancing", { status: "launching" }, "Advancing", "1 open · 1 running"],
  ])("shows %s past the stall threshold", async (_, live, word, progress) => {
    await mount({ tree: [ticket(12, { lastProgressAt: minsAgo(300), ...live })] })();
    expect(cells("repo:acme/widgets").slice(1, 3)).toEqual([word, progress]);
  });

  it("takes health and ticket counts from the live tree when the cached rollup lags, counting a newly ticketed member once", async () => {
    const stale = rollup("run-1", {
      progress: { done: 2, total: 5, running: 0, blocked: 0, failed: 0, needsYou: 0, idle: 1, paused: 0, waiting: 2, ready: 1, graphDone: ["acme/widgets#1", "acme/widgets#2"], graphWaiting: ["acme/widgets#12", "acme/widgets#14"], graphReady: ["acme/widgets#15"], skipped: 0, graphSkipped: [] },
      health: { state: "stalled", stalledMins: 300, reason: "Silent 5h" },
    });
    const tree = [ticket(12, { status: "running", lastProgressAt: minsAgo(300) })];
    const flow = flowWith([stale], [node(12, "run-1")]);
    await mount({ flow: true, tree })({ flow });
    expect(cells("run-1").slice(1, 3)).toEqual(["Advancing", "2/5 done · 1 running · 1 waiting · 1 ready"]);
    const d = dispatchOf(tree, [], new FlowIndex(flow), { stallThresholdMins: 240, now: NOW });
    expect(d.groups.find((g) => g.id === "run-1")?.stall).toBeNull();
  });

  it("counts a failed worker beside a live one as failed and blocks the initiative", async () => {
    const workers = [worker("w-1", { status: "failed" }), worker("w-2", { status: "running" })];
    await mount({ tree: [ticket(12, { lastProgressAt: minsAgo(300), workers })] })();
    expect(cells("repo:acme/widgets").slice(1, 3)).toEqual(["Blocked", "Step 2/2 · 1 failed"]);
  });

  it("leaves a live epic watcher out of both liveness and counts", async () => {
    const tree = [
      ticket(20, { isEpicWatcher: true, status: "running", lastProgressAt: minsAgo(1) }),
      ticket(21, { parentIssue: "acme/widgets#20", lastProgressAt: minsAgo(300) }),
    ];
    await mount({ tree })();
    expect(cells("epic:acme/widgets#20").slice(1, 3)).toEqual(["Stalled 5h", "1 open · 1 idle"]);
  });

  it("keeps an old-slug epic watcher with its work before the flow answers", async () => {
    const tree = [
      ticket(20, { issue: "acme/gadgets#20", label: "gadgets#20", liveIssue: "acme/widgets#20", isEpicWatcher: true, lastProgressAt: minsAgo(1) }),
      ticket(21, { parentIssue: "acme/widgets#20", status: "running", lastProgressAt: minsAgo(1) }),
    ];
    await mount({ tree })();
    expect(document.querySelectorAll("tr[data-init]")).toHaveLength(1);
    expect(cells("epic:acme/widgets#20").slice(1, 3)).toEqual(["Advancing", "1 open · 1 running"]);
  });

  it("keeps old-slug and new-slug children with their watcher's run on a graph read before the rename", () => {
    const old = { id: "acme/gadgets#20", repo: "acme/gadgets" };
    const flow = flowWith([rollup("run-1", { epicId: "acme/gadgets#20", ticketThreads: ["th-20"] })], [node(20, "run-1", old), node(21, "run-1", { id: "acme/gadgets#21", repo: "acme/gadgets", parent: "acme/gadgets#20", ticket: null })]);
    const tree = [
      ticket(20, { issue: "acme/gadgets#20", liveIssue: "acme/widgets#20", isEpicWatcher: true }),
      ticket(22, { parentIssue: "acme/widgets#20" }),
      ticket(23, { issue: "acme/gadgets#23", liveIssue: "acme/widgets#23", parentIssue: "acme/gadgets#20", liveParentIssue: "acme/widgets#20" }),
      ticket(24, { parentIssue: "acme/gadgets#21", liveParentIssue: "acme/widgets#21" }),
    ];
    const d = dispatchOf(tree, [], new FlowIndex(flow), { stallThresholdMins: 240, now: NOW });
    expect(d.groups.map((g) => [g.id, g.rows.map((r) => r.t.thread)])).toEqual([["run-1", ["th-20", "th-22", "th-23", "th-24"]]]);
  });

  it("finds an old-slug watcher's run by its graph node and lets it win over a cached epic row", () => {
    const flow = flowWith(
      [rollup("run-1", { epicId: "acme/gadgets#20", ticketThreads: [] }), rollup("epic:acme/widgets#20", { kind: "epic", runId: null, epicId: "acme/widgets#20", ticketThreads: ["th-25", "th-30"] }), rollup("epic:acme/gadgets#20", { kind: "epic", runId: null, epicId: "acme/gadgets#20", ticketThreads: ["th-26"] })],
      [node(20, "run-1", { id: "acme/gadgets#20", repo: "acme/gadgets", ticket: null })],
    );
    const tree = [
      ticket(20, { issue: "acme/gadgets#20", liveIssue: "acme/widgets#20", isEpicWatcher: true }),
      ticket(22, { parentIssue: "acme/widgets#20" }),
      ticket(25, { parentIssue: "acme/widgets#20" }),
      ticket(26, { parentIssue: "acme/widgets#20" }),
      ticket(30, { issue: "PROJ-2", parentIssue: "PROJ-1", tracker: "jira", repo: null, label: "PROJ-2" }),
    ];
    const d = dispatchOf(tree, [], new FlowIndex(flow), { stallThresholdMins: 240, now: NOW });
    expect(Object.fromEntries(d.groups.map((g) => [g.id, g.rows.map((r) => r.t.thread)]))).toEqual({ "run-1": ["th-20", "th-22", "th-25", "th-26"], "epic:proj-1": ["th-30"] });
  });

  it("does not lend a watcher's unrelated initiative to the children of its epic", () => {
    const flow = flowWith([rollup("track:ui", { kind: "track", runId: null, epicId: null, ticketThreads: ["th-20"] })], []);
    const tree = [ticket(20, { isEpicWatcher: true }), ticket(22, { parentIssue: "acme/widgets#20" })];
    const d = dispatchOf(tree, [], new FlowIndex(flow), { stallThresholdMins: 240, now: NOW });
    expect(Object.fromEntries(d.groups.map((g) => [g.id, g.rows.map((r) => r.t.thread)]))).toEqual({ "track:ui": ["th-20"], "epic:acme/widgets#20": ["th-22"] });
  });

  it("nests a child under a sub-epic the cached graph knows only by its old slug", () => {
    const flow = flowWith(
      [rollup("run-1", { epicId: "acme/gadgets#20", ticketThreads: ["th-20"] })],
      [node(20, "run-1", { id: "acme/gadgets#20", repo: "acme/gadgets", subIssues: ["acme/gadgets#21"] }), node(21, "run-1", { id: "acme/gadgets#21", repo: "acme/gadgets", parent: "acme/gadgets#20", rootEpic: "acme/gadgets#20", title: "Sub-epic", ticket: null }), node(21, null, { state: null, ticket: null })],
    );
    const tree = [
      ticket(20, { issue: "acme/gadgets#20", liveIssue: "acme/widgets#20", isEpicWatcher: true }),
      ticket(24, { parentIssue: "acme/gadgets#21", liveParentIssue: "acme/widgets#21" }),
    ];
    const fx = new FlowIndex(flow);
    const d = dispatchOf(tree, [], fx, { stallThresholdMins: 240, now: NOW });
    const g = issueLayout(d, "initiative", { fx, cards: [], tree }).groups.find((x) => x.id === "run-1")!;
    expect(g.items.map((x) => (x.sub ? `sub ${x.sub.ref}` : `${x.r?.t.thread} ${x.r?.rel}`))).toEqual(["th-20 null", "sub acme/gadgets#21", "th-24 nested"]);
  });

  it("finds an old-slug card's node by its live ref when the graph knows only the new slug", () => {
    const fx = new FlowIndex(flowWith([rollup("run-1")], [node(41, "run-1", { ticket: null, unlocks: ["acme/widgets#42"] })]));
    const tree = [ticket(41, { thread: "th-41", issue: "acme/gadgets#41", liveIssue: "acme/widgets#41" })];
    expect(fx.nodeOf(card({ ticket: "th-41", flow: null }), tree)?.id).toBe("acme/widgets#41");
  });

  it("holds an old-slug ticket's live ref so the rollup does not count it again from the graph", () => {
    const tree = [ticket(41, { issue: "acme/gadgets#41", liveIssue: "acme/widgets#41" })];
    const d = dispatchOf(tree, [], new FlowIndex(null), { stallThresholdMins: 240, now: NOW });
    expect([...d.held]).toEqual(expect.arrayContaining(["acme/gadgets#41", "acme/widgets#41"]));
  });

  it("counts an epic ticket whose run closed as work, though its epic_run gate stays", async () => {
    const tree = [
      ticket(20, { gate: "epic_run", status: "running", lastProgressAt: minsAgo(1) }),
      ticket(21, { parentIssue: "acme/widgets#20", lastProgressAt: minsAgo(300) }),
    ];
    await mount({ tree })();
    expect(cells("epic:acme/widgets#20").slice(1, 3)).toEqual(["Advancing", "2 open · 1 running · 1 idle"]);
  });

  it("names only the silent work, not a recently idle watcher, in the stall note", async () => {
    const tree = [
      ticket(20, { isEpicWatcher: true, lastProgressAt: minsAgo(1) }),
      ticket(21, { parentIssue: "acme/widgets#20", lastProgressAt: minsAgo(300) }),
    ];
    await mount({ tree })();
    expect(row("epic:acme/widgets#20").querySelector(".ini-c-att")).toHaveTextContent("Silent 5h (widgets#21) · no card");
  });

  it.each([
    ["blocker", "Blocked on you", "Schema conflict"],
    ["gate", "Needs you", undefined],
  ])("keeps a project's status and reason when a filter hides the %s they come from", async (kind, word, why) => {
    const tree = [ticket(12), ticket(13)];
    const cards = [card({ id: "b1", kind, text: "Which schema?", ticket: "th-12", label: "widgets#12", ...(why && { cause: why }) })];
    const { user } = await mountPane(
      <FilterProvider storage={null}>
        <FilterBar />
        <Initiatives />
      </FilterProvider>,
      boardState({ tree, cards }),
      {},
    );
    const said = () => [cells("repo:acme/widgets")[1], row("repo:acme/widgets").querySelector(".ini-why")?.textContent];
    expect(said()).toEqual([word, why]);
    await user.type(screen.getByRole("searchbox", { name: "Search the board" }), "widgets#13");
    await act(async () => void (await vi.advanceTimersByTimeAsync(200)));
    expect(row("repo:acme/widgets").querySelector(".ini-ask")).toBeNull();
    expect(said()).toEqual([word, why]);
  });

  it("holds a project's reason with its status while focus is in the table", async () => {
    const { emit } = await mount({ tree: [ticket(12, { status: "running" })] })();
    const said = () => [cells("repo:acme/widgets")[1], row("repo:acme/widgets").querySelector(".ini-why")?.textContent];
    const go = row("repo:acme/widgets").querySelector<HTMLButtonElement>(".ini-go")!;
    const before = said();
    expect(before).toEqual(["Advancing", "Ticket active · Ticket 12"]);
    act(() => go.focus());
    await emit(boardState({ rev: 2, tree: [ticket(12, { status: "running", workers: [worker("w-1", { status: "failed" })] })] }));
    expect(said()).toEqual(before);
    act(() => go.blur());
    for (const ms of [0, 1000]) await act(async () => void (await vi.advanceTimersByTimeAsync(ms)));
    expect(said()).toEqual(["Blocked", "Worker failed · Ticket 12"]);
  });

  it("judges a filtered group's stall by all of its tickets", () => {
    const tree = [ticket(12, { status: "running" }), ticket(13, { lastProgressAt: minsAgo(300) })];
    const d = dispatchOf(tree, [], new FlowIndex(null), { stallThresholdMins: 240, now: NOW, keep: (t) => t.label === "widgets#13" });
    expect(d.groups.map((g) => [g.rows.length, g.all.length, g.stall])).toEqual([[1, 2, null]]);
  });

  it("drops a cached graph member that gained a ticket in another initiative", async () => {
    const progress = { done: 2, total: 5, running: 0, blocked: 0, failed: 0, needsYou: 0, idle: 0, paused: 0, waiting: 1, ready: 0, graphWaiting: ["acme/widgets#14"], graphReady: [], graphDone: ["acme/widgets#1", "acme/widgets#2"], skipped: 0, graphSkipped: [] };
    const flow = flowWith([rollup("run-1", { progress }), rollup("run-2")], [node(12, "run-1"), node(14, "run-2")]);
    const tree = [ticket(12, { status: "running" }), ticket(14, { status: "running" })];
    await mount({ flow: true, tree })({ flow });
    expect(cells("run-1")[2]).toBe("2/5 done · 1 running");
    expect(row("run-1").querySelector(".ini-bar .g-done")).toHaveStyle({ transform: "scaleX(0.4)" });
  });

  it("blocks the initiative of a stuck launch with an open card", async () => {
    const cards = [card({ id: "r1", kind: "report", text: "never joined", ticket: "th-12", label: "widgets#12" })];
    await mount({ tree: [ticket(12, { status: "stuck", lastProgressAt: minsAgo(300) })], cards })();
    expect(cells("repo:acme/widgets")[1]).toBe("Blocked");
  });

  it("leaves no stall badge on a filtered group whose hidden ticket failed", () => {
    const tree = [ticket(12, { lastProgressAt: minsAgo(300) }), ticket(13, { status: "failed", lastProgressAt: minsAgo(300) })];
    const d = dispatchOf(tree, [], new FlowIndex(null), { stallThresholdMins: 240, now: NOW, keep: (t) => t.label === "widgets#12" });
    expect(d.groups.map((g) => [g.attention, g.stall])).toEqual([[false, null]]);
  });

  it("takes a threadless stuck launch's health from its report", async () => {
    const cards = [card({ id: "r1", kind: "report", text: "never joined", ticket: null, label: "widgets#12" })];
    await mount({ tree: [ticket(12, { thread: null, status: "stuck", lastProgressAt: minsAgo(300) })], cards })();
    expect(cells("repo:acme/widgets").slice(1, 3)).toEqual(["Blocked", "1 open · 1 failed"]);
  });

  it("keeps an earlier attempt's report off a new launch of the same label", async () => {
    const cards = [card({ id: "r1", kind: "report", text: "never joined", ticket: null, label: "widgets#12" })];
    await mount({ tree: [ticket(12, { thread: null, status: "launching", lastProgressAt: minsAgo(1) })], cards })();
    expect(cells("repo:acme/widgets")[1]).toBe("Advancing");
  });

  it("moves a cached done member that gained a ticket out of done", async () => {
    const base = rollup("run-1");
    const flow = flowWith([{ ...base, progress: { ...base.progress, graphDone: ["acme/widgets#1", "acme/widgets#12"] } }], [node(12, "run-1")]);
    await mount({ flow: true, tree: [ticket(12, { status: "running" })] })({ flow });
    expect(cells("run-1")[2]).toBe("1/5 done · 1 running · 2 ready");
    const tree = [ticket(12, { status: "running" })];
    const d = dispatchOf(tree, [], new FlowIndex(flow), { stallThresholdMins: 240, now: NOW });
    const g = issueLayout(d, "initiative", { fx: new FlowIndex(flow), cards: [], tree }).groups.find((x) => x.id === "run-1")!;
    expect(tixTally(g, "initiative")).toBe("1 ticket · 1 running · 1/5 done");
  });

  it("puts standalone work in the footer and leaves it out of the active count", async () => {
    const tree = [ticket(5, { repo: null, issue: null, label: "chore", title: "Tidy up" })];
    await mount({ tree })();
    const foot = document.querySelector("tfoot")!;
    expect(within(foot).getByText("Standalone")).toBeInTheDocument();
    expect(within(foot).getByText("non-initiative")).toBeInTheDocument();
    expect(foot.querySelector(".ini-c-prog")).toHaveTextContent(/^1 open/);
    expect(screen.getByTestId("summary")).toHaveTextContent("0 None active");
  });

  it("keeps the standalone ticket count beside a step that stands in for it", async () => {
    await mount({ tree: [ticket(5, { repo: null, issue: null, label: "chore", status: "running", progress: { step: 2, of: 3, merged: 1 } })] })();
    const foot = document.querySelector("tfoot")!;
    expect(foot.querySelector(".ini-c-prog")).toHaveTextContent(/^Step 2\/3/);
    expect(within(foot).getByText("non-initiative · 1 ticket")).toBeInTheDocument();
  });

  it("names a launch offer for the initiative as needing you", async () => {
    const tree = [ticket(12)];
    const offer = card({ id: "c9", ticket: null, label: null, text: "Launch widgets#14?", options: ["launch"], flow: { repo: "acme/widgets", number: 14, label: "widgets#14", url: "", title: "", key: "acme/widgets#14" } });
    const flow = flowWith([rollup("run-1", { health: { state: "queued", reason: "" } })], [node(12, "run-1"), node(14, "run-1", { ticket: null })]);
    await mount({ flow: true, tree, cards: [offer] })({ flow });
    expect(within(row("run-1")).getByText("Needs you")).toBeInTheDocument();
    expect(screen.getByTestId("summary")).toHaveTextContent("1 1 needs you gate");
  });

  it("notes a stale GitHub sync above the table", async () => {
    const flow = flowWith([rollup("run-1")], [node(12, "run-1")], { stale: true });
    await mount({ flow: true, tree: [ticket(12)] })({ flow });
    expect(screen.getByText("GitHub sync 5m ago")).toBeInTheDocument();
    const at = flow.syncedAt!;
    expect(screen.getByText("GitHub sync 5m ago")).toHaveAttribute("title", `Last GitHub sync ${stamp(at)}. Live ticket state is current.`);
    expect(screen.getByText("GitHub sync 5m ago").title).not.toContain(at);
  });

  it("inspects an initiative from its button or a row click and marks the row", async () => {
    const { user, inspected } = await mount({ tree: [ticket(12), ticket(30, { repo: "acme/gizmo", issue: "acme/gizmo#30" })] })();
    await user.click(screen.getByRole("button", { name: "Inspect acme/widgets" }));
    expect(inspected).toEqual([{ kind: "init", key: "repo:acme/widgets" }]);
    expect(row("repo:acme/widgets")).toHaveAttribute("data-inspected", "true");
    expect(screen.getByRole("button", { name: "Inspect acme/widgets" })).toHaveAttribute("aria-pressed", "true");
    await user.click(row("repo:acme/gizmo").querySelector(".ini-txt")!);
    expect(inspected.at(-1)).toEqual({ kind: "init", key: "repo:acme/gizmo" });
    expect(row("repo:acme/widgets")).not.toHaveAttribute("data-inspected");
  });

  it("ignores flow initiatives while the board has flow off", async () => {
    await mount({ tree: [ticket(12)] })({ flow: flowWith([rollup("run-1")], [node(12, "run-1")]) });
    expect(row("repo:acme/widgets")).toBeInTheDocument();
    expect(document.querySelector('tr[data-init="run-1"]')).toBeNull();
  });

  it("reflows by container width, hiding columns and then stacking rows", () => {
    const css = readFileSync(resolve(__dirname, "initiatives.css"), "utf8");
    const blocks = new Map([...css.matchAll(/@container pane \(([^)]+)\) \{([\s\S]*?)\n\}/g)].map((m) => [m[1], m[2] ?? ""]));
    expect(blocks.get("max-width: 960px")).toMatch(/\.ini-tab :is\(\.ini-c-open, \.ini-c-slots\) \{ display: none; \}/);
    expect(blocks.get("max-width: 640px")).toMatch(/\.ini-tab tr\[data-init\] \{[^}]*display: grid/);
    expect(blocks.get("max-width: 640px")).toMatch(/\.ini-tab tr\[data-init\] > td:is\(\.ini-c-open, \.ini-c-slots\) \{ display: none; \}/);
    expect(blocks.get("max-width: 1120px")).not.toMatch(/\.ini-g-mile/);
    expect(blocks.get("max-width: 880px")).toMatch(/\.ini-glance :is\(td, th\)\.ini-g-mile, \.ini-glance \.ini-g-cap \{ display: none; \}/);
  });
});

describe("Needs investigation", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const group = () => screen.queryByRole("region", { name: /^Needs investigation/ });
  const why = (text: string) => within(group()!).getByText(text).closest(".ini-inv-why");
  const items = () => [...document.querySelectorAll<HTMLElement>(".ini-inv-row")].map((li) => [li.dataset.inv, li.querySelector(".ini-inv-why")?.textContent, li.querySelector(".ini-inv-name")?.textContent, li.querySelector(".ini-inv-work")?.textContent]);

  it("lists an initiative silent for hours with no card, but not a healthy watcher, a paused ticket, a gated one or advancing work", async () => {
    const tree = [
      ticket(20, { isEpicWatcher: true, lastProgressAt: minsAgo(600) }),
      ticket(21, { parentIssue: "acme/widgets#20", lastProgressAt: minsAgo(42 * 60) }),
      ticket(22, { parentIssue: "acme/widgets#20", lastProgressAt: minsAgo(50 * 60), paused: true, status: "paused" }),
      ticket(30, { repo: "acme/gizmo", issue: "acme/gizmo#30", label: "gizmo#30", lastProgressAt: minsAgo(600), gate: "review" }),
      ticket(40, { repo: "acme/ledger", issue: "acme/ledger#40", label: "ledger#40", status: "running", lastProgressAt: minsAgo(600) }),
      ticket(50, { repo: "acme/spool", issue: "acme/spool#50", label: "spool#50", isEpicWatcher: true, lastProgressAt: minsAgo(900) }),
    ];
    await mount({ tree })();
    expect(group()).toBeInTheDocument();
    expect(items()).toEqual([["silent:epic:acme/widgets#20", "Silent 42h", "Ticket 20", "widgets#21"]]);
    expect(why("Silent 42h")).toHaveAttribute("title", "No progress and no open card for 42h");
    expect(why("Silent 42h")?.querySelector("[data-mark]")).toHaveAttribute("data-mark", "pause");
    expect(row("repo:acme/ledger")).toBeInTheDocument();
    expect(cells("repo:acme/ledger")[1]).toBe("Advancing");
    expect(screen.getByTestId("summary")).toHaveTextContent(/^4 1 stalled$/);
  });

  it("collapses when everything is clear", async () => {
    await mount({ tree: [ticket(12, { status: "running" }), ticket(13, { lastProgressAt: minsAgo(30) })] })();
    expect(group()).toBeNull();
    expect(document.querySelector(".ini-inv")).toBeNull();
    expect(screen.getByTestId("summary")).toHaveTextContent(/^1$/);
  });

  it("shows failed, stuck and high-impact blocker signals once each, with impact, and leaves a contained blocker to Needs you", async () => {
    const tree = [
      ticket(12, { status: "failed", lastProgressAt: minsAgo(180) }),
      ticket(13, { lastProgressAt: minsAgo(5) }),
      ticket(14, { thread: null, status: "stuck", lastProgressAt: minsAgo(90) }),
      ticket(15, { status: "failed", lastProgressAt: minsAgo(60) }),
      ticket(30, { repo: "acme/gizmo", issue: "acme/gizmo#30", label: "gizmo#30" }),
    ];
    const cards = [
      card({ id: "r14", kind: "report", text: "never joined", ticket: null, label: "widgets#14" }),
      card({ id: "b13", kind: "blocker", text: "Sign in again", ticket: "th-13", label: "widgets#13" }),
      card({ id: "b15", kind: "escalate", text: "Tests fail", ticket: "th-15", label: "widgets#15" }),
      card({ id: "b30", kind: "blocker", text: "Sign in again", ticket: "th-30", label: "gizmo#30" }),
    ];
    const flow = flowWith(
      [rollup("run-1"), rollup("run-2", { name: "Storefront" })],
      [
        node(12, "run-1", { unlocks: ["acme/widgets#16"] }),
        node(13, "run-1", { unlocks: ["acme/widgets#62", "acme/widgets#63"] }),
        node(14, "run-1"),
        node(15, "run-1"),
        node(16, "run-1", { ticket: null }),
        node(62, "run-1", { ticket: null, unlocks: ["acme/widgets#60"] }),
        node(63, "run-1", { ticket: null, state: "closed", unlocks: ["acme/widgets#61"] }),
        node(60, "run-2", { ticket: null }),
        node(61, "run-2", { ticket: null }),
        node(30, null, { id: "acme/gizmo#30", repo: "acme/gizmo", unlocks: ["acme/gizmo#31"] }),
        node(31, null, { id: "acme/gizmo#31", repo: "acme/gizmo", ticket: null, state: "closed" }),
      ],
    );
    await mount({ flow: true, tree, cards })({ flow });
    expect(items()).toEqual([
      ["blocker:th-13", "Blocker · 30m", "Initiative run-1", "widgets#13 · Holds 2 issues · reaches Storefront"],
      ["failed:th-12", "Failed · 3h", "Initiative run-1", "widgets#12 · Holds 1 issue"],
      ["stuck:pending:widgets#14", "Launch stuck · 1h", "Initiative run-1", "widgets#14"],
      ["failed:th-15", "Failed · 1h", "Initiative run-1", "widgets#15"],
    ]);
    const blocker = document.querySelector<HTMLElement>('[data-inv="blocker:th-13"]')!;
    expect(within(blocker).getByRole("button", { name: "Open the ask on widgets#13" })).toBeInTheDocument();
    expect(within(blocker).getByRole("button", { name: "Trace widgets#13 on the dependency graph" })).toBeInTheDocument();
    expect(within(document.querySelector<HTMLElement>('[data-inv="failed:th-12"]')!).queryByRole("button", { name: /^Open the ask/ })).toBeNull();
    expect(document.querySelector('[data-inv^="silent:"]')).toBeNull();
  });

  it("opens the ask, the ticket or the initiative from the keyboard", async () => {
    const tree = [
      ticket(12, { status: "failed", lastProgressAt: minsAgo(180), workers: [] }),
      ticket(14, { thread: null, status: "stuck", lastProgressAt: minsAgo(90) }),
      ticket(20, { repo: "acme/ledger", issue: "acme/ledger#20", label: "ledger#20", lastProgressAt: minsAgo(300) }),
      ticket(21, { repo: "acme/ledger", issue: "acme/ledger#21", label: "ledger#21", lastProgressAt: minsAgo(400) }),
    ];
    const cards = [card({ id: "r14", kind: "report", text: "never joined", ticket: null, label: "widgets#14" })];
    const { user, inspected } = await mount({ tree, cards })();
    const ask = screen.getByRole("button", { name: "Open the ask on widgets#14" });
    ask.focus();
    await user.keyboard("{Enter}");
    expect(inspected.at(-1)).toEqual({ kind: "card", key: "r14" });
    screen.getByRole("button", { name: "Inspect widgets#12 in acme/widgets" }).focus();
    await user.keyboard(" ");
    expect(inspected.at(-1)).toEqual({ kind: "ticket", key: "th-12", worker: null, card: null });
    await user.click(screen.getByRole("button", { name: "Inspect ledger#20/#21 in acme/ledger" }));
    expect(inspected.at(-1)).toEqual({ kind: "init", key: "repo:acme/ledger" });
    expect(document.querySelector('[data-inv="silent:repo:acme/ledger"]')).toHaveAttribute("data-inspected", "true");
    await user.click(document.querySelector('[data-inv="stuck:pending:widgets#14"] .ini-inv-why')!);
    expect(inspected).toHaveLength(4);
  });

  it("names a failed worker beside a live one and inspects that worker", async () => {
    const workers = [worker("w-1", { status: "failed", label: "widgets#12 PR 1/2", upAt: minsAgo(300) }), worker("w-2", { status: "running", upAt: minsAgo(3), gate: "review" })];
    const cards = [
      card({ id: "g2", kind: "gate", ticket: "th-12", label: "widgets#12", worker: { thread: "w-2", label: "widgets#12 PR 2/2", link: null, gate: "review" } }),
      card({ id: "g0", kind: "gate", ticket: "th-12", label: "widgets#12", text: "Release widgets?" }),
    ];
    const { user, inspected } = await mount({ tree: [ticket(12, { lastProgressAt: minsAgo(3), workers })], cards })();
    expect(items()).toEqual([["failed:th-12", "Worker failed · 5h", "acme/widgets", "widgets#12 PR 1/2"]]);
    await user.click(screen.getByRole("button", { name: "Inspect widgets#12 PR 1/2 in acme/widgets" }));
    expect(inspected.at(-1)).toEqual({ kind: "ticket", key: "th-12", worker: "w-1", card: null });
    expect(screen.queryByRole("button", { name: /^Open the ask/ })).toBeNull();
  });

  it("does not take an unread thread's missing state for silence, and shows no impact or trace without graph data", async () => {
    await mount({ tree: [ticket(12, { status: "unknown", lastProgressAt: minsAgo(600) })] })();
    expect(group()).toBeNull();
    await mount({ tree: [ticket(30, { repo: "acme/gizmo", issue: "acme/gizmo#30", label: "gizmo#30", lastProgressAt: minsAgo(600) })] })();
    expect(items()).toEqual([["silent:repo:acme/gizmo", "Silent 10h", "acme/gizmo", "gizmo#30"]]);
    expect(screen.queryByRole("button", { name: /^Trace / })).toBeNull();
  });

  it("drops an item when its work recovers", async () => {
    const tree = [ticket(12, { lastProgressAt: minsAgo(300) })];
    const { emit } = await mount({ tree })();
    expect(items()).toHaveLength(1);
    await emit(boardState({ tree: [ticket(12, { status: "running", lastProgressAt: minsAgo(0) })], rev: 2 }));
    expect(group()).toBeNull();
    expect(cells("repo:acme/widgets")[1]).toBe("Advancing");
  });

  it("stops the clock at the last read while the board is offline", async () => {
    const { sources } = await mount({ tree: [ticket(12, { lastProgressAt: minsAgo(300) })] })();
    await act(async () => {
      sources.last().fail();
      await vi.advanceTimersByTimeAsync(0);
    });
    await act(async () => void (await vi.advanceTimersByTimeAsync(2 * 3600_000)));
    expect(items()).toEqual([["silent:repo:acme/widgets", "Silent 5h", "acme/widgets", "widgets#12"]]);
    expect(within(group()!).getByText("Board offline · times as of 2h ago")).toBeInTheDocument();
    expect(cells("repo:acme/widgets")[1]).toBe("Stalled 5h");
  });

  it("lists an idle escalation with its ask, but not a recovered one or an agent's report", async () => {
    const tree = [ticket(12, { status: "running", lastProgressAt: minsAgo(40) }), ticket(13, { lastProgressAt: minsAgo(20) }), ticket(14, { lastProgressAt: minsAgo(20) })];
    const cards = [
      card({ id: "r12", kind: "report", text: "Progress: 3 of 5 merged", ticket: "th-12", label: "widgets#12", at: minsAgo(20) }),
      card({ id: "e13", kind: "escalate", text: "widgets#13 sat idle", ticket: "th-13", label: "widgets#13", at: minsAgo(30), escalation: { reason: "idle", idleSince: minsAgo(400), nudges: 2, thread: null, recovered: false } }),
      card({ id: "e14", kind: "escalate", text: "widgets#14 sat idle", ticket: "th-14", label: "widgets#14", escalation: { reason: "idle", idleSince: minsAgo(400), nudges: 2, thread: null, recovered: true } }),
    ];
    const flow = flowWith([], [node(14, null, { unlocks: ["acme/widgets#20"] }), node(20, null, { ticket: null })], { enabled: false });
    await mount({ tree, cards })({ flow });
    expect(items()).toEqual([["escalated:th-13", "Idle, escalated · 6h", "acme/widgets", "widgets#13"]]);
    expect(why("Idle, escalated · 6h")).toHaveAttribute("title", "Idle for 6h in total, and the watcher escalated it");
    expect(why("Idle, escalated · 6h")?.querySelector("[data-mark]")).toHaveAttribute("data-mark", "alert");
    expect(screen.getByRole("button", { name: "Open the ask on widgets#13" })).toBeInTheDocument();
  });

  it("lists no Silent row beside live work, even when that work has a card", async () => {
    const tree = [ticket(12, { lastProgressAt: minsAgo(600) }), ticket(13, { status: "running", gate: "review", lastProgressAt: minsAgo(5) })];
    await mount({ tree, cards: [card({ id: "g13", kind: "gate", ticket: "th-13", label: "widgets#13" })] })();
    expect(group()).toBeNull();
  });

  it("keeps a blocker whose own issue closed, and a flow-off graph's initiatives, out of the impact", async () => {
    const tree = [ticket(13), ticket(14)];
    const cards = [
      card({ id: "b13", kind: "blocker", text: "Sign in again", ticket: "th-13", label: "widgets#13" }),
      card({ id: "b14", kind: "blocker", text: "Sign in again", ticket: "th-14", label: "widgets#14" }),
    ];
    const flow = flowWith(
      [rollup("run-9", { name: "Delivery" })],
      [node(13, "run-9", { state: "closed", unlocks: ["acme/widgets#20"] }), node(14, "run-9", { unlocks: ["acme/widgets#20"] }), node(20, "run-9", { ticket: null })],
      { enabled: false },
    );
    await mount({ tree, cards })({ flow });
    expect(items()).toEqual([["blocker:th-14", "Blocker · 30m", "acme/widgets", "widgets#14 · Holds 1 issue"]]);
  });

  it("keeps Trace for a failed ticket whose issue closed", async () => {
    const flow = flowWith([], [node(12, null, { state: "closed", unlocks: ["acme/widgets#20"] }), node(20, null, { ticket: null })], { enabled: false });
    await mount({ tree: [ticket(12, { status: "failed", lastProgressAt: minsAgo(60) })] })({ flow });
    expect(items()).toEqual([["failed:th-12", "Failed · 1h", "acme/widgets", "widgets#12"]]);
    expect(screen.getByRole("button", { name: "Trace widgets#12 on the dependency graph" })).toBeInTheDocument();
  });

  it("times silence from silent tickets alone, past a sibling that paused or waits on CI", async () => {
    const tree = [
      ticket(12, { lastProgressAt: minsAgo(42 * 60) }),
      ticket(13, { status: "paused", paused: true, lastProgressAt: minsAgo(2) }),
      ticket(14, { lastProgressAt: minsAgo(500), workers: [worker("w-14", { pr: pr(80, { readiness: { checks: "pending" } }) })] }),
      ticket(17, { lastProgressAt: minsAgo(500), pr: pr(81, { state: "queued" }) }),
      ticket(18, { lastProgressAt: minsAgo(500), otherPrs: [pr(82, { readiness: { checks: "pending" } })] }),
      ticket(15, { thread: null, status: "idle", launch: "joining", lastProgressAt: minsAgo(500) }),
      ticket(16, { lastProgressAt: minsAgo(500), workers: [worker("w-16", { status: "unknown" })] }),
    ];
    await mount({ tree })();
    expect(items()).toEqual([["silent:repo:acme/widgets", "Silent 42h", "acme/widgets", "widgets#12"]]);
  });

  it("counts in the header every initiative its rows call stalled", async () => {
    const tree = [ticket(12, { lastProgressAt: minsAgo(300) }), ticket(13, { status: "paused", paused: true, lastProgressAt: minsAgo(2) })];
    await mount({ tree })();
    expect(document.querySelector('[data-init="repo:acme/widgets"]')).toHaveTextContent("Stalled");
    expect(screen.getByTestId("summary")).toHaveTextContent(/^1 1 stalled$/);
  });

  it("does not take a stale status read, on a ticket or its open worker, for silence", async () => {
    const stale = { since: minsAgo(30), error: "unavailable" };
    await mount({ tree: [ticket(12, { lastProgressAt: minsAgo(600), statusAt: minsAgo(600), statusStale: stale })] })();
    expect(group()).toBeNull();
    const tree = [
      ticket(12, { lastProgressAt: minsAgo(42 * 60) }),
      ticket(13, { lastProgressAt: minsAgo(500), statusStale: stale }),
      ticket(14, { lastProgressAt: minsAgo(500), workers: [worker("w-14", { statusStale: stale })] }),
      ticket(15, { lastProgressAt: minsAgo(500), workers: [worker("w-15", { done: true, statusStale: stale })] }),
    ];
    await mount({ tree })();
    expect(items()).toEqual([["silent:repo:acme/widgets", "Silent 8h", "acme/widgets", "widgets#12/#15"]]);
  });

  it("takes a ready that waits on checks, on a ticket or its open worker, as an expected wait", async () => {
    const wait = { pr: "acme/widgets#81", head: "d4db97c", since: minsAgo(400) };
    await mount({ tree: [ticket(12, { lastProgressAt: minsAgo(600), readyWait: wait })] })();
    expect(group()).toBeNull();
    const tree = [
      ticket(12, { lastProgressAt: minsAgo(42 * 60) }),
      ticket(13, { lastProgressAt: minsAgo(500), readyWait: { ...wait, since: null } }),
      ticket(14, { lastProgressAt: minsAgo(500), workers: [worker("w-14", { readyWait: wait })] }),
    ];
    await mount({ tree })();
    expect(items()).toEqual([["silent:repo:acme/widgets", "Silent 42h", "acme/widgets", "widgets#12"]]);
  });

  it("lists a busy stall the watcher raised, timed from its start, but not an agent's report or a wait on an answer", async () => {
    const tree = [
      ticket(12, { status: "running", busySince: minsAgo(300), upAt: minsAgo(400), lastProgressAt: minsAgo(60) }),
      ticket(13, { lastProgressAt: minsAgo(600) }),
      ticket(14, { lastProgressAt: minsAgo(600) }),
    ];
    const cards = [
      card({ id: "s12", kind: "report", text: "widgets#12 has been busy but sent nothing for 240 min", ticket: "th-12", label: "widgets#12", at: minsAgo(60), watch: { cause: "busyStall", since: minsAgo(300) } }),
      card({ id: "r13", kind: "report", text: "Progress: 3 of 5 merged", ticket: "th-13", label: "widgets#13", at: minsAgo(600) }),
      card({ id: "a14", kind: "report", text: "widgets#14 is waiting on an answer", ticket: "th-14", label: "widgets#14", at: minsAgo(500), watch: { cause: "awaitingAnswer", since: minsAgo(550) } }),
      card({ id: "s15", kind: "report", text: "widgets#15 has been busy", ticket: "th-15", label: "widgets#15", resolved: minsAgo(5), watch: { cause: "busyStall", since: minsAgo(300) } }),
    ];
    await mount({ tree: [...tree, ticket(15, { status: "running" })], cards })();
    expect(items()).toEqual([["stalled:th-12", "Stalled · 5h", "acme/widgets", "widgets#12"]]);
    expect(why("Stalled · 5h")).toHaveAttribute("title", "Busy with nothing sent for 5h");
    expect(why("Stalled · 5h")).toHaveClass("a-stall");
    expect(screen.getByRole("button", { name: "Open the ask on widgets#12" })).toBeInTheDocument();
    await act(async () => void screen.getByRole("button", { name: "Inspect widgets#12 in acme/widgets" }).click());
    expect(document.querySelector('[data-inv="stalled:th-12"]')).toHaveAttribute("data-inspected", "true");
  });

  it("lists a stall only for the busy spell it reports, not one the ticket ended, spoke past or started again", async () => {
    const tree = [
      ticket(12, { status: "running", busySince: minsAgo(180), upAt: minsAgo(400), lastProgressAt: minsAgo(60) }),
      ticket(13, { status: "running", busySince: minsAgo(300), upAt: minsAgo(30), lastProgressAt: minsAgo(30) }),
      ticket(14, { status: "running", busySince: minsAgo(5), upAt: minsAgo(400), lastProgressAt: minsAgo(5) }),
      ticket(15, { upAt: minsAgo(400), lastProgressAt: minsAgo(60) }),
    ];
    const stall = (id: string, n: number, since: number) => card({ id, kind: "report", ticket: `th-${n}`, label: `widgets#${n}`, at: minsAgo(60), watch: { cause: "busyStall", since: minsAgo(since) } });
    const cards = [stall("s12a", 12, 400), stall("s12b", 12, 180), stall("s13", 13, 300), stall("s14", 14, 400), stall("s15", 15, 400)];
    await mount({ tree, cards })();
    expect(items()).toEqual([["stalled:th-12", "Stalled · 3h", "acme/widgets", "widgets#12"]]);
  });

  it("does not judge silence while T3 is disconnected, and says so", async () => {
    const base = boardState();
    await mount({ tree: [ticket(12, { lastProgressAt: minsAgo(600) })], service: { ...base.service, t3: { connected: false, lastError: "refused" } } })();
    expect(items()).toEqual([]);
    expect(within(group()!).getByText("T3 is not connected, so thread states may be stale and silence is not judged")).toBeInTheDocument();
  });

  it("takes impact from the graph with flow off and marks a stale graph as last known", async () => {
    const tree = [ticket(13), ticket(12, { lastProgressAt: minsAgo(600) })];
    const cards = [card({ id: "b13", kind: "blocker", text: "Sign in again", ticket: "th-13", label: "widgets#13" })];
    const flow = flowWith([], [node(13, null, { unlocks: ["acme/widgets#20"] }), node(20, null, { ticket: null })], { enabled: false, stale: true });
    await mount({ tree, cards })({ flow });
    expect(items()[0]).toEqual(["blocker:th-13", "Blocker · 30m", "acme/widgets", "widgets#13 · Last known: holds 1 issue"]);
    expect(screen.getByRole("button", { name: "Trace widgets#13 on the dependency graph" })).toBeInTheDocument();
  });

  it("inspects a threadless stuck launch as its pending launch", async () => {
    const { user, inspected } = await mount({ tree: [ticket(14, { thread: null, status: "stuck", lastProgressAt: minsAgo(90) })] })();
    await user.click(screen.getByRole("button", { name: "Inspect widgets#14 in acme/widgets" }));
    expect(inspected.at(-1)).toEqual({ kind: "issue", key: "pending:widgets#14" });
  });

  it("keeps the investigation count in the summary beside a decision", async () => {
    const tree = [ticket(12, { lastProgressAt: minsAgo(300) }), ticket(30, { repo: "acme/gizmo", issue: "acme/gizmo#30", label: "gizmo#30" })];
    await mount({ tree, cards: [card({ id: "g1", kind: "gate", ticket: "th-30", label: "gizmo#30" })] })();
    expect(screen.getByTestId("summary")).toHaveTextContent(/^2 1 needs you · 1 stalled gate$/);
    expect(screen.getByRole("heading", { name: /^Needs investigation/ }).querySelector(".ini-inv-n")).toHaveTextContent(/^1$/);
    const gizmo = document.querySelector<HTMLElement>('tr[data-init="repo:acme/gizmo"]')!;
    expect(gizmo.querySelector(".ini-c-prog")).toHaveTextContent(/^1 open$/);
    expect(gizmo.querySelector(".ini-c-health")).toHaveTextContent("Needs you");
    expect(within(gizmo).getByRole("button", { name: "View the decision for gizmo#30 in Needs you" })).toBeInTheDocument();
  });

  it("narrows the group with the board filter", async () => {
    const tree = [
      ticket(12, { lastProgressAt: minsAgo(300) }),
      ticket(30, { repo: "acme/gizmo", issue: "acme/gizmo#30", label: "gizmo#30", title: "Gizmo crash", status: "failed", lastProgressAt: minsAgo(60) }),
    ];
    const { user } = await mountPane(
      <FilterProvider storage={null}>
        <FilterBar />
        <Summary />
        <Initiatives />
      </FilterProvider>,
      boardState({ tree }),
    );
    expect(items().map((x) => x[0])).toEqual(["failed:th-30", "silent:repo:acme/widgets"]);
    const box = screen.getByRole("searchbox", { name: "Search the board" });
    await user.type(box, "gizmo");
    await act(async () => void (await vi.advanceTimersByTimeAsync(200)));
    expect(items().map((x) => x[0])).toEqual(["failed:th-30"]);
    expect(screen.getByTestId("summary")).toHaveTextContent(/^1\/2 1 blocked blocker$/);
  });
});

describe("Initiatives in Glance", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const glance = (...args: Parameters<typeof boardState>) => (opts: { flow?: FlowView } = {}) =>
    mountPane(
      <GlanceContext.Provider value={true}>
        <Initiatives />
      </GlanceContext.Provider>,
      boardState(...args),
      opts,
    );
  const part = (id: string, cls: string) => row(id).querySelector<HTMLElement>(`.${cls}`)!;
  const said = (id: string) => part(id, "ini-g-done").querySelector(".sr")?.textContent;

  it("gives each initiative one row with done over the known total, or an explicit unknown total", async () => {
    const tree = [ticket(12, { status: "running" }), ticket(41), ticket(60, { issue: "acme/ledger#60", label: "ledger#60", repo: "acme/ledger" })];
    const more = rollup("epic:acme/widgets#40", { kind: "epic", runId: null, name: "Export formats", progress: { ...rollup("x").progress, done: 2, total: 5, moreSubIssues: true }, ticketThreads: ["th-41"] });
    const flow = flowWith([rollup("run-1", { ticketThreads: ["th-12"] }), more], [node(12, "run-1")]);
    await glance({ flow: true, tree })({ flow });
    expect(document.querySelector("table.ini-glance")).toBeInTheDocument();
    expect(document.querySelector("table.ini-tab")).toBeNull();
    expect([...document.querySelectorAll("table.ini-glance thead th")].map((th) => th.textContent)).toEqual(["Initiative", "Health", "Done", "Constraint", "Milestone", "Capacity", "Inspect"]);
    expect(part("run-1", "ini-g-n")).toHaveTextContent("2/5 done");
    expect(said("run-1")).toBe("2 of 5 done");
    expect(part("run-1", "ini-bar")).toBeInTheDocument();
    expect(part("epic:acme/widgets#40", "ini-g-n")).toHaveTextContent("2/5+ done");
    expect(said("epic:acme/widgets#40")).toBe("2 done of at least 5");
    expect(part("repo:acme/ledger", "ini-g-n")).toHaveTextContent("1 open · ? total");
    expect(said("repo:acme/ledger")).toBe("1 ticket open, done and total unknown");
    expect(row("repo:acme/ledger").querySelector(".ini-bar")).toBeNull();
  });

  it("pads the bar to the known total so it reads as done over total", async () => {
    const progress = { ...rollup("x").progress, done: 1, total: 6, graphDone: ["acme/widgets#1"], graphReady: [] };
    const flow = flowWith([rollup("run-1", { progress, ticketThreads: ["th-12"] })], [node(12, "run-1")]);
    await glance({ flow: true, tree: [ticket(12, { status: "running" })] })({ flow });
    const bar = part("run-1", "ini-bar");
    expect([...bar.children].map((s) => [s.className, (s as HTMLElement).style.flexGrow])).toEqual([
      ["g-done", "1"],
      ["g-run", "1"],
      ["g-rest", "4"],
    ]);
  });

  it("never stands a pull request step in for completion", async () => {
    await glance({ tree: [ticket(12, { status: "running", progress: { step: 2, of: 3, merged: 1 } })] })();
    expect(row("repo:acme/widgets")).not.toHaveTextContent(/Step/);
    expect(part("repo:acme/widgets", "ini-g-n")).toHaveTextContent("1 open · ? total");
  });

  it("grows the total to the live tickets a stale rollup has not counted yet, so the bar and the text agree", async () => {
    const tree = [ticket(12, { status: "running" }), ticket(13), ticket(15)];
    const flow = flowWith([rollup("run-1", { ticketThreads: ["th-12"] })], [node(12, "run-1"), node(13, "run-1"), node(15, "run-1")]);
    await glance({ flow: true, tree })({ flow });
    expect(part("run-1", "ini-g-n")).toHaveTextContent("2/7 done");
    const bar = part("run-1", "ini-bar");
    expect([...bar.children].reduce((n, s) => n + Number((s as HTMLElement).style.flexGrow), 0)).toBe(7);
    expect(bar.querySelector(".g-rest")).toBeNull();
  });

  it("links a launch offer waiting on you and names it as what holds the ready work", async () => {
    const offer = card({ id: "c9", ticket: null, label: null, text: "Launch widgets#30?", options: ["launch"], flow: { repo: "acme/widgets", number: 30, label: "widgets#30", url: "", title: "", key: "acme/widgets#30" } });
    const queue = [issue(30, { wait: wait("offered", [at.card("c9")]) }), issue(31, { wait: wait("queued") })];
    const flow = flowWith([rollup("run-1", { ticketThreads: ["th-12"] })], [node(12, "run-1"), node(30, "run-1", { ticket: null }), node(31, "run-1", { ticket: null })], { launch: "ask", queue });
    await glance({ flow: true, tree: [ticket(12, { status: "running" })], cards: [offer] })({ flow });
    const state = part("run-1", "ini-g-state");
    expect(within(state).getByRole("button", { name: "View the decision for widgets#30 in Needs you" })).toHaveTextContent("widgets#30 launch offer");
    expect(state.querySelector(".ini-g-launch")).toHaveTextContent("2 ready · launch offered");
  });

  it("keeps the full table's two facts beside a launch offer", async () => {
    const offer = card({ id: "c9", ticket: null, label: null, text: "Launch widgets#30?", options: ["launch"], flow: { repo: "acme/widgets", number: 30, label: "widgets#30", url: "", title: "", key: "acme/widgets#30" } });
    const snoozed = card({ id: "c5", ticket: "th-13", label: "widgets#13", snoozedUntil: new Date(NOW + 3_600_000).toISOString() });
    const queue = [issue(30, { wait: wait("offered", [at.card("c9")]) })];
    const flow = flowWith([rollup("run-1", { ticketThreads: ["th-12", "th-13"] })], [node(12, "run-1"), node(13, "run-1"), node(30, "run-1", { ticket: null })], { launch: "ask", queue });
    await glance({ flow: true, tree: [ticket(12, { lastProgressAt: minsAgo(50) }), ticket(13)], cards: [offer, snoozed] })({ flow });
    const state = part("run-1", "ini-g-state");
    expect(within(state).getByRole("button", { name: "View the decision for widgets#30 in Needs you" })).toBeInTheDocument();
    expect(state.querySelector(".ini-att")).toHaveTextContent(/^1 snoozed · widgets#12 idle 50m$/);
  });

  it("numbers the ask in the constraint's tooltip when the signal carries the ticket's other ask", async () => {
    const cards = [
      card({ id: "c1", ticket: "th-12", label: "widgets#12", text: "Merge https://github.com/acme/widgets/pull/81 at d4db97c?" }),
      card({ id: "c2", ticket: "th-12", label: "widgets#12", text: "Which export format should ship?", options: ["csv", "json"] }),
    ];
    await glance({ tree: [ticket(12, { status: "failed", lastProgressAt: minsAgo(180) })], cards })();
    const state = part("repo:acme/widgets", "ini-g-state");
    expect(within(state).getByRole("button")).toHaveTextContent(/^widgets#12 decision 2$/);
    expect(state).toHaveAttribute("title", "Failed 3h · widgets#12 · widgets#12 decision 2");
  });

  it("counts open standalone work rather than a total", async () => {
    await glance({ tree: [ticket(5, { repo: null, issue: null, label: "chore", title: "Tidy up" })] })();
    const foot = document.querySelector<HTMLElement>("table.ini-glance tfoot tr[data-init]")!;
    expect(foot.querySelector(".ini-g-n")).toHaveTextContent("1 open");
    expect(foot.querySelector(".ini-g-done .sr")).toHaveTextContent("1 ticket open, standalone work has no total");
  });

  it("keeps workers apart from execution slots", async () => {
    const workers = [worker("w-1", { status: "running" }), worker("w-2", { status: "running" }), worker("w-3", { status: "idle" })];
    await glance({ tree: [ticket(12, { status: "running", workers, activeSlots: 3 }), ticket(13, { activeSlots: 1 })] })();
    expect(part("repo:acme/widgets", "ini-g-cap").querySelector("[aria-hidden]")).toHaveTextContent("2 workers · 4 slots");
    expect(part("repo:acme/widgets", "ini-g-cap").querySelector(".sr")).toHaveTextContent("2 workers running · 4 execution slots in use");
  });

  it("leads the constraint with the investigation signal and drops the ask it already carries", async () => {
    const tree = [ticket(12, { status: "failed", lastProgressAt: minsAgo(180) }), ticket(14)];
    const cards = [card({ id: "c1", ticket: "th-12", label: "widgets#12" }), card({ id: "c2", ticket: "th-14", label: "widgets#14" })];
    await glance({ tree, cards })();
    const state = part("repo:acme/widgets", "ini-g-state");
    expect(state.querySelector(".ini-g-sig")).toHaveTextContent(/^Failed 3h$/);
    expect(state.querySelector(".ini-g-ref")).toHaveTextContent(/^widgets#12$/);
    expect(state.querySelector(".ini-g-sig")).toHaveClass("a-blk");
    expect(within(state).getAllByRole("button").map((b) => b.getAttribute("aria-label"))).toEqual(["View the decision for widgets#14 in Needs you"]);
    expect(state).toHaveAttribute("title", "Failed 3h · widgets#12 · widgets#14 decision");
  });

  it("pins the investigation heading above the rows with a tally of what stopped", async () => {
    const tree = [
      ticket(12, { status: "failed", lastProgressAt: minsAgo(180) }),
      ticket(20, { repo: "acme/ledger", issue: "acme/ledger#20", label: "ledger#20", lastProgressAt: minsAgo(300) }),
    ];
    await glance({ tree })();
    const head = document.querySelector<HTMLElement>(".ini-inv-pin")!;
    expect(head.parentElement).toHaveClass("ini-pane");
    expect(head).toHaveTextContent("Needs investigation 21 failed · 1 silent");
    expect(head).toHaveAccessibleName("Needs investigation 2, 1 failed · 1 silent");
    expect(screen.getByRole("region", { name: "Needs investigation 2, 1 failed · 1 silent" })).toContainElement(document.querySelector('[data-inv="failed:th-12"]'));
    expect(part("repo:acme/ledger", "ini-g-state").querySelector(".ini-g-sig")).toHaveTextContent(/^Silent 5h$/);
    expect(part("repo:acme/ledger", "ini-g-state").querySelector(".ini-g-ref")).toHaveTextContent(/^ledger#20$/);
  });

  it("keeps the other facts beside a signal and drops only the silence it repeats", async () => {
    const tree = [
      ticket(20, { repo: "acme/ledger", issue: "acme/ledger#20", label: "ledger#20", lastProgressAt: minsAgo(300) }),
      ticket(21, { repo: "acme/ledger", issue: "acme/ledger#21", label: "ledger#21", lastProgressAt: minsAgo(300) }),
    ];
    const snoozed = card({ id: "c5", ticket: "th-21", label: "ledger#21", snoozedUntil: new Date(NOW + 3_600_000).toISOString() });
    await glance({ tree, cards: [snoozed] })();
    const state = part("repo:acme/ledger", "ini-g-state");
    expect(state.querySelector(".ini-g-sig")).toHaveTextContent(/^Silent 5h$/);
    expect(state.querySelector(".ini-g-ref")).toHaveTextContent(/^ledger#20$/);
    expect(state.querySelector(".ini-att")).toHaveTextContent("1 snoozed");
    expect(state).not.toHaveTextContent(/no card/);
  });

  it("names what holds ready work back from launching from the flow's own waits, and only from a live read", () => {
    const x = { ready: 2, launching: 1, readyIds: ["acme/widgets#30", "acme/widgets#31"], queued: null, blockedIds: [] };
    const live = (w30: WaitReason, w31: WaitReason = wait("queued"), cap = capacity()) =>
      flowWith([], [], { queue: [issue(30, { wait: w30 }), issue(31, { wait: w31 }), issue(99, { wait: wait("offered") })], capacity: cap });
    const execution = wait("capFull", [at.setting("maxActiveWork")]);
    const tickets = wait("capFull", [at.setting("maxTicketsTotal")]);
    expect(launchOf(x, live(execution, execution))).toBe("1 launching · 2 ready · execution slots full");
    expect(launchOf(x, live(tickets, tickets, capacity({ free: 0, heldBy: "flow" })))).toBe("1 launching · 2 ready · ticket cap full");
    expect(launchOf(x, live(wait("capFull")))).toBe("1 launching · 2 ready · cap full");
    expect(launchOf(x, live(wait("flowFull")))).toBe("1 launching · 2 ready · flow limit full");
    expect(launchOf(x, live(wait("manual")))).toBe("1 launching · 2 ready · launch off");
    expect(launchOf(x, live(wait("runSlot")))).toBe("1 launching · 2 ready · run slots full");
    expect(launchOf(x, live(wait("flowFull"), wait("runStarts")))).toBe("1 launching · 2 ready · run starts it");
    expect(launchOf(x, live(wait("queued"), wait("offered")))).toBe("1 launching · 2 ready · launch offered");
    expect(launchOf(x, live(wait("runPaused", [at.run("run-1", "paused")]), wait("flowFull")))).toBe("1 launching · 2 ready · flow limit full");
    expect(launchOf(x, live(wait("runPaused", [at.run("run-1", "paused")]), wait("runHeld")))).toBe("1 launching · 2 ready · run paused");
    expect(launchOf(x, null)).toBe("1 launching · 2 ready");
    expect(launchOf({ ...x, ready: 0, launching: 0 }, null)).toBe("");
  });

  const noted = (n: number, activity: string | null, over: Partial<LatestActivity> = {}) => ({
    latest: { handle: `m${n}`, kind: "note", head: "Tests passed, now reading review comments", activity, iso: minsAgo(1), at: "10:29", thread: `th-${n}`, label: `widgets#${n}`, role: "ticket", ...over },
  });
  const phases = () => [...document.querySelectorAll<HTMLElement>(".ini-g-phase")].map((p) => [p.closest("tr")?.dataset.init, p.dataset.activity, p.textContent, p.title]);

  it("puts a lone running ticket's activity label beside its running fact and names the note it came from", async () => {
    await glance({ tree: [ticket(12, { status: "running", ...noted(12, "waiting_for_ci") })] })();
    const state = part("repo:acme/widgets", "ini-g-state");
    expect(phases()).toEqual([["repo:acme/widgets", "waiting_for_ci", ", current activity Waiting for CI", "Current activity of widgets#12, from its latest progress note"]]);
    expect(state.querySelector(".ini-att-fact")).toHaveTextContent(/^widgets#12 running$/);
    expect(state.querySelector(".ini-att")).toHaveTextContent(/^widgets#12 running, current activity Waiting for CI$/);
    expect(state).toHaveAttribute("title", "widgets#12 running, current activity Waiting for CI");
  });

  it("shows no phase where the row already says more, or where no valid label covers the latest message", async () => {
    const at = (repo: string, n: number) => ({ repo: `acme/${repo}`, issue: `acme/${repo}#${n}`, label: `${repo}#${n}`, thread: `th-${repo}-${n}` });
    const run = (repo: string, n: number, activity: string | null, over: Partial<LatestActivity> = {}) => ({ ...at(repo, n), status: "running", ...noted(n, activity, { thread: `th-${repo}-${n}`, ...over }) });
    const tree = [
      ticket(12, { status: "running", ...noted(12, "testing") }),
      ticket(20, { ...at("ledger", 20), lastProgressAt: minsAgo(50), ...noted(20, "waiting_for_ci", { thread: "th-ledger-20" }) }),
      ticket(30, run("gizmo", 30, "review", { kind: "event", head: "PR opened #82" })),
      ticket(40, run("gadgets", 40, "unclear")),
      ticket(50, run("tools", 50, null, { head: "Running the test suite, then CI" })),
      ticket(60, { ...at("parts", 60), status: "failed", lastProgressAt: minsAgo(180) }),
      ticket(61, run("parts", 61, "implementation")),
      ticket(70, { ...run("held", 70, "testing"), paused: true }),
      ticket(71, { ...run("hold", 71, "review", { thread: "w-71" }), workers: [worker("w-71", { status: "running", paused: true })] }),
      ticket(80, run("pair", 80, "testing")),
      ticket(81, run("pair", 81, "review")),
    ];
    await glance({ tree, cards: [card({ id: "c1", ticket: "th-12", label: "widgets#12" })] })();
    expect(phases()).toEqual([]);
    const att = (id: string) => part(id, "ini-g-state").querySelector(".ini-att")?.textContent ?? null;
    expect(within(part("repo:acme/widgets", "ini-g-state")).getByRole("button")).toHaveTextContent("widgets#12 decision");
    expect(part("repo:acme/parts", "ini-g-sig")).toHaveTextContent(/^Failed 3h$/);
    expect(Object.fromEntries(["widgets", "ledger", "gizmo", "gadgets", "tools", "parts", "held", "hold", "pair"].map((r) => [r, att(`repo:acme/${r}`)]))).toEqual({
      widgets: null,
      ledger: "ledger#20 idle 50m",
      gizmo: "gizmo#30 running",
      gadgets: "gadgets#40 running",
      tools: "tools#50 running",
      parts: "parts#61 running",
      held: "held#70 running",
      hold: "hold#71 running",
      pair: "pair#80 running · pair#81 running",
    });
  });

  it("shows no phase beside a launch offer or ready work waiting to launch", async () => {
    const offer = card({ id: "c9", ticket: null, label: null, text: "Launch widgets#30?", options: ["launch"], flow: { repo: "acme/widgets", number: 30, label: "widgets#30", url: "", title: "", key: "acme/widgets#30" } });
    const none = { ...rollup("x").progress, graphReady: [], ready: 0 };
    const flow = flowWith(
      [rollup("run-1", { ticketThreads: ["th-12"] }), rollup("run-2", { progress: none, ticketThreads: ["th-13"] })],
      [node(12, "run-1"), node(13, "run-2"), node(30, "run-2", { ticket: null })],
      { launch: "ask", queue: [issue(30, { wait: wait("offered", [at.card("c9")]) })] },
    );
    const tree = [ticket(12, { status: "running", ...noted(12, "testing") }), ticket(13, { status: "running", ...noted(13, "testing") })];
    await glance({ flow: true, tree, cards: [offer] })({ flow });
    expect(part("run-1", "ini-g-launch")).toHaveTextContent("2 ready");
    expect(within(part("run-2", "ini-g-state")).getByRole("button")).toHaveTextContent("widgets#30 launch offer");
    expect(phases()).toEqual([]);
    expect(part("run-1", "ini-att")).toHaveTextContent(/^widgets#12 running$/);
    expect(part("run-2", "ini-att")).toHaveTextContent(/^widgets#13 running$/);
  });

  it("shows no phase on a running fact two tickets share, whatever their labels", async () => {
    const twin = (n: number, owner: string, activity: string) => ticket(n, { thread: `th-${owner}`, label: "widgets#12", issue: `${owner}/widgets#12`, repo: `${owner}/widgets`, parentIssue: "acme/widgets#100", status: "running", ...noted(12, activity, { thread: `th-${owner}` }) });
    await glance({ tree: [twin(12, "acme", "testing"), twin(13, "other", "review")] })();
    expect(part("epic:acme/widgets#100", "ini-g-state").querySelector(".ini-att")).toHaveTextContent(/^widgets#12 running$/);
    expect(phases()).toEqual([]);
    cleanup();
    await glance({ tree: [twin(12, "acme", "review"), twin(13, "other", "review")] })();
    expect(part("epic:acme/widgets#100", "ini-g-state").querySelector(".ini-att")).toHaveTextContent(/^widgets#12 running$/);
    expect(phases()).toEqual([]);
  });

  it("puts the phase in the full table's reason, with no phase chip", async () => {
    await mount({ tree: [ticket(12, { status: "running", ...noted(12, "testing") })] })();
    expect(phases()).toEqual([]);
    expect(row("repo:acme/widgets").querySelector(".ini-why")).toHaveTextContent(/^Ticket active · Testing · Ticket 12$/);
    expect(row("repo:acme/widgets").querySelector(".ini-att")).toHaveTextContent(/^widgets#12 running$/);
  });

  it("leaves order, health, counts, progress, capacity, asks, snoozes, investigations and actions alone with labels present or absent", async () => {
    const progress = { ...rollup("x").progress, graphReady: [], ready: 0 };
    const flow = flowWith([rollup("run-1", { progress, ticketThreads: ["th-12"] })], [node(12, "run-1")]);
    const labelled = [
      ticket(12, { status: "running", workers: [worker("w-12", { status: "running" })], activeSlots: 2, ...noted(12, "testing") }),
      ticket(13, { status: "running", ...noted(13, "addressing_feedback") }),
      ticket(14, { status: "running", ...noted(14, "review") }),
      ticket(20, { repo: "acme/ledger", issue: "acme/ledger#20", label: "ledger#20", lastProgressAt: minsAgo(300), ...noted(20, "waiting_for_ci") }),
      ticket(30, { repo: "acme/gizmo", issue: "acme/gizmo#30", label: "gizmo#30", status: "failed", lastProgressAt: minsAgo(180), ...noted(30, "implementation") }),
    ];
    const bare = labelled.map((t) => {
      const x = t as unknown as { latest: LatestActivity };
      return { ...x, latest: { ...x.latest, activity: null } } as unknown as typeof t;
    });
    const cards = [
      card({ id: "c1", ticket: "th-14", label: "widgets#14" }),
      card({ id: "c5", ticket: "th-20", label: "ledger#20", snoozedUntil: new Date(NOW + 3_600_000).toISOString() }),
    ];
    const view = (tree: typeof labelled) => {
      const fx = new FlowIndex(flow);
      const d = dispatchOf(tree, cards, fx, { stallThresholdMins: 240, now: NOW });
      const ctx = healthCtx(d, fx, 240, NOW);
      const inv = investigations(d, { ...ctx, graph: fx, graphStale: false, graphGroups: true, t3Down: false });
      return { rows: glanceRows(initRows(d, ctx), inv, flow), inv };
    };
    const [on, off] = [view(labelled), view(bare)];
    expect(Object.fromEntries(on.rows.map((x) => [x.id, [x.phases.map((p) => p.code), x.phase?.code ?? null]]))).toEqual({
      "run-1": [["testing"], "testing"],
      "repo:acme/widgets": [["addressing_feedback"], null],
      "repo:acme/ledger": [[], null],
      "repo:acme/gizmo": [[], null],
    });
    expect(off.rows.flatMap((x) => [...x.phases, ...(x.phase ? [x.phase] : [])])).toEqual([]);
    expect(on.rows.map(({ phases: _, phase: __, ...x }) => x)).toEqual(off.rows.map(({ phases: _, phase: __, ...x }) => x));
    expect(on.inv).toEqual(off.inv);

    const seen = async (tree: typeof labelled) => {
      const { user, inspected } = await mountPane(
        <GlanceContext.Provider value={true}>
          <Summary />
          <Initiatives />
        </GlanceContext.Provider>,
        boardState({ flow: true, tree, cards }),
        { flow },
      );
      const out = {
        summary: screen.getByTestId("summary").textContent,
        inv: [...document.querySelectorAll<HTMLElement>("[data-inv]")].map((e) => [e.dataset.inv, e.textContent]),
        rows: [...document.querySelectorAll<HTMLElement>("tr[data-init]")].map((r) => {
          const state = r.querySelector<HTMLElement>(".ini-g-state")!.cloneNode(true) as HTMLElement;
          for (const p of state.querySelectorAll(".ini-g-phase")) p.remove();
          return {
            id: r.dataset.init,
            mark: r.dataset.mark,
            cells: [...r.querySelectorAll("td:not(.ini-g-state)")].map((td) => td.textContent),
            bar: [...r.querySelectorAll<HTMLElement>(".ini-bar > span")].map((s) => [s.className, s.style.flexGrow]),
            state: state.textContent,
            buttons: [...r.querySelectorAll("button")].map((b) => b.getAttribute("aria-label")),
          };
        }),
      };
      await user.click(within(row("run-1")).getByRole("button", { name: "Inspect Initiative run-1" }));
      await user.click(within(row("repo:acme/gizmo")).getByRole("button", { name: "Inspect acme/gizmo" }));
      const shown = phases().length;
      cleanup();
      return { out, inspected: [...inspected], shown };
    };
    const [a, b] = [await seen(labelled), await seen(bare)];
    expect(a.shown).toBe(1);
    expect(b.shown).toBe(0);
    expect(a.out).toEqual(b.out);
    expect(a.inspected).toEqual(b.inspected);
    expect(a.inspected).toEqual([
      { kind: "init", key: "run-1", includeRollup: true },
      { kind: "init", key: "repo:acme/gizmo", includeRollup: true },
    ]);
  });

  const inferred = (reason: string, provider = "typesafe") => ({ inferredWait: { reason, provider } });
  const waits = () =>
    [...document.querySelectorAll<HTMLElement>(".ini-g-wait")].map((w) => [w.closest("tr")?.dataset.init, w.dataset.wait, w.dataset.inferred !== undefined, w.textContent, w.title]);
  const repoAt = (repo: string, n: number) => ({ repo: `acme/${repo}`, issue: `acme/${repo}#${n}`, label: `${repo}#${n}`, thread: `th-${repo}-${n}` });

  it("explains a quiet ticket's wait from its pull request checks first, and marks an inferred wait with its source", async () => {
    const tree = [
      ticket(12, { pr: pr(81, { readiness: { checks: "pending" } }), gate: "waiting_for_legal", ...inferred("external_approval") }),
      ticket(20, { ...repoAt("ledger", 20), gate: "waiting_for_the_legal_team_to_approve", ...inferred("external_approval") }),
      ticket(30, { ...repoAt("gizmo", 30), workers: [worker("w-30", { gate: "need_the_staging_password", ...inferred("missing_input", "unridden") })] }),
      ticket(40, { ...repoAt("tools", 40), gate: "merge", workers: [worker("w-40", { pr: pr(82, { readiness: { checks: "pending" } }) })] }),
    ];
    await glance({ tree })();
    expect(waits()).toEqual([
      ["repo:acme/gizmo", "missing_input", true, ", Likely waiting for input", 'Wait of gizmo#30, inferred by the local model from its open wait "need the staging password"'],
      ["repo:acme/ledger", "external_approval", true, ", Likely waiting for approval", 'Wait of ledger#20, inferred by TypeSafe Jev from its open wait "waiting for the legal team to approve"'],
      ["repo:acme/tools", "ci", false, ", Waiting for CI", "Wait of tools#40, from its pull request checks"],
      ["repo:acme/widgets", "ci", false, ", Waiting for CI", "Wait of widgets#12, from its pull request checks"],
    ]);
    const state = part("repo:acme/ledger", "ini-g-state");
    expect(state.querySelector(".ini-att-fact")).toHaveTextContent(/^ledger#20 idle 10m$/);
    expect(state.querySelector(".ini-att")).toHaveTextContent(/^ledger#20 idle 10m, Likely waiting for approval$/);
    expect(state).toHaveAttribute("title", "ledger#20 idle 10m, likely waiting for approval");
    expect(part("repo:acme/widgets", "ini-g-state")).toHaveAttribute("title", "widgets#12 idle 10m, waiting for CI");
  });

  it("explains a lone silent ticket that holds an open wait, which is no silence to investigate", async () => {
    await glance({ tree: [ticket(20, { ...repoAt("ledger", 20), lastProgressAt: minsAgo(300), gate: "waiting_on_the_vendor_to_sign", ...inferred("external_approval") })] })();
    expect(document.querySelector("[data-inv]")).toBeNull();
    expect(part("repo:acme/ledger", "ini-att-fact")).toHaveTextContent(/^Silent 5h \(ledger#20\) · no card$/);
    expect(waits()).toEqual([["repo:acme/ledger", "external_approval", true, ", Likely waiting for approval", 'Wait of ledger#20, inferred by TypeSafe Jev from its open wait "waiting on the vendor to sign"']]);
  });

  it("keeps the deterministic text when a wait is unexplained, disputed, beside a protocol wait, paused, asked about, snoozed or shares the line", async () => {
    const tree = [
      ticket(10, { ...repoAt("bare", 10), gate: "holding_for_a_bit" }),
      ticket(11, { ...repoAt("split", 11), workers: [worker("w-a", { gate: "waiting_for_legal", ...inferred("external_approval") }), worker("w-b", { gate: "waiting_on_ci", ...inferred("ci") })] }),
      ticket(12, { ...repoAt("half", 12), gate: "waiting_for_legal", ...inferred("external_approval"), workers: [worker("w-c", { gate: "something_else" })] }),
      ticket(13, { ...repoAt("named", 13), gate: "review", ...inferred("review") }),
      ticket(22, { ...repoAt("mixed", 22), gate: "merge", workers: [worker("w-m", { gate: "waiting_for_legal", ...inferred("external_approval") })] }),
      ticket(14, { ...repoAt("odd", 14), gate: "waiting_for_legal", ...inferred("testing") }),
      ticket(15, { ...repoAt("held", 15), status: "paused", paused: true, gate: "waiting_for_legal", ...inferred("external_approval") }),
      ticket(16, { ...repoAt("asked", 16), gate: "waiting_for_legal", ...inferred("external_approval") }),
      ticket(17, { ...repoAt("later", 17), gate: "waiting_for_legal", ...inferred("external_approval") }),
      ticket(18, { ...repoAt("pair", 18), gate: "waiting_for_legal", ...inferred("external_approval") }),
      ticket(19, { ...repoAt("pair", 19), gate: "waiting_for_legal", ...inferred("external_approval") }),
      ticket(21, { ...repoAt("live", 21), status: "running", gate: "waiting_for_legal", ...inferred("external_approval") }),
    ];
    const cards = [
      card({ id: "c1", ticket: "th-asked-16", label: "asked#16" }),
      card({ id: "c2", ticket: "th-later-17", label: "later#17", snoozedUntil: new Date(NOW + 3_600_000).toISOString() }),
    ];
    await glance({ tree, cards })();
    expect(waits()).toEqual([]);
    const att = (r: string) => part(`repo:acme/${r}`, "ini-g-state").querySelector(".ini-att")?.textContent ?? null;
    expect(Object.fromEntries(["bare", "split", "half", "named", "mixed", "odd", "held", "asked", "later", "pair", "live"].map((r) => [r, att(r)]))).toEqual({
      bare: "bare#10 idle 10m",
      split: "split#11 idle 10m",
      half: "half#12 idle 10m",
      named: "named#13 idle 10m",
      mixed: "mixed#22 idle 10m",
      odd: "odd#14 idle 10m",
      held: "held#15 paused 10m",
      asked: null,
      later: "1 snoozed",
      pair: "pair#18 idle 10m · pair#19 idle 10m",
      live: "live#21 running",
    });
  });

  it("puts the idle time in the full table's reason, with no wait chip", async () => {
    await mount({ tree: [ticket(12, { gate: "waiting_for_legal", ...inferred("external_approval") })] })();
    expect(waits()).toEqual([]);
    expect(row("repo:acme/widgets").querySelector(".ini-why")).toHaveTextContent(/^widgets#12 idle 10m$/);
    expect(row("repo:acme/widgets").querySelector(".ini-why")).not.toHaveClass("peek");
  });

  it("leaves order, health, counts, progress, capacity, asks, snoozes, investigations and actions alone with waits present or absent", async () => {
    const labelled = [
      ticket(12, { gate: "waiting_for_legal", ...inferred("external_approval"), workers: [worker("w-12", { gate: "need_the_key", ...inferred("external_approval") })] }),
      ticket(20, { ...repoAt("ledger", 20), lastProgressAt: minsAgo(300), gate: "waiting_on_the_vendor", ...inferred("review", "unridden") }),
      ticket(30, { ...repoAt("gizmo", 30), status: "failed", lastProgressAt: minsAgo(180), gate: "waiting_for_ci", ...inferred("ci") }),
      ticket(40, { ...repoAt("tools", 40), gate: "waiting_for_legal", ...inferred("missing_input") }),
      ticket(41, { ...repoAt("tools", 41), gate: "waiting_for_legal", ...inferred("missing_input") }),
    ];
    const bare = labelled.map((t) => {
      const x = t as unknown as { inferredWait?: unknown; workers?: Record<string, unknown>[] };
      const { inferredWait: _, ...rest } = x;
      return { ...rest, workers: (x.workers ?? []).map(({ inferredWait: __, ...w }) => w) } as unknown as typeof t;
    });
    const cards = [card({ id: "c5", ticket: "th-tools-41", label: "tools#41", snoozedUntil: new Date(NOW + 3_600_000).toISOString() })];
    const view = (tree: typeof labelled) => {
      const fx = new FlowIndex(null);
      const d = dispatchOf(tree, cards, fx, { stallThresholdMins: 240, now: NOW });
      const ctx = healthCtx(d, fx, 240, NOW);
      const inv = investigations(d, { ...ctx, graph: fx, graphStale: false, graphGroups: true, t3Down: false });
      return { rows: glanceRows(initRows(d, ctx), inv, null), inv };
    };
    const [on, off] = [view(labelled), view(bare)];
    expect(Object.fromEntries(on.rows.map((x) => [x.id, [x.waits.map((w) => w.code), x.wait?.code ?? null]]))).toEqual({
      "repo:acme/widgets": [["external_approval"], "external_approval"],
      "repo:acme/ledger": [["review"], "review"],
      "repo:acme/gizmo": [[], null],
      "repo:acme/tools": [["missing_input"], null],
    });
    expect(off.rows.flatMap((x) => [...x.waits, ...(x.wait ? [x.wait] : [])])).toEqual([]);
    expect(on.rows.map(({ waits: _, wait: __, ...x }) => x)).toEqual(off.rows.map(({ waits: _, wait: __, ...x }) => x));
    expect(on.inv).toEqual(off.inv);

    const seen = async (tree: typeof labelled) => {
      const { user, inspected } = await mountPane(
        <GlanceContext.Provider value={true}>
          <Summary />
          <Initiatives />
        </GlanceContext.Provider>,
        boardState({ tree, cards }),
      );
      const out = {
        summary: screen.getByTestId("summary").textContent,
        inv: [...document.querySelectorAll<HTMLElement>("[data-inv]")].map((e) => [e.dataset.inv, e.textContent]),
        rows: [...document.querySelectorAll<HTMLElement>("tr[data-init]")].map((r) => {
          const state = r.querySelector<HTMLElement>(".ini-g-state")!.cloneNode(true) as HTMLElement;
          for (const w of state.querySelectorAll(".ini-g-wait")) w.remove();
          return {
            id: r.dataset.init,
            mark: r.dataset.mark,
            cells: [...r.querySelectorAll("td:not(.ini-g-state)")].map((td) => td.textContent),
            state: state.querySelector(".ini-att-fact")?.textContent ?? state.textContent,
            buttons: [...r.querySelectorAll("button")].map((b) => b.getAttribute("aria-label")),
          };
        }),
      };
      await user.click(within(row("repo:acme/gizmo")).getByRole("button", { name: "Inspect acme/gizmo" }));
      const shown = waits().length;
      cleanup();
      return { out, inspected: [...inspected], shown };
    };
    const [a, b] = [await seen(labelled), await seen(bare)];
    expect(a.shown).toBe(2);
    expect(b.shown).toBe(0);
    expect(a.out).toEqual(b.out);
    expect(a.inspected).toEqual(b.inspected);
  });

  it("counts a launch under way, not a stuck one, as launching", async () => {
    const tree = [ticket(12, { status: "launching", launch: "joining" }), ticket(13, { status: "stuck", launch: "stuck" }), ticket(14, { status: "running" })];
    await glance({ tree })();
    expect(part("repo:acme/widgets", "ini-g-launch")).toHaveTextContent("1 launching");
  });
});

describe("placerOf", () => {
  const placer = (tree: ReturnType<typeof ticket>[], flow: FlowView | null = null) => {
    const fx = new FlowIndex(flow);
    return placerOf(dispatchOf(tree, [], fx, { stallThresholdMins: 240, now: NOW }), fx);
  };

  it("places a ticket on the initiative row the board puts it on, and never on a repository or standalone row", () => {
    const tree = [ticket(12, { parentIssue: "acme/widgets#100" }), ticket(13), ticket(14, { repo: null, issue: null, label: "chore" })];
    const place = placer(tree);
    expect(place(tix("th-12"))).toBe("epic:acme/widgets#100");
    expect(place(tix("th-13"))).toBeNull();
    expect(place(tix("th-14"))).toBeNull();
    expect(place(tix("th-13", { initiative: "acme/widgets#100" }))).toBeNull();
  });

  it("places a finished ticket by the flow's rollup, or by its parent epic when exactly one row is that epic", () => {
    const flow = flowWith(
      [
        rollup("run-1", { ticketThreads: ["th-12", "th-30"], epicId: "acme/widgets#100" }),
        rollup("run-2", { ticketThreads: ["th-13", "th-31"], epicId: "acme/widgets#200" }),
        rollup("run-3", { ticketThreads: ["th-14"], epicId: "acme/widgets#200" }),
        rollup("run-8", { ticketThreads: ["th-88"], epicId: "acme/widgets#800" }),
        rollup("run-9", { ticketThreads: ["th-99"], progress: { ...rollup("x").progress, ready: 0, graphReady: [] } }),
      ],
      [node(12, "run-1"), node(13, "run-2"), node(14, "run-3")],
    );
    const place = placer([ticket(12), ticket(13), ticket(14)], flow);
    expect(place(tix("th-30"))).toBe("run-1");
    expect(place(tix("th-88"))).toBe("run-8");
    expect(place(tix("th-89", { initiative: "acme/widgets#800" }))).toBe("run-8");
    expect(place(tix("th-99"))).toBeNull();
    expect(place(tix("th-99", { initiative: "acme/widgets#100" }))).toBeNull();
    expect(place(tix("th-40", { initiative: "ACME/widgets#100" }))).toBe("run-1");
    expect(place(tix("th-41", { initiative: "acme/widgets#200" }))).toBeNull();
    expect(place(tix("th-42", { initiative: "acme/widgets#300" }))).toBeNull();
    expect(place(tix("th-43", { missing: true, label: null, issue: null }))).toBeNull();
  });

  it("places a closed ticket by the flow graph's initiative before its recorded parent epic", () => {
    const flow = flowWith([rollup("run-1", { kind: "lane_run", epicId: null, ticketThreads: ["th-12"] })], [node(12, "run-1"), node(20, "run-1", { state: "closed" }), node(21, "run-9", { state: "closed" })]);
    const place = placer([ticket(12), ticket(13, { parentIssue: "acme/widgets#100" })], flow);
    expect(place(tix("th-13"))).toBe("epic:acme/widgets#100");
    expect(place(tix("th-20", { initiative: "acme/widgets#100" }))).toBe("run-1");
    expect(place(tix("th-21", { initiative: "acme/widgets#100" }))).toBeNull();
    expect(place(tix("th-22", { initiative: "acme/widgets#100" }))).toBe("epic:acme/widgets#100");
  });
});

describe("keepSlots", () => {
  const key = (x: { k: string }) => x.k;
  it("passes items through in order when nothing is held", () => {
    expect(keepSlots([{ k: "a" }, { k: "b" }], null, key, new Map())).toEqual([
      { key: "a", x: { k: "a" }, gone: false },
      { key: "b", x: { k: "b" }, gone: false },
    ]);
  });
  it("keeps the held order and values, marks a row that left as gone and leaves an arrival out", () => {
    const last = new Map([["a", { k: "a", v: 1 }], ["b", { k: "b", v: 1 }]]);
    const now = [{ k: "c", v: 1 }, { k: "b", v: 2 }];
    expect(keepSlots(now, ["a", "b"], key, last)).toEqual([
      { key: "a", x: { k: "a", v: 1 }, gone: true },
      { key: "b", x: { k: "b", v: 1 }, gone: false },
    ]);
  });
});

describe("Initiatives with queued work and no ticket", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const tree = [ticket(12, { status: "running" })];
  const ids = () => [...document.querySelectorAll<HTMLElement>("tbody tr[data-init]")].map((r) => r.dataset.init);
  const glance = (...args: Parameters<typeof boardState>) => (opts: { flow?: FlowView } = {}) =>
    mountPane(
      <GlanceContext.Provider value={true}>
        <Summary />
        <Initiatives />
      </GlanceContext.Provider>,
      boardState(...args),
      opts,
    );
  const part = (id: string, cls: string) => row(id).querySelector<HTMLElement>(`.${cls}`);
  const bar = (id: string) => [...(part(id, "ini-bar")?.children ?? [])].map((s) => [s.className, (s as HTMLElement).style.flexGrow]);

  it("gives a track and an epic with queued work a row in the full table after the ticketed ones, counted once", async () => {
    const { user, inspected } = await mount({ flow: true, tree })({ flow: queuedFlow() });
    expect(ids()).toEqual(["run-1", "track:billing", "epic:acme/widgets#40"]);
    expect(cells("track:billing")).toEqual(["Billingtrack billing2 ready · execution slots full", "Ready", "2 open · ? total · 2 ready", "", "0", "", "›"]);
    expect(cells("epic:acme/widgets#40")).toEqual(["Export formatsepic widgets#40 · no runWaiting on Issue 12", "Blocked", "1/3 done · 2 waiting", "", "0", "1 blocked · open blocker", "›"]);
    expect(screen.getByTestId("summary")).toHaveTextContent(/^3 1 blocked blocker$/);
    await user.click(screen.getByRole("button", { name: "Inspect Billing" }));
    expect(inspected).toEqual([{ kind: "init", key: "track:billing" }]);
  });

  it("reads done over the known total or an explicit unknown total in Glance, and the flow's waits only from a live read", async () => {
    await glance({ flow: true, tree })({ flow: queuedFlow() });
    expect(part("track:billing", "ini-g-done")).toHaveTextContent("2 open · ? total");
    expect(part("track:billing", "ini-g-done")?.querySelector(".sr")).toHaveTextContent("2 issues open with no ticket yet, done and total unknown");
    expect(part("track:billing", "ini-bar")).toBeNull();
    expect(part("track:billing", "ini-g-state")).toHaveTextContent("2 ready · execution slots full");
    expect(part("epic:acme/widgets#40", "ini-g-done")).toHaveTextContent("1/3 done");
    expect(part("epic:acme/widgets#40", "ini-g-done")?.querySelector(".sr")).toHaveTextContent("1 of 3 done");
    expect(bar("epic:acme/widgets#40")).toEqual([
      ["g-done", "1"],
      ["g-wait", "2"],
    ]);
    expect(part("epic:acme/widgets#40", "ini-g-state")).toHaveTextContent("1 blocked · open blocker");
    expect(screen.getByTestId("summary")).toHaveTextContent(/^3 1 blocked blocker$/);
    cleanup();
    await glance({ flow: true, tree })({ flow: queuedFlow(undefined, { stale: true }) });
    expect(part("track:billing", "ini-g-state")).toHaveTextContent(/^2 ready$/);
    expect(part("epic:acme/widgets#40", "ini-g-state")).toHaveTextContent(/^1 blocked$/);
  });

  it("lists blocked projects first beside the cards that already say what needs you", async () => {
    const asks = [card({ id: "c1", ticket: "th-20", label: "widgets#20" })];
    const work = [ticket(20, { status: "idle" }), ticket(41, { status: "idle" })];
    const flow = queuedFlow([rollup("asks", { name: "Asks", ticketThreads: ["th-20"] }), { ...exportsEpic, ticketThreads: ["th-41"] }]);
    const ids = () => [...document.querySelectorAll<HTMLElement>("tbody tr[data-init]")].map((r) => r.dataset.init).filter((id) => id !== "run-1");
    await mount({ flow: true, tree: work, cards: asks })({ flow });
    expect(ids()).toEqual(["epic:acme/widgets#40", "asks"]);
    cleanup();
    await glance({ flow: true, tree: work, cards: asks })({ flow });
    expect(ids()).toEqual(["asks", "epic:acme/widgets#40"]);
  });

  it("folds the phone's idle projects into one line that keeps their blockers counted", async () => {
    const { user } = await mountPane(
      <PhoneTabsContext.Provider value={true}>
        <Summary />
        <Initiatives />
      </PhoneTabsContext.Provider>,
      boardState({ flow: true, tree }),
      { flow: queuedFlow([billing, rollup("later", { name: "Later", progress: { ...noProgress, waiting: 1, graphWaiting: ["acme/widgets#80"] } })]) },
    );
    const fold = screen.getByRole("button", { name: /with no active work/ });
    expect(fold).toHaveAttribute("aria-expanded", "false");
    expect(row("later")).not.toBeVisible();
    expect(row("track:billing")).toBeVisible();
    const count = () => Number.parseInt(screen.getByTestId("summary").textContent, 10);
    const listed = () => [...document.querySelectorAll("tr[data-init]")].filter((el) => !el.closest("[hidden]")).length;
    expect(count()).toBe(listed());
    await user.click(fold);
    expect(row("later")).toBeVisible();
    expect(count()).toBe(listed());
    expect(count()).toBe(document.querySelectorAll("tr[data-init]").length);
  });

  it("counts the phone's Standalone row while the idle ones stay folded", async () => {
    const alone = ticket(91, { issue: null, repo: null, project: null, status: "failed" });
    await mountPane(
      <PhoneTabsContext.Provider value={true}>
        <Summary />
        <Initiatives />
      </PhoneTabsContext.Provider>,
      boardState({ flow: true, tree: [...tree, alone] }),
      { flow: queuedFlow([billing, rollup("later", { name: "Later", progress: { ...noProgress, waiting: 1, graphWaiting: ["acme/widgets#80"] } })]) },
    );
    expect(row("ad_hoc")).toBeVisible();
    expect(row("later")).not.toBeVisible();
    const listed = [...document.querySelectorAll("tr[data-init]")].filter((el) => !el.closest("[hidden]"));
    expect(Number.parseInt(screen.getByTestId("summary").textContent, 10)).toBe(listed.length);
    expect(screen.getByTestId("summary")).toHaveTextContent(/1 blocked/);
  });

  it("counts on the phone the rows it lists when none of them is active", async () => {
    const later = rollup("later", { name: "Later", progress: { ...noProgress, waiting: 1, graphWaiting: ["acme/widgets#80"] } });
    await mountPane(
      <PhoneTabsContext.Provider value={true}>
        <Summary />
        <Initiatives />
      </PhoneTabsContext.Provider>,
      boardState({ flow: true, tree: [] }),
      { flow: queuedFlow([later]) },
    );
    expect(row("later")).toBeVisible();
    expect(screen.getByTestId("summary")).toHaveTextContent(new RegExp(`^${document.querySelectorAll("tr[data-init]").length}\\b`));
    expect(screen.getByTestId("summary")).not.toHaveTextContent("None active");
  });

  it("counts an epic's queued root as ready and a run's stalled members as blocked, each with the flow's wait", async () => {
    await glance({ flow: true, tree })({ flow: rootedFlow() });
    expect(part("epic:acme/widgets#50", "ini-g-done")).toHaveTextContent("1/2 done");
    expect(part("epic:acme/widgets#50", "ini-g-state")).toHaveTextContent("1 ready · execution slots full");
    expect(part("run-7", "ini-g-done")).toHaveTextContent("0/2 done");
    expect(part("run-7", "ini-g-state")).toHaveTextContent("2 blocked · run stalled");
    expect(screen.getByTestId("summary")).toHaveTextContent(/^3 1 blocked blocker$/);
    cleanup();
    await mount({ flow: true, tree })({ flow: rootedFlow() });
    expect(cells("epic:acme/widgets#50")[2]).toBe("1/2 done · 1 ready");
    cleanup();
    const more = rootedFlow();
    await mount({ flow: true, tree })({ flow: { ...more, initiatives: (more.initiatives ?? []).map((i) => (i.id === "epic:acme/widgets#50" ? { ...i, progress: { ...i.progress, moreSubIssues: true } } : i)) } });
    expect(cells("epic:acme/widgets#50")[2]).toBe("1/2+ done · 1 ready");
    expect(cells("run-7")[2]).toBe("0/2 done · 2 waiting");
    cleanup();
    await glance({ flow: true, tree })({ flow: { ...rootedFlow(), queue: [], skipped: [] } });
    expect(part("run-7", "ini-g-state")).toHaveTextContent("2 blocked · run stalled");
  });

  it.each([true, "phone"] as const)("counts the same portfolio and live work in Glance (%s)", async (layout) => {
    const flow = queuedFlow([
      billing,
      exportsEpic,
      rollup("waiting", { name: "Pending", progress: { ...noProgress, waiting: 1, graphWaiting: ["acme/widgets#80"] } }),
      rollup("released", { name: "Released", completed: true, progress: { ...noProgress, done: 2, total: 2 } }),
    ], { stale: true });
    flow.graph!.nodes.push(node(80, "waiting", { ticket: null, external: true, title: "Vendor response" }));
    const standalone = ticket(99, { issue: null, repo: null, label: "Cleanup", workers: [worker("solo", { status: "running" })] });
    const sibling = ticket(13, { workers: [worker("busy", { status: "running" }), worker("old", { status: "running", done: true })] });
    flow.initiatives![0]!.ticketThreads = ["th-12", "th-13"];
    const state = (rev: number, status: string) => boardState({
      rev, flow: true, tree: [standalone, sibling, ticket(12, { done: status === "done", workers: [worker("build", { status })] })],
    });
    const { user, emit, inspected } = await mountPane(
      <FilterProvider storage={null}>
        <FilterBar includeRollups />
        <GlanceContext.Provider value={layout}>
          <TestOverview>
            <Summary />
            <Initiatives />
          </TestOverview>
        </GlanceContext.Provider>
      </FilterProvider>,
      state(1, "failed"),
      { flow },
    );
    const hero = within(screen.getByRole("region", { name: "Initiative progress" }));
    const counts = () => [...document.querySelectorAll(".pg-summary button[data-state=blocked] > span:last-child, .pg-activity button")].map((b) => b.textContent);
    expect(screen.getByTestId("summary")).toHaveTextContent("6 3 blocked");
    await user.click(hero.getByRole("button", { name: "All groups 6" }));
    expect(hero.getByText(/Board stale/)).toBeInTheDocument();
    expect(hero.getByRole("button", { name: "All groups 6" })).toHaveAttribute("aria-pressed", "true");
    expect(counts()).toEqual(["3 blocked", "2 workers running", "3 open tickets"]);
    await emit(state(2, "running"));
    await user.click(hero.getByRole("button", { name: "Show updates" }));
    expect(counts()).toEqual(["2 blocked", "3 workers running", "3 open tickets"]);
    await emit(state(3, "done"));
    await user.click(hero.getByRole("button", { name: "Show updates" }));
    expect(counts()).toEqual(["2 blocked", "2 workers running", "2 open tickets"]);
    await user.click(hero.getByRole("button", { name: "2 blocked" }));
    expect(ids()).toEqual(["epic:acme/widgets#40", "waiting"]);
    await user.click(screen.getByRole("button", { name: "Inspect Pending" }));
    expect(inspected).toEqual([{ kind: "init", key: "waiting", includeRollup: true }]);
    const search = screen.getByRole("searchbox");
    await user.type(search, "Vendor response");
    await act(async () => void (await vi.advanceTimersByTimeAsync(200)));
    expect(screen.getByTestId("summary")).toHaveTextContent("1/6 1 blocked");
    expect(counts()).toEqual(["1 blocked", "0 workers running", "0 open tickets"]);
    expect(ids()).toEqual(["waiting"]);
    expect(screen.queryByText(/Nothing on the board matches/)).toBeNull();
  });

  it.each(["ticket", "worker"])("a stale %s failure needs independent evidence to count as blocked", (source) => {
    const statusStale = { since: minsAgo(3), error: "read failed" };
    const failed = { status: "failed", statusStale };
    const tree = [ticket(10, source === "ticket" ? failed : { workers: [worker("w", failed)] })];
    const read = (external: boolean) => {
      const fx = new FlowIndex(flowWith([rollup("project", { ticketThreads: ["th-10"] })], [node(10, "project", { external })]));
      const d = dispatchOf(tree, [], fx, { now: NOW, stallThresholdMins: 120 });
      const ctx = healthCtx(d, fx, 120, NOW);
      const inv = investigations(d, { ...ctx, graph: fx, graphGroups: true, graphStale: false, t3Down: false });
      return glanceRows(initRows(d, ctx, true), inv, null)[0]!;
    };
    const cached = read(false);
    expect(cached.stale).toBe(true);
    expect(cached.sig).toBeNull();
    expect(glanceState(cached)).toBe("waiting");
    expect(glanceState(read(true))).toBe("blocked");
  });

  it("keeps a stalled run blocked when a sibling starts, until the stalled tickets rejoin", () => {
    const flow = rootedFlow();
    const fx = new FlowIndex({ ...flow, initiatives: [{ ...opsRun, ticketThreads: ["th-72"] }] });
    const read = (numbers: number[]) => {
      const tree = numbers.map(n => ticket(n, { status: "running" }));
      const d = dispatchOf(tree, [], fx, { now: NOW, stallThresholdMins: 120 });
      const rows = glanceRows(initRows(d, healthCtx(d, fx, 120, NOW), true), [], flow);
      return rows.filter(row => row.id === opsRun.id).map(glanceState);
    };
    expect(read([])).toEqual(["blocked"]);
    expect(read([72])).toEqual(["blocked"]);
    expect(read([72, 70])).toEqual(["blocked"]);
    expect(read([72, 70, 71])).toEqual(["moving"]);
  });

  it("keeps an open launch inspectable while it acquires a thread on hold", async () => {
    const pending = { status: "launching", launchId: "launch-10" };
    const { emit, user, inspected } = await mountPane(
      <GlanceContext.Provider value={true}>
        <TestOverview><Initiatives /></TestOverview>
      </GlanceContext.Provider>,
      boardState({ tree: [ticket(10, { ...pending, launch: "preparing", thread: null })] }),
    );
    await user.click(screen.getByRole("button", { name: "1 open ticket" }));
    const link = within(screen.getByRole("list", { name: "Open tickets" })).getByRole("button");
    act(() => link.focus());
    await emit(boardState({ rev: 2, tree: [ticket(10, { ...pending, launch: "joining" })] }));
    expect(link).toHaveFocus();
    expect(screen.getByRole("button", { name: "1 open ticket" })).toBeEnabled();
    await user.click(link);
    expect(inspected.at(-1)).toEqual({ kind: "ticket", key: "th-10", worker: null });
  });

  it("keeps a confirmed launch timeout when the thread status is stale", async () => {
    const stuck = ticket(10, { launch: "stuck", status: "stuck", statusStale: { since: minsAgo(5), error: "read failed" } });
    await glance({ tree: [stuck] })();
    expect(document.querySelector(".ini-g-health")).toHaveTextContent("Blocked");
    expect(document.querySelector(".ini-g-state")).toHaveTextContent("Launch stuck");
  });

  it("names the newest visible change by PR identity or matching ticket, including a multi-ticket merge", async () => {
    const tree = [
      ticket(10, { title: "Deploy reports", pr: pr(55, { title: "Update report formats", url: "https://github.com/acme/reports/pull/55" }) }),
      ticket(11, { title: "Backfill invoices", workers: [worker("w", { pr: pr(55, { title: "Round tax totals" }) })] }),
    ];
    const events = [merge(55, 0, [tix("th-10")]), merge(58, 2, [tix("th-10"), tix("th-11")]), start("th-10", 5)];
    const { user } = await mountPane(
      <FilterProvider storage={null}>
        <FilterBar />
        <GlanceContext.Provider value={true}>
          <TestOverview><Initiatives /></TestOverview>
        </GlanceContext.Provider>
      </FilterProvider>,
      boardState({ tree, history: history(events) }),
    );
    const change = () => document.querySelector(".pg-event");
    expect(change()).toHaveTextContent("Merged · Round tax totals");
    expect(change()).not.toHaveTextContent("now ago");
    const search = screen.getByRole("searchbox");
    await user.type(search, "invoices");
    await act(async () => void (await vi.advanceTimersByTimeAsync(200)));
    expect(change()).toHaveTextContent("Merged · acme/widgets#58 · Backfill invoices");
    await user.clear(search);
    await user.type(search, "start");
    await act(async () => void (await vi.advanceTimersByTimeAsync(200)));
    expect(change()).toHaveTextContent("Started · Deploy reports");
  });

  it("keeps the due decision in the status count when a worker is also running", async () => {
    const tree = [ticket(10, { workers: [worker("w", { status: "running" })] })];
    await mountPane(
      <GlanceContext.Provider value={true}>
        <TestOverview><Initiatives /></TestOverview>
      </GlanceContext.Provider>,
      boardState({ tree, cards: [card({ ticket: "th-10" })] }),
    );
    expect(document.querySelector(".ini-g-health")).toHaveTextContent("Needs you");
    expect(document.querySelector(".pg-summary")).toHaveTextContent("1 needs you");
    expect(document.querySelector(".pg-activity")).toHaveTextContent("1 worker running");
  });

  it("uses the snoozed launch offer before a ticketless rollup's cached request", async () => {
    const flow = flowWith([rollup("project", { ticketThreads: [], health: { state: "needs_you", reason: "Offer" } })], [node(30, "project", { ticket: null })]);
    const offer = card({ ticket: null, snoozedUntil: new Date(NOW + 3600000).toISOString(),
      flow: { repo: "acme/widgets", number: 30, label: "widgets#30", url: "", title: "", key: "acme/widgets#30" } });
    const { emit } = await glance({ tree: [], flow: true, cards: [offer] })({ flow });
    expect(part("project", "ini-g-health")).toHaveTextContent("Snoozed");
    await emit(boardState({ tree: [], flow: true, cards: [{ ...offer, snoozedUntil: null }], rev: 2 }));
    expect(part("project", "ini-g-health")).toHaveTextContent("Needs you");
    await emit(boardState({ tree: [], flow: true, cards: [], rev: 3 }));
    expect(part("project", "ini-g-health")).not.toHaveTextContent("Needs you");
  });

  it("keeps both CI waits when the age of two tickets passes the stall threshold", () => {
    const tree = [10, 11].map(n => ticket(n, { lastProgressAt: minsAgo(600), pr: pr(n, { readiness: { checks: "pending" } }) }));
    const fx = new FlowIndex(null);
    const d = dispatchOf(tree, [], fx, { now: NOW, stallThresholdMins: 120 });
    const [row] = glanceRows(initRows(d, healthCtx(d, fx, 120, NOW), true), [], null);
    expect(glanceState(row!)).toBe("waiting");
    expect(row!.waits.map(w => w.code)).toEqual(["ci", "ci"]);
  });

  it.each(["idle", "waiting"])("retains eight hours of silence when a %s sibling entered a CI wait five minutes ago", (status) => {
    const tree = [
      ticket(10, { status, lastProgressAt: minsAgo(5), pr: pr(55, { readiness: { checks: "pending" } }) }),
      ticket(11, { lastProgressAt: minsAgo(480) }),
    ];
    const fx = new FlowIndex(flowWith([rollup("project", { ticketThreads: ["th-10", "th-11"] })], [node(10, "project"), node(11, "project")]));
    const d = dispatchOf(tree, [], fx, { now: NOW, stallThresholdMins: 120 });
    const ctx = healthCtx(d, fx, 120, NOW);
    const inv = investigations(d, { ...ctx, graph: fx, graphGroups: true, graphStale: false, t3Down: false });
    const row = glanceRows(initRows(d, ctx, true), inv, null)[0]!;
    expect(row.sig).toMatchObject({ kind: "silent", mins: 480, thread: "th-11" });
    expect(row.waits).toMatchObject([{ ref: "widgets#10", code: "ci" }]);
    expect(glanceState(row)).toBe("stalled");
  });

  it.each(["running", "launching"])("keeps a %s worker live beside a ticket waiting on CI", (status) => {
    const tree = [
      ticket(10, { status: "waiting", pr: pr(55, { readiness: { checks: "pending" } }), workers: [worker("active", { status })] }),
      ticket(11, { lastProgressAt: minsAgo(480) }),
    ];
    const fx = new FlowIndex(null);
    const d = dispatchOf(tree, [], fx, { now: NOW, stallThresholdMins: 120 });
    const ctx = healthCtx(d, fx, 120, NOW);
    expect(investigations(d, { ...ctx, graph: fx, graphGroups: true, graphStale: false, t3Down: false })).toEqual([]);
  });

  it("counts a worker failure once and retains its parent ticket's confirmed stall", async () => {
    const report = card({ kind: "report", ticket: "th-10", watch: { cause: "busyStall", since: minsAgo(180) } });
    const parent = ticket(10, { status: "running", busySince: minsAgo(180), upAt: minsAgo(400), workers: [worker("w", { status: "failed" })] });
    const { sources } = await mountPane(
      <GlanceContext.Provider value={true}>
        <TestOverview><Initiatives /></TestOverview>
      </GlanceContext.Provider>,
      boardState({ tree: [parent], cards: [report] }),
    );
    await act(async () => {
      sources.last().fail();
      await vi.advanceTimersByTimeAsync(0);
    });
    await act(async () => void (await vi.advanceTimersByTimeAsync(3 * 3600_000)));
    expect(document.querySelector(".pg-summary")).toHaveTextContent(/^1 blocked$/);
    expect(document.querySelector(".ini-g-state")).toHaveTextContent(/Worker failed.*Stalled 3h/);
  });

  it.each([
    { epic: false, due: false, running: true }, { epic: false, due: true, running: true },
    { epic: true, due: false, running: true }, { epic: true, due: true, running: true },
    { epic: false, due: true, running: false },
  ])("keeps a stall visible (epic watcher $epic, decision due $due, running sibling $running)", async ({ epic, due, running }) => {
    const report = card({ kind: "report", ticket: "th-10", watch: { cause: "busyStall", since: minsAgo(180) } });
    const stuck = ticket(10, { isEpicWatcher: epic, status: "running", busySince: minsAgo(180), upAt: minsAgo(400) });
    const sibling = ticket(11, { parentIssue: epic ? "acme/widgets#10" : null, status: "idle", workers: running ? [worker("busy", { status: "running" })] : [] });
    const cards = due ? [report, card({ id: "gate", ticket: "th-11" })] : [report];
    await mountPane(
      <GlanceContext.Provider value={true}>
        <TestOverview><Initiatives /></TestOverview>
      </GlanceContext.Provider>,
      boardState({ tree: [stuck, sibling], cards }),
    );
    const hero = within(screen.getByRole("region", { name: "Initiative progress" }));
    expect(hero.getByRole("button", { name: due ? "1 needs you" : "1 stalled" })).toBeInTheDocument();
    expect(document.querySelector(".ini-g-health")).toHaveTextContent(due ? "Needs you" : "Stalled");
    expect(document.querySelector(".ini-g-state")).toHaveTextContent("Stalled 3h");
    expect(hero.queryByRole("button", { name: /moving/ })).toBeNull();
    expect(hero.getByRole("button", { name: running ? "1 worker running" : "0 workers running" })).toBeInTheDocument();
    const stuckLane = hero.getByRole("heading", { name: /What’s stuck/ }).closest("section");
    expect(stuckLane).toHaveTextContent("Stalled 3h");
    if (running) expect(stuckLane).toHaveTextContent(/Running|1 worker/);
    expect(document.querySelectorAll(".pg-work")).toHaveLength(1);
  });

  it.each([false, true])("holds a focused worker when its ticket leaves (sibling stays: %s)", async (sibling) => {
    const standalone = ticket(91, { issue: null, repo: null, workers: [worker("solo", { status: "running" })] });
    const rest = sibling ? [ticket(92, { issue: null, repo: null })] : [];
    const { user, emit } = await mountPane(
      <GlanceContext.Provider value={true}>
        <TestOverview>
          <Initiatives />
        </TestOverview>
      </GlanceContext.Provider>,
      boardState({ tree: [standalone, ...rest] }),
    );
    expect(screen.getByRole("button", { name: "All groups 1" })).toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "1 worker running" }));
    const button = screen.getByRole("button", { name: /solo label/ });
    act(() => button.focus());
    await emit(boardState({ rev: 2, tree: rest }));
    expect(button).toHaveFocus();
    expect(button).toHaveAttribute("aria-disabled", "true");
    expect(button).toHaveTextContent("No longer listed");
    expect(screen.getByRole("button", { name: "0 workers running" })).toHaveAttribute("aria-disabled", "true");
  });

  it("keeps stalled queue members out of the phone's ready results", async () => {
    const { user } = await mountPane(
      <FilterProvider storage={null}>
        <FilterBar includeRollups />
        <GlanceContext.Provider value="phone">
          <GlanceOverviewSlot.Provider value={{ target: document.createElement("div") }}>
            <Initiatives />
          </GlanceOverviewSlot.Provider>
        </GlanceContext.Provider>
      </FilterProvider>,
      boardState({ flow: true, tree }),
      { flow: rootedFlow() },
    );
    expect(part("run-7", "ini-g-health")).toHaveTextContent("Blocked");
    await user.click(screen.getByRole("button", { name: "Status filter" }));
    await user.click(screen.getByRole("checkbox", { name: "ready to launch" }));
    expect(ids()).toEqual(["epic:acme/widgets#50"]);
  });

  it("leaves an epic's root to the initiative its graph node names", async () => {
    const flow = rootedFlow();
    const nodes = (flow.graph?.nodes ?? []).map((n) => (n.id === "acme/widgets#50" ? { ...n, initiativeId: "run-7" } : n));
    await mount({ flow: true, tree })({ flow: { ...flow, graph: { nodes, edges: [], warnings: [] } } });
    expect(ids()).toEqual(["run-1", "run-7"]);
  });

  it("leaves out work outside the flow, a finished epic, Standalone, an issue a ticket holds and a rollup whose ticket sits on another row", async () => {
    const id = (n: number) => `acme/widgets#${n}`;
    const outside = rollup("milestone:1.5", { kind: "milestone", name: "Milestone 1.5", runId: null, epicId: null, progress: { ...noProgress, waiting: 1, graphWaiting: [id(43)] } });
    const finished = { ...exportsEpic, id: "epic:acme/widgets#50", epicId: id(50), completed: true };
    const adHoc = rollup("ad_hoc", { kind: "ad_hoc", name: "Standalone", runId: null, epicId: null, progress: { ...noProgress, ready: 1, graphReady: [id(31)] } });
    const held = { ...billing, id: "track:ops", name: "Ops", progress: { ...noProgress, ready: 1, graphReady: [id(12)] } };
    const elsewhere = { ...billing, id: "run-2", kind: "epic_run", runId: "run-2", ticketThreads: ["th-12"] };
    const flow = queuedFlow([outside, finished, adHoc, held]);
    await mount({ flow: true, tree })({ flow: { ...flow, initiatives: [elsewhere, ...(flow.initiatives ?? [])] } });
    expect(ids()).toEqual(["run-1"]);
    expect(screen.getByTestId("summary")).toHaveTextContent(/^1$/);
  });

  it("keeps one row when a ticket joins the initiative, and takes the ticket's issue out of its queued work", async () => {
    const { emit } = await mount({ flow: true, tree })({ flow: queuedFlow() });
    expect(cells("track:billing")[2]).toBe("2 open · ? total · 2 ready");
    await emit(boardState({ flow: true, tree: [...tree, ticket(30)], rev: 2 }));
    expect(ids()).toEqual(["run-1", "track:billing", "epic:acme/widgets#40"]);
    expect(cells("track:billing").slice(2, 4)).toEqual(["1 open · 1 idle · 1 ready", "widgets#30"]);
    expect(screen.getByTestId("summary")).toHaveTextContent(/^3 1 blocked blocker$/);
  });

  it("finds the row by its name and its queued issues under a search", async () => {
    const { user } = await mountPane(
      <FilterProvider storage={null}>
        <FilterBar />
        <Summary />
        <Initiatives />
      </FilterProvider>,
      boardState({ flow: true, tree }),
      { flow: queuedFlow() },
    );
    const box = screen.getByRole("searchbox", { name: "Search the board" });
    const search = async (q: string) => {
      await user.clear(box);
      await user.type(box, q);
      await act(async () => void (await vi.advanceTimersByTimeAsync(200)));
    };
    await search("invoice");
    expect(ids()).toEqual(["track:billing"]);
    expect(screen.getByTestId("summary")).toHaveTextContent(/^1\/3$/);
    await search("export formats");
    expect(ids()).toEqual(["epic:acme/widgets#40"]);
    await search("widgets#43");
    expect(ids()).toEqual(["epic:acme/widgets#40"]);
  });

  it("names every stalled ticket with its own silence duration and last known feed note instead of Cause unknown", async () => {
    const tree = [
      ticket(12, { title: "Reindex search on deploy", lastProgressAt: minsAgo(49 * 60) }),
      ticket(13, { title: "Alert on reindex lag", lastProgressAt: minsAgo(25 * 60) }),
    ];
    const feed = [{ handle: "n1", label: "widgets#12", ticket: "th-12", head: "Bulk write refused on [[pr:widgets#410]]. Retry with a smaller batch.", kind: "note", iso: minsAgo(49 * 60) }];
    await mount({ tree, feed })();
    const r = row("repo:acme/widgets");
    expect(r.querySelector(".ini-c-health")).toHaveTextContent(/^Stalled 25h$/);
    expect(r.querySelector(".ini-why")).toHaveTextContent("widgets#13 (25h), widgets#12 (49h) · widgets#12: Bulk write refused on widgets#410.");
    expect(r.querySelector(".ini-why")).not.toHaveTextContent(/Cause unknown/i);
    expect(r.querySelector(".ini-why")).toHaveAttribute("title", "Cause unknown.\nwidgets#13, silent 25h, no worker. No note.\nwidgets#12, silent 49h, no worker. Last note: Bulk write refused on widgets#410. Retry with a smaller batch.");
  });

  it("names the workers of a silent ticket and who left its last note, and never quotes a pull request event", async () => {
    const tree = [
      ticket(12, {
        title: "Reindex search on deploy",
        lastProgressAt: minsAgo(49 * 60),
        latest: { kind: "event", head: "PR #81 opened", at: "09:00", iso: minsAgo(48 * 60), role: "worker", label: "widgets#12 PR 1/2", thread: "w-1" },
        last: { kind: "note", head: "Waiting for the shard map", at: "08:00", iso: minsAgo(50 * 60) },
        workers: [worker("w-1", { label: "widgets#12 PR 1/2", status: "idle", upAt: minsAgo(49 * 60) }), worker("w-2", { label: "widgets#12 PR 2/2", status: "idle", upAt: minsAgo(49 * 60) })],
      }),
    ];
    const feed = [{ handle: "n1", label: "widgets#12 PR 2/2", ticket: "th-12", head: "Shard map is missing a region", kind: "note", iso: minsAgo(49 * 60) }];
    await mount({ tree, feed })();
    const why = row("repo:acme/widgets").querySelector(".ini-why")!;
    expect(why).toHaveTextContent("widgets#12: Shard map is missing a region");
    expect(why).toHaveAttribute("title", "Cause unknown.\nwidgets#12, silent 49h, worker PR 1/2, PR 2/2. Last note from PR 2/2: Shard map is missing a region");
  });

  it("quotes a real note, never a gate that was dismissed", async () => {
    const gate = { handle: "g1", kind: "gate", head: "Ship now?", iso: minsAgo(25 * 60), at: "09:00", dismissed: true };
    const tree = [
      ticket(12, { title: "Reindex search on deploy", lastProgressAt: minsAgo(49 * 60) }),
      ticket(13, { title: "Alert on reindex lag", lastProgressAt: minsAgo(25 * 60), last: gate }),
    ];
    const feed = [{ handle: "n1", label: "widgets#12", ticket: "th-12", head: "Bulk write refused", kind: "note", iso: minsAgo(49 * 60) }];
    await mount({ tree, feed })();
    const why = row("repo:acme/widgets").querySelector(".ini-why");
    expect(why).toHaveTextContent("widgets#13 (25h), widgets#12 (49h) · widgets#12: Bulk write refused");
    expect(why).not.toHaveTextContent("Ship now?");
  });

  it("keeps a paused ticket beside the silent one and quotes notes, not board events", async () => {
    const tree = [
      ticket(12, { title: "Reindex search on deploy", status: "paused", paused: true, lastProgressAt: minsAgo(9 * 60) }),
      ticket(13, { title: "Alert on reindex lag", lastProgressAt: minsAgo(25 * 60) }),
    ];
    const feed = [{ handle: "e1", label: "widgets#13", ticket: "th-13", head: "widgets#13 moved to another track", kind: "event", iso: minsAgo(25 * 60) }];
    await mount({ tree, feed })();
    const why = row("repo:acme/widgets").querySelector(".ini-why");
    expect(why).toHaveTextContent("widgets#13 · Alert on reindex lag · no worker · widgets#12 · Paused");
    expect(why).not.toHaveTextContent("another track");
  });
});
