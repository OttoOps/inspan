import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";

const REACH = 160;
const MANY = 12;
const EASE = "cubic-bezier(0.2, 0.7, 0.18, 1)";

export function still(): boolean {
  return typeof window.matchMedia !== "function" || window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

interface Spot {
  x: number;
  y: number;
  says: string;
}

export function shift(from: number, to: number): number {
  return Math.max(-REACH, Math.min(REACH, from - to));
}

export function movers(before: readonly string[], after: readonly string[]): Set<string> {
  const at = new Map(before.map((k, i) => [k, i]));
  const kept = after.filter((k) => at.has(k));
  const seq = kept.map((k) => at.get(k)!);
  const tails: number[] = [];
  const back: number[] = [];
  seq.forEach((n, i) => {
    let lo = 0;
    for (let hi = tails.length; lo < hi; ) {
      const mid = (lo + hi) >> 1;
      if (seq[tails[mid]!]! < n) lo = mid + 1;
      else hi = mid;
    }
    back[i] = lo ? tails[lo - 1]! : -1;
    tails[lo] = i;
  });
  const out = new Set(kept);
  for (let i = tails.at(-1) ?? -1; i >= 0; i = back[i]!) out.delete(kept[i]!);
  return out;
}

const keyOf = (el: HTMLElement) => el.dataset.key ?? (el.closest<HTMLElement>("[data-group]")?.dataset.group ?? "") + ":head";

export interface Glide {
  root: RefObject<HTMLElement | null>;
  rows: string;
  signature: string;
  paused?: boolean;
  cue?: string;
  slide?: boolean;
}

function read(el: HTMLElement, rows: string, cue: string | undefined) {
  const spots = new Map<string, Spot>();
  const seen = new Map<string, readonly [HTMLElement, HTMLElement | null]>();
  for (const row of el.querySelectorAll<HTMLElement>(rows)) {
    if (row.closest("[hidden]")) continue;
    const word = cue ? row.querySelector<HTMLElement>(cue) : null;
    spots.set(keyOf(row), { x: row.offsetLeft, y: row.offsetTop, says: (word?.textContent ?? "").replace(/\d+/g, "") });
    seen.set(keyOf(row), [row, word]);
  }
  return { spots, seen };
}

export function useGlide({ root, rows, signature, paused = false, cue, slide = true }: Glide): void {
  const was = useRef<Map<string, Spot> | null>(null);
  useLayoutEffect(() => {
    const el = root.current;
    if (!el) {
      was.current = null;
      return;
    }
    const before = was.current;
    const { spots: now, seen } = read(el, rows, cue);
    was.current = now;
    if (!before?.size || still()) return;
    const moved = movers([...before.keys()], [...now.keys()]);
    const added = [...now.keys()].filter((k) => !before.has(k));
    const calm = paused || moved.size > MANY;
    for (const [key, [row, word]] of seen) {
      if (typeof row.animate !== "function") return;
      const old = before.get(key);
      const spot = now.get(key)!;
      if (!old) {
        if (!paused && added.length <= MANY) row.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 320, easing: "ease-out" });
        continue;
      }
      if (slide && !calm && moved.has(key)) row.animate([{ translate: `${shift(old.x, spot.x)}px ${shift(old.y, spot.y)}px` }, { translate: "0 0" }], { duration: 380, easing: EASE });
      if (word && old.says !== spot.says && !row.matches(":hover, :focus-within")) word.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 620, easing: "ease-out" });
    }
  }, [root, rows, signature, paused, cue, slide]);
  // A parent's ref is not attached yet when a child's first layout effect runs.
  useEffect(() => {
    if (!was.current && root.current) was.current = read(root.current, rows, cue).spots;
  });
}

export function Glide(props: Glide): null {
  useGlide(props);
  return null;
}
