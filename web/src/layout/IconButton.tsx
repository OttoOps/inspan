import { useEffect, useLayoutEffect, useRef, useState, type ButtonHTMLAttributes, type FocusEvent, type PointerEvent } from "react";
import { Icon, type IconName } from "./icons";
import "./iconButton.css";

export interface IconButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children" | "aria-label" | "type"> {
  icon: IconName;
  label: string;
  small?: boolean;
}

type Place = "above" | "below" | null;

const HOVER_MS = 300;
const TIP_ROOM = 32;

function labelsShown(el: HTMLElement): boolean {
  return el.ownerDocument.documentElement.getAttribute("data-labels") === "on";
}

function focusVisible(el: HTMLElement): boolean {
  try {
    return el.matches(":focus-visible");
  } catch {
    return true;
  }
}

function clipBox(el: HTMLElement): { top: number; bottom: number } {
  for (let node = el.parentElement; node; node = node.parentElement) {
    const { overflowY } = getComputedStyle(node);
    if (overflowY !== "visible" && overflowY !== "") return node.getBoundingClientRect();
  }
  return { top: 0, bottom: window.innerHeight };
}

function placeTip(el: HTMLElement): Place {
  const box = el.getBoundingClientRect();
  const clip = clipBox(el);
  if (box.height > 0 && (box.bottom <= clip.top || box.top >= clip.bottom)) return null;
  return box.top - clip.top < TIP_ROOM ? "below" : "above";
}

export function IconButton({ icon, label, small = false, className, onFocus, onBlur, ...rest }: IconButtonProps) {
  const button = useRef<HTMLButtonElement>(null);
  const hoverTimer = useRef<number | undefined>(undefined);
  const [inside, setInside] = useState(false);
  const [settled, setSettled] = useState(false);
  const [focused, setFocused] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const [place, setPlace] = useState<Place>(null);
  const open = ((inside && settled) || focused) && !dismissed;

  useEffect(() => () => window.clearTimeout(hoverTimer.current), []);

  useEffect(() => {
    if (!inside && !focused) setDismissed(false);
  }, [inside, focused]);

  useLayoutEffect(() => {
    const el = button.current;
    if (!open || !el) {
      setPlace(null);
      return;
    }
    let shown: Place = null;
    const measure = () => {
      shown = labelsShown(el) ? null : placeTip(el);
      setPlace(shown);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || shown === null) return;
      setDismissed(true);
      if (e.target === el) e.stopPropagation();
    };
    measure();
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("scroll", measure, true);
    window.addEventListener("resize", measure);
    const labels = new MutationObserver(measure);
    labels.observe(el.ownerDocument.documentElement, { attributes: true, attributeFilter: ["data-labels"] });
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("scroll", measure, true);
      window.removeEventListener("resize", measure);
      labels.disconnect();
    };
  }, [open]);

  const enter = (e: PointerEvent<HTMLSpanElement>) => {
    if (e.pointerType === "touch") return;
    setInside(true);
    window.clearTimeout(hoverTimer.current);
    hoverTimer.current = window.setTimeout(() => setSettled(true), HOVER_MS);
  };
  const leave = () => {
    window.clearTimeout(hoverTimer.current);
    setInside(false);
    setSettled(false);
  };

  return (
    <span className="icon-btn-wrap" data-tip={place ?? undefined} onPointerEnter={enter} onPointerLeave={leave}>
      <button
        {...rest}
        ref={button}
        type="button"
        className={className ? `icon-btn ${className}` : "icon-btn"}
        aria-label={label}
        onFocus={(e: FocusEvent<HTMLButtonElement>) => {
          setFocused(focusVisible(e.currentTarget));
          onFocus?.(e);
        }}
        onBlur={(e: FocusEvent<HTMLButtonElement>) => {
          setFocused(false);
          onBlur?.(e);
        }}
      >
        <Icon name={icon} small={small} />
        <span className="icon-btn-text" aria-hidden="true">
          {label}
        </span>
      </button>
      <span className="icon-btn-tip" aria-hidden="true">
        {label}
      </span>
    </span>
  );
}
