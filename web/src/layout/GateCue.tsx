import { Icon } from "./icons";
import type { PaneSummary } from "./registry";

export function quietGate(summary: PaneSummary, quiet = false): string | null {
  return quiet && summary.urgency === "gate" ? summary.text || "needs you" : null;
}

export function GateCue({ text }: { text: string | null }) {
  if (!text) return null;
  return (
    <span className="side-gate" title={text}>
      <Icon name="gate" small />
    </span>
  );
}
