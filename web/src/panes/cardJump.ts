import { useCallback } from "react";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useRevealPane } from "../layout/nav";

const JUMP_FRAMES = 30;

const shownEl = (el: Element | null): el is HTMLElement => el instanceof HTMLElement && el.isConnected && !el.closest("[hidden]");

export function useCardJump(gone: (card: PlacedCard) => void): (card: PlacedCard, then?: () => void) => void {
  const reveal = useRevealPane();
  return useCallback(
    (card: PlacedCard, then?: () => void) => {
      reveal("needs");
      let left = JUMP_FRAMES;
      const seek = () => {
        const el = [...document.querySelectorAll<HTMLElement>(`[data-pane="needs"] [data-card]`)].find((x) => x.dataset.card === card.id);
        if (el && shownEl(el)) {
          el.scrollIntoView?.({ block: "nearest" });
          el.focus({ preventScroll: true });
          then?.();
        } else if (left-- > 0) requestAnimationFrame(seek);
        else gone(card);
      };
      requestAnimationFrame(seek);
    },
    [reveal, gone],
  );
}
