import { describe, expect, it } from "vitest";
import { fitHeight } from "./stackedDispatch";

describe("fitHeight", () => {
  it("takes the whole content when it fits the room", () => {
    expect(fitHeight({ natural: 286, rows: [274], room: 400, whole: 170 })).toBe(286);
    expect(fitHeight({ natural: 63, rows: [], room: 400, whole: 286 })).toBe(63);
  });

  it("stops at the last whole row when the content is taller than the room", () => {
    expect(fitHeight({ natural: 568, rows: [274, 514], room: 400, whole: 170 })).toBe(274);
    expect(fitHeight({ natural: 568, rows: [274, 514], room: 540, whole: 170 })).toBe(514);
  });

  it("keeps the first row whole when even that is taller than the room", () => {
    expect(fitHeight({ natural: 568, rows: [274, 514], room: 200, whole: 170 })).toBe(274);
  });

  it("keeps the last height that showed every tile when the content outgrows the room", () => {
    expect(fitHeight({ natural: 568, rows: [286, 526], room: 524, whole: 328 })).toBe(328);
    expect(fitHeight({ natural: 568, rows: [286, 526], room: 300, whole: 328 })).toBe(300);
  });

  it("fills the room when there are no rows to cut at", () => {
    expect(fitHeight({ natural: 500, rows: [], room: 320, whole: 0 })).toBe(320);
  });
});
