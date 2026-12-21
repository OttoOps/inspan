import { useLayoutEffect, useRef } from "react";
import { hmAt, stamp } from "../shell/time";
import { Icon } from "../layout/icons";
import type { GlanceState } from "./glance";
import { ProjectButton } from "./GlanceProjectDetails";
import type { GlanceRow, Kept } from "./initiatives";
import { prerequisiteDelta, workerCountChanged, type Transition, type useGlanceVisit } from "./glanceVisit";

const label: Record<GlanceState, string> = {
  moving: "moving", blocked: "blocked", stalled: "stalled", needs: "needs you", waiting: "waiting", done: "complete",
};

function status({ state, activity }: Transition["now"]) {
  const work = activity === "worker" ? "worker running" : activity === "ticket" ? "ticket active" : "";
  if (state === "moving") return work || "starting";
  return work ? `${label[state]}, ${work}` : label[state];
}

const count = (n: number, noun: string) => `${n} ${noun}${n === 1 ? "" : "s"}`;

export function transitionText({ before, now }: Transition) {
  if (before.state === now.state) {
    const delta = prerequisiteDelta(before, now);
    const countChanged = workerCountChanged(before, now);
    if (delta || (countChanged && before.activity === now.activity)) {
      const change = delta ? `${Math.abs(delta)} ${delta < 0 ? "fewer" : "more"} prerequisite${Math.abs(delta) === 1 ? "" : "s"}` : "";
      const workers = countChanged ? count(now.workers!, "worker") : "";
      return [change, workers, now.state === "blocked" && "still blocked"].filter(Boolean).join(", ");
    }
    if (now.activity === "worker") return now.state === "blocked" ? "worker running, still blocked" : "worker now running";
    if (before.activity === "worker") return now.activity === "ticket" ? "worker stopped, ticket active" : "no worker running";
    return now.activity === "ticket" ? "ticket now active" : "ticket no longer active";
  }
  if (now.state === "moving" && now.activity && now.activity === before.activity) {
    const change = before.state === "needs" ? "no longer needs you" : before.state === "blocked" ? "unblocked" : `no longer ${label[before.state]}`;
    return `${change}, ${now.activity === "worker" ? "worker still running" : "ticket still active"}`;
  }
  if (before.state === "blocked") {
    if (now.state === "moving" && now.activity === "worker") return "unblocked and running";
    if (now.state === "moving" && now.activity === "ticket") return "unblocked, ticket active";
    if (now.state === "waiting" && !now.activity) return "unblocked, still waiting";
  }
  if (now.state === "moving" && now.activity === "worker") return "worker now running";
  if (now.state === "moving" && now.activity === "ticket") return "ticket now active";
  if (now.state === "done") return "completed";
  if (now.state === "needs") return "now needs you";
  return `now ${status(now)}`;
}

const priority: Record<GlanceState, number> = { blocked: 0, stalled: 1, needs: 2, moving: 3, done: 4, waiting: 5 };

interface ChangesProps {
  held: boolean;
  since: ReturnType<typeof useGlanceVisit>["since"];
  names: Map<string, string>;
  projects: Kept<GlanceRow>[];
  arrivals: number;
  onArrivals: () => void;
  onInspect: (id: string, from: HTMLElement) => void;
  onHistory: () => void;
}

export function GlanceChanges(props: ChangesProps) {
  const saved = useRef<Pick<ChangesProps, "since" | "names" | "arrivals" | "projects"> | null>(null);
  const { held, onArrivals, onInspect, onHistory } = props;
  const { since, names, arrivals, projects } = held && saved.current ? saved.current : props;
  useLayoutEffect(() => {
    if (!held) saved.current = { since, names, arrivals, projects };
  });
  if (!since) return null;
  const byId = new Map(projects.map(p => [p.x.id, p]));
  const changes = since.changes.filter(change => names.has(change.id) && byId.has(change.id))
    .sort((a, b) => priority[a.now.state] - priority[b.now.state]);
  const { activity, at } = since;
  const lead = changes[0];
  if (!lead && !activity && !arrivals) return null;
  const unavailable = held && !props.since?.activity;
  const recent = activity && (unavailable ? "History unavailable" : [
    activity.merges && `${activity.merges} ${activity.merges === 1 ? "merge" : "merges"}`,
    activity.starts && `${activity.starts} ${activity.starts === 1 ? "start" : "starts"}`,
  ].filter(Boolean).join(" · "));
  const incoming = arrivals ? `${arrivals} new ${arrivals === 1 ? "request" : "requests"}` : "";
  const title = stamp(new Date(at).toISOString());
  const sameDay = new Date(at).toDateString() === new Date().toDateString();
  return (
    <details className="pg-changes">
      <summary>
        <span>{sameDay ? `Since ${hmAt(at)}` : "Since your last visit"}</span>
        {lead ? <b data-state={lead.now.state}>{names.get(lead.id)} · {transitionText(lead)}{changes.length > 1 ? ` +${changes.length - 1}` : ""}</b> : null}
        {incoming ? <b data-state="needs">{incoming}</b> : !lead ? <b>{recent}</b> : null}
        <Icon name="chevron" small />
      </summary>
      <div className="pg-then">
        <span>Compared with your last visit at {title ?? hmAt(at)} on this device</span>
        {incoming ? <button type="button" aria-disabled={held || undefined} onClick={held ? undefined : onArrivals}>Review {incoming}<Icon name="chevron" small /></button> : null}
        {changes.map(({ id, before, now }) => (
          <ProjectButton key={id} row={byId.get(id)!.x} label={names.get(id)} gone={held || byId.get(id)!.gone} onInspect={onInspect}>
            <b>{names.get(id)}</b>
            {status(before) !== status(now) ? <span>{status(before)} → <strong data-state={now.state}>{status(now)}</strong></span> : null}
            {workerCountChanged(before, now) ? <span>{count(before.workers!, "worker")} → <strong>{count(now.workers!, "worker")}</strong></span> : null}
            {prerequisiteDelta(before, now) ? <span>{count(before.prerequisites!, "prerequisite")} → <strong>{count(now.prerequisites!, "prerequisite")}</strong></span> : null}
            <Icon name="chevron" small />
          </ProjectButton>
        ))}
        {recent ? <button type="button" aria-disabled={held || undefined} onClick={held ? undefined : onHistory}>{unavailable ? recent : `Recorded since then · ${recent}`}<Icon name="chevron" small /></button> : null}
      </div>
    </details>
  );
}
