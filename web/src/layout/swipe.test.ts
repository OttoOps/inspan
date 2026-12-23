import { describe, expect, it } from "vitest";
import { Swipe } from "./swipe";

describe("horizontal touch gestures", () => {
  it("gives vertical scrolling priority until the drag is clearly horizontal", () => {
    const swipe = new Swipe(150, 300, 0);
    expect(swipe.move(155, 297, 10)).toBe("wait");
    expect(swipe.move(168, 285, 20)).toBe("cancel");
  });

  for (const sign of [-1, 1]) {
    it("commits only at the snap point or on a deliberate flick, direction " + sign, () => {
      const swipe = new Swipe(150, 300, 0);
      swipe.move(150 + sign * 24, 300, 10);
      expect(swipe.commit(84, 11)).toBe(false);
      swipe.move(150 + sign * 56, 300, 50);
      expect(swipe.commit(84, 60)).toBe(true);
      expect(swipe.commit(84, 240)).toBe(false);
      swipe.move(150 + sign * 84, 300, 350);
      expect(swipe.commit(84, 800)).toBe(true);
    });

    it("disarms immediately after dragging back below the snap point, direction " + sign, () => {
      const swipe = new Swipe(150, 300, 0);
      swipe.move(150 + sign * 122, 304, 30);
      swipe.move(150 + sign * 74, 304, 50);
      expect(swipe.commit(84, 51)).toBe(false);
    });
  }
});
