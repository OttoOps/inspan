import { useContext, useEffectEvent, useLayoutEffect, useRef, useState, type ReactNode, type TouchEvent as ReactTouchEvent } from "react";
import { PreviewContext } from "../layout/context";
import { HapticsContext } from "../layout/haptics";
import { PaneNavHostContext } from "../layout/nav";
import { usePhoneSection } from "../layout/PhoneTabs";
import { still, timing } from "../layout/spring";
import { insideScreen, Swipe } from "../layout/swipe";
import type { PrefStorage } from "../theme/prefs";
import { usePhonePosition } from "./phonePosition";
import { modalOpen } from "./keys";
import { VIEWS, type ViewId } from "./views";

const index = (view: ViewId) => VIEWS.findIndex(v => v.id === view);

interface Pull {
  swipe: Swipe;
  separation: { x: number; y: number } | null;
  reduced: boolean;
  to?: ViewId;
}

interface Pages {
  here: ViewId;
  from?: ViewId;
  beside?: ViewId;
  motion?: "enter" | "return";
}

interface ViewProps {
  page: string;
  side?: "left" | "right";
  positions: Map<string, number>;
  children: ReactNode;
}

function PhoneView({ page, side, positions, children }: ViewProps) {
  const root = useRef<HTMLDivElement>(null);
  const host = useContext(PaneNavHostContext);
  usePhonePosition(root, positions, page);
  return (
    <div ref={root} className="phone-view" inert={!!side} data-side={side}>
      <PreviewContext.Provider value={!!side}>
        <PaneNavHostContext.Provider value={side ? null : host}>{children}</PaneNavHostContext.Provider>
      </PreviewContext.Provider>
    </div>
  );
}

interface PagerProps {
  storage: PrefStorage | null;
  view: ViewId;
  onPick: (id: ViewId) => boolean;
  children: (id: ViewId) => ReactNode;
}

export function PhonePager({ view, onPick, storage, children }: PagerProps) {
  const { active } = usePhoneSection(storage);
  const haptics = useContext(HapticsContext);
  const [positions] = useState(() => new Map<string, number>());
  const track = useRef<HTMLDivElement>(null);
  const drag = useRef<Pull | null>(null);
  const [pages, setPages] = useState<Pages>({ here: view });
  if (pages.here !== view) {
    setPages(pages.beside === view && !pages.motion
      ? { here: view, beside: pages.here, motion: "enter" }
      : { here: view, from: pages.here });
  }

  useLayoutEffect(() => {
    const el = track.current!;
    if (!pages.motion || !pages.beside) {
      if (!pages.beside) {
        drag.current = null;
        el.style.removeProperty("translate");
        if (pages.from && !still()) {
          const x = index(view) > index(pages.from) ? 32 : -32;
          const slide = el.animate?.([{ translate: x + "px", opacity: .65 }, { translate: "0px", opacity: 1 }], timing("move"));
          return () => slide?.cancel();
        }
      }
      return;
    }
    drag.current = null;
    const offset = parseFloat(el.style.translate) || 0;
    el.style.removeProperty("translate");
    const direction = Math.sign(index(view) - index(pages.beside));
    const start = offset + (pages.motion === "enter" ? direction * el.clientWidth : 0);
    const finish = () => setPages({ here: view });
    if (!start || still() || !el.animate) return finish();
    const motion = el.animate([{ translate: `${start}px` }, { translate: "0px" }], timing("move"));
    motion.onfinish = finish;
    return () => {
      motion.onfinish = null;
      motion.cancel();
    };
  }, [pages, view]);

  const cancel = () => {
    const pull = drag.current;
    drag.current = null;
    if (pull?.to && !pull.reduced) setPages({ here: view, beside: pull.to, motion: "return" });
  };
  const down = (e: ReactTouchEvent<HTMLDivElement>) => {
    const [a, b, extra] = Array.from(e.touches);
    if (drag.current?.to || !a || extra || pages.motion || modalOpen()) return cancel();
    for (const t of [a, b]) {
      if (!t) continue;
      const el = t.target;
      if (!insideScreen(t.clientX) || !(el instanceof Element) || !e.currentTarget.contains(el)) return cancel();
      if (el.closest("input, textarea, select, [contenteditable], .pg-timeline, .gscroll, .gzsum.compact") || (!b && el.closest(".ni-row"))) return cancel();
    }
    const center = b ? (a.clientX + b.clientX) / 2 : a.clientX;
    const y = b ? (a.clientY + b.clientY) / 2 : a.clientY;
    drag.current = {
      swipe: new Swipe(center, y, e.timeStamp),
      separation: b ? { x: a.clientX - b.clientX, y: a.clientY - b.clientY } : null,
      reduced: still(),
    };
  };
  const move = useEffectEvent((e: TouchEvent) => {
    const pull = drag.current;
    if (!pull) return;
    const [a, b, extra] = Array.from(e.touches);
    const gap = pull.separation;
    if (!a || extra || !!b !== !!gap || (window.visualViewport?.scale ?? 1) !== 1) return cancel();
    if (b && gap && Math.hypot(a.clientX - b.clientX - gap.x, a.clientY - b.clientY - gap.y) > 22) return cancel();
    const x = b ? (a.clientX + b.clientX) / 2 : a.clientX;
    const y = b ? (a.clientY + b.clientY) / 2 : a.clientY;
    const result = pull.swipe.move(x, y, e.timeStamp);
    if (result === "wait") return;
    if (result === "cancel") return cancel();
    const dx = pull.swipe.dx;
    if (!pull.to) {
      const next = VIEWS[index(view) - Math.sign(dx)];
      if (!next || modalOpen() || document.querySelector('[role="menu"]:not([hidden])') || String(window.getSelection() ?? "")) return cancel();
      pull.to = next.id;
      if (!pull.reduced) setPages({ here: view, beside: next.id });
    }
    const sign = Math.sign(index(view) - index(pull.to));
    if (!b && e.cancelable) e.preventDefault();
    if (!pull.reduced) track.current!.style.translate = `${sign * Math.max(0, sign * dx)}px`;
  });
  const interrupt = useEffectEvent(cancel);
  useLayoutEffect(() => {
    const el = track.current!;
    el.addEventListener("touchmove", move, { passive: false });
    window.addEventListener("blur", interrupt);
    window.addEventListener("resize", interrupt);
    return () => {
      el.removeEventListener("touchmove", move);
      window.removeEventListener("blur", interrupt);
      window.removeEventListener("resize", interrupt);
    };
  }, []);
  const up = (e: ReactTouchEvent<HTMLDivElement>) => {
    const pull = drag.current;
    if (!pull?.to || Math.sign(pull.swipe.dx) !== Math.sign(index(view) - index(pull.to))) return cancel();
    if (!pull.swipe.commit(Math.min(96, e.currentTarget.clientWidth * .24), e.timeStamp) || !onPick(pull.to)) return cancel();
    drag.current = null;
    haptics?.play?.("select");
  };

  return (
    <div className="phone-track" ref={track} onTouchStart={down} onTouchEnd={up} onTouchCancel={cancel}>
      {[view, pages.beside].map(id => id && (
        <PhoneView key={id} page={id === "dispatch" ? active : "view-" + id} positions={positions} side={id === view ? undefined : index(id) < index(view) ? "left" : "right"}>
          {children(id)}
        </PhoneView>
      ))}
    </div>
  );
}
