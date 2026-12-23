import { Fragment, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, type MouseEvent } from "react";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { cardThread } from "../api/board";
import { useBoardFilter } from "../filter/FilterProvider";
import { PreviewContext } from "../layout/context";
import { Exits, useExit } from "../layout/Exits";
import { Icon } from "../layout/icons";
import { useGlide } from "../layout/glide";
import { useRevealPane } from "../layout/nav";
import { focusStop } from "../layout/rowNav";
import { still } from "../layout/spring";
import type { PaneSummary } from "../layout/registry";
import { Ago, ShortName, TaskTitle } from "../layout/TaskTitle";
import { useBoard } from "../store/react";
import { activityLabel, doneTickets, eventLine, eventVerb, feedHead, feedKey, feedOf, holdFeed, movedNote, pool, updatePreview, whoOf, type FeedEntry, type FeedGroup } from "./activity";
import { AskLink, askTone, useAskJump } from "./AskLink";
import { useAttention } from "./attention";
import { digest, feedTime, isFresh, isRoutine, routineText, sinceOf } from "./digest";
import { useFeedVisit } from "./feedVisit";
import { AGE_TICK_MS, useNow } from "./hooks";
import { isInspected, useInspector } from "./inspect";
import { useFinishedTab } from "./Finished";
import { useInUse, useLiveEdge } from "./liveEdge";
import { usePaneMemory } from "./memory";
import { Mark } from "./Mark";
import { useMovement } from "./movement";
import { RefText, RefTime } from "./RefChip";
import { age, plain } from "./needs";
import { useSense } from "./sense";
import { buildActivityStory, ticketForFeed, transitionText, type GapNote, type StoryRowMeta } from "./story";
import { hasFailed, ticketsOf, type Ticket } from "./tickets";
import { HourLanes, LaneKey } from "./HourLanes";
import type { HourLane, LaneItem, LaneKind } from "./lanes";
import { useOptionalComposer } from "../launch/ComposerProvider";
import { CalmPlate, useClearFilterAction } from "./Calm";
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
  isDone: boolean;
}

function Row({ g, meta, tickets, now, open, onFlip, arrive, fresh, latest, lit, onHoverTicket, request, jump, isDone }: RowProps) {
  const { current, inspect } = useInspector();
  const names = useSense()?.names;
  const f = g.rows[0] as FeedEntry;
  const { ticket, sub } = whoOf(f, tickets);
  const n = g.rows.length - 1;
  const from = g.rows.every((r) => r.label === f.label) ? sub || ticket : ticket;
  const history = `${open ? "Hide" : "Show"} ${n} earlier from ${from}`;
  const move = movedNote(f);
  const t = ticketForFeed(f, tickets);
  const thread = g.ticket ?? t?.thread ?? null;
  const title = meta.title;
  const broken = meta.tone === "fail";
  const lead = latest || broken || (!!request && askTone(request) === "fail");
  const event = move?.update ?? (!lead && !request ? eventLine(feedHead(f.head, sub)) : null);
  const inline = !!event && !n && !!move && !title;
  const phase = f.kind === "note" ? activityLabel(f.activity) : null;
  const tail = meta.steps.at(-1);
  const since = tail && tail.at > feedTime(f) ? tail.label : null;
  const said = f.activity === "review" && phase ? "In review" : phase;
  const quiet = !!title && !lead && !request && !meta.liveNote && !move;
  const shownAnyway = !!request || broken || meta.tone === "done" || !!meta.liveNote;
  const verb = lead || request || inline || shownAnyway || move ? null : since ?? eventVerb(event) ?? (quiet ? said : null);
  const showLineAtRest = shownAnyway || (quiet && !verb);
  const hasPath = meta.steps.length >= 2;
  const firstStep = meta.steps[0];
  const lastStep = meta.steps[meta.steps.length - 1];
  const pathText = hasPath && firstStep && lastStep ? transitionText(firstStep, lastStep) : null;
  const line = <Line f={f} sub={sub} from={ticket || g.label || "board"} lead={lead} event={event} rest={showLineAtRest} />;
  const short = names?.[title];
  const displayRef = move?.item ?? ticket;
  const settle = isDone && meta.tone === "done" ? <span className="af-settle-tag">to settle</span> : null;
  const who = t && thread ? (
    <button
      type="button"
      className="af-who"
      data-rest=""
      data-lone={title ? undefined : ""}
      title={displayRef}
      aria-label={`Inspect ${displayRef}`}
      onClick={(e) => inspect({ kind: "ticket", key: thread, worker: null }, e.currentTarget)}
    >
      {displayRef}
    </button>
  ) : (
    <span className="af-who" data-rest="" data-lone={title ? undefined : ""} title={displayRef}>
      {displayRef}
    </span>
  );
  const earlier = n ? (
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
      data-inspected={thread && isInspected(current, { kind: "ticket", key: thread, worker: null }) ? "true" : undefined}
      data-inline={inline ? "" : undefined}
      data-key={g.key}
      data-ticket={thread ?? undefined}
      data-fresh={fresh ? "" : undefined}
      data-arrive={arrive ? "" : undefined}
      data-lit={lit ? "" : undefined}
      onClick={rowClick}
      onMouseEnter={() => { if (thread) onHoverTicket(thread); }}
      onMouseLeave={() => { if (thread) onHoverTicket(null); }}
      onFocus={() => { if (thread) onHoverTicket(thread); }}
      onBlur={(e) => { if (thread && !e.currentTarget.contains(e.relatedTarget as Node | null)) onHoverTicket(null); }}
    >
      <span className="af-mk" data-tone={meta.tone} title={meta.word}>
        {meta.mark ? <Mark state={meta.mark} word={meta.word} /> : <Icon name="activity" small />}
      </span>
      <div className="af-body">
        <div className="af-1">
          {title ? <span className="af-name">{short ? <ShortName full={title} short={short} /> : <TaskTitle text={title} />}</span> : null}
          {quiet ? null : who}
          {meta.liveNote ? <span className="af-live-note" data-tone={meta.liveNote === "Idle now" ? "idle" : meta.tone}>{meta.liveNote}</span> : null}
          {verb && !quiet && !meta.liveNote ? <span className="af-verb">{verb}</span> : null}
          {settle}
          {request ? <AskLink card={request} target={ticket} jump={jump} showChoice /> : null}
          {inline ? line : null}
        </div>
        {quiet ? (
          <div className="af-peek peek-line">
            {who}
            {verb ? <span className="af-verb num" data-rest="">{verb}</span> : null}
            {sub && sub !== ONLY_PR ? <span className="af-sub" title={sub}>{sub}</span> : null}
            {line}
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
      <div className="af-side">
        {pathText ? <span className="af-trans num" data-tone={meta.tone}>{pathText}</span> : null}
        {earlier}
      </div>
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
  const doneThreads = useMemo(() => new Set(doneTickets(board).map((t) => t.thread).filter((x): x is string => !!x)), [board]);
  const base = useRef<ReadonlySet<string> | null>(null);
  if (!base.current && board) base.current = new Set(all.map(feedKey));
  const groups = digest(feed.filter((f) => !isRoutine(f)), base.current ?? new Set());
  const [opened, setOpened] = usePaneMemory<readonly string[]>("activity:open", NO_OPEN);
  const [said, setSaid] = useState("");
  const [hoveredTicket, setHoveredTicket] = useState<string | null>(null);
  const [scrubTicket, setScrubTicket] = useState<string | null>(null);
  const jump = useAskJump(setSaid);
  const reveal = useRevealPane();
  const { movement, links } = useMovement();
  const { due, snoozed } = useAttention() ?? {};
  const asleep = useMemo(() => new Set((snoozed ?? []).map(cardThread).filter((id): id is string => !!id)), [snoozed]);
  const filteredDue = useMemo(() => (due ?? []).filter((c) => filter.card(c)), [due, filter]);
  const requests = useMemo(() => {
    const byTicket = new Map<string, PlacedCard | undefined>();
    for (const card of filteredDue) {
      const id = cardThread(card);
      if (id) byTicket.set(id, byTicket.has(id) ? undefined : card);
    }
    return byTicket;
  }, [filteredDue]);
  const edge = useLiveEdge<HTMLOListElement>();
  const shown = useRef<readonly FeedGroup[] | null>(null);
  const sig = useRef<string | null>(null);
  const seen = useRef<Set<string> | null>(null);
  const [, bump] = useReducer((x: number) => x + 1, 0);
  const landFirst = useRef(false);
  const headed = useRef<boolean | null>(null);

  if (sig.current !== filter.sig) {
    sig.current = filter.sig;
    shown.current = null;
    seen.current = null;
    headed.current = null;
  }
  const hold = holdFeed(groups, shown.current, edge.live);
  shown.current = hold.groups;
  const visible = hold.groups;
  const log = useRef<readonly FeedEntry[]>([]);
  if (edge.live || !log.current.length) log.current = feed.filter(isRoutine);
  const routine = log.current;

  const preview = useContext(PreviewContext);
  const look = useFeedVisit(preview || filter.on ? 0 : feedTime(visible[0]?.rows[0]), () => {
    base.current = null;
  });
  const since = useMemo(() => sinceOf(look, now), [look, now]);
  const failing = useMemo(() => {
    return board ? ticketsOf(board.tree).filter((t) => filter.ticket(t) && hasFailed(t)) : [];
  }, [board, filter]);
  const story = useMemo(
    () => buildActivityStory({ board, flow: flowData, groups: visible, allFeed: feed, tickets, failing, requests, due: filteredDue, asleep, movement, links, since, now }),
    [board, flowData, visible, feed, tickets, failing, requests, filteredDue, asleep, movement, links, since, now],
  );

  const known = seen.current;
  const arriving = known ? new Set(visible.filter((g) => !known.has(g.key)).map((g) => g.key)) : new Set<string>();
  useEffect(() => {
    seen.current = new Set(visible.map((g) => g.key));
  });

  const pane = useRef<HTMLDivElement>(null);
  const steady = useInUse(() => pane.current);
  useGlide({ root: pane, rows: ".af-list > [data-key]", signature: `${visible.map((g) => g.key).join("\n")}|${opened.join()}`, cue: ".af-mk .mark", paused: !known || !edge.live, push: opened });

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

  const toRow = useCallback((groupKey: string) => {
    const el = edge.el()?.querySelector<HTMLElement>(`.af-row[data-key="${CSS.escape(groupKey)}"]`);
    if (!el) return;
    el.scrollIntoView?.({ block: "nearest", behavior: still() ? "auto" : "smooth" });
    focusStop(el);
  }, [edge]);

  const [, setFinishedTab] = useFinishedTab();
  const toFinished = useCallback(() => {
    setFinishedTab("done");
    reveal("finished");
    requestAnimationFrame(() => {
      const tab = document.querySelector<HTMLElement>('[data-pane="finished"] [data-tab="done"][role="tab"]');
      tab?.closest(".pane")?.scrollIntoView?.({ block: "start", behavior: still() ? "auto" : "smooth" });
      tab?.focus({ preventScroll: true });
    });
  }, [reveal, setFinishedTab]);

  useLayoutEffect(() => {
    if (!landFirst.current) return;
    landFirst.current = false;
    const first = edge.el()?.querySelector<HTMLElement>(".af-row");
    if (first) focusStop(first);
  });

  const n = hold.held;
  const cut = visible.findIndex((g) => !isFresh(g, since));
  const busyLanes = story.lanes.filter((l) => l.items.length);
  const recent = cut < 0 ? visible : visible.slice(0, cut);
  const told = new Set(recent.flatMap((g) => [g.key, ...g.rows.map(feedKey), story.rows.get(g.key)?.steps.at(-1)?.key ?? ""]));
  const shows = (l: HourLane, it: LaneItem) => told.has(l.kind === "done" ? (it.note ?? `hist:${it.id.slice("merge:".length)}`) : (it.row ?? ""));
  const untold = busyLanes.flatMap((l) => {
    const items = l.items.filter((it) => !shows(l, it));
    return items.length ? [{ kind: l.kind, word: l.label.toLowerCase(), items, more: items.length < l.items.length }] : [];
  });
  if (!steady || headed.current === null) headed.current = board ? visible.length > 0 || busyLanes.length > 0 : null;
  const showHead = headed.current;

  return (
    <div ref={pane} className="af-pane">
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {showHead ? (
        <HourLanes
          story={story}
          since={since}
          now={now}
          full={all.length >= FEED_CAP && feedTime(all.at(-1)) > since.from}
          sig={filter.sig}
          sound={story.sound && !offline && !filter.on}
          steady={steady}
          activeTicket={scrubTicket ?? hoveredTicket}
          onScrub={setScrubTicket}
          onRow={toRow}
          onAsk={jump}
          toSettle={doneThreads.size}
          onSettle={toFinished}
        />
      ) : null}
      {n ? (
        <button type="button" className="af-new" aria-label={`Show ${n} new in Activity`} onClick={showHeld}>
          {n} new
        </button>
      ) : null}
      {visible.length || routine.length ? (
        <ol
          ref={edge.ref}
          className="af-list"
          aria-label="Activity"
          data-held={n ? "" : undefined}
          {...edge.props}
        >
          {story.topSilence ? <GapRow id="af-gap-top" gap={story.topSilence} /> : null}
          {visible.map((g, i) => {
            const meta = story.rows.get(g.key)!;
            const atCut = i > 0 && i === cut;
            return (
              <Fragment key={g.key}>
                {i === cut ? <Untold lanes={untold} jump={jump} /> : null}
                {atCut ? (
                  <li className="af-then" data-key="af-then">
                    <span>Earlier</span>
                    {meta.gapBefore ? <span className="af-then-gap num">{meta.gapBefore.label}</span> : null}
                  </li>
                ) : meta.gapBefore ? (
                  <GapRow id={`af-gap-${g.key}`} gap={meta.gapBefore} />
                ) : null}
                <Row
                  g={g}
                  meta={meta}
                  request={g.ticket ? requests.get(g.ticket) : undefined}
                  jump={jump}
                  tickets={tickets}
                  now={now}
                  open={g.rows.some((r) => openSet.has(feedKey(r)))}
                  onFlip={flip}
                  arrive={arriving.has(g.key)}
                  fresh={meta.fresh}
                  latest={i === 0}
                  lit={scrubTicket !== null && meta.ticket === scrubTicket}
                  onHoverTicket={setHoveredTicket}
                  isDone={!!meta.ticket && doneThreads.has(meta.ticket)}
                />
              </Fragment>
            );
          })}
          {cut < 0 && visible.length ? <Untold lanes={untold} jump={jump} /> : null}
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
      ) : all.length || filter.on ? (
        <CalmPlate
          kind="filtered"
          size="compact"
          className="af-empty"
          title="No activity matches the filter."
          meta={all.length ? `${all.length} hidden` : undefined}
          action={clearFilter}
        />
      ) : isBoardVirgin(board, flowData) ? (
        <CalmPlate
          kind="empty"
          size="compact"
          icon="activity"
          className="af-empty"
          title="No activity yet."
          detail="When workers start, open PRs, or merge, events appear here."
          action={composer ? { label: "Launch an issue", onClick: (el) => composer.show("launch", el) } : null}
        />
      ) : (
        <CalmPlate
          kind="clear"
          size="compact"
          className="af-empty"
          title={!busyLanes.length ? "Quiet across the last hour." : showHead ? "No updates in the feed." : `${busyLanes.map((l) => `${l.items.length} ${l.label.toLowerCase()}`).join(", ")}.`}
          detail={
            board.capacity?.activeRunningWorkers
              ? `${board.capacity.activeRunningWorkers} running now. Updates appear as workers report.`
              : undefined
          }
          action={board.openTickets > 0 ? { label: "Open Dispatch", onClick: () => reveal("issues") } : null}
        />
      )}
    </div>
  );
}

const UNTOLD_REFS = 3;

function Untold({ lanes, jump }: { lanes: readonly { kind: LaneKind; word: string; items: readonly LaneItem[]; more: boolean }[]; jump: ReturnType<typeof useAskJump> }) {
  if (!lanes.length) return null;
  return (
    <li className="af-also" data-key="af-also">
      {lanes.map(({ kind, word, items, more }) => (
        <span key={kind} className="af-also-k" data-kind={kind}>
          <LaneKey kind={kind} />
          <b className="num">{`${items.length} ${more ? "more " : ""}${word}`}</b>
          {items.slice(0, UNTOLD_REFS).map((it) => {
            const ref = it.ref || it.title;
            const ask = it.card;
            return ask ? (
              <button key={it.id} type="button" className="num" title={it.title} aria-label={`Answer ${ref}`} onClick={(e) => jump(ask, e.currentTarget)}>
                {ref}
              </button>
            ) : it.href ? (
              <a key={it.id} className="num" href={it.href} target="_blank" rel="noopener noreferrer" title={it.title}>
                {ref}
              </a>
            ) : (
              <span key={it.id} className="num" title={it.title}>
                {ref}
              </span>
            );
          })}
          {items.length > UNTOLD_REFS ? <span className="num">{`+${items.length - UNTOLD_REFS}`}</span> : null}
        </span>
      ))}
    </li>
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
