import { nodePhases } from "../graph/summary";
import { graphBlocked } from "../panes/initiatives";
import { refKey, type FlowIndex } from "../panes/needs";
import { AD_HOC, type Dispatch } from "../panes/tickets";
import type { BoardFilter } from "./FilterProvider";

export function matchingInitiatives(d: Dispatch, fx: FlowIndex, filter: BoardFilter, includeRollups: boolean): Set<string> {
  const all = [...d.groups, ...d.ticketless];
  const matches = new Set(all.filter(filter.group).map((g) => g.id));
  if (!includeRollups || !fx.enabled) return matches;
  const groups = new Map(all.map((g) => [g.id, g]));
  for (const [id, i] of fx.rollups) {
    if (id === AD_HOC || matches.has(id)) continue;
    const p = i.progress;
    const group = groups.get(id);
    const queued = new Map(group?.queued?.map((q) => [refKey(q.id), q.phase]));
    const refs = [
      i.epicId,
      ...(p.graphWaiting ?? []), ...(p.graphReady ?? []), ...(p.graphDone ?? []), ...(p.graphSkipped ?? []),
      ...(group?.rows.map((r) => r.n?.id) ?? []),
    ];
    const child = refs.some((ref) => {
      if (!ref) return false;
      const key = refKey(ref);
      const node = fx.nodes.get(key);
      if (!node) return false;
      const phase = queued.get(key) ?? nodePhases(node, false);
      const tags = graphBlocked(node, fx) && !phase.includes("blocked") ? [...phase, "blocked"] : phase;
      return filter.flowIssue({ ...node, extra: [node.id, node.track, i.name] }, tags);
    });
    if (child || filter.flowIssue({ repo: i.repo, label: i.name, title: id }, i.completed ? ["done"] : [])) matches.add(id);
  }
  return matches;
}
