export const DWELL_MS = 300;
export const COOL_MS = 500;

export function watchPeeks(): () => void {
  const root = document.documentElement;
  let over: Element | null = null;
  let timer = 0;
  const enter = (row: Element | null) => {
    if (row === over) return;
    over = row;
    window.clearTimeout(timer);
    const open = root.hasAttribute("data-peek");
    if (row && !open) timer = window.setTimeout(() => root.setAttribute("data-peek", ""), DWELL_MS);
    else if (!row && open) timer = window.setTimeout(() => root.removeAttribute("data-peek"), COOL_MS);
  };
  const onOver = (e: PointerEvent) => e.pointerType !== "touch" && enter(e.target instanceof Element ? e.target.closest(".peeks") : null);
  const onLeave = () => enter(null);
  document.addEventListener("pointerover", onOver);
  root.addEventListener("pointerleave", onLeave);
  return () => {
    window.clearTimeout(timer);
    root.removeAttribute("data-peek");
    document.removeEventListener("pointerover", onOver);
    root.removeEventListener("pointerleave", onLeave);
  };
}
