import type { Axis, WorkbenchController } from "./controller";

export type SashHost = Pick<WorkbenchController, "titleOf" | "defaultExtent">;

export const SASH_STEP = 16;
export const SASH_BIG_STEP = 64;
const TO_THE_END = 100_000;

interface Sash {
  el: HTMLElement;
  axis: Axis;
  before: Element;
  after: Element;
  leading: Element[];
  trailing: Element[];
}

function readSash(el: HTMLElement): Sash | null {
  const container = el.parentElement;
  const split = container?.parentElement;
  const views = split?.querySelector(":scope > .dv-view-container")?.children;
  if (!container || !split || !views) return null;
  const index = Array.prototype.indexOf.call(container.children, el);
  const before = views[index];
  const after = views[index + 1];
  if (!before || !after) return null;
  const all = Array.from(views);
  return {
    el,
    axis: split.classList.contains("dv-horizontal") ? "width" : "height",
    before,
    after,
    leading: all.slice(0, index + 1),
    trailing: all.slice(index + 1),
  };
}

function paneIds(view: Element): string[] {
  return Array.from(view.querySelectorAll<HTMLElement>("[data-pane]"), (el) => el.dataset.pane ?? "").filter(Boolean);
}

function extent(el: Element, axis: Axis): number {
  const r = el.getBoundingClientRect();
  return axis === "width" ? r.width : r.height;
}

export function dragSash(el: HTMLElement, axis: Axis, delta: number): void {
  const doc = el.ownerDocument;
  const view = doc.defaultView;
  const Pointer = view?.PointerEvent ?? view?.MouseEvent ?? MouseEvent;
  const r = el.getBoundingClientRect();
  const x = r.left + r.width / 2;
  const y = r.top + r.height / 2;
  const at = (dx: number, dy: number) => ({
    bubbles: true,
    cancelable: true,
    clientX: x + dx,
    clientY: y + dy,
    pointerId: 1,
    isPrimary: true,
    button: 0,
  });
  const [dx, dy] = axis === "width" ? [delta, 0] : [0, delta];
  el.dispatchEvent(new Pointer("pointerdown", at(0, 0)));
  doc.dispatchEvent(new Pointer("pointermove", at(dx, dy)));
  doc.dispatchEvent(new Pointer("pointerup", at(dx, dy)));
}

export function resetSash(sash: Sash, controller: SashHost): void {
  const total = (views: Element[]) => views.reduce((sum, view) => sum + extent(view, sash.axis), 0);
  const a = total(sash.leading);
  const b = total(sash.trailing);
  const da = controller.defaultExtent(sash.leading.flatMap(paneIds), sash.axis);
  const db = controller.defaultExtent(sash.trailing.flatMap(paneIds), sash.axis);
  const ratio = da && db ? da / (da + db) : 0.5;
  const delta = Math.round((a + b) * ratio - a);
  if (delta !== 0) dragSash(sash.el, sash.axis, delta);
}

function keyDelta(key: string, axis: Axis, big: boolean): number | null {
  const step = big ? SASH_BIG_STEP : SASH_STEP;
  const back = axis === "width" ? "ArrowLeft" : "ArrowUp";
  const forward = axis === "width" ? "ArrowRight" : "ArrowDown";
  if (key === back) return -step;
  if (key === forward) return step;
  if (key === "Home") return -TO_THE_END;
  if (key === "End") return TO_THE_END;
  return null;
}

function describe(sash: Sash, controller: SashHost): void {
  const names = (view: Element) => paneIds(view).map((id) => controller.titleOf(id)).join(", ");
  const a = extent(sash.before, sash.axis);
  const b = extent(sash.after, sash.axis);
  sash.el.setAttribute("aria-label", `Resize ${names(sash.before)} and ${names(sash.after)}`);
  sash.el.setAttribute("aria-orientation", sash.axis === "width" ? "vertical" : "horizontal");
  sash.el.setAttribute("aria-valuemin", "0");
  sash.el.setAttribute("aria-valuemax", "100");
  sash.el.setAttribute("aria-valuenow", String(a + b > 0 ? Math.round((100 * a) / (a + b)) : 50));
}

function arm(el: HTMLElement, controller: SashHost): void {
  el.dataset.wbSash = "";
  el.tabIndex = 0;
  el.setAttribute("role", "separator");
  el.addEventListener("keydown", (e) => {
    const sash = readSash(el);
    if (!sash || e.altKey || e.ctrlKey || e.metaKey) return;
    if (e.key === "Enter") {
      e.preventDefault();
      resetSash(sash, controller);
      return;
    }
    const delta = keyDelta(e.key, sash.axis, e.shiftKey);
    if (delta === null) return;
    e.preventDefault();
    dragSash(el, sash.axis, delta);
  });
  el.addEventListener("dblclick", () => {
    const sash = readSash(el);
    if (sash) resetSash(sash, controller);
  });
}

export function refreshSashes(root: HTMLElement, controller: SashHost): void {
  for (const el of root.querySelectorAll<HTMLElement>(".dv-sash")) {
    if (el.dataset.wbSash === undefined) arm(el, controller);
    const sash = readSash(el);
    if (sash) describe(sash, controller);
  }
}

export function watchSashes(root: HTMLElement, controller: SashHost): () => void {
  const observer = new MutationObserver(() => refreshSashes(root, controller));
  observer.observe(root, { childList: true, subtree: true });
  refreshSashes(root, controller);
  return () => observer.disconnect();
}
