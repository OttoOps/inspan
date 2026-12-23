import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type RefObject } from "react";

export function useOutside(open: boolean, inside: RefObject<HTMLElement | null>, onOutside: () => void): void {
  const latest = useRef(onOutside);
  latest.current = onOutside;
  useEffect(() => {
    if (!open) return;
    const down = (e: PointerEvent) => {
      if (e.target instanceof Node && inside.current?.contains(e.target)) return;
      latest.current();
    };
    document.addEventListener("pointerdown", down);
    return () => document.removeEventListener("pointerdown", down);
  }, [open, inside]);
}

export function useMouseMoved(): (e: { clientX: number; clientY: number }) => boolean {
  const last = useRef({ x: NaN, y: NaN });
  useEffect(() => {
    const move = (e: MouseEvent) => {
      last.current = { x: e.clientX, y: e.clientY };
    };
    document.addEventListener("mousemove", move);
    return () => document.removeEventListener("mousemove", move);
  }, []);
  return useCallback((e) => e.clientX !== last.current.x || e.clientY !== last.current.y, []);
}

const STRIP_POP = "inspan:strip-pop";

export function useStripExclusive(open: boolean, onOther: () => void): void {
  const latest = useRef(onOther);
  latest.current = onOther;
  const token = useRef({});
  useEffect(() => {
    if (!open) return;
    document.dispatchEvent(new CustomEvent(STRIP_POP, { detail: token.current }));
    const other = (e: Event) => {
      if ((e as CustomEvent).detail !== token.current) latest.current();
    };
    document.addEventListener(STRIP_POP, other);
    return () => document.removeEventListener(STRIP_POP, other);
  }, [open]);
}

export function escapeCloses(close: () => void) {
  return (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    close();
  };
}

export function CopyButton({ text, label, source, name }: { text: string; label: string; source: RefObject<HTMLElement | null>; name?: string }) {
  const [said, setSaid] = useState(label);
  useEffect(() => {
    if (said === label) return;
    const timer = setTimeout(() => setSaid(label), 2000);
    return () => clearTimeout(timer);
  }, [said, label]);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setSaid("Copied");
    } catch {
      const el = source.current;
      const sel = window.getSelection();
      if (el && sel) {
        const range = document.createRange();
        range.selectNodeContents(el);
        sel.removeAllRanges();
        sel.addRange(range);
      }
      setSaid("Press Ctrl+C to copy");
    }
  };
  return (
    <button type="button" className="pbtn" aria-label={said === label ? name ?? `${label}: ${text}` : said} onClick={() => void copy()}>
      {said}
    </button>
  );
}
