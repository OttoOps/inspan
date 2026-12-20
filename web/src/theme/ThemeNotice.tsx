import { useCallback, useId, useLayoutEffect, useRef, useState } from "react";
import type { ActiveTheme } from "../api/generated/ActiveTheme";
import type { ThemeChoice } from "../api/themes";
import type { ThemeLibrary, Undo } from "./library";
import { MODES } from "./picker";

interface Change {
  choice: ThemeChoice | null;
  restore?: unknown;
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
  active: ActiveTheme;
}

function superseded({ undo, active, fail }: Shown<Change>, now: ActiveTheme) {
  if (fail || !undo?.choice || undo.restore || undo.restores?.length) return false;
  const { choice } = undo;
  return MODES.some((m) => ("theme" in choice || m in choice) && active[m] !== now[m]);
}

export function useThemeNotice<T extends Change = Undo>(library: ThemeLibrary) {
  const [shown, setShown] = useState<Shown<T> | null>(null);
  const seq = useRef(0);
  useLayoutEffect(() => library.subscribe(() => {
    const { active } = library.snapshot();
    setShown((last) => last && superseded(last, active) ? null : last);
  }), [library]);
  const say = useCallback((result: Result<T>, row?: string) => {
    setShown({ ...result, row, active: library.snapshot().active, seq: ++seq.current });
  }, [library]);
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
    if (current === document.body) el.focus({ preventScroll: true });
    el.scrollIntoView?.({ block: "nearest" });
  }, [notice]);

  const { text, fail, seq, undo } = notice;
  return (
    <div className={`ti-status ti-feedback${fail ? " is-fail" : ""}`} ref={box} tabIndex={-1} role={fail ? "alert" : "status"}>
      <span id={id} key={seq}>{text}</span>
      {undo && (
        <button type="button" className="pbtn" aria-describedby={id} disabled={busy} onClick={() => onUndo(undo)}>
          Undo
        </button>
      )}
    </div>
  );
}
