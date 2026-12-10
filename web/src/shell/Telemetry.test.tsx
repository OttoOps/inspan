import { act, fireEvent, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { InspectProvider, useInspector } from "../panes/inspect";
import { boardState, card, flowView } from "../test/fixtures";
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

function renderStrip(opts: Parameters<typeof renderWithStore>[1] = {}, onNeedsJump = vi.fn()) {
  const out = renderWithStore(
    <InspectProvider>
      <Inspect />
      <Telemetry onNeedsJump={onNeedsJump}>
        <input aria-label="Search the board" />
      </Telemetry>
      <p>Pane body</p>
    </InspectProvider>,
    opts,
  );
  return { ...out, onNeedsJump };
}

const slots = () => screen.getByRole("link", { name: /execution slots used/ });

describe("Telemetry strip", () => {
  it("reads both slot budgets and the running workers", async () => {
    const { emit } = renderStrip();
    await emit({ flowMaxTickets: 3 });
    expect(slots()).toHaveTextContent("1/4 active (3 free) · 1/2 open · 1 worker running");
    expect(slots()).toHaveAttribute("href", "#queue");
    expect(slots().getAttribute("aria-label")).toBe(
      "1 of 4 execution slots used, 3 free, 1 of 2 open ticket slots used, 1 free, 1 worker running, flow limit 3. Open Queue",
    );
    expect(slots().querySelector(".dot")).toHaveAttribute("data-tone", "info");
  });

  it("rings the slot dot and names the full caps", async () => {
    const { emit } = renderStrip();
    await emit({
      capacity: { ...capacity, slotsUsed: 2, slotsFree: 0, activeWorkUsed: 4, activeWorkFree: 0, activeRunningWorkers: 3 },
    });
    expect(slots()).toHaveTextContent("4/4 active (0 free) · 2/2 open · 3 workers running");
    expect(slots().getAttribute("aria-label")).toContain("at the execution and ticket caps");
    expect(slots().querySelector(".dot")).toHaveAttribute("data-tone", "warn");
    await emit({ capacity: { ...capacity, slotsUsed: 2, slotsFree: 0 } });
    expect(slots().getAttribute("aria-label")).toContain("at the ticket cap.");
  });

  it("counts what waits on a person, a dependency and a free slot", async () => {
    const flow = flowView({ waitingByCause: { personOpenTickets: 1, personLaunchOffers: 1, dependency: 2, slot: 3 } });
    const { emit } = renderStrip({ flow });
    await emit({ flow: true, capacity: { ...capacity, waitingPersonOpenTickets: 1, waitingPersonLaunchOffers: 1 } });
    const wait = await screen.findByRole("group", { name: "Waiting: 2 on a person, 2 on a dependency in the flow queue, 3 on a flow launch" });
    expect(wait).toHaveTextContent("Waiting: 2 person · 2 dep · 3 slot");
    expect(wait.getAttribute("title")).toBe(
      "person: open board cards that wait on you, flow launch offers included\n" +
        "dep: flow queue issues held by other work (an open or unresolved blocker, a blocker list GitHub cut short, blocked: external, a stacked PR or a file conflict), not every unstarted issue in the dependency graph\n" +
        "slot: ready flow queue issues minus the open flow launch offers, never below zero",
    );
  });

  it("falls back to the flow queue and blocked list without waitingByCause", async () => {
    const blocked = { blockers: [], moreBlockers: false, external: true, repo: "acme/widgets", number: 4, label: "widgets#4", url: "", title: "", priority: null, milestone: null, createdAt: "", parent: null, unblockedBy: [] };
    const queued = { repo: "acme/widgets", number: 5, label: "widgets#5", url: "", title: "", priority: null, milestone: null, createdAt: "", parent: null };
    const flow = flowView({ blocked: [blocked], queue: [queued, { ...queued, number: 6 }] } as never);
    const { emit } = renderStrip({ flow });
    await emit({ flow: true });
    expect(await screen.findByRole("group", { name: "Waiting: 0 on a person, 1 on a dependency in the flow queue, 2 on a flow launch" })).toBeInTheDocument();
  });

  it("hides the waiting line when nothing waits", async () => {
    const { emit } = renderStrip();
    await emit();
    expect(screen.queryByRole("group", { name: /^Waiting/ })).toBeNull();
  });

  it("counts merged pull requests on open tickets", async () => {
    const { emit } = renderStrip();
    await emit({
      tree: [
        ticket(1, { workers: [worker("w1", { pr: pr(81, { state: "merged", verdict: "merged" }) }), worker("w2", { pr: pr(82) })] }),
        ticket(2, { workers: [worker("w3", { pr: pr(83, { state: "merged", verdict: "merged" }) })] }),
      ],
    });
    expect(screen.getByText("merged").closest(".t-merged")).toHaveTextContent("2 merged");
  });

  it("shows the watcher detail with the connection", async () => {
    const { emit } = renderStrip();
    await emit({
      service: { ...boardState().service, watcher: { alive: false, lastPass: "03:00", lastPassAt: null } },
    });
    expect(screen.getByRole("status")).toHaveTextContent("Checks stopped");
    expect(screen.getByText("T3 connected · checks stopped 03:00")).toBeInTheDocument();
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
});
