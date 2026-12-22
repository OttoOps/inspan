import { useEffect, useLayoutEffect, useRef } from "react";
import { Exits, useExit } from "../layout/Exits";
import { Icon } from "../layout/icons";
import { IconButton } from "../layout/IconButton";
import { startsInView } from "../layout/rowNav";
import { useBoard, useBoardStore } from "../store/react";
import type { Notice } from "../store/store";
import "../panes/needs.css";
import "./toast.css";

function DoneToast({ notice, onDismiss, onActivity }: { notice: Notice; onDismiss: (btn: HTMLButtonElement, id: number, pointer: boolean) => void; onActivity?: () => void }) {
  const { id, text, seq } = notice;
  const lead = notice.lead && text.startsWith(notice.lead) ? notice.lead : text;
  const said = text.slice(lead.length).trim();
  const store = useBoardStore();
  const box = useRef<HTMLParagraphElement>(null);
  const exit = useExit(box);
  const hover = useRef(false);
  const focus = useRef(false);
  const hold = (h: boolean, f: boolean) => {
    const was = hover.current || focus.current;
    hover.current = h;
    focus.current = f;
    if (was !== (h || f)) store.holdNotice(id, h || f);
  };
  useEffect(() => () => store.holdNotice(id, false), [store, id]);
  return (
    <p
      ref={box}
      className="nc-alert nc-toast is-done"
      role="status"
      onPointerEnter={() => hold(true, focus.current)}
      onPointerLeave={() => hold(false, focus.current)}
      onFocus={() => hold(hover.current, true)}
      onBlur={(e) => hold(hover.current, e.currentTarget.contains(e.relatedTarget as Node | null))}
      {...exit}
    >
      <span className="nc-toast-main">
        <Icon name="clear" small />
        <span key={seq} className="nc-alert-text">
          {lead}
          {said ? (
            <>
              {" "}
              <span className="nc-toast-said">{said}</span>
            </>
          ) : null}
        </span>
      </span>
      <span className="nc-toast-acts">
        <a
          className="nc-toast-link"
          href="#activity"
          onClick={(e) => {
            if (!onActivity || e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
            e.preventDefault();
            onActivity();
          }}
        >
          Activity &amp; Settled
        </a>
        <IconButton icon="dismiss" small label="Dismiss this notice" className="nc-btn nc-quiet nc-ic" onClick={(e) => onDismiss(e.currentTarget, id, e.detail > 0)} />
      </span>
    </p>
  );
}

const BARS = ".app > .top, .app > .tele, .app > .auto-offer";
const TABS = ".phone-bar";
const TABS_GAP = 8;
const LINE = ".nc-clear";

const shown = (el: HTMLElement | null) => (el && (el.checkVisibility ? el.checkVisibility({ visibilityProperty: true }) : !el.closest("[hidden]")) ? el : null);

function tabsFloor(): number {
  const r = document.querySelector<HTMLElement>(TABS)?.getBoundingClientRect();
  return r?.height ? Math.round(r.top) - TABS_GAP : 0;
}

function lineFloor(dock: HTMLElement): number {
  const line = document.querySelector<HTMLElement>(LINE);
  const r = line?.getBoundingClientRect();
  const body = line?.closest<HTMLElement>(".pane-body")?.getBoundingClientRect();
  if (!r?.height || !body || r.bottom <= body.top + 1) return 0;
  const first = r.top < body.top - 1 ? (dock.firstElementChild as HTMLElement | null) : null;
  const whole = first ? dock.getBoundingClientRect().top + first.offsetTop + first.offsetHeight : 0;
  return Math.round(Math.max(r.bottom, whole));
}

export function DoneToasts({ onActivity }: { onActivity?: () => void }) {
  const store = useBoardStore();
  const done = useBoard((s) => s.notices).filter((n) => n.tone === "done");
  const dock = useRef<HTMLDivElement>(null);
  const showing = done.length > 0;
  const stack = done.map((n) => n.seq).join();
  const place = () => {
    const el = dock.current;
    if (!el) return;
    const bars = [...document.querySelectorAll<HTMLElement>(BARS)];
    const top = Math.max(0, ...bars.map((b) => Math.round(b.getBoundingClientRect().bottom)));
    el.style.setProperty("--done-dock-top", `${top}px`);
    const floor = Math.min(...[lineFloor(el), tabsFloor()].filter(Boolean));
    if (Number.isFinite(floor)) el.style.setProperty("--done-dock-floor", `${floor}px`);
    else el.style.removeProperty("--done-dock-floor");
    el.toggleAttribute("data-full", el.scrollHeight > el.clientHeight + 1);
  };
  const newest = useRef(0);
  useLayoutEffect(() => {
    place();
    const el = dock.current;
    const top = done[0]?.seq ?? 0;
    if (el && top > newest.current) {
      el.scrollTop = 0;
      const held = document.activeElement;
      if (held instanceof HTMLElement && el.contains(held)) held.scrollIntoView?.({ block: "nearest" });
    }
    newest.current = Math.max(newest.current, top);
  }, [stack]);
  useLayoutEffect(() => {
    if (!showing) return;
    const watch = new ResizeObserver(() => place());
    const bind = () => {
      watch.disconnect();
      for (const b of document.querySelectorAll<HTMLElement>(`${BARS}, ${TABS}`)) watch.observe(b);
      if (dock.current) watch.observe(dock.current);
      const line = document.querySelector<HTMLElement>(LINE);
      if (line) watch.observe(line);
      for (const t of dock.current?.children ?? []) watch.observe(t);
      place();
    };
    bind();
    const mounts = new MutationObserver(bind);
    const app = dock.current?.closest(".app");
    if (app) mounts.observe(app, { childList: true, subtree: true });
    window.addEventListener("resize", place);
    document.addEventListener("scroll", place, { capture: true, passive: true });
    return () => {
      watch.disconnect();
      mounts.disconnect();
      window.removeEventListener("resize", place);
      document.removeEventListener("scroll", place, { capture: true });
    };
  }, [showing, stack]);
  const dismiss = (btn: HTMLButtonElement, id: number, pointer: boolean) => {
    const next =
      btn === document.activeElement
        ? (shown(document.querySelector<HTMLElement>(".nc-pane :is(.nc, .nc-gone, .all-clear, .nc-none)")) ??
          shown(document.querySelector<HTMLElement>('.pane[data-pane="needs"][data-folded] button[aria-label="Expand Needs you"]')) ??
          document.querySelector<HTMLElement>('.vtab[aria-selected="true"]'))
        : null;
    store.dismissNotice(id);
    next?.focus({ preventScroll: pointer || startsInView(next) });
  };
  return (
    <Exits
      box={(toasts) => (
        <div ref={dock} className="done-dock">
          {toasts}
        </div>
      )}
    >
      {done.map((n) => (
        <DoneToast key={n.id} notice={n} onDismiss={dismiss} onActivity={onActivity} />
      ))}
    </Exits>
  );
}
