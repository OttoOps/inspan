import type { PaneSummary } from "../layout/registry";

export const FULL_GRAPH_HREF = "/#queue";

export function GraphPlaceholder() {
  return (
    <p className="pane-note">
      The dependency graph has not moved to this board yet.{" "}
      <a href={FULL_GRAPH_HREF}>Open it in Queue and Graph on the full board</a>.
    </p>
  );
}

const SUMMARY: PaneSummary = { count: null, text: "On the full board", urgency: null };

export function useGraphSummary(): PaneSummary {
  return SUMMARY;
}
