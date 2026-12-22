import { useLayoutEffect, useRef, type RefObject } from "react";
import { still, timing } from "./spring";

const RANK: Readonly<Record<string, number>> = {
  fail: 0, alert: 1, "pr-closed": 1, need: 2, pause: 3, wait: 4, idle: 4, external: 4, launch: 5, "pr-open": 5, run: 6, "pr-review": 6, "pr-queued": 7, adv: 7, "pr-green": 8, done: 9, "pr-merged": 9,
};
const TRAVEL = 6;
const AFTERGLOW_MS = 800;

export function heading(from: string, to: string): number {
  return Math.sign((RANK[to] ?? RANK.idle!) - (RANK[from] ?? RANK.idle!));
}

export function turn(glyph: Element, from: string, to: string): void {
  glyph.animate([{ translate: `0 ${heading(from, to) * TRAVEL}px`, opacity: 0.2 }, { translate: "0 0", opacity: 1 }], timing("fast"));
}

export function afterglow(row: Element, glyph: Element): void {
  const tint = getComputedStyle(glyph).color;
  row.animate([{ backgroundColor: `color-mix(in srgb, ${tint} 26%, transparent)` }, {}], { duration: AFTERGLOW_MS, easing: "ease-out" });
}

export function useBeat<E extends Element>(state: string): RefObject<E | null> {
  const ref = useRef<E>(null);
  const was = useRef(state);
  useLayoutEffect(() => {
    const before = was.current;
    was.current = state;
    const el = ref.current;
    if (el && before !== state && typeof el.animate === "function" && !still()) turn(el, before, state);
  }, [state]);
  return ref;
}
