import { renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { SnapFeedback, useHapticPreference } from "./haptics";

describe("gesture feedback", () => {
  it.each(["release", "pointerdown", "blur", "visibilitychange", "keydown"])("spaces the release tick and drops it on interruption (%s)", event => {
    const vibrate = vi.fn();
    vi.useFakeTimers();
    vi.stubGlobal("navigator", { vibrate });
    try {
      const { result } = renderHook(() => useHapticPreference({ getItem: () => "on", setItem: vi.fn(), removeItem: vi.fn() }));
      const row = new SnapFeedback(result.current!.play!, 200);
      row.move(16, 84, 240);
      expect(vibrate.mock.calls).toEqual([[8]]);
      row.move(35, 84, 380);
      row.move(84, 84, 560);
      row.commit(580);
      vi.advanceTimersByTime(59);
      expect(vibrate.mock.calls).toEqual([[8], [16]]);
      if (event !== "release") window.dispatchEvent(new Event(event));
      vi.advanceTimersByTime(100);
      expect(vibrate.mock.calls).toEqual(event === "release" ? [[8], [16], [8]] : [[8], [16]]);
    } finally {
      vi.unstubAllGlobals();
      vi.useRealTimers();
    }
  });

  it("keeps a fast row flick to one tick whether or not it reaches the threshold", () => {
    for (const end of [-52, -92]) {
      const play = vi.fn();
      const row = new SnapFeedback(play, 100);
      row.move(-25, 84, 120);
      row.move(end, 84, 143);
      row.commit(150);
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
    row.move(-24, 84, 420);
    expect(play.mock.calls).toEqual([["ready"], ["retreat"]]);
  });

  it("signals entering and deliberately leaving the release zone without buzzing at the boundary", () => {
    const play = vi.fn();
    const feedback = new SnapFeedback(play);
    feedback.move(83, 84, 10);
    expect(play).not.toHaveBeenCalled();
    feedback.move(84, 84, 40);
    feedback.move(130, 84, 140);
    feedback.move(83, 84, 230);
    feedback.move(85, 84, 380);
    expect(play.mock.calls).toEqual([["ready"]]);
    feedback.move(65, 84, 510);
    feedback.move(42, 84, 580);
    feedback.move(-85, 84, 700);
    feedback.commit(720);
    expect(play.mock.calls).toEqual([["ready"], ["retreat"], ["ready"]]);
  });

  it("keeps a quick reversal quiet and signals a committed flick once", () => {
    const play = vi.fn();
    const feedback = new SnapFeedback(play);
    feedback.move(-100, 84, 15);
    feedback.move(-50, 84, 35);
    expect(play.mock.calls).toEqual([["ready"]]);
    const flick = new SnapFeedback(play);
    flick.move(-48, 84, 50);
    flick.commit(62);
    expect(play.mock.calls).toEqual([["ready"], ["ready"]]);
  });

  it("does not stack a fresh pulse on top of a retreat", () => {
    const play = vi.fn();
    const feedback = new SnapFeedback(play);
    feedback.move(92, 84, 10);
    feedback.move(50, 84, 100);
    feedback.move(103, 84, 122);
    feedback.commit(139);
    expect(play.mock.calls).toEqual([["ready"], ["retreat"]]);
  });
});
