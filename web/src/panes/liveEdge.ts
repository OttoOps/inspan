import { useCallback, useEffect, useLayoutEffect, useReducer, useRef, useState, type FocusEvent, type PointerEvent, type RefObject } from "react";

const EDGE = 2;

export const GONE_MS = 4000;
export const IDLE_MS = 1000;
export const TOUCH_MS = 5000;
export const GUARD_MS = 400;
export const MOVE_MS = 200;

const POPUP = 'dialog, [role="dialog"], [role="menu"]';
const OVERLAY = ".done-dock";

function shownBox(el: HTMLElement): { left: number; right: number; top: number; bottom: number } {
  const r = el.getBoundingClientRect();
  const box = { left: r.left, right: r.right, top: r.top, bottom: r.bottom };
  for (let p = el.parentElement; p; p = p.parentElement) {
    if (getComputedStyle(p).overflow === "visible") continue;
    const c = p.getBoundingClientRect();
    box.left = Math.max(box.left, c.left);
    box.right = Math.min(box.right, c.right);
    box.top = Math.max(box.top, c.top);
    box.bottom = Math.min(box.bottom, c.bottom);
  }
  return box;
}

function useHover(): [boolean, (v: boolean) => void, (e: PointerEvent<HTMLElement>) => void] {
  const [pointer, setPointer] = useState(false);
  const stop = useRef<(() => void) | null>(null);
  useEffect(() => () => stop.current?.(), []);
  const set = useCallback((v: boolean) => {
    stop.current?.();
    setPointer(v);
  }, []);
  const leave = useCallback(
    (e: PointerEvent<HTMLElement>) => {
      const el = e.currentTarget;
      if (!(e.relatedTarget instanceof Element && e.relatedTarget.closest(OVERLAY))) return set(false);
      const move = (m: globalThis.PointerEvent) => {
        const r = shownBox(el);
        if (m.clientX >= r.left && m.clientX < r.right && m.clientY >= r.top && m.clientY < r.bottom) return;
        set(false);
      };
      const out = (o: globalThis.PointerEvent) => {
        if (o.relatedTarget === null) set(false);
      };
      stop.current?.();
      document.addEventListener("pointermove", move);
      document.addEventListener("pointerout", out);
      stop.current = () => {
        document.removeEventListener("pointermove", move);
        document.removeEventListener("pointerout", out);
        stop.current = null;
      };
    },
    [set],
  );
  return [pointer, set, leave];
}

function clipped(el: HTMLElement): boolean {
  const top = el.getBoundingClientRect().top;
  for (let p = el.parentElement; p; p = p.parentElement) {
    if (p.scrollTop > 0 && top < p.getBoundingClientRect().top - EDGE) return true;
  }
  return false;
}

export interface LiveEdge<T extends HTMLElement> {
  live: boolean;
  ref: (el: T | null) => void;
  el: () => T | null;
  props: {
    onPointerEnter: () => void;
    onPointerLeave: (e: PointerEvent<T>) => void;
    onFocus: () => void;
    onBlur: (e: FocusEvent<T>) => void;
  };
  toTop: () => void;
}

export function useLiveEdge<T extends HTMLElement>(): LiveEdge<T> {
  const node = useRef<T | null>(null);
  const [pointer, setPointer, leave] = useHover();
  const [focus, setFocus] = useState(false);
  const [atTop, setAtTop] = useState(true);
  const [past, setPast] = useState(false);

  useEffect(() => {
    const onScroll = (e: Event) => {
      const el = node.current;
      const t = e.target;
      if (!el || !(t instanceof Element)) return;
      if (t === el) setAtTop(el.scrollTop <= EDGE);
      else if (t.contains(el)) setPast(el.getBoundingClientRect().top < t.getBoundingClientRect().top - EDGE);
    };
    document.addEventListener("scroll", onScroll, true);
    return () => document.removeEventListener("scroll", onScroll, true);
  }, []);

  useLayoutEffect(() => {
    if (focus && !node.current?.contains(document.activeElement)) setFocus(false);
  });

  const ref = useCallback((el: T | null) => {
    node.current = el;
    if (el) {
      setAtTop(el.scrollTop <= EDGE);
      setPast(clipped(el));
      return;
    }
    setPointer(false);
    setFocus(false);
    setAtTop(true);
    setPast(false);
  }, []);

  const toTop = useCallback(() => {
    const el = node.current;
    if (el) el.scrollTop = 0;
    setAtTop(true);
    setPast(false);
  }, []);

  return {
    live: atTop && !past && !pointer && !(focus && !!node.current?.contains(document.activeElement)),
    ref,
    el: () => node.current,
    props: {
      onPointerEnter: () => setPointer(true),
      onPointerLeave: leave,
      onFocus: () => setFocus(true),
      onBlur: (e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setFocus(false);
      },
    },
    toTop,
  };
}

export interface PaneHold<P extends HTMLElement, L extends HTMLElement> {
  held: boolean;
  list: Pick<LiveEdge<L>, "ref" | "el" | "toTop">;
  body: {
    ref: (el: P | null) => void;
    onPointerEnter: (e: PointerEvent<P>) => void;
    onPointerLeave: (e: PointerEvent<P>) => void;
    onPointerDown: (e: PointerEvent<P>) => void;
  };
}

const popup = (t: EventTarget | null) => t instanceof Element && !!t.closest(POPUP);

export function usePaneHold<P extends HTMLElement, L extends HTMLElement>(busy: boolean, also?: RefObject<HTMLElement | null>): PaneHold<P, L> {
  const edge = useLiveEdge<L>();
  const node = useRef<P | null>(null);
  const [pointer, setPointer, leave] = useHover();
  const [focus, setFocus] = useState(false);
  const [touchUntil, setTouchUntil] = useState(0);
  const [hidden, setHidden] = useState(() => document.visibilityState === "hidden");
  const [wake, bump] = useReducer((x: number) => x + 1, 0);
  const end = useRef(-Infinity);

  const inside = useCallback(
    (t: EventTarget | null) => t instanceof Node && (!!node.current?.contains(t) || !!also?.current?.contains(t)),
    [also],
  );
  const touch = useCallback(() => setTouchUntil(Date.now() + TOUCH_MS), []);
  const recheck = useCallback(() => {
    const a = document.activeElement;
    setFocus((f) => inside(a) || (f && popup(a)));
  }, [inside]);

  useEffect(() => {
    const vis = () => setHidden(document.visibilityState === "hidden");
    const into = (e: Event) => setFocus((f) => inside(e.target) || (f && popup(e.target)));
    const out = (e: Event) => {
      if ((e as globalThis.FocusEvent).relatedTarget === null) window.setTimeout(recheck, 0);
    };
    const scroll = (e: Event) => {
      const t = e.target;
      const el = node.current;
      if (el && t instanceof Node && (el.contains(t) || t.contains(el))) touch();
    };
    document.addEventListener("visibilitychange", vis);
    document.addEventListener("focusin", into);
    document.addEventListener("focusout", out);
    document.addEventListener("scroll", scroll, true);
    return () => {
      document.removeEventListener("visibilitychange", vis);
      document.removeEventListener("focusin", into);
      document.removeEventListener("focusout", out);
      document.removeEventListener("scroll", scroll, true);
    };
  }, [inside, recheck, touch]);

  useLayoutEffect(() => {
    if (!focus) return;
    const a = document.activeElement;
    if (inside(a) || popup(a)) return;
    const t = window.setTimeout(recheck, 0);
    return () => window.clearTimeout(t);
  });

  const ref = useCallback((el: P | null) => {
    node.current = el;
    if (el) return;
    setPointer(false);
    setFocus(false);
  }, []);

  const now = Date.now();
  if (pointer || focus || busy || !edge.live) end.current = Infinity;
  else if (end.current === Infinity) end.current = now;
  const until = Math.max(end.current, touchUntil) + IDLE_MS;
  const held = !hidden && now < until;

  useEffect(() => {
    if (!held || until === Infinity) return;
    const t = window.setTimeout(bump, Math.max(0, until - Date.now()));
    return () => window.clearTimeout(t);
  }, [held, until, wake]);

  return {
    held,
    list: { ref: edge.ref, el: edge.el, toTop: edge.toTop },
    body: {
      ref,
      onPointerEnter: (e) => (e.pointerType === "touch" ? touch() : setPointer(true)),
      onPointerLeave: (e) => {
        if (e.pointerType !== "touch") leave(e);
      },
      onPointerDown: (e) => {
        if (e.pointerType === "touch" || e.pointerType === "pen") touch();
      },
    },
  };
}
