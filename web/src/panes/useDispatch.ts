import { useMemo } from "react";
import type { BoardState } from "../api/generated/BoardState";
import { useBoardFilter, type BoardFilter } from "../filter/FilterProvider";
import { useBoard } from "../store/react";
import { FlowIndex } from "./needs";
import { dispatchOf, type Dispatch } from "./tickets";

export interface DispatchView {
  board: BoardState;
  fx: FlowIndex;
  d: Dispatch;
}

export interface ShownDispatch extends DispatchView {
  shown: Dispatch;
  filter: BoardFilter;
}

export function useDispatch(now: number): DispatchView | null {
  const board = useBoard((s) => s.board);
  const flow = useBoard((s) => s.flow.data);
  const flowOn = board?.flow === true;
  const fx = useMemo(() => new FlowIndex(flowOn ? flow : null), [flow, flowOn]);
  return useMemo(() => {
    if (!board) return null;
    return { board, fx, d: dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now }) };
  }, [board, fx, now]);
}

export function useShownDispatch(now: number): ShownDispatch | null {
  const view = useDispatch(now);
  const filter = useBoardFilter();
  return useMemo(() => {
    if (!view) return null;
    const { board, fx, d } = view;
    const shown = filter.on
      ? dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now, keep: filter.ticket })
      : d;
    return { ...view, shown, filter };
  }, [view, filter, now]);
}
