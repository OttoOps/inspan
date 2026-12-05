import { act, fireEvent, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { boardState, card } from "../test/fixtures";
import { mountPane, NOW } from "../test/tickets";
import { NeedsYou } from "./NeedsYou";

const c1 = card();
const c2 = card({ id: "c2", token: "t2", label: "widgets#13", ticket: "th-13", at: "2026-12-01T10:10:00Z" });
const c3 = card({ id: "c3", token: "t3", kind: "blocker", label: "widgets#14", ticket: "th-14", text: "CI is red", options: [], at: "2026-12-01T10:20:00Z" });

const list = () => screen.getByRole("list", { name: "Needs you" });
const keys = () => [...document.querySelectorAll<HTMLElement>(".nc-item")].map((el) => (el.dataset.gone === undefined ? el.dataset.key?.split("\u0000")[0] : `gone:${el.textContent}`));
const item = (id: string) => [...document.querySelectorAll<HTMLElement>(".nc-item")].find((el) => el.querySelector(`[data-card="${id}"]`))!;

describe("Needs you live updates", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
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

  it("shows held cards once the pointer leaves", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1] }));
    fireEvent.pointerEnter(list());
    await emit(boardState({ rev: 2, cards: [c1, c2] }));
    expect(screen.getByRole("button", { name: "Show 1 new in Needs you" })).toBeInTheDocument();
    fireEvent.pointerLeave(list());
    expect(screen.getAllByRole("article").map((a) => a.dataset.card)).toEqual(["c1", "c2"]);
  });

  it("keeps a stand-in where a card resolved while the list was held", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    fireEvent.pointerEnter(list());
    await emit(boardState({ rev: 2, cards: [c2] }));
    expect(keys()).toEqual(["gone:c1 resolved", "c2"]);
    await act(() => vi.advanceTimersByTimeAsync(4000));
    expect(keys()).toEqual(["c2"]);
  });

  it("lets each stand-in go after its own four seconds", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2, c3] }));
    fireEvent.pointerEnter(list());
    await emit(boardState({ rev: 2, cards: [c2, c3] }));
    await act(() => vi.advanceTimersByTimeAsync(4000));
    expect(keys()).toEqual(["c3", "c2"]);
    await emit(boardState({ rev: 3, cards: [c3] }));
    expect(keys()).toEqual(["c3", "gone:c2 resolved"]);
    await act(() => vi.advanceTimersByTimeAsync(4000));
    expect(keys()).toEqual(["c3"]);
  });

  it("drops the stand-ins when the list goes live again", async () => {
    const { emit } = await mountPane(<NeedsYou />, boardState({ cards: [c1, c2] }));
    fireEvent.pointerEnter(list());
    await emit(boardState({ rev: 2, cards: [c2] }));
    fireEvent.pointerLeave(list());
    expect(keys()).toEqual(["c2"]);
  });
});
