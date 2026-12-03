import { useMemo } from "react";
import type { BoardState } from "../api/generated/BoardState";
import { useBoard } from "../store/react";
import { FlowIndex } from "./needs";
import { dispatchOf, type Dispatch } from "./tickets";

export interface DispatchView {
  board: BoardState;
  fx: FlowIndex;
  d: Dispatch;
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
