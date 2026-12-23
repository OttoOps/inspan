import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { BoardState } from "../api/generated/BoardState";
import type { FlowView } from "../api/generated/FlowView";
import { PaneNavContext } from "../layout/nav";
import { boardState, card } from "../test/fixtures";
import { pr, ticket } from "../test/tickets";
import { attentionOf } from "./attention";
import { calmSummary, heldQueue, heldSummary, isBoardVirgin } from "./calm";
import { NeedsCalm, NeedsSingleAside } from "./Calm";
import { InspectProvider, useInspector } from "./inspect";

const NOW = Date.parse("2026-12-22T17:00:00Z");

function Seen() {
  const { current } = useInspector();
  return <p data-testid="inspected">{current ? `${current.kind} ${current.key}` : ""}</p>;
}

function virginBoard(overrides: Partial<BoardState> = {}): BoardState {
  return boardState({
    cards: [],
    tree: [],
    feed: [],
    asks: [],
    settled: { tickets: [], asks: [] },
    newIssues: [],
    dismissedIssues: [],
    openTickets: 0,
    counts: { cards: 0, tickets: 0, running: 0, settled: 0, newIssues: 0, closedAsks: 0 },
    capacity: {
      slotsUsed: 0,
      slotsCap: 2,
      slotsFree: 2,
      activeWorkUsed: 0,
      activeWorkCap: 4,
      activeWorkFree: 4,
      activeRunningWorkers: 0,
      waitingPersonOpenTickets: 0,
      waitingPersonLaunchOffers: 0,
    },
    history: undefined,
    ...overrides,
  });
}

const queuedIssue = (repo: string, number: number, kind = "starts") => ({
  repo,
  number,
  label: `${repo.split("/")[1]}#${number}`,
  url: `https://github.com/${repo}/issues/${number}`,
  title: `Issue ${number}`,
  priority: null,
  milestone: null,
  createdAt: `2026-12-22T16:00:0${number % 10}Z`,
  parent: null,
  unblockedBy: [],
  wait: { kind, actor: "work", hold: "none", next: "a slot frees up", targets: [] },
});
const queueOf = (...queue: ReturnType<typeof queuedIssue>[]) => ({ enabled: true, launch: "auto", capacity: { free: 1 }, queue }) as unknown as FlowView;
const lineOf = (flow: FlowView) => calmSummary(boardState({ flow: true }), flow, attentionOf([], NOW), NOW).flowReady!;

describe("calm board model", () => {
  it("names the owner when two queued issues share a repository name and number", () => {
    const line = lineOf(queueOf(queuedIssue("acme/api", 1), queuedIssue("globex/api", 1), queuedIssue("acme/web", 2)));
    expect([line.next, ...line.following].map((x) => x.ref)).toEqual(["acme/api#1", "globex/api#1", "web#2"]);
  });

  it("keeps the queue line in place while it is held and says which issue left", () => {
    const was = lineOf(queueOf(queuedIssue("acme/api", 1), queuedIssue("acme/api", 2), queuedIssue("acme/api", 3)));
    const now = heldQueue(was, queueOf(queuedIssue("acme/api", 4), queuedIssue("acme/api", 3), queuedIssue("acme/api", 2, "flowFull")));
    expect([now.next, ...now.following].map((x) => [x.ref, x.status.text])).toEqual([
      ["api#1", "Left the queue"],
      ["api#2", "Flow limit full"],
      ["api#3", "Starts next"],
    ]);
    expect([now.split, now.sharedStatus]).toEqual([false, null]);
    expect(heldQueue(was, null).sharedStatus?.text).toBe("Not confirmed");
    expect(heldQueue(was, queueOf()).sharedStatus).toBeNull();
  });

  it("counts the held button's work again when some or all of it is gone", () => {
    const at = (flow: FlowView | null, over = {}) => calmSummary(boardState({ flow: true, ...over }), flow, attentionOf([], NOW), NOW);
    const was = at(queueOf(queuedIssue("acme/api", 1)));
    const label = (flow: FlowView | null, over = {}) => heldSummary(was, at(flow, over), flow).nextAction?.label;
    expect(was.nextAction?.label).toBe("1 ready in Queue");
    expect(label(queueOf())).toBe("0 ready in Queue");
    expect(label(null)).toBe("Open Queue");
    const counts = { cards: 0, tickets: 0, running: 0, settled: 0, newIssues: 2, closedAsks: 0 };
    expect(label(queueOf(queuedIssue("acme/api", 1), queuedIssue("acme/api", 2)), { counts })).toBe("2 ready in Queue");
    const triage = at(null, { counts });
    expect(triage.nextAction?.label).toBe("Triage 2 reports");
    expect(heldSummary(triage, at(null), null).nextAction).toMatchObject({ kind: "triage", count: 0, label: "Triage 0 reports" });
  });

  it("says pull requests passed CI only when every ready one has passing checks", () => {
    const passing = { checks: "passing" };
    const moving = (...prs: ReturnType<typeof pr>[]) => calmSummary(boardState({ tree: prs.map((p, i) => ticket(i + 1, { pr: p })) }), null, attentionOf([], NOW), NOW).moving;
    expect(moving(pr(7, { verdict: "ready", readiness: passing }))).toMatchObject({ prsReady: 1, prsPassed: true });
    expect(moving(pr(7, { verdict: "ready", readiness: passing }), pr(8, { state: "queued", verdict: "queued" }))).toMatchObject({ prsReady: 2, prsPassed: false });
  });

  it("counts a broken pull request a ticket holds beside its first one", () => {
    const url = "https://github.com/acme/api/pull/8";
    const tree = [ticket(7, { pr: pr(7, { verdict: "ready" }), otherPrs: [pr(8, { url, verdict: "checksFailing" })] })];
    expect(calmSummary(boardState({ tree }), null, attentionOf([], NOW), NOW).moving).toMatchObject({ prsReady: 1, prsFailing: 1, broken: "api#8 CI failing" });
  });

  it("gives no row a line of its own when issues that shared a reason stop sharing it during a hold", () => {
    const was = lineOf(queueOf(queuedIssue("acme/api", 1), queuedIssue("acme/api", 2), queuedIssue("acme/api", 3)));
    const summary = { ...calmSummary(boardState({ flow: true }), queueOf(queuedIssue("acme/api", 2)), attentionOf([], NOW), NOW), flowReady: heldQueue(was, queueOf(queuedIssue("acme/api", 2, "flowFull"), queuedIssue("acme/api", 3))) };
    const { container } = render(<NeedsCalm mode="clear" summary={summary} hiddenCount={0} filterOn={false} offline={false} lastLiveAt={NOW} phone trail={null} freeMark={{}} />);
    expect(container.querySelector(".cm-queue-row .cm-queue-why")).toBeNull();
    expect(screen.getAllByRole("button", { name: /^Inspect api#/ }).map((b) => b.getAttribute("aria-label"))).toEqual(["Inspect api#1: Issue 1, Left the queue", "Inspect api#2: Issue 2, Flow limit full", "Inspect api#3: Issue 3, Starts next"]);
    expect(container.querySelector(".cm-queue-left")).toHaveTextContent("Left the queue");
  });

  it("recognizes a truly empty first-time board even with a partial flow object", () => {
    expect(isBoardVirgin(virginBoard(), {} as FlowView)).toBe(true);
    expect(isBoardVirgin(boardState(), null)).toBe(false);
    expect(isBoardVirgin(virginBoard({ counts: { cards: 0, tickets: 0, running: 0, settled: 1, newIssues: 0, closedAsks: 0 } }), null)).toBe(false);
  });

  it("summarizes what landed, what is moving, real wake times, and one next action", () => {
    const snoozed = card({ id: "snz", snoozedUntil: "2026-12-22T18:30:00Z" });
    const attention = attentionOf([snoozed], NOW);
    const b = boardState({
      counts: { cards: 0, tickets: 3, running: 2, settled: 0, newIssues: 5, closedAsks: 0 },
      capacity: {
        slotsUsed: 3,
        slotsCap: 10,
        slotsFree: 7,
        activeWorkUsed: 4,
        activeWorkCap: 10,
        activeWorkFree: 6,
        activeRunningWorkers: 2,
        waitingPersonOpenTickets: 0,
        waitingPersonLaunchOffers: 0,
      },
      tree: [
        {
          thread: "t1",
          label: "atlas#400",
          status: "running",
          done: false,
          pr: { url: "https://github.com/acme/atlas/pull/410", number: 410, state: "open", verdict: "checksFailing" },
        },
        {
          thread: "t2",
          label: "ledger#103",
          status: "idle",
          done: false,
          pr: { url: "https://github.com/acme/ledger/pull/152", number: 152, state: "open", verdict: "ready" },
        },
        {
          thread: "t3",
          label: "ledger#201",
          status: "done",
          done: true,
        },
      ],
      history: {
        status: "complete",
        asOf: "2026-12-22T17:00:00Z",
        from: "2026-12-22T16:00:00Z",
        recordedSince: "2026-12-22T15:00:00Z",
        observedThrough: "2026-12-22T17:00:00Z",
        windowMins: 60,
        staleAfter: null,
        error: null,
        gaps: [],
        truncated: false,
        merges: { total: 2, shown: 2 },
        starts: { total: 3, shown: 3 },
        events: [
          {
            id: "m1",
            kind: "merge",
            observedAt: "2026-12-22T16:45:00Z",
            mergedAt: "2026-12-22T16:44:00Z",
            pr: { forge: "github", repo: "acme/ledger", number: 305, reference: "acme/ledger#305", url: "https://github.com/acme/ledger/pull/305" },
            tickets: [],
            repo: "acme/ledger",
            project: null,
          },
        ],
      },
    });
    const s = calmSummary(b, null, attention, NOW);
    expect(s.virgin).toBe(false);
    expect(s.away.merges).toBe(2);
    expect(s.away.starts).toBe(3);
    expect(s.away.doneToSettle).toBe(1);
    expect(s.away.landed).toEqual(["ledger#305"]);
    expect(s.moving.workers).toBe(2);
    expect(s.moving.prsFailing).toBe(1);
    expect(s.moving.broken).toBe("atlas#410 CI failing");
    expect(s.moving.prsReady).toBe(1);
    expect(s.moving.nextWake?.count).toBe(1);
    expect(s.nextAction).toEqual({ kind: "triage", label: "Triage 5 reports", count: 5, pane: "newIssues" });
  });

  it("never invents a wake time when no card is snoozed", () => {
    const s = calmSummary(boardState(), null, attentionOf([], NOW), NOW);
    expect(s.moving.nextWake).toBeNull();
  });
});

describe("NeedsCalm view states", () => {
  it("distinguishes offline, filtered, virgin, and earned clear states", async () => {
    const user = userEvent.setup();
    const reveal = vi.fn();
    const emptySummary = calmSummary(virginBoard(), null, null, NOW);

    const { rerender } = render(
      <PaneNavContext.Provider value={reveal}>
        <NeedsCalm mode="offline" summary={emptySummary} hiddenCount={0} filterOn={false} offline lastLiveAt={NOW} phone={false} trail={null} freeMark={{}} />
      </PaneNavContext.Provider>,
    );
    expect(screen.getByText("Offline. Decisions unconfirmed.")).toBeInTheDocument();
    expect(screen.queryByText("No decisions due.")).toBeNull();

    rerender(
      <PaneNavContext.Provider value={reveal}>
        <NeedsCalm mode="filtered" summary={emptySummary} hiddenCount={4} filterOn offline={false} lastLiveAt={NOW} phone={false} trail={null} freeMark={{}} />
      </PaneNavContext.Provider>,
    );
    expect(screen.getByText("No cards match the filter.")).toBeInTheDocument();
    expect(screen.getByText("4 decisions hidden")).toBeInTheDocument();
    expect(screen.queryByText(/^Last live/)).toBeNull();

    rerender(
      <PaneNavContext.Provider value={reveal}>
        <NeedsCalm mode="filtered" summary={emptySummary} hiddenCount={4} filterOn offline lastLiveAt={NOW} phone={false} trail={null} freeMark={{}} />
      </PaneNavContext.Provider>,
    );
    expect(screen.getByText("4 decisions hidden")).toBeInTheDocument();
    expect(screen.getByText(/^Last live/)).toBeInTheDocument();

    rerender(
      <PaneNavContext.Provider value={reveal}>
        <NeedsCalm mode="virgin" summary={emptySummary} hiddenCount={0} filterOn={false} offline={false} lastLiveAt={NOW} phone={false} trail={null} freeMark={{}} />
      </PaneNavContext.Provider>,
    );
    expect(screen.getByText("Ready for work")).toBeInTheDocument();
    expect(screen.getByText("4 slots ready")).toBeInTheDocument();

    const active = calmSummary(
      boardState({ counts: { cards: 0, tickets: 2, running: 2, settled: 0, newIssues: 3, closedAsks: 0 } }),
      null,
      attentionOf([], NOW),
      NOW,
    );
    rerender(
      <PaneNavContext.Provider value={reveal}>
        <NeedsCalm mode="clear" summary={active} hiddenCount={0} filterOn={false} offline={false} lastLiveAt={NOW} phone trail={null} freeMark={{}} />
      </PaneNavContext.Provider>,
    );
    expect(screen.getByText("No decisions due.")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Triage 3 reports" }));
    expect(reveal).toHaveBeenCalledWith("newIssues");
  });

  it("shows Next in queue with wait reason or Can start now, explicit worker units, and up to three titles beside a single decision", async () => {
    const user = userEvent.setup();
    const reveal = vi.fn();
    const b = boardState({
      flow: true,
      counts: { cards: 1, tickets: 1, running: 1, settled: 0, newIssues: 4, closedAsks: 0 },
      capacity: {
        slotsUsed: 1,
        slotsCap: 10,
        slotsFree: 9,
        activeWorkUsed: 9,
        activeWorkCap: 20,
        activeWorkFree: 11,
        activeRunningWorkers: 9,
        waitingPersonOpenTickets: 1,
        waitingPersonLaunchOffers: 0,
      },
      tree: [
        {
          thread: "t1",
          label: "atlas#400",
          title: "Reindex search on deploy",
          status: "running",
          done: false,
          workers: [
            { thread: "w1", label: "atlas#400 PR 1/2 1", status: "running", done: false },
            { thread: "w2", label: "atlas#400 PR 1/2 2", status: "running", done: false },
          ],
        },
      ],
    });
    const mkFlow = (waitKind: "flowFull" | "starts", free: number, hold = waitKind === "starts" ? "none" : "enforced") =>
      ({
        enabled: true,
        launch: "auto",
        capacity: { free },
        queue: [
          {
            repo: "acme/ledger",
            number: 900,
            label: "ledger#900",
            url: "https://github.com/acme/ledger/issues/900",
            title: "Verify the backfill on empty accounts",
            priority: null,
            milestone: null,
            createdAt: "2026-12-22T16:00:00Z",
            parent: null,
            unblockedBy: [],
            wait: { kind: waitKind, actor: "work", hold, next: "a slot frees up", targets: [] },
          },
          {
            repo: "acme/ledger",
            number: 901,
            label: "ledger#901",
            url: "https://github.com/acme/ledger/issues/901",
            title: "Keep cursors across retries",
            priority: null,
            milestone: null,
            createdAt: "2026-12-22T16:05:00Z",
            parent: null,
            unblockedBy: [],
            wait: { kind: waitKind, actor: "work", hold, next: "a slot frees up", targets: [] },
          },
          {
            repo: "acme/atlas",
            number: 900,
            label: "atlas#900",
            url: "https://github.com/acme/atlas/issues/900",
            title: "Highlight blocked branches",
            priority: null,
            milestone: null,
            createdAt: "2026-12-22T16:10:00Z",
            parent: null,
            unblockedBy: [],
            wait: { kind: waitKind, actor: "work", hold, next: "a slot frees up", targets: [] },
          },
        ],
      }) as unknown as FlowView;

    const fullSummary = calmSummary(b, mkFlow("flowFull", 0), attentionOf([], NOW), NOW);
    expect(fullSummary.flowReady?.next.status.text).toBe("Flow limit full");
    expect(fullSummary.flowReady?.following.map((x) => x.ref)).toEqual(["ledger#901", "atlas#900"]);
    const openSummary = calmSummary(b, mkFlow("starts", 2), attentionOf([], NOW), NOW);
    expect(openSummary.flowReady?.next.status).toMatchObject({ text: "Starts next", tone: "ready" });
    const unconfirmed = calmSummary(b, mkFlow("starts", 2, "enforced"), attentionOf([], NOW), NOW);
    expect(unconfirmed.flowReady?.next.status).toEqual({ text: "Waits on GitHub", tone: "hold", detail: "Waits until a slot frees up." });

    const { rerender } = render(
      <PaneNavContext.Provider value={reveal}>
        <NeedsCalm mode="clear" summary={fullSummary} hiddenCount={0} filterOn={false} offline={false} lastLiveAt={NOW} phone={false} trail={null} freeMark={{}} />
      </PaneNavContext.Provider>,
    );
    expect(screen.getByText("9 workers running")).toBeInTheDocument();
    expect(screen.getByText("Flow limit full")).toBeInTheDocument();
    expect(screen.getByText("Verify the backfill on empty accounts")).toBeInTheDocument();

    rerender(
      <PaneNavContext.Provider value={reveal}>
        <NeedsCalm mode="clear" summary={openSummary} hiddenCount={0} filterOn={false} offline={false} lastLiveAt={NOW} phone trail={null} freeMark={{}} />
      </PaneNavContext.Provider>,
    );
    expect(screen.getByText("Starts next")).toBeInTheDocument();
    expect(screen.getByText("Highlight blocked branches")).toBeInTheDocument();

    rerender(
      <PaneNavContext.Provider value={reveal}>
        <NeedsSingleAside summary={fullSummary} offline />
      </PaneNavContext.Provider>,
    );
    expect(screen.queryByRole("button", { name: /Next in queue/ })).toBeNull();
    rerender(
      <PaneNavContext.Provider value={reveal}>
        <InspectProvider>
          <Seen />
          <NeedsSingleAside summary={fullSummary} offline={false} />
        </InspectProvider>
      </PaneNavContext.Provider>,
    );
    expect(screen.getByText("Flow limit full")).toBeInTheDocument();
    expect(screen.getByText("Keep cursors across retries")).toBeInTheDocument();
    expect(screen.getByText("Highlight blocked branches")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /Next in queue/ }));
    expect(reveal).toHaveBeenCalledWith("flow");
    await user.click(screen.getByRole("button", { name: /^Inspect atlas#900/ }));
    expect(screen.getByTestId("inspected")).toHaveTextContent("issue acme/atlas#900");
  });
});
