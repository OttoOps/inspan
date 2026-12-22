import { useEffect, useMemo } from "react";
import { useBoardFilter, type BoardFilter } from "../filter/FilterProvider";
import { FLOW_FORGE } from "../forge";
import { ctxOf, graphTicket, isPendingNode, pendingTicket, type Ctx } from "../inspector/model";
import type { PaneSummary } from "../layout/registry";
import { AGE_TICK_MS, useNow } from "../panes/hooks";
import { age } from "../panes/needs";
import { useSteady } from "../panes/steady";
import { useDispatch } from "../panes/useDispatch";
import { stamp } from "../shell/time";
import { useBoard, useBoardStore } from "../store/react";
import { asNode, graphData, type GNode, type GraphData } from "./model";

export function nodePhases(n: GNode, blocked = n.flowList === "blocked"): string[] {
  const phase: string[] = [];
  if (isPendingNode(asNode(n))) {
    const s = n.ticket?.status || "launching";
    if (/run|launch/.test(s)) phase.push("running");
  }
  if (n.ready) phase.push("ready");
  if (n.external) phase.push("external");
  if (blocked) phase.push("blocked");
  if (n.state === "closed") phase.push("done");
  return phase;
}

function nodeHit(n: GNode, ctx: Ctx, filter: BoardFilter): boolean {
  const t = graphTicket(asNode(n), ctx) ?? pendingTicket(asNode(n), ctx);
  const extra = [n.id, n.track, n.milestone?.title ?? null];
  if (t) return filter.ticketWith(t, [n.label, n.title, n.repo, ...extra]);
  return filter.flowIssue({ repo: n.repo, label: n.label, title: n.title, extra }, nodePhases(n));
}

export function useGraphModel(steady = false) {
  const store = useBoardStore();
  useEffect(() => store.watchFlow(), [store]);
  const now = useNow(AGE_TICK_MS);
  const view = useDispatch(now);
  const current = useBoard((s) => s.flow);
  const held = useSteady(current, { ignore: ".gnode" });
  const snap = steady ? held : current;
  const filter = useBoardFilter();
  const failed = !!snap.error;
  const tickets = view?.d.tickets;
  const data = useMemo(() => graphData(snap.data, tickets ?? [], failed), [snap.data, tickets, failed]);
  const ctx = useMemo(() => (view ? ctxOf(view.board, view.fx, view.d, now, view) : null), [view, now]);
  const hits = useMemo(() => (ctx && filter.on ? new Set(data.nodes.filter((n) => nodeHit(n, ctx, filter)).map((n) => n.id)) : null), [ctx, data, filter]);
  return { board: view?.board ?? null, snap, data, ctx, hits, filter, now };
}

const MODE_TEXT: Readonly<Record<GraphData["mode"], string>> = { flow: "", tickets: "Open tickets", loading: "Reading", error: "Unread" };

function freshText(v: { stale?: boolean | null; syncedAt?: string | null } | null, failed: boolean, now: number): string {
  if (!v || !(v.stale || failed)) return "";
  return `${FLOW_FORGE.name} sync ${v.syncedAt ? `${age(v.syncedAt, now)} ago` : "stale"}`;
}

export function useGraphSummary(): PaneSummary {
  const { board, snap, data, hits, filter, now } = useGraphModel();
  return useMemo(() => {
    if (!board) return { count: null, text: "Loading", urgency: null };
    const total = data.nodes.length;
    const fresh = freshText(snap.data, !!snap.error, now);
    const at = fresh ? snap.data?.syncedAt : null;
    const title = at ? `Last ${FLOW_FORGE.name} sync ${stamp(at) ?? at}. Live ticket state is current.` : undefined;
    return { count: total ? filter.count(hits ? hits.size : total, total) : null, text: fresh || MODE_TEXT[data.mode], urgency: null, title };
  }, [board, data, hits, filter, snap, now]);
}

