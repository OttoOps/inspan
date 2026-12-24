import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { InspectProvider, useInspector } from "../panes/inspect";
import { boardState, card, flowView } from "../test/fixtures";
import { capacity as flowCapacity } from "../test/flow";
import { pr, ticket, worker } from "../test/tickets";
import { renderWithStore } from "./harness";
import { Telemetry } from "./Telemetry";

const capacity = boardState().capacity;

function routing(overrides: Record<string, JsonValue> = {}): JsonValue {
  return {
    mode: "pool",
    pool: "claude",
    strategy: "weighted",
    shareBasis: "picks",
    picks: 12,
    window: "24h",
    error: null,
    runningError: null,
    members: [
      { instanceId: "claude-a", status: "limited", share: 0.25, reason: "limited until 21:00", running: 0, limitedUntil: null, limitedUntilLocal: "21:00 UTC", limitReason: "5h window" },
      { instanceId: "claude-b", status: "ready", share: 0.75, reason: "", running: 2 },
    ],
    ...overrides,
  };
}

function Inspect() {
  const inspector = useInspector();
  return (
    <button type="button" onClick={() => inspector.inspect({ kind: "ticket", key: "th-1", worker: null }, null)}>
      Inspect
    </button>
  );
}

function renderStrip(opts: Parameters<typeof renderWithStore>[1] = {}, onNeedsJump = vi.fn(), onQueue = vi.fn(() => true)) {
  const out = renderWithStore(
    <InspectProvider>
      <Inspect />
      <Telemetry onNeedsJump={onNeedsJump} onQueue={onQueue}>
        <input aria-label="Search the board" />
      </Telemetry>
      <p>Pane body</p>
    </InspectProvider>,
    opts,
  );
  return { ...out, onNeedsJump, onQueue };
}

const slots = () => screen.getByRole("button", { name: /^Capacity:/ });
const details = () => screen.queryByRole("group", { name: "Capacity details" });
const row = (term: string) => within(details() as HTMLElement).getByText(term, { selector: "dt" }).closest(".cap-row") as HTMLElement;

describe("Telemetry strip", () => {
  it("names the running workers, the issues in progress and the room left", async () => {
    const { emit } = renderStrip();
    await emit({ flowMaxTickets: 3, tree: [ticket(1)] });
    expect(slots()).toHaveTextContent(/^Capacity: 1 worker running · 1 issue in progress · room for 1$/);
    expect(slots()).toHaveAccessibleName("Capacity: 1 worker running · 1 issue in progress · room for 1");
    expect(slots()).toHaveAccessibleDescription("Capacity: 1 of 4 execution slots used, 1 worker running");
    expect(slots()).toHaveAttribute("aria-expanded", "false");
    expect(slots()).not.toHaveTextContent(/slot/);
    expect(slots().querySelector(".dot")).toHaveAttribute("data-tone", "info");
    expect(details()).toBeNull();
  });

  it("counts the issues the pane lists, an epic's watcher included, and leaves the room to the server", async () => {
    const { emit } = renderStrip();
    await emit({ capacity: { ...capacity, slotsUsed: 1, slotsFree: 1 }, tree: [ticket(1, { isEpicWatcher: true }), ticket(2), ticket(3, { done: true })] });
    expect(slots()).toHaveTextContent("2 issues in progress · room for 1");
  });

  it("surfaces a full execution budget while collapsed", async () => {
    const { emit } = renderStrip();
    await emit({ capacity: { ...capacity, activeWorkUsed: 4, activeWorkFree: 0, activeRunningWorkers: 3 }, tree: [ticket(1)] });
    expect(slots()).toHaveAccessibleName("Capacity: 3 workers running · 1 issue in progress · slots full");
    expect(slots()).toHaveAccessibleDescription("Capacity: 4 of 4 execution slots used, full, 3 workers running");
    expect(slots().querySelector(".dot")).toHaveAttribute("data-tone", "warn");
  });

  it("surfaces a full ticket cap with execution slots to spare", async () => {
    const { emit } = renderStrip();
    await emit({ capacity: { ...capacity, slotsUsed: 2, slotsFree: 0 }, tree: [ticket(1), ticket(2)] });
    expect(slots()).toHaveAccessibleName("Capacity: 1 worker running · 2 issues in progress · cap full");
    expect(slots()).toHaveAccessibleDescription("Capacity: 1 of 4 execution slots used, 1 worker running, ticket cap full at 2 of 2 open tickets");
    expect(slots().querySelector(".dot")).toHaveAttribute("data-tone", "warn");
  });

  it("names both full budgets at once", async () => {
    const { emit } = renderStrip();
    await emit({ capacity: { ...capacity, slotsUsed: 2, slotsFree: 0, activeWorkUsed: 4, activeWorkFree: 0, activeRunningWorkers: 0 } });
    expect(slots()).toHaveAccessibleDescription("Capacity: 4 of 4 execution slots used, full, 0 workers running, ticket cap full at 2 of 2 open tickets");
  });

  it("discloses the ticket cap, free slots, merges, waits and pool health on demand", async () => {
    const user = userEvent.setup();
    const flow = flowView({ waitingByCause: { personOpenTickets: 0, personLaunchOffers: 0, dependency: 2, slot: 0 } });
    const { emit } = renderStrip({ flow });
    await emit({
      flow: true,
      flowMaxTickets: 3,
      routing: routing(),
      capacity: { ...capacity, slotsUsed: 2, slotsFree: 0 },
      tree: [ticket(1, { workers: [worker("w1", { pr: pr(81, { state: "merged", verdict: "merged" }) })] }), ticket(2, { isEpicWatcher: true, activeSlots: 0 })],
    });
    await user.click(slots());
    expect(slots()).toHaveAttribute("aria-expanded", "true");
    expect(slots()).toHaveAttribute("aria-controls", (details() as HTMLElement).id);
    expect(row("Execution slots")).toHaveTextContent("1 of 4 used, 3 free");
    expect(row("Execution slots")).not.toHaveAttribute("data-full");
    expect(row("Ticket cap")).toHaveTextContent("2 of 2 open tickets, 0 free. Full: new launches are refused");
    expect(row("Ticket cap")).toHaveAttribute("data-full");
    expect(row("Workers running")).toHaveTextContent("1");
    expect(row("Flow limit")).toHaveTextContent("3 flow slots at most");
    expect(row("Epic watchers")).toHaveTextContent("1 open, in neither budget");
    expect(row("Waiting")).toHaveTextContent("0 on a person · 2 on a dependency in the flow queue · 0 on a flow launch");
    expect(row("Merged")).toHaveTextContent("1 pull request on open tickets");
    expect(row("Launch pool")).toHaveTextContent("Pool claude: 1 ready, 1 limited");
    expect(within(details() as HTMLElement).getByRole("link", { name: "Open Queue" })).toHaveAttribute("href", "#queue");
    await user.click(screen.getByText("Pane body"));
    expect(details()).toBeNull();
  });

  it("answers first with the room left, who holds the slots and what waits", async () => {
    const user = userEvent.setup();
    const issue = { repo: "acme/widgets", number: 5, label: "widgets#5", url: "", title: "Trim the export", priority: null, milestone: null, createdAt: "", parent: null };
    const flow = flowView({
      launch: "auto",
      queue: [issue],
      capacity: flowCapacity({ flow: { used: 2, cap: 2, free: 0 }, free: 0, heldBy: "flow" }),
      waitingByCause: { personOpenTickets: 1, personLaunchOffers: 0, dependency: 0, slot: 1 },
    } as never);
    const { emit } = renderStrip({ flow });
    await emit({
      flow: true,
      cards: [card({ ticket: "th-1" })],
      capacity: { ...capacity, slotsUsed: 3, slotsCap: 5, slotsFree: 2, activeWorkUsed: 4, activeWorkCap: 8, activeWorkFree: 4, waitingPersonOpenTickets: 1 },
      tree: [ticket(1, { activeSlots: 1 }), ticket(2, { status: "running", activeSlots: 2 })],
    });
    await user.click(slots());
    const pop = within(details() as HTMLElement);
    expect(slots()).toHaveAccessibleName(/2 issues in progress · 2 below ticket cap$/);
    expect(pop.getByRole("heading", { name: "Room for 2 more tickets" })).toBeVisible();
    expect(pop.getByText("The flow is full. The next issue starts when a flow slot frees up.")).toBeVisible();
    const use = pop.getByRole("region", { name: "Who is using the slots" });
    expect(within(use).getAllByRole("listitem").map((li) => li.textContent)).toEqual(["1 needs you", "2 running", "1 other"]);
    const drawn = [...use.querySelectorAll("rect")].map((r) => r.getAttribute("data-tone"));
    expect(drawn).toEqual(["need", "run", "run", "used", "free", "free", "free", "free"]);
    const waits = pop.getByRole("region", { name: "What is waiting" });
    expect(waits).toHaveTextContent("1 decision for you");
    expect(waits).toHaveTextContent("1 for a flow slot");
    expect(waits).toHaveTextContent("Trim the exportwidgets#5");
  });

  it("says why nothing more can start while the ticket cap is full", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit({ capacity: { ...capacity, slotsUsed: 2, slotsFree: 0 } });
    await user.click(slots());
    const pop = within(details() as HTMLElement);
    expect(pop.getByRole("heading", { name: "No room for a new issue" })).toBeVisible();
    expect(pop.getByText("The ticket cap is full, so new launches are refused.")).toBeVisible();
  });

  it("says the flow waits are unknown until the flow queue loads", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip({ api: { flow: vi.fn(() => new Promise<never>(() => {})) } });
    await emit({ flow: true });
    await user.click(slots());
    expect(row("Waiting").querySelector("dd")).toHaveTextContent(/^0 on a person · flow waits unknown$/);
    await emit({ flow: true, capacity: { ...capacity, waitingPersonOpenTickets: 1 } });
    expect(row("Waiting")).toHaveTextContent("1 on a person · flow waits unknown");
  });

  it("leaves a snoozed card out of the cards waiting on a person", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip({ api: { flow: vi.fn(() => new Promise<never>(() => {})) } });
    const later = new Date(Date.now() + 3600_000).toISOString();
    await emit({ flow: true, cards: [card({ snoozedUntil: later })], capacity: { ...capacity, waitingPersonOpenTickets: 1 } });
    await user.click(slots());
    expect(row("Waiting").querySelector("dd")).toHaveTextContent(/^0 on a person · flow waits unknown$/);
  });

  it("treats a disabled flow snapshot as unknown once the board turns the flow on", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip({ flow: flowView({ enabled: false }) });
    await emit({ flow: true });
    await user.click(slots());
    expect(row("Waiting").querySelector("dd")).toHaveTextContent(/^0 on a person · flow waits unknown$/);
  });

  it("lists every wait cause at zero once the flow queue loads with nothing waiting", async () => {
    const user = userEvent.setup();
    const flow = flowView({ waitingByCause: { personOpenTickets: 0, personLaunchOffers: 0, dependency: 0, slot: 0 } });
    const { emit } = renderStrip({ flow });
    await emit({ flow: true });
    await screen.findByRole("button", { name: /^Capacity:/ });
    await user.click(slots());
    expect(row("Waiting").querySelector("dd")).toHaveTextContent(/^0 on a person · 0 on a dependency in the flow queue · 0 on a flow launch$/);
    expect(screen.queryByRole("group", { name: /^Waiting/ })).toBeNull();
  });

  it("explains the flow's slots in words, without hover, when the queue is capped", async () => {
    const user = userEvent.setup();
    const flow = flowView({
      launch: "ask",
      capacity: flowCapacity({ flow: { used: 3, cap: 8, free: 5 }, tickets: { used: 4, cap: 6, free: 2 }, free: 2, heldBy: "tickets", offers: 1, runs: [{ id: "r1", state: "active", slots: 2, busy: 2, free: 0 }] }),
      waitingByCause: { personOpenTickets: 0, personLaunchOffers: 1, dependency: 0, slot: 1 },
    });
    const { emit } = renderStrip({ flow });
    await emit({ flow: true });
    await user.click(await screen.findByRole("button", { name: /^Capacity:/ }));
    const pop = within(details() as HTMLElement);
    await user.click(pop.getByText("Every count, explained"));
    expect(pop.getByRole("heading", { name: "Flow queue" })).toBeVisible();
    expect(row("Free flow slots")).toHaveTextContent("2");
    expect(row("Free flow slots")).toHaveTextContent("The ticket cap leaves room for only 2 more tickets, fewer than the 5 the flow limit leaves.");
    expect(row("Launch mode")).toHaveTextContent("askA free slot raises a launch card for you to answer in Needs you.");
    expect(row("Ticket cap")).toHaveTextContent("epic watchers do not");
    expect(row("Run r1")).toHaveAttribute("data-full");
    expect(row("Waiting")).toHaveTextContent("slot: ready flow queue issues minus the open flow launch offers");
    expect(pop.queryByText("Flow limit", { selector: "dt" })).toBeInTheDocument();
    for (const el of (details() as HTMLElement).querySelectorAll(".cap-row [title]")) expect(el).toBeNull();
    expect((details() as HTMLElement).querySelector('[data-part="flow-stale"]')).toBeNull();
  });

  it.each([
    [0, "Paused tickets and epic watchers take none."],
    [90, "Paused tickets, tickets idle past the limit and epic watchers take none."],
  ])("promises that idle tickets free execution slots only while a limit is set: %i", async (idleReleaseMinutes, says) => {
    const user = userEvent.setup();
    const { emit } = renderStrip({ flow: flowView({ capacity: flowCapacity({ idleReleaseMinutes }) }) });
    await emit({ flow: true });
    await user.click(await screen.findByRole("button", { name: /^Capacity:/ }));
    const all = within(details() as HTMLElement).getByText("Every count, explained").closest("details")!;
    await waitFor(() => expect(all.querySelector(".why")).toHaveTextContent(says));
    expect(/idle/i.test(all.textContent!)).toBe(idleReleaseMinutes > 0);
  });

  it("names the idle limit without promising a release while the page has not read it", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit({ flow: false });
    await user.click(await screen.findByRole("button", { name: /^Capacity:/ }));
    const all = within(details() as HTMLElement).getByText("Every count, explained").closest("details")!;
    expect(all.querySelector(".why")).toHaveTextContent(/Paused tickets and epic watchers take none\. Tickets idle past flow\.idleReleaseMinutes take none either, unless that is 0\.$/);
  });

  it("marks the flow's slots as the last read when a later read fails", async () => {
    const user = userEvent.setup();
    const good = flowView({ launch: "ask", capacity: flowCapacity() });
    const flowApi = vi.fn().mockResolvedValueOnce(good).mockRejectedValue(new Error("502"));
    const { emit, store } = renderStrip({ api: { flow: flowApi } });
    await emit({ flow: true });
    await act(async () => store.refreshFlow({ force: true }));
    await act(async () => store.refreshFlow({ force: true }));
    expect(store.getState().flow.error).not.toBeNull();
    await user.click(await screen.findByRole("button", { name: /^Capacity:/ }));
    expect((details() as HTMLElement).querySelector('[data-part="flow-stale"]')).toBeInTheDocument();
  });

  it("marks the flow's slots as the last read when the refresh failed", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip({ flow: flowView({ launch: "ask", stale: true, capacity: flowCapacity() }) });
    await emit({ flow: true });
    await user.click(await screen.findByRole("button", { name: /^Capacity:/ }));
    expect((details() as HTMLElement).querySelector('[data-part="flow-stale"]')).toHaveTextContent("The last flow read, kept after a failed refresh.");
  });

  it("keeps focus on the button when the view switch refuses Queue", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip({}, vi.fn(), vi.fn(() => false));
    await emit();
    await user.click(slots());
    within(details() as HTMLElement).getByRole("link", { name: "Open Queue" }).focus();
    await user.keyboard("{Enter}");
    expect(details()).toBeNull();
    expect(slots()).toHaveFocus();
  });

  it("calls a full execution budget full without promising a held pick", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit({ capacity: { ...capacity, activeWorkUsed: 4, activeWorkFree: 0 } });
    await user.click(slots());
    expect(row("Execution slots")).toHaveTextContent(/^Execution slots4 of 4 used, 0 free\. Full$/);
    expect(row("Execution slots")).toHaveAttribute("data-full");
  });

  it("goes to Queue through the view switch on a plain activation of Open Queue", async () => {
    const user = userEvent.setup();
    const { emit, onQueue } = renderStrip();
    await emit();
    await user.click(slots());
    const link = within(details() as HTMLElement).getByRole("link", { name: "Open Queue" });
    const plain = new MouseEvent("click", { bubbles: true, cancelable: true, button: 0 });
    act(() => void link.dispatchEvent(plain));
    expect(plain.defaultPrevented).toBe(true);
    expect(onQueue).toHaveBeenCalledTimes(1);
    expect(details()).toBeNull();
    await user.click(slots());
    const modified = new MouseEvent("click", { bubbles: true, cancelable: true, button: 0, ctrlKey: true });
    act(() => void within(details() as HTMLElement).getByRole("link", { name: "Open Queue" }).dispatchEvent(modified));
    expect(modified.defaultPrevented).toBe(false);
    expect(onQueue).toHaveBeenCalledTimes(1);
  });

  it("returns focus to the button on Escape after a click inside the details", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit();
    await user.click(slots());
    await user.click(within(details() as HTMLElement).getByText("Execution slots"));
    (document.activeElement as HTMLElement | null)?.blur();
    await user.keyboard("{Escape}");
    expect(details()).toBeNull();
    expect(slots()).toHaveFocus();
  });

  it("hands focus back to the button when Launch routing takes the strip", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit({ routing: routing() });
    await user.click(slots());
    within(details() as HTMLElement).getByRole("link", { name: "Open Queue" }).focus();
    await user.pointer({ target: screen.getByRole("button", { name: /^Launch routing/ }), coords: { clientX: 310, clientY: 20 } });
    expect(details()).toBeNull();
    expect(slots()).toHaveFocus();
  });

  it("lets only one strip popover open at a time", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit({ routing: routing() });
    await user.click(slots());
    await user.pointer({ target: screen.getByRole("button", { name: /^Launch routing/ }), coords: { clientX: 310, clientY: 20 } });
    expect(screen.getByRole("group", { name: "Launch routing" })).toBeInTheDocument();
    expect(details()).toBeNull();
    expect(slots()).toHaveAttribute("aria-expanded", "false");
    await user.click(slots());
    expect(details()).not.toBeNull();
    expect(screen.queryByRole("group", { name: "Launch routing" })).toBeNull();
  });

  it("keeps the slots panel when the strip slides Launch routing under a resting mouse", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit({ routing: routing() });
    await user.click(slots());
    const route = screen.getByRole("button", { name: /^Launch routing/ });
    fireEvent.mouseMove(slots(), { clientX: 300, clientY: 20 });
    fireEvent.mouseOver(route, { clientX: 300, clientY: 20 });
    expect(details()).not.toBeNull();
    expect(screen.queryByRole("group", { name: "Launch routing" })).toBeNull();
    fireEvent.mouseMove(route, { clientX: 304, clientY: 20 });
    expect(screen.getByRole("group", { name: "Launch routing" })).toBeInTheDocument();
    expect(details()).toBeNull();
    fireEvent.keyDown(document.body, { key: "Escape" });
    fireEvent.mouseMove(route, { clientX: 308, clientY: 20 });
    expect(screen.queryByRole("group", { name: "Launch routing" })).toBeNull();
    fireEvent.mouseOut(route);
    fireEvent.mouseOver(route, { clientX: 310, clientY: 20 });
    expect(screen.getByRole("group", { name: "Launch routing" })).toBeInTheDocument();
  });

  it("leaves out the flow rows and the pool when the flow and routing are off", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit({ routing: null });
    await user.click(slots());
    expect(within(details() as HTMLElement).queryByText("Flow limit")).toBeNull();
    expect(within(details() as HTMLElement).queryByText("Epic watchers")).toBeNull();
    expect(within(details() as HTMLElement).queryByText("Launch pool")).toBeNull();
    expect(row("Waiting").querySelector("dd")).toHaveTextContent(/^0 on a person$/);
    expect(row("Merged")).toHaveTextContent("0 pull requests on open tickets");
  });

  it("opens and closes the details from the keyboard", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit();
    while (document.activeElement !== slots()) await user.tab();
    expect(details()).toBeNull();
    await user.keyboard("{Enter}");
    expect(details()).not.toBeNull();
    const escapes = vi.fn();
    window.addEventListener("keydown", escapes);
    await user.keyboard("{Escape}");
    window.removeEventListener("keydown", escapes);
    expect(details()).toBeNull();
    expect(slots()).toHaveFocus();
    expect(escapes).not.toHaveBeenCalled();
    await user.keyboard(" ");
    expect(details()).not.toBeNull();
    await user.tab();
    expect(within(details() as HTMLElement).getByText("Every count, explained")).toHaveFocus();
    await user.tab();
    expect(within(details() as HTMLElement).getByRole("link", { name: "Open Queue" })).toHaveFocus();
    await user.tab();
    expect(details()).toBeNull();
  });

  it("closes the details on a global Escape and marks the key handled", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit();
    await user.click(slots());
    (document.activeElement as HTMLElement).blur();
    let prevented = false;
    const seen = (e: KeyboardEvent) => {
      prevented = e.defaultPrevented;
    };
    window.addEventListener("keydown", seen);
    await act(async () => {
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    });
    window.removeEventListener("keydown", seen);
    expect(details()).toBeNull();
    expect(prevented).toBe(true);
  });

  it("shows only the waits that hold something while collapsed", async () => {
    const flow = flowView({ waitingByCause: { personOpenTickets: 1, personLaunchOffers: 1, dependency: 0, slot: 3 } });
    const { emit } = renderStrip({ flow });
    await emit({ flow: true, capacity: { ...capacity, waitingPersonOpenTickets: 1, waitingPersonLaunchOffers: 1 } });
    const wait = await screen.findByRole("group", { name: "Waiting: 2 on a person, 3 on a flow launch" });
    expect(wait).toHaveTextContent("Waiting: 2 person · 3 slot");
    expect(wait.getAttribute("title")).toBe(
      "person: open board cards that wait on you, flow launch offers included\n" + "slot: ready flow queue issues minus the open flow launch offers, never below zero",
    );
  });

  it("explains every wait cause in its tooltip", async () => {
    const flow = flowView({ waitingByCause: { personOpenTickets: 1, personLaunchOffers: 1, dependency: 2, slot: 3 } });
    const { emit } = renderStrip({ flow });
    await emit({ flow: true, capacity: { ...capacity, waitingPersonOpenTickets: 1, waitingPersonLaunchOffers: 1 } });
    const wait = await screen.findByRole("group", { name: "Waiting: 2 on a person, 2 on a dependency in the flow queue, 3 on a flow launch" });
    expect(wait).toHaveTextContent("Waiting: 2 person · 2 dep · 3 slot");
    expect(wait.getAttribute("title")).toBe(
      "person: open board cards that wait on you, flow launch offers included\n" +
        "dep: flow queue issues held by other work (an open or unresolved blocker, a blocker list GitHub cut short, blocked: external, a stacked PR, an open PR or a file conflict), not every unstarted issue in the dependency graph\n" +
        "slot: ready flow queue issues minus the open flow launch offers, never below zero",
    );
  });

  it("counts only the person waits with the flow off", async () => {
    const flow = flowView({ waitingByCause: { personOpenTickets: 0, personLaunchOffers: 0, dependency: 4, slot: 2 } });
    const { emit } = renderStrip({ flow });
    await emit({ flow: false, capacity: { ...capacity, waitingPersonOpenTickets: 2 } });
    expect(screen.getByRole("group", { name: "Waiting: 2 on a person" })).toHaveTextContent("Waiting: 2 person");
  });

  it("falls back to the flow queue and blocked list without waitingByCause", async () => {
    const blocked = { blockers: [], moreBlockers: false, external: true, repo: "acme/widgets", number: 4, label: "widgets#4", url: "", title: "", priority: null, milestone: null, createdAt: "", parent: null, unblockedBy: [] };
    const queued = { repo: "acme/widgets", number: 5, label: "widgets#5", url: "", title: "", priority: null, milestone: null, createdAt: "", parent: null };
    const flow = flowView({ blocked: [blocked], queue: [queued, { ...queued, number: 6 }] } as never);
    const { emit } = renderStrip({ flow });
    await emit({ flow: true });
    expect(await screen.findByRole("group", { name: "Waiting: 1 on a dependency in the flow queue, 2 on a flow launch" })).toBeInTheDocument();
  });

  it("hides the waiting line when nothing waits", async () => {
    const { emit } = renderStrip();
    await emit();
    expect(screen.queryByRole("group", { name: /^Waiting/ })).toBeNull();
  });

  it("keeps merges out of the collapsed line", async () => {
    const { emit } = renderStrip();
    await emit({
      tree: [
        ticket(1, { workers: [worker("w1", { pr: pr(81, { state: "merged", verdict: "merged" }) }), worker("w2", { pr: pr(82) })] }),
        ticket(2, { workers: [worker("w3", { pr: pr(83, { state: "merged", verdict: "merged" }) })] }),
      ],
    });
    expect(screen.getByRole("region", { name: "Live status and filters" })).not.toHaveTextContent("merged");
  });

  it("keeps the connection and capacity in view while offline", async () => {
    const { emit, sources } = renderStrip();
    await emit({ capacity: { ...capacity, activeWorkUsed: 4, activeWorkFree: 0 } });
    await act(async () => sources.last().fail());
    expect(screen.getByRole("status")).toHaveTextContent("Offline, reconnecting");
    expect(screen.getByText("Stale")).toBeInTheDocument();
    expect(slots()).toHaveTextContent("slots full");
  });

  it("shows the watcher detail with the connection", async () => {
    const { emit } = renderStrip();
    await emit({
      service: { ...boardState().service, watcher: { alive: false, lastPass: "03:00", lastPassAt: null } },
    });
    expect(screen.getByRole("status")).toHaveTextContent("Checks stopped");
    expect(screen.getByText("T3 connected · checks stopped 03:00")).toBeInTheDocument();
    expect(slots()).toBeVisible();
  });

  it("shows the Needs you jump only while the inspector is open", async () => {
    const user = userEvent.setup();
    const { emit, onNeedsJump } = renderStrip();
    await emit({ cards: [card(), card({ id: "c2" })] });
    expect(screen.queryByRole("button", { name: /Go to Needs you/ })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Inspect" }));
    const jump = screen.getByRole("button", { name: "Go to Needs you, 2 cards" });
    expect(jump).toHaveTextContent("Needs you 2");
    await user.click(jump);
    expect(onNeedsJump).toHaveBeenCalledTimes(1);
  });

  it("renders the filter slot at the end of the line", async () => {
    const { emit } = renderStrip();
    await emit();
    const strip = screen.getByRole("region", { name: "Live status and filters" });
    expect(within(strip).getByRole("textbox", { name: "Search the board" }).closest(".t-end")).not.toBeNull();
  });
});

describe("Launch routing indicator", () => {
  const button = () => screen.getByRole("button", { name: /^Launch routing/ });
  const popover = () => screen.queryByRole("group", { name: "Launch routing" });

  it("names the member with the largest share, its state dot and the summary", async () => {
    const { emit } = renderStrip();
    await emit({ routing: routing() });
    expect(button()).toHaveTextContent("claude-b 75%");
    expect(button().querySelector(".rdot")).toHaveAttribute("data-status", "ready");
    expect(button()).toHaveAccessibleName("Launch routing: claude-b 75%, ready; claude-a 25% until 21:00, limited");
  });

  it("shows the reset time of a limited leader", async () => {
    const { emit } = renderStrip();
    await emit({ routing: routing({ members: [{ instanceId: "claude-a", status: "limited", share: 1, limitedUntilLocal: "21:00 UTC" }] }) });
    expect(button()).toHaveTextContent("claude-a 100% until 21:00");
  });

  it("names the one instance without a pool", async () => {
    const { emit } = renderStrip();
    await emit({ routing: routing({ mode: "single", pool: null, members: [{ instanceId: "claudeAgent", status: "ready", share: 1, model: "opus", effort: "high" }] }) });
    expect(button()).toHaveTextContent("claudeAgent (no pool)");
    fireEvent.focus(button());
    expect(popover()).toHaveTextContent("No pool: launches run on claudeAgent, opus, effort high.");
  });

  const single = (member: Record<string, JsonValue>) =>
    routing({ mode: "single", pool: null, members: [{ instanceId: "claudeAgent", share: 1, model: "opus", effort: "high", running: 0, ...member }] });

  it("warns when the one instance without a pool is inside its reserve", async () => {
    const { emit } = renderStrip();
    await emit({ routing: single({ status: "reserve", reason: "inside its 10% reserve with 6% left", reserve: 10, usageLeft: 6 }) });
    expect(button()).toHaveTextContent("claudeAgent (no pool) · 6% left, 10% reserve");
    expect(button().querySelector(".route-label")).toHaveTextContent(/^claudeAgent \(no pool\)$/);
    expect(button().querySelector(".route-note")).toHaveTextContent("· 6% left, 10% reserve");
    expect(button().querySelector(".rdot")).toHaveAttribute("data-status", "reserve");
    expect(button()).toHaveAccessibleName("Launch routing: claudeAgent · opus · high (no pool) · 6% left, 10% reserve, at reserve");
    fireEvent.focus(button());
    const pop = popover() as HTMLElement;
    expect(pop.querySelector(".rdot")).toHaveAttribute("data-status", "reserve");
    expect(pop).toHaveTextContent("claudeAgent · at reserve · 0 running");
    expect(pop).toHaveTextContent("inside its 10% reserve with 6% left");
  });

  it("keeps a small reserve distinct from zero", async () => {
    const { emit } = renderStrip();
    await emit({ routing: single({ status: "reserve", reason: "", reserve: 0.04, usageLeft: 0.03 }) });
    expect(button()).toHaveTextContent("claudeAgent (no pool) · 0.03% left, 0.04% reserve");
    await emit({ routing: single({ status: "reserve", reason: "", reserve: 0.004, usageLeft: 0.003 }) });
    expect(button()).toHaveTextContent("claudeAgent (no pool) · <0.01% left, <0.01% reserve");
  });

  const held = "no usage reading, so its 20% reserve keeps it for last-resort picks";

  it("shows a pool member with no usage reading as unknown and held, not at reserve", async () => {
    const { emit } = renderStrip();
    await emit({
      routing: routing({
        members: [
          { instanceId: "claude-a", status: "unread", share: 0.6, reason: held, running: 0, reserve: 20, usageLeft: null },
          { instanceId: "claude-b", status: "ready", share: 0.4, reason: "", running: 1 },
        ],
      }),
    });
    const dot = button().querySelector(".rdot");
    expect(dot).toHaveAttribute("data-status", "unread");
    expect(dot).toHaveAttribute("title", "Usage unknown: no usage reading for this member, so its 20% reserve keeps it for last-resort picks");
    expect(button().querySelector(".route-note")).toBeNull();
    expect(button()).toHaveAccessibleName(/claude-a 60%, usage unknown, held;/);
    fireEvent.focus(button());
    const pop = popover() as HTMLElement;
    expect(pop.querySelector(".rdot")).toHaveAttribute("data-status", "unread");
    expect(pop).toHaveTextContent("claude-a · usage unknown, held · 60% · 0 running");
    expect(pop).toHaveTextContent(held);
    expect(pop).not.toHaveTextContent("at reserve");
  });

  it("shows the left and reserve figures for a pool member at its reserve", async () => {
    const { emit } = renderStrip();
    const reason = "held at its 20% reserve with 12% left";
    await emit({ routing: routing({ members: [{ instanceId: "claude-a", status: "reserve", share: 1, reason, running: 0, reserve: 20, usageLeft: 12 }] }) });
    expect(button().querySelector(".route-note")).toHaveTextContent("· 12% left, 20% reserve");
    expect(button().querySelector(".rdot")).toHaveAttribute("data-status", "reserve");
    expect(button().querySelector(".rdot")).not.toHaveAttribute("title");
    fireEvent.focus(button());
    expect(popover()).toHaveTextContent("claude-a · at reserve · 100% · 0 running");
    expect(popover()).toHaveTextContent(reason);
  });

  it.each([
    ["above its reserve", { status: "ready", reason: "", reserve: 10, usageLeft: 40 }],
    ["with reserve 0", { status: "ready", reason: "", reserve: 0, usageLeft: 3 }],
    ["with unknown usage", { status: "ready", reason: "", reserve: 10, usageLeft: null }],
  ])("shows no reserve warning %s", async (_, member) => {
    const { emit } = renderStrip();
    await emit({ routing: single(member) });
    expect(button()).toHaveTextContent(/^claudeAgent \(no pool\)$/);
    expect(button().querySelector(".route-note")).toBeNull();
    expect(button().querySelector(".rdot")).toHaveAttribute("data-status", "ready");
    fireEvent.focus(button());
    expect(popover()).not.toHaveTextContent("reserve");
  });

  it("opens on hover and closes when the pointer leaves", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit({ routing: routing() });
    await user.hover(button());
    const pop = popover();
    expect(pop).toHaveTextContent("Pool claude, strategy weighted; share of the 12 picks in the last 24h.");
    expect(pop).toHaveTextContent("claude-b · ready · 75% · 2 running");
    expect(pop).toHaveTextContent("claude-a · limited · 25% · 0 running");
    expect(pop).toHaveTextContent("Limit resets 21:00 (5h window)");
    expect(within(pop as HTMLElement).getByRole("link")).toHaveAttribute("href", "#queue");
    expect(button()).toHaveAttribute("aria-expanded", "true");
    await user.unhover(button());
    expect(popover()).toBeNull();
  });

  it("names members by their T3 instance labels once models load", async () => {
    const user = userEvent.setup();
    const models = vi.fn(async () => ({ instanceLabels: { "claude-a": "Claude Max (work)", "claude-b": "Claude Pro" } }));
    const { emit } = renderStrip({ api: { models } });
    await emit({ routing: routing() });
    expect(models).toHaveBeenCalled();
    expect(button()).toHaveTextContent("Claude Pro 75%");
    expect(button()).toHaveAccessibleName("Launch routing: Claude Pro 75%, ready; Claude Max (work) 25% until 21:00, limited");
    await user.hover(button());
    expect(popover()).toHaveTextContent("Claude Max (work) · limited · 25% · 0 running");
    expect(popover()).not.toHaveTextContent("claude-a");
  });

  it("reads the labels again when T3 reports a new models revision", async () => {
    const models = vi
      .fn()
      .mockResolvedValueOnce({ instanceLabels: { "claude-b": "Old name" } })
      .mockResolvedValueOnce({ instanceLabels: { "claude-b": "New name" } });
    const { emit } = renderStrip({ api: { models } });
    await emit({ routing: routing() });
    expect(button()).toHaveTextContent("Old name 75%");
    await emit({ routing: routing() });
    expect(models).toHaveBeenCalledTimes(1);
    await emit({ routing: routing(), service: { ...boardState().service, modelsRev: 2 } });
    expect(models).toHaveBeenCalledTimes(2);
    expect(button()).toHaveTextContent("New name 75%");
  });

  it("opens on focus, and Escape closes it without leaving the button", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit({ routing: routing() });
    while (document.activeElement !== button()) await user.tab();
    expect(popover()).not.toBeNull();
    const escapes = vi.fn();
    window.addEventListener("keydown", escapes);
    await user.keyboard("{Escape}");
    expect(popover()).toBeNull();
    expect(button()).toHaveFocus();
    expect(escapes).not.toHaveBeenCalled();
    window.removeEventListener("keydown", escapes);
    await user.tab();
    expect(popover()).toBeNull();
  });

  it("closes a hover-opened popover on Escape and marks the key handled", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit({ routing: routing() });
    await user.hover(button());
    let prevented = false;
    const seen = (e: KeyboardEvent) => {
      prevented = e.defaultPrevented;
    };
    window.addEventListener("keydown", seen);
    await act(async () => {
      document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    });
    window.removeEventListener("keydown", seen);
    expect(popover()).toBeNull();
    expect(prevented).toBe(true);
  });

  it("pins on click, stays open when the pointer leaves, and a click elsewhere closes it", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit({ routing: routing() });
    await user.click(button());
    expect(popover()).not.toBeNull();
    await user.unhover(button());
    expect(popover()).not.toBeNull();
    await user.click(screen.getByText("Pane body"));
    expect(popover()).toBeNull();
  });

  it("unpins on a second click", async () => {
    const user = userEvent.setup();
    const { emit } = renderStrip();
    await emit({ routing: routing() });
    await user.click(button());
    await user.click(button());
    expect(popover()).toBeNull();
  });

  it("stays hidden until the watcher has a routing view", async () => {
    const { emit } = renderStrip();
    await emit({ routing: null });
    expect(screen.queryByRole("button", { name: /^Launch routing/ })).toBeNull();
  });

  it("counts issues held by an open PR as dependency waits when waitingByCause is omitted", async () => {
    const flow = flowView({
      waitingByCause: undefined,
      blocked: [
        {
          repo: "acme/widgets",
          number: 30,
          label: "widgets#30",
          url: "https://github.com/acme/widgets/issues/30",
          title: "Issue 30",
          blockers: [],
          moreBlockers: false,
          external: false,
          openPrs: [{ repo: "acme/widgets", number: 91, url: "https://github.com/acme/widgets/pull/91", draft: true, author: "alice" }],
          priority: null,
          milestone: null,
          createdAt: "2026-12-01T00:00:00Z",
          parent: null,
          unblockedBy: [],
        },
      ],
    });
    const { emit } = renderStrip({ flow });
    await emit({ flow: true });
    expect(screen.getByRole("group", { name: "Waiting: 1 on a dependency in the flow queue" })).toHaveTextContent("Waiting: 1 dep");
  });
});
