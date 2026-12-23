import { useCallback } from "react";
import { useRevealPane } from "../layout/nav";
import { useBoard } from "../store/react";
import { usePaneMemory } from "./memory";
import { obj } from "./queue";

export const ROUTING_PANE_ID = "routing";

export function useRoutingOpen() {
  return usePaneMemory<boolean>("route:open", false);
}

export function useRoutingAsk() {
  return usePaneMemory<boolean>("route:focus", false);
}

export function useRoutingShown(): boolean {
  return useBoard((s) => !!obj(s.board?.routing));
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
