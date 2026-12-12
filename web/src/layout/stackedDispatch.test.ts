import { describe, expect, it, vi } from "vitest";
import { ROOM_EVENT, fitHeight, setRoom } from "./stackedDispatch";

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

describe("setRoom", () => {
  it("publishes the room on the pane and tells the tiles only when it changes", () => {
    const body = document.createElement("div");
    const heard = vi.fn();
    body.addEventListener(ROOM_EVENT, heard);
    setRoom(body, 452.6);
    expect(body.dataset.room).toBe("452");
    setRoom(body, 452.2);
    expect(heard).toHaveBeenCalledTimes(1);
    setRoom(body, null);
    expect(body.dataset.room).toBeUndefined();
    expect(heard).toHaveBeenCalledTimes(2);
    setRoom(body, null);
    expect(heard).toHaveBeenCalledTimes(2);
  });
});
