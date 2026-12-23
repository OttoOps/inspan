import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type FocusEvent, type KeyboardEvent, type RefObject } from "react";
import { Exits, useExit } from "../layout/Exits";
import { Icon } from "../layout/icons";
import { useRevealRouting } from "../panes/routingReveal";
import { useMouseMoved, useOutside, useStripExclusive } from "./popover";
import { memberFacts, routeHead, reserveNote, routeName, routeSummary, statusTip, type Routing } from "./routing";

export const QUEUE_HREF = "#queue";

const EDGE = 12;
const MIN_ROOM = 160;

export function useKeepInView(pop: RefObject<HTMLDivElement | null>): void {
  const refit = useRef<() => void>(() => {});
  useLayoutEffect(() => refit.current());
  useLayoutEffect(() => {
    const el = pop.current;
    if (!el) return;
    const fit = () => {
      el.style.setProperty("--shift", "0px");
      el.style.setProperty("--raise", "0px");
      el.style.setProperty("--from-x", "0px");
      const box = el.getBoundingClientRect();
      const over = Math.max(box.right, box.left + el.offsetWidth) - (document.documentElement.clientWidth - EDGE);
      if (over > 0) el.style.setProperty("--shift", `${Math.ceil(over)}px`);
      const below = window.innerHeight - box.top - EDGE;
      const want = Math.min(el.scrollHeight, MIN_ROOM, window.innerHeight - 2 * EDGE);
      const anchor = el.parentElement?.querySelector("button")?.getBoundingClientRect();
      const lift = Math.max(0, Math.min(want - below, box.top - Math.max(EDGE, (anchor?.bottom ?? 0) + 4)));
      if (anchor) el.style.setProperty("--from-x", `${Math.round(anchor.left + anchor.width / 2 - box.left + Math.max(0, over))}px`);
      if (lift > 0) el.style.setProperty("--raise", `${Math.ceil(lift)}px`);
      el.style.setProperty("--room", `${Math.max(0, Math.floor(below + lift))}px`);
    };
    refit.current = fit;
    fit();
    window.addEventListener("resize", fit);
    const host = el.closest(".tele") ?? document.body;
    const strip = new ResizeObserver(fit);
    strip.observe(host);
    const moved = new MutationObserver(fit);
    moved.observe(host, { childList: true, subtree: true, characterData: true });
    return () => {
      window.removeEventListener("resize", fit);
      strip.disconnect();
      moved.disconnect();
    };
  }, [pop]);
}

export function RoutePopover({ routing, id, onGo }: { routing: Routing; id: string; onGo?: () => void }) {
  const pop = useRef<HTMLDivElement>(null);
  const exit = useExit(pop);
  const revealRouting = useRevealRouting();
  useKeepInView(pop);
  return (
    <div className="pop route-pop" id={id} ref={pop} role="group" aria-label="Launch routing" {...exit}>
      <p>{routeHead(routing)}</p>
      {routing.members.map((m) => {
        const { line, why } = memberFacts(routing, m);
        return (
          <div className="rrow" key={m.instanceId}>
            <span className="rdot" data-status={m.status} title={statusTip(m)} aria-hidden="true" />
            <span>{line}</span>
            {why ? <span className="why">{why}</span> : null}
          </div>
        );
      })}
      {routing.error ? <p className="why">{routing.error}</p> : null}
      {routing.runningError ? <p className="why">Running threads unknown: {routing.runningError}</p> : null}
      <a
        className="pop-link"
        href={QUEUE_HREF}
        onClick={(e) => {
          if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
          e.preventDefault();
          onGo?.();
          revealRouting();
        }}
      >
        Launch routing panel in Queue
      </a>
    </div>
  );
}

export function RouteIndicator({ routing }: { routing: Routing }) {
  const [open, setOpen] = useState(false);
  const [pinned, setPinned] = useState(false);
  const wrap = useRef<HTMLSpanElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const quiet = useRef(false);
  const moved = useMouseMoved();
  const slidUnder = useRef(false);
  const id = useId();
  const top = routing.members[0];
  const note = top ? reserveNote(top) : "";

  const close = useCallback((focus: boolean) => {
    setPinned(false);
    setOpen(false);
    if (focus && btn.current && document.activeElement !== btn.current) {
      quiet.current = true;
      btn.current.focus();
      quiet.current = false;
    }
  }, []);

  useOutside(open, wrap, () => close(false));
  useStripExclusive(open, () => close(!!wrap.current?.contains(document.activeElement)));

  useEffect(() => {
    if (!open) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      close(false);
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [open, close]);

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || !open) return;
    e.preventDefault();
    e.stopPropagation();
    close(true);
  };

  const onBlur = (e: FocusEvent) => {
    if (pinned || (e.relatedTarget instanceof Node && wrap.current?.contains(e.relatedTarget))) return;
    setOpen(false);
  };

  const toggle = () => {
    slidUnder.current = false;
    const next = !pinned;
    setPinned(next);
    setOpen(next);
  };

  return (
    <span
      className="route"
      ref={wrap}
      data-open={open ? "" : undefined}
      onMouseEnter={(e) => {
        slidUnder.current = !moved(e);
        if (!slidUnder.current) setOpen(true);
      }}
      onMouseMove={(e) => {
        if (!slidUnder.current || !moved(e)) return;
        slidUnder.current = false;
        setOpen(true);
      }}
      onMouseLeave={() => {
        slidUnder.current = false;
        if (!pinned) setOpen(false);
      }}
      onKeyDown={onKeyDown}
      onBlur={onBlur}
    >
      <button
        ref={btn}
        type="button"
        className="t-btn route-btn"
        aria-label={routeSummary(routing)}
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        data-pinned={pinned ? "" : undefined}
        onFocus={() => {
          if (!quiet.current) setOpen(true);
        }}
        onClick={toggle}
      >
        {top ? (
          <span className="rm">
            <span className="rdot" data-status={top.status} title={statusTip(top)} aria-hidden="true" />
            <span className="route-label">{routeName(routing, top, true)}</span>
            {note ? <span className="route-note">{` · ${note}`}</span> : null}
          </span>
        ) : (
          <span className="rm">
            <span className="rdot" data-status="unknown" aria-hidden="true" />
            <span className="route-label">routing unknown</span>
          </span>
        )}
        <Icon name="chevron" small />
      </button>
      <Exits>{open ? <RoutePopover key="route" routing={routing} id={id} onGo={() => close(false)} /> : null}</Exits>
    </span>
  );
}
