import { useMemo } from "react";
import { useSnoozeSplit } from "../panes/snooze";
import { useBoardFilter } from "./FilterProvider";

export function useNeedsYouCount(): number {
  const { awake } = useSnoozeSplit();
  const f = useBoardFilter();
  return useMemo(() => (awake ? awake.filter(f.card).length : 0), [awake, f]);
}
