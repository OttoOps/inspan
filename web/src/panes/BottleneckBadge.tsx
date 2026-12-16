import { useEffect, useLayoutEffect, useRef, useState, type FocusEvent, type KeyboardEvent, type MouseEvent, type PointerEvent, type SyntheticEvent } from "react";
import { createPortal } from "react-dom";
import { dockSpan, offDock, watchClips } from "../layout/dock";
import { Icon } from "../layout/icons";
import { useMenuDismiss } from "../shell/RowMenu";

const TIP_GAP = 4;
const EDGE = 8;
const LEAVE_MS = 150;
const SCROLL_STEP = 40;

export function focusVisible(el: HTMLElement): boolean {
  try {
    return el.matches(":focus-visible");
  } catch {
    return true;
  }
}

export function tapped(e: MouseEvent<HTMLElement>, lastDown: string | null): boolean {
  if (e.detail === 0) return false;
  const kind = (e.nativeEvent as Partial<globalThis.PointerEvent>).pointerType;
  return kind ? kind === "touch" : lastDown === "touch";
}

const stop = (e: SyntheticEvent) => e.stopPropagation();

export interface BottleneckBadgeProps {
  who: string;
  text: string;
  issue?: string | null;
  onInspect?: ((from: HTMLElement) => void) | null;
}

export function BottleneckBadge({ who, text, issue = null, onInspect = null }: BottleneckBadgeProps) {
  const btn = useRef<HTMLButtonElement>(null);
  const tip = useRef<HTMLSpanElement>(null);
  const lastDown = useRef<string | null>(null);
  const leaveTimer = useRef<number | undefined>(undefined);
  const over = useRef(false);
  const overTip = useRef(false);
  const [hover, setHover] = useState(false);
  const [focused, setFocused] = useState(false);
  const [pinned, setPinned] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const open = (hover || focused || pinned) && !dismissed;

  useEffect(() => () => window.clearTimeout(leaveTimer.current), []);

  useEffect(() => {
    if (!hover && !focused && !pinned) setDismissed(false);
  }, [hover, focused, pinned]);

  const place = (): boolean => {
    const el = tip.current;
    const b = btn.current?.getBoundingClientRect();
    if (!el || !b) return false;
    const body = btn.current?.closest(".pane-body")?.getBoundingClientRect();
    if (body && (b.bottom <= body.top || b.top >= body.bottom)) return false;
    const dock = dockSpan(btn.current);
    if (offDock(b, dock)) return false;
    const anchor = Math.min(b.right, dock.right);
    el.style.maxHeight = "";
    const { width, height } = el.getBoundingClientRect();
    const below = window.innerHeight - EDGE - (b.bottom + TIP_GAP);
    const above = b.top - TIP_GAP - EDGE;
    const down = height <= below || (height > above && below >= above);
    const room = Math.max(down ? below : above, 0);
    if (height > room) el.style.maxHeight = `${room}px`;
    const h = Math.min(height, room);
    el.style.left = `${Math.max(EDGE, Math.min(anchor - width, window.innerWidth - width - EDGE))}px`;
    el.style.top = `${down ? b.bottom + TIP_GAP : b.top - TIP_GAP - h}px`;
    return true;
  };

  useLayoutEffect(() => {
    if (!open) return;
    const move = (e?: Event) => {
      const el = tip.current;
      if (!el || (e && e.target instanceof Node && el.contains(e.target))) return;
      el.hidden = false;
      el.hidden = !place();
    };
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape" || tip.current?.hidden) return;
      if (e.target === btn.current) e.stopPropagation();
      setPinned(false);
      setDismissed(true);
    };
    move();
    const sized = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => move());
    if (sized) watchClips(sized, btn.current);
    if (btn.current) sized?.observe(btn.current);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("scroll", move, true);
    window.addEventListener("resize", move);
    return () => {
      sized?.disconnect();
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("scroll", move, true);
      window.removeEventListener("resize", move);
      if (!overTip.current) return;
      overTip.current = false;
      over.current = false;
      window.clearTimeout(leaveTimer.current);
      setHover(false);
    };
  }, [open, text, issue]);

  useMenuDismiss(
    pinned,
    (t) => t instanceof Node && (!!btn.current?.contains(t) || !!tip.current?.contains(t)),
    () => setPinned(false),
    () => {},
  );

  const enter = (e: PointerEvent<HTMLElement>) => {
    if (e.pointerType === "touch") return;
    window.clearTimeout(leaveTimer.current);
    if (!over.current) setDismissed(false);
    over.current = true;
    setHover(true);
  };
  const leave = () => {
    over.current = false;
    window.clearTimeout(leaveTimer.current);
    leaveTimer.current = window.setTimeout(() => setHover(false), LEAVE_MS);
  };

  const click = (e: MouseEvent<HTMLButtonElement>) => {
    const el = btn.current;
    const touch = tapped(e, lastDown.current);
    lastDown.current = null;
    if (!el) return;
    if (onInspect && (!touch || pinned)) {
      setPinned(false);
      onInspect(el);
      return;
    }
    if (pinned) {
      setPinned(false);
      setDismissed(true);
    } else {
      setDismissed(false);
      setPinned(true);
    }
  };

  const keys = (e: KeyboardEvent<HTMLButtonElement>) => {
    const el = tip.current;
    if (!open || !el || el.scrollHeight <= el.clientHeight) return;
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    el.scrollTop += e.key === "ArrowDown" ? SCROLL_STEP : -SCROLL_STEP;
  };

  const action = onInspect && issue ? `Inspect ${issue}. ` : "";
  const hint = onInspect && issue ? `Opens ${issue} in the inspector.` : "";

  return (
    <span className="nc-bn-slot">
      <button
        ref={btn}
        type="button"
        className="nc-bn"
        aria-label={`${action}${who} is the top bottleneck: ${text}`}
        data-open={open ? "" : undefined}
        onPointerDown={(e) => (lastDown.current = e.pointerType)}
        onPointerCancel={() => (lastDown.current = null)}
        onPointerEnter={enter}
        onPointerLeave={leave}
        onFocus={(e: FocusEvent<HTMLButtonElement>) => {
          const shown = focusVisible(e.currentTarget);
          if (shown) setDismissed(false);
          setFocused(shown);
        }}
        onBlur={() => setFocused(false)}
        onKeyDown={keys}
        onClick={click}
      >
        <span className="nc-bn-chip">
          <Icon name="blocker" small />
          <span className="nc-bn-text">Top bottleneck</span>
        </span>
      </button>
      {open
        ? createPortal(
            <span
              ref={tip}
              role="tooltip"
              className="nc-bn-tip"
              aria-hidden="true"
              onPointerEnter={(e) => {
                if (e.pointerType !== "touch") overTip.current = true;
                enter(e);
              }}
              onPointerLeave={() => {
                overTip.current = false;
                leave();
              }}
              onPointerDown={stop}
              onClick={stop}
              onContextMenu={stop}
            >
              <span className="nc-bn-chain">{text}</span>
              {hint ? <span className="nc-bn-hint">{hint}</span> : null}
            </span>,
            document.body,
          )
        : null}
    </span>
  );
}
