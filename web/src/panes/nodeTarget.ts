import { useCallback, useMemo } from "react";
import type { GraphNode } from "../api/generated/GraphNode";
import { ctxOf, graphTarget } from "../inspector/model";
import type { InspectTarget } from "./inspect";
import { useDispatch } from "./useDispatch";

export function useNodeTarget(): (n: GraphNode) => InspectTarget {
  const view = useDispatch(0);
  const ctx = useMemo(() => (view ? ctxOf(view.board, view.fx, view.d, 0) : null), [view]);
  return useCallback((n: GraphNode) => (ctx ? graphTarget(n, ctx) : { kind: "issue", key: n.id }), [ctx]);
}
