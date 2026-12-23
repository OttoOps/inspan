import { describe, expect, it, vi } from "vitest";
import { SnapFeedback } from "./haptics";

describe("gesture feedback", () => {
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
