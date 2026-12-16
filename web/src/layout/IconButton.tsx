import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ButtonHTMLAttributes, type FocusEvent, type FocusEventHandler, type PointerEvent, type ReactNode, type Ref } from "react";
import { Icon, type IconName } from "./icons";
import "./iconButton.css";

export interface IconButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "children" | "aria-label" | "type"> {
  icon: IconName;
  label: string;
  name?: string;
  keys?: string;
  small?: boolean;
  labelled?: boolean;
  ref?: Ref<HTMLButtonElement>;
}

export interface IconTarget<E extends HTMLElement> {
  ref: (el: E | null) => void;
  className: string;
  "aria-label": string;
  onFocus: (e: FocusEvent<E>) => void;
  onBlur: (e: FocusEvent<E>) => void;
  children: ReactNode;
}

export interface IconTipProps<E extends HTMLElement> {
  icon: IconName;
  label: string;
  name: string;
  tip: string;
  keys?: string;
  small?: boolean;
  labelled?: boolean;
  expanded?: boolean;
  className?: string;
  onFocus?: FocusEventHandler<E>;
  onBlur?: FocusEventHandler<E>;
  ref?: Ref<E>;
  render: (target: IconTarget<E>) => ReactNode;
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

const TIP_MAX = 320;
const TIP_EDGE = 4;

function clipX(el: HTMLElement): { left: number; right: number } {
  for (let node = el.parentElement; node; node = node.parentElement) {
    const { overflowX } = getComputedStyle(node);
    if (overflowX !== "visible" && overflowX !== "") return node.getBoundingClientRect();
  }
  return { left: 0, right: el.ownerDocument.documentElement.clientWidth || window.innerWidth };
}

function alignTip(wrap: HTMLElement) {
  const tip = wrap.querySelector<HTMLElement>(".icon-btn-tip");
  wrap.style.removeProperty("--tip-dx");
  wrap.style.removeProperty("--tip-max");
  if (!tip || !wrap.dataset.tip) return;
  const clip = clipX(wrap);
  wrap.style.setProperty("--tip-max", `${Math.max(Math.min(TIP_MAX, clip.right - clip.left - 2 * TIP_EDGE), 0)}px`);
  const box = tip.getBoundingClientRect();
  const over = box.right - (clip.right - TIP_EDGE);
  if (over > 0) wrap.style.setProperty("--tip-dx", `${-Math.min(over, Math.max(box.left - (clip.left + TIP_EDGE), 0))}px`);
}

const TIP_GAP = 4;

function tipRoom(el: HTMLElement): number {
  const tip = el.parentElement?.querySelector<HTMLElement>(".icon-btn-tip");
  return Math.max(TIP_ROOM, (tip?.offsetHeight ?? 0) + TIP_GAP);
}

function placeTip(el: HTMLElement): Place {
  const box = el.getBoundingClientRect();
  const clip = clipBox(el);
  if (box.height > 0 && (box.bottom <= clip.top || box.top >= clip.bottom)) return null;
  const need = tipRoom(el);
  const above = box.top - clip.top;
  const below = clip.bottom - box.bottom;
  if (above >= need) return "above";
  if (below >= need) return "below";
  return above > below ? "above" : "below";
}

export function IconTip<E extends HTMLElement>({ icon, label, name, tip, keys, small = false, labelled = false, expanded = false, className, onFocus, onBlur, ref, render }: IconTipProps<E>) {
  const button = useRef<E | null>(null);
  const wrap = useRef<HTMLSpanElement>(null);
  const setButton = useCallback(
    (el: E | null) => {
      button.current = el;
      if (typeof ref === "function") ref(el);
      else if (ref) ref.current = el;
    },
    [ref],
  );
  const hoverTimer = useRef<number | undefined>(undefined);
  const [inside, setInside] = useState(false);
  const [settled, setSettled] = useState(false);
  const [focused, setFocused] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const [place, setPlace] = useState<Place>(null);
  const open = ((inside && settled) || focused) && !dismissed && !expanded && !labelled;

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
      if (wrap.current) alignTip(wrap.current);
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

  useLayoutEffect(() => {
    const el = button.current;
    if (!wrap.current || !el || !place) return;
    alignTip(wrap.current);
    const next = placeTip(el);
    if (next !== place) setPlace(next);
  }, [place, tip, keys]);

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
    <span ref={wrap} className="icon-btn-wrap" data-tip={place ?? undefined} onPointerEnter={enter} onPointerLeave={leave}>
      {render({
        ref: setButton,
        className: ["icon-btn", labelled ? "icon-btn-labelled" : "", className ?? ""].filter(Boolean).join(" "),
        "aria-label": name,
        onFocus: (e: FocusEvent<E>) => {
          setFocused(focusVisible(e.currentTarget));
          onFocus?.(e);
        },
        onBlur: (e: FocusEvent<E>) => {
          setFocused(false);
          onBlur?.(e);
        },
        children: (
          <>
            <Icon name={icon} small={small} />
            <span className="icon-btn-text" aria-hidden="true">
              {label}
            </span>
          </>
        ),
      })}
      <span className="icon-btn-tip" aria-hidden="true" onPointerDown={(e) => e.preventDefault()} onMouseDown={(e) => e.preventDefault()} onClick={(e) => e.stopPropagation()}>
        {tip}
        {keys ? <kbd className="icon-btn-keys">{keys}</kbd> : null}
      </span>
    </span>
  );
}

export function IconButton({ icon, label, name, keys, small, labelled, className, onFocus, onBlur, ref, ...rest }: IconButtonProps) {
  const expanded = rest["aria-expanded"] === true || rest["aria-expanded"] === "true";
  return (
    <IconTip<HTMLButtonElement>
      icon={icon}
      label={label}
      name={name ?? label}
      tip={name ?? label}
      keys={keys}
      small={small}
      labelled={labelled}
      expanded={expanded}
      className={className}
      onFocus={onFocus}
      onBlur={onBlur}
      ref={ref}
      render={(target) => <button {...rest} {...target} type="button" />}
    />
  );
}
