import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { COOL_MS, DWELL_MS, watchPeeks } from "./intent";

const open = () => document.documentElement.hasAttribute("data-peek");
const over = (id: string) => document.getElementById(id)!.dispatchEvent(new Event("pointerover", { bubbles: true }));

describe("watchPeeks", () => {
  let stop = () => {};
  beforeEach(() => {
    vi.useFakeTimers();
    document.body.innerHTML = '<div class="peeks"><b id="a"></b></div><div class="peeks"><b id="b"></b></div><p id="off"></p>';
    stop = watchPeeks();
  });
  afterEach(() => {
    stop();
    vi.useRealTimers();
  });

  it("shows nothing while the pointer sweeps across rows", () => {
    for (const id of ["a", "b", "a", "b"]) {
      over(id);
      vi.advanceTimersByTime(DWELL_MS - 50);
    }
    expect(open()).toBe(false);
  });

  it("opens once the pointer rests on a row, and stays open for its neighbours", () => {
    over("a");
    vi.advanceTimersByTime(DWELL_MS);
    expect(open()).toBe(true);
    over("off");
    vi.advanceTimersByTime(COOL_MS - 50);
    over("b");
    vi.advanceTimersByTime(COOL_MS);
    expect(open()).toBe(true);
  });

  it("ignores a touch, which has no resting pointer", () => {
    const touch = Object.assign(new Event("pointerover", { bubbles: true }), { pointerType: "touch" });
    document.getElementById("a")!.dispatchEvent(touch);
    vi.advanceTimersByTime(DWELL_MS);
    expect(open()).toBe(false);
  });

  it("closes after the pointer has been away for a while", () => {
    over("a");
    vi.advanceTimersByTime(DWELL_MS);
    over("off");
    vi.advanceTimersByTime(COOL_MS);
    expect(open()).toBe(false);
  });
});
