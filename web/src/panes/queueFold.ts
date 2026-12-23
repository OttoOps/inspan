import { useRef, type RefObject } from "react";
import type { FlowView } from "../api/generated/FlowView";
import { useBoardFilter } from "../filter/FilterProvider";
import { useBoard, useFlowRead } from "../store/react";
import { useInUse } from "./liveEdge";
import { usePaneMemory } from "./memory";
import { PRESS_ONLY, useSteady } from "./steady";

const FOLD_SEEN = "flow:foldSeen";
export const FOLDED_LINE = "fq-folded-line";

export function nothingQueued(v: FlowView): boolean {
  return v.enabled && !v.queue.length && !v.blocked.length && !v.skipped.length;
}

export interface QueueFold {
  folded: boolean;
  joined: number;
  show: () => void;
}

export function useQueueFold(box: RefObject<HTMLElement | null>): QueueFold {
  const flowOn = useBoard((s) => !!s.board?.flow);
  const { view, live, error } = useFlowRead();
  const filter = useBoardFilter();
  const inUse = useInUse(() => box.current?.closest<HTMLElement>(".stack") ?? box.current?.closest<HTMLElement>("[data-pane]") ?? box.current);
  const [seen, setSeen] = usePaneMemory(FOLD_SEEN, 0);
  const empty = !flowOn || (!view && !error) ? null : !!view && live && !filter.on && nothingQueued(view);
  const key = `${flowOn}|${filter.sig}|${seen}`;
  const shown = useRef({ key, empty });
  if (!inUse || shown.current.empty === null || shown.current.key !== key) shown.current = { key, empty };
  const folded = shown.current.empty === true;
  const now = useSteady({ folded, joined: folded && view ? view.queue.length + view.blocked.length + view.skipped.length : 0 }, PRESS_ONLY);
  return { ...now, show: () => setSeen((n) => n + 1) };
}
