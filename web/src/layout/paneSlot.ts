import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { flushSync } from "react-dom";

const SLOT = ":scope > .pane-bar > .pane-slot";
const WORDS = ".pane-signal-word, .pane-summary-text";
const TITLE = ".pane-title-text";
const WORD_FLOOR = 48;
const TITLE_FLOOR = 44;
const NEWS_GUESS = 72;

let newsWidth = NEWS_GUESS;

function natural(el: HTMLElement): number {
  let clipped = 0;
  for (const d of el.querySelectorAll<HTMLElement>("*")) clipped = Math.max(clipped, d.scrollWidth - d.clientWidth);
  return el.getBoundingClientRect().width + clipped;
}

function floor(el: HTMLElement, words: string, min: number): number {
  let width = natural(el);
  for (const word of el.querySelectorAll<HTMLElement>(words)) width -= Math.max(0, word.scrollWidth - min);
  return width;
}

function used(el: HTMLElement, squeeze: boolean): number {
  if (el.classList.contains("pane-summary")) return floor(el, WORDS, WORD_FLOOR);
  if (squeeze && el.classList.contains("pane-title")) return floor(el, TITLE, TITLE_FLOOR);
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

function roomUnder(pane: HTMLElement | null, news: HTMLElement): boolean {
  if (!pane || pane.matches("[data-short]")) return true;
  const style = getComputedStyle(pane);
  const box = pane.getBoundingClientRect();
  let bottom = box.top;
  for (const child of pane.children) if (child !== news && child instanceof HTMLElement && child.offsetParent !== null) bottom = Math.max(bottom, child.getBoundingClientRect().bottom);
  const need = news.getBoundingClientRect().height + (parseFloat(style.rowGap) || 0);
  return box.bottom - (parseFloat(style.paddingBottom) || 0) - bottom >= need - 0.5;
}

export interface SlotRoom {
  slot: HTMLElement | null;
  extra: boolean;
  below: boolean;
  newsRef: (button: HTMLButtonElement | null) => void;
}

export function usePaneSlot(anchor: RefObject<HTMLElement | null>, reserve = 0, measure = true, watchBar = false): HTMLElement | null {
  return useSlotRoom(anchor, false, reserve, measure, watchBar).slot;
}

export function useSlotRoom(anchor: RefObject<HTMLElement | null>, held: boolean, reserve = 0, measure = true, watchBar = false): SlotRoom {
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  const [room, setRoom] = useState(true);
  const [spare, setSpare] = useState(true);
  const [ahead, setAhead] = useState(true);
  const aheadNow = useRef(true);
  const need = useRef(0);
  const [news, newsRef] = useState<HTMLButtonElement | null>(null);
  const barWidth = useRef(-1);

  useLayoutEffect(() => {
    const found = anchor.current?.closest(".pane")?.querySelector<HTMLElement>(SLOT) ?? null;
    if (found !== slot) setSlot(found);
  });

  useLayoutEffect(() => {
    if (!slot) return;
    const pane = measure ? slot.closest(".pane") : null;
    const check = () => {
      if (slot.offsetParent === null || (news && !news.isConnected)) return;
      const content = slot.firstElementChild;
      const bar = slot.parentElement?.clientWidth ?? 0;
      const inUse = held || pane?.matches(":focus-within, :hover");
      const fixed = measure && inUse && need.current > 0 && bar === barWidth.current;
      barWidth.current = bar;
      let extra = 0;
      let gap = 0;
      if (measure && content instanceof HTMLElement) {
        gap = parseFloat(getComputedStyle(content).columnGap) || 0;
        if (news) {
          newsWidth = news.getBoundingClientRect().width;
          extra = newsWidth + gap;
        }
        const controls = content.getBoundingClientRect().width - (content.contains(news) ? extra : 0);
        need.current = Math.ceil(controls);
      }
      const base = need.current + reserve;
      const squeezed = headerRoom(slot, true);
      if (!fixed) setRoom(headerRoom(slot) >= base);
      if (measure && !inUse) {
        aheadNow.current = squeezed >= base + newsWidth + gap;
        setAhead(aheadNow.current);
      }
      if (measure) setSpare(!news || squeezed >= base + extra || (!!inUse && aheadNow.current && !roomUnder(anchor.current, news)));
    };
    check();
    let visible = slot.offsetParent !== null;
    const observer = new ResizeObserver((entries) => {
      const now = slot.offsetParent !== null;
      if (measure || now !== visible || entries.some((entry) => entry.target !== slot)) flushSync(check);
      visible = now;
    });
    observer.observe(slot);
    if (news) observer.observe(news);
    if (slot.parentElement) observer.observe(slot.parentElement);
    if (watchBar || measure) for (const el of slot.parentElement?.children ?? []) if (el !== slot) observer.observe(el);
    let frame = 0;
    const recheck = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(check);
    };
    pane?.addEventListener("pointerleave", recheck);
    pane?.addEventListener("focusout", recheck);
    return () => {
      observer.disconnect();
      pane?.removeEventListener("pointerleave", recheck);
      pane?.removeEventListener("focusout", recheck);
      cancelAnimationFrame(frame);
    };
  }, [slot, held, reserve, measure, watchBar, news]);

  const shown = room ? slot : null;
  return { slot: shown, extra: !!shown && spare, below: !shown || !ahead, newsRef };
}
