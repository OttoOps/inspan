import { useContext, useEffect, useId, useLayoutEffect, useRef, useState, type FocusEvent, type KeyboardEvent, type MouseEvent, type PointerEvent, type ReactNode, type SyntheticEvent } from "react";
import { createPortal } from "react-dom";
import { dockSpan, offDock, watchClips } from "../layout/dock";
import { Leaving } from "../layout/leaving";
import { useMenuDismiss } from "../shell/RowMenu";
import { focusVisible, tapped } from "./BottleneckBadge";
import { askAt, gateBody, gateParts, mdPlain, mdTooBig, optWhy, plain } from "./markdown";
import { optText } from "./needs";

const GAP = 6;
const EDGE = 8;
const LEAVE_MS = 150;
const SCROLL_STEP = 40;
export const WHY_WAIT_MS = 4000;

const stop = (e: SyntheticEvent) => e.stopPropagation();

export function textClipped(text: Element | null): boolean {
  return !!text && (text.scrollHeight > text.clientHeight + 1 || text.scrollWidth > text.clientWidth + 1);
}

export function clipped(el: HTMLElement): boolean {
  return el.classList.contains("nc-clamp") || textClipped(el.querySelector(".nc-opt-text"));
}

function coarse(): boolean {
  return typeof window.matchMedia === "function" && window.matchMedia("(pointer: coarse)").matches;
}

export function answerWhy(options: readonly string[], act: string, body: string | null): (string | null)[] {
  const found = body !== null ? askAt(body) : null;
  const parts = body !== null && !mdTooBig(body) ? gateParts(options, gateBody(body, found)) : null;
  const said = optWhy(found?.text ?? act, options);
  return options.map((_, i) => {
    const lines = parts?.why[i];
    if (lines) return lines.map(mdPlain).join(" ").trim() || null;
    const s = said[i];
    return s ? plain(s) : null;
  });
}

type Body = { handle: string; state: "loading" | "failed" } | { handle: string; state: "ok"; text: string };

export interface AnswerWhy {
  why: (string | null)[];
  pending: boolean;
  failed: boolean;
  load: () => void;
  prefetch: () => void;
}

export function useAnswerWhy(options: readonly string[], act: string, handle: string | null, read: (handle: string) => Promise<{ body?: unknown } | null | undefined>): AnswerWhy {
  const [body, setBody] = useState<Body | null>(null);
  const live = useRef(true);
  const turn = useRef(0);
  const sure = useRef<Body | null>(null);
  const put = (next: Body) => {
    sure.current = next;
    setBody(next);
  };
  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);
  const mine = body && body.handle === handle ? body : null;
  const why = answerWhy(options, act, mine?.state === "ok" ? mine.text : null);
  const load = () => {
    const was = sure.current?.handle === handle ? sure.current : null;
    if (!handle || (was && was.state !== "failed")) return;
    put({ handle, state: "loading" });
    const mineTurn = ++turn.current;
    const done = (next: Body) => {
      const now = sure.current;
      if (!live.current || now?.handle !== handle || now.state === "ok") return;
      if (next.state === "ok" || turn.current === mineTurn) put(next);
    };
    const late = window.setTimeout(() => done({ handle, state: "failed" }), WHY_WAIT_MS);
    read(handle).then(
      (m) => {
        window.clearTimeout(late);
        done(typeof m?.body === "string" ? { handle, state: "ok", text: m.body } : { handle, state: "failed" });
      },
      () => {
        window.clearTimeout(late);
        done({ handle, state: "failed" });
      },
    );
  };
  const prefetch = () => {
    if (sure.current?.handle !== handle) load();
  };
  return { why, pending: mine?.state === "loading", failed: mine?.state === "failed", load, prefetch };
}

type Placed = "shown" | "hidden" | "gone";

function watchSize(at: HTMLElement, move: () => void): () => void {
  if (typeof ResizeObserver === "undefined") return () => {};
  const sized = new ResizeObserver(() => move());
  watchClips(sized, at);
  sized.observe(at);
  return () => sized.disconnect();
}

function place(el: HTMLElement, at: HTMLElement): Placed {
  if (!at.isConnected) return "gone";
  const b = at.getBoundingClientRect();
  const pane = at.closest(".pane-body")?.getBoundingClientRect();
  if (pane && (b.bottom <= pane.top || b.top >= pane.bottom)) return "hidden";
  const dock = dockSpan(at);
  if (offDock(b, dock)) return "hidden";
  el.style.maxHeight = "";
  const { width, height } = el.getBoundingClientRect();
  const above = b.top - GAP - EDGE;
  const below = window.innerHeight - EDGE - (b.bottom + GAP);
  const up = height <= above || above > below;
  const room = Math.max(up ? above : below, 0);
  if (height > room) el.style.maxHeight = `${room}px`;
  const h = Math.min(height, room);
  el.style.left = `${Math.max(EDGE, Math.min(Math.max(b.left, dock.left), window.innerWidth - width - EDGE))}px`;
  el.style.top = `${up ? b.top - GAP - h : b.bottom + GAP}px`;
  return "shown";
}

interface At {
  o: string;
  el: HTMLElement;
}

const same = (a: At | null, b: At | null) => a === b || (!!a && !!b && a.o === b.o && a.el === b.el);

export interface AnswerDetailProps {
  options: readonly string[];
  why: AnswerWhy;
  live: boolean;
  confirmName: (option: string) => string;
  announce: (text: string) => void;
  home: () => HTMLElement | null;
  onSend: (option: string) => void;
}

export interface AnswerHandlers {
  "aria-describedby"?: string;
  onPointerEnter(e: PointerEvent<HTMLElement>): void;
  onPointerLeave(): void;
  onPointerDown(e: PointerEvent<HTMLElement>): void;
  onPointerCancel(): void;
  onFocus(e: FocusEvent<HTMLElement>): void;
  onBlur(): void;
  onKeyDown(e: KeyboardEvent<HTMLElement>): void;
}

export function useAnswerDetail({ options, why: answers, live, confirmName, announce, home, onSend }: AnswerDetailProps) {
  const { why, pending, failed, load } = answers;
  const leaving = useContext(Leaving);
  const tipId = useId();
  const okId = useId();
  const [tip, setTip] = useState<At | null>(null);
  const [ask, setAsk] = useState<At | null>(null);
  const hov = useRef<At | null>(null);
  const foc = useRef<At | null>(null);
  const overTip = useRef(false);
  const timer = useRef<number | undefined>(undefined);
  const lastDown = useRef<string | null>(null);
  const said = useRef<{ el: HTMLElement; why: string | null } | null>(null);
  const tipEl = useRef<HTMLSpanElement>(null);
  const askEl = useRef<HTMLDivElement>(null);
  const sendBtn = useRef<HTMLButtonElement>(null);

  const whyOf = (o: string) => why[options.indexOf(o)] ?? null;
  const tipWhy = tip ? whyOf(tip.o) : null;
  const askWhy = ask ? whyOf(ask.o) : null;

  useEffect(() => () => window.clearTimeout(timer.current), []);

  const show = () => {
    if (overTip.current) return;
    const at = [hov.current, foc.current].find((a): a is At => !!a && a.el.isConnected && clipped(a.el)) ?? null;
    if (at) load();
    setTip((was) => (same(was, at) ? was : at));
  };
  const later = () => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(show, LEAVE_MS);
  };
  const forget = () => {
    hov.current = null;
    foc.current = null;
    overTip.current = false;
    setTip(null);
  };

  useLayoutEffect(() => {
    if (!leaving) return;
    forget();
    setAsk(null);
  }, [leaving]);

  const shape = options.join("\n");
  useEffect(() => {
    const drop = !live || (!!ask && !options.includes(ask.o));
    if (!live || (tip && !options.includes(tip.o))) forget();
    if (!drop || !ask) return;
    const owned = !!askEl.current?.contains(document.activeElement);
    setAsk(null);
    if (owned) (ask.el.isConnected ? ask.el : home())?.focus({ preventScroll: true });
  }, [live, shape]);

  useEffect(() => {
    const was = said.current;
    if (!tip || !was || was.el !== tip.el) return;
    if (foc.current?.el !== tip.el || document.activeElement !== tip.el) {
      said.current = null;
      return;
    }
    if (tipWhy === was.why) return;
    said.current = { el: tip.el, why: tipWhy };
    if (tipWhy) announce(tipWhy);
  }, [tip, tipWhy]);

  useLayoutEffect(() => {
    if (!tip) return;
    const move = (e?: Event) => {
      const el = tipEl.current;
      if (!el || (e && e.target instanceof Node && el.contains(e.target))) return;
      el.hidden = false;
      const at = place(el, tip.el);
      if (at === "gone") forget();
      else el.hidden = at === "hidden";
    };
    const key = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape" || tipEl.current?.hidden) return;
      if (e.target === tip.el) e.stopPropagation();
      forget();
    };
    move();
    const unwatch = watchSize(tip.el, move);
    window.addEventListener("keydown", key, true);
    window.addEventListener("scroll", move, true);
    window.addEventListener("resize", move);
    return () => {
      unwatch();
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("scroll", move, true);
      window.removeEventListener("resize", move);
    };
  }, [tip, tipWhy]);

  const closeAsk = (back: boolean) => {
    const at = ask;
    setAsk(null);
    if (back && at?.el.isConnected) at.el.focus({ preventScroll: true });
  };

  const placeAsk = () => {
    const el = askEl.current;
    if (el && ask && place(el, ask.el) !== "shown") setAsk(null);
  };
  useLayoutEffect(placeAsk, [ask, askWhy, pending, failed]);
  useEffect(() => (ask ? watchSize(ask.el, placeAsk) : undefined), [ask]);
  useLayoutEffect(() => {
    if (ask) sendBtn.current?.focus({ preventScroll: true });
  }, [ask]);

  useMenuDismiss(
    !!ask,
    (t) => t instanceof Node && (!!askEl.current?.contains(t) || !!ask?.el.contains(t)),
    () => setAsk(null),
    placeAsk,
  );

  const handlers = (o: string): AnswerHandlers => ({
    "aria-describedby": tip?.o === o && tipWhy ? tipId : undefined,
    onPointerEnter: (e) => {
      if (e.pointerType === "touch") return;
      window.clearTimeout(timer.current);
      hov.current = { o, el: e.currentTarget };
      show();
    },
    onPointerLeave: () => {
      hov.current = null;
      later();
    },
    onPointerDown: (e) => {
      lastDown.current = e.pointerType;
      if (e.pointerType === "touch" && clipped(e.currentTarget)) load();
    },
    onPointerCancel: () => {
      lastDown.current = null;
    },
    onFocus: (e) => {
      if (!focusVisible(e.currentTarget)) return;
      foc.current = { o, el: e.currentTarget };
      if (said.current?.el !== e.currentTarget) said.current = { el: e.currentTarget, why: clipped(e.currentTarget) ? whyOf(o) : null };
      show();
    },
    onBlur: () => {
      foc.current = null;
      said.current = null;
      show();
    },
    onKeyDown: (e) => {
      const el = tipEl.current;
      if (tip?.el !== e.currentTarget || !el || el.scrollHeight <= el.clientHeight) return;
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
      e.preventDefault();
      el.scrollTop += e.key === "ArrowDown" ? SCROLL_STEP : -SCROLL_STEP;
    },
  });

  const click = (e: MouseEvent<HTMLElement>, o: string): boolean => {
    const touch = tapped(e, lastDown.current) || (e.detail !== 0 && lastDown.current === null && coarse());
    lastDown.current = null;
    if (ask) {
      closeAsk(true);
      return true;
    }
    if (!touch || !clipped(e.currentTarget)) return false;
    load();
    forget();
    setAsk({ o, el: e.currentTarget });
    return true;
  };

  const send = () => {
    const at = ask;
    if (!at || pending) return;
    setAsk(null);
    if (!options.includes(at.o) || !at.el.isConnected) return;
    at.el.focus({ preventScroll: true });
    onSend(at.o);
  };

  const askKeys = (e: KeyboardEvent<HTMLDivElement>) => {
    e.stopPropagation();
    if (e.key !== "Escape") return;
    e.preventDefault();
    closeAsk(true);
  };

  const askNote = pending ? "Loading what this answer does…" : failed ? "Could not load the full message for this answer." : null;

  const layer: ReactNode = (
    <>
      {tip
        ? createPortal(
            <span
              ref={tipEl}
              role="tooltip"
              className="nc-tip"
              onPointerEnter={(e) => {
                if (e.pointerType === "touch") return;
                window.clearTimeout(timer.current);
                overTip.current = true;
              }}
              onPointerLeave={() => {
                overTip.current = false;
                later();
              }}
              onPointerDown={stop}
              onClick={stop}
              onContextMenu={stop}
            >
              <span className="nc-tip-opt" aria-hidden="true">
                {optText(tip.o, options)}
              </span>
              {tipWhy ? (
                <span className="nc-tip-why" id={tipId}>
                  {tipWhy}
                </span>
              ) : null}
            </span>,
            document.body,
          )
        : null}
      {ask
        ? createPortal(
            <div
              ref={askEl}
              role="dialog"
              className="nc-ok"
              aria-label={confirmName(ask.o)}
              aria-describedby={okId}
              onPointerDown={stop}
              onClick={stop}
              onContextMenu={stop}
              onKeyDown={askKeys}
            >
              <div id={okId} className="nc-ok-text">
                <p className="nc-ok-opt">{optText(ask.o, options)}</p>
                {askWhy ? <p className="nc-ok-why">{askWhy}</p> : null}
                {askNote ? (
                  <p className="nc-ok-why" role="status">
                    {askNote}
                  </p>
                ) : null}
              </div>
              <div className="nc-ok-btns">
                <button type="button" className="nc-btn nc-quiet" onClick={() => closeAsk(true)}>
                  Cancel
                </button>
                <button ref={sendBtn} type="button" className="nc-btn nc-ok-send" aria-disabled={pending ? "true" : undefined} onClick={send}>
                  Send
                </button>
              </div>
            </div>,
            document.body,
          )
        : null}
    </>
  );

  return { handlers, click, layer };
}
