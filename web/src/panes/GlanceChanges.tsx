import { hmAt, stamp } from "../shell/time";
import { Icon } from "../layout/icons";
import type { GlanceState } from "./glance";
import type { Transition, useGlanceVisit } from "./glanceVisit";

const label: Record<GlanceState, string> = {
  moving: "moving", blocked: "blocked", stalled: "stalled", needs: "needs you", waiting: "waiting", done: "complete",
};

function status({ state, running }: Transition["now"]) {
  if (state === "moving") return running ? "running" : "starting";
  return running ? `${label[state]}, also running` : label[state];
}

interface ChangesProps {
  since: ReturnType<typeof useGlanceVisit>["since"];
  names: Map<string, string>;
  onInspect: (id: string, from: HTMLElement) => void;
  onHistory: () => void;
}

export function GlanceChanges({ since, names, onInspect, onHistory }: ChangesProps) {
  if (!since) return null;
  const changes = since.changes.filter(change => names.has(change.id));
  const { activity, at } = since;
  const lead = changes[0];
  if (!lead && !activity) return null;
  const recent = activity && [
    activity.merges && `${activity.merges} ${activity.merges === 1 ? "merge" : "merges"}`,
    activity.starts && `${activity.starts} ${activity.starts === 1 ? "start" : "starts"}`,
  ].filter(Boolean).join(" · ");
  const title = stamp(new Date(at).toISOString());
  return (
    <details className="pg-changes">
      <summary>
        <span>Since your last visit</span>
        {lead ? <b data-state={lead.now.state}>{names.get(lead.id)} · {status(lead.now)}{changes.length > 1 ? ` +${changes.length - 1}` : ""}</b> : <b>{recent}</b>}
        <Icon name="chevron" small />
      </summary>
      <div className="pg-then">
        <span>Compared with {title ?? hmAt(at)} on this device</span>
        {changes.map(({ id, before, now }) => (
          <button key={id} type="button" onClick={e => onInspect(id, e.currentTarget)}>
            <b>{names.get(id)}</b>
            <span>{status(before)} → <strong data-state={now.state}>{status(now)}</strong></span>
            <Icon name="chevron" small />
          </button>
        ))}
        {recent ? <button type="button" onClick={onHistory}>Recorded since then · {recent}<Icon name="chevron" small /></button> : null}
      </div>
    </details>
  );
}
