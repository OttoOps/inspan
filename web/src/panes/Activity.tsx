import { useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } from "react";
import { useBoardFilter } from "../filter/FilterProvider";
import { focusStop } from "../layout/rowNav";
import type { PaneSummary } from "../layout/registry";
import { useBoard } from "../store/react";
import { activityLabel, feedGroups, feedHead, feedKey, feedOf, holdFeed, pool, whoOf, type FeedEntry, type FeedGroup } from "./activity";
import { AGE_TICK_MS, useNow } from "./hooks";
import { useInspector } from "./inspect";
import { useLiveEdge } from "./liveEdge";
import { usePaneMemory } from "./memory";
import { RefText, RefTime } from "./RefChip";
import { age, plain } from "./needs";
import type { Ticket } from "./tickets";
import "./activity.css";

const NO_OPEN: readonly string[] = [];

function When({ f, now }: { f: FeedEntry; now: number }) {
  const iso = f.iso && Date.parse(f.iso) ? f.iso : null;
  return (
    <time className="af-age num" dateTime={iso ?? undefined} title={iso ? new Date(iso).toLocaleString() : (f.at ?? undefined)}>
      {iso ? age(iso, now) : (f.at ?? "")}
    </time>
  );
}

function Line({ f, sub }: { f: FeedEntry; sub: string }) {
  const text = feedHead(f.head, sub);
  return (
    <RefTime at={f.iso}>
      <p className="af-msg" title={plain(f.head ?? "") || undefined}>
        <RefText text={text} />
      </p>
    </RefTime>
  );
}

interface RowProps {
  g: FeedGroup;
  tickets: readonly Ticket[];
  now: number;
  open: boolean;
  onFlip: (g: FeedGroup) => void;
  arrive: boolean;
}

function Row({ g, tickets, now, open, onFlip, arrive }: RowProps) {
  const { inspect } = useInspector();
  const f = g.rows[0] as FeedEntry;
  const { ticket, sub } = whoOf(f, tickets);
  const act = f.kind === "note" ? activityLabel(f.activity) : null;
  const n = g.rows.length - 1;
  const from = sub || ticket;
  const thread = g.ticket && tickets.some((t) => t.thread === g.ticket) ? g.ticket : null;
  return (
    <li className="af-row" data-key={g.key} data-arrive={arrive ? "" : undefined}>
      <div className="af-1">
        {thread ? (
          <button
            type="button"
            className="af-who"
            title={ticket}
            aria-label={`Inspect ${ticket}`}
            onClick={(e) => inspect({ kind: "ticket", key: thread, worker: null }, e.currentTarget)}
          >
            {ticket}
          </button>
        ) : (
          <span className="af-who" title={ticket}>
            {ticket}
          </span>
        )}
        {sub ? (
          <span className="af-sub" title={sub}>
            {sub}
          </span>
        ) : null}
        {act ? (
          <span className="af-act" data-activity={f.activity ?? undefined} title={`Current activity: ${act}`}>
            {act}
          </span>
        ) : null}
        <When f={f} now={now} />
      </div>
      <Line f={f} sub={sub} />
      {n ? (
        <button
          type="button"
          className="af-more"
          aria-expanded={open}
          aria-label={`${open ? "Hide" : "Show"} ${n} earlier from ${from}`}
          onClick={() => onFlip(g)}
        >
          {open ? `Hide ${n} earlier` : `+ ${n} earlier from ${from}`}
        </button>
      ) : null}
      {open && n ? (
        <ol className="af-earlier">
          {g.rows.slice(1).map((r) => {
            const rAct = r.kind === "note" ? activityLabel(r.activity) : null;
            return (
              <li key={feedKey(r)} data-fk={feedKey(r)}>
                <div className="af-1">
                  {rAct ? (
                    <span className="af-act" data-activity={r.activity ?? undefined} title={`Current activity: ${rAct}`}>
                      {rAct}
                    </span>
                  ) : null}
                  <When f={r} now={now} />
                </div>
                <Line f={r} sub={sub} />
              </li>
            );
          })}
        </ol>
      ) : null}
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
  const tickets = useMemo(() => pool(board), [board]);
  const groups = useMemo(() => feedGroups(feed), [feed]);
  const [opened, setOpened] = usePaneMemory<readonly string[]>("activity:open", NO_OPEN);
  const [said, setSaid] = useState("");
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

  const known = seen.current;
  const arriving = known ? new Set(visible.filter((g) => !known.has(g.key)).map((g) => g.key)) : new Set<string>();
  useEffect(() => {
    seen.current = new Set(visible.map((g) => g.key));
  });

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

  useLayoutEffect(() => {
    if (!landFirst.current) return;
    landFirst.current = false;
    const first = edge.el()?.querySelector<HTMLElement>(".af-row");
    if (first) focusStop(first);
  });

  const n = hold.held;
  return (
    <div className="af-pane">
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {n ? (
        <button type="button" className="af-new" aria-label={`Show ${n} new in Activity`} onClick={showHeld}>
          {n} new
        </button>
      ) : null}
      {visible.length ? (
        <ol
          ref={edge.ref}
          className="af-list"
          aria-label="Activity"
          data-held={n ? "" : undefined}
          {...edge.props}
        >
          {visible.map((g) => (
            <Row
              key={g.key}
              g={g}
              tickets={tickets}
              now={now}
              open={g.rows.some((r) => openSet.has(feedKey(r)))}
              onFlip={flip}
              arrive={arriving.has(g.key)}
            />
          ))}
        </ol>
      ) : (
        <p className="pane-note af-empty">{!board ? "Loading activity..." : all.length || filter.on ? "No activity matches the filter." : "No activity yet."}</p>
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
