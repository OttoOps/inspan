import { firstRow, focusStop, openerOf, stopOf, stopsIn } from "../layout/rowNav";
import { createContext, useCallback, useContext, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";

export type InspectTarget =
  | { kind: "init"; key: string; includeRollup?: boolean }
  | { kind: "ticket"; key: string; worker: string | null; card?: string | null; decision?: string | null; pr?: string | null }
  | { kind: "card"; key: string }
  | { kind: "issue"; key: string }
  | { kind: "new"; key: string };

export interface Inspector {
  readonly current: InspectTarget | null;
  readonly origin: InspectTarget | null;
  readonly rose: RefObject<DOMRect | null>;
  inspect(target: InspectTarget, from: HTMLElement | null): void;
  close(restore?: boolean): void;
}

const NONE: Inspector = { current: null, origin: null, rose: { current: null }, inspect: () => {}, close: () => {} };

const InspectContext = createContext<Inspector>(NONE);

interface Opener {
  el: HTMLElement | null;
  sub: InspectTarget;
  pane: HTMLElement | null;
  near: string[];
}

interface Restore {
  opener: Opener | null;
  scroll: [HTMLElement, number][];
}

const shown = (el: Element | null): el is HTMLElement =>
  el instanceof HTMLElement && el.isConnected && !el.closest("[hidden], [inert], [data-gone], [aria-modal='true']");

function byData(sel: string, attr: string, value: string): HTMLElement[] {
  return [...document.querySelectorAll<HTMLElement>(sel)].filter((el) => el.getAttribute(attr) === value);
}

export function subjectElement(sub: InspectTarget): HTMLElement | null {
  const first = (els: (HTMLElement | null | undefined)[]) => els.find((el): el is HTMLElement => !!el && shown(el)) ?? null;
  if (sub.kind === "init") return first(byData("tr[data-init], [data-inv][data-init]", "data-init", sub.key).map((el) => el.querySelector<HTMLElement>(".ini-go, .ini-project, .ini-inv-go")));
  if (sub.kind === "card") return first(byData("[data-card]", "data-card", sub.key));
  if (sub.kind === "issue") return first(byData("[data-issue]", "data-issue", sub.key));
  if (sub.kind === "new") return first(byData(".ni-row[data-key]", "data-key", sub.key).map((r) => r.querySelector<HTMLElement>(".ni-t") ?? r));
  const rows = byData(".ix-row[data-thread], .pr-row[data-thread], .fin-row[data-thread]", "data-thread", sub.key);
  const own = first(rows.map((r) => r.querySelector<HTMLElement>(".ix-t, .pr-t, button.fin-t") ?? r));
  return own ?? (sub.card ? first(byData("[data-card]", "data-card", sub.card)) : null);
}

function paneOf(el: HTMLElement | null): HTMLElement | null {
  return el?.closest<HTMLElement>("[data-pane]") ?? null;
}

function nearOf(el: HTMLElement | null, pane: HTMLElement | null): string[] {
  const row = stopOf(el);
  if (!row || !pane) return [];
  const all = stopsIn(pane);
  const i = all.indexOf(row);
  if (i < 0) return [];
  return [...all.slice(i + 1), ...all.slice(0, i).reverse()].flatMap((r) => (r.dataset.key ? [r.dataset.key] : []));
}

function openerAt(el: HTMLElement | null, sub: InspectTarget): Opener {
  const pane = paneOf(el);
  return { el, sub, pane, near: nearOf(el, pane) };
}

function neighbour(pane: HTMLElement, near: readonly string[]): HTMLElement | null {
  const rows = stopsIn(pane);
  for (const key of near) {
    const row = rows.find((r) => r.dataset.key === key && shown(r));
    if (row) return row;
  }
  return null;
}

function restoreFocus(opener: Opener | null): void {
  if (!opener) return;
  if (opener.el && shown(opener.el)) return opener.el.focus({ preventScroll: true });
  const el = subjectElement(opener.sub);
  if (el) return el.focus();
  const pane = opener.pane?.isConnected ? opener.pane : null;
  const stop = pane ? (neighbour(pane, opener.near) ?? firstRow(pane)) : undefined;
  if (stop) return focusStop(openerOf(stop) ?? stop);
  pane?.querySelector<HTMLElement>("button:not([disabled]), a[href]")?.focus();
}

export function InspectProvider({
  children,
  onInspect,
}: {
  children: ReactNode;
  onInspect?: (target: InspectTarget, from: HTMLElement | null) => void;
}) {
  const [current, setCurrent] = useState<InspectTarget | null>(null);
  const open = useRef(false);
  const opener = useRef<Opener | null>(null);
  const scroll = useRef<[HTMLElement, number][]>([]);
  const restore = useRef<Restore | null>(null);
  const rose = useRef<DOMRect | null>(null);

  const inspect = useCallback(
    (target: InspectTarget, from: HTMLElement | null) => {
      rose.current = (from?.closest("[data-key]") ?? from)?.getBoundingClientRect() ?? null;
      if (!open.current) {
        scroll.current = [...document.querySelectorAll<HTMLElement>(".pane-body")].map((el) => [el, el.scrollTop]);
        const active = document.activeElement;
        const el = from ?? (active instanceof HTMLElement && active !== document.body ? active : null);
        opener.current = openerAt(el, target);
      } else if (from) {
        opener.current = openerAt(from, target);
      }
      open.current = true;
      restore.current = null;
      setCurrent(target);
      onInspect?.(target, from);
    },
    [onInspect],
  );

  const close = useCallback((back = true) => {
    if (!open.current) return;
    open.current = false;
    restore.current = back ? { opener: opener.current, scroll: scroll.current } : null;
    opener.current = null;
    scroll.current = [];
    setCurrent(null);
  }, []);

  useLayoutEffect(() => {
    const r = restore.current;
    if (current || !r) return;
    restore.current = null;
    for (const [el, top] of r.scroll) if (el.isConnected && el.scrollTop !== top) el.scrollTop = top;
    restoreFocus(r.opener);
  }, [current]);

  const value = useMemo(() => ({ current, origin: opener.current?.sub ?? null, rose, inspect, close }), [current, inspect, close]);
  return <InspectContext.Provider value={value}>{children}</InspectContext.Provider>;
}

export function useInspector(): Inspector {
  return useContext(InspectContext);
}

export function sameTarget(a: InspectTarget | null, b: InspectTarget | null): boolean {
  if (!a || !b || a.kind !== b.kind || a.key !== b.key) return false;
  if (a.kind === "ticket" && b.kind === "ticket") return (a.worker ?? null) === (b.worker ?? null) && (a.card ?? null) === (b.card ?? null) && (a.pr ?? null) === (b.pr ?? null);
  return true;
}

export function isInspected(current: InspectTarget | null, target: InspectTarget, decision?: string): boolean {
  if (!current) return false;
  if (target.kind === "card" && current.kind === "ticket" && current.card === target.key) return !decision || !current.decision || current.decision === decision;
  if (current.kind !== target.kind || current.key !== target.key) return false;
  if (current.kind !== "ticket" || target.kind !== "ticket") return true;
  if (current.pr && target.pr && current.pr !== target.pr) return false;
  return !current.worker || current.worker === target.worker;
}
