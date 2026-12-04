import { useMemo } from "react";
import { useBoard } from "../store/react";
import { useBoardFilter } from "./FilterProvider";

export function useNeedsYouCount(): number {
  const cards = useBoard((s) => s.board?.cards);
  const f = useBoardFilter();
  return useMemo(() => (cards ? cards.filter(f.card).length : 0), [cards, f]);
}
