import { useCallback } from "react";
import { cardKey } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useRevealPane } from "../layout/nav";

const JUMP_FRAMES = 30;

const shownEl = (el: Element | null): el is HTMLElement => el instanceof HTMLElement && el.isConnected && !el.closest("[hidden]");

export function useCardJump(gone: (card: PlacedCard) => void): (card: PlacedCard, then?: () => void) => void {
  const reveal = useRevealPane();
  return useCallback(
    (card: PlacedCard, then?: () => void) => {
      const key = cardKey(card);
      reveal("needs");
      let left = JUMP_FRAMES;
      const seek = () => {
        const item = [...document.querySelectorAll<HTMLElement>(`[data-pane="needs"] .nc-item`)].find((x) => x.dataset.key === key);
        const el = item?.querySelector<HTMLElement>("[data-card]") ?? null;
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
