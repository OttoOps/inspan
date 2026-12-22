import type { DockviewApi, DockviewGroupPanel } from "dockview-react";
import { groupConstraints, stackConstraints } from "./controller";
import type { PaneSpec } from "./registry";

export type FitResult = "fitted" | "same" | "held";

export interface Arrangement {
  place(api: DockviewApi, panes: readonly PaneSpec[]): void;
  adopt?(api: DockviewApi, panes: readonly PaneSpec[]): void;
  size(api: DockviewApi): void;
  fits?: string;
  fit?(api: DockviewApi, allow?: (from: number, to: number) => boolean): FitResult;
}

export interface Slot {
  id: string;
  below?: string;
  right?: string;
  behind?: string;
}

export function placeSlots(api: DockviewApi, panes: readonly PaneSpec[], slots: readonly Slot[]): void {
  const byId = new Map(panes.map((p) => [p.id, p]));
  const standIns = new Map<string, string>();
  for (const slot of slots) {
    if (slot.behind && !api.getPanel(slot.behind) && api.getPanel(slot.id) && !standIns.has(slot.behind)) standIns.set(slot.behind, slot.id);
  }
  for (const slot of slots) {
    const spec = byId.get(slot.id);
    if (!spec || api.getPanel(spec.id)) continue;
    if (slot.behind) {
      const anchor = api.getPanel(slot.behind) ? slot.behind : standIns.get(slot.behind);
      if (anchor) {
        const panel = api.addPanel({ id: spec.id, component: spec.id, title: spec.title, position: { referencePanel: anchor, direction: "within" }, inactive: true });
        panel.group.api.setConstraints(stackConstraints(panel.group.panels.flatMap((p) => byId.get(p.id) ?? [])));
        continue;
      }
      standIns.set(slot.behind, spec.id);
    }
    const reference = slot.below ?? slot.right;
    const position =
      reference && api.getPanel(reference)
        ? { referencePanel: reference, direction: slot.below ? ("below" as const) : ("right" as const) }
        : undefined;
    const panel = api.addPanel({ id: spec.id, component: spec.id, title: spec.title, position });
    panel.group.api.setConstraints(groupConstraints(spec.constraints));
  }
}

const NEEDS_SHARE = 0.34;
const GLANCE_NEEDS_SHARE = 0.6;
const INITIATIVES_HEIGHT = 168;
const INITIATIVES_WHOLE = 320;
const WORK_EASY = 206;
const WORK_MIN = 120;
export const ISSUES_SHARE = 1.24 / 2.24;

export interface Fit {
  natural: number;
  rows: readonly number[];
  room: number;
}

export interface Measured {
  natural: number;
  rows: readonly number[];
  first: number;
  keep?: number;
}

export function fitHeight({ natural, rows, room }: Fit): number {
  if (natural <= room) return natural;
  const cuts = rows.filter((r) => r <= room);
  return cuts.length ? Math.max(...cuts) : (rows[0] ?? room);
}

export function layoutTop(el: HTMLElement): number {
  let y = 0;
  for (let n: Element | null = el; n instanceof HTMLElement; n = n.offsetParent) y += n.offsetTop;
  return y;
}

export function measureFit(body: HTMLElement): Measured | null {
  const content = body.querySelector<HTMLElement>(":scope > [data-fit]");
  if (!content || body.hidden) return null;
  body.dataset.fitting = "";
  try {
    return measureRows(body, content);
  } finally {
    delete body.dataset.fitting;
  }
}

function measureRows(body: HTMLElement, content: HTMLElement): Measured {
  const style = getComputedStyle(body);
  const inset = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
  const top = layoutTop(content);
  const rows = new Map<number, number>();
  const firsts: HTMLElement[] = [];
  let lead = Infinity;
  let head: number | null = null;
  for (const row of content.querySelectorAll<HTMLElement>("[data-fit-row]")) {
    if (!row.offsetParent) continue;
    const at = layoutTop(row) - top;
    const bottom = at + row.offsetHeight + inset;
    if (row.dataset.fitRow === "head") {
      head ??= bottom;
      continue;
    }
    rows.set(at, Math.max(rows.get(at) ?? 0, bottom));
    if (at < lead) {
      lead = at;
      firsts.length = 0;
    }
    if (at === lead) firsts.push(row);
  }
  const marked = content.querySelector<HTMLElement>("[data-fit-lead]");
  const leads = marked?.offsetParent ? [marked] : firsts;
  let keep = 0;
  for (const row of leads)
    for (const el of row.querySelectorAll<HTMLElement>("[data-fit-keep]"))
      if (el.offsetParent) keep = Math.max(keep, layoutTop(el) - top + el.offsetHeight + inset);
  let floor = 0;
  const cuts = [...rows.keys()].sort((a, b) => a - b).map((at) => (floor = Math.max(floor, rows.get(at) ?? 0)));
  const through = content.querySelector<HTMLElement>("[data-fit-through]");
  const bottom = through?.offsetParent ? layoutTop(through) - top + through.offsetHeight : content.getBoundingClientRect().height;
  const natural = Math.ceil(bottom + inset);
  const first = Math.ceil(cuts[0] ?? head ?? natural);
  return { natural, rows: [...new Set(cuts)], first, keep: keep ? (leads === firsts ? Math.min(first, Math.ceil(keep)) : Math.ceil(keep)) : first };
}

export const ROOM_EVENT = "fitroom";

export function setRoom(body: HTMLElement, room: number | null): void {
  const next = room === null ? undefined : String(Math.floor(room));
  if (body.dataset.room === next) return;
  if (next === undefined) delete body.dataset.room;
  else body.dataset.room = next;
  body.dispatchEvent(new Event(ROOM_EVENT));
}

export interface Plan {
  height: number;
  needs: Measured;
  initiatives: { measured: Measured | null; min: number; max: number } | null;
  work: number;
}

export interface Sizes {
  needs: number;
  initiatives: number;
}

export function planStack({ height, needs, initiatives, work }: Plan): Sizes {
  const below = initiatives ? Math.min(initiatives.max, Math.max(initiatives.min, initiatives.measured?.first ?? initiatives.min)) : 0;
  if (needs.first + below + work > height) {
    const least = initiatives?.min ?? 0;
    const yielded = Math.max(needs.keep ?? needs.first, Math.min(needs.first, height - below - work));
    const top = Math.min(yielded, height - least - WORK_MIN);
    return { needs: top, initiatives: initiatives ? Math.max(least, Math.min(height - top - work, height - top - WORK_MIN)) : 0 };
  }
  const needsHeight = Math.max(needs.first, fitHeight({ natural: needs.natural, rows: needs.rows, room: height - below - work }));
  if (!initiatives) return { needs: needsHeight, initiatives: 0 };
  const spare = Math.min(INITIATIVES_WHOLE, initiatives.max, height - needsHeight - Math.max(work, WORK_EASY));
  const whole = initiatives.measured?.natural;
  if (whole !== undefined && whole <= spare) return { needs: needsHeight, initiatives: Math.max(below, whole) };
  const target = whole !== undefined && whole <= INITIATIVES_WHOLE ? Math.max(INITIATIVES_HEIGHT, spare) : INITIATIVES_HEIGHT;
  const room = Math.min(target, initiatives.max, height - needsHeight - work);
  const fitted = initiatives.measured ? fitHeight({ natural: initiatives.measured.natural, rows: initiatives.measured.rows, room }) : room;
  return { needs: needsHeight, initiatives: Math.max(below, Math.min(fitted, room)) };
}

export interface GlancePlan {
  height: number;
  needs: Measured;
  least: number;
  below?: number;
}

export function glanceCap(height: number, least: number, keep = 0, below = height): number {
  return Math.min(height - least, Math.max(keep, Math.round(height * GLANCE_NEEDS_SHARE), height - below));
}

export function planGlance({ height, needs, least, below }: GlancePlan): Sizes {
  const keep = needs.keep ?? needs.first;
  const cap = glanceCap(height, least, keep, below);
  const top = needs.natural <= cap ? needs.natural : Math.min(cap, Math.max(keep, fitHeight({ natural: needs.natural, rows: needs.rows, room: cap })));
  return { needs: top, initiatives: Math.max(0, height - top) };
}

function bodyOf(group: DockviewGroupPanel, id: string): HTMLElement | null {
  return group.panels.length === 1 ? group.element.querySelector<HTMLElement>(`[data-pane='${id}'] > .pane-body`) : null;
}

function wholeHeight(group: DockviewGroupPanel | undefined, id: string): number | undefined {
  if (group?.activePanel?.id !== id) return undefined;
  const body = group.element.querySelector<HTMLElement>(`[data-pane='${id}'] > .pane-body`);
  const m = body ? measureFit(body) : null;
  return body && m ? chromeOf(group, body) + m.natural : undefined;
}

function chromeOf(group: DockviewGroupPanel, body: HTMLElement): number {
  return group.api.height - body.clientHeight;
}

function plus(chrome: number, m: Measured): Measured {
  return { natural: m.natural + chrome, rows: m.rows.map((r) => r + chrome), first: m.first + chrome, keep: (m.keep ?? m.first) + chrome };
}

function workFloor(api: DockviewApi): number {
  let floor = 0;
  for (const id of ["issues", "prs"]) {
    const group = api.getPanel(id)?.group;
    if (!group) continue;
    const body = bodyOf(group, id);
    const m = body ? measureFit(body) : null;
    floor = Math.max(floor, WORK_MIN, body && m ? chromeOf(group, body) + m.first : group.minimumHeight);
  }
  return floor;
}

function planBelow(api: DockviewApi, below: DockviewGroupPanel | undefined, chrome: number, measured: Measured, work: number): Sizes {
  const initBody = below ? bodyOf(below, "initiatives") : null;
  const initMeasured = below && initBody ? measureFit(initBody) : null;
  return planStack({
    height: api.height,
    needs: plus(chrome, measured),
    initiatives: below
      ? { measured: initBody && initMeasured ? plus(chromeOf(below, initBody), initMeasured) : null, min: below.minimumHeight, max: below.maximumHeight }
      : null,
    work,
  });
}

const roomView = new WeakMap<HTMLElement, string>();
const pointed = new WeakMap<Document, Element | null>();

function pointedKeep(doc: Document): Element | null {
  if (!pointed.has(doc)) {
    pointed.set(doc, null);
    const at = (e: PointerEvent) => pointed.set(doc, e.target instanceof Element ? e.target.closest("[data-fit-keep]") : null);
    doc.addEventListener("pointermove", at, { capture: true, passive: true });
    doc.addEventListener("pointerdown", at, { capture: true, passive: true });
    doc.addEventListener("pointerout", (e) => {
      if (!e.relatedTarget) pointed.set(doc, null);
    });
    const away = () => pointed.set(doc, null);
    doc.defaultView?.addEventListener("blur", away);
    doc.addEventListener("visibilitychange", () => {
      if (doc.visibilityState === "hidden") away();
    });
  }
  return pointed.get(doc) ?? null;
}

type Stack = "stacked" | "glance";

function fitStack(api: DockviewApi, group: DockviewGroupPanel, allow?: (from: number, to: number) => boolean, stack: Stack = "stacked"): FitResult | null {
  const body = group.element.querySelector<HTMLElement>("[data-pane='needs'] > .pane-body");
  if (!body) return null;
  const chrome = chromeOf(group, body);
  const below = api.getPanel("initiatives")?.group;
  const glance = stack === "glance";
  const work = glance ? 0 : workFloor(api);
  const least = below?.minimumHeight ?? 0;
  const whole = glance ? wholeHeight(below, "initiatives") : undefined;
  const room = (glance ? glanceCap(api.height, least, 0, whole) : api.height - work - least) - chrome;
  const was = body.dataset.room;
  const view = body.ownerDocument.defaultView;
  const size = view ? `${view.innerWidth}x${view.innerHeight}` : "";
  const live = roomView.get(body) === size;
  const keep = pointedKeep(body.ownerDocument);
  const doc = body.ownerDocument;
  const using = (doc.hasFocus() && body.contains(doc.activeElement)) || (!!keep && body.contains(keep));
  if (allow && live && was !== undefined && Math.floor(room) !== Number(was) && using) return "held";
  roomView.set(body, size);
  setRoom(body, room);
  const measured = measureFit(body);
  if (!measured) return null;
  const sizes = glance ? planGlance({ height: api.height, needs: plus(chrome, measured), least, below: whole }) : planBelow(api, below, chrome, measured, work);
  if (Math.abs(sizes.needs - group.api.height) < 1 && (!below || Math.abs(sizes.initiatives - below.api.height) < 1)) return "same";
  if (allow && !allow(group.api.height, sizes.needs)) return "held";
  group.api.setSize({ height: sizes.needs });
  below?.api.setSize({ height: sizes.initiatives });
  return "fitted";
}

const STACKED: readonly Slot[] = [
  { id: "needs" },
  { id: "initiatives", below: "needs" },
  { id: "issues", below: "initiatives" },
  { id: "prs", right: "issues" },
];

function needsFit(stack: Stack): Pick<Arrangement, "fits" | "fit"> {
  return {
    fits: "needs",
    fit(api, allow) {
      const needs = api.getPanel("needs")?.group;
      if (needs?.panels.length === 1) return fitStack(api, needs, allow, stack) || "same";
      const body = needs?.element.querySelector<HTMLElement>("[data-pane='needs'] > .pane-body");
      if (body) setRoom(body, null);
      return "same";
    },
  };
}

const GLANCE: readonly Slot[] = [
  { id: "needs" },
  { id: "initiatives", below: "needs" },
  { id: "issues", behind: "initiatives", below: "needs" },
  { id: "prs", behind: "initiatives" },
];

export const glanceDispatch: Arrangement = {
  place(api, panes) {
    placeSlots(api, panes, GLANCE);
  },
  adopt(api, panes) {
    placeSlots(api, panes, GLANCE.filter((s) => s.behind));
  },
  size(api) {
    const needs = api.getPanel("needs")?.group;
    if (!needs || fitStack(api, needs, undefined, "glance") === null) needs?.api.setSize({ height: needs.minimumHeight });
  },
  ...needsFit("glance"),
};

export const stackedDispatch: Arrangement = {
  place(api, panes) {
    placeSlots(api, panes, STACKED);
  },
  size(api) {
    const needs = api.getPanel("needs")?.group;
    if (!needs || fitStack(api, needs) === null) {
      needs?.api.setSize({ height: Math.round(api.height * NEEDS_SHARE) });
      api.getPanel("initiatives")?.group.api.setSize({ height: INITIATIVES_HEIGHT });
    }
    api.getPanel("issues")?.group.api.setSize({ width: Math.round(api.width * ISSUES_SHARE) });
  },
  ...needsFit("stacked"),
};
