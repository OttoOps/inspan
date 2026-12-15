import { useLayoutEffect, useRef, useState, type RefObject } from "react";

const SLOT = ":scope > .pane-bar > .pane-slot";
const WORDS = ".pane-signal-word, .pane-summary-text";
const WORD_FLOOR = 48;

function natural(el: HTMLElement): number {
  let clipped = 0;
  for (const d of el.querySelectorAll<HTMLElement>("*")) clipped = Math.max(clipped, d.scrollWidth - d.clientWidth);
  return el.getBoundingClientRect().width + clipped;
}

function floor(summary: HTMLElement): number {
  let width = natural(summary);
  for (const word of summary.querySelectorAll<HTMLElement>(WORDS)) width -= Math.max(0, word.scrollWidth - WORD_FLOOR);
  return width;
}

export function headerRoom(slot: HTMLElement): number {
  const bar = slot.parentElement;
  if (!bar || slot.offsetParent === null) return 0;
  const style = getComputedStyle(bar);
  const gap = parseFloat(style.columnGap) || 0;
  let used = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
  for (const el of bar.children) {
    if (el === slot || !(el instanceof HTMLElement) || getComputedStyle(el).display === "none") continue;
    used += gap + (el.classList.contains("pane-summary") ? floor(el) : natural(el));
  }
  return Math.floor(bar.clientWidth - used);
}

export function usePaneSlot(anchor: RefObject<HTMLElement | null>, reserve = 0, measure = true, watchBar = false): HTMLElement | null {
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  const [room, setRoom] = useState(true);
  const need = useRef(0);

  useLayoutEffect(() => {
    const found = anchor.current?.closest(".pane")?.querySelector<HTMLElement>(SLOT) ?? null;
    if (found !== slot) setSlot(found);
  });

  useLayoutEffect(() => {
    if (!slot) return;
    const check = () => {
      if (slot.offsetParent === null) return;
      const content = slot.firstElementChild;
      if (measure && content instanceof HTMLElement) need.current = Math.ceil(content.getBoundingClientRect().width);
      setRoom(headerRoom(slot) >= need.current + reserve);
    };
    let shown = slot.offsetParent !== null;
    check();
    const observer = new ResizeObserver((entries) => {
      const now = slot.offsetParent !== null;
      if (entries.some((e) => e.target !== slot) || now !== shown) check();
      shown = now;
    });
    observer.observe(slot);
    if (slot.parentElement) observer.observe(slot.parentElement);
    if (watchBar) for (const el of slot.parentElement?.children ?? []) if (el !== slot) observer.observe(el);
    return () => observer.disconnect();
  }, [slot, reserve, measure, watchBar]);

  return room ? slot : null;
}
