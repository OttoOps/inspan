import type { BulkFlowArgs } from "../api/generated/BulkFlowArgs";
import type { BulkFlowResponse } from "../api/generated/BulkFlowResponse";
import type { Layout } from "./layout";
import { refOf, type GNode } from "./model";

export const SEL_KEY = "graph:sel";
export const SEL_ANCHOR_KEY = "graph:sel-anchor";
export const SEL_MODE_KEY = "graph:sel-mode";
export const BULK_KEY = "graph:bulk";
export const LAUNCH_SEEN_KEY = "graph:launch-seen";

export interface GraphPick {
  id: string;
  node?: string | null;
}

export interface LaunchSeen {
  sel: readonly GraphPick[];
  key: string;
}

export type BulkAsk = { action: "addToFlow" } | { action: "removeFromFlow" } | { action: "launch" } | { action: "setTrack"; track: string | null } | { action: "setPriority"; priority: string | null };

export interface BulkFailure extends GraphPick {
  name: string;
  error: string;
}

export type BulkShown = { text: string; ok: boolean; failed: BulkFailure[]; refreshError: string | null } | { err: string };

type Nodes = ReadonlyMap<string, GNode>;

export const selectable = (n: GNode | undefined): n is GNode => !!n && !!refOf(n);

export const launchable = (n: GNode) => !n.ticket && n.state !== "closed";

export function livePick({ id, node }: GraphPick, nodes: Nodes): boolean {
  const current = nodes.get(id);
  return selectable(current) && (current.node ?? null) === (node ?? null);
}

export function liveSel(sel: readonly GraphPick[], nodes: Nodes): GraphPick[] {
  return sel.filter((pick) => livePick(pick, nodes));
}

export function addSel(sel: readonly string[], ids: readonly string[]): string[] {
  const out = [...sel];
  const have = new Set(sel);
  for (const id of ids) {
    if (have.has(id)) continue;
    have.add(id);
    out.push(id);
  }
  return out;
}

export function toggleSel(sel: readonly string[], id: string): string[] {
  return sel.includes(id) ? sel.filter((x) => x !== id) : [...sel, id];
}

export function laneIds(lay: Layout, lane: number, nodes: Nodes): string[] {
  return lay.seq.filter((id) => lay.pos.get(id)?.lane === lane && selectable(nodes.get(id)));
}

export function rangeSel(sel: readonly string[], lay: Layout, nodes: Nodes, anchor: string | null, id: string): string[] {
  const lane = lay.pos.get(id)?.lane;
  const ids = lane === undefined ? [] : laneIds(lay, lane, nodes);
  const a = anchor ? ids.indexOf(anchor) : -1;
  const b = ids.indexOf(id);
  if (b < 0) return sel.includes(id) ? [...sel] : addSel(sel, [id]);
  return addSel(sel, a < 0 ? [id] : ids.slice(Math.min(a, b), Math.max(a, b) + 1));
}

export function bulkArgs(ask: BulkAsk, picks: readonly { ref: string; node?: string | null }[]): BulkFlowArgs {
  return { ...ask, issues: picks.map(({ ref, node }) => (node ? { issue: ref, node } : ref)) };
}

const issues = (n: number) => `${n} ${n === 1 ? "issue" : "issues"}`;

function phrase(ask: BulkAsk, count: string): string {
  switch (ask.action) {
    case "addToFlow":
      return `Added ${count} to the flow`;
    case "removeFromFlow":
      return `Took ${count} out of the flow`;
    case "launch":
      return `Launched ${count}`;
    case "setTrack":
      return ask.track ? `Set track ${ask.track} on ${count}` : `Cleared the track on ${count}`;
    case "setPriority":
      return ask.priority ? `Set priority ${ask.priority} on ${count}` : `Cleared the priority on ${count}`;
  }
}

export function bulkPending(ask: BulkAsk, n: number): string {
  const what = issues(n);
  switch (ask.action) {
    case "addToFlow":
      return `Adding ${what} to the flow...`;
    case "removeFromFlow":
      return `Taking ${what} out of the flow...`;
    case "launch":
      return `Launching ${what}...`;
    case "setTrack":
      return `Setting the track on ${what}...`;
    case "setPriority":
      return `Setting the priority on ${what}...`;
  }
}

export function bulkSummary(ask: BulkAsk, res: BulkFlowResponse, sent: ReadonlyMap<string, GraphPick & { name: string }>): BulkShown {
  const total = res.results.length;
  const failed: BulkFailure[] = res.results
    .filter((r) => !r.ok)
    .map((r) => {
      const at = sent.get(r.issue);
      return { id: at?.id ?? r.issue, node: at?.node, name: at?.name ?? r.issue, error: `${r.permission ? "[permission] " : ""}${r.error || r.status}` };
    });
  const unchanged = res.results.filter((r) => r.ok && r.status === "unchanged").length;
  const done = total - failed.length;
  const optIn = ask.action === "addToFlow" || ask.action === "removeFromFlow";
  const note = unchanged && optIn ? ` (${unchanged} already ${ask.action === "addToFlow" ? "in it" : "out of it"})` : "";
  let text = failed.length ? `${phrase(ask, `${done} of ${issues(total)}`)}${note}; ${failed.length} failed: ${failed.map((f) => f.name).join(", ")}.` : `${phrase(ask, issues(total))}${note}.`;
  const refreshError = res.refreshError ?? null;
  if (refreshError) text += ` Refreshing the graph failed: ${refreshError}`;
  return { text, ok: !failed.length && !refreshError, failed, refreshError };
}
