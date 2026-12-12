import { describe, expect, it } from "vitest";
import { fitHeight } from "./stackedDispatch";

describe("fitHeight", () => {
  it("takes the whole content when it fits the room", () => {
    expect(fitHeight({ natural: 286, rows: [274], room: 400 })).toBe(286);
    expect(fitHeight({ natural: 63, rows: [], room: 400 })).toBe(63);
  });

  it("stops at the last whole row when the content is taller than the room", () => {
    expect(fitHeight({ natural: 568, rows: [274, 514], room: 400 })).toBe(274);
    expect(fitHeight({ natural: 568, rows: [274, 514], room: 540 })).toBe(514);
  });

  it("keeps the first row whole when even that is taller than the room", () => {
    expect(fitHeight({ natural: 568, rows: [274, 514], room: 200 })).toBe(274);
  });

  it("fills the room when there are no rows to cut at", () => {
    expect(fitHeight({ natural: 500, rows: [], room: 320 })).toBe(320);
  });
});
