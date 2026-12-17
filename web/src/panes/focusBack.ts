import { useLayoutEffect, useRef, type RefObject } from "react";
import { firstRow, openerOf } from "../layout/rowNav";

export type Back = () => readonly (HTMLElement | null | undefined)[];

export function focusFirst(...els: readonly (HTMLElement | null | undefined)[]): boolean {
  for (const el of els) {
    if (!el?.isConnected || el.closest("[hidden], [data-gone]") || el.getAttribute("aria-disabled") === "true") continue;
    el.focus({ preventScroll: true });
    if (document.activeElement === el) return true;
  }
  return false;
}

export function rowIn(root: ParentNode | null | undefined): HTMLElement | null {
  return rowAt(root ? firstRow(root) : undefined);
}

export function rowAt(stop: HTMLElement | null | undefined): HTMLElement | null {
  if (!stop?.isConnected) return null;
  const to = openerOf(stop) ?? stop;
  if (to.tabIndex < 0 && !to.hasAttribute("tabindex")) to.tabIndex = -1;
  return to;
}

export function activeEl(): HTMLElement | null {
  const a = document.activeElement;
  return a instanceof HTMLElement && a !== document.body ? a : null;
}

export function useFocusBack<T extends HTMLElement>(back: Back | undefined): RefObject<T | null> {
  const box = useRef<T>(null);
  const latest = useRef(back);
  latest.current = back;
  useLayoutEffect(() => {
    const el = box.current;
    return () => {
      const to = latest.current;
      if (to && el?.contains(document.activeElement)) focusFirst(...to());
    };
  }, []);
  return box;
}
