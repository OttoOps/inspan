import { describe, expect, it } from "vitest";
import { growInset } from "./grow";

const box = { left: 900, right: 1440, top: 0, bottom: 900 };

describe("growInset", () => {
  it("opens from the height of a row to the left of the drawer", () => {
    expect(growInset({ left: 40, right: 700, top: 300, bottom: 344 }, box)).toBe("inset(300px 324px 556px 0px round 20px)");
  });

  it("opens from the row itself when the drawer covers it", () => {
    const phone = { left: 0, right: 390, top: 0, bottom: 844 };
    expect(growInset({ left: 8, right: 382, top: 200, bottom: 244 }, phone)).toBe("inset(200px 8px 600px 8px round 20px)");
  });

  it("keeps a visible band when the row has scrolled out of view", () => {
    expect(growInset({ left: 40, right: 700, top: 1200, bottom: 1244 }, box)).toBe("inset(876px 324px 0px 0px round 20px)");
  });
});
