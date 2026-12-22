import { still, timing } from "./spring";

export interface Band {
  left: number;
  right: number;
  top: number;
  bottom: number;
}

const between = (n: number, max: number) => Math.round(Math.max(0, Math.min(max, n)));

export function growInset(row: Band, box: Band): string {
  const width = box.right - box.left;
  const height = box.bottom - box.top;
  const top = between(row.top - box.top, height - 24);
  const bottom = between(box.bottom - row.bottom, height - 24 - top);
  const left = between(row.left - box.left, width * 0.6);
  const right = between(box.right - row.right, width * 0.6);
  return `inset(${top}px ${right}px ${bottom}px ${left}px round 20px)`;
}

export function growFrom(el: HTMLElement, row: Band): void {
  if (still() || typeof el.animate !== "function") return;
  for (const entrance of el.getAnimations?.() ?? []) entrance.cancel();
  el.animate([{ clipPath: growInset(row, el.getBoundingClientRect()), opacity: 0.2 }, { opacity: 1, offset: 0.25 }, { clipPath: "inset(0px 0px 0px 0px round 0px)", opacity: 1 }], timing("slow"));
}

export function settleIn(el: HTMLElement | null): void {
  if (!el || still() || typeof el.animate !== "function") return;
  el.animate([{ opacity: 0, translate: "0 10px" }, { opacity: 1, translate: "0 0" }], timing("move"));
}
