import { act, cleanup, render } from "@testing-library/react";
import type { ReactElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TAKEOFF, Trail, type Flights, type Sent } from "./Decision";

const sent: Sent = { key: "c1", what: "widgets#12", fate: "worker", landed: false };

interface Flown {
  ghost: boolean;
  from: string;
  onfinish: (() => void) | null;
}

describe("the receipt's flight", () => {
  let flown: Flown[] = [];
  let spot = { left: 0, top: 0 };

  beforeEach(() => {
    flown = [];
    spot = { left: 0, top: 0 };
    vi.stubGlobal("matchMedia", () => ({ matches: false }));
    Object.defineProperty(Element.prototype, "animate", {
      configurable: true,
      value(this: Element, frames: Keyframe[]) {
        const flight: Flown = { ghost: this.classList.contains("dc-ghost"), from: String(frames[0]?.transform ?? ""), onfinish: null };
        flown.push(flight);
        return flight;
      },
    });
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      if (this.classList.contains("pane-slot")) return { left: 150, top: 20, width: 400, height: 0 } as DOMRect;
      if (this.classList.contains("pane")) return { left: 0, top: 60, width: 600 } as DOMRect;
      if (this.classList.contains("dc-trail")) return { ...spot, width: 100 } as DOMRect;
      return { ...spot, width: 100, height: 24 } as DOMRect;
    });
  });
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    delete (Element.prototype as { animate?: unknown }).animate;
  });

  const inBar = (flights: Flights) => (
    <section className="pane">
      <header className="pane-bar">
        <div className="pane-slot">
          <Trail sent={[sent]} flights={flights} />
        </div>
      </header>
    </section>
  );
  const inRow = (flights: Flights, bar = true) => (
    <section className="pane">
      {bar ? (
        <header className="pane-bar">
          <div className="pane-slot" />
        </header>
      ) : null}
      <Trail sent={[sent]} flights={flights} row />
    </section>
  );
  const show = async (ui: ReactElement) => {
    let view!: ReturnType<typeof render>;
    await act(async () => {
      view = render(ui);
    });
    return view;
  };
  const ghosts = () => flown.filter((f) => f.ghost).map((f) => f.from);
  const takeoff = (): Flights => new Map([["c1", { x: 40, y: 300, scale: TAKEOFF }]]);

  it("flies from the card to where the receipt ends up after the step that showed it", async () => {
    spot = { left: 10, top: 200 };
    await act(async () => {
      render(inBar(takeoff()));
      spot = { left: 10, top: 120 };
    });
    expect(ghosts()).toEqual(["translate(30px, 180px) scale(1.5)"]);
  });

  it("drops into the row from its place in the header bar", async () => {
    const flights = takeoff();
    spot = { left: 147, top: 19 };
    const bar = await show(inBar(flights));
    act(() => flown.find((f) => f.ghost)!.onfinish!());
    expect(document.querySelector(".dc-ghost")).toBeNull();
    bar.unmount();
    spot = { left: 160, top: 63 };
    await show(inRow(flights));
    expect(ghosts().slice(1)).toEqual(["translate(-13px, -44px) scale(1)"]);
  });

  it("still drops from the header bar when the space goes while the receipt is on its way there", async () => {
    const flights = takeoff();
    spot = { left: 147, top: 19 };
    const bar = await show(inBar(flights));
    expect(document.querySelectorAll(".dc-ghost")).toHaveLength(1);
    bar.unmount();
    expect(document.querySelector(".dc-ghost")).toBeNull();
    spot = { left: 160, top: 63 };
    await show(inRow(flights));
    expect(ghosts().slice(1)).toEqual(["translate(-13px, -44px) scale(1)"]);
  });

  it("drops from the header bar, not from the card, when it was never shown there", async () => {
    spot = { left: 160, top: 63 };
    await show(inRow(takeoff()));
    expect(ghosts()).toEqual(["translate(-10px, -55px) scale(1)"]);
  });

  it("drops from the top of a pane that has no header bar", async () => {
    spot = { left: 16, top: 70 };
    await show(inRow(takeoff(), false));
    expect(ghosts()).toEqual(["translate(0px, -34px) scale(1)"]);
  });

  it("stays put when it is shown in the row again", async () => {
    const flights = takeoff();
    const row = await show(inRow(flights));
    row.unmount();
    await show(inRow(flights));
    expect(ghosts()).toHaveLength(1);
  });

  it("lands at once with reduced motion", async () => {
    vi.stubGlobal("matchMedia", () => ({ matches: true }));
    const flights = takeoff();
    await show(inRow(flights));
    expect(flown).toEqual([]);
    expect(flights.size).toBe(0);
  });
});
