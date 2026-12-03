import { afterEach, describe, expect, it } from "vitest";
import type { Axis } from "./controller";
import { refreshSashes, type SashHost } from "./sashes";

const TITLES: Record<string, string> = { a: "Alpha", b: "Beta" };

function rect(x: number, y: number, width: number, height: number): DOMRect {
  return { x, y, left: x, top: y, width, height, right: x + width, bottom: y + height, toJSON: () => ({}) } as DOMRect;
}

function host(defaults: Record<string, number> = {}): SashHost {
  return {
    titleOf: (id) => TITLES[id] ?? id,
    defaultExtent: (ids, _axis: Axis) => {
      const sizes = ids.map((id) => defaults[id]);
      return sizes.every((s) => typeof s === "number") ? sizes.reduce<number>((t, s) => t + (s ?? 0), 0) : null;
    },
  };
}

function split(direction: "dv-horizontal" | "dv-vertical", sizes: [number, number]) {
  const root = document.createElement("div");
  root.innerHTML = `
    <div class="dv-split-view-container ${direction}">
      <div class="dv-sash-container"><div class="dv-sash"></div></div>
      <div class="dv-view-container">
        <div class="dv-view"><section data-pane="a"></section></div>
        <div class="dv-view"><section data-pane="b"></section></div>
      </div>
    </div>`;
  document.body.append(root);
  const [first, second] = root.querySelectorAll<HTMLElement>(".dv-view");
  const sash = root.querySelector<HTMLElement>(".dv-sash");
  if (!first || !second || !sash) throw new Error("bad fixture");
  const horizontal = direction === "dv-horizontal";
  first.getBoundingClientRect = () => (horizontal ? rect(0, 0, sizes[0], 300) : rect(0, 0, 600, sizes[0]));
  second.getBoundingClientRect = () => (horizontal ? rect(sizes[0], 0, sizes[1], 300) : rect(0, sizes[0], 600, sizes[1]));
  sash.getBoundingClientRect = () => (horizontal ? rect(sizes[0] - 2, 0, 4, 300) : rect(0, sizes[0] - 2, 600, 4));
  const moves: { type: string; x: number; y: number }[] = [];
  const record = (e: Event) => {
    const m = e as MouseEvent;
    moves.push({ type: e.type, x: m.clientX, y: m.clientY });
  };
  sash.addEventListener("pointerdown", record);
  document.addEventListener("pointermove", record);
  document.addEventListener("pointerup", record);
  const stop = () => {
    document.removeEventListener("pointermove", record);
    document.removeEventListener("pointerup", record);
  };
  return { root, sash, moves, stop };
}

let cleanup: (() => void) | null = null;

afterEach(() => {
  cleanup?.();
  cleanup = null;
  document.body.innerHTML = "";
});

function key(el: HTMLElement, k: string, shiftKey = false) {
  el.dispatchEvent(new KeyboardEvent("keydown", { key: k, shiftKey, bubbles: true, cancelable: true }));
}

describe("workbench sashes", () => {
  it("turns each sash into a labelled, focusable separator", () => {
    const { root, sash, stop } = split("dv-horizontal", [300, 100]);
    cleanup = stop;
    refreshSashes(root, host());
    expect(sash.getAttribute("role")).toBe("separator");
    expect(sash.tabIndex).toBe(0);
    expect(sash.getAttribute("aria-label")).toBe("Resize Alpha and Beta");
    expect(sash.getAttribute("aria-orientation")).toBe("vertical");
    expect(sash.getAttribute("aria-valuenow")).toBe("75");
  });

  it("nudges a vertical border with the arrow keys, further with Shift", () => {
    const { root, sash, moves, stop } = split("dv-horizontal", [300, 100]);
    cleanup = stop;
    refreshSashes(root, host());
    key(sash, "ArrowRight");
    expect(moves).toEqual([
      { type: "pointerdown", x: 300, y: 150 },
      { type: "pointermove", x: 316, y: 150 },
      { type: "pointerup", x: 316, y: 150 },
    ]);
    moves.length = 0;
    key(sash, "ArrowLeft", true);
    expect(moves[1]).toEqual({ type: "pointermove", x: 236, y: 150 });
    moves.length = 0;
    key(sash, "ArrowDown");
    expect(moves).toEqual([]);
  });

  it("nudges a horizontal border with up and down", () => {
    const { root, sash, moves, stop } = split("dv-vertical", [200, 200]);
    cleanup = stop;
    refreshSashes(root, host());
    expect(sash.getAttribute("aria-orientation")).toBe("horizontal");
    key(sash, "ArrowDown");
    expect(moves[1]).toEqual({ type: "pointermove", x: 300, y: 216 });
    moves.length = 0;
    key(sash, "ArrowRight");
    expect(moves).toEqual([]);
  });

  it("resets the split to its default ratio on double-click and Enter", () => {
    const { root, sash, moves, stop } = split("dv-horizontal", [300, 100]);
    cleanup = stop;
    refreshSashes(root, host({ a: 150, b: 250 }));
    sash.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    expect(moves[1]).toEqual({ type: "pointermove", x: 150, y: 150 });
    moves.length = 0;
    key(sash, "Enter");
    expect(moves[1]).toEqual({ type: "pointermove", x: 150, y: 150 });
  });

  it("splits evenly when the default arrangement is unknown", () => {
    const { root, sash, moves, stop } = split("dv-horizontal", [300, 100]);
    cleanup = stop;
    refreshSashes(root, host());
    sash.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    expect(moves[1]).toEqual({ type: "pointermove", x: 200, y: 150 });
  });

  it("arms each sash once", () => {
    const { root, sash, moves, stop } = split("dv-horizontal", [300, 100]);
    cleanup = stop;
    refreshSashes(root, host());
    refreshSashes(root, host());
    key(sash, "ArrowRight");
    expect(moves.filter((m) => m.type === "pointerdown")).toHaveLength(1);
  });
});
