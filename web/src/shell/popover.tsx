import { useEffect, useRef, useState, type KeyboardEvent, type RefObject } from "react";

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

export function escapeCloses(close: () => void) {
  return (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    close();
  };
}

export function CopyButton({ text, label, source }: { text: string; label: string; source: RefObject<HTMLElement | null> }) {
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
    <button type="button" className="pbtn" aria-label={said === label ? `${label}: ${text}` : said} onClick={() => void copy()}>
      {said}
    </button>
  );
}
