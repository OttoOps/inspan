import { useContext, useLayoutEffect, useMemo, useRef, useState } from "react";
import { cardKey } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useBoardFilter } from "../filter/FilterProvider";
import { GlanceContext, GlanceOverviewSlot } from "../layout/context";
import { Icon, type IconName } from "../layout/icons";
import { useBoard } from "../store/react";
import { isStale } from "../store/store";
import { glanceState, STATUS_LABEL, type GlanceScope, type GlanceState, type glancePortfolio, type GlanceList } from "./glance";
import { GlanceChanges } from "./GlanceChanges";
import { useGlanceVisit } from "./glanceVisit";
import { projectNames, workBrief, workEvidence, taskTitle } from "./glanceBrief";
import { LastHour } from "./GlanceMovement";
import { doneOf, type GlanceRow, type Kept, unread } from "./initiatives";
import type { Moved } from "./movement";
import { isFail, keepCausesTogether, sortCards } from "./needs";
import { RequestPreview } from "./NeedsYou";
import type { DispatchView } from "./useDispatch";

const icons: Record<GlanceState, IconName> = {
  moving: "activity", blocked: "blocker", stalled: "snooze", needs: "ask", waiting: "pause", done: "clear",
};

interface OverviewProps {
  lists: ReturnType<typeof glancePortfolio>;
  chosen: GlanceScope | null;
  selected: GlanceState | null;
  onShow: (next: GlanceList, stay?: boolean) => void;
  view: DispatchView;
  moved: Moved;
  refresh: () => void;
  onInspect: (id: string, from: HTMLElement) => void;
  onDetails: (what: "initiatives" | "history" | "needs" | "details") => void;
  jump: (card: PlacedCard, from: HTMLElement) => void;
}

function Progress({ row }: { row: GlanceRow }) {
  const d = doneOf(row);
  return (
    <span className="pg-progress" title={d.label}>
      {d.bar && !row.more && row.total ? <progress aria-hidden="true" value={row.done} max={row.total} /> : null}
      <span aria-hidden="true">{d.n}{row.total === null ? " open" : d.rest}</span>
      <span className="sr">{d.label}</span>
    </span>
  );
}

function workName(row: GlanceRow) {
  return row.name.replace(/^Epic:\s+/i, "");
}

function WorkRow({ slot: { x, gone }, onInspect }: { slot: Kept<GlanceRow>; onInspect: OverviewProps["onInspect"] }) {
  const state = glanceState(x);
  const name = workName(x);
  const why = workBrief(x);
  const evidence = workEvidence(x);
  return (
    <button
      type="button"
      className="pg-work"
      data-state={state}
      data-work={x.id}
      aria-disabled={gone || undefined}
      title={gone ? undefined : `${x.name} · ${evidence}`}
      onClick={gone ? undefined : e => onInspect(x.id, e.currentTarget)}
    >
      <Icon name={icons[state]} />
      <span className="pg-name">{name}</span>
      {gone ? null : <Progress row={x} />}
      <span className="pg-why">
        <span className="sr">{x.word} · </span>
        {gone ? "No longer listed" : why}
        {!gone && state === "blocked" && x.dependency && x.motion ? <span className="pg-running"> Running · {taskTitle(x.motion)}</span> : null}
      </span>
      <Icon name="chevron" small />
    </button>
  );
}

function WorkList({ title, list, limit, moving, onInspect }: {
  title: string;
  list: Kept<GlanceRow>[];
  limit: number;
  moving: boolean;
  onInspect: OverviewProps["onInspect"];
}) {
  const [expanded, expand] = useState(false);
  if (!list.length) return null;
  const compact = moving && list.length === 2;
  const showAll = list.length > limit || compact;
  const visible = expanded ? list : list.slice(0, limit);
  const stalled = list.find(s => s.x.stall || glanceState(s.x) === "stalled");
  if (stalled && !visible.includes(stalled)) visible[limit - 1] = stalled;
  return (
    <section className="pg-lane" data-compact={moving && !expanded ? "" : undefined}>
      <h3>
        {title}
        {list.some(s => s.x.total !== null) && list.length <= limit ? <span>Issues done</span> : null}
        {showAll ? (
          <button type="button" className="pg-rest" data-small={compact ? "" : undefined} aria-expanded={expanded} onClick={() => expand(!expanded)}>
            {expanded ? "Show fewer" : `See all ${list.length}`}
          </button>
        ) : null}
      </h3>
      {visible.map(s => <WorkRow key={s.key} slot={s} onInspect={onInspect} />)}
    </section>
  );
}

function StatusTicks({ count, total }: { count: number; total: number }) {
  return (
    <span className="pg-ticks" aria-hidden="true">
      {Array.from({ length: total <= 40 ? count : 1 }, (_, i) => <i key={i} />)}
    </span>
  );
}

export function GlanceOverview({ lists, chosen, selected, onShow, view, moved, refresh, onInspect, onDetails, jump }: OverviewProps) {
  const { d, board, fx, now } = view;
  const phone = useContext(GlanceContext) === "phone";
  const filter = useBoardFilter();
  const offline = useBoard(s => s.connection !== "live");
  const stale = useBoard(isStale);
  const syncing = useBoard(s => s.board?.flow && !s.flow.data && !s.flow.error);
  const down = board.service?.t3?.connected === false;
  const { selection, onPreview } = useContext(GlanceOverviewSlot) ?? {};
  const saved = selection?.current?.filter === filter.sig ? selection.current : null;
  const [more, expand] = useState(saved?.more ?? false);
  useLayoutEffect(() => {
    if (selection) selection.current = { filter: filter.sig, scope: chosen, status: selected, more };
  }, [selection, filter.sig, chosen, selected, more]);
  const { scope, statuses: counts, included, held } = lists;
  const all = included.items;
  const outside = scope === "current" ? lists.all.items.filter(({ x, gone }) => !gone && !x.current && glanceState(x) === "blocked").length : 0;
  const clearance = [
    outside ? `${outside} blocked outside Current work · See All groups` : !counts.some(c => c.state === "blocked") && (filter.on ? "No blocks in filtered work" : "No blocks"),
    !d.attention.due.length && !d.attention.pending.length && "Nothing due",
  ].filter(Boolean).join(" · ");
  const legend = counts.length > 3 || counts.some(c => c.count * 6 < all.length);
  const rows = counts.find(c => c.state === selected)?.items ?? all;
  const asks = useMemo(() => keepCausesTogether(sortCards(d.attention.due, fx, board.tree), board.causes).filter(filter.card), [d, fx, board, filter]);
  const kept = useRef(asks);
  const pending = useRef(new Set<string>());
  const restored = phone && pending.current.size ? asks.filter(c => pending.current.has(cardKey(c))) : [];
  const heldAsks = held ? [...kept.current, ...restored.filter(c => !kept.current.some(k => cardKey(k) === cardKey(c)))] : asks;
  const revealRestored = restored.some(c => heldAsks.findIndex(k => cardKey(k) === cardKey(c)) >= 3);
  useLayoutEffect(() => {
    kept.current = heldAsks;
    pending.current = new Set(d.attention.pending.map(cardKey));
    if (revealRestored) expand(true);
  });
  const byKey = new Map(asks.map(c => [cardKey(c), c]));
  const changes = lists.updates || (held && (
    asks.length !== heldAsks.length || asks.some((c, i) => cardKey(heldAsks[i]!) !== cardKey(c))
  ));
  const keptRows = useRef(new Map<string, GlanceRow>());
  const cardRows = new Map<string, GlanceRow>();
  for (const { x, gone } of lists.all.items) if (!gone) {
    const source = lists.latest?.get(x.id) ?? x;
    for (const a of [...source.asks, ...source.offers]) cardRows.set(cardKey(a.card), x);
  }
  if (held) for (const card of heldAsks) {
    const key = cardKey(card);
    const previous = keptRows.current.get(key);
    if (previous && !byKey.has(key)) cardRows.set(key, previous);
  }
  useLayoutEffect(() => { keptRows.current = cardRows; });
  const visibleIds = new Set(rows.map(s => s.x.id));
  const cards = heldAsks.filter(c => {
    const row = cardRows.get(cardKey(c));
    return !selected || (row && visibleIds.has(row.id));
  });
  const active = board.capacity?.activeRunningWorkers;
  const unconfirmed = d.every.some(unread);
  const workers = active == null ? "Worker count unknown" : active === 0 ? "No workers running" : `${active} ${active === 1 ? "worker" : "workers"} running`;
  const idle = d.every.filter(t => !t.isEpicWatcher && !unread(t) && t.status === "idle" && !t.workers?.some(w => !w.done && w.status === "running")).length;
  const uncertain = offline || stale || syncing || down || unconfirmed;
  const hidden = d.attention.due.length - asks.length;
  const names = projectNames(all);
  const { heading, since } = useGlanceVisit(board.service?.modelsSession, lists.all.items, moved.movement, !uncertain && !filter.on && !changes && !selected);
  const reset = (next: GlanceScope) => {
    onShow(next, true);
    expand(false);
  };
  const control = (list: GlanceScope | "tickets" | "workers") => ({
    disabled: !lists[list].items.length,
    "aria-disabled": !lists[list].count || undefined,
    onClick: () => {
      if (!lists[list].count) return;
      if (list === "current" || list === "all") reset(list);
      else onShow(list);
    },
  });
  const lane = (title: string, list: Kept<GlanceRow>[], limit = 4, moving = false) => list.length ? (
    <WorkList key={title} title={title} list={list} moving={moving && !selected} limit={selected ? list.length : limit} onInspect={onInspect} />
  ) : null;
  const matching = (state: GlanceState) => rows.filter(({ x }) => glanceState(x) === state);
  const requests = cards.length ? (
    <section className="pg-requests" data-blocker={isFail(cards[0]!) ? "" : undefined}>
      <h3>Waiting for you <span>{cards.filter(c => byKey.has(cardKey(c))).length} due {selected ? "in selection" : filter.on ? "in view" : "board-wide"}</span></h3>
      {(more || selected || revealRestored ? cards : cards.slice(0, 3)).map(c => {
        const key = cardKey(c);
        const fresh = byKey.get(key);
        const row = cardRows.get(key);
        const linkParent = row && ((glanceState(row) === "needs" && !row.motion && !row.stall) || !visibleIds.has(row.id));
        return (
          <div className="pg-request" key={key}>
            <button type="button" className="pg-question" data-ask={c.id} data-request-key={key} aria-disabled={!fresh || undefined} onClick={fresh ? e => {
              onPreview?.(key);
              jump(fresh, e.currentTarget);
            } : undefined}>
              {fresh ? <RequestPreview card={fresh} now={now} initiative={row && !linkParent ? workName(row) : undefined} /> : <strong>Request changed</strong>}
            </button>
            {row && linkParent ? (
              <button type="button" className="pg-parent" title={row.name} aria-disabled={!fresh || undefined} onClick={fresh ? e => onInspect(row.id, e.currentTarget) : undefined}>
                <span>{workName(row)}</span>
                <Progress row={row} />
              </button>
            ) : null}
          </div>
        );
      })}
      {!selected && cards.length > 3 ? <button type="button" className="pg-link" onClick={() => expand(!more)}>{more ? "Show fewer requests" : `See all ${cards.length} requests`}</button> : null}
    </section>
  ) : null;
  const needs = matching("needs");
  const moving = lane("What’s moving", rows.filter(({ x }) => glanceState(x) === "moving" || (glanceState(x) === "needs" && x.motion && !x.stall)), 2, true);
  const stuck = lane("What’s stuck", [...matching("blocked"), ...matching("stalled"), ...needs.filter(({ x }) => x.stall)], phone && cards.length ? 2 : 4);
  const remaining = lane("Needs attention", needs.filter(({ x }) => !x.motion && !x.stall && !x.delay && !cards.some(c => cardRows.get(cardKey(c)) === x)));
  const waiting = lane("Waiting", [...matching("waiting"), ...needs.filter(({ x }) => !x.motion && !x.stall && x.delay)]);
  const done = lane("Completed", matching("done"));
  return (
    <section className="pg-hero" tabIndex={-1} data-hold-free="" aria-label="Initiative progress" data-ask-home="initiatives" data-ask-tab={phone ? "glance" : undefined}>
      <div className="pg-intro">
        <div className="pg-heading" ref={heading}>
          <h2>{offline ? "Board offline" : down || unconfirmed ? "Worker status unconfirmed" : workers}</h2>
          {changes ? (
            <button type="button" className="pg-update" onClick={e => {
              e.currentTarget.closest<HTMLElement>(".pg-hero")?.focus({ preventScroll: true });
              refresh();
            }}>Show updates</button>
          ) : (
            <span>{filter.on ? "Board-wide workers · Filtered work" : idle ? `${idle} idle ${idle === 1 ? "ticket" : "tickets"}` : null}</span>
          )}
        </div>
        <GlanceChanges since={since} names={names} onInspect={onInspect} onHistory={() => onDetails("history")} />
        <LastHour movement={moved.movement} view={view} onOpen={() => onDetails("history")} />
      </div>
      {uncertain || hidden || d.attention.pending.length ? (
        <div className="pg-note" role="status">
          {offline || down ? `Last known work · ${workers}` : unconfirmed ? `Last known · ${workers}` : null}
          {stale && !offline ? " Board stale · Check sync" : syncing ? " Updating initiatives" : null}
          {hidden ? ` ${hidden} due, hidden by the filter` : null}
          {d.attention.pending.length ? <button type="button" onClick={() => onDetails("needs")}>{d.attention.pending.length} pending · Review replies</button> : null}
        </div>
      ) : null}
      <div className="pg-scopes">
        <div role="group" aria-label="Work included">
          <button type="button" title="Initiatives with open tickets or queued work" {...control("current")} aria-pressed={scope === "current"}>Current work <b>{lists.current.count}</b></button>
          <button type="button" title="Include standalone, unstarted and completed work" {...control("all")} aria-pressed={scope === "all"}>All groups <b>{lists.all.count}</b></button>
        </div>
        <span>{scope === "current" ? "Open tickets and queued work" : "Includes standalone and completed work"}</span>
        {!phone ? <button type="button" className="pg-link" onClick={() => onDetails("details")}>Board details <Icon name="expand" small /></button> : null}
      </div>
      <div className="pg-summary" role="group" aria-label="Filter by initiative status" data-legend={legend ? "" : undefined}>
        {legend ? (
          <div className="pg-distribution" aria-hidden="true">
            {counts.map(({ state, count }) => (
              <span key={state} data-state={state} data-dim={selected && selected !== state ? "" : undefined} style={{ flexGrow: count }}>
                <StatusTicks count={count} total={all.length} />
              </span>
            ))}
          </div>
        ) : null}
        {counts.map(({ state, count }) => (
          <button key={state} type="button" data-state={state} aria-pressed={state === selected} aria-disabled={!count || undefined} style={legend ? undefined : { flexGrow: count }} onClick={event => {
            if (!count) return;
            const keyboard = event.detail === 0;
            const stayInOverview = phone ? !keyboard : keyboard;
            onShow(state === selected ? scope : state, stayInOverview || state === selected);
            expand(false);
          }}>
            {legend ? null : <StatusTicks count={count} total={all.length} />}
            <span><Icon name={icons[state]} small />{count} {state === "needs" && count === 1 ? "needs you" : STATUS_LABEL[state]}</span>
          </button>
        ))}
      </div>
      {selected ? <button type="button" className="pg-link" onClick={() => reset(scope)}>Clear status filter</button> : null}
      {!uncertain && !changes && !selected && clearance ? <p className="pg-clear">{clearance}</p> : null}
      {!all.length ? <p className="pg-clear">{filter.on ? "No matching initiatives" : uncertain ? "Progress unconfirmed" : "No current initiatives"}</p> : null}
      <div className="pg-columns">
        {moving || stuck || remaining || waiting || done ? (
          <div className="pg-groups">
            {moving}{stuck}{remaining}
            {waiting || done ? <div className="pg-later">{waiting}{done}</div> : null}
          </div>
        ) : null}
        {requests}
      </div>
      <div className="pg-links">
        <div className="pg-activity" role="group" aria-label="Across all matching groups">
          <button type="button" {...control("workers")}>{lists.workers.count} {lists.workers.count === 1 ? "worker" : "workers"} running</button>
          <button type="button" {...control("tickets")}>{lists.tickets.count} open {lists.tickets.count === 1 ? "ticket" : "tickets"}</button>
        </div>
        <button type="button" onClick={() => onDetails("initiatives")}>Initiative details <Icon name="chevron" small /></button>
        <button type="button" onClick={() => onDetails("needs")}>Needs you <Icon name="chevron" small /></button>
      </div>
    </section>
  );
}
