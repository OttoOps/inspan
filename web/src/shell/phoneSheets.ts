import { useContext, useLayoutEffect, type RefObject } from "react";
import { HapticsContext, SnapFeedback } from "../layout/haptics";

function closeButton(sheet: HTMLElement) {
  const button = sheet.querySelector<HTMLButtonElement>(".phone-grip button, .cmp-top .cmp-x, .insp-top [aria-label='Close details']");
  return button?.disabled ? null : button;
}

const threshold = (sheet: HTMLElement) => Math.min(sheet.clientHeight / 3, 96);

export function usePhoneSheets(bar: RefObject<HTMLElement | null>) {
  const play = useContext(HapticsContext)?.play;
  useLayoutEffect(() => {
    const root = bar.current;
    const app = root?.closest<HTMLElement>(".app");
    if (!root || !app) return;
    const vv = window.visualViewport;
    const measure = () => {
      app.style.setProperty("--phone-bar-height", `${root.offsetHeight}px`);
      if (!vv || vv.scale !== 1) return;
      app.style.setProperty("--phone-height", `${vv.height}px`);
      app.style.setProperty("--phone-bottom", `${Math.max(0, innerHeight - vv.height - vv.offsetTop)}px`);
    };
    measure();
    const watch = typeof ResizeObserver !== "undefined" ? new ResizeObserver(measure) : null;
    watch?.observe(root, { box: "border-box" });
    vv?.addEventListener("resize", measure);
    vv?.addEventListener("scroll", measure);

    let tapped: HTMLElement | null = null;
    let drag: { sheet: HTMLElement; id: number; x: number; y: number; tap: boolean; feedback?: SnapFeedback } | null = null;
    const down = (e: PointerEvent) => {
      tapped = null;
      if (drag) return letGo();
      if (!e.isPrimary || e.button || !(e.target instanceof Element) || e.target.closest("button, a, input")) return;
      const grip = e.target.closest<HTMLElement>(".phone-grip, .cmp-top, .insp-top");
      const sheet = grip?.parentElement;
      if (!grip || !sheet || !closeButton(sheet)) return;
      const box = grip.getBoundingClientRect();
      const tap = e.clientY - box.top <= 28 && Math.abs(e.clientX - box.left - box.width / 2) <= 44;
      grip.setPointerCapture(e.pointerId);
      drag = {
        sheet, id: e.pointerId, x: e.clientX, y: e.clientY, tap,
        feedback: play && e.pointerType === "touch" ? new SnapFeedback(play) : undefined,
      };
    };
    const track = (e: PointerEvent) => {
      if (drag?.id !== e.pointerId) return;
      if (Math.hypot(e.clientX - drag.x, e.clientY - drag.y) > 8) drag.tap = false;
      const dy = Math.max(0, e.clientY - drag.y);
      if (drag.feedback) {
        const snap = threshold(drag.sheet);
        if (dy !== snap) drag.feedback.move(dy, snap, e.timeStamp);
      }
      drag.sheet.toggleAttribute("data-dragging", true);
      drag.sheet.style.setProperty("--drag", `${dy}px`);
    };
    const letGo = () => {
      drag?.sheet.toggleAttribute("data-dragging", false);
      drag?.sheet.style.removeProperty("--drag");
      drag = null;
    };
    const end = (e: PointerEvent) => {
      if (!drag || drag.id !== e.pointerId) return;
      const { sheet, x, y, tap, feedback } = drag;
      const dy = e.clientY - y;
      letGo();
      if (e.type !== "pointerup") return;
      if (dy > threshold(sheet)) {
        const button = closeButton(sheet);
        if (!button) return;
        button.click();
        feedback?.commit(e.timeStamp);
      } else if (tap && Math.hypot(e.clientX - x, dy) <= 8) tapped = sheet;
    };
    const click = (e: MouseEvent) => {
      const sheet = tapped;
      tapped = null;
      if (!sheet || !(e.target instanceof Node) || !sheet.contains(e.target)) return;
      const button = closeButton(sheet);
      if (!button) return;
      button.click();
      if ((e as PointerEvent).pointerType === "touch") play?.("select");
    };
    app.addEventListener("click", click);
    app.addEventListener("pointerdown", down);
    app.addEventListener("pointermove", track);
    app.addEventListener("pointerup", end);
    app.addEventListener("pointercancel", end);
    app.addEventListener("lostpointercapture", end);
    app.addEventListener("keydown", letGo, true);
    window.addEventListener("blur", letGo);
    return () => {
      letGo();
      watch?.disconnect();
      vv?.removeEventListener("resize", measure);
      vv?.removeEventListener("scroll", measure);
      app.removeEventListener("click", click);
      app.removeEventListener("pointerdown", down);
      app.removeEventListener("pointermove", track);
      app.removeEventListener("pointerup", end);
      app.removeEventListener("pointercancel", end);
      app.removeEventListener("lostpointercapture", end);
      app.removeEventListener("keydown", letGo, true);
      window.removeEventListener("blur", letGo);
      for (const key of ["--phone-height", "--phone-bottom", "--phone-bar-height"]) app.style.removeProperty(key);
    };
  }, [bar, play]);
}
