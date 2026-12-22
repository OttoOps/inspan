import { useEffect, useId, useRef, useState, type FocusEvent, type PointerEvent } from "react";
import { LEAVING, useLeaving } from "../layout/leaving";
import { useBoard } from "../store/react";
import { escapeCloses, useOutside, useStripExclusive } from "./popover";

export const VERSION_HOVER_MS = 2000;

export function BrandMark() {
  return (
    <span className="brand-mark" aria-hidden="true">
      <svg viewBox="0 0 16 16" focusable="false">
        <path d="M2 5h12M2 11h12M5 2v12" />
        <path className="brand-sig" d="M11 5v6" />
      </svg>
    </span>
  );
}

function versionLine(version: string | undefined, offline: boolean): string {
  if (!version) return "The running version is not known yet.";
  return offline ? `Last seen running Inspan ${version}` : `Running Inspan ${version}`;
}

export function useVersionLine(): string {
  const version = useBoard((s) => s.board?.service?.version);
  const offline = useBoard((s) => s.connection === "offline");
  return versionLine(version, offline);
}

export function BrandVersion() {
  const line = useVersionLine();
  const [shown, setShown] = useState<"tip" | "pop" | null>(null);
  const wrap = useRef<HTMLSpanElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const timer = useRef<number | undefined>(undefined);
  const id = useId();
  const tip = shown === "tip";
  const pop = shown === "pop";
  const close = () => setShown(null);
  const box = useRef<HTMLSpanElement>(null);
  const leaving = useLeaving(!!shown, box);
  const [kind, setKind] = useState(shown);
  if (shown && shown !== kind) setKind(shown);

  useEffect(() => () => window.clearTimeout(timer.current), []);
  useOutside(pop, wrap, close);
  useStripExclusive(pop, close);

  useEffect(() => {
    if (!tip) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      setShown(null);
      if (e.target instanceof Node && wrap.current?.contains(e.target)) e.stopPropagation();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [tip]);

  const enter = (e: PointerEvent) => {
    if (e.pointerType === "touch") return;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setShown((was) => was ?? "tip"), VERSION_HOVER_MS);
  };
  const leave = () => {
    window.clearTimeout(timer.current);
    setShown((was) => (was === "tip" ? null : was));
  };
  const toggle = () => {
    window.clearTimeout(timer.current);
    setShown(pop ? null : "pop");
    btn.current?.focus();
  };
  const blur = (e: FocusEvent) => {
    if (pop && e.relatedTarget instanceof Node && !wrap.current?.contains(e.relatedTarget)) close();
  };

  return (
    <span
      className="ver"
      ref={wrap}
      onPointerEnter={enter}
      onPointerLeave={leave}
      onBlur={blur}
      onKeyDown={
        pop
          ? escapeCloses(() => {
              close();
              btn.current?.focus();
            })
          : undefined
      }
    >
      <button ref={btn} type="button" className="ver-btn" aria-label="Inspan version" aria-describedby={id} aria-expanded={pop} aria-controls={id} onClick={toggle} />
      <span ref={box} id={id} className="pop ver-pop" role="tooltip" data-tip={kind === "tip" ? "" : undefined} tabIndex={-1} hidden={!shown && !leaving} {...(leaving ? LEAVING : null)}>
        {line}
      </span>
    </span>
  );
}
