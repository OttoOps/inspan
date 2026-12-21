import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Icon } from "../layout/icons";
import { activityLabel, glanceState, type glancePortfolio, type GlanceState } from "./glance";
import { dependencyReason, taskTitle, workBrief, workEvidence } from "./glanceBrief";
import { GlanceStream } from "./GlanceStream";
import { useProjectDetails } from "./GlanceProjectDetails";
import { doneOf, type GlanceRow, type Kept } from "./initiatives";

type Band = ReturnType<typeof glancePortfolio>["statuses"][number];

const heading: Record<GlanceState, string> = {
  moving: "What’s moving", blocked: "What’s blocked", stalled: "What’s stuck",
  needs: "Work awaiting your input", waiting: "What’s waiting", done: "Completed work",
};

interface ProjectsProps {
  bands: Band[];
  names: Map<string, string>;
  affected: ReadonlySet<string>;
  phone: boolean;
  hasRequests: boolean;
  brief: boolean;
  named: GlanceRow[];
  activity: ReactNode;
  held: boolean;
  selected: GlanceState | null;
  onSelect: (state: GlanceState) => void;
  onClear: () => void;
  onInspect: (id: string, from: HTMLElement) => void;
}

export function Progress({ row }: { row: GlanceRow }) {
  const d = doneOf(row);
  return (
    <span className="pg-progress" title={d.label}>
      {d.bar && !row.more && row.total ? <progress aria-hidden="true" value={row.done} max={row.total} /> : null}
      <span aria-hidden="true">{d.n}{row.total === null ? " open" : d.rest}</span>
      <span className="sr">{d.label}</span>
    </span>
  );
}

function reason(row: GlanceRow, name: string, state: GlanceState) {
  if (state === "needs" && !row.stall && !row.motion && !row.delay && (row.asks.length || row.offers.length)) return {};
  if (state === "blocked" && row.dependency) {
    const { prefix, labels, suffix } = dependencyReason(row.dependency);
    const pair = labels.length > 1;
    return {
      join: pair ? "is blocked by" : null,
      detail: (
        <>
          {pair ? null : prefix}<strong className="pg-prerequisite">{labels[0]}</strong>
          {pair ? <> <span className="pg-prerequisite">and <strong>{labels[1]}</strong></span></> : null}
          {suffix}{row.stall ? " · " + row.stall : null}
        </>
      ),
    };
  }
  const why = workBrief(row, name);
  return { detail: state === "blocked" || state === "stalled" ? <strong>{why}</strong> : why };
}

function WorkRow({ slot: { x, gone }, names, onInspect, named, compact }: Pick<ProjectsProps, "names" | "onInspect"> & { slot: Kept<GlanceRow>; named?: GlanceRow[]; compact?: boolean }) {
  const state = glanceState(x);
  const name = names.get(x.id) ?? x.name;
  const ref = compact && name.length > 32 && /^epic:([^/\s]+\/[^#\s]+#\d+)$/.exec(x.id)?.[1];
  const label = ref && ref.length < name.length ? ref : name;
  const { join, detail } = reason(x, name, state);
  const details = useProjectDetails(x, onInspect, { gone, label, reason: typeof detail === "string" ? detail : undefined });
  const concurrent = state === "blocked" && x.motion && !named?.includes(x);
  const button = (
    <button
      type="button"
      className="pg-work"
      data-state={state}
      data-work={x.id}
      aria-disabled={gone || undefined}
      title={gone ? undefined : `${x.name} · ${workEvidence(x)}`}
      {...details.trigger}
    >
      <span className="pg-subject"><span className="pg-name">{label}</span>{!gone && join ? <span className="pg-join" aria-hidden="true"> {join}</span> : null}</span>
      {state === "needs" && x.motion && !gone ? <span className="pg-running">{activityLabel(x)}</span> : null}
      {gone ? null : <Progress row={x} />}
      <span className="pg-why">
        <span className="sr">{x.word} · {join && !gone ? "Waiting on " : null}</span>
        {gone ? "No longer listed" : detail}
        {!gone && concurrent ? <span className="pg-running">{activityLabel(x)} · {taskTitle(x.motion)}</span> : null}
      </span>
      <Icon name="chevron" small />
    </button>
  );
  return <>{button}{details.panel}</>;
}

export function GlanceProjects(props: ProjectsProps) {
  const { bands, phone, names, affected, onSelect, onInspect, selected, hasRequests, brief } = props;
  const priority = ({ x }: Kept<GlanceRow>) => x.stall ? 0 : x.motion ? 1 : affected.has(x.id) ? 2 : x.delay ? 3 : 4;
  const [expanded, expand] = useState<GlanceState | null>(null);
  const occupied = useRef(new Map<GlanceState, number>());
  const count = (state: GlanceState) => bands.find(b => b.state === state)?.items.length ?? 0;
  const stuck = count("blocked") + count("stalled");
  const changedBlock = bands.some(b => b.state === "blocked" && b.items.some(s => affected.has(s.x.id)));
  const both = count("stalled") || changedBlock || (!hasRequests && !brief);
  const shortBlocks = !hasRequests && bands.every(b => b.state !== "blocked" || b.items.every(s =>
    !s.x.motion && !s.x.stall && !s.x.dependency && workBrief(s.x).length <= 40));
  const showTogether = stuck <= 4 && (shortBlocks || count("stalled") > 0);
  const stuckLimit = !phone && (!brief || showTogether || (!hasRequests && stuck <= 3)) ? 4 : both ? 2 : 1;
  const parallel = bands.find(b => b.state === "needs")?.items.find(s => s.x.motion && !s.x.stall);
  const size = bands.reduce((sum, b) => sum + b.count, 0);
  const dense = size > 16;
  const waits: Kept<GlanceRow>[] = [];
  const rows = bands.map(({ items, state }, index) => {
    const blocked = state === "blocked";
    const issue = blocked || state === "stalled";
    const key: GlanceState = issue ? "blocked" : state;
    const candidates = items.filter(s => {
      if (s === parallel) return false;
      if (brief && bands.length === 1 && state === "needs") return true;
      if (brief && bands.length > 1 && state === "waiting" && !affected.has(s.x.id) && !s.x.stall && !s.x.motion && !s.x.ready) return false;
      if (!hasRequests || s.x.motion || s.x.stall || affected.has(s.x.id)) return true;
      if (state === "waiting" && bands.length === 1) return true;
      if ((state === "needs" || state === "waiting") && s.x.delay) {
        waits.push(s);
        return false;
      }
      if (state === "needs") return !s.x.asks.length && !s.x.offers.length;
      return state !== "waiting";
    });
    const total = issue ? stuck : candidates.length;
    const simple = brief || hasRequests || (phone && size > 5 && stuck > 0);
    const limit = issue ? stuckLimit : state === "moving" ? (dense ? 1 : 3) : simple && bands.length > 1 ? 1 : 3;
    const open = expanded === key;
    const combined = issue && count("blocked") && count("stalled");
    const control = !selected && total > limit && (!brief || combined) && (state !== "stalled" || !count("blocked"));
    const quota = blocked && count("stalled") ? limit - 1 : state === "stalled" ? Math.max(1, limit - count("blocked")) : limit;
    const ordered = candidates.sort((a, b) => priority(a) - priority(b));
    let end = props.held ? Math.max(quota, occupied.current.get(state) ?? 0) : quota;
    if (props.held && ordered.slice(0, end).every(s => s.gone)) {
      end = Math.max(end, ordered.findIndex(s => !s.gone) + 1);
    }
    const shown = selected ? items : open ? candidates : ordered.slice(0, end);
    return { state, key, total, control, open, shown, index, end };
  });
  useLayoutEffect(() => {
    if (!selected) occupied.current = new Map(rows.map(b => [b.state, b.end]));
  });

  return (
    <div className="pg-groups" data-filtered={selected || undefined}>
      <div className="pg-panel">
        {parallel && !selected ? (
          <div className="pg-parallel">
            <WorkRow slot={parallel} names={names} onInspect={onInspect} compact={phone && hasRequests} />
          </div>
        ) : null}
        {dense ? (
          <div className="pg-distribution" aria-hidden="true">
            {bands.map(({ state, count }) => <span key={state} data-state={state} data-dim={selected && selected !== state ? "" : undefined} style={{ flexGrow: count }} />)}
          </div>
        ) : null}
        <div className="pg-map" style={{ gridTemplateRows: `repeat(${bands.length}, auto auto)` }}>
          <GlanceStream bands={bands} selected={selected} onSelect={state => { expand(null); onSelect(state); }} />
          {rows.map(({ state, key, index, control, total, open }) => state === selected ? (
            <button type="button" className="pg-rest" key={state} style={{ gridRow: index * 2 + 1 }} aria-label="Clear status filter" onClick={props.onClear}>
              Clear filter
            </button>
          ) : control ? (
            <button type="button" className="pg-rest" key={state} style={{ gridRow: index * 2 + 1 }} aria-expanded={open} onClick={() => expand(open ? null : key)}>
              {open ? "Show fewer" : `See all ${total}`}
            </button>
          ) : null)}
          {rows.map(({ state, index, shown }) => (
            <section className="pg-lane" key={state} data-state={state} style={{ gridRow: index * 2 + 2 }}>
              {(!selected || selected === state) && shown.length ? (
                <>
                  <h3 className="sr">{state === "needs" && shown.some(s => s.x.stall) ? "What’s stuck and needs you" : heading[state]}</h3>
                  {shown.map(s => <WorkRow key={s.key} slot={s} names={names} onInspect={onInspect} named={props.named} />)}
                </>
              ) : null}
            </section>
          ))}
        </div>
        {props.activity}
      </div>
      {!brief && !selected && waits.length ? (
        <section className="pg-other">
          <h3>Also waiting</h3>
          {waits.map(s => <WorkRow key={s.key} slot={s} names={names} onInspect={onInspect} />)}
        </section>
      ) : null}
    </div>
  );
}
