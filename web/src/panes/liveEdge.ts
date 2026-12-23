import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useReducer,
  useRef,
  useState,
  type CSSProperties,
  type FocusEvent,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent,
} from "react";
import { useDeadline } from "./hooks";

const EDGE = 2;

export const GONE_MS = 4000;
export const IDLE_MS = 1000;
export const TOUCH_MS = 5000;
export const GUARD_MS = 400;
export const MOVE_MS = 200;

const POPUP = 'dialog, [role="dialog"], [role="menu"]';
const OVERLAY = ".done-dock";

export const HOLD_FREE = "data-hold-free";

const free = (t: EventTarget | null) => t instanceof Element && t.hasAttribute(HOLD_FREE);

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

const tabHidden = () => document.visibilityState === "hidden";

let lastPointer = "";
const notePointer = (e: globalThis.PointerEvent) => {
  lastPointer = e.pointerType;
};
if (typeof document !== "undefined") {
  document.addEventListener("pointerdown", notePointer, { capture: true, passive: true });
  document.addEventListener("pointermove", notePointer, { capture: true, passive: true });
}
export const hovered = (el: Element) => lastPointer !== "touch" && el.matches(":hover");

function watchAway(away: () => void, back: () => void): () => void {
  const vis = () => (tabHidden() ? away() : back());
  window.addEventListener("blur", away);
  window.addEventListener("focus", back);
  document.addEventListener("visibilitychange", vis);
  return () => {
    window.removeEventListener("blur", away);
    window.removeEventListener("focus", back);
    document.removeEventListener("visibilitychange", vis);
  };
}

function useAway(): boolean {
  const [away, setAway] = useState(() => tabHidden() || !document.hasFocus());
  useEffect(
    () =>
      watchAway(
        () => setAway(true),
        () => setAway(tabHidden() || !document.hasFocus()),
      ),
    [],
  );
  return away;
}

function useHover(inside: (t: EventTarget | null) => boolean): [boolean, (v: boolean) => void, (e: PointerEvent<HTMLElement>) => void, () => void] {
  const [pointer, setPointer] = useState(false);
  const pointing = useRef(false);
  const dropped = useRef(false);
  const away = useRef(false);
  const stop = useRef<(() => void) | null>(null);
  useEffect(() => () => stop.current?.(), []);
  const set = useCallback((v: boolean) => {
    stop.current?.();
    dropped.current = false;
    pointing.current = v;
    setPointer(v);
  }, []);
  useEffect(() => {
    const move = (e: globalThis.PointerEvent) => {
      if (dropped.current && e.pointerType !== "touch" && inside(e.target)) set(true);
    };
    document.addEventListener("pointermove", move, { passive: true });
    away.current = tabHidden() || !document.hasFocus();
    const unwatch = watchAway(
      () => {
        away.current = true;
        if (!pointing.current) return;
        set(false);
        dropped.current = true;
      },
      () => {
        away.current = tabHidden() || !document.hasFocus();
      },
    );
    return () => {
      document.removeEventListener("pointermove", move);
      unwatch();
    };
  }, [inside, set]);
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
  const enter = useCallback(() => {
    if (!away.current) return set(true);
    stop.current?.();
    dropped.current = true;
  }, [set]);
  return [pointer, set, leave, enter];
}

function clipped(el: HTMLElement): boolean {
  const top = el.getBoundingClientRect().top;
  for (let p = el.parentElement; p; p = p.parentElement) {
    if (p.scrollTop > 0 && top < p.getBoundingClientRect().top - EDGE) return true;
  }
  return false;
}

export function useInUse(frameOf: () => HTMLElement | null): boolean {
  const [frame, setFrame] = useState<HTMLElement | null>(null);
  const inside = useCallback((t: EventTarget | null) => t instanceof Node && !!frame?.contains(t), [frame]);
  const [pointer, setPointer, leave, enter] = useHover(inside);
  const away = useAway();
  const [focus, setFocus] = useState(false);
  useLayoutEffect(() => {
    setFrame(frameOf());
    if (!focus || frame?.contains(document.activeElement)) return;
    const t = window.setTimeout(() => setFocus(!!frame?.contains(document.activeElement)), 0);
    return () => window.clearTimeout(t);
  });
  useEffect(() => {
    if (!frame) return;
    const exit = (e: globalThis.PointerEvent) => leave(e as unknown as PointerEvent<HTMLElement>);
    const into = () => setFocus(true);
    const out = (e: globalThis.FocusEvent) => {
      if (!(e.relatedTarget instanceof Node && frame.contains(e.relatedTarget))) setFocus(false);
    };
    frame.addEventListener("pointerenter", enter);
    frame.addEventListener("pointerleave", exit);
    frame.addEventListener("focusin", into);
    frame.addEventListener("focusout", out);
    if (hovered(frame)) enter();
    setFocus(frame.contains(document.activeElement));
    return () => {
      frame.removeEventListener("pointerenter", enter);
      frame.removeEventListener("pointerleave", exit);
      frame.removeEventListener("focusin", into);
      frame.removeEventListener("focusout", out);
      setPointer(false);
      setFocus(false);
    };
  }, [frame, enter, leave, setPointer]);
  return pointer || (focus && !away);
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
  const within = useCallback((t: EventTarget | null) => t instanceof Node && !!node.current?.contains(t), []);
  const [pointer, setPointer, leave, enter] = useHover(within);
  const away = useAway();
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

  useEffect(() => {
    if (atTop || !node.current || node.current.scrollTop > EDGE) return;
    const settle = window.setTimeout(() => {
      const el = node.current;
      if (!el || el.scrollTop > EDGE) return;
      setPast(clipped(el));
      setAtTop(true);
    }, MOVE_MS);
    return () => window.clearTimeout(settle);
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
    live: atTop && !past && !pointer && !(focus && !away && !!node.current?.contains(document.activeElement)),
    ref,
    el: () => node.current,
    props: {
      onPointerEnter: enter,
      onPointerLeave: leave,
      onFocus: () => setFocus(true),
      onBlur: (e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setFocus(false);
      },
    },
    toTop,
  };
}

export interface Pin {
  open: boolean;
  h: number;
  lines: number;
}

export interface HeldHeights {
  pin: (key: string, open: boolean) => Pin | undefined;
  free: (e: ReactMouseEvent<HTMLElement>) => void;
  reveal: (e: FocusEvent<HTMLElement>) => void;
}

const same = (key: string) => key;

export function pinStyle(p: Pin | undefined): CSSProperties | undefined {
  return p ? ({ height: p.h, "--pin-lines": p.lines } as CSSProperties) : undefined;
}

function measure(r: HTMLElement, title: string): Pin | null {
  const h = r.getBoundingClientRect().height;
  if (!h) return null;
  const t = r.querySelector<HTMLElement>(title);
  const lh = t ? parseFloat(getComputedStyle(t).lineHeight) : NaN;
  const lines = t && lh > 0 ? Math.max(1, Math.round(t.getBoundingClientRect().height / lh)) : 2;
  const open = r.hasAttribute("data-open");
  const story = r.querySelector<HTMLElement>(":scope > .story");
  const expanded = open ? story?.querySelector(".story-facts")?.getBoundingClientRect().height : 0;
  return { open, h: h + (expanded ?? 0) - (story?.getBoundingClientRect().height ?? 0), lines };
}

export function useHeldHeights(held: boolean, list: () => HTMLElement | null, row: string, title: string, id: (key: string) => string = same): HeldHeights {
  const pins = useRef(new Map<string, Pin>());
  const loose = useRef(new Map<string, Pin>());
  const settle = useRef(0);
  const width = useRef(0);
  const watched = useRef<HTMLElement | null>(null);
  const ro = useRef<ResizeObserver | null>(null);
  const show = useRef<Element | null>(null);
  const [, bump] = useReducer((x: number) => x + 1, 0);
  const on = useRef(held);
  on.current = held;
  if (!held) {
    pins.current.clear();
    loose.current.clear();
  }

  useEffect(
    () => () => {
      ro.current?.disconnect();
      watched.current = null;
      window.clearTimeout(settle.current);
    },
    [],
  );

  const keyOf = (t: EventTarget | null) => {
    const r = t instanceof Element ? t.closest<HTMLElement>(row) : null;
    const k = r?.dataset.key;
    return r && k ? { r, k: id(k) } : null;
  };

  const cut = (t: EventTarget | null) => {
    const at = keyOf(t);
    if (!at || !pins.current.has(at.k) || !at.r.hasAttribute("data-pinned") || !(t instanceof Element)) return null;
    const box = at.r.getBoundingClientRect();
    const c = t.getBoundingClientRect();
    return c.bottom > box.bottom + 0.5 || c.top < box.top - 0.5 ? at.k : null;
  };

  useLayoutEffect(() => {
    const el = list();
    if (el !== watched.current) {
      ro.current?.disconnect();
      watched.current = el;
      width.current = el?.offsetWidth ?? 0;
      if (el) {
        ro.current ??= new ResizeObserver(() => {
          const w = watched.current?.offsetWidth ?? 0;
          if (w === width.current) return;
          width.current = w;
          if (!pins.current.size) return;
          pins.current.clear();
          bump();
        });
        ro.current.observe(el, { box: "border-box" });
      }
    }
    const a = document.activeElement;
    if (a && a === show.current) a.scrollIntoView({ block: "nearest", inline: "nearest" });
    show.current = null;
    if (!held || !el) return;
    for (const r of el.querySelectorAll<HTMLElement>(row)) {
      const k = id(r.dataset.key ?? "");
      if (!k || (pins.current.get(k)?.open === r.hasAttribute("data-open") && !loose.current.has(k))) continue;
      const p = measure(r, title);
      if (p) pins.current.set(k, p);
      loose.current.delete(k);
    }
    const k = a && el.contains(a) ? cut(a) : null;
    if (!k) return;
    pins.current.delete(k);
    show.current = a;
    bump();
  });

  const free = (e: ReactMouseEvent<HTMLElement>) => {
    const at = keyOf(e.target);
    const p = at && pins.current.get(at.k);
    if (!at || !p) return;
    pins.current.delete(at.k);
    loose.current.set(at.k, p);
    window.clearTimeout(settle.current);
    settle.current = window.setTimeout(() => {
      if (on.current) for (const [k, was] of loose.current) pins.current.set(k, was);
      loose.current.clear();
    }, 0);
  };

  const reveal = (e: FocusEvent<HTMLElement>) => {
    const k = cut(e.target);
    if (!k) return;
    pins.current.delete(k);
    show.current = e.target;
    bump();
  };

  const pin = (key: string, open: boolean) => {
    const p = held ? pins.current.get(id(key)) : undefined;
    return p?.open === open ? p : undefined;
  };
  return { pin, free, reveal };
}

interface HoldArea<E extends HTMLElement> {
  ref: (el: E | null) => void;
  onPointerEnter: (e: PointerEvent<E>) => void;
  onPointerLeave: (e: PointerEvent<E>) => void;
  onPointerDown: (e: PointerEvent<E>) => void;
  onPointerOver: (e: PointerEvent<E>) => void;
}

export interface PaneHold<P extends HTMLElement, L extends HTMLElement, S extends HTMLElement = HTMLDivElement> {
  held: boolean;
  place: (el: HTMLElement | null | undefined, opts?: FocusOptions) => void;
  list: Pick<LiveEdge<L>, "ref" | "el" | "toTop">;
  body: HoldArea<P>;
  also: HoldArea<S>;
  frame: (el: HTMLElement | null) => void;
}

const popup = (t: EventTarget | null) => t instanceof Element && !!t.closest(POPUP);

export function usePaneHold<P extends HTMLElement, L extends HTMLElement, S extends HTMLElement = HTMLDivElement>(busy: boolean, shown = true): PaneHold<P, L, S> {
  const edge = useLiveEdge<L>();
  const node = useRef<P | null>(null);
  const alsoNode = useRef<S | null>(null);
  const onAlso = useRef(false);
  const seen = useRef<Event | null>(null);
  const pointed = useRef(false);
  const keys = useRef(0);
  const loose = useRef<Element | null>(null);
  const within = useCallback((t: EventTarget | null) => t instanceof Node && (!!node.current?.contains(t) || !!alsoNode.current?.contains(t)), []);
  const inside = useCallback((t: EventTarget | null) => within(t) && !free(t) && t !== loose.current, [within]);
  const frameNode = useRef<HTMLElement | null>(null);
  const over = useCallback((t: EventTarget | null) => within(t) || (t instanceof Node && !!frameNode.current?.contains(t)), [within]);
  const [pointer, setPointer, leave, hover] = useHover(over);
  const away = useAway();
  const [focus, setFocus] = useState(false);
  const [touchUntil, setTouchUntil] = useState(0);
  const [hidden, setHidden] = useState(tabHidden);
  const [, bump] = useReducer((x: number) => x + 1, 0);
  const end = useRef(-Infinity);

  const touch = useCallback(() => setTouchUntil(Date.now() + TOUCH_MS), []);
  const recheck = useCallback(() => {
    const a = document.activeElement;
    setFocus((f) => inside(a) || (f && popup(a)));
  }, [inside]);

  useEffect(() => {
    const vis = () => setHidden(tabHidden());
    const into = (e: Event) => setFocus((f) => inside(e.target) || (f && popup(e.target)));
    const out = (e: Event) => {
      if ((e as globalThis.FocusEvent).relatedTarget === null) window.setTimeout(recheck, 0);
    };
    const scroll = (e: Event) => {
      const t = e.target;
      const el = node.current;
      if (t instanceof Element && t.hasAttribute("data-navigate-scroll")) return;
      if (el && t instanceof Node && (el.contains(t) || t.contains(el))) touch();
    };
    const press = (e: Event) => {
      const at = keys.current;
      window.setTimeout(() => {
        if (!e.defaultPrevented && at === keys.current) pointed.current = true;
      }, 0);
    };
    const key = () => {
      keys.current += 1;
      pointed.current = false;
      if (!loose.current) return;
      loose.current = null;
      recheck();
    };
    document.addEventListener("visibilitychange", vis);
    document.addEventListener("focusin", into);
    document.addEventListener("focusout", out);
    document.addEventListener("scroll", scroll, true);
    document.addEventListener("pointerdown", press, true);
    document.addEventListener("keydown", key, true);
    return () => {
      document.removeEventListener("visibilitychange", vis);
      document.removeEventListener("focusin", into);
      document.removeEventListener("focusout", out);
      document.removeEventListener("scroll", scroll, true);
      document.removeEventListener("pointerdown", press, true);
      document.removeEventListener("keydown", key, true);
    };
  }, [inside, recheck, touch]);

  const place = useCallback(
    (el: HTMLElement | null | undefined, opts?: FocusOptions) => {
      if (!el) return;
      loose.current = pointed.current ? el : null;
      el.focus(opts);
      recheck();
    },
    [recheck],
  );

  useLayoutEffect(() => {
    if (!focus) return;
    const a = document.activeElement;
    if (inside(a) || popup(a)) return;
    const t = window.setTimeout(recheck, 0);
    return () => window.clearTimeout(t);
  });

  const ref = useCallback(
    (el: P | null) => {
      node.current = el;
      if (el) {
        if (hovered(el)) hover();
        recheck();
        return;
      }
      setPointer(false);
      setFocus(false);
    },
    [hover, recheck, setPointer],
  );

  const alsoRef = useCallback((el: S | null) => {
    alsoNode.current = el;
    if (el || !onAlso.current) return;
    onAlso.current = false;
    setPointer(false);
  }, []);

  const enter = (over: boolean) => (e: PointerEvent<HTMLElement>) => {
    if (e.pointerType === "touch") return touch();
    onAlso.current = over;
    hover();
  };
  const exit = (e: PointerEvent<HTMLElement>) => {
    if (e.pointerType === "touch") return;
    if (!(e.relatedTarget instanceof Element && e.relatedTarget.closest(OVERLAY))) onAlso.current = false;
    leave(e);
  };
  const down = (e: PointerEvent<HTMLElement>) => {
    if (e.pointerType === "touch" || e.pointerType === "pen") touch();
  };

  const mark = (e: PointerEvent<HTMLElement>) => {
    seen.current = e.nativeEvent;
  };

  useEffect(() => {
    if (!pointer) return;
    const stray = (e: globalThis.PointerEvent) => {
      if (e.pointerType === "touch" || e === seen.current) return;
      if (e.target instanceof Element && e.target.closest(`${OVERLAY}, ${POPUP}`)) return;
      onAlso.current = false;
      setPointer(false);
    };
    document.addEventListener("pointerover", stray);
    return () => document.removeEventListener("pointerover", stray);
  }, [pointer, setPointer]);

  const now = Date.now();
  if (pointer || (focus && !away) || busy || !edge.live) end.current = Infinity;
  else if (end.current === Infinity) end.current = now;
  const until = Math.max(end.current, touchUntil) + IDLE_MS;
  const held = shown && !hidden && now < until;

  useDeadline(held ? until : Infinity, bump);

  return {
    held,
    place,
    list: { ref: edge.ref, el: edge.el, toTop: edge.toTop },
    body: { ref, onPointerEnter: enter(false), onPointerLeave: exit, onPointerDown: down, onPointerOver: mark },
    also: { ref: alsoRef, onPointerEnter: enter(true), onPointerLeave: exit, onPointerDown: down, onPointerOver: mark },
    frame: useCallback((el: HTMLElement | null) => {
      frameNode.current = el;
    }, []),
  };
}
