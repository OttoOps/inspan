import type { DockviewApi, DockviewGroupPanel, IDockviewGroupPanel } from "dockview-react";
import { COARSE_POINTER, COLLAPSED_SIZE, type PaneConstraints, type PaneSpec } from "./registry";

export type Axis = "width" | "height";

interface Folded {
  axis: Axis;
  size: number;
  prior?: Folded | undefined;
  row?: boolean;
}

export type FoldState = { id: string; fold: Folded; width: number; height: number }[];

interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface PaneFitter {
  fits(id: string): boolean;
  request(): void;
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

export function stackConstraints(specs: readonly PaneSpec[]) {
  const caps = (pick: (c: PaneConstraints) => number | undefined) => {
    const values = specs.map((s) => pick(s.constraints));
    return values.some((v) => v === undefined) ? undefined : Math.max(...(values as number[]));
  };
  return groupConstraints({
    minimumWidth: Math.max(0, ...specs.map((s) => s.constraints.minimumWidth)),
    minimumHeight: Math.max(0, ...specs.map((s) => s.constraints.minimumHeight)),
    maximumWidth: caps((c) => c.maximumWidth),
    maximumHeight: caps((c) => c.maximumHeight),
  });
}

export function foldAxis(group: DockviewGroupPanel): Axis | null {
  const split = group.element.closest(".dv-split-view-container");
  const views = split?.querySelector(":scope > .dv-view-container")?.children.length ?? 0;
  if (!split || views < 2) return null;
  return split.classList.contains("dv-vertical") ? "height" : "width";
}

function watchPointer(changed: () => void): { dispose(): void } {
  const query = typeof window !== "undefined" && typeof window.matchMedia === "function" ? window.matchMedia(COARSE_POINTER) : null;
  query?.addEventListener("change", changed);
  return { dispose: () => query?.removeEventListener("change", changed) };
}

function paneIdsIn(el: Element): string[] {
  return Array.from(el.querySelectorAll<HTMLElement>("[data-pane]"), (pane) => pane.dataset.pane ?? "").filter(Boolean);
}

export class WorkbenchController {
  private api: DockviewApi | null = null;
  private readonly specs: ReadonlyMap<string, PaneSpec>;
  private readonly folded = new Map<string, Folded>();
  private maximizedGroup: string | null = null;
  private editing = false;
  private shown = new Set<string>();
  private defaults = new Map<string, Rect>();
  private readonly listeners = new Set<() => void>();
  private readonly disposables: { dispose(): void }[] = [];
  private readonly scrolls = new Map<string, number>();
  private readonly releases = new Set<() => void>();
  private fitter: PaneFitter | null = null;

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
        this.maximizedGroup = e.isMaximized ? e.group.id : null;
        if (e.isMaximized) e.group.api.setConstraints({ maximumWidth: UNBOUNDED, maximumHeight: UNBOUNDED });
        else this.constrain(e.group);
        this.emit();
      }),
      api.onDidAddPanel(() => this.sync()),
      api.onDidRemovePanel(() => this.sync()),
      api.onDidMovePanel(() => this.sync()),
      api.onDidAddGroup(() => this.syncHeaders()),
      api.onDidLayoutFromJSON(() => this.sync()),
      api.onDidActivePanelChange(() => this.emit()),
      watchPointer(() => this.refresh()),
    );
    this.sync();
  }

  attachFitter(fitter: PaneFitter): () => void {
    this.fitter = fitter;
    return () => {
      if (this.fitter !== fitter) return;
      this.fitter = null;
      this.release();
    };
  }

  fits(id: string): boolean {
    return this.fitter?.fits(id) ?? false;
  }

  releaseWithFit(release: () => void): () => void {
    this.releases.add(release);
    this.fitter?.request();
    return () => {
      this.releases.delete(release);
    };
  }

  awaitsFit(): boolean {
    return this.releases.size > 0;
  }

  release(): void {
    const waiting = [...this.releases];
    this.releases.clear();
    for (const release of waiting) release();
  }

  private refresh(): void {
    for (const [id, fold] of this.folded) this.api?.getPanel(id)?.group.api.setConstraints(this.railConstraints(id, fold.axis));
    this.sync();
  }

  private constrain(group: IDockviewGroupPanel): void {
    const specs = group.panels.flatMap((p) => this.specs.get(p.id) ?? []);
    if (specs.length > 0) group.api.setConstraints(stackConstraints(specs));
  }

  private sync(): void {
    const api = this.api;
    if (!api) return;
    for (const group of api.groups) {
      if (group.panels.some((p) => this.folded.has(p.id)) || group.api.isMaximized()) continue;
      this.constrain(group);
    }
    this.syncHeaders();
    const shown = new Set(api.panels.map((p) => p.id));
    for (const id of this.folded.keys()) if (!shown.has(id)) this.folded.delete(id);
    this.shown = shown;
    this.emit();
  }

  reset(): void {
    this.folded.clear();
    this.maximizedGroup = null;
  }

  dispose(): void {
    for (const d of this.disposables.splice(0)) d.dispose();
    this.api = null;
  }

  syncHeaders(): void {
    for (const group of this.api?.groups ?? []) {
      group.header.hidden = !this.editing && group.panels.length <= 1;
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

  isEditing(): boolean {
    return this.editing;
  }

  setEditing(on: boolean): void {
    if (on === this.editing) return;
    if (on) {
      this.restore();
      for (const id of [...this.folded.keys()]) this.expand(id);
    }
    this.editing = on;
    this.syncHeaders();
    this.emit();
  }

  frontOf(id: string): string | null {
    return this.api?.getPanel(id)?.group.activePanel?.id ?? null;
  }

  isShown(id: string): boolean {
    return this.shown.has(id);
  }

  canHide(id: string): boolean {
    return this.shown.has(id) && this.shown.size > 1;
  }

  hide(id: string): boolean {
    const panel = this.api?.getPanel(id);
    if (!this.api || !panel || !this.canHide(id)) return false;
    this.folded.delete(id);
    this.api.removePanel(panel);
    return true;
  }

  show(id: string): boolean {
    const spec = this.specs.get(id);
    if (!this.api || !spec || this.api.getPanel(id)) return false;
    const widest = this.api.groups.reduce<IDockviewGroupPanel | null>((best, g) => (g.api.width > (best?.api.width ?? -1) ? g : best), null);
    const need = widest ? Math.max(spec.constraints.minimumWidth, ...widest.panels.map((p) => this.specs.get(p.id)?.constraints.minimumWidth ?? 0)) : 0;
    const position = widest ? { referenceGroup: widest, direction: widest.api.width / 2 >= need ? ("right" as const) : ("within" as const) } : undefined;
    const panel = this.api.addPanel({ id, component: id, title: spec.title, position });
    this.constrain(panel.group);
    return true;
  }

  canCollapse(id: string): boolean {
    if (this.editing) return false;
    const group = this.api?.getPanel(id)?.group;
    const axis = group && group.panels.length === 1 ? foldAxis(group) : null;
    if (!group || !axis) return false;
    if (this.hasOpenSibling(group.element.closest(".dv-view"), axis)) return true;
    const row = axis === "width" ? this.rowOf(group) : null;
    return row !== null && this.hasOpenSibling(row.view, "height");
  }

  scrollOf(id: string): number {
    return this.scrolls.get(id) ?? 0;
  }

  keepScroll(id: string, top: number): void {
    this.scrolls.set(id, top);
  }

  isMaximized(id: string): boolean {
    return this.maximizedGroup !== null && this.api?.getPanel(id)?.group.id === this.maximizedGroup;
  }

  anyMaximized(): boolean {
    return this.maximizedGroup !== null;
  }

  activate(id: string): void {
    this.api?.getPanel(id)?.api.setActive();
  }

  maximizedPane(): string | null {
    if (this.maximizedGroup === null) return null;
    return this.api?.groups.find((g) => g.id === this.maximizedGroup)?.activePanel?.id ?? null;
  }

  foldedSizes(): { id: string; size: number; row: boolean }[] {
    const out: { id: string; size: number; row: boolean }[] = [];
    for (const [id, outer] of this.folded) {
      for (let fold: Folded | undefined = outer; fold; fold = fold.prior) out.push({ id, size: fold.size, row: fold.row === true });
    }
    return out;
  }

  foldState(id: string): FoldState | null {
    const group = this.api?.getPanel(id)?.group;
    const fold = this.folded.get(id);
    if (!group || !fold) return null;
    const members = fold.row ? (this.rowOf(group)?.members ?? [id]) : [id];
    return members.flatMap((member) => {
      const api = this.api?.getPanel(member)?.group.api;
      const f = this.folded.get(member);
      return api && f ? [{ id: member, fold: f, width: api.width, height: api.height }] : [];
    });
  }

  refold(state: FoldState): void {
    for (const s of state) this.fold(s.id, s.fold, this.railConstraints(s.id, s.fold.axis), null);
    for (const s of state) this.api?.getPanel(s.id)?.group.api.setSize({ width: s.width, height: s.height });
    this.emit();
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
    this.constrain(panel.group);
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

  bringBack(id: string, from: EventTarget | null): boolean {
    const panel = this.api?.getPanel(id);
    const group = panel?.group;
    const front = group?.activePanel;
    if (!panel || !group || !front || front === panel || this.editing || this.anyMaximized()) return false;
    const doc = group.element.ownerDocument;
    if (!(from instanceof Node) || !(group.element.contains(from) || from === doc.body)) return false;
    const tab = front.view.tab.element.closest<HTMLElement>('[role="tab"]');
    panel.api.setActive();
    tab?.focus();
    return true;
  }

  reveal(id: string): void {
    const panel = this.api?.getPanel(id);
    if (!panel) return;
    if (this.anyMaximized() && !this.isMaximized(id)) this.restore();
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
