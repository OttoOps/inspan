import type { DockviewApi, DockviewGroupPanel } from "dockview-react";
import { groupConstraints } from "./controller";
import type { PaneSpec } from "./registry";

export type FitResult = "fitted" | "same" | "held";

export interface Arrangement {
  place(api: DockviewApi, panes: readonly PaneSpec[]): void;
  size(api: DockviewApi): void;
  fits?: string;
  fit?(api: DockviewApi, allow: (from: number, to: number) => boolean): FitResult;
}

export interface Slot {
  id: string;
  below?: string;
  right?: string;
}

export function placeSlots(api: DockviewApi, panes: readonly PaneSpec[], slots: readonly Slot[]): void {
  const byId = new Map(panes.map((p) => [p.id, p]));
  for (const slot of slots) {
    const spec = byId.get(slot.id);
    if (!spec) continue;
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
const INITIATIVES_HEIGHT = 168;
const WORK_MIN = 120;
const WORK_SHARE = 0.2;
export const ISSUES_SHARE = 1.24 / 2.24;

export interface Fit {
  natural: number;
  rows: readonly number[];
  room: number;
}

export function fitHeight({ natural, rows, room }: Fit): number {
  if (natural <= room) return natural;
  const cuts = rows.filter((r) => r <= room);
  return cuts.length ? Math.max(...cuts) : (rows[0] ?? room);
}

function layoutTop(el: HTMLElement): number {
  let y = 0;
  for (let n: Element | null = el; n instanceof HTMLElement; n = n.offsetParent) y += n.offsetTop;
  return y;
}

export function measureFit(body: HTMLElement): Omit<Fit, "room"> | null {
  const content = body.querySelector<HTMLElement>(":scope > [data-fit]");
  if (!content || body.hidden) return null;
  const style = getComputedStyle(body);
  const inset = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
  const top = layoutTop(content);
  const rows = new Map<number, number>();
  for (const row of content.querySelectorAll<HTMLElement>("[data-fit-row]")) {
    const at = layoutTop(row) - top;
    rows.set(at, Math.max(rows.get(at) ?? 0, at + row.offsetHeight + inset));
  }
  let floor = 0;
  const cuts = [...rows.keys()].sort((a, b) => a - b).map((at) => (floor = Math.max(floor, rows.get(at) ?? 0)));
  return { natural: Math.ceil(content.getBoundingClientRect().height + inset), rows: [...new Set(cuts)] };
}

export const ROOM_EVENT = "fitroom";

export function setRoom(body: HTMLElement, room: number | null): void {
  const next = room === null ? undefined : String(Math.floor(room));
  if (body.dataset.room === next) return;
  if (next === undefined) delete body.dataset.room;
  else body.dataset.room = next;
  body.dispatchEvent(new Event(ROOM_EVENT));
}

function workRoom(api: DockviewApi): number {
  return api.getPanel("issues") || api.getPanel("prs") ? Math.max(WORK_MIN, Math.round(api.height * WORK_SHARE)) : 0;
}

function fitNeeds(api: DockviewApi, group: DockviewGroupPanel, allow?: (from: number, to: number) => boolean): FitResult | null {
  const body = group.element.querySelector<HTMLElement>("[data-pane='needs'] > .pane-body");
  if (!body) return null;
  const chrome = group.api.height - body.clientHeight;
  const below = api.getPanel("initiatives")?.group;
  const free = api.height - workRoom(api) - chrome;
  const room = free - (below ? INITIATIVES_HEIGHT : 0);
  setRoom(body, free - (below?.minimumHeight ?? 0));
  const measured = measureFit(body);
  if (!measured) return null;
  const height = chrome + fitHeight({ ...measured, room });
  const initiatives = below ? Math.max(below.minimumHeight, Math.min(INITIATIVES_HEIGHT, api.height - workRoom(api) - height)) : 0;
  if (Math.abs(height - group.api.height) < 1 && (!below || Math.abs(initiatives - below.api.height) < 1)) return "same";
  if (allow && !allow(group.api.height, height)) return "held";
  group.api.setSize({ height });
  below?.api.setSize({ height: initiatives });
  return "fitted";
}

const STACKED: readonly Slot[] = [
  { id: "needs" },
  { id: "initiatives", below: "needs" },
  { id: "issues", below: "initiatives" },
  { id: "prs", right: "issues" },
];

export const stackedDispatch: Arrangement = {
  place(api, panes) {
    placeSlots(api, panes, STACKED);
  },
  size(api) {
    const needs = api.getPanel("needs")?.group;
    if (!needs || fitNeeds(api, needs) === null) {
      needs?.api.setSize({ height: Math.round(api.height * NEEDS_SHARE) });
      api.getPanel("initiatives")?.group.api.setSize({ height: INITIATIVES_HEIGHT });
    }
    api.getPanel("issues")?.group.api.setSize({ width: Math.round(api.width * ISSUES_SHARE) });
  },
  fits: "needs",
  fit(api, allow) {
    const needs = api.getPanel("needs")?.group;
    if (needs?.panels.length === 1) return fitNeeds(api, needs, allow) || "same";
    const body = needs?.element.querySelector<HTMLElement>("[data-pane='needs'] > .pane-body");
    if (body) setRoom(body, null);
    return "same";
  },
};
