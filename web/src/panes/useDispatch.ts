import { useMemo } from "react";
import type { BoardState } from "../api/generated/BoardState";
import { useBoardFilter, type BoardFilter } from "../filter/FilterProvider";
import { useBoard, useBoardStore } from "../store/react";
import { sharedAttention, useHeldReplies, useWakeClock, visibleAttention } from "./attention";
import { FlowIndex } from "./needs";
import { dispatchOf, type Dispatch } from "./tickets";

export interface DispatchView {
  board: BoardState;
  fx: FlowIndex;
  d: Dispatch;
  now: number;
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
  const store = useBoardStore();
  const clock = useWakeClock();
  const held = useHeldReplies();
  const t = Math.max(now, clock);
  return useMemo(() => {
    if (!board) return null;
    const attention = sharedAttention(store, board.cards, clock, held);
    return { board, fx, now: t, d: dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: t, attention }) };
  }, [store, board, fx, t, clock, held]);
}

export function useShownDispatch(now: number): ShownDispatch | null {
  const view = useDispatch(now);
  const filter = useBoardFilter();
  return useMemo(() => {
    if (!view) return null;
    const { board, fx, d, now: at } = view;
    const shown = filter.on
      ? dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: at, keep: filter.ticket, attention: visibleAttention(d.attention, filter.card) })
      : d;
    return { ...view, shown, filter };
  }, [view, filter]);
}
