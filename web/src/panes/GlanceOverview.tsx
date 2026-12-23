import { useContext, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState } from "react";
import { cardKey } from "../api/board";
import { wakeTime } from "./snooze";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useBoardFilter } from "../filter/FilterProvider";
import { GlanceContext, GlanceOverviewSlot, PreviewContext } from "../layout/context";
import { Icon } from "../layout/icons";
import { useBoard } from "../store/react";
import { isStale } from "../store/store";
import { activityLabel, glanceState, type GlanceScope, type GlanceState, type glancePortfolio, type GlanceList } from "./glance";
import { useSense } from "./sense";
import { GlanceChanges } from "./GlanceChanges";
import { useGlanceVisit } from "./glanceVisit";
import { GlanceProjects, Progress } from "./GlanceProjects";
import { ProjectButton } from "./GlanceProjectDetails";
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
  onShow: (next: GlanceList | null, stay?: boolean) => void;
  view: DispatchView;
  moved: Moved;
  refresh: () => void;
  onInspect: (id: string, from: HTMLElement) => void;
  onDetails: (what: "initiatives" | "history" | "needs" | "details") => void;
  jump: (card: PlacedCard, from: HTMLElement) => void;
}

export function GlanceOverview({ lists, chosen, selected, onShow, view, moved, refresh, onInspect, onDetails, jump }: OverviewProps) {
  const { d, board, fx, now } = view;
  const previewing = useContext(PreviewContext);
  const phone = useContext(GlanceContext) === "phone";
  const filter = useBoardFilter();
  const offline = useBoard(s => s.connection !== "live");
  const stale = useBoard(isStale);
  const syncing = useBoard(s => s.board?.flow && !s.flow.data && !s.flow.error);
  const down = board.service?.t3?.connected === false;
  const { selection, onPreview, reset: resetOverview } = useContext(GlanceOverviewSlot) ?? {};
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
  const workersUnknown = offline || down || unconfirmed;
  const uncertain = stale || syncing || workersUnknown;
  const compare = !uncertain && !filter.on && !selected;
  const { heading, since } = useGlanceVisit(board.service?.modelsSession, lists.all.items, board.cards, moved.movement, compare, held || previewing);
  const hadHistory = useRef(false);
  const lostHistory = held && hadHistory.current && !since?.activity;
  const holdComparison = held && (changes || lostHistory || (compare && !since));
  useLayoutEffect(() => {
    if (!holdComparison) hadHistory.current = !!since?.activity;
  });
  const hidden = d.attention.due.length - asks.length;
  const picked = useSense()?.names;
  const names = projectNames(lists.all.items, picked);
  const last = moved.movement?.events[0];
  const related = last?.kind === "merge" && !uncertain
    ? last.tickets.filter((t, i) => !t.missing && t.issue && filter.historyTicket(last, i)).map(t => refKey(t.issue))
    : [];
  const affected = downstream(all, fx, new Set(related));
  const lead = headline(all, scope === "current", uncertain, asks.length, picked);
  const running = lists.all.items.filter(s => !s.gone && s.x.workers.length).map(s => s.x);
  const extras = !selected && scope === "current" && !uncertain && !filter.on && !changes
    ? lists.all.items.filter(s => !s.gone && !s.x.current && s.x.motion)
    : [];
  const other = (extras.find(s => s.x.workers.length) ?? extras[0])?.x;
  const calm = !uncertain && !filter.on && !changes && !selected && !d.attention.due.length && !d.attention.pending.length &&
    !other && !outside && !d.attention.waits.length && active != null && counts.every(b => b.state === "done" || b.state === "moving") &&
    (active === 0 || counts.some(b => b.state === "moving"));
  const quiet = calm && active === 0 && counts.every(b => b.state === "done");
  const workName = (row: GlanceRow) => names.get(row.id) ?? row.name;
  const requestsList = useRef<HTMLElement>(null);
  const isNew = (c: PlacedCard) => since?.isNew(c) ?? false;
  const arrivals = since ? cards.filter(isNew).length : 0;
  const showArrivals = () => {
    expand(true);
    requestAnimationFrame(() => {
      const first = requestsList.current?.querySelector<HTMLButtonElement>(".pg-question[data-new]:not([aria-disabled])");
      first?.focus({ preventScroll: true });
      first?.scrollIntoView({ block: "center" });
    });
  };
  const reset = (next: GlanceScope | null = null) => {
    onShow(next, true);
    if (next || selected) expand(false);
  };
  useImperativeHandle(resetOverview, () => reset);
  const hero = useRef<HTMLElement>(null);
  const clearStatus = () => {
    hero.current?.querySelector<HTMLButtonElement>('.pg-summary [aria-pressed="true"]')?.focus({ preventScroll: true });
    reset();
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
  const overview = !filter.on && !more && !revealRestored && !d.attention.pending.length;
  const manyProjects = all.filter(s => glanceState(s.x) !== "done").length > 3;
  const briefLayout = overview && !calm && (heldAsks.length > 2 || manyProjects);
  const brief = briefLayout && !selected;
  const spacious = overview && !briefLayout && (phone || board.flow || !heldAsks.length);
  const primaryOnly = brief && (phone || cards.length !== 2);
  const waitingOnYou = counts.length === 1 && counts[0]!.state === "needs";
  const confirmed = !changes && !uncertain && !filter.on && active && running.reduce((n, row) => n + row.workers.length, 0) === active;
  const only = confirmed && running.length === 1 && running[0]!.current && workName(running[0]!).length < 24 ? running[0] : undefined;
  const hadActivity = useRef(false);
  const keepActivity = held && hadActivity.current;
  const showActivity = brief || (keepActivity && calm);
  const named = showActivity && counts.length && confirmed && running.length <= 2 && running.map(workName).join(" and ").length < 32 ? running : [];
  const retired = keepActivity && !confirmed;
  const unavailable = workersUnknown ? "Workers unconfirmed" : uncertain ? "Projects unconfirmed" : "Workers changed";
  useLayoutEffect(() => { hadActivity.current = retired || named.length > 0; });
  const activity = retired || named.length ? (
    <button
      type="button" className="pg-running-work"
      data-single={named.length === 1 ? "" : undefined}
      title={named.length === 1 ? taskTitle(named[0]!.motion) : undefined}
      aria-disabled={retired || undefined}
      onClick={retired ? undefined : () => onShow("workers")}
    >
      <Icon name="activity" />
      <strong>{retired ? unavailable : "Running"}</strong>
      <span>{retired ? "Show updates to refresh" : named.map(workName).join(" and ")}</span>
      {!retired ? <small>{active} {active === 1 ? "worker" : "workers"}</small> : null}
      <Icon name="chevron" small />
    </button>
  ) : null;
  const nothingDue = briefLayout && !heldAsks.length && !uncertain && !changes;
  const snoozed = nothingDue && d.attention.waits.length === 1 ? d.attention.waits[0] : null;
  const update = changes || lostHistory || retired ? (
    <button type="button" className="pg-update" onClick={e => {
      e.currentTarget.closest<HTMLElement>(".pg-hero")?.focus({ preventScroll: true });
      refresh();
    }}>Show updates</button>
  ) : null;
  const deferOther = brief && other && (!other.workers.length || named.includes(other));
  const extraWork = other ? (
    <ProjectButton className="pg-elsewhere" row={other} label={workName(other)} onInspect={onInspect}>
      <span><b>{workName(other)}</b> · {activityLabel(other)} · {taskTitle(other.motion)}</span>
      <Icon name="chevron" small />
    </ProjectButton>
  ) : null;
  const context = (row: GlanceRow, fresh: boolean) => (
    <ProjectButton className="pg-parent" row={row} label={workName(row)} title={row.name} gone={!fresh} onInspect={onInspect}>
      <span>{workName(row)}</span>
      <Progress row={row} />
    </ProjectButton>
  );
  const preview = (more || selected || revealRestored ? cards : cards.slice(0, 3)).map((c, i) => {
    const key = cardKey(c);
    const fresh = byKey.get(key);
    const row = cardRows.get(key);
    const linkParent = row && ((glanceState(row) === "needs" && !row.motion && !row.stall) || !visibleIds.has(row.id));
    const parent = row && linkParent && !(brief && waitingOnYou && visibleIds.has(row.id)) ? context(row, !!fresh) : null;
    const below = primaryOnly && i === 0 && row && visibleIds.has(row.id);
    return { parent: below ? parent : null, item: (
      <div className="pg-request" key={key} data-blocker={isFail(c) ? "" : undefined}>
        <button type="button" className="pg-question" data-ask={c.id} data-request-key={key} data-new={fresh && isNew(fresh) ? "" : undefined} aria-disabled={!fresh || undefined} onClick={fresh ? e => {
          onPreview?.(key);
          jump(fresh, e.currentTarget);
        } : undefined}>
          {fresh ? <RequestPreview card={fresh} now={now} brief={brief && i === 0} arrived={isNew(fresh)} initiative={row && !linkParent ? workName(row) : undefined} /> : <strong>Request changed</strong>}
        </button>
        {below ? null : parent}
      </div>
    ) };
  });
  const due = cards.filter(c => byKey.has(cardKey(c))).length;
  const where = selected ? " in selection" : filter.on ? " in view" : due > 2 || changes ? " board-wide" : "";
  const requests = cards.length ? (
    <section className="pg-requests" ref={requestsList}>
      <header className="pg-request-heading">
        <h3>For you <span>{due} due{where}</span></h3>
        {!selected && cards.length > 3 ? (
          <button type="button" className="pg-link" aria-expanded={more} aria-label={more ? "Show fewer requests" : `See all ${cards.length} requests`} onClick={() => expand(!more)}>
            {more ? "Show fewer" : <>See all <Icon name="chevron" small /></>}
          </button>
        ) : null}
      </header>
      {primaryOnly ? preview[0]?.item : preview.map(p => p.item)}
    </section>
  ) : null;
  return (
    <section ref={hero} className="pg-hero" data-calm={calm ? "" : undefined} data-quiet={quiet ? "" : undefined} data-uncertain={uncertain ? "" : undefined} tabIndex={-1} data-hold-free="" aria-label="Initiative progress" data-ask-home="initiatives" data-ask-tab={phone ? "glance" : undefined}
      onKeyDown={e => {
        if (selected && e.key === "Escape" && !e.defaultPrevented) {
          e.preventDefault();
          e.stopPropagation();
          clearStatus();
        }
      }}>
      <div className="pg-front" data-brief={briefLayout ? "" : undefined} data-overview={spacious ? "" : undefined}>
        <div className="pg-intro">
          <div className="pg-heading" ref={heading}>
            <h1><span data-state={lead.tone}>{lead.focus}</span>{lead.rest}</h1>
            {!activity || retired ? <div className="pg-workers">
              <h2>{offline ? "Board offline" : down || unconfirmed ? "Worker status unconfirmed" : workers}</h2>
              {update ?? (
                <span>{filter.on ? "Board-wide workers · Filtered work" : only ? `in ${workName(only)}` : (!brief || cards.length <= 2) && !active && idle ? `${idle} idle ${idle === 1 ? "ticket" : "tickets"}` : null}</span>
              )}
            </div> : update}
          </div>
          <GlanceChanges key={board.service?.modelsSession} held={holdComparison} since={since} arrivals={arrivals} onArrivals={showArrivals} names={names} projects={lists.all.items} onInspect={onInspect} onHistory={() => onDetails("history")} />
          <LastHour movement={moved.movement} view={view} brief={briefLayout && !waitingOnYou} onOpen={() => onDetails("history")} />
        </div>
        {uncertain || hidden || d.attention.pending.length ? (
          <div className="pg-note" role="status">
            {offline || down ? `Last known work · ${workers}` : unconfirmed ? `Last known · ${workers}` : null}
            {stale && !offline ? " Board stale · Check sync" : syncing ? " Updating initiatives" : null}
            {hidden ? ` ${hidden} due, hidden by the filter` : null}
            {d.attention.pending.length ? <button type="button" onClick={() => onDetails("needs")}>{d.attention.pending.length} pending · Review replies</button> : null}
          </div>
        ) : null}
        {!nothingDue && !uncertain && !changes && !selected && clearance ? <p className="pg-clear">{clearance}</p> : null}
        {!deferOther ? extraWork : null}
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
              brief={brief}
              named={named}
              activity={activity}
              held={held}
              hasRequests={!!cards.length}
              onInspect={onInspect}
              onClear={clearStatus}
              onSelect={state => {
                onShow(state === selected ? null : state, true);
                expand(false);
              }}
            />
          ) : null}
          {requests}
          {nothingDue ? (
            <button type="button" className="pg-nothing" onClick={() => onDetails("needs")}>
              <strong>Nothing due</strong>
              {!outside && !counts.some(b => b.state === "blocked") ? <span className="pg-clear">No blocks</span> : null}
              <span>{snoozed ? `1 snoozed until ${wakeTime(snoozed.wakes, now)}` : d.attention.waits.length ? `${d.attention.waits.length} snoozed` : "View Needs you"}</span>
              <Icon name="chevron" small />
            </button>
          ) : null}
        </div>
      </div>
      {deferOther ? extraWork : null}
      {primaryOnly && (preview.length > 1 || preview[0]?.parent) ? (
        <section className="pg-follow">
          {preview[0]?.parent}
          {preview.length > 1 ? <h3>Also waiting for you</h3> : null}
          {preview.slice(1).map(p => p.item)}
        </section>
      ) : null}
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
