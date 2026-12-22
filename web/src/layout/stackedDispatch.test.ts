import { describe, expect, it, vi } from "vitest";
import { ROOM_EVENT, fitHeight, glanceCap, measureFit, planGlance, planStack, setRoom } from "./stackedDispatch";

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

describe("measureFit", () => {
  it("reads the pane with pinned rows back in place and pins them again after", () => {
    const body = document.createElement("div");
    const content = document.createElement("div");
    content.dataset.fit = "";
    body.append(content);
    document.body.append(body);
    const seen: (string | undefined)[] = [];
    content.getBoundingClientRect = () => {
      seen.push(body.dataset.fitting);
      return new DOMRect(0, 0, 100, 240);
    };
    expect(measureFit(body)?.natural).toBe(240);
    expect(seen).toEqual([""]);
    expect(body.dataset.fitting).toBeUndefined();
    body.remove();
  });
});

describe("planStack", () => {
  const needs = { natural: 600, rows: [356, 600], first: 356 };
  const initiatives = { measured: { natural: 179, rows: [139, 179], first: 139 }, min: 96, max: 320 };

  it("gives every pane its first row before Needs you takes a second row", () => {
    expect(planStack({ height: 747, needs, initiatives, work: 224 })).toEqual({ needs: 356, initiatives: 139 });
  });

  it("grows Needs you by whole rows once the panes below have their first rows", () => {
    expect(planStack({ height: 1000, needs, initiatives, work: 224 })).toEqual({ needs: 600, initiatives: 139 });
  });

  it("fits Initiatives to whole rows up to its preferred height", () => {
    const short = { measured: { natural: 120, rows: [110, 120], first: 110 }, min: 96, max: 320 };
    expect(planStack({ height: 927, needs: { natural: 398, rows: [356], first: 356 }, initiatives: short, work: 205 })).toEqual({ needs: 398, initiatives: 120 });
  });

  it("shows every initiative that fits above an easy work row when the whole list is short", () => {
    const list = { measured: { natural: 260, rows: [40, 80, 120, 160, 200, 240], first: 40 }, min: 96, max: 320 };
    const quiet = { natural: 120, rows: [120], first: 120 };
    expect(planStack({ height: 586, needs: quiet, initiatives: list, work: 180 })).toEqual({ needs: 120, initiatives: 260 });
    expect(planStack({ height: 585, needs: quiet, initiatives: list, work: 180 })).toEqual({ needs: 120, initiatives: 240 });
  });

  it("keeps the automatic Initiatives height at its target when the pane has no height cap", () => {
    const long = { measured: { natural: 900, rows: [40, 80, 120, 160, 200, 240, 280, 320, 360], first: 40 }, min: 96, max: Number.MAX_SAFE_INTEGER };
    expect(planStack({ height: 1400, needs: { natural: 120, rows: [120], first: 120 }, initiatives: long, work: 224 })).toEqual({ needs: 120, initiatives: 160 });
  });

  it("keeps Needs you and the work row whole and gives Initiatives what is left when the dock is short", () => {
    expect(planStack({ height: 647, needs, initiatives, work: 224 })).toEqual({ needs: 356, initiatives: 96 });
  });

  it("never asks for more than the dock holds when the first rows cannot all fit", () => {
    expect(planStack({ height: 520, needs, initiatives, work: 224 })).toEqual({ needs: 304, initiatives: 96 });
  });

  it("lets Needs you give way down to its targets and answers so the panes below keep their first rows", () => {
    const tall = { natural: 500, rows: [500], first: 500, keep: 200 };
    expect(planStack({ height: 600, needs: tall, initiatives, work: 224 })).toEqual({ needs: 237, initiatives: 139 });
  });

  it("sizes Needs you alone when Initiatives is hidden", () => {
    expect(planStack({ height: 747, needs, initiatives: null, work: 224 })).toEqual({ needs: 356, initiatives: 0 });
  });
});

describe("planGlance", () => {
  it("gives Needs you one line's height and Initiatives the rest when nothing is due", () => {
    expect(planGlance({ height: 800, needs: { natural: 92, rows: [], first: 92 }, least: 96 })).toEqual({ needs: 92, initiatives: 708 });
  });

  it("fits the whole top ask when it fits under the cap", () => {
    expect(planGlance({ height: 800, needs: { natural: 310, rows: [270], first: 270, keep: 220 }, least: 96 })).toEqual({ needs: 310, initiatives: 490 });
  });

  it("stops at whole rows under the cap when Show all lists every ask", () => {
    const needs = { natural: 1200, rows: [270, 450, 630], first: 270, keep: 220 };
    expect(glanceCap(800, 96)).toBe(480);
    expect(planGlance({ height: 800, needs, least: 96 })).toEqual({ needs: 450, initiatives: 350 });
  });

  it("grows past the share into the room Initiatives leaves when all of it fits below", () => {
    const needs = { natural: 1600, rows: [270, 540, 810, 1080, 1350, 1600], first: 270, keep: 220 };
    expect(glanceCap(2400, 96, 0, 520)).toBe(1880);
    expect(planGlance({ height: 2400, needs, least: 96, below: 520 })).toEqual({ needs: 1600, initiatives: 800 });
    expect(planGlance({ height: 2400, needs: { ...needs, natural: 2100, rows: [...needs.rows, 1870, 2100] }, least: 96, below: 520 })).toEqual({ needs: 1870, initiatives: 530 });
  });

  it("keeps the share when Initiatives needs more than the rest", () => {
    const needs = { natural: 1200, rows: [270, 450, 630], first: 270, keep: 220 };
    expect(glanceCap(800, 96, 0, 700)).toBe(480);
    expect(planGlance({ height: 800, needs, least: 96, below: 700 })).toEqual({ needs: 450, initiatives: 350 });
    expect(glanceCap(800, 96, 0, 40)).toBe(704);
  });

  it("keeps the answers of a tall first ask above the cap but leaves Initiatives its minimum", () => {
    expect(planGlance({ height: 500, needs: { natural: 520, rows: [500], first: 500, keep: 340 }, least: 96 })).toEqual({ needs: 340, initiatives: 160 });
    expect(planGlance({ height: 400, needs: { natural: 520, rows: [500], first: 500, keep: 340 }, least: 96 })).toEqual({ needs: 304, initiatives: 96 });
  });
});
