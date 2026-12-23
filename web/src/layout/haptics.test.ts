import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SnapFeedback, useHapticPreference } from "./haptics";

describe("gesture feedback", () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it.each(["release", "pointerdown", "blur", "visibilitychange", "keydown"])("spaces the release tick and drops it on interruption (%s)", event => {
    const vibrate = vi.fn();
    vi.stubGlobal("navigator", { vibrate });
    const { result } = renderHook(() => useHapticPreference({ getItem: () => "on", setItem: vi.fn(), removeItem: vi.fn() }));
    const row = new SnapFeedback(result.current!.play!, 200);
    row.move(16, 84, 240);
    expect(vibrate.mock.calls).toEqual([[8]]);
    row.move(35, 84, 380);
    row.move(84, 84, 560);
    vi.advanceTimersByTime(5);
    row.commit();
    vi.advanceTimersByTime(74);
    expect(vibrate.mock.calls).toEqual([[8], [16]]);
    if (event !== "release") window.dispatchEvent(new Event(event));
    vi.advanceTimersByTime(1);
    expect(vibrate.mock.calls).toEqual(event === "release" ? [[8], [16], [[16, 64, 8]]] : [[8], [16]]);
  });

  it("keeps a fast row flick to one tick whether or not it reaches the threshold", () => {
    for (const end of [-52, -92]) {
      const play = vi.fn();
      const row = new SnapFeedback(play, 100);
      row.move(-25, 84, 120);
      row.move(end, 84, 143);
      row.commit();
      expect(play.mock.calls).toEqual([["ready"]]);
    }
  });

  it("does not start a new gesture on a retreat", () => {
    const play = vi.fn();
    const row = new SnapFeedback(play, 10);
    row.move(-56, 84, 40);
    row.move(-20, 84, 190);
    expect(play).not.toHaveBeenCalled();
    row.move(-90, 84, 310);
    vi.advanceTimersByTime(110);
    row.move(-24, 84, 420);
    expect(play.mock.calls).toEqual([["ready"], ["retreat"]]);
  });

  it("signals entering and deliberately leaving the release zone without buzzing at the boundary", () => {
    const play = vi.fn();
    const feedback = new SnapFeedback(play);
    feedback.move(83, 84);
    expect(play).not.toHaveBeenCalled();
    feedback.move(84, 84);
    vi.advanceTimersByTime(100);
    feedback.move(130, 84);
    feedback.move(83, 84);
    feedback.move(85, 84);
    expect(play.mock.calls).toEqual([["ready"]]);
    feedback.move(65, 84);
    feedback.move(42, 84);
    vi.advanceTimersByTime(190);
    feedback.move(-85, 84);
    feedback.commit();
    expect(play.mock.calls).toEqual([["ready"], ["retreat"], ["ready"]]);
  });

  it("keeps a quick reversal quiet and signals a committed flick once", () => {
    const play = vi.fn();
    const feedback = new SnapFeedback(play);
    feedback.move(-100, 84);
    feedback.move(-50, 84);
    expect(play.mock.calls).toEqual([["ready"]]);
    const flick = new SnapFeedback(play);
    flick.move(-48, 84);
    flick.commit();
    expect(play.mock.calls).toEqual([["ready"], ["ready"]]);
  });

  it("does not stack a fresh pulse on top of a retreat", () => {
    const play = vi.fn();
    const feedback = new SnapFeedback(play);
    feedback.move(92, 84);
    vi.advanceTimersByTime(90);
    feedback.move(50, 84);
    feedback.move(103, 84);
    feedback.commit();
    expect(play.mock.calls).toEqual([["ready"], ["retreat"]]);
  });
});
