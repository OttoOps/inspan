import { useCallback, useId, useLayoutEffect, useRef, useState } from "react";
import type { ThemeLibrary, Undo } from "./library";

interface Change extends Undo {
  restores?: readonly unknown[];
}

interface Result<T> {
  text: string;
  fail: boolean;
  undo: T | null;
}

interface Shown<T> extends Result<T> {
  seq: number;
  row?: string;
  fileOnly?: boolean;
}

function available<T extends Change>(notice: Shown<T> | null): Shown<T> | null {
  const undo = notice?.undo;
  if (!notice || !undo || notice.fileOnly || undo.isCurrent?.() !== false) return notice;
  if (!undo.restore && !undo.restores?.length) return notice.fail ? { ...notice, undo: null } : null;
  const text = notice.fail ? notice.text : "The theme selection changed. You can still restore the previous file.";
  return { ...notice, text, fileOnly: true, undo: { ...undo, choice: null } };
}

export function useThemeNotice<T extends Change = Undo>(library: ThemeLibrary) {
  const [shown, setShown] = useState<Shown<T> | null>(null);
  const seq = useRef(0);
  useLayoutEffect(() => library.subscribe(() => setShown(available<T>)), [library]);
  const say = useCallback((result: Result<T>, row?: string) => {
    setShown(available({ ...result, row, seq: ++seq.current }));
  }, []);
  const clear = useCallback(() => setShown(null), []);
  return { notice: shown, say, clear };
}

interface Props<T> {
  notice: Shown<T>;
  busy: boolean;
  onUndo: (action: T) => void;
}

export function ThemeNotice<T>({ notice, busy, onUndo }: Props<T>) {
  const box = useRef<HTMLDivElement>(null);
  const id = useId();
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || el.closest("[hidden], details:not([open])")) return;
    const current = document.activeElement;
    if (current?.matches("input, select, textarea, [contenteditable]")) return;
    if (notice.row && current !== document.body && !el.closest("li")?.contains(current)) return;
    if (current === document.body) el.focus({ preventScroll: true });
    el.scrollIntoView?.({ block: "nearest" });
  }, [notice.seq, notice.row]);

  const { text, fail, seq, undo } = notice;
  return (
    <div className={`ti-status ti-feedback${fail ? " is-fail" : ""}`} ref={box} tabIndex={-1} role={fail ? "alert" : "status"}>
      <span id={id} key={seq}>{text}</span>
      {undo && (
        <button type="button" className="pbtn" aria-describedby={id} disabled={busy} onClick={() => onUndo(undo)}>
          {notice.fileOnly ? "Restore file" : "Undo"}
        </button>
      )}
    </div>
  );
}
