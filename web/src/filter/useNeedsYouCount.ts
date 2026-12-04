import { useBoard } from "../store/react";

export function useNeedsYouCount(): number {
  return useBoard((s) => s.board?.cards.length ?? 0);
}
