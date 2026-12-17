import type { DismissedEdge } from "../api/generated/DismissedEdge";
import type { FlowView } from "../api/generated/FlowView";
import type { GraphEdge } from "../api/generated/GraphEdge";
import type { GraphNode } from "../api/generated/GraphNode";
import type { GraphWarning } from "../api/generated/GraphWarning";
import { FLOW_FORGE } from "../forge";
import { ticketIssueKey, ticketNode, type GNode } from "../inspector/model";
import { fileConflictDetail, prStackDetail } from "../panes/queue";
import type { Ticket } from "../panes/tickets";
import { edgeDirected, type Layout } from "./layout";

export type { GNode };
export type GraphMode = "flow" | "tickets" | "loading" | "error";

export interface GraphData {
  mode: GraphMode;
  nodes: GNode[];
  edges: GraphEdge[];
  warnings: GraphWarning[];
  dismissed: DismissedEdge[];
}

const explicitIssue = (t: Ticket) => typeof t.issue === "string" && !!t.issue.trim();

function mergeOpenTickets(raw: readonly GraphNode[], open: readonly Ticket[]): GNode[] {
  const nodes: GNode[] = [...raw];
  if (!open.length) return nodes;
  const openThreads = new Set(open.map((t) => t.thread).filter(Boolean));
  const byThread = new Map<string, number>();
  const byId = new Map<string, number>();
  const byLabel = new Map<string, number>();
  nodes.forEach((n, i) => {
    if (n.ticket?.thread) byThread.set(n.ticket.thread, i);
    byId.set(n.id.toLowerCase(), i);
    const lbl = n.label.toLowerCase();
    if (lbl) byLabel.set(lbl, byLabel.has(lbl) ? -1 : i);
  });
  const extra: GNode[] = [];
  for (const t of open) {
    let idx = t.thread ? byThread.get(t.thread) : undefined;
    if (idx === undefined) {
      const k = ticketIssueKey(t);
      if (k) idx = byId.get(k);
      else if (!explicitIssue(t)) {
        const hit = t.label ? byLabel.get(t.label.toLowerCase()) : undefined;
        if (hit !== undefined && hit >= 0) idx = hit;
      }
    }
    if (idx === undefined) {
      extra.push(ticketNode(t));
      continue;
    }
    const n = nodes[idx] as GNode;
    if (n.ticket?.thread && openThreads.has(n.ticket.thread)) continue;
    const samePending = !!n.ticket && !n.ticket.thread && !t.thread;
    const status = t.thread ? (t.status ?? "") : t.status || (samePending ? n.ticket?.status : "") || "launching";
    const link = t.link || (samePending ? n.ticket?.link : null) || null;
    nodes[idx] = { ...n, ready: false, flowList: n.flowList === "queue" ? null : n.flowList, ticket: { thread: t.thread ?? null, link, status } };
  }
  return extra.length ? nodes.concat(extra) : nodes;
}

export function graphData(view: FlowView | null, tickets: readonly Ticket[], failed: boolean): GraphData {
  const open = tickets.filter((t) => !t.done);
  const g = view?.graph;
  if (g) {
    const raw = g.nodes.filter((n) => n?.id);
    if (raw.length || !open.length) {
      return {
        mode: "flow",
        nodes: mergeOpenTickets(raw, open),
        edges: g.edges.filter((e) => e?.from && e.to),
        warnings: g.warnings ?? [],
        dismissed: g.dismissedEdges ?? [],
      };
    }
  }
  if (view) return { mode: "tickets", nodes: open.map(ticketNode), edges: [], warnings: [], dismissed: [] };
  return { mode: failed ? "error" : "loading", nodes: [], edges: [], warnings: [], dismissed: [] };
}

export const asNode = (n: GNode) => n as GraphNode;
export const isRef = (n: GNode): n is GNode & { number: number } => !!n.repo && typeof n.number === "number";
export const refOf = (n: GNode) => (isRef(n) ? `${n.repo}#${n.number}` : null);
export const optedOut = (n: GNode) => !!n.optIn && !n.optIn.inFlow && n.state === "open";

export function openBlockers(n: GNode, nodes: ReadonlyMap<string, GNode>): string[] {
  return n.blockedBy.filter((x) => nodes.get(x)?.state !== "closed");
}

export function graphWalk(id: string, dir: "up" | "down", nodes: ReadonlyMap<string, GNode>, edges: readonly GraphEdge[]): Set<string> {
  const seen = new Set<string>();
  const todo = [id];
  while (todo.length) {
    const cur = todo.pop() as string;
    const n = nodes.get(cur);
    const nexts = dir === "up" ? [...(n?.blockedBy ?? [])] : [...(n?.unlocks ?? [])];
    for (const e of edges) {
      if (e.kind !== "prStack") continue;
      if (dir === "up" && e.from === cur) nexts.push(e.to);
      else if (dir === "down" && e.to === cur) nexts.push(e.from);
    }
    for (const x of nexts) {
      const xn = nodes.get(x);
      if (seen.has(x) || x === id || !xn) continue;
      if (dir === "up" && xn.state === "closed") continue;
      seen.add(x);
      todo.push(x);
    }
  }
  return seen;
}

export type Advisory = Record<"fileConflict" | "codeDep", boolean>;
export const ADVISORY_KEY = "t3board.graph.advisory";

export function readAdvisory(): Advisory {
  const out: Advisory = { fileConflict: false, codeDep: false };
  try {
    for (const k of String(localStorage.getItem(ADVISORY_KEY) ?? "").split(",")) if (k === "fileConflict" || k === "codeDep") out[k] = true;
  } catch {
    return out;
  }
  return out;
}

export function saveAdvisory(a: Advisory): void {
  try {
    localStorage.setItem(
      ADVISORY_KEY,
      (Object.keys(a) as (keyof Advisory)[]).filter((k) => a[k]).join(","),
    );
  } catch {
    return;
  }
}

export const edgeAdvisory = (e: Pick<GraphEdge, "kind">) => e.kind === "fileConflict" || e.kind === "codeDep";
const edgeHard = (e: Pick<GraphEdge, "kind">) => e.kind === "blockedBy" || e.kind === "prStack";

export function edgeBase(e: GraphEdge): string {
  let cls = "ge";
  if (e.kind === "parent") cls += " par";
  else if (e.kind === "prStack") cls += " stack";
  else if (e.kind === "fileConflict") cls += " conflict";
  else if (e.kind === "codeDep") cls += " codedep";
  if (e.source && e.source !== "github") cls += ` src-${e.source}`;
  return cls;
}

export function edgeMarker(e: GraphEdge, cls: string, uid: string): string | undefined {
  if (!edgeDirected(e)) return undefined;
  const id = / up$/.test(cls) ? "up" : / down$/.test(cls) ? "down" : e.kind === "prStack" || e.source === "git" ? "git" : e.kind === "codeDep" ? "code" : e.source === "body" ? "body" : "base";
  return `url(#${uid}-${id})`;
}

export function codeDepDetail(e: GraphEdge, limit?: number): string {
  const list = [...(e.modules ?? []), ...(e.symbols ?? []).map((s) => `symbol ${s}`)];
  if (!list.length) return "";
  return limit && list.length > limit ? `${list.slice(0, limit).join(", ")} (+${list.length - limit} more)` : list.join(", ");
}

export function edgeTooltip(e: GraphEdge): string {
  const source = e.source || "github";
  if (e.kind === "prStack") {
    const d = prStackDetail(e);
    return d ? `PR stack (git): ${d}` : "PR stack (git)";
  }
  if (e.kind === "fileConflict") {
    const d = fileConflictDetail(e.files ?? [], 6);
    return d ? `File conflict (code): ${d}` : "File conflict (code)";
  }
  if (e.kind === "codeDep") {
    const d = codeDepDetail(e, 6);
    return d ? `Code dependency hint (code): ${d}` : "Code dependency hint (code)";
  }
  return `${e.kind === "blockedBy" ? "Blocked by" : "Parent"}${source === "body" ? " (parsed from body)" : source === "github" ? ` (${FLOW_FORGE.name})` : ` (${source})`}`;
}

export interface Marks {
  hot: string | null;
  node: Map<string, "hot" | "up" | "down" | "dim" | null>;
  edge: string[];
}

export function markGraph(hotId: string | null, nodes: ReadonlyMap<string, GNode>, edges: readonly GraphEdge[], adv: Advisory): Marks {
  const hot = hotId && nodes.has(hotId) ? hotId : null;
  const up = hot ? graphWalk(hot, "up", nodes, edges) : new Set<string>();
  const down = hot ? graphWalk(hot, "down", nodes, edges) : new Set<string>();
  const n = hot ? nodes.get(hot) : undefined;
  const kin = new Set<string>(n ? [n.parent, ...n.subIssues].filter((x): x is string => !!x) : []);
  if (hot) {
    for (const e of edges) {
      if (!edgeAdvisory(e)) continue;
      if (e.from === hot) kin.add(e.to);
      else if (e.to === hot) kin.add(e.from);
    }
  }
  const node = new Map<string, "hot" | "up" | "down" | "dim" | null>();
  for (const id of nodes.keys()) {
    node.set(id, id === hot ? "hot" : up.has(id) ? "up" : down.has(id) ? "down" : hot && !kin.has(id) ? "dim" : null);
  }
  const shown = (e: GraphEdge) => {
    if (!adv[e.kind as keyof Advisory]) return false;
    return !(nodes.get(e.from)?.state === "closed" && nodes.get(e.to)?.state === "closed");
  };
  const edge = edges.map((e) => {
    let cls = edgeBase(e);
    if (hot && edgeHard(e)) {
      if ((e.from === hot || up.has(e.from)) && up.has(e.to)) cls += " up";
      else if ((e.to === hot || down.has(e.to)) && down.has(e.from)) cls += " down";
      else cls += " dim";
    } else if (edgeAdvisory(e)) {
      if (hot && (e.from === hot || e.to === hot)) cls += " hot";
      else if (!shown(e)) cls += " off";
      else if (hot) cls += " dim";
    } else if (hot && e.from !== hot && e.to !== hot) cls += " dim";
    return cls;
  });
  return { hot, node, edge };
}

export function laneRunnable(lay: Layout, i: number, nodes: ReadonlyMap<string, GNode>, runOn: boolean): boolean {
  if (!runOn) return false;
  for (const [id, p] of lay.pos) {
    const n = p.lane === i ? nodes.get(id) : undefined;
    if (n && typeof n.number === "number" && n.state !== "closed") return true;
  }
  return false;
}

export function epicRef(n: GNode | GraphNode, nodes: ReadonlyMap<string, GNode> | ((id: string) => GraphNode | GNode | null), runOn: boolean): string | null {
  if (!runOn || typeof n.number !== "number" || !n.repo || n.state === "closed") return null;
  const get = typeof nodes === "function" ? nodes : (id: string) => nodes.get(id) ?? null;
  return n.subIssues.some((id) => {
    const s = get(id);
    return !!s && s.state !== "closed";
  })
    ? `${n.repo}#${n.number}`
    : null;
}

export function graphNote(mode: GraphMode, lanes: number, failed: boolean): string {
  if (mode === "tickets") return `${failed ? "Could not refresh the dependency graph. " : ""}No ${FLOW_FORGE.name} repositories found for the graph, so this shows the open tickets with no links, one lane per repository.`;
  if (mode === "loading") return "Reading the dependency graph.";
  if (mode === "error") return "Could not read the dependency graph. Your open tickets are on Dispatch.";
  const said = `${lanes} lane${lanes === 1 ? "" : "s"} by track, epic, milestone or links. Hover or focus an issue to trace it, or click it to pin the trace.`;
  return failed ? `Could not refresh the dependency graph, so this is the last one read. ${said}` : said;
}

export function warnHead(list: readonly GraphWarning[]): string {
  const count = (k: string) => list.filter((w) => w.kind === k).length;
  const cycles = count("cycle");
  const unresolved = count("unresolved");
  const labels = count("blockedLabel");
  const summary: string[] = [];
  if (cycles) summary.push(`${cycles} ${cycles === 1 ? "cycle" : "cycles"}`);
  if (unresolved) summary.push(`${unresolved} unresolved ${unresolved === 1 ? "reference" : "references"}`);
  if (labels) summary.push(`${labels} unlinked blocked ${labels === 1 ? "label" : "labels"}`);
  return summary.length ? `Graph diagnostics: ${summary.join(", ")}` : `${list.length} graph warning${list.length === 1 ? "" : "s"}`;
}

export const bodyEdges = (edges: readonly GraphEdge[]) => edges.filter((e) => e.source === "body" && (e.kind === "blockedBy" || e.kind === "parent"));

export const LANE_WORDS: Readonly<Record<string, string>> = {
  label: "track label",
  epic: "epic",
  milestone: "milestone",
  repo: "repository",
  component: "linked issues",
  independent: "",
};

export function linkWord(e: GraphEdge, id: string, label: (id: string) => string): string {
  const out = e.from === id;
  const other = label(out ? e.to : e.from);
  const word =
    {
      blockedBy: out ? "Blocked by " : "Blocks ",
      parent: out ? "Parent " : "Sub-issue ",
      prStack: out ? "Stacked on " : "Base of ",
      fileConflict: "File conflict with ",
      codeDep: out ? "Uses code from " : "Code used by ",
    }[e.kind] ?? "Linked to ";
  return `${word}${other}${e.source && e.source !== "github" ? ` (${e.source})` : ""}`;
}

export interface EdgeTuple {
  from: string;
  to: string;
  kind: string;
}

function cmpIssueId(a: string, b: string): number {
  const split = (id: string): [string, number] => {
    const i = id.lastIndexOf("#");
    return i >= 0 ? [id.slice(0, i).toLowerCase(), Number(id.slice(i + 1)) || 0] : [id.toLowerCase(), 0];
  };
  const [ar, an] = split(a);
  const [br, bn] = split(b);
  if (ar !== br) return ar < br ? -1 : 1;
  return an - bn;
}

export function edgeTuple(nodeId: string, rowKey: string, otherId: string, live: (id: string) => boolean): EdgeTuple | null {
  if (rowKey === "blockedBy") return { from: nodeId, to: otherId, kind: "blockedBy" };
  if (rowKey === "unlocks") return { from: otherId, to: nodeId, kind: "blockedBy" };
  if (rowKey === "parent") return { from: nodeId, to: otherId, kind: "parent" };
  if (rowKey === "subIssues") return { from: otherId, to: nodeId, kind: "parent" };
  if (rowKey === "fileConflict") {
    const a = live(nodeId);
    const b = live(otherId);
    if (a !== b) return a ? { from: otherId, to: nodeId, kind: "fileConflict" } : { from: nodeId, to: otherId, kind: "fileConflict" };
    return cmpIssueId(nodeId, otherId) <= 0 ? { from: otherId, to: nodeId, kind: "fileConflict" } : { from: nodeId, to: otherId, kind: "fileConflict" };
  }
  if (rowKey === "codeDep") return { from: nodeId, to: otherId, kind: "codeDep" };
  if (rowKey === "codeDepBy") return { from: otherId, to: nodeId, kind: "codeDep" };
  return null;
}

export type EdgeAction = "confirm" | "dismiss" | "remove" | "restore" | "add";

export interface EdgeAct {
  act: EdgeAction;
  aria: string;
  title: string;
  text: string;
  name: string;
  hint: string;
  github: boolean;
  tup: EdgeTuple;
  review: boolean;
}

const BLOCK_ON_GH = `Make blocker on ${FLOW_FORGE.name}`;
const IGNORE = "Ignore (board only)";

export function edgeActs(tup: EdgeTuple | null, src: string, label: string, name: (id: string) => string): EdgeAct[] {
  if (!tup) return [];
  const act = (a: EdgeAction, aria: string, title: string, text: string, what: string, review = false, hint = title): EdgeAct => ({ act: a, aria, title, text, name: `${text}: ${what}`, hint, github: a !== "dismiss", tup, review });
  const fromLbl = name(tup.from);
  const toLbl = name(tup.to);
  const holds = tup.kind === "blockedBy" || tup.kind === "fileConflict";
  const ignore = (aria: string, title: string, what: string) =>
    act("dismiss", aria, title, IGNORE, what, false, `Board only: ${FLOW_FORGE.name} is not changed.${holds ? " Launch readiness skips an ignored link." : ""}`);
  if (src === "body") {
    const dir = tup.kind === "parent" ? `set ${toLbl} as parent of ${fromLbl}` : `mark ${fromLbl} blocked by ${toLbl}`;
    return [
      act("confirm", `Confirm inferred ${tup.kind} link: ${dir}`, `Confirm: ${dir} on ${FLOW_FORGE.name}`, tup.kind === "parent" ? `Set parent on ${FLOW_FORGE.name}` : BLOCK_ON_GH, dir),
      ignore(`Dismiss inferred ${tup.kind} link with ${label}`, "Dismiss inferred edge", `inferred ${tup.kind} link with ${label}`),
    ];
  }
  if (src === "code" && tup.kind === "fileConflict") {
    const dir = `mark ${tup.from} blocked by ${tup.to}`;
    return [
      act("confirm", `Confirm fileConflict: ${dir}`, `Review and confirm: ${dir} on ${FLOW_FORGE.name}`, `Review blocker for ${FLOW_FORGE.name}`, `mark ${fromLbl} blocked by ${toLbl}`, true),
      ignore(`Dismiss advisory fileConflict with ${label}`, "Dismiss advisory edge", `file overlap with ${label}`),
    ];
  }
  if (src === "code" && tup.kind === "codeDep") {
    const dir = `mark ${fromLbl} blocked by ${toLbl}`;
    return [act("confirm", `Confirm codeDep: ${dir}`, `Confirm: ${dir} on ${FLOW_FORGE.name}`, BLOCK_ON_GH, dir), ignore(`Dismiss advisory codeDep with ${label}`, "Dismiss advisory edge", `code dependency with ${label}`)];
  }
  if (src === "github" && (tup.kind === "blockedBy" || tup.kind === "parent")) {
    return [act("remove", `Remove ${FLOW_FORGE.name} ${tup.kind} link with ${label}`, `Remove native ${FLOW_FORGE.name} link`, `Remove ${FLOW_FORGE.name} link`, `${tup.kind === "parent" ? "parent" : "blocked-by"} link with ${label}`)];
  }
  return [];
}

export const edgeRowKey = (e: GraphEdge) => (["blockedBy", "parent", "fileConflict", "codeDep"].includes(e.kind) ? e.kind : null);

export function graphSig(mode: GraphMode, runOn: boolean, lay: Layout, wide: number, edges: readonly GraphEdge[]): string {
  return JSON.stringify([
    mode,
    runOn,
    wide,
    lay.height,
    lay.lanes.map((l) => [l.name, l.by, l.top, l.h, l.count]),
    [...lay.pos.entries()].map(([id, p]) => [id, p.x, p.y]),
    edges.map((e) => [e.from, e.to, e.kind, e.source || "github", e.branch ?? "", e.baseBranch ?? "", e.pr ?? 0, e.basePr ?? 0, e.part ?? "", e.files ?? [], e.modules ?? [], e.symbols ?? []]),
  ]);
}
