import { useMemo } from "react";
import { tallyOf, useAttention, type Tally } from "../panes/attention";
import { useBoard } from "../store/react";
import { useBoardFilter } from "./FilterProvider";

export function useNeedsTally(): Tally | null {
  const a = useAttention();
  const f = useBoardFilter();
  const notices = useBoard((s) => s.notices.filter((n) => n.tone === "fail").length);
  const live = useBoard((s) => s.connection === "live");
  return useMemo(() => (a ? tallyOf(a, f.card, { notices, live }) : null), [a, f, notices, live]);
}

export function useNeedsYouCount(): number {
  return useNeedsTally()?.due ?? 0;
}
