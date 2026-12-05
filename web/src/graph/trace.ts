import { useCallback } from "react";
import { useRevealPane } from "../layout/nav";
import { useInspector } from "../panes/inspect";
import { usePaneMemory } from "../panes/memory";

export const GRAPH_PANE_ID = "graph";
export const TRACE_KEY = "graph:trace";

export interface TraceAsk {
  id: string;
  n: number;
}

export function useTraceAsk() {
  return usePaneMemory<TraceAsk | null>(TRACE_KEY, null);
}

export function useTraceOnGraph(): (id: string) => void {
  const reveal = useRevealPane();
  const { close } = useInspector();
  const [, setAsk] = useTraceAsk();
  return useCallback(
    (id: string) => {
      close(false);
      setAsk((a) => ({ id, n: (a?.n ?? 0) + 1 }));
      reveal(GRAPH_PANE_ID);
    },
    [close, setAsk, reveal],
  );
}
