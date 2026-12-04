import { useCallback } from "react";
import { useRevealPane } from "../layout/nav";
import { usePaneMemory } from "./memory";

export const ROUTING_PANE_ID = "routing";

export function useRoutingOpen() {
  return usePaneMemory<boolean>("route:open", false);
}

export function useRoutingAsk() {
  return usePaneMemory<boolean>("route:focus", false);
}

export function useRevealRouting(): () => void {
  const reveal = useRevealPane();
  const [, setOpen] = useRoutingOpen();
  const [, setAsk] = useRoutingAsk();
  return useCallback(() => {
    setOpen(true);
    setAsk(true);
    reveal(ROUTING_PANE_ID);
  }, [reveal, setOpen, setAsk]);
}
