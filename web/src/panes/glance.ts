import { cardKey } from "../api/board";
import type { GlanceRow, Kept } from "./initiatives";

export const STATES = ["moving", "blocked", "stalled", "needs", "waiting", "done"] as const;
export type GlanceState = typeof STATES[number];

export function glanceState(row: GlanceRow): GlanceState {
  const { mark, word } = row;
  if (mark === "fail") return "blocked";
  if (mark === "need") return "needs";
  if (row.stall || row.sig?.kind === "stalled") return "stalled";
  if (row.motion || row.launching) return "moving";
  if (mark === "pause" || row.sig?.kind === "silent") return "stalled";
  return word === "Completed" ? "done" : "waiting";
}

export type GlanceScope = "all" | "current";
export type GlanceList = GlanceScope | GlanceState | "workers" | "tickets";

export const STATUS_LABEL: Record<GlanceState, string> = {
  moving: "moving", blocked: "blocked", stalled: "stalled", needs: "need you", waiting: "waiting", done: "done",
};

function counted<T>(items: Kept<T>[]) {
  return { items, count: items.filter((s) => !s.gone).length };
}

export function glancePortfolio(body: Kept<GlanceRow>[], foot: Kept<GlanceRow>[], live: GlanceRow[] | null, chosen: GlanceScope | null) {
  const slots = [...body, ...foot];
  const work = (scope: "tickets" | "workers") => {
    const latest = live && new Map(live.flatMap(row => row[scope].map(link => [link.key, link] as const)));
    return counted(slots.flatMap(({ x, gone }) => x[scope].map(link => {
      const target = latest?.get(link.key)?.target ?? link.target;
      return {
        key: link.key, x: { ...link, target, label: `${x.name} · ${link.label}` },
        gone: latest ? !latest.has(link.key) : gone,
      };
    })));
  };
  const tickets = work("tickets");
  const workers = work("workers");
  const changed = live && new Map(live.map(row => [row.id, row]));
  const current = counted(slots.filter(({ x }) => x.current).map(slot =>
    changed && !changed.get(slot.key)?.current ? { ...slot, gone: true } : slot
  ));
  const all = counted(slots);
  const scope = chosen ?? (current.items.length || !slots.length ? "current" : "all");
  const included = scope === "current" ? current : all;
  const statuses = STATES.map(state => ({ state, ...counted(included.items.filter(({ x }) => glanceState(x) === state)) })).filter(list => list.items.length);
  const requests = (row: GlanceRow) => [...row.asks, ...row.offers].map(a => cardKey(a.card));
  const due = live && new Set(live.flatMap(requests));
  const removed = new Set(due ? slots.flatMap(({ x }) => requests(x)).filter(key => !due.has(key)) : []);
  const updates = !!changed && (removed.size > 0 || workers.items.some(item => item.gone) || tickets.items.some(item => item.gone) ||
    slots.length !== changed.size || slots.some(({ x }) => {
      const row = changed.get(x.id);
      return !row || row.current !== x.current || row.stale !== x.stale || glanceState(row) !== glanceState(x) ||
        row.tickets.length !== x.tickets.length || row.workers.length !== x.workers.length || row.motion !== x.motion ||
        row.asks.length !== x.asks.length || row.offers.length !== x.offers.length;
    }));
  return { scope, current, all, included, statuses, workers, tickets, held: !!live, updates, removed, stale: slots.some(({ x }) => x.stale) };
}
