import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { GraphNode } from "../api/generated/GraphNode";
import { boardState, card, flowView } from "../test/fixtures";
import { mountPane, NOW, ticket } from "../test/tickets";
import { NeedsYou } from "./NeedsYou";
import { TicketGo } from "./RefChip";

const tile = (id: string) => screen.getAllByRole("article").find((a) => a.getAttribute("data-card") === id)!;
const names = () => within(screen.getByRole("menu")).getAllByRole("menuitem").map((m) => m.textContent);

describe("Needs you card menu", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const state = boardState({
    tree: [ticket(12)],
    cards: [card({ ticket: "th-12", link: "https://app.t3.codes/threads/p/th-12" })],
  });

  it("opens on right click with the answers, reply, dismiss, Inspect, Show in Tickets and links", async () => {
    const go = vi.fn();
    const { user, inspected } = await mountPane(
      <TicketGo.Provider value={go}>
        <NeedsYou />
      </TicketGo.Provider>,
      state,
    );
    fireEvent.contextMenu(tile("c1").querySelector(".nc-title")!, { clientX: 30, clientY: 40 });
    expect(screen.getByRole("menu", { name: "Actions for card c1 widgets#12" })).toBeInTheDocument();
    expect(names()).toEqual(["merge", "hold", "Reply…", "Discuss this card…", "Dismiss", "Inspect", "Show in Tickets", "Full message", "Open thread"]);
    expect(screen.getByRole("menuitem", { name: "Open thread widgets#12 for c1" })).toHaveAttribute("href", "https://app.t3.codes/threads/p/th-12");
    await user.click(screen.getByRole("menuitem", { name: "Show widgets#12 in Tickets, card c1" }));
    expect(go).toHaveBeenCalledWith("th-12", "widgets#12", "issues");
    fireEvent.contextMenu(tile("c1").querySelector(".nc-title")!);
    await user.click(screen.getByRole("menuitem", { name: "Inspect card c1 widgets#12" }));
    expect(inspected.at(-1)).toEqual({ kind: "card", key: "c1" });
    fireEvent.contextMenu(tile("c1").querySelector(".nc-title")!);
    await user.click(screen.getByRole("menuitem", { name: "Reply in your own words to c1 widgets#12" }));
    expect(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" })).toHaveFocus();
  });

  it("opens the question box from the row menu's Discuss item", async () => {
    const { user } = await mountPane(<NeedsYou />, state);
    fireEvent.contextMenu(tile("c1").querySelector(".nc-title")!);
    await user.click(screen.getByRole("menuitem", { name: "Discuss c1 widgets#12" }));
    expect(screen.getByRole("textbox", { name: "Ask about c1 widgets#12" })).toHaveFocus();
  });

  it("answers from the menu and offers Undo while the reply waits", async () => {
    const { user, api } = await mountPane(<NeedsYou />, state);
    const title = tile("c1").querySelector<HTMLElement>(".nc-title")!;
    act(() => tile("c1").focus());
    fireEvent.keyDown(tile("c1"), { key: "F10", shiftKey: true });
    expect(names()).not.toContain("Show in Tickets");
    await user.click(screen.getByRole("menuitem", { name: "merge, reply to c1 widgets#12" }));
    expect(screen.getByText("Sending “merge” to widgets#12")).toBeInTheDocument();
    fireEvent.contextMenu(title);
    expect(names()).toEqual(["Undo", "Inspect"]);
    await user.click(screen.getByRole("menuitem", { name: "Undo reply “merge” to c1" }));
    await act(() => vi.advanceTimersByTimeAsync(10000));
    expect(api.answerCard).not.toHaveBeenCalled();
    fireEvent.contextMenu(title);
    await user.click(screen.getByRole("menuitem", { name: "Dismiss c1 widgets#12" }));
    await act(() => vi.advanceTimersByTimeAsync(6000));
    expect(api.dismissCard).toHaveBeenCalledTimes(1);
  });

  it("opens the full message from the menu", async () => {
    const { user } = await mountPane(<NeedsYou />, state);
    fireEvent.contextMenu(tile("c1").querySelector(".nc-title")!);
    await user.click(screen.getByRole("menuitem", { name: "Full message for c1 widgets#12" }));
    expect(screen.getByRole("dialog")).toBeInTheDocument();
  });

  it("pins the chain from the top bottleneck badge and leaves inspecting the card to the tile", async () => {
    const node = (id: string, unlocks: string[], thread: string | null = null): GraphNode => ({
      id,
      repo: "acme/widgets",
      number: Number(id.split("#")[1]),
      label: id,
      url: `https://github.com/${id.replace("#", "/issues/")}`,
      title: null,
      state: "open",
      tracked: true,
      labels: [],
      priority: null,
      milestone: null,
      track: "main",
      trackBy: "default",
      parent: null,
      subIssues: [],
      moreSubIssues: false,
      blockedBy: [],
      moreBlockers: false,
      unlocks,
      flowList: null,
      ready: false,
      external: false,
      ticket: thread ? { thread, link: null, status: "running" } : null,
      warnings: [],
    });
    const flow = flowView({
      graph: { nodes: [node("acme/widgets#12", ["acme/widgets#13"], "th-12"), node("acme/widgets#13", [])], edges: [], warnings: [] },
      topBottleneck: {
        issueId: "acme/widgets#12",
        cardId: "c1",
        initiativeId: "i1",
        directCount: 1,
        directIssues: ["acme/widgets#13"],
        transitiveCount: 1,
        transitiveIssues: ["acme/widgets#13"],
        crossScopeIssues: [],
      },
    });
    const { user, inspected } = await mountPane(<NeedsYou />, boardState({ flow: true, tree: [ticket(12)], cards: [card({ ticket: "th-12", kind: "blocker" })] }), { flow });
    const badge = within(tile("c1")).getByRole("button", { name: "widgets#12 is the top bottleneck: widgets#12 holds 1 direct (widgets#13) · 1 total" });
    await user.click(badge);
    expect(inspected).toEqual([]);
    await user.unhover(badge);
    expect(screen.getByRole("tooltip", { hidden: true })).toHaveTextContent("widgets#12 holds 1 direct (widgets#13) · 1 total");
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("tooltip", { hidden: true })).toBeNull();
    await act(() => vi.advanceTimersByTimeAsync(200));
    badge.blur();
    expect(screen.queryByRole("tooltip", { hidden: true })).toBeNull();
    for (let i = 0; i < 20 && document.activeElement !== badge; i++) await user.tab();
    expect(badge).toHaveFocus();
    expect(screen.getByRole("tooltip", { hidden: true })).toHaveTextContent("widgets#12 holds 1 direct (widgets#13) · 1 total");
  });

  it("inspects the top bottleneck's issue when its card does not resolve to it", async () => {
    const flow = flowView({
      graph: { nodes: [], edges: [], warnings: [] },
      topBottleneck: {
        issueId: "acme/widgets#40",
        cardId: "c1",
        initiativeId: "i1",
        directCount: 1,
        directIssues: ["acme/widgets#41"],
        transitiveCount: 1,
        transitiveIssues: ["acme/widgets#41"],
        crossScopeIssues: [],
      },
    });
    const { user, inspected } = await mountPane(<NeedsYou />, boardState({ flow: true, tree: [], cards: [card({ kind: "blocker" })] }), { flow });
    const badge = within(tile("c1")).getByRole("button", { name: /^Inspect widgets#40\. widgets#12 is the top bottleneck: widgets#40 holds 1 direct/ });
    await user.hover(badge);
    expect(screen.getByRole("tooltip", { hidden: true })).toHaveTextContent("Opens widgets#40 in the inspector.");
    await user.click(badge);
    expect(inspected).toEqual([{ kind: "issue", key: "acme/widgets#40" }]);
  });

  it("shows the chain on the first tap of an issue-target badge and inspects on the second, and a cancelled touch leaves the keyboard path alone", async () => {
    const flow = flowView({
      graph: { nodes: [], edges: [], warnings: [] },
      topBottleneck: {
        issueId: "acme/widgets#40",
        cardId: "c1",
        initiativeId: "i1",
        directCount: 1,
        directIssues: ["acme/widgets#41"],
        transitiveCount: 1,
        transitiveIssues: ["acme/widgets#41"],
        crossScopeIssues: [],
      },
    });
    const { user, inspected } = await mountPane(<NeedsYou />, boardState({ flow: true, tree: [], cards: [card({ kind: "blocker" })] }), { flow });
    const badge = within(tile("c1")).getByRole("button", { name: /^Inspect widgets#40\./ });
    fireEvent.pointerDown(badge, { pointerType: "touch" });
    fireEvent.click(badge, { detail: 1 });
    expect(inspected).toEqual([]);
    expect(screen.getByRole("tooltip", { hidden: true })).toHaveTextContent("widgets#40 holds 1 direct");
    fireEvent.pointerDown(badge, { pointerType: "touch" });
    fireEvent.click(badge, { detail: 1 });
    expect(inspected).toEqual([{ kind: "issue", key: "acme/widgets#40" }]);
    fireEvent.pointerDown(badge, { pointerType: "touch" });
    fireEvent.pointerCancel(badge, { pointerType: "touch" });
    badge.focus();
    await user.keyboard("{Enter}");
    expect(inspected).toEqual([{ kind: "issue", key: "acme/widgets#40" }, { kind: "issue", key: "acme/widgets#40" }]);
  });
});
