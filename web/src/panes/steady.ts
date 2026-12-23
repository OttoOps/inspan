import { useEffect, useRef, useSyncExternalStore } from "react";

const FOCUS_TARGETS = ".fq-row, .gnode, .xnode, .ql-item";
const PRESS_TARGETS = `${FOCUS_TARGETS}, .fq-ctl, .fq-limits summary, .fq-folded-bar button, .ql button`;

interface Hold {
  readonly el: Element | null;
  readonly press: boolean;
}

const FREE: Hold = { el: null, press: false };
const subs = new Set<() => void>();
let held: Hold = FREE;
let down: Element | null = null;
let timer: ReturnType<typeof setTimeout> | null = null;
let users = 0;

const targetOf = (el: EventTarget | null, sel = FOCUS_TARGETS) => (el instanceof Element ? el.closest(sel) : null);

function set(el: Element | null): void {
  const press = !!el && el === down;
  if (el === held.el && press === held.press) return;
  const was = held.el;
  held = el ? { el, press } : FREE;
  if (was !== null) for (const fn of subs) fn();
}

function sync(): void {
  timer = null;
  set(down ?? targetOf(document.activeElement));
}

function later(): void {
  if (timer === null) timer = setTimeout(sync, 0);
}

function press(e: PointerEvent): void {
  const t = targetOf(e.target, PRESS_TARGETS);
  if (!t) return;
  down = t;
  set(t);
}

function release(): void {
  if (!down) return;
  down = null;
  later();
}

function focus(e: FocusEvent): void {
  const t = targetOf(e.target);
  if (t) set(down ?? t);
  else later();
}

function listen(on: boolean): void {
  const doc = on ? document.addEventListener.bind(document) : document.removeEventListener.bind(document);
  const win = on ? window.addEventListener.bind(window) : window.removeEventListener.bind(window);
  doc("pointerdown", press, true);
  win("pointerup", release, true);
  win("pointercancel", release, true);
  doc("focusin", focus);
  doc("focusout", later);
}

function subscribe(fn: () => void): () => void {
  subs.add(fn);
  return () => subs.delete(fn);
}

function useHold(): Hold {
  useEffect(() => {
    if (users++ === 0) listen(true);
    return () => {
      if (--users > 0) return;
      listen(false);
      if (timer !== null) clearTimeout(timer);
      timer = null;
      down = null;
      held = FREE;
    };
  }, []);
  return useSyncExternalStore(subscribe, () => held);
}

export interface SteadyOpts {
  readonly ignore?: string;
  readonly press?: boolean;
}

export const PRESS_ONLY: SteadyOpts = { press: true };

export function useSteady<T>(value: T, opts: SteadyOpts = {}): T {
  const { el, press } = useHold();
  const shown = useRef(value);
  const hold = !!el && !(opts.ignore && el.closest(opts.ignore)) && (press || !opts.press);
  if (!hold) shown.current = value;
  return hold ? shown.current : value;
}
