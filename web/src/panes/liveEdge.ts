import { useCallback, useEffect, useLayoutEffect, useRef, useState, type FocusEvent } from "react";

const EDGE = 2;

export const GONE_MS = 4000;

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
    onPointerLeave: () => void;
    onFocus: () => void;
    onBlur: (e: FocusEvent<T>) => void;
  };
  toTop: () => void;
}

export function useLiveEdge<T extends HTMLElement>(): LiveEdge<T> {
  const node = useRef<T | null>(null);
  const [pointer, setPointer] = useState(false);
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
      onPointerLeave: () => setPointer(false),
      onFocus: () => setFocus(true),
      onBlur: (e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setFocus(false);
      },
    },
    toTop,
  };
}
