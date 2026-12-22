import { act, fireEvent } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { boardState, card } from "../test/fixtures";
import { mountPane, NOW, pr, ticket, worker } from "../test/tickets";
import { IssuesInProgress } from "./IssuesInProgress";
import { NeedsYou } from "./NeedsYou";
import { PrsInProgress } from "./PrsInProgress";
import { WorkChange } from "./WorkChange";

const gate = card({ ticket: "th-1" });
const blocker = card({ kind: "blocker", id: "b", ticket: "th-2", label: "widgets#2" });
const tree = [ticket(1), ticket(2, { status: "running" })];
const quiet = boardState({ tree });
const busy = boardState({ rev: 2, tree, cards: [gate, blocker] });
const played = new Map<Element, number>();
const tick = () => act(() => vi.advanceTimersByTimeAsync(17));

function Board() {
  return (
    <div className="bench" data-preset="stacked-dispatch">
      <section className="pane" data-pane="needs"><NeedsYou /></section>
      <section className="pane" data-pane="issues"><IssuesInProgress /></section>
      <section className="pane" data-pane="prs"><PrsInProgress /></section>
      <WorkChange />
    </div>
  );
}

const row = (n: number) => document.querySelector<HTMLElement>(`.ix-row[data-thread="th-${n}"]`)!;

describe("live ticket changes", () => {
  beforeEach(() => {
    vi.useFakeTimers({ now: NOW });
    vi.stubGlobal("matchMedia", () => ({ matches: false }));
    vi.spyOn(document, "hasFocus").mockReturnValue(true);
    vi.spyOn(Element.prototype, "getClientRects").mockReturnValue([new DOMRect(20, 0, 300, 40)] as unknown as DOMRectList);
    Object.defineProperty(Element.prototype, "animate", {
      configurable: true,
      value(this: Element, frames: Keyframe[], opts: KeyframeAnimationOptions) {
        if (frames.some(frame => frame.backgroundColor) && opts.delay !== undefined) played.set(this, opts.delay);
        return { cancel: () => played.delete(this) };
      },
    });
  });

  afterEach(() => {
    played.clear();
    Reflect.deleteProperty(Element.prototype, "animate");
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("takes the blocker ahead of the gate, then follows it from the issue to the card just once", async () => {
    const { emit } = await mountPane(<Board />, quiet);
    expect(played.size).toBe(0);
    await emit(busy);
    await tick();
    expect(played.get(row(2))).toBe(0);
    expect(document.querySelector(".work-rail")).toHaveAttribute("data-toward", "up");
    expect(played.get(document.querySelector('.nc[data-card="b"]')!)).toBeGreaterThan(0);
    expect(played.has(row(1))).toBe(false);
    expect(played.has(document.querySelector('.nc[data-card="c1"]')!)).toBe(false);
    await emit({ ...busy, rev: 3 });
    await tick();
    expect(played.size).toBe(0);
  });

  it.each([true, false])("points only to an aligned crew and clears on interaction (aligned %s)", async aligned => {
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      if (this.matches(".pr-hd")) return new DOMRect(420, aligned ? 0 : 90, 400, 40);
      return new DOMRect(220, 8, 12, 12);
    });
    const { emit } = await mountPane(<Board />, busy);
    const workers = Array.from({ length: 9 }, (_, i) => worker(`w${i}`, { status: "running", humanTitle: "Build" }));
    await emit(boardState({ rev: 3, tree: [ticket(2, { workers })] }));
    await tick();
    expect(document.querySelector(".ix-hd-l[data-change]")?.getAttribute("data-change")).toMatch(/widgets#2 +Blocked → Running/);
    expect(played.has(document.querySelector('.pr-hd[data-crew-thread="th-2"]')!)).toBe(true);
    expect(!!document.querySelector('.work-rail[data-toward="across"]')).toBe(aligned);
    fireEvent.pointerDown(document.body);
    expect(document.querySelector("[data-stop]")).toBeNull();
    expect(document.querySelector("[data-change]")).toBeNull();
    expect(played.size).toBe(0);
  });

  it("does not show a snoozed blocker as a recovery", async () => {
    const { emit } = await mountPane(<Board />, busy);
    const snoozedUntil = new Date(NOW + 60_000).toISOString();
    await emit(boardState({ rev: 3, tree, cards: [gate, { ...blocker, snoozedUntil }] }));
    await tick();
    expect(played.size).toBe(0);
    expect(document.querySelector("[data-change]")).toBeNull();
  });

  it("advances only the distance between the old and new stage", async () => {
    const { emit } = await mountPane(<Board />, boardState({ tree, cards: [blocker] }));
    await emit(boardState({ rev: 2, tree: [ticket(2, { pr: pr(7, { verdict: "ready" }) })], cards: [blocker] }));
    await tick();
    expect(row(2)).toHaveAttribute("data-advance", "2");
    expect(played.has(document.querySelector('.nc[data-card="b"]')!)).toBe(false);
    expect(row(2).querySelector(".jr")).toHaveTextContent("Merge stage");
  });

  it.each(["hidden", "reduced", "hovered", "focused"])("leaves the ticket still when %s", async why => {
    const { emit } = await mountPane(<Board />, boardState({ tree, cards: [blocker] }));
    if (why === "hidden") vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    if (why === "reduced") vi.stubGlobal("matchMedia", () => ({ matches: true }));
    if (why === "hovered") {
      fireEvent.pointerOver(row(2), { pointerType: "mouse" });
      expect(row(2).closest(".ix-pane")).toHaveAttribute("data-motion-held");
    }
    if (why === "focused") row(2).querySelector<HTMLElement>(".ix-t")!.focus();
    await emit(boardState({ rev: 2, tree: [ticket(2, { pr: pr(7) })], cards: [blocker] }));
    await tick();
    expect(played.has(row(2))).toBe(false);
    expect(row(2)).not.toHaveAttribute("data-advance");
    expect(row(2).querySelector(".jr")).toHaveTextContent("Review stage");
  });
});
