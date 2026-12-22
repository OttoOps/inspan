import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent, type ReactNode, type TouchEvent } from "react";
import { createPortal } from "react-dom";
import { useBoardStore } from "../store/react";
import { Exits, useExit } from "../layout/Exits";
import { Icon } from "../layout/icons";
import { firstRow, focusStop, openerOf as rowOpener } from "../layout/rowNav";
import "./rowMenu.css";

export interface MenuItem {
  id?: string;
  label: string;
  name?: string;
  disabled?: boolean;
  run?: () => void;
  href?: string;
  thread?: boolean;
  menu?: () => MenuSpec | null;
}

export type MenuEntry = MenuItem | "sep" | null | undefined | false;

export interface MenuSpec {
  label: string;
  items: MenuEntry[];
}

export interface At {
  x: number;
  y: number;
  above: number;
  from?: number;
}

interface Open {
  row: HTMLElement;
  at: At;
  from: HTMLElement;
  pane: HTMLElement | null;
  sig: string;
  n: number;
}

const EDGE = 8;
export const PRESS_MS = 550;
const PRESS_SLOP = 10;
const ITEM = '[role^="menuitem"]';
const FOCUSABLE = 'a[href], button:not([disabled]), [tabindex]:not([tabindex="-1"])';

function openerOf(target: Element, row: HTMLElement): HTMLElement {
  const own = target.closest<HTMLElement>(FOCUSABLE);
  if (own && row.contains(own)) return own;
  if (row.tabIndex >= 0) return row;
  return row.querySelector<HTMLElement>(FOCUSABLE) ?? row;
}

function tidy(items: readonly MenuEntry[]): (MenuItem | "sep")[] {
  const out: (MenuItem | "sep")[] = [];
  for (const it of items) {
    if (!it) continue;
    if (it === "sep") {
      if (out.length && out[out.length - 1] !== "sep") out.push("sep");
    } else out.push(it);
  }
  while (out[out.length - 1] === "sep") out.pop();
  return out;
}

function sigOf(spec: MenuSpec): string {
  return tidy(spec.items)
    .map((it) => (it === "sep" ? "|" : (it.id ?? it.label)))
    .join(",");
}

function usable(spec: MenuSpec | null): spec is MenuSpec {
  return !!spec && tidy(spec.items).some((x) => x !== "sep");
}

function nativeMenu(t: EventTarget | null): boolean {
  if (t instanceof Element && t.closest("input, textarea, select, [contenteditable]")) return true;
  const sel = typeof window.getSelection === "function" ? window.getSelection() : null;
  if (!sel || sel.isCollapsed || !String(sel)) return false;
  return !(t instanceof Node) || typeof sel.containsNode !== "function" || sel.containsNode(t, true);
}

export function placeMenu(el: HTMLElement, at: At, floor = Infinity) {
  const r = { width: el.offsetWidth, height: el.offsetHeight };
  const vh = window.innerHeight;
  const x = Math.max(EDGE, Math.min(at.x, window.innerWidth - r.width - EDGE));
  const fits = (limit: number) => at.y + r.height <= limit - EDGE;
  const roomAbove = at.above - r.height >= EDGE;
  const y = fits(Math.min(floor, vh)) || (!roomAbove && fits(vh)) ? at.y : Math.max(EDGE, at.above - r.height);
  el.style.left = `${x}px`;
  el.style.top = `${y}px`;
  el.style.setProperty("--from-x", `${Math.round(Math.max(0, Math.min((at.from ?? at.x) - x, r.width)))}px`);
  el.style.setProperty("--from-y", y < at.y ? "100%" : "0%");
}

export function useMenuDismiss(open: boolean, inside: (t: EventTarget | null) => boolean, onClose: (back: boolean) => void, onMove?: () => void) {
  const keep = useRef(inside);
  keep.current = inside;
  const close = useRef(onClose);
  close.current = onClose;
  const moved = useRef(onMove);
  moved.current = onMove;
  useLayoutEffect(() => {
    if (!open) return;
    const out = (e: Event) => {
      if (!keep.current(e.target)) close.current(false);
    };
    const move = () => (moved.current ? moved.current() : close.current(false));
    const scroll = (e: Event) => {
      if (!keep.current(e.target)) move();
    };
    const away = () => close.current(false);
    document.addEventListener("pointerdown", out, true);
    document.addEventListener("focusin", out);
    document.addEventListener("scroll", scroll, true);
    window.addEventListener("resize", move);
    window.addEventListener("blur", away);
    return () => {
      document.removeEventListener("pointerdown", out, true);
      document.removeEventListener("focusin", out);
      document.removeEventListener("scroll", scroll, true);
      window.removeEventListener("resize", move);
      window.removeEventListener("blur", away);
    };
  }, [open]);
}

export function menuNav(e: KeyboardEvent<HTMLElement>, box: HTMLElement | null): boolean {
  const all = [...(box?.querySelectorAll<HTMLElement>(ITEM) ?? [])];
  const i = all.indexOf(document.activeElement as HTMLElement);
  const go = (j: number) => {
    e.preventDefault();
    if (all.length) all[((j % all.length) + all.length) % all.length]?.focus();
    return true;
  };
  const k = e.key;
  if (k === "ArrowDown") return go(i + 1);
  if (k === "ArrowUp") return go(i < 0 ? -1 : i - 1);
  if (k === "Home" || k === "PageUp") return go(0);
  if (k === "End" || k === "PageDown") return go(-1);
  if (k === "Tab") return go(e.shiftKey ? (i < 0 ? -1 : i - 1) : i + 1);
  if (k.length !== 1 || !k.trim() || e.ctrlKey || e.metaKey || e.altKey) return false;
  const low = k.toLowerCase();
  for (let s = 1; s <= all.length; s++) {
    const el = all[(i + s) % all.length];
    if (el?.textContent?.trim().toLowerCase().startsWith(low)) return go(i + s);
  }
  e.preventDefault();
  return true;
}

function atOf(el: HTMLElement): At {
  const r = el.getBoundingClientRect();
  return { x: r.left + 12, y: r.bottom, above: r.top };
}

export interface RowMenuHandlers {
  onContextMenu(e: MouseEvent<HTMLElement>): void;
  onKeyDown(e: KeyboardEvent<HTMLElement>): void;
  onPointerDown(e: PointerEvent<HTMLElement>): void;
  onPointerMove(e: PointerEvent<HTMLElement>): void;
  onPointerUp(): void;
  onPointerCancel(): void;
  onClickCapture(e: MouseEvent<HTMLElement>): void;
  onTouchEnd(e: TouchEvent<HTMLElement>): void;
}

interface Press {
  x: number;
  y: number;
  timer: ReturnType<typeof setTimeout>;
}

export function useRowMenu(rowSel: string, build: (row: HTMLElement) => MenuSpec | null): [RowMenuHandlers, ReactNode, boolean] {
  const [open, setOpen] = useState<Open | null>(null);
  const latest = useRef(build);
  latest.current = build;
  const current = useRef<Open | null>(null);
  current.current = open;
  const shows = useRef(0);
  const press = useRef<Press | null>(null);
  const swallow = useRef(false);
  const endPress = useCallback(() => {
    if (press.current) clearTimeout(press.current.timer);
    press.current = null;
  }, []);
  useEffect(() => endPress, [endPress]);

  const show = useCallback(
    (target: EventTarget | null, box: HTMLElement, at: (row: HTMLElement) => At): boolean => {
      if (!(target instanceof Element) || nativeMenu(target)) return false;
      const row = target.closest<HTMLElement>(rowSel);
      if (!row || !box.contains(row)) return false;
      const spec = latest.current(row);
      if (!usable(spec)) return false;
      setOpen({ row, at: at(row), from: openerOf(target, row), pane: row.closest<HTMLElement>("[data-pane]") ?? box, sig: sigOf(spec), n: ++shows.current });
      return true;
    },
    [rowSel],
  );

  const handlers: RowMenuHandlers = {
    onContextMenu(e) {
      endPress();
      const o = current.current;
      if (o && e.target instanceof Node && o.row.contains(e.target)) return e.preventDefault();
      if (show(e.target, e.currentTarget, () => ({ x: e.clientX, y: e.clientY, above: e.clientY }))) e.preventDefault();
    },
    onKeyDown(e) {
      if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.key !== "ContextMenu" && !(e.key === "F10" && e.shiftKey)) return;
      const t = e.target instanceof HTMLElement ? e.target : null;
      if (t && show(t, e.currentTarget, () => atOf(t))) e.preventDefault();
    },
    onPointerDown(e) {
      swallow.current = false;
      endPress();
      if (e.pointerType !== "touch" || nativeMenu(e.target)) return;
      const { target, currentTarget: box, clientX: x, clientY: y } = e;
      press.current = {
        x,
        y,
        timer: setTimeout(() => {
          press.current = null;
          if (target instanceof Element && target.isConnected && show(target, box, () => ({ x, y, above: y }))) swallow.current = true;
        }, PRESS_MS),
      };
    },
    onPointerMove(e) {
      const p = press.current;
      if (p && Math.hypot(e.clientX - p.x, e.clientY - p.y) > PRESS_SLOP) endPress();
    },
    onPointerUp: endPress,
    onPointerCancel: endPress,
    onClickCapture(e) {
      if (!swallow.current || !e.detail) return;
      swallow.current = false;
      e.preventDefault();
      e.stopPropagation();
    },
    onTouchEnd(e) {
      if (swallow.current && e.cancelable) e.preventDefault();
    },
  };

  const close = useCallback((back: boolean) => {
    const o = current.current;
    if (!o) return;
    current.current = null;
    setOpen(null);
    if (!back) return;
    if (o.from.isConnected && !o.from.closest("[data-gone]")) return o.from.focus();
    const stop = o.pane?.isConnected ? firstRow(o.pane) : undefined;
    if (stop) focusStop(rowOpener(stop) ?? stop);
  }, []);

  const spec = open && open.row.isConnected ? build(open.row) : null;
  const lost = !!open && (!usable(spec) || sigOf(spec) !== open.sig);
  useLayoutEffect(() => {
    if (lost) close(!document.activeElement || document.activeElement === document.body);
  }, [lost, close]);
  const up = open && spec && !lost ? <RowMenu key={open.n} open={open} spec={spec} onClose={close} /> : null;
  return [handlers, <Exits>{up}</Exits>, up !== null];
}

function RowMenu({ open, spec, onClose }: { open: Open; spec: MenuSpec; onClose: (back: boolean) => void }) {
  const store = useBoardStore();
  const box = useRef<HTMLDivElement>(null);
  const exit = useExit(box);
  const [sub, setSub] = useState<{ build: () => MenuSpec | null } | null>(null);
  const nested = sub ? sub.build() : null;
  const shown = sub ? nested : spec;
  const items = shown ? tidy(shown.items) : [];
  const gone = !!sub && !usable(nested);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    placeMenu(el, open.at);
    (el.querySelector<HTMLElement>(`${ITEM}:not([aria-disabled="true"])`) ?? el.querySelector<HTMLElement>(ITEM))?.focus();
  }, [open, sub]);

  useLayoutEffect(() => {
    if (gone && !exit) onClose(true);
  }, [gone, exit, onClose]);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el || exit || document.activeElement !== document.body) return;
    (el.querySelector<HTMLElement>(`${ITEM}:not([aria-disabled="true"])`) ?? el.querySelector<HTMLElement>(ITEM))?.focus();
  });

  useMenuDismiss(!exit, (t) => t instanceof Node && !!box.current?.contains(t), onClose);

  const run = (it: MenuItem) => {
    if (it.disabled) return;
    if (it.menu) return setSub({ build: it.menu });
    onClose(true);
    it.run?.();
  };

  const key = (e: KeyboardEvent<HTMLDivElement>) => {
    const k = e.key;
    if (k === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      return onClose(true);
    }
    if (k === "ContextMenu" || (k === "F10" && e.shiftKey)) return e.preventDefault();
    const active = document.activeElement;
    if (k === " " && active instanceof HTMLElement && active.tagName === "A" && box.current?.contains(active)) {
      e.preventDefault();
      active.click();
      return;
    }
    menuNav(e, box.current);
  };

  return createPortal(
    <div ref={box} className="rmenu" role="menu" aria-label={shown?.label ?? spec.label} onKeyDown={key} onContextMenu={(e) => e.preventDefault()} {...exit}>
      <p className="rmenu-for" aria-hidden="true">
        {shown?.label ?? spec.label}
      </p>
      {items.map((it, n) => {
        if (it === "sep") return <div key={`s${n}`} className="rmenu-sep" role="separator" />;
        if (it.href && !it.disabled) {
          const href = it.href;
          return (
            <a
              key={it.id ?? `${n}:${it.label}`}
              className="rmenu-item"
              role="menuitem"
              tabIndex={-1}
              href={href}
              target="_blank"
              rel="noopener noreferrer"
              aria-label={it.name}
              onClick={(e) => {
                if (it.thread && e.button === 0 && !e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey && store.openThread(href)) e.preventDefault();
                onClose(true);
              }}
            >
              <span className="rmenu-t">{it.label}</span>
              <Icon name="open" small />
            </a>
          );
        }
        return (
          <button
            key={it.id ?? `${n}:${it.label}`}
            type="button"
            className="rmenu-item"
            role="menuitem"
            tabIndex={-1}
            aria-label={it.name}
            aria-disabled={it.disabled || undefined}
            aria-haspopup={it.menu ? "menu" : undefined}
            onClick={() => run(it)}
          >
            <span className="rmenu-t">{it.label}</span>
            {it.menu ? <Icon name="chevron" small /> : null}
          </button>
        );
      })}
    </div>,
    document.body,
  );
}
