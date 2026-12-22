import { useLayoutEffect, type RefObject } from "react";

export function usePhoneSheets(bar: RefObject<HTMLElement | null>) {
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

    let drag: { sheet: HTMLElement; id: number; y: number } | null = null;
    const down = (e: PointerEvent) => {
      if (!e.isPrimary || e.button || !(e.target instanceof Element) || e.target.closest("button, a, input")) return;
      const grip = e.target.closest<HTMLElement>(".phone-grip, .cmp-top, .insp-top");
      const sheet = grip?.parentElement;
      if (!grip || !sheet) return;
      grip.setPointerCapture(e.pointerId);
      drag = { sheet, id: e.pointerId, y: e.clientY };
    };
    const track = (e: PointerEvent) => {
      if (drag?.id !== e.pointerId) return;
      drag.sheet.toggleAttribute("data-dragging", true);
      drag.sheet.style.setProperty("--drag", `${Math.max(0, e.clientY - drag.y)}px`);
    };
    const letGo = () => {
      drag?.sheet.toggleAttribute("data-dragging", false);
      drag?.sheet.style.removeProperty("--drag");
      drag = null;
    };
    const end = (e: PointerEvent) => {
      if (!drag || drag.id !== e.pointerId) return;
      const { sheet, y } = drag;
      const dy = Math.max(0, e.clientY - y);
      const far = e.type === "pointerup" && dy > Math.min(sheet.clientHeight / 3, 96);
      letGo();
      if (!far) return;
      sheet.querySelector<HTMLButtonElement>(".phone-grip button, .cmp-top .cmp-x, .insp-top [aria-label='Close details']")?.click();
    };
    app.addEventListener("pointerdown", down);
    app.addEventListener("pointermove", track);
    app.addEventListener("pointerup", end);
    app.addEventListener("pointercancel", end);
    app.addEventListener("keydown", letGo, true);
    return () => {
      watch?.disconnect();
      vv?.removeEventListener("resize", measure);
      vv?.removeEventListener("scroll", measure);
      app.removeEventListener("pointerdown", down);
      app.removeEventListener("pointermove", track);
      app.removeEventListener("pointerup", end);
      app.removeEventListener("pointercancel", end);
      app.removeEventListener("keydown", letGo, true);
      for (const key of ["--phone-height", "--phone-bottom", "--phone-bar-height"]) app.style.removeProperty(key);
    };
  }, [bar]);
}
