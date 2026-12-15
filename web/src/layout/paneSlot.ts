import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { flushSync } from "react-dom";

const SLOT = ":scope > .pane-bar > .pane-slot";
const WORDS = ".pane-signal-word, .pane-summary-text";
const TITLE = ".pane-title-text";
const EXTRA = "[data-slot-extra]";
const WORD_FLOOR = 48;

function natural(el: HTMLElement): number {
  let clipped = 0;
  for (const d of el.querySelectorAll<HTMLElement>("*")) clipped = Math.max(clipped, d.scrollWidth - d.clientWidth);
  return el.getBoundingClientRect().width + clipped;
}

function floor(el: HTMLElement, words: string): number {
  let width = natural(el);
  for (const word of el.querySelectorAll<HTMLElement>(words)) width -= Math.max(0, word.scrollWidth - WORD_FLOOR);
  return width;
}

function used(el: HTMLElement, squeeze: boolean): number {
  if (el.classList.contains("pane-summary")) return floor(el, WORDS);
  if (squeeze && el.classList.contains("pane-title")) return floor(el, TITLE);
  return natural(el);
}

export function headerRoom(slot: HTMLElement, squeeze = false): number {
  const bar = slot.parentElement;
  if (!bar || slot.offsetParent === null) return 0;
  const style = getComputedStyle(bar);
  const gap = parseFloat(style.columnGap) || 0;
  let taken = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
  for (const el of bar.children) {
    if (el === slot || !(el instanceof HTMLElement) || getComputedStyle(el).display === "none") continue;
    taken += gap + used(el, squeeze);
  }
  return Math.floor(bar.clientWidth - taken);
}

export interface SlotRoom {
  slot: HTMLElement | null;
  extra: boolean;
}

export function usePaneSlot(anchor: RefObject<HTMLElement | null>, reserve = 0, measure = true, watchBar = false): HTMLElement | null {
  return useSlotRoom(anchor, reserve, measure, watchBar).slot;
}

export function useSlotRoom(anchor: RefObject<HTMLElement | null>, reserve = 0, measure = true, watchBar = false): SlotRoom {
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  const [room, setRoom] = useState(true);
  const [spare, setSpare] = useState(true);
  const need = useRef(0);
  const extra = useRef(0);
  const barWidth = useRef(-1);

  useLayoutEffect(() => {
    const found = anchor.current?.closest(".pane")?.querySelector<HTMLElement>(SLOT) ?? null;
    if (found !== slot) setSlot(found);
  });

  useLayoutEffect(() => {
    if (!slot) return;
    const check = () => {
      if (slot.offsetParent === null) return;
      const content = slot.firstElementChild;
      let aside = 0;
      if (measure && content instanceof HTMLElement) {
        const gap = parseFloat(getComputedStyle(content).columnGap) || 0;
        const extras = [...content.querySelectorAll<HTMLElement>(EXTRA)];
        aside = extras.reduce((w, el) => w + el.getBoundingClientRect().width + gap, 0);
        if (extras.length) extra.current = Math.ceil(aside);
        need.current = Math.ceil(content.getBoundingClientRect().width - aside);
      }
      const base = need.current + reserve;
      const full = headerRoom(slot);
      const tight = headerRoom(slot, true);
      const bar = slot.parentElement?.clientWidth ?? 0;
      const kept = bar === barWidth.current;
      barWidth.current = bar;
      setRoom((was) => full >= base || (was && kept && tight >= base));
      setSpare(tight >= base + extra.current);
      slot.toggleAttribute("data-squeeze", !!content && full < base + aside);
    };
    check();
    const observer = new ResizeObserver(() => flushSync(check));
    observer.observe(slot);
    if (slot.parentElement) observer.observe(slot.parentElement);
    if (watchBar) for (const el of slot.parentElement?.children ?? []) if (el !== slot) observer.observe(el);
    return () => {
      observer.disconnect();
      slot.removeAttribute("data-squeeze");
    };
  }, [slot, reserve, measure, watchBar]);

  const shown = room ? slot : null;
  return { slot: shown, extra: !!shown && spare };
}
