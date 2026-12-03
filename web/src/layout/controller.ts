import type { DockviewApi, DockviewGroupPanel } from "dockview-react";
import { COLLAPSED_SIZE, type PaneConstraints, type PaneSpec } from "./registry";

export type Axis = "width" | "height";

interface Folded {
  axis: Axis;
  size: number;
  prior?: Folded | undefined;
  row?: boolean;
}

interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

const UNBOUNDED = Number.MAX_SAFE_INTEGER;

export function groupConstraints(c: PaneConstraints) {
  return {
    minimumWidth: c.minimumWidth,
    minimumHeight: c.minimumHeight,
    maximumWidth: c.maximumWidth ?? UNBOUNDED,
    maximumHeight: c.maximumHeight ?? UNBOUNDED,
  };
}

export function foldAxis(group: DockviewGroupPanel): Axis | null {
  const split = group.element.closest(".dv-split-view-container");
  const views = split?.querySelector(":scope > .dv-view-container")?.children.length ?? 0;
  if (!split || views < 2) return null;
  return split.classList.contains("dv-vertical") ? "height" : "width";
}

function paneIdsIn(el: Element): string[] {
  return Array.from(el.querySelectorAll<HTMLElement>("[data-pane]"), (pane) => pane.dataset.pane ?? "").filter(Boolean);
}

export class WorkbenchController {
  private api: DockviewApi | null = null;
  private readonly specs: ReadonlyMap<string, PaneSpec>;
  private readonly folded = new Map<string, Folded>();
  private maximizedId: string | null = null;
  private defaults = new Map<string, Rect>();
  private readonly listeners = new Set<() => void>();
  private readonly disposables: { dispose(): void }[] = [];

  constructor(panes: readonly PaneSpec[]) {
    this.specs = new Map(panes.map((p) => [p.id, p]));
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  private emit(): void {
    for (const listener of this.listeners) listener();
  }

  attach(api: DockviewApi): void {
    this.api = api;
    this.disposables.push(
      api.onDidMaximizedGroupChange((e) => {
        const id = e.group.activePanel?.id ?? null;
        const spec = id ? this.specs.get(id) : undefined;
        this.maximizedId = e.isMaximized ? id : null;
        if (e.isMaximized) e.group.api.setConstraints({ maximumWidth: UNBOUNDED, maximumHeight: UNBOUNDED });
        else if (spec) e.group.api.setConstraints(groupConstraints(spec.constraints));
        this.emit();
      }),
      api.onDidAddPanel(() => this.syncHeaders()),
      api.onDidRemovePanel(() => this.syncHeaders()),
      api.onDidAddGroup(() => this.syncHeaders()),
    );
  }

  dispose(): void {
    for (const d of this.disposables.splice(0)) d.dispose();
    this.api = null;
  }

  syncHeaders(): void {
    for (const group of this.api?.groups ?? []) {
      group.header.hidden = group.panels.length <= 1;
    }
  }

  foldedAxis(id: string): Axis | null {
    return this.folded.get(id)?.axis ?? null;
  }

  private hasOpenSibling(view: Element | null, axis: Axis): boolean {
    const views = view?.parentElement?.children;
    if (!view || !views) return false;
    return Array.from(views).some((other) => {
      if (other === view) return false;
      const panes = paneIdsIn(other);
      return panes.length === 0 || panes.some((pane) => this.canGrow(pane, axis));
    });
  }

  private canGrow(id: string, axis: Axis): boolean {
    const c = this.specs.get(id)?.constraints;
    const cap = axis === "height" ? c?.maximumHeight : c?.maximumWidth;
    return this.foldedAxis(id) !== axis && cap === undefined;
  }

  private rowOf(group: DockviewGroupPanel): { members: string[]; view: Element | null } | null {
    const split = group.element.closest(".dv-split-view-container");
    if (!split?.classList.contains("dv-horizontal")) return null;
    const view = split.closest(".dv-view");
    if (!view?.parentElement?.parentElement?.classList.contains("dv-vertical")) return null;
    return { members: paneIdsIn(split), view };
  }

  canCollapse(id: string): boolean {
    const group = this.api?.getPanel(id)?.group;
    const axis = group ? foldAxis(group) : null;
    if (!group || !axis) return false;
    if (this.hasOpenSibling(group.element.closest(".dv-view"), axis)) return true;
    const row = axis === "width" ? this.rowOf(group) : null;
    return row !== null && this.hasOpenSibling(row.view, "height");
  }

  isMaximized(id: string): boolean {
    return this.maximizedId === id;
  }

  anyMaximized(): boolean {
    return this.maximizedId !== null;
  }

  private fold(id: string, fold: Folded, constraints: object, size: { width?: number; height?: number } | null): void {
    const group = this.api?.getPanel(id)?.group;
    if (!group) return;
    this.folded.set(id, fold);
    group.api.setConstraints(constraints);
    if (size) group.api.setSize(size);
  }

  private railConstraints(id: string, axis: Axis) {
    const base = groupConstraints(this.specs.get(id)?.constraints ?? { minimumWidth: 0, minimumHeight: 0 });
    return axis === "height"
      ? { ...base, minimumHeight: COLLAPSED_SIZE, maximumHeight: COLLAPSED_SIZE }
      : { ...base, minimumWidth: COLLAPSED_SIZE, maximumWidth: COLLAPSED_SIZE };
  }

  collapse(id: string): void {
    const panel = this.api?.getPanel(id);
    if (!panel || this.folded.has(id) || !this.canCollapse(id)) return;
    if (panel.api.isMaximized()) panel.api.exitMaximized();
    const group = panel.group;
    const axis = foldAxis(group);
    if (!axis) return;
    if (this.hasOpenSibling(group.element.closest(".dv-view"), axis)) {
      const size = axis === "height" ? group.api.height : group.api.width;
      this.fold(id, { axis, size }, this.railConstraints(id, axis), { [axis]: COLLAPSED_SIZE });
    } else {
      const row = this.rowOf(group);
      if (!row) return;
      const height = group.api.height;
      for (const member of row.members) {
        const prior = this.folded.get(member);
        this.fold(member, { axis: "height", size: height, prior, row: true }, this.railConstraints(member, "height"), null);
      }
      group.api.setSize({ height: COLLAPSED_SIZE });
    }
    this.emit();
  }

  expand(id: string): void {
    const panel = this.api?.getPanel(id);
    const fold = this.folded.get(id);
    const spec = this.specs.get(id);
    if (!panel || !fold || !spec) return;
    const row = fold.row ? this.rowOf(panel.group) : null;
    for (const member of row?.members ?? []) {
      const prior = this.folded.get(member)?.prior;
      if (member === id || !prior) {
        this.folded.delete(member);
        this.api?.getPanel(member)?.group.api.setConstraints(groupConstraints(this.specs.get(member)?.constraints ?? spec.constraints));
      } else {
        this.fold(member, prior, this.railConstraints(member, prior.axis), null);
      }
    }
    this.folded.delete(id);
    panel.group.api.setConstraints(groupConstraints(spec.constraints));
    panel.group.api.setSize({ [fold.axis]: fold.size });
    if (fold.prior) panel.group.api.setSize({ [fold.prior.axis]: fold.prior.size });
    this.emit();
  }

  toggleCollapse(id: string): void {
    if (this.folded.has(id)) this.expand(id);
    else this.collapse(id);
  }

  maximize(id: string): void {
    const panel = this.api?.getPanel(id);
    if (!panel) return;
    this.expand(id);
    panel.api.maximize();
  }

  restore(): boolean {
    if (!this.api?.hasMaximizedGroup()) return false;
    this.api.exitMaximizedGroup();
    return true;
  }

  toggleMaximize(id: string): void {
    if (this.isMaximized(id)) this.restore();
    else this.maximize(id);
  }

  reveal(id: string): void {
    const panel = this.api?.getPanel(id);
    if (!panel) return;
    if (this.maximizedId && this.maximizedId !== id) this.restore();
    this.expand(id);
    panel.api.setActive();
  }

  private rects(): Map<string, Rect> {
    const out = new Map<string, Rect>();
    const api = this.api;
    if (!api || api.width === 0 || api.height === 0) return out;
    const root = api.panels[0]?.group.element.closest(".dv-dockview")?.getBoundingClientRect();
    if (!root) return out;
    for (const panel of api.panels) {
      const r = panel.group.element.getBoundingClientRect();
      out.set(panel.id, { x: r.left - root.left, y: r.top - root.top, w: r.width, h: r.height });
    }
    return out;
  }

  recordDefaults(): void {
    this.defaults = this.rects();
  }

  defaultExtent(ids: readonly string[], axis: Axis): number | null {
    let start = Infinity;
    let end = -Infinity;
    for (const id of ids) {
      const r = this.defaults.get(id);
      if (!r) return null;
      const [a, b] = axis === "width" ? [r.x, r.x + r.w] : [r.y, r.y + r.h];
      start = Math.min(start, a);
      end = Math.max(end, b);
    }
    return end > start ? end - start : null;
  }

  titleOf(id: string): string {
    return this.specs.get(id)?.title ?? id;
  }
}
