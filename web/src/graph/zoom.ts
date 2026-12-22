import type { GraphNode } from "../api/generated/GraphNode";
import type { InitiativeRollup } from "../api/generated/InitiativeRollup";
import { FLOW_FORGE } from "../forge";
import { blockerChains, graphState, graphTicket, type Ctx } from "../inspector/model";
import { countsOf } from "../panes/initiatives";
import { ticketPill } from "../panes/issues";
import type { MarkState } from "../panes/Mark";
import { refKey, rootTail, shortRef } from "../panes/needs";
import { projectsOf, statusText, type Project } from "../panes/projects";
import { AD_HOC, groupInfo, isWatcher, ownState, ticketState, titleOf, type TicketGroup, type TicketRow } from "../panes/tickets";
import { graphCmp } from "./layout";
import type { GraphData } from "./model";

export type ZoomMode = "grouped" | "expanded" | "all";
export type ZoomPref = "auto" | "grouped" | "all";
export const ZOOM_KEY = "t3board.graphZoom";
export const ZOOM_AUTO_NODES = 20;

export interface ZoomState {
  pref: ZoomPref;
  view: "grouped" | "all" | null;
  open: string | null;
  trace: string | null;
}

export interface Cross {
  from: string;
  to: string;
  fromG: string;
  toG: string;
}

export interface ZGroup {
  id: string;
  live: TicketGroup | null;
  init: InitiativeRollup | null;
  nodes: GraphNode[];
  out: Cross[];
  in: Cross[];
}

export interface ZoomModel {
  groups: ZGroup[];
  owner: Map<string, string>;
  idx: Map<string, GraphNode>;
  up: Map<string, Set<string>>;
  projects: ReadonlyMap<string, Project>;
  edges: number;
  nodes: number;
  open: number;
  active: number;
}

const LIVE = new Set(["run", "launch", "wait"]);
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export function zoomModel(d: GraphData, c: Ctx): ZoomModel | null {
  const list = c.fx.view?.initiatives ?? [];
  if (d.mode !== "flow" || !list.length || !d.nodes.length) return null;
  const live = c.d.every.length ? c.d.groups : [];
  const order = live.filter((g) => g.kind !== AD_HOC).map((g) => g.id);
  for (const i of list) if (i.id !== AD_HOC && !order.includes(i.id)) order.push(i.id);
  order.push(AD_HOC);
  const byId = new Map<string, ZGroup>(order.map((id) => [id, { id, live: live.find((g) => g.id === id) ?? null, init: c.fx.rollups.get(id) ?? null, nodes: [], out: [], in: [] }]));
  const byThread = new Map(live.flatMap((g) => g.rows.filter((r) => r.t.thread).map((r) => [r.t.thread, g.id] as const)));
  const owner = new Map<string, string>();
  const idx = new Map<string, GraphNode>();
  for (const raw of d.nodes) {
    const n = raw as GraphNode;
    const th = n.ticket?.thread;
    const id = n.initiativeId && byId.has(n.initiativeId) && n.initiativeId !== AD_HOC ? n.initiativeId : (th && byThread.get(th)) || AD_HOC;
    owner.set(refKey(n.id), id);
    idx.set(refKey(n.id), n);
    byId.get(id)?.nodes.push(n);
  }
  const seen = new Set<string>();
  const up = new Map<string, Set<string>>();
  const hold = (blocker: GraphNode | undefined, held: GraphNode | undefined, open = false) => {
    if (!blocker || !held || (blocker.state === "closed" && !open) || held.state === "closed") return;
    const hk = refKey(held.id);
    const set = up.get(hk) ?? new Set<string>();
    set.add(blocker.id);
    up.set(hk, set);
    const key = `${refKey(blocker.id)}>${hk}`;
    const from = owner.get(refKey(blocker.id)) ?? AD_HOC;
    const to = owner.get(hk) ?? AD_HOC;
    if (seen.has(key) || from === to) return;
    seen.add(key);
    const e = { from: blocker.id, to: held.id, fromG: from, toG: to };
    byId.get(from)?.out.push(e);
    byId.get(to)?.in.push(e);
  };
  for (const raw of d.nodes) {
    const n = raw as GraphNode;
    for (const b of n.blockedBy ?? []) hold(idx.get(refKey(b)), n);
    for (const u of n.unlocks ?? []) hold(n, idx.get(refKey(u)));
  }
  for (const e of d.edges) if (e.kind === "prStack") hold(idx.get(refKey(e.to)), idx.get(refKey(e.from)), !!e.basePr);
  const groups = order.map((id) => byId.get(id)).filter((g): g is ZGroup => !!g && (g.nodes.length > 0 || !!g.live));
  const edges = d.edges.filter((e) => e.kind === "blockedBy" || e.kind === "prStack" || e.kind === "parent").length;
  const finished = (n: GraphNode) => n.state === "closed" && !!byId.get(owner.get(refKey(n.id)) ?? AD_HOC)?.init?.completed;
  const open = d.nodes.filter((n) => !finished(n as GraphNode)).length;
  return { groups, owner, idx, up, projects: projectsOf(c.source), edges, nodes: d.nodes.length, open, active: groups.filter((g) => g.id !== AD_HOC && g.live).length };
}

export function zoomName(g: Pick<ZGroup, "id" | "live" | "init">): string {
  if (g.id === AD_HOC) return "Standalone";
  if (g.live) return g.live.name;
  return g.init ? g.init.name : g.id;
}

export function zoomModeOf(m: ZoomModel | null, s: ZoomState): ZoomMode {
  if (!m) return "all";
  if (s.open && m.groups.some((g) => g.id === s.open)) return "expanded";
  const want = s.view ?? s.pref;
  if (want === "all" || want === "grouped") return want;
  return m.open > ZOOM_AUTO_NODES && m.groups.length >= 2 ? "grouped" : "all";
}

export function zoomTop(m: ZoomModel, c: Ctx): GraphNode | null {
  const tb = c.fx.view?.topBottleneck;
  const n = tb?.issueId ? m.idx.get(refKey(tb.issueId)) : undefined;
  if (n && c.fx.reachOf(n.id).trans.length) return n;
  let best: [GraphNode, number] | null = null;
  for (const g of m.groups) {
    const ch = g.live ? blockerChains(g.live, c)[0] : undefined;
    if (ch && (!best || ch.rows.length > best[1])) best = [m.idx.get(refKey(ch.r.n?.id)) ?? (ch.r.n as GraphNode), ch.rows.length];
  }
  return best ? best[0] : null;
}

export function zoomLead(g: ZGroup, top: GraphNode | null, trace: string | null, c: Ctx): GraphNode | null {
  if (trace) {
    const t = g.nodes.find((n) => refKey(n.id) === refKey(trace));
    if (t) return t;
  }
  if (top && g.nodes.includes(top)) return top;
  const ch = g.live ? blockerChains(g.live, c)[0] : undefined;
  if (ch) return g.nodes.find((n) => refKey(n.id) === refKey(ch.r.n?.id)) ?? null;
  const tb = g.init?.topBottleneckIssueId;
  const own = tb ? g.nodes.find((n) => refKey(n.id) === refKey(tb)) : undefined;
  return own && own.state !== "closed" && c.fx.reachOf(own.id).trans.length ? own : null;
}

function groupOf(m: ZoomModel, id: string, c: Ctx): Pick<ZGroup, "id" | "live" | "init"> {
  return m.groups.find((x) => x.id === id) ?? { id, live: null, init: c.fx.rollups.get(id) ?? null };
}

export function zoomEdgeText(m: ZoomModel, g: ZGroup, c: Ctx): string[] {
  const by = (list: readonly Cross[], key: "toG" | "fromG") => {
    const out = new Map<string, Cross[]>();
    for (const e of list) out.set(e[key], [...(out.get(e[key]) ?? []), e]);
    return [...out];
  };
  const lines: string[] = [];
  for (const [to, es] of by(g.out, "toG")) {
    lines.push(`→ Holds ${plural(es.length, "cross-group edge", "cross-group edges")} to ${zoomName(groupOf(m, to, c))} (${es.map((e) => `${shortRef(e.from)} → ${shortRef(e.to)}`).join(", ")})`);
  }
  for (const [from, es] of by(g.in, "fromG")) {
    lines.push(`← Waiting on ${zoomName(groupOf(m, from, c))} (${es.map((e) => `${shortRef(e.from)} blocks ${shortRef(e.to)}`).join(", ")})`);
  }
  return lines;
}

export interface ZoomRow {
  name: string;
  meta: string;
  tag: string | null;
  mark: MarkState;
  word: string;
  silent: number | null;
  why: string;
  lead: string;
  slots: number;
  watchers: number;
  run: number;
  held: [number, string][];
  wait: number;
  att: { text: string; tone: string };
}

export function zoomRow(m: ZoomModel, g: ZGroup, c: Ctx): ZoomRow {
  const x = m.projects.get(g.id);
  const status = { mark: x?.mark ?? "idle", word: x?.word ?? "Idle", silent: x?.silent ?? null, why: x?.why ?? "" } as const;
  if (g.live && x) {
    const n = countsOf(g.live, x.tag, c.d.held);
    return {
      name: x.name,
      meta: x.meta,
      tag: x.tag,
      ...status,
      lead: x.progress.lead,
      slots: x.slots,
      watchers: x.watchers,
      run: n.running,
      held: [
        [n.blocked, "blocked"],
        [n.failed, "failed"],
        [n.needs, "needs you"],
        [n.idle, "idle"],
        [n.paused, "paused"],
      ],
      wait: n.waiting + n.ready,
      att: x.attention,
    };
  }
  const i = g.init;
  const p = i?.progress;
  const total = typeof p?.total === "number" ? p.total : null;
  const ready = p?.ready ?? 0;
  return {
    name: zoomName(g),
    meta: g.id === AD_HOC ? "non-initiative" : i ? groupInfo(i.id, c.fx, [], new Map()).sub : "",
    tag: null,
    ...status,
    lead: total !== null ? `${p?.done ?? 0}/${total} done` : ready ? `${ready} ready` : "No open ticket",
    slots: 0,
    watchers: 0,
    run: p?.running ?? 0,
    held: [
      [p?.blocked ?? 0, "blocked"],
      [p?.failed ?? 0, "failed"],
      [p?.needsYou ?? 0, "needs you"],
      [p?.idle ?? 0, "idle"],
      [p?.paused ?? 0, "paused"],
    ],
    wait: (p?.waiting ?? 0) + ready,
    att: { text: status.why ? "" : "No open ticket", tone: "" },
  };
}

const slotsText = (x: ZoomRow, watcher: string) => `${plural(x.slots, "slot", "slots")}${x.watchers ? watcher : ""}`;

const QUIET_MIN = 5;

export function quietGroups(m: ZoomModel): ZGroup[] {
  const quiet = m.groups.filter((g) => {
    const row = m.projects.get(g.id);
    return !!row && !row.tickets.length && !row.ready && !row.offers.length && !g.out.length;
  });
  return quiet.length >= QUIET_MIN ? quiet : [];
}

export interface ZoomTile {
  id: string;
  short: string;
  done: number;
  total: number | null;
  name: string;
  mark: MarkState;
  word: string;
  silent: number | null;
  why: string;
  meta: string;
  count: number;
  facts: string[];
  spoken: string[];
  note: string;
  tone: string;
  adhoc: boolean;
  said: string;
}

export function zoomTile(m: ZoomModel, g: ZGroup, c: Ctx): ZoomTile {
  const x = zoomRow(m, g, c);
  const count = g.nodes.length;
  const edges = zoomEdgeText(m, g, c);
  const states = x.held.filter(([n]) => n > 0).map(([n, w]) => `${n} ${w}`);
  const facts = [x.lead, slotsText(x, " +w"), `${x.run} run`, ...states, `${x.wait} wait`];
  const spoken = [x.lead, slotsText(x, " + watcher"), ...facts.slice(2)];
  const note = x.tag ? `${x.tag} · local state only (no ${FLOW_FORGE.name} dependency edges)` : edges.length ? edges.join(" · ") : x.att.text;
  const tone = x.tag ? "" : edges.length ? (g.out.length ? "a-blk" : "a-in") : x.att.tone;
  const said = [x.name, statusText(x), x.why, `${x.meta ? `${x.meta}, ` : ""}${plural(count, "graph node", "graph nodes")}`, spoken.join(", "), note].filter(Boolean).join(". ");
  const project = m.projects.get(g.id);
  return {
    short: project?.short ?? x.name,
    done: project?.done ?? 0,
    total: project && !project.more ? project.total : null,
    id: g.id, name: x.name, mark: x.mark, word: x.word, silent: x.silent, why: x.why, meta: x.meta, count, facts, spoken, note, tone, adhoc: g.id === AD_HOC, said,
  };
}

export interface ZoomBanner {
  text: string;
  card: string | null;
}

export function zoomBanner(m: ZoomModel, top: GraphNode | null, c: Ctx): ZoomBanner | null {
  if (!top) return null;
  const r = c.fx.reachOf(top.id);
  const dset = new Set(r.direct.map(refKey));
  const home = m.owner.get(refKey(top.id)) ?? AD_HOC;
  const cross = r.trans.find((x) => {
    const o = m.owner.get(refKey(x));
    return !!o && o !== home;
  });
  const into = cross ? m.groups.find((g) => g.id === m.owner.get(refKey(cross))) : undefined;
  const adds = r.trans.filter((x) => !dset.has(refKey(x)));
  const text =
    `${shortRef(top.id)} (${zoomName(groupOf(m, home, c))}) blocks ${r.direct.length} direct (${r.direct.map(shortRef).join(", ")})` +
    (adds.length ? ` and ${adds.length} transitive (+${adds.map(shortRef).join(", +")}, ${r.trans.length} total)` : "") +
    (into && cross ? `, crossing into ${zoomName(into)} via ${shortRef(cross)}` : "") +
    ".";
  const host = c.board.cards.find((card) => {
    const n = c.fx.nodeOf(card, c.board.tree);
    return !!n && refKey(n.id) === refKey(top.id);
  });
  return { text, card: host?.id ?? null };
}

export interface Place {
  cols: [string, GraphNode[]][];
  direct: string[];
  trans: string[];
  held: Set<string>;
  dset: Set<string>;
  off: GraphNode[];
  root: string | null;
  epic: (n: GraphNode) => boolean;
}

export function zoomPlace(m: ZoomModel, g: ZGroup, lead: GraphNode | null, c: Ctx): Place {
  const r = lead ? c.fx.reachOf(lead.id) : { direct: [], trans: [] };
  const dset = new Set(r.direct.map(refKey));
  const held = new Set(r.trans.map(refKey));
  const root = g.init?.epicId ? refKey(g.init.epicId) : null;
  const k = (n: GraphNode) => refKey(n.id);
  const epic = (n: GraphNode) => (n.subIssues ?? []).length > 0 || k(n) === root;
  const live = (n: GraphNode) => !!n.ticket && n.state !== "closed";
  const blockedOpen = (n: GraphNode) =>
    n.flowList === "blocked" ||
    !!m.up.get(k(n))?.size ||
    (n.blockedBy ?? []).some((b) => {
      const x = m.idx.get(refKey(b));
      return !x || x.state !== "closed";
    });
  const mine = g.nodes.filter((n) => !lead || k(n) !== k(lead));
  const epics = mine.filter((n) => epic(n) && !held.has(k(n))).sort((a, b) => Number(k(b) === root) - Number(k(a) === root) || Number(!a.parent) - Number(!b.parent) || graphCmp(a, b));
  const used = new Set(epics.map(k));
  const active = mine.filter((n) => !used.has(k(n)) && !held.has(k(n)) && live(n));
  for (const n of active) used.add(k(n));
  const busy = (n: GraphNode) => {
    const t = graphTicket(n, c);
    if (t) return LIVE.has(ticketState(t, (t.thread && c.d.needs.get(t.thread)) || []));
    const th = n.ticket?.thread;
    const settled = !!th && c.settled.some((x) => x.thread === th);
    return !settled && LIVE.has(ownState(n.ticket?.status || ""));
  };
  const rest = mine.filter((n) => !used.has(k(n)) && !held.has(k(n)) && n.state !== "closed");
  const waiting = rest.filter((n) => !n.ready && blockedOpen(n));
  const ready = rest.filter((n) => n.ready);
  const fresh = rest.filter((n) => !n.ready && !blockedOpen(n));
  const pick = (ids: readonly string[]) => ids.map((x) => m.idx.get(refKey(x))).filter((n): n is GraphNode => !!n);
  const cols: [string, GraphNode[]][] = lead
    ? [
        ["Root & epic watcher", epics],
        [active.some(busy) ? "Top bottleneck & active" : "Top bottleneck", [lead, ...active]],
        [`Direct unlocks (${r.direct.length})`, pick(r.direct)],
        [`Transitive (+${r.trans.length - r.direct.length})`, pick(r.trans.filter((x) => !dset.has(refKey(x))))],
        [`Off the critical path (${rest.length})`, [...waiting, ...ready, ...fresh]],
      ]
    : [
        ["Root & epic watcher", epics],
        ["Active", active],
        ["Waiting on dependencies", waiting],
        ["Ready", ready],
        ["Not started", fresh],
      ];
  const shown = new Set(cols.flatMap(([, l]) => l.map(k)));
  const off = g.nodes.filter((n) => !shown.has(k(n)));
  return { cols, direct: r.direct, trans: r.trans, held, dset, off, root, epic };
}

function inherited(rows: readonly TicketRow[]): string {
  const has = (k: string) => rows.some((r) => r.st === k && (!r.watcher || k === "fail"));
  if (has("blocked")) return "Blocked on you";
  if (has("fail")) return "Failed";
  if (has("need")) return "Needs you";
  if (has("run") || has("wait")) return "Running";
  if (has("launch")) return "Launching";
  if (has("pause")) return "Paused";
  return "Idle";
}

function zoomWord(n: GraphNode, g: ZGroup, c: Ctx): string {
  const t = graphTicket(n, c);
  if (t && !t.done) {
    if (isWatcher(t) && g.live) return inherited(g.live.rows);
    const cards = (t.thread && c.d.needs.get(t.thread)) || [];
    return ticketPill(t, cards, ticketState(t, cards), (t.thread && c.d.waits.get(t.thread)) || [])[1];
  }
  const w = graphState(n, c)[1];
  return w.charAt(0).toUpperCase() + w.slice(1);
}

function nodeMeta(m: ZoomModel, g: ZGroup, n: GraphNode, p: Place, lead: GraphNode | null, c: Ctx): string {
  const word = zoomWord(n, g, c);
  const k = refKey(n.id);
  const open = (n.blockedBy ?? []).filter((b) => {
    const x = m.idx.get(refKey(b));
    return !x || x.state !== "closed";
  });
  const blockers = [...new Set([...open, ...(m.up.get(k) ?? [])].map((b) => (m.idx.get(refKey(b)) ?? { id: b }).id))];
  const by = blockers.map((b, i) => (i ? rootTail(blockers[i - 1] ?? "", b) : shortRef(b))).join(", ");
  if (lead && k === refKey(lead.id)) return `${word} · Holds ${p.direct.length} direct / ${p.trans.length} total`;
  if (lead && p.held.has(k)) return `Blocked by ${by}${p.dset.has(k) ? "" : ` (via ${rootTail(n.id, lead.id)})`}`;
  if (p.epic(n)) {
    if (k === p.root || !n.parent) return `${n.ticket ? "Epic watcher · " : "Epic · "}${word}`;
    return `Nested sub-epic of ${rootTail(n.id, n.parent)}`;
  }
  const parent = n.parent && refKey(n.parent) !== p.root ? `Child of ${rootTail(n.id, n.parent)}` : "";
  return [parent, n.ticket ? word : by ? `Blocked by ${by}` : word].filter(Boolean).join(" · ");
}

export interface ZoomNode {
  id: string;
  label: string;
  tag: string;
  title: string;
  meta: string;
  hot: boolean;
  down: boolean;
  cross: boolean;
  dim: boolean;
  said: string;
}

export function zoomNode(m: ZoomModel, g: ZGroup, n: GraphNode, p: Place, lead: GraphNode | null, c: Ctx): ZoomNode {
  const k = refKey(n.id);
  const hot = !!lead && k === refKey(lead.id);
  const down = p.held.has(k);
  const home = m.owner.get(k);
  const other = home !== g.id ? m.groups.find((x) => x.id === home) : undefined;
  const repo = !!lead && refKey(n.repo) !== refKey(lead.repo);
  const cross = down && (!!other || repo);
  const tag = hot ? "Top bottleneck" : cross ? `${repo ? "Cross-repo" : "Cross-group"}${other ? ` (${zoomName(other)})` : ""}` : down && !p.dset.has(k) ? "Transitive" : "";
  const t = graphTicket(n, c);
  const title = n.title || (t ? titleOf(t) : "");
  const meta = nodeMeta(m, g, n, p, lead, c);
  const label = n.label || shortRef(n.id);
  return { id: n.id, label, tag, title, meta, hot, down, cross, dim: !!lead && !hot && !down, said: [label, tag, title, meta].filter(Boolean).join(", ") };
}

export interface ZoomOpen {
  head: string;
  note: string;
  off: string;
  cols: [string, ZoomNode[]][];
}

export function zoomOpen(m: ZoomModel, g: ZGroup, top: GraphNode | null, trace: string | null, c: Ctx): ZoomOpen {
  const lead = zoomLead(g, top, trace, c);
  const p = zoomPlace(m, g, lead, c);
  const x = zoomRow(m, g, c);
  const head = `${zoomName(g)} expanded (${[x.meta, plural(g.nodes.length, "issue", "issues")].filter(Boolean).join(" · ")})`;
  const done = p.off.filter((n) => n.state === "closed").length;
  const other = p.off.length - done;
  const note: string[] = [];
  if (lead) {
    const cross = p.trans.filter((id) => m.owner.get(refKey(id)) !== g.id).map(shortRef);
    note.push(
      `Critical path: ${shortRef(lead.id)} holds ${p.direct.length} direct + ${p.trans.length - p.direct.length} transitive (${p.trans.length} total${cross.length ? `, incl. ${cross.join(", ")} in another group` : ""})`,
    );
  }
  if (x.tag) note.push(`${x.tag} · local state only (no ${FLOW_FORGE.name} dependency edges)`);
  const off = p.off.length ? `Not drawn: ${[done ? `${done} done` : "", other ? `${other} other` : ""].filter(Boolean).join(", ")}` : "";
  return { head, note: note.join(" · "), off, cols: p.cols.map(([h, list]) => [h, list.map((n) => zoomNode(m, g, n, p, lead, c))]) };
}

export function zoomTarget(m: ZoomModel, mode: ZoomMode, open: string | null, top: GraphNode | null): ZGroup | null {
  if (mode === "expanded") return m.groups.find((g) => g.id === open) ?? null;
  const home = top ? m.groups.find((g) => g.id === m.owner.get(refKey(top.id))) : undefined;
  return home ?? m.groups.find((g) => !!g.live && g.id !== AD_HOC) ?? m.groups[0] ?? null;
}

export function readZoomPref(): ZoomPref {
  try {
    const v = localStorage.getItem(ZOOM_KEY);
    return v === "grouped" || v === "all" ? v : "auto";
  } catch {
    return "auto";
  }
}

export function saveZoomPref(v: "grouped" | "all"): void {
  try {
    localStorage.setItem(ZOOM_KEY, v);
  } catch {
    return;
  }
}
