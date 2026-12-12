import type { DockviewApi, DockviewGroupPanel } from "dockview-react";
import { groupConstraints } from "./controller";
import type { PaneSpec } from "./registry";

export interface Arrangement {
  place(api: DockviewApi, panes: readonly PaneSpec[]): void;
  size(api: DockviewApi): void;
  fits?: string;
  fit?(api: DockviewApi): boolean;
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
  whole: number;
}

export function fitHeight({ natural, rows, room, whole }: Fit): number {
  if (natural <= room) return natural;
  const cuts = rows.filter((r) => r <= room);
  return Math.max(cuts.length ? Math.max(...cuts) : (rows[0] ?? room), Math.min(whole, room));
}

export function measureFit(body: HTMLElement): Pick<Fit, "natural" | "rows"> | null {
  const content = body.querySelector<HTMLElement>(":scope > [data-fit]");
  if (!content || body.hidden) return null;
  const style = getComputedStyle(body);
  const inset = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
  const top = content.getBoundingClientRect().top;
  const rows = Array.from(content.querySelectorAll("[data-fit-row]"), (row) => Math.ceil(row.getBoundingClientRect().bottom - top + inset));
  return { natural: Math.ceil(content.getBoundingClientRect().height + inset), rows: [...new Set(rows)].sort((a, b) => a - b) };
}

function workRoom(api: DockviewApi): number {
  const initiatives = api.getPanel("initiatives") ? INITIATIVES_HEIGHT : 0;
  const work = api.getPanel("issues") || api.getPanel("prs") ? Math.max(WORK_MIN, Math.round(api.height * WORK_SHARE)) : 0;
  return api.height - initiatives - work;
}

const wholeFit = new WeakMap<DockviewApi, number>();

function fitNeeds(api: DockviewApi, group: DockviewGroupPanel): boolean | null {
  const body = group.element.querySelector<HTMLElement>("[data-pane='needs'] > .pane-body");
  const measured = body ? measureFit(body) : null;
  if (!body || !measured) return null;
  const chrome = group.api.height - body.clientHeight;
  const room = workRoom(api) - chrome;
  if (measured.natural <= room) wholeFit.set(api, measured.natural);
  const height = chrome + fitHeight({ ...measured, room, whole: wholeFit.get(api) ?? 0 });
  if (Math.abs(height - group.api.height) < 1) return false;
  group.api.setSize({ height });
  api.getPanel("initiatives")?.group.api.setSize({ height: INITIATIVES_HEIGHT });
  return true;
}

const STACKED: readonly Slot[] = [
  { id: "needs" },
  { id: "initiatives", below: "needs" },
  { id: "issues", below: "initiatives" },
  { id: "prs", right: "issues" },
];

export const stackedDispatch: Arrangement = {
  place(api, panes) {
    wholeFit.delete(api);
    placeSlots(api, panes, STACKED);
  },
  size(api) {
    const needs = api.getPanel("needs")?.group;
    if (needs && fitNeeds(api, needs) === null) needs.api.setSize({ height: Math.round(api.height * NEEDS_SHARE) });
    api.getPanel("initiatives")?.group.api.setSize({ height: INITIATIVES_HEIGHT });
    api.getPanel("issues")?.group.api.setSize({ width: Math.round(api.width * ISSUES_SHARE) });
  },
  fits: "needs",
  fit(api) {
    const needs = api.getPanel("needs")?.group;
    return needs?.panels.length === 1 && fitNeeds(api, needs) === true;
  },
};
