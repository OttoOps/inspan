import { act, cleanup, fireEvent, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cardKey } from "../api/board";
import { ApiError } from "../api/errors";
import type { FlowIssue } from "../api/generated/FlowIssue";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import { WorkbenchContext } from "../layout/context";
import { WorkbenchController } from "../layout/controller";
import { boardState, card, flowView } from "../test/fixtures";
import { mountPane, NOW } from "../test/tickets";
import { PRESS_MS } from "../shell/RowMenu";
import { GONE_MS, GUARD_MS, IDLE_MS, TOUCH_MS } from "./liveEdge";
import { NeedsYou, TILE_LIMIT, showAllFor } from "./NeedsYou";
import { forgetAskFolds } from "./askFold";

const c1 = card();
const c2 = card({ id: "c2", token: "t2", label: "widgets#13", ticket: "th-13", at: "2026-12-01T10:10:00Z" });
const c3 = card({ id: "c3", token: "t3", kind: "blocker", label: "widgets#14", ticket: "th-14", text: "CI is red", options: [], at: "2026-12-01T10:20:00Z" });

const list = () => screen.getByRole("list", { name: "Needs you" });
const keys = () => [...document.querySelectorAll<HTMLElement>(".nc-item")].map((el) => (el.dataset.gone === undefined ? el.dataset.key?.split("\u0000")[0] : `gone:${el.textContent}`));
const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
const item = (id: string) => [...document.querySelectorAll<HTMLElement>(".nc-item")].find((el) => el.querySelector(`[data-card="${id}"]`))!;

describe("Needs you live updates", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("flashes a card that arrives while the list is live", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1] }));
    expect(item("c1")).not.toHaveAttribute("data-arrive");
    await emit(boardState({ rev: 2, cards: [c1, c2] }));
    expect(item("c2")).toHaveAttribute("data-arrive");
    expect(item("c1")).not.toHaveAttribute("data-arrive");
    await act(() => vi.advanceTimersByTimeAsync(5000));
    expect(item("c2")).not.toHaveAttribute("data-arrive");
  });

  it("holds new cards while the pointer is over the list, then shows them from N new and focuses the first", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1] }));
    fireEvent.pointerEnter(list());
    await emit(boardState({ rev: 2, cards: [c1, c2, c3] }));
    expect(screen.getAllByRole("article").map((a) => a.dataset.card)).toEqual(["c1"]);
    const more = screen.getByRole("button", { name: "Show 2 new - 1 blocker in Needs you" });
    expect(more).toHaveTextContent("2 new - 1 blocker");
    fireEvent.click(more);
    expect(screen.getAllByRole("article").map((a) => a.dataset.card)).toEqual(["c3", "c1", "c2"]);
    expect(document.activeElement).toBe(screen.getAllByRole("article")[0]);
    expect(item("c3")).toHaveAttribute("data-arrive");
    expect(screen.queryByRole("button", { name: /new .*in Needs you/ })).toBeNull();
  });

  it("keeps the queued issue under the pointer when the queue changes, then shows the new order once the pointer leaves", async () => {
    const queued = (number: number): FlowIssue => ({ repo: "acme/widgets", number, label: `widgets#${number}`, url: `https://github.com/acme/widgets/issues/${number}`, title: `Issue ${number}`, priority: null, milestone: null, createdAt: `2026-12-01T09:0${number}:00Z`, parent: null, unblockedBy: [], wait: { kind: "starts", actor: "work", hold: "none", next: "a slot frees up", targets: [] } });
    let queue = [queued(1), queued(2)];
    const flow = vi.fn(async () => flowView({ launch: "auto", queue }));
    const { store } = await mountPane(<NeedsYou />, boardState({ flow: true, cards: [] }), { api: { flow } });
    await act(() => store.refreshFlow());
    const lead = () => screen.getAllByRole("button", { name: /^Inspect widgets#/ }).map((b) => b.getAttribute("aria-label"));
    const first = screen.getByRole("button", { name: "Inspect widgets#1: Issue 1, Starts next" });
    fireEvent.pointerEnter(document.querySelector(".nc-hold")!);
    act(() => first.focus());
    queue = [queued(3), queued(2)];
    await act(() => store.refreshFlow());
    expect(first).toBeInTheDocument();
    expect(first).toHaveFocus();
    expect(lead()[0]).toBe("Inspect widgets#1: Issue 1, Left the queue");
    act(() => first.blur());
    fireEvent.pointerLeave(document.querySelector(".nc-hold")!);
    await wait(0);
    await wait(IDLE_MS);
    expect(lead()[0]).toMatch(/^Inspect widgets#[23]: /);
    expect(screen.queryByText("Left the queue")).toBeNull();
  });

  it("keeps the focused issue when the board's only queued work goes or the queue cannot be read", async () => {
    const queued = { repo: "acme/widgets", number: 1, label: "widgets#1", url: "https://github.com/acme/widgets/issues/1", title: "Issue 1", priority: null, milestone: null, createdAt: "2026-12-01T09:01:00Z", parent: null, unblockedBy: [], wait: { kind: "starts", actor: "work", hold: "none", next: "a slot frees up", targets: [] } } satisfies FlowIssue;
    const flow = vi.fn(async () => flowView({ launch: "auto", active: 0, queue: [queued] }));
    const bare = boardState({ flow: true, cards: [], tree: [], feed: [], newIssues: [], openTickets: 0, counts: { cards: 0, tickets: 0, running: 0, settled: 0, newIssues: 0, closedAsks: 0 } });
    const { store } = await mountPane(<NeedsYou />, bare, { api: { flow } });
    await act(() => store.refreshFlow());
    const only = screen.getByRole("button", { name: "Inspect widgets#1: Issue 1, Starts next" });
    act(() => only.focus());
    flow.mockResolvedValueOnce(flowView({ launch: "auto", active: 0, queue: [] }));
    await act(() => store.refreshFlow());
    expect(only).toHaveFocus();
    expect(only).toHaveAccessibleName("Inspect widgets#1: Issue 1, Left the queue");
    flow.mockRejectedValueOnce(new ApiError("http", "flow is down", 502));
    await act(() => store.refreshFlow());
    expect(only).toHaveFocus();
    expect(only).toHaveAccessibleName("Inspect widgets#1: Issue 1, Not confirmed");
  });

  it("holds a thread's answer on a card until the pane is idle, so cards do not grow under the pointer", async () => {
    const ask = { id: "a1", text: "Why hold?", at: "2026-12-01T10:20:00Z", atLocal: "" };
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [card({ asked: [ask] }), c2] }));
    fireEvent.pointerEnter(list());
    await emit(boardState({ rev: 2, cards: [card({ asked: [{ ...ask, answer: { text: "The canary is still booting.", by: "widgets#12", at: "2026-12-01T10:25:00Z", atLocal: "" } }] }), c2] }));
    expect(screen.queryByText("The canary is still booting.")).toBeNull();
    expect(screen.getByRole("button", { name: "1 question asked · 10m" })).toHaveAttribute("aria-expanded", "false");
    fireEvent.pointerLeave(list());
    await wait(IDLE_MS);
    expect(screen.getByText("The canary is still booting.")).toBeInTheDocument();
  });

  it("offers the held answer from a button while focus keeps the pane held", async () => {
    const ask = { id: "a1", text: "Why hold?", at: "2026-12-01T10:20:00Z", atLocal: "" };
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [card({ asked: [ask] }), c2] }));
    act(() => screen.getAllByRole("article")[0]!.focus());
    await emit(boardState({ rev: 2, cards: [card({ asked: [{ ...ask, answer: { text: "The canary is still booting.", by: "widgets#12", at: "2026-12-01T10:25:00Z", atLocal: "" } }] }), c2] }));
    await wait(IDLE_MS * 3);
    expect(screen.queryByText("The canary is still booting.")).toBeNull();
    await emit(boardState({ rev: 3, cards: [card({ asked: [{ ...ask, answer: { text: "The canary is still booting.", by: "widgets#12", at: "2026-12-01T10:25:00Z", atLocal: "" } }] }), c2, c3] }));
    const show = screen.getByRole("button", { name: "Show 1 card update in Needs you" });
    expect(show).toHaveTextContent("1 update");
    act(() => show.focus());
    fireEvent.click(show);
    expect(screen.getByText("The canary is still booting.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /card update/ })).toBeNull();
    expect(screen.getAllByRole("article").map((a) => a.dataset.card)).toEqual(["c1", "c2"]);
    expect(screen.getByRole("button", { name: "Show 1 new - 1 blocker in Needs you" })).toBeInTheDocument();
    expect(document.activeElement).toBe(screen.getAllByRole("article")[0]);
  });

  it("shows a question sent from this pane while the pane is held, and holds the thread's answer and the same question from another tab", async () => {
    const { emit, user } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }), { api: { discussCard: vi.fn(async () => ({ ok: true, asked: true, ask: "a1" })) } });
    await user.click(screen.getByRole("button", { name: "Discuss c1 widgets#12" }));
    await user.type(screen.getByRole("textbox", { name: "Ask about c1 widgets#12" }), "Why hold?{Enter}");
    fireEvent.pointerEnter(list());
    await wait(6000);
    const ask = { id: "a1", text: "Why hold?", at: "2026-12-01T10:20:00Z", atLocal: "" };
    const other = { id: "a2", text: "Why hold?", at: "2026-12-01T10:21:00Z", atLocal: "" };
    await emit(boardState({ rev: 2, cards: [card({ asked: [ask] }), c2] }));
    expect(screen.getByText("Why hold?")).toBeInTheDocument();
    expect(screen.getByText("Asked")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /card update/ })).toBeNull();
    const answer = { text: "The canary is still booting.", by: "widgets#12", at: "2026-12-01T10:25:00Z", atLocal: "" };
    await emit(boardState({ rev: 3, cards: [card({ asked: [{ ...ask, answer }, other] }), c2] }));
    expect(screen.queryByText("The canary is still booting.")).toBeNull();
    expect(screen.getAllByText("Why hold?")).toHaveLength(1);
    expect(screen.getByRole("button", { name: "Show 1 card update in Needs you" })).toBeInTheDocument();
  });

  it("shows held cards one idle second after the pointer leaves", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1] }));
    fireEvent.pointerEnter(list());
    await emit(boardState({ rev: 2, cards: [c1, c2] }));
    expect(screen.getByRole("button", { name: "Show 1 new in Needs you" })).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("1 new card");
    fireEvent.pointerLeave(list());
    await wait(IDLE_MS - 1);
    expect(screen.getAllByRole("article").map((a) => a.dataset.card)).toEqual(["c1"]);
    await wait(1);
    expect(screen.getAllByRole("article").map((a) => a.dataset.card)).toEqual(["c1", "c2"]);
  });

  it("keeps a pointer that comes back inside the idle second on the layout it left", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    fireEvent.pointerEnter(list());
    await emit(boardState({ rev: 2, cards: [c2] }));
    fireEvent.pointerLeave(list());
    await wait(IDLE_MS / 2);
    fireEvent.pointerEnter(list());
    await wait(IDLE_MS * 5);
    expect(keys()).toEqual(["gone:c1 resolved", "c2"]);
  });

  it("keeps a stand-in where a card resolved until the pane is idle, however long that takes", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2, c3] }));
    fireEvent.pointerEnter(list());
    await emit(boardState({ rev: 2, cards: [c2, c3] }));
    await wait(GONE_MS * 3);
    await emit(boardState({ rev: 3, cards: [c3] }));
    expect(keys()).toEqual(["c3", "gone:c1 resolved", "gone:c2 resolved"]);
    await wait(GONE_MS * 3);
    expect(keys()).toEqual(["c3", "gone:c1 resolved", "gone:c2 resolved"]);
    fireEvent.pointerLeave(list());
    await wait(IDLE_MS);
    expect(keys()).toEqual(["c3"]);
  });

  it("says the order updates when only a rerank or a stand-in waits", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    expect(document.querySelector(".nc-strip")).toBeEmptyDOMElement();
    fireEvent.pointerEnter(list());
    await emit(boardState({ rev: 2, cards: [c2] }));
    expect(document.querySelector(".nc-strip")).toHaveTextContent("Order updates when you move away");
  });

  it("holds while the full message is open, though the pointer has left the pane", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    fireEvent.pointerEnter(list());
    act(() => item("c2").querySelector<HTMLElement>(".nc-full")!.focus());
    fireEvent.click(item("c2").querySelector<HTMLElement>(".nc-full")!);
    await wait(0);
    expect(document.activeElement?.closest("dialog")).not.toBeNull();
    fireEvent.pointerLeave(list());
    await emit(boardState({ rev: 2, cards: [c2] }));
    await wait(IDLE_MS * 3);
    expect(keys()).toEqual(["gone:c1 resolved", "c2"]);
  });

  it("holds for five seconds after a touch, then lets go after the idle second", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    fireEvent.pointerDown(item("c2"), { pointerType: "touch" });
    fireEvent.pointerLeave(list(), { pointerType: "touch" });
    await emit(boardState({ rev: 2, cards: [c2] }));
    await wait(TOUCH_MS + IDLE_MS - 1);
    expect(keys()).toEqual(["gone:c1 resolved", "c2"]);
    await wait(1);
    expect(keys()).toEqual(["c2"]);
  });

  it("ignores a click on a card that just arrived on release for 400 ms, but not a keyboard press", async () => {
    const { emit, api } = await mountPane(<NeedsYou />, boardState({ cards: [c1] }));
    fireEvent.pointerEnter(list());
    await emit(boardState({ rev: 2, cards: [c1, c2] }));
    fireEvent.pointerLeave(list());
    await wait(IDLE_MS);
    const merge = () => screen.getByRole("button", { name: "merge, reply to c2 widgets#13" });
    fireEvent.click(merge(), { detail: 1 });
    expect(screen.queryByRole("button", { name: /^Undo/ })).toBeNull();
    await wait(GUARD_MS);
    fireEvent.click(merge(), { detail: 1 });
    expect(screen.getByRole("button", { name: "Undo reply “merge” to c2" })).toBeInTheDocument();
    expect(api.answerCard).not.toHaveBeenCalled();
  });

  it("moves keyboard focus from a card that leaves to its stand-in, holds there, then moves it to the card in that slot on release", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    fireEvent.pointerEnter(list());
    fireEvent.keyDown(document.body, { key: "Tab" });
    act(() => item("c1").querySelector<HTMLElement>("article")!.focus());
    await emit(boardState({ rev: 2, cards: [c2, c3] }));
    expect(keys()).toEqual(["gone:c1 resolved", "c2"]);
    expect(document.activeElement).toBe(document.querySelector(".nc-gone"));
    fireEvent.pointerLeave(list());
    await wait(IDLE_MS * 3);
    expect(keys()).toEqual(["gone:c1 resolved", "c2"]);
    vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    act(() => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    expect(keys()).toEqual(["c3", "c2"]);
    expect(document.activeElement).toBe(item("c3").querySelector("article"));
  });

  it("lets go of the stand-in a mouse answer left one idle second after the pointer leaves, unless the pointer comes back", async () => {
    const { emit, api, user } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    const body = document.querySelector(".nc-hold")!;
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await wait(5000);
    expect(api.answerCard).toHaveBeenCalled();
    await emit(boardState({ rev: 2, cards: [c2, c3] }));
    expect(keys()).toEqual(["gone:Merge sent widgets#12", "c2"]);
    expect(document.activeElement).toBe(document.querySelector(".nc-gone"));
    await wait(IDLE_MS * 3);
    expect(keys()).toEqual(["gone:Merge sent widgets#12", "c2"]);
    fireEvent.pointerLeave(body);
    await wait(IDLE_MS / 2);
    fireEvent.pointerEnter(body);
    await wait(IDLE_MS * 3);
    expect(keys()).toEqual(["gone:Merge sent widgets#12", "c2"]);
    fireEvent.pointerLeave(body);
    await wait(IDLE_MS - 1);
    expect(keys()).toEqual(["gone:Merge sent widgets#12", "c2"]);
    await wait(1);
    expect(keys()).toEqual(["c3", "c2"]);
    expect(document.activeElement).toBe(item("c3").querySelector("article"));
    await emit(boardState({ rev: 3, cards: [c2] }));
    await wait(IDLE_MS);
    expect(keys()).toEqual(["c2"]);
  });

  it("lets go of the stand-in a mouse snooze left once the pointer leaves", async () => {
    const { emit, api, user } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    const body = document.querySelector(".nc-hold")!;
    await user.click(screen.getByRole("button", { name: "More for c1 widgets#12" }));
    await user.click(screen.getByRole("menuitem", { name: "Snooze 1 hour, c1 widgets#12" }));
    await wait(0);
    expect(api.snoozeCard).toHaveBeenCalled();
    await emit(boardState({ rev: 2, cards: [card({ snoozedUntil: new Date(NOW + 3600_000).toISOString() }), c2, c3] }));
    expect(keys()).toEqual(["gone:c1 snoozed", "c2"]);
    expect(document.activeElement).toBe(document.querySelector(".nc-gone"));
    await wait(IDLE_MS * 3);
    expect(keys()).toEqual(["gone:c1 snoozed", "c2"]);
    fireEvent.pointerLeave(body);
    await wait(IDLE_MS);
    expect(keys()).toEqual(["c3", "c2"]);
  });

  it("keeps the stand-in a mouse answer left while the pointer moves to the pane's title bar, and lets go once it leaves the pane", async () => {
    const { emit, user } = await mountPane(
      <section className="pane">
        <h2 className="pane-title">Needs you</h2>
        <NeedsYou />
      </section>,
      boardState({ cards: [c1, c2] }),
    );
    const body = document.querySelector(".nc-hold")!;
    const frame = document.querySelector<HTMLElement>("section.pane")!;
    const title = document.querySelector(".pane-title")!;
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await wait(5000);
    await emit(boardState({ rev: 2, cards: [c2, c3] }));
    expect(document.activeElement).toBe(document.querySelector(".nc-gone"));
    fireEvent.pointerLeave(body, { relatedTarget: title });
    await wait(IDLE_MS * 3);
    expect(keys()).toEqual(["gone:Merge sent widgets#12", "c2"]);
    act(() => {
      frame.dispatchEvent(new MouseEvent("pointerleave"));
    });
    await wait(IDLE_MS);
    expect(keys()).toEqual(["c3", "c2"]);
  });

  it("keeps holding on the stand-in a keyboard answer left though a press on a tooltip took no focus", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    const body = document.querySelector(".nc-hold")!;
    fireEvent.pointerEnter(body);
    const merge = screen.getByRole("button", { name: "merge, reply to c1 widgets#12" });
    act(() => merge.focus());
    fireEvent.keyDown(merge, { key: "Enter" });
    fireEvent.click(merge, { detail: 0 });
    const undo = screen.getByRole("button", { name: "Undo reply “merge” to c1" });
    expect(document.activeElement).toBe(undo);
    fireEvent.pointerDown(item("c2").querySelector(".icon-btn-tip")!, { pointerType: "mouse" });
    expect(document.activeElement).toBe(undo);
    await wait(5000);
    await emit(boardState({ rev: 2, cards: [c2, c3] }));
    expect(document.activeElement).toBe(document.querySelector(".nc-gone"));
    fireEvent.pointerLeave(body);
    await wait(IDLE_MS * 3);
    expect(keys()).toEqual(["gone:Merge sent widgets#12", "c2"]);
  });

  it("keeps holding on the stand-in a keyboard answer left though a pointer press came just before the key", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    const body = document.querySelector(".nc-hold")!;
    fireEvent.pointerEnter(body);
    const merge = screen.getByRole("button", { name: "merge, reply to c1 widgets#12" });
    fireEvent.pointerDown(item("c1").querySelector("article")!, { pointerType: "mouse" });
    act(() => merge.focus());
    fireEvent.keyDown(merge, { key: "Enter" });
    fireEvent.click(merge, { detail: 0 });
    await wait(5000);
    await emit(boardState({ rev: 2, cards: [c2, c3] }));
    expect(document.activeElement).toBe(document.querySelector(".nc-gone"));
    fireEvent.pointerLeave(body);
    await wait(IDLE_MS * 3);
    expect(keys()).toEqual(["gone:Merge sent widgets#12", "c2"]);
  });

  it("holds again on a stand-in a mouse answer left once a key is pressed there", async () => {
    const { emit, user } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    const body = document.querySelector(".nc-hold")!;
    await user.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }));
    await wait(5000);
    await emit(boardState({ rev: 2, cards: [c2, c3] }));
    const gone = document.querySelector<HTMLElement>(".nc-gone")!;
    expect(document.activeElement).toBe(gone);
    fireEvent.keyDown(gone, { key: "Shift" });
    fireEvent.pointerLeave(body);
    await wait(IDLE_MS * 3);
    expect(keys()).toEqual(["gone:Merge sent widgets#12", "c2"]);
    expect(document.activeElement).toBe(gone);
  });

  it("leaves focus alone once the owner moves it off a stand-in", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    fireEvent.pointerEnter(list());
    act(() => item("c1").querySelector<HTMLElement>("article")!.focus());
    await emit(boardState({ rev: 2, cards: [c2] }));
    expect(document.activeElement).toBe(document.querySelector(".nc-gone"));
    act(() => (document.activeElement as HTMLElement).blur());
    await emit(boardState({ rev: 3, cards: [c2, c3] }));
    expect(keys()).toEqual(["gone:c1 resolved", "c2"]);
    expect(document.activeElement).toBe(document.body);
  });

  it("releases nothing when a card that had focus earlier resolves while the pointer holds the list", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    act(() => item("c1").querySelector<HTMLElement>("article")!.focus());
    const away = document.body.appendChild(document.createElement("button"));
    act(() => away.focus());
    fireEvent.pointerEnter(list());
    await emit(boardState({ rev: 2, cards: [c2] }));
    expect(keys()).toEqual(["gone:c1 resolved", "c2"]);
    expect(document.activeElement).toBe(away);
    away.remove();
  });

  it("puts a stand-in where a card changed and shows the new card in place on request, never with the old draft", async () => {
    const { emit, store } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    store.setDraft(cardKey(c1), "ship it Friday", "widgets#12, “Merge #81 at d4db97c?”");
    fireEvent.pointerEnter(list());
    const next = { ...c1, token: "tok-1b", at: "2026-12-01T10:25:00Z", text: "Merge #90 instead?" };
    await emit(boardState({ rev: 2, cards: [next, c2] }));
    expect(keys()).toEqual(["gone:c1 changedShow the new cardYour draft for widgets#12, “Merge #81 at d4db97c?”: “ship it Friday”CopyDiscard", "c2"]);
    expect(document.querySelector(".nc-strip")).toHaveTextContent("Order updates when you move away");
    fireEvent.click(screen.getByRole("button", { name: "Show the new card for c1" }));
    expect(keys()).toEqual(["c1", "c2"]);
    expect(store.draft(cardKey(next))).toBe("");
    expect(store.draft(cardKey(c1))).toBe("ship it Friday");
    fireEvent.click(screen.getByRole("button", { name: "Use your earlier draft for c1 widgets#12" }));
    expect(screen.getByRole("textbox", { name: "Reply to c1 widgets#12" })).toHaveValue("ship it Friday");
    expect(store.draft(cardKey(c1))).toBe("");
  });

  it("ignores a pointer click on a revealed new card for 400 ms", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    fireEvent.pointerEnter(list());
    const next = { ...c1, token: "tok-1b", at: "2026-12-01T10:25:00Z" };
    await emit(boardState({ rev: 2, cards: [next, c2] }));
    fireEvent.click(screen.getByRole("button", { name: "Show the new card for c1" }), { detail: 1 });
    fireEvent.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }), { detail: 2 });
    expect(screen.queryByRole("button", { name: /^Undo/ })).toBeNull();
  });

  it("holds a card that changes again after its new card was shown behind a fresh stand-in", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    fireEvent.pointerEnter(list());
    const next = { ...c1, token: "tok-1b", at: "2026-12-01T10:25:00Z" };
    await emit(boardState({ rev: 2, cards: [next, c2] }));
    fireEvent.click(screen.getByRole("button", { name: "Show the new card for c1" }));
    await emit(boardState({ rev: 3, cards: [{ ...c1, token: "tok-1c", at: "2026-12-01T10:30:00Z" }, c2] }));
    expect(keys()).toEqual(["gone:c1 changedShow the new card", "c2"]);
  });

  it("keeps a refusal shown while idle in place when the pane is held again", async () => {
    await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }), {
      api: { answerCard: vi.fn(async () => Promise.reject(new Error("the ticket is closed"))) },
    });
    fireEvent.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }), { detail: 1 });
    await wait(5000);
    const away = document.body.appendChild(document.createElement("button"));
    act(() => away.focus());
    await wait(IDLE_MS);
    expect(item("c1").querySelector(".nc-q .nc-err")).toBeNull();
    fireEvent.pointerEnter(list());
    expect(item("c1").querySelector(".nc-q .nc-err")).toBeNull();
    away.remove();
  });

  it("holds while focus is on a refused reply's notice", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }), {
      api: { answerCard: vi.fn(async () => Promise.reject(new Error("the ticket is closed"))) },
    });
    fireEvent.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }), { detail: 1 });
    fireEvent.pointerEnter(list());
    await wait(5000);
    fireEvent.click(screen.getByRole("button", { name: "Show 1 reply not sent" }));
    expect(document.activeElement).toBe(document.querySelector(".nc-alert.is-fail button"));
    fireEvent.pointerLeave(list());
    await wait(IDLE_MS * 2);
    await emit(boardState({ rev: 2, cards: [c3, c1, c2] }));
    expect(keys()).toEqual(["c1", "c2"]);
  });

  it("still offers an earlier draft to copy once the new card has its own", async () => {
    const { emit, store } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    store.setDraft(cardKey(c1), "ship it Friday");
    const next = { ...c1, token: "tok-1b", at: "2026-12-01T10:25:00Z" };
    store.setDraft(cardKey(next), "hold until Monday");
    await emit(boardState({ rev: 2, cards: [next, c2] }));
    expect(screen.getByRole("button", { name: "Copy your earlier draft for c1 widgets#12" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Use your earlier draft for c1 widgets#12" })).toBeNull();
  });

  it("shows a card that arrives over an empty pane at once, though focus and the pointer are on All clear", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [] }));
    act(() => document.querySelector<HTMLElement>(".all-clear")!.focus());
    fireEvent.pointerEnter(document.querySelector(".nc-hold")!);
    await emit(boardState({ rev: 2, cards: [c3] }));
    expect(keys()).toEqual(["c3"]);
    expect(screen.queryByRole("button", { name: /new .*in Needs you/ })).toBeNull();
    expect(screen.queryByText("No cards match the filter.")).toBeNull();
    expect(document.activeElement).toBe(item("c3").querySelector("article"));
  });

  it("holds a card that arrives while focus is on a kept draft's Copy and no card is listed", async () => {
    const { emit, store } = await mountPane(<NeedsYou />, boardState({ cards: [c1] }));
    store.setDraft(cardKey(c1), "ship it Friday", "widgets#12, “Merge #81 at d4db97c?”");
    await emit(boardState({ rev: 2, cards: [] }));
    act(() => screen.getByRole("button", { name: "Copy your draft for widgets#12, “Merge #81 at d4db97c?”" }).focus());
    await wait(IDLE_MS * 2);
    await emit(boardState({ rev: 3, cards: [c2] }));
    expect(keys()).toEqual([]);
    expect(screen.getByRole("button", { name: "Show 1 new in Needs you" })).toBeInTheDocument();
  });

  it("holds a new version of a kept draft's card while focus is on its Copy, and keeps Copy", async () => {
    const { emit, store } = await mountPane(<NeedsYou />, boardState({ cards: [c1] }));
    store.setDraft(cardKey(c1), "ship it Friday", "widgets#12, “Merge #81 at d4db97c?”");
    await emit(boardState({ rev: 2, cards: [] }));
    const copy = screen.getByRole("button", { name: "Copy your draft for widgets#12, “Merge #81 at d4db97c?”" });
    act(() => copy.focus());
    await wait(IDLE_MS * 2);
    await emit(boardState({ rev: 3, cards: [{ ...c1, token: "tok-1b", at: "2026-12-01T10:25:00Z" }] }));
    expect(keys()).toEqual([]);
    expect(copy).toHaveFocus();
    expect(screen.getByRole("button", { name: "Show 1 new in Needs you" })).toBeInTheDocument();
  });

  it("keeps a kept draft's focused Copy when a new version of its card arrives hidden by the filter", async () => {
    const { emit, store, user } = await mountPane(
      <FilterProvider storage={null}>
        <FilterBar />
        <NeedsYou />
      </FilterProvider>,
      boardState({ cards: [c1] }),
    );
    store.setDraft(cardKey(c1), "ship it Friday", "widgets#12, “Merge #81 at d4db97c?”");
    await emit(boardState({ rev: 2, cards: [] }));
    await user.type(screen.getByRole("searchbox", { name: "Search the board" }), "widgets#13");
    await wait(200);
    const copy = screen.getByRole("button", { name: "Copy your draft for widgets#12, “Merge #81 at d4db97c?”" });
    act(() => copy.focus());
    await wait(IDLE_MS * 2);
    await emit(boardState({ rev: 3, cards: [{ ...c1, token: "tok-1b", at: "2026-12-01T10:25:00Z" }, c2] }));
    await wait(IDLE_MS * 2);
    expect(copy).toHaveFocus();
    expect(keys()).toEqual([]);
    expect(screen.getByRole("button", { name: "Show 1 new in Needs you" })).toBeInTheDocument();
  });

  it("holds a card that arrives while focus is on a refused reply's notice and no card is listed", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1] }), {
      api: { answerCard: vi.fn(async () => Promise.reject(new Error("the ticket is closed"))) },
    });
    fireEvent.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }), { detail: 1 });
    await wait(5000);
    const away = document.body.appendChild(document.createElement("button"));
    act(() => away.focus());
    await wait(IDLE_MS);
    await emit(boardState({ rev: 2, cards: [] }));
    expect(keys()).toEqual([]);
    act(() => document.querySelector<HTMLElement>(".nc-alert.is-fail button")!.focus());
    await wait(IDLE_MS * 2);
    await emit(boardState({ rev: 3, cards: [c2] }));
    expect(keys()).toEqual([]);
    expect(screen.getByRole("button", { name: "Show 1 new in Needs you" })).toBeInTheDocument();
    away.remove();
  });

  it("shows an awake card at once when it arrives over All clear with a snoozed one", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [] }));
    act(() => document.querySelector<HTMLElement>(".all-clear")!.focus());
    fireEvent.pointerEnter(document.querySelector(".nc-hold")!);
    await emit(boardState({ rev: 2, cards: [card({ snoozedUntil: new Date(NOW + 3600_000).toISOString() }), c2] }));
    expect(keys()).toEqual(["c2"]);
    expect(document.activeElement).toBe(item("c2").querySelector("article"));
  });

  it("holds a card that arrives while focus is on Snoozed and no card is listed", async () => {
    const asleep = card({ snoozedUntil: new Date(NOW + 3600_000).toISOString() });
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [asleep] }));
    act(() => screen.getByRole("button", { name: "Snoozed (1)" }).focus());
    await wait(IDLE_MS * 2);
    await emit(boardState({ rev: 2, cards: [asleep, c2] }));
    expect(keys()).toEqual([]);
    expect(screen.getByRole("button", { name: "Show 1 new in Needs you" })).toBeInTheDocument();
  });

  it("lets go of the stand-in for the last card answered, then shows the next card at once", async () => {
    const { emit, api } = await mountPane(<NeedsYou />, boardState({ cards: [c1] }));
    const body = document.querySelector(".nc-hold")!;
    fireEvent.pointerEnter(body);
    fireEvent.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }), { detail: 1 });
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Undo reply “merge” to c1" }));
    await wait(5000);
    expect(api.answerCard).toHaveBeenCalled();
    await emit(boardState({ rev: 2, cards: [] }));
    expect(keys()).toEqual(["gone:Merge sent widgets#12"]);
    expect(document.activeElement).toBe(document.querySelector(".nc-gone"));
    fireEvent.pointerLeave(body);
    await wait(IDLE_MS);
    expect(document.querySelector(".all-clear")).toHaveFocus();
    await wait(IDLE_MS * 3);
    await emit(boardState({ rev: 3, cards: [c2] }));
    expect(keys()).toEqual(["c2"]);
    expect(document.activeElement).toBe(item("c2").querySelector("article"));
    act(() => (document.activeElement as HTMLElement).blur());
    fireEvent.pointerEnter(body);
    await emit(boardState({ rev: 4, cards: [c2, c3] }));
    expect(keys()).toEqual(["c2"]);
    expect(screen.getByRole("button", { name: "Show 1 new - 1 blocker in Needs you" })).toBeInTheDocument();
  });

  it("keeps holding while focus is on a lone stand-in that keeps a draft", async () => {
    const { emit, store } = await mountPane(<NeedsYou />, boardState({ cards: [c1] }));
    store.setDraft(cardKey(c1), "ship it Friday", "widgets#12, “Merge #81 at d4db97c?”");
    const body = document.querySelector(".nc-hold")!;
    fireEvent.pointerEnter(body);
    act(() => item("c1").querySelector<HTMLElement>("article")!.focus());
    await emit(boardState({ rev: 2, cards: [] }));
    expect(document.activeElement).toBe(document.querySelector(".nc-gone"));
    fireEvent.pointerLeave(body);
    await wait(IDLE_MS * 3);
    await emit(boardState({ rev: 3, cards: [c2] }));
    expect(keys()).toEqual(["gone:c1 resolvedYour draft for widgets#12, “Merge #81 at d4db97c?”: “ship it Friday”CopyDiscard"]);
    expect(screen.getByRole("button", { name: "Show 1 new in Needs you" })).toBeInTheDocument();
  });

  it("holds while a card's action menu is open", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    fireEvent.contextMenu(item("c2").querySelector("article")!);
    expect(screen.getByRole("menu")).toBeInTheDocument();
    await wait(TOUCH_MS + IDLE_MS);
    await emit(boardState({ rev: 2, cards: [c3, c1, c2] }));
    expect(keys()).toEqual(["c1", "c2"]);
  });

  it("swallows the click after a long press opens a card's menu, so the press answers nothing", async () => {
    await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    const merge = screen.getByRole("button", { name: "merge, reply to c1 widgets#12" });
    fireEvent.pointerDown(merge, { pointerType: "touch", clientX: 40, clientY: 50 });
    await wait(PRESS_MS + 50);
    expect(screen.getByRole("menu")).toBeInTheDocument();
    fireEvent.pointerUp(merge, { pointerType: "touch" });
    fireEvent.click(merge, { detail: 1 });
    expect(screen.queryByRole("button", { name: /^Undo/ })).toBeNull();
  });

  it("holds while focus is on a kept draft's controls", async () => {
    const { emit, store } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    store.setDraft(cardKey(c1), "ship it Friday", "widgets#12, “Merge #81 at d4db97c?”");
    await emit(boardState({ rev: 2, cards: [c2] }));
    act(() => screen.getByRole("button", { name: "Copy your draft for widgets#12, “Merge #81 at d4db97c?”" }).focus());
    await wait(IDLE_MS * 2);
    await emit(boardState({ rev: 3, cards: [c3, c2] }));
    expect(keys()).toEqual(["c2"]);
  });

  it("keeps a draft whose card resolved below the list until it is discarded", async () => {
    const { emit, store } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    store.setDraft(cardKey(c1), "ship it Friday", "widgets#12, “Merge #81 at d4db97c?”");
    await emit(boardState({ rev: 2, cards: [c2] }));
    const kept = screen.getByRole("list", { name: "Kept drafts" });
    expect(kept).toHaveTextContent("Your draft for widgets#12, “Merge #81 at d4db97c?”: “ship it Friday”");
    fireEvent.click(screen.getByRole("button", { name: "Discard your draft for widgets#12, “Merge #81 at d4db97c?”" }));
    expect(screen.queryByRole("list", { name: "Kept drafts" })).toBeNull();
    expect(store.draft(cardKey(c1))).toBe("");
  });

  it("counts a refused reply in the strip while held and shows it in full on request", async () => {
    const { emit, store } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }), {
      api: { answerCard: vi.fn(async () => Promise.reject(new Error("the ticket is closed"))) },
    });
    fireEvent.click(screen.getByRole("button", { name: "merge, reply to c1 widgets#12" }), { detail: 1 });
    fireEvent.pointerEnter(list());
    await wait(5000);
    expect(store.getState().notices.filter((n) => n.tone === "fail")).toHaveLength(1);
    expect(document.querySelector("[data-notice]")).toHaveClass("sr");
    expect(item("c1").querySelector(".nc-q .nc-err")).toHaveTextContent("the ticket is closed");
    await emit(boardState({ rev: 2, cards: [c1, c2] }));
    const count = screen.getByRole("button", { name: "Show 1 reply not sent" });
    fireEvent.click(count);
    expect(document.querySelector(".nc-alert.is-fail")).toHaveTextContent("the ticket is closed");
    expect(document.activeElement).toBe(document.querySelector(".nc-alert.is-fail button"));
  });

  describe("a busy queue", () => {
    const many = (n: number, from = 1) =>
      Array.from({ length: n }, (_, i) => {
        const k = from + i;
        return card({ id: `c${k}`, token: `t${k}`, label: `widgets#${20 + k}`, ticket: `th-${20 + k}`, at: `2026-12-01T10:${String(k).padStart(2, "0")}:00Z` });
      });
    const shownIds = () => screen.getAllByRole("article").map((a) => a.dataset.card);

    it.each([1, 2, TILE_LIMIT])("shows every tile and no show-all control at %i asks", async (n) => {
      await mountPane(<NeedsYou />, boardState({ cards: many(n) }));
      expect(screen.getAllByRole("article")).toHaveLength(n);
      expect(screen.queryByRole("button", { name: /^Show (all|fewer)/ })).toBeNull();
    });

    it("bounds six asks to the first tiles, shows all from the control and focuses the first tile it adds, and shows fewer again", async () => {
      const { user } = await mountPane(<NeedsYou />, boardState({ cards: many(6) }));
      expect(shownIds()).toEqual(["c1", "c2", "c3", "c4"]);
      const all = screen.getByRole("button", { name: "Show all 6" });
      expect(all).toHaveAttribute("aria-expanded", "false");
      expect(all).toHaveAttribute("aria-controls", list().id);
      await user.click(all);
      expect(shownIds()).toEqual(["c1", "c2", "c3", "c4", "c5", "c6"]);
      expect(all).toHaveTextContent("Show fewer");
      expect(all).toHaveAttribute("aria-expanded", "true");
      expect(document.activeElement).toBe(item("c5").querySelector("article"));
      await user.click(all);
      expect(shownIds()).toEqual(["c1", "c2", "c3", "c4"]);
      expect(document.activeElement).toBe(all);
    });

    it("keeps a draft on a tile past the bound when the list shows fewer", async () => {
      const cards = many(6);
      const { user, store } = await mountPane(<NeedsYou />, boardState({ cards }));
      await user.click(screen.getByRole("button", { name: "Show all 6" }));
      act(() => store.setDraft(cardKey(cards[5]!), "ship it after the canary", "c6", "reply"));
      await user.click(screen.getByRole("button", { name: "Show fewer" }));
      expect(shownIds()).toEqual(["c1", "c2", "c3", "c4", "c6"]);
      expect(screen.getByRole("button", { name: "Show all 6" })).toBeInTheDocument();
    });

    it("holds the bounded list and its control while the pointer is over it, then takes the new order", async () => {
      const cards = many(6);
      const { emit } = await mountPane(<NeedsYou />, boardState({ cards }));
      fireEvent.pointerEnter(list());
      const blocker = card({ id: "c9", token: "t9", kind: "blocker", label: "widgets#40", ticket: "th-40", text: "CI is red", options: [], at: "2026-12-01T10:40:00Z" });
      await emit(boardState({ rev: 2, cards: [...cards.slice(1), blocker] }));
      expect(keys()).toEqual(["gone:c1 resolved", "c2", "c3", "c4"]);
      expect(screen.getByRole("button", { name: "Show all 6" })).toBeInTheDocument();
      fireEvent.pointerLeave(list());
      await wait(IDLE_MS);
      expect(shownIds()).toEqual(["c9", "c2", "c3", "c4"]);
      expect(screen.getByRole("button", { name: "Show all 6" })).toBeInTheDocument();
    });

    it("keeps the focused Show all in place when a card past the bound resolves while the pane is held", async () => {
      const cards = many(5);
      const { emit } = await mountPane(<NeedsYou />, boardState({ cards }));
      const all = screen.getByRole("button", { name: "Show all 5" });
      act(() => all.focus());
      await emit(boardState({ rev: 2, cards: cards.slice(0, 4) }));
      expect(shownIds()).toEqual(["c1", "c2", "c3", "c4"]);
      expect(document.activeElement).toBe(all);
      expect(all).toHaveAccessibleName("Show all 5");
      expect(all).toHaveTextContent(/^Show all$/);
    });

    it("keeps a shown draft tile past the bound as a stand-in with its draft when it resolves under a focused Show all", async () => {
      const cards = many(6);
      const { emit, store } = await mountPane(<NeedsYou />, boardState({ cards }));
      act(() => store.setDraft(cardKey(cards[4]!), "ship it after the canary", "c5", "reply"));
      await emit(boardState({ rev: 2, cards }));
      expect(shownIds()).toEqual(["c1", "c2", "c3", "c4", "c5"]);
      const all = screen.getByRole("button", { name: "Show all 6" });
      act(() => all.focus());
      await emit(boardState({ rev: 3, cards: [...cards.slice(0, 4), cards[5]!] }));
      expect(keys()).toEqual(["c1", "c2", "c3", "c4", expect.stringMatching(/^gone:c5 resolved.*ship it after the canary/)]);
      expect(document.activeElement).toBe(all);
      expect(all).toHaveAccessibleName("Show all 6");
    });

    it("keeps a focused Show fewer in place while held when the last tile past the bound resolves", async () => {
      const cards = many(5);
      const { user, emit } = await mountPane(<NeedsYou />, boardState({ cards }));
      await user.click(screen.getByRole("button", { name: "Show all 5" }));
      const fewer = screen.getByRole("button", { name: "Show fewer" });
      act(() => fewer.focus());
      await emit(boardState({ rev: 2, cards: cards.slice(0, 4) }));
      expect(keys()).toEqual(["c1", "c2", "c3", "c4", "gone:c5 resolved"]);
      expect(document.activeElement).toBe(fewer);
      expect(fewer).toHaveAttribute("aria-disabled", "true");
      await user.click(fewer);
      expect(keys()).toEqual(["c1", "c2", "c3", "c4", "gone:c5 resolved"]);
      act(() => document.body.appendChild(document.createElement("button")).focus());
      fireEvent.pointerLeave(list());
      await wait(IDLE_MS * 3);
      expect(keys()).toEqual(["c1", "c2", "c3", "c4"]);
      expect(screen.queryByRole("button", { name: /^Show (all|fewer)/ })).toBeNull();
    });

    it("lists a held replacement for a hidden tile past the bound under Show all, then offers the new card", async () => {
      const cards = many(5);
      const { user, emit } = await mountPane(<NeedsYou />, boardState({ cards }));
      fireEvent.pointerEnter(list());
      const fresh = card({ id: "c5", token: "t55", label: "widgets#55", ticket: "th-55", at: "2026-12-01T10:30:00Z" });
      await emit(boardState({ rev: 2, cards: [...cards.slice(0, 4), fresh] }));
      const all = screen.getByRole("button", { name: "Show all 5" });
      expect(showAllFor(document, cardKey(fresh))).toBe(all);
      await user.click(all);
      expect(screen.getByRole("button", { name: "Show the new card for c5" })).toBeInTheDocument();
    });

    it("lists no stand-in under Show all, so nothing reaches for a tile that resolved past the bound", async () => {
      const cards = many(5);
      const { emit } = await mountPane(<NeedsYou />, boardState({ cards }));
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, cards: cards.slice(0, 4) }));
      expect(screen.getByRole("button", { name: "Show all 5" })).toHaveAttribute("data-hidden", "[]");
      expect(showAllFor(document, cardKey(cards[4]!))).toBeNull();
    });

    it("offers no Show fewer when every tile past the bound is pinned", async () => {
      const cards = many(5);
      const { user, store, emit } = await mountPane(<NeedsYou />, boardState({ cards }));
      await user.click(screen.getByRole("button", { name: "Show all 5" }));
      expect(screen.getByRole("button", { name: "Show fewer" })).toBeInTheDocument();
      act(() => store.setDraft(cardKey(cards[4]!), "ship it", "c5", "reply"));
      await emit(boardState({ rev: 2, cards }));
      expect(shownIds()).toEqual(["c1", "c2", "c3", "c4", "c5"]);
      expect(screen.getByRole("button", { name: "Show fewer" })).toHaveAttribute("aria-disabled", "true");
      act(() => document.body.appendChild(document.createElement("button")).focus());
      fireEvent.pointerLeave(list());
      await wait(IDLE_MS * 3);
      expect(shownIds()).toEqual(["c1", "c2", "c3", "c4", "c5"]);
      expect(screen.queryByRole("button", { name: /^Show (all|fewer)/ })).toBeNull();
    });

    it("shows a held new card that ranks past the bound when N new is pressed", async () => {
      const cards = many(4);
      const { emit } = await mountPane(<NeedsYou />, boardState({ cards }));
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, cards: [...cards, ...many(1, 7)] }));
      fireEvent.click(screen.getByRole("button", { name: "Show 1 new in Needs you" }));
      expect(shownIds()).toEqual(["c1", "c2", "c3", "c4", "c7"]);
      expect(screen.getByRole("button", { name: "Show fewer" })).toBeInTheDocument();
    });

    it("shows every held update when one of them is on a tile past the bound", async () => {
      const ask = { id: "a1", text: "Why hold?", at: "2026-12-01T10:20:00Z", atLocal: "" };
      const cards = many(6);
      const answered = (i: number, text?: string) => ({ ...cards[i]!, asked: [{ ...ask, ...(text ? { answer: { text, by: "widgets#2x", at: "2026-12-01T10:25:00Z", atLocal: "" } } : {}) }] });
      const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [answered(0), ...cards.slice(1, 5), answered(5)] }));
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, cards: [answered(0, "First answer."), ...cards.slice(1, 5), answered(5, "Sixth answer.")] }));
      fireEvent.click(screen.getByRole("button", { name: "Show 2 card updates in Needs you" }));
      expect(screen.getByText("First answer.")).toBeInTheDocument();
      expect(screen.getByText("Sixth answer.")).toBeInTheDocument();
      expect(document.activeElement).toBe(item("c1").querySelector("article"));
    });

    it("opens an answer that reached a tile past the bound while the page was closed", async () => {
      const ask = { id: "a1", text: "Why hold?", at: "2026-12-01T10:20:00Z", atLocal: "" };
      const cards = many(6);
      const withAsk = (answer?: { text: string; by: string; at: string; atLocal: string }) => ({ ...cards[5]!, asked: [{ ...ask, ...(answer ? { answer } : {}) }] });
      await mountPane(<NeedsYou />, boardState({ cards: [...cards.slice(0, 5), withAsk()] }));
      cleanup();
      forgetAskFolds();
      await mountPane(<NeedsYou />, boardState({ rev: 2, cards: [...cards.slice(0, 5), withAsk({ text: "The canary is still booting.", by: "widgets#26", at: "2026-12-01T10:25:00Z", atLocal: "" })] }));
      fireEvent.click(screen.getByRole("button", { name: /^Show all/ }));
      expect(screen.getByText("The canary is still booting.")).toBeInTheDocument();
    });

    it("shows and focuses a held card update on a tile past the bound", async () => {
      const ask = { id: "a1", text: "Why hold?", at: "2026-12-01T10:20:00Z", atLocal: "" };
      const cards = many(6);
      const withAsk = (answer?: { text: string; by: string; at: string; atLocal: string }) => ({ ...cards[5]!, asked: [{ ...ask, ...(answer ? { answer } : {}) }] });
      const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [...cards.slice(0, 5), withAsk()] }));
      fireEvent.pointerEnter(list());
      await emit(boardState({ rev: 2, cards: [...cards.slice(0, 5), withAsk({ text: "The canary is still booting.", by: "widgets#26", at: "2026-12-01T10:25:00Z", atLocal: "" })] }));
      fireEvent.click(screen.getByRole("button", { name: "Show 1 card update in Needs you" }));
      expect(screen.getByText("The canary is still booting.")).toBeInTheDocument();
      expect(document.activeElement).toBe(item("c6").querySelector("article"));
    });
  });

  describe("when the last card clears", () => {
    const mountFitted = async (fits: boolean) => {
      const controller = new WorkbenchController([]);
      controller.attachFitter({ fits: (id) => fits && id === "needs", request: () => {} });
      const pane = await mountPane(
        <WorkbenchContext.Provider value={controller}>
          <NeedsYou />
        </WorkbenchContext.Provider>,
        boardState({ cards: [c1] }),
      );
      fireEvent.pointerEnter(list());
      await pane.emit(boardState({ rev: 2, cards: [] }));
      fireEvent.pointerLeave(list());
      return { ...pane, controller };
    };

    it("keeps the dashed line until the pane can fit again, then drops it", async () => {
      const { controller } = await mountFitted(true);
      await wait(IDLE_MS * 5);
      expect(keys()).toEqual(["gone:c1 resolved"]);
      expect(document.querySelector(".all-clear")).toBeNull();
      act(() => controller.release());
      expect(keys()).toEqual([]);
      expect(document.querySelector(".all-clear")).toBeInTheDocument();
      expect(controller.awaitsFit()).toBe(false);
    });

    it("shows a card that arrives while the dashed line waits, with no N new button", async () => {
      const { emit, controller } = await mountFitted(true);
      await wait(IDLE_MS * 5);
      await emit(boardState({ rev: 3, cards: [c2] }));
      expect(keys()).toEqual(["c2"]);
      expect(screen.queryByRole("button", { name: /new .*in Needs you/ })).toBeNull();
      expect(controller.awaitsFit()).toBe(false);
    });

    it("holds the dashed line for the pointer again when it comes back before the pane fits", async () => {
      const { controller } = await mountFitted(true);
      await wait(IDLE_MS * 5);
      expect(controller.awaitsFit()).toBe(true);
      fireEvent.pointerEnter(list());
      expect(controller.awaitsFit()).toBe(false);
      expect(keys()).toEqual(["gone:c1 resolved"]);
      fireEvent.pointerLeave(list());
      await wait(IDLE_MS);
      expect(controller.awaitsFit()).toBe(true);
    });

    it("drops the dashed line after the idle second when nothing refits the pane", async () => {
      await mountFitted(false);
      await wait(IDLE_MS);
      expect(keys()).toEqual([]);
      expect(document.querySelector(".all-clear")).toBeInTheDocument();
    });
  });
});
