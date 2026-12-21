import { useContext, useLayoutEffect, useMemo, useRef, useState } from "react";
import { cardKey } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useBoardFilter } from "../filter/FilterProvider";
import { GlanceContext, GlanceOverviewSlot } from "../layout/context";
import { Icon } from "../layout/icons";
import { useBoard } from "../store/react";
import { isStale } from "../store/store";
import { activityLabel, glanceState, type GlanceScope, type GlanceState, type glancePortfolio, type GlanceList } from "./glance";
import { GlanceChanges } from "./GlanceChanges";
import { arrivedSince, useGlanceVisit } from "./glanceVisit";
import { GlanceProjects, Progress } from "./GlanceProjects";
import { downstream, headline, projectNames, taskTitle } from "./glanceBrief";
import { LastHour } from "./GlanceMovement";
import { type GlanceRow, unread } from "./initiatives";
import type { Moved } from "./movement";
import { isFail, keepCausesTogether, refKey, sortCards } from "./needs";
import { RequestPreview } from "./NeedsYou";
import type { DispatchView } from "./useDispatch";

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
    !outside && !counts.some(c => c.state === "blocked") && (filter.on ? "No blocks in filtered work" : "No blocks"),
    !d.attention.due.length && !d.attention.pending.length && "Nothing due",
    !filter.on && !d.attention.due.length && d.attention.waits.length > 0 && `${d.attention.waits.length} snoozed`,
  ].filter(Boolean).join(" · ");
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
  const names = projectNames(lists.all.items);
  const last = moved.movement?.events[0];
  const related = last?.kind === "merge" && !uncertain
    ? last.tickets.filter((t, i) => !t.missing && t.issue && filter.historyTicket(last, i)).map(t => refKey(t.issue))
    : [];
  const affected = downstream(all, fx, new Set(related));
  const lead = headline(all, scope === "current", uncertain, asks.length);
  const running = all.filter(s => !s.gone && s.x.workers.length);
  const other = !selected && scope === "current" && !uncertain && !filter.on && !changes
    ? lists.all.items.find(s => !s.gone && !s.x.current && s.x.motion)?.x
    : null;
  const only = running.length === 1 && running[0]!.x.workers.length === active ? names.get(running[0]!.key) : null;
  const calm = !uncertain && !filter.on && !changes && !selected && !d.attention.due.length && !d.attention.pending.length &&
    !other && !outside && !d.attention.waits.length && active != null && counts.every(b => b.state === "done" || b.state === "moving") &&
    (active === 0 || counts.some(b => b.state === "moving"));
  const quiet = calm && active === 0 && counts.every(b => b.state === "done");
  const workName = (row: GlanceRow) => names.get(row.id) ?? row.name;
  const { heading, since } = useGlanceVisit(board.service?.modelsSession, lists.all.items, moved.movement, !uncertain && !filter.on && !changes && !selected, held);
  const requestsList = useRef<HTMLElement>(null);
  const arrivals = since ? cards.filter(c => arrivedSince(c.at, since)).length : 0;
  const showArrivals = () => {
    expand(true);
    requestAnimationFrame(() => {
      const first = requestsList.current?.querySelector<HTMLButtonElement>(".pg-question[data-new]:not([aria-disabled])");
      first?.focus({ preventScroll: true });
      first?.scrollIntoView({ block: "center" });
    });
  };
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
  const requests = cards.length ? (
    <section className="pg-requests" ref={requestsList}>
      <header className="pg-request-heading">
        <h3>Waiting for you <span>{cards.filter(c => byKey.has(cardKey(c))).length} due {selected ? "in selection" : filter.on ? "in view" : "board-wide"}</span></h3>
        {!selected && cards.length > 3 ? (
          <button type="button" className="pg-link" aria-expanded={more} onClick={() => expand(!more)}>
            {more ? "Show fewer" : "See all"}<span className="sr">{more ? " requests" : ` ${cards.length} requests`}</span>
          </button>
        ) : null}
      </header>
      {(more || selected || revealRestored ? cards : cards.slice(0, 3)).map(c => {
        const key = cardKey(c);
        const fresh = byKey.get(key);
        const row = cardRows.get(key);
        const linkParent = row && ((glanceState(row) === "needs" && !row.motion && !row.stall) || !visibleIds.has(row.id));
        return (
          <div className="pg-request" key={key} data-blocker={isFail(c) ? "" : undefined}>
            <button type="button" className="pg-question" data-ask={c.id} data-request-key={key} data-new={fresh && arrivedSince(fresh.at, since) ? "" : undefined} aria-disabled={!fresh || undefined} onClick={fresh ? e => {
              onPreview?.(key);
              jump(fresh, e.currentTarget);
            } : undefined}>
              {fresh ? <RequestPreview card={fresh} now={now} arrived={arrivedSince(fresh.at, since)} initiative={row && !linkParent ? workName(row) : undefined} /> : <strong>Request changed</strong>}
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
    </section>
  ) : null;
  return (
    <section className="pg-hero" data-calm={calm ? "" : undefined} data-quiet={quiet ? "" : undefined} data-uncertain={uncertain ? "" : undefined} tabIndex={-1} data-hold-free="" aria-label="Initiative progress" data-ask-home="initiatives" data-ask-tab={phone ? "glance" : undefined}>
      <div className="pg-intro">
        <div className="pg-heading" ref={heading}>
          <h1><span data-state={lead.tone}>{lead.focus}</span>{lead.rest}</h1>
          <div className="pg-workers">
            <h2>{offline ? "Board offline" : down || unconfirmed ? "Worker status unconfirmed" : workers}</h2>
            {changes ? (
              <button type="button" className="pg-update" onClick={e => {
                e.currentTarget.closest<HTMLElement>(".pg-hero")?.focus({ preventScroll: true });
                refresh();
              }}>Show updates</button>
            ) : (
              <span>{filter.on ? "Board-wide workers · Filtered work" : only && only.length < 24 ? `in ${only}` : !active && idle ? `${idle} idle ${idle === 1 ? "ticket" : "tickets"}` : null}</span>
            )}
          </div>
        </div>
        <GlanceChanges since={since} arrivals={arrivals} onArrivals={showArrivals} names={names} onInspect={onInspect} onHistory={() => onDetails("history")} />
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
      {!uncertain && !changes && !selected && clearance ? <p className="pg-clear">{clearance}</p> : null}
      {other ? (
        <button type="button" className="pg-elsewhere" onClick={e => onInspect(other.id, e.currentTarget)}>
          <span><b>{workName(other)}</b> · {activityLabel(other)} · {taskTitle(other.motion)}</span>
          <Icon name="chevron" small />
        </button>
      ) : null}
      {!all.length ? <p className="pg-clear">{filter.on ? "No matching initiatives" : uncertain ? "Progress unconfirmed" : "No current initiatives"}</p> : null}
      <div className="pg-columns">
        {counts.length ? (
          <GlanceProjects
            key={scope}
            names={names}
            bands={counts}
            affected={affected}
            selected={selected}
            phone={phone}
            hasRequests={!!cards.length}
            onInspect={onInspect}
            onSelect={(state, event) => {
              const keyboard = event.detail === 0;
              const stayInOverview = phone ? !keyboard : keyboard;
              onShow(state === selected ? scope : state, stayInOverview || state === selected);
              expand(false);
            }}
          />
        ) : null}
        {requests}
      </div>
      {selected ? <button type="button" className="pg-link" onClick={() => reset(scope)}>Clear status filter</button> : null}
      {outside && !uncertain && !changes && !selected ? (
        <button type="button" className="pg-link" onClick={() => reset("all")}>
          {outside} blocked outside Current work · Show all <Icon name="chevron" small />
        </button>
      ) : null}
      <div className="pg-scopes">
        <div role="group" aria-label="Work included">
          <button type="button" title="Initiatives with open tickets or queued work" {...control("current")} aria-pressed={scope === "current"}>Current work <b>{lists.current.count}</b></button>
          <button type="button" title="Include standalone, unstarted and completed work" {...control("all")} aria-pressed={scope === "all"}>All groups <b>{lists.all.count}</b></button>
        </div>
        <span>{scope === "current" ? "Open tickets and queued work" : "Includes standalone and completed work"}</span>
        {!phone ? <button type="button" className="pg-link" onClick={() => onDetails("details")}>Board details <Icon name="expand" small /></button> : null}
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
