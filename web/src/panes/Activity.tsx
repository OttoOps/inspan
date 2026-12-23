import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, type MouseEvent } from "react";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { cardThread } from "../api/board";
import { useBoardFilter } from "../filter/FilterProvider";
import { Exits, useExit } from "../layout/Exits";
import { Icon } from "../layout/icons";
import { useGlide } from "../layout/glide";
import { useRevealPane } from "../layout/nav";
import { focusStop } from "../layout/rowNav";
import type { PaneSummary } from "../layout/registry";
import { Ago, ShortName, TaskTitle } from "../layout/TaskTitle";
import { useBoard } from "../store/react";
import { activityLabel, eventLine, eventVerb, feedHead, feedKey, feedOf, holdFeed, movedNote, pool, updatePreview, whoOf, type FeedEntry, type FeedGroup } from "./activity";
import { AskLink, askTone, useAskJump } from "./AskLink";
import { useAttention } from "./attention";
import { digest, feedTime, isFresh, isRoutine, movedSince, routineText, sinceOf } from "./digest";
import { useFeedVisit } from "./feedVisit";
import { AGE_TICK_MS, useNow } from "./hooks";
import { isInspected, useInspector } from "./inspect";
import { useLiveEdge } from "./liveEdge";
import { usePaneMemory } from "./memory";
import { Mark } from "./Mark";
import { useMovement } from "./movement";
import { RefText, RefTime } from "./RefChip";
import { age, plain } from "./needs";
import { useSense } from "./sense";
import { buildActivityStory, type GapNote, type StoryRowMeta, type StoryTone } from "./story";
import { titleOf, type Ticket } from "./tickets";
import { HourLoom, TicketLane } from "./TimeTrack";
import { useOptionalComposer } from "../launch/ComposerProvider";
import { CalmPlate, EmptyLoomAxis, useClearFilterAction } from "./Calm";
import { isBoardVirgin, offlineStamp } from "./calm";
import "../layout/peek.css";
import "./activity.css";

const NO_OPEN: readonly string[] = [];
const FEED_CAP = 50;
const LOG = "log";

function When({ f, now }: { f: FeedEntry; now: number }) {
  const iso = f.iso && Date.parse(f.iso) ? f.iso : null;
  return (
    <time className="af-age num" dateTime={iso ?? undefined} title={iso ? new Date(iso).toLocaleString() : (f.at ?? undefined)}>
      {iso ? <Ago text={age(iso, now)} /> : (f.at ?? "")}
    </time>
  );
}

function Line({ f, sub, from, lead = false, event, rest = false }: { f: FeedEntry; sub: string; from?: string; lead?: boolean; event?: string | null; rest?: boolean }) {
  const [expanded, setExpanded] = useState(false);
  const text = feedHead(f.head, sub);
  const preview = event ?? (from ? updatePreview(text, lead) : text);
  const full = f.head?.trim() || text;
  const more = text !== preview || full.length > text.length + 14;
  const shown = expanded ? full : preview;
  const phase = f.kind === "note" ? activityLabel(f.activity) : null;
  const label = f.activity === "review" && phase ? "In review" : phase;
  const repeats = label && shown.startsWith(label) && !/\w/.test(shown[label.length] ?? "");
  return (
    <RefTime at={f.iso}>
      <div className="af-update" data-rest={rest ? "" : undefined} data-touch={more ? "on" : undefined}>
        <p className="af-msg" title={plain(f.head ?? "") || undefined}>
          {label ? (
            <span className="af-act" data-activity={f.activity} title={`Activity at this update: ${phase}`}>{label}</span>
          ) : null}
          {label && !repeats && shown ? " · " : ""}
          <RefText text={label && repeats ? shown.slice(label.length) : shown} />
        </p>
        {more ? (
          <button type="button" className="af-expand" aria-label={`${expanded ? "Collapse" : "Show full"} update from ${from ?? f.label ?? "board"}`} aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
            <Icon name={expanded ? "collapse" : "expand"} small />
          </button>
        ) : null}
      </div>
    </RefTime>
  );
}

const ONLY_PR = "PR 1/1";

function Entries({ rows, tickets, now, label }: { rows: readonly FeedEntry[]; tickets: readonly Ticket[]; now: number; label: string | null }) {
  const box = useRef<HTMLOListElement>(null);
  const exit = useExit(box);
  return (
    <ol ref={box} className="af-earlier" {...exit}>
      {rows.map((r) => {
        const { sub } = whoOf(r, tickets);
        return (
          <li key={feedKey(r)} data-fk={feedKey(r)}>
            <Line f={r} sub={sub} />
            <div className="af-2">
              {sub && sub !== ONLY_PR && r.label !== label ? <span className="af-sub">{sub}</span> : null}
              <When f={r} now={now} />
            </div>
          </li>
        );
      })}
    </ol>
  );
}

function GapRow({ gap, id }: { gap: GapNote; id: string }) {
  return (
    <li className="af-gap" data-key={id} data-tier={gap.tier}>
      <span className="af-gap-line" aria-hidden="true" />
      <span className="af-gap-label num">{gap.label}</span>
      <span className="af-gap-line af-gap-line-r" aria-hidden="true" />
    </li>
  );
}

function rowClick(e: MouseEvent<HTMLLIElement>) {
  const el = e.target as HTMLElement;
  if (e.defaultPrevented || e.button !== 0 || el.closest("a, button") || String(window.getSelection?.() ?? "")) return;
  e.currentTarget.querySelector<HTMLButtonElement>("button.af-who")?.click();
}

interface RowProps {
  g: FeedGroup;
  meta: StoryRowMeta;
  windowStart: number;
  windowEnd: number;
  visitX: number | null;
  tickets: readonly Ticket[];
  now: number;
  open: boolean;
  onFlip: (g: FeedGroup) => void;
  arrive: boolean;
  fresh: boolean;
  latest: boolean;
  lit: boolean;
  onHoverTicket: (ticket: string | null) => void;
  request: PlacedCard | undefined;
  jump: ReturnType<typeof useAskJump>;
}

function Row({ g, meta, windowStart, windowEnd, visitX, tickets, now, open, onFlip, arrive, fresh, latest, lit, onHoverTicket, request, jump }: RowProps) {
  const { current, inspect } = useInspector();
  const names = useSense()?.names;
  const f = g.rows[0] as FeedEntry;
  const { ticket, sub } = whoOf(f, tickets);
  const n = g.rows.length - 1;
  const from = g.rows.every((r) => r.label === f.label) ? sub || ticket : ticket;
  const history = `${open ? "Hide" : "Show"} ${n} earlier from ${from}`;
  const t = g.ticket ? tickets.find((x) => x.thread === g.ticket) : undefined;
  const title = t ? titleOf(t) : "";
  const move = movedNote(f);
  const broken = meta.tone === "fail";
  const lead = latest || broken || (!!request && askTone(request) === "fail");
  const event = move?.update ?? (!lead && !request ? eventLine(feedHead(f.head, sub)) : null);
  const inline = !!event && !n && !!move;
  const phase = f.kind === "note" ? activityLabel(f.activity) : null;
  const showLineAtRest = !!request || broken || meta.tone === "done";
  const tail = meta.steps.at(-1);
  const since = tail && tail.at > feedTime(f) ? tail.label : null;
  const verb = lead || request || inline || showLineAtRest ? null : since ?? eventVerb(event) ?? (f.activity === "review" && phase ? "In review" : phase);
  const quiet = !!t && !!title && !lead && !request;
  const hasPath = meta.steps.length >= 2;
  const line = <Line f={f} sub={sub} from={ticket || g.label || "board"} lead={lead} event={event} rest={showLineAtRest} />;
  const short = names?.[title];
  const who = t && g.ticket ? (
    <button
      type="button"
      className="af-who"
      data-rest=""
      data-lone={title ? undefined : ""}
      title={ticket}
      aria-label={`Inspect ${ticket}`}
      onClick={(e) => inspect({ kind: "ticket", key: g.ticket as string, worker: null }, e.currentTarget)}
    >
      {ticket}
    </button>
  ) : (
    <span className="af-who" data-lone={title ? undefined : ""} title={ticket}>
      {move?.item ?? ticket}
    </span>
  );
  const earlier = n && !hasPath ? (
    <button
      type="button"
      className="af-more af-history"
      data-rest=""
      aria-expanded={open}
      aria-label={history}
      title={history}
      onClick={() => onFlip(g)}
    >
      {open ? `Hide ${n}` : `+${n} earlier`}
    </button>
  ) : null;
  return (
    <li
      className={quiet ? "af-row peeks" : "af-row"}
      data-tone={meta.tone}
      data-quiet={quiet ? "" : undefined}
      data-open={open ? "" : undefined}
      data-inspected={g.ticket && isInspected(current, { kind: "ticket", key: g.ticket, worker: null }) ? "true" : undefined}
      data-inline={inline ? "" : undefined}
      data-key={g.key}
      data-ticket={g.ticket ?? undefined}
      data-fresh={fresh ? "" : undefined}
      data-arrive={arrive ? "" : undefined}
      data-lit={lit ? "" : undefined}
      onClick={rowClick}
      onMouseEnter={() => { if (g.ticket) onHoverTicket(g.ticket); }}
      onMouseLeave={() => { if (g.ticket) onHoverTicket(null); }}
      onFocus={() => { if (g.ticket) onHoverTicket(g.ticket); }}
      onBlur={(e) => { if (g.ticket && !e.currentTarget.contains(e.relatedTarget as Node | null)) onHoverTicket(null); }}
    >
      <span className="af-mk" data-tone={meta.tone} title={meta.word}>
        {meta.mark ? <Mark state={meta.mark} word={meta.word} /> : <Icon name="activity" small />}
      </span>
      <div className="af-body">
        <div className="af-1">
          {title ? <span className="af-name">{short ? <ShortName full={title} short={short} /> : <TaskTitle text={title} />}</span> : null}
          {quiet ? null : who}
          {verb && !quiet ? <span className="af-verb">{verb}</span> : null}
          {request ? <AskLink card={request} target={ticket} jump={jump} showChoice /> : null}
          {quiet ? null : earlier}
          {inline ? line : null}
        </div>
        {quiet ? (
          <div className="af-peek peek-line">
            {who}
            {verb ? <span className="af-verb num" data-rest="">{verb}</span> : null}
            {sub && sub !== ONLY_PR ? <span className="af-sub" title={sub}>{sub}</span> : null}
            {line}
            {earlier}
          </div>
        ) : inline ? null : (
          line
        )}
        {sub && sub !== ONLY_PR && !quiet ? (
          <div className="af-2">
            <span className="af-sub" title={sub}>{sub}</span>
          </div>
        ) : null}
        <Exits>{open && n ? <Entries key="earlier" rows={g.rows.slice(1)} tickets={tickets} now={now} label={f.label ?? null} /> : null}</Exits>
      </div>
      <TicketLane
        steps={meta.steps}
        windowStart={windowStart}
        windowEnd={windowEnd}
        visitX={visitX}
        now={now}
        n={n}
        open={open}
        history={history}
        onFlip={() => onFlip(g)}
      />
      <When f={f} now={now} />
    </li>
  );
}

function useFeed() {
  const board = useBoard((s) => s.board);
  const filter = useBoardFilter();
  const all = useMemo(() => feedOf(board), [board]);
  const feed = useMemo(() => (filter.on ? all.filter((f) => filter.feed(f)) : all), [all, filter]);
  return { board, filter, all, feed };
}

export function Activity() {
  const now = useNow(AGE_TICK_MS);
  const { board, filter, all, feed } = useFeed();
  const offline = useBoard((s) => s.connection !== "live");
  const lastLiveAt = useBoard((s) => s.boardAt ?? s.offlineSince);
  const flowData = useBoard((s) => s.flow.data);
  const composer = useOptionalComposer();
  const clearFilter = useClearFilterAction();
  const tickets = useMemo(() => pool(board), [board]);
  const base = useRef<ReadonlySet<string> | null>(null);
  if (!base.current && board) base.current = new Set(all.map(feedKey));
  const groups = digest(feed.filter((f) => !isRoutine(f)), base.current ?? new Set());
  const [opened, setOpened] = usePaneMemory<readonly string[]>("activity:open", NO_OPEN);
  const [said, setSaid] = useState("");
  const [hoveredTicket, setHoveredTicket] = useState<string | null>(null);
  const [scrubTicket, setScrubTicket] = useState<string | null>(null);
  const [toneFilter, setToneFilter] = useState<StoryTone | null>(null);
  const jump = useAskJump(setSaid);
  const reveal = useRevealPane();
  const { movement, links } = useMovement();
  const { due, snoozed } = useAttention() ?? {};
  const asleep = useMemo(() => new Set((snoozed ?? []).map(cardThread).filter((id): id is string => !!id)), [snoozed]);
  const requests = useMemo(() => {
    const byTicket = new Map<string, PlacedCard | undefined>();
    for (const card of due ?? []) {
      const id = cardThread(card);
      if (id && filter.card(card)) byTicket.set(id, byTicket.has(id) ? undefined : card);
    }
    return byTicket;
  }, [due, filter]);
  const edge = useLiveEdge<HTMLOListElement>();
  const shown = useRef<readonly FeedGroup[] | null>(null);
  const sig = useRef<string | null>(null);
  const seen = useRef<Set<string> | null>(null);
  const [, bump] = useReducer((x: number) => x + 1, 0);
  const landFirst = useRef(false);

  if (sig.current !== filter.sig) {
    sig.current = filter.sig;
    shown.current = null;
    seen.current = null;
  }
  const hold = holdFeed(groups, shown.current, edge.live);
  shown.current = hold.groups;
  const visible = hold.groups;
  const log = useRef<readonly FeedEntry[]>([]);
  if (edge.live || !log.current.length) log.current = feed.filter(isRoutine);
  const routine = log.current;

  const look = useFeedVisit(filter.on ? 0 : feedTime(visible[0]?.rows[0]), () => {
    base.current = null;
  });
  const since = useMemo(() => sinceOf(look, now), [look, now]);
  const moves = useMemo(() => movedSince(movement, since), [movement, since]);
  const askedCount = useMemo(
    () => (due ?? []).filter((c) => filter.card(c) && Date.parse(c.at) > since.from).length,
    [due, filter, since.from],
  );

  const story = useMemo(
    () =>
      buildActivityStory({
        board,
        groups: visible,
        allFeed: feed,
        tickets,
        requests,
        asleep,
        movement,
        moves,
        since,
        now,
        askedCount,
      }),
    [board, visible, feed, tickets, requests, asleep, movement, moves, since, now, askedCount],
  );

  const displayed = useMemo(
    () => (toneFilter ? visible.filter((g) => story.rows.get(g.key)?.tone === toneFilter) : visible),
    [visible, toneFilter, story.rows],
  );

  const known = seen.current;
  const arriving = known ? new Set(visible.filter((g) => !known.has(g.key)).map((g) => g.key)) : new Set<string>();
  useEffect(() => {
    seen.current = new Set(visible.map((g) => g.key));
  });

  const pane = useRef<HTMLDivElement>(null);
  useGlide({ root: pane, rows: ".af-list > [data-key]", signature: `${displayed.map((g) => g.key).join("\n")}|${opened.join()}`, cue: ".af-mk .mark", paused: !known || !edge.live, push: opened });

  const openSet = useMemo(() => new Set(opened), [opened]);
  const flip = useCallback(
    (g: FeedGroup) => {
      const keys = g.rows.map(feedKey);
      setOpened((cur) => {
        const was = keys.some((k) => cur.includes(k));
        return was ? cur.filter((k) => !keys.includes(k)) : [...cur, ...keys];
      });
    },
    [setOpened],
  );

  const showHeld = () => {
    shown.current = null;
    landFirst.current = true;
    edge.toTop();
    setSaid(`Showing ${hold.held} new in Activity.`);
    bump();
  };

  const jumpRow = useCallback((groupKey: string) => {
    const el = edge.el()?.querySelector<HTMLElement>(`.af-row[data-key="${CSS.escape(groupKey)}"]`);
    if (!el) return;
    el.scrollIntoView?.({ block: "nearest", behavior: "smooth" });
    focusStop(el);
  }, [edge]);

  useLayoutEffect(() => {
    if (!landFirst.current) return;
    landFirst.current = false;
    const first = edge.el()?.querySelector<HTMLElement>(".af-row");
    if (first) focusStop(first);
  });

  const n = hold.held;
  const cut = displayed.findIndex((g) => !isFresh(g, since));
  const showHead = visible.length > 0 || (movement?.events.length ?? 0) > 0;
  return (
    <div ref={pane} className="af-pane">
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {showHead ? (
        <HourLoom
          story={story}
          since={since}
          now={now}
          full={all.length >= FEED_CAP}
          moves={moves}
          links={links}
          tickets={tickets}
          activeTicket={scrubTicket ?? hoveredTicket}
          onScrubTicket={setScrubTicket}
          onJumpRow={jumpRow}
          onJumpNeeds={() => reveal("needs")}
          toneFilter={toneFilter}
          onToneFilter={setToneFilter}
        />
      ) : null}
      {n ? (
        <button type="button" className="af-new" aria-label={`Show ${n} new in Activity`} onClick={showHeld}>
          {n} new
        </button>
      ) : null}
      {displayed.length || routine.length ? (
        <ol
          ref={edge.ref}
          className="af-list"
          aria-label="Activity"
          data-held={n ? "" : undefined}
          {...edge.props}
        >
          {story.topSilence && !toneFilter ? <GapRow id="af-gap-top" gap={story.topSilence} /> : null}
          {displayed.map((g, i) => {
            const meta = story.rows.get(g.key)!;
            const atCut = i > 0 && i === cut;
            return (
              <Fragment key={g.key}>
                {atCut ? (
                  <li className="af-then" data-key="af-then">
                    <span>Earlier</span>
                    {meta.gapBefore && !toneFilter ? <span className="af-then-gap num">{meta.gapBefore.label}</span> : null}
                  </li>
                ) : meta.gapBefore && !toneFilter ? (
                  <GapRow id={`af-gap-${g.key}`} gap={meta.gapBefore} />
                ) : null}
                <Row
                  g={g}
                  meta={meta}
                  windowStart={story.windowStart}
                  windowEnd={story.windowEnd}
                  visitX={story.visitX}
                  request={g.ticket ? requests.get(g.ticket) : undefined}
                  jump={jump}
                  tickets={tickets}
                  now={now}
                  open={g.rows.some((r) => openSet.has(feedKey(r)))}
                  onFlip={flip}
                  arrive={arriving.has(g.key)}
                  fresh={meta.fresh}
                  latest={i === 0}
                  lit={scrubTicket !== null && g.ticket === scrubTicket}
                  onHoverTicket={setHoveredTicket}
                />
              </Fragment>
            );
          })}
          {routine.length ? (
            <li className="af-log" data-key="af-log">
              <button
                type="button"
                className="af-more"
                aria-expanded={openSet.has(LOG)}
                onClick={() => setOpened((cur) => (cur.includes(LOG) ? cur.filter((k) => k !== LOG) : [...cur, LOG]))}
              >
                {`${openSet.has(LOG) ? "Hide" : "Show"} board log: ${routineText(routine)}`}
              </button>
              <Exits>{openSet.has(LOG) ? <Entries key="log" rows={routine} tickets={tickets} now={now} label="board" /> : null}</Exits>
            </li>
          ) : null}
        </ol>
      ) : !board ? (
        <CalmPlate kind="loading" size="inline" className="af-empty" title="Loading activity..." />
      ) : offline && !all.length ? (
        <CalmPlate
          kind="offline"
          size="compact"
          className="af-empty"
          title="Offline. Activity paused."
          detail="Live updates resume once the board reconnects."
          meta={offlineStamp(lastLiveAt)}
        />
      ) : all.length || filter.on || toneFilter ? (
        <CalmPlate
          kind="filtered"
          size="compact"
          className="af-empty"
          title="No activity matches the filter."
          meta={all.length ? `${all.length} hidden` : undefined}
          action={
            toneFilter
              ? { label: "Show all activity", onClick: () => setToneFilter(null) }
              : clearFilter
          }
          secondary={
            toneFilter && filter.on && clearFilter ? (
              <button type="button" className="cm-btn" onClick={(e) => clearFilter.onClick(e.currentTarget)}>
                {clearFilter.label}
              </button>
            ) : null
          }
        />
      ) : isBoardVirgin(board, flowData) ? (
        <CalmPlate
          kind="empty"
          size="compact"
          icon="activity"
          className="af-empty"
          visual={<EmptyLoomAxis />}
          title="No activity yet."
          detail="Merges, launches, and worker updates plot across the last hour."
          action={composer ? { label: "Launch an issue", onClick: (el) => composer.show("launch", el) } : null}
        />
      ) : (
        <CalmPlate
          kind="clear"
          size="compact"
          className="af-empty"
          visual={<EmptyLoomAxis />}
          title="No activity yet."
          detail={
            board.capacity?.activeRunningWorkers
              ? `${board.capacity.activeRunningWorkers} running now. Updates appear as workers report.`
              : "Quiet across the last hour."
          }
          action={board.openTickets > 0 ? { label: "Open Dispatch", onClick: () => reveal("issues") } : null}
        />
      )}
    </div>
  );
}

export function useActivitySummary(): PaneSummary {
  const { board, filter, all, feed } = useFeed();
  return useMemo(() => {
    if (!board) return { count: null, text: "Loading", urgency: null };
    const count = filter.on ? filter.count(feed.length, all.length) : all.length || null;
    if (!all.length) return { count, text: "Quiet", urgency: null };
    return { count, text: feed.length ? "Latest first" : "None match", urgency: null };
  }, [board, filter, all, feed]);
}
