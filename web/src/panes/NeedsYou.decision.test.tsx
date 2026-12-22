import { act, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { boardState, card } from "../test/fixtures";
import { mountPane, NOW, pr, ticket } from "../test/tickets";
import { NeedsYou } from "./NeedsYou";

const clean = { checks: "passing", mergeStateStatus: "CLEAN" };
const cards = [1, 2, 3, 4, 5, 6].map((n) =>
  card({ id: `c${n}`, token: `t${n}`, label: `widgets#${n}`, ticket: `th-${n}`, text: `Merge #${80 + n} at d4db97c?`, at: `2026-12-01T10:0${n}:00Z` }),
);
const tree = [
  ticket(1, { pr: pr(81, { verdict: "ready", readiness: clean }) }),
  ticket(2, { pr: pr(82, { verdict: "checksPending", readiness: { checks: "pending" } }) }),
  ...[3, 4, 5, 6].map((n) => ticket(n, { pr: pr(80 + n) })),
];
const tile = (id: string) => document.querySelector<HTMLElement>(`article[data-card="${id}"]`)!;
const slots = () => [...document.querySelectorAll<HTMLElement>(".nc-item")].map((el) => (el.dataset.gone === undefined ? el.dataset.key?.split("\u0000")[0] : `gone:${el.textContent}`));
const wait = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

describe("Needs you decisions", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("jest", { advanceTimersByTime: (ms: number) => vi.advanceTimersByTime(ms) });
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  const answerFirst = async () => {
    const pane = await mountPane(<NeedsYou />, boardState({ cards, tree }));
    const first = slots()[0]!;
    await pane.user.click(within(tile(first)).getByRole("button", { name: /^merge, reply/ }));
    await wait(5000);
    expect(pane.api.answerCard).toHaveBeenCalled();
    const next = slots();
    await pane.emit(boardState({ rev: 2, cards: cards.filter((c) => c.id !== first), tree }));
    return { ...pane, first, next };
  };

  it("fills Merge only on the card whose checks pass, and marks one longest wait", async () => {
    await mountPane(<NeedsYou />, boardState({ cards: cards.slice(0, 2), tree }));
    expect(within(tile("c1")).getByText("Ready to merge")).toBeInTheDocument();
    expect(within(tile("c1")).getByRole("button", { name: /^merge, reply/ })).toHaveAttribute("data-case", "ready");
    expect(within(tile("c2")).getByText("Checks still running")).toBeInTheDocument();
    expect(within(tile("c2")).getByRole("button", { name: /^merge, reply/ })).not.toHaveAttribute("data-case", "ready");
    expect(screen.getAllByText(/Longest wait/)).toHaveLength(1);
  });

  it("says where the answered work went and steps the next decision into its place", async () => {
    const { first, next } = await answerFirst();
    expect(slots()[0]).not.toBe(first);
    expect(slots()[0]).toBe(next[1]);
    expect(document.querySelector(".dc-trail")).toHaveTextContent(`Merge sent widgets#8${first.slice(1)}`);
  });

  it("waits for a resting pointer to move before the next decision steps in", async () => {
    const real = Element.prototype.matches;
    vi.spyOn(Element.prototype, "matches").mockImplementation(function (this: Element, sel: string) {
      return sel === ":hover" ? this.classList.contains("nc-item") : real.call(this, sel);
    });
    const { first, next } = await answerFirst();
    const list = screen.getByRole("list", { name: "Needs you" });
    expect(slots()[0]).toBe(`gone:Merge sent widgets#8${first.slice(1)}`);
    fireEvent.pointerMove(list, { clientX: 100, clientY: 100 });
    fireEvent.pointerMove(list, { clientX: 103, clientY: 100 });
    expect(slots()[0]).toMatch(/^gone:/);
    fireEvent.pointerMove(list, { clientX: 112, clientY: 100 });
    expect(slots()[0]).toBe(next[1]);
  });
});
