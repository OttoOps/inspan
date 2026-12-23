import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { Exits, useExit } from "../layout/Exits";
import { Icon } from "../layout/icons";
import { TaskTitle } from "../layout/TaskTitle";
import { hmAt } from "../shell/time";
import type { Since } from "./digest";
import { sameItem, type HourLane, type LaneItem, type LaneKind } from "./lanes";
import { useInUse } from "./liveEdge";
import { Mark } from "./Mark";
import { age } from "./needs";
import { ThreadLink } from "./NeedsYou";
import type { ActivityStoryModel } from "./story";

const LISTED = 8;
const TOUCHING = 7;
const BEGAN_W = 64;
const LANE_W = 640;
const LANE_H = 24;
const MID = LANE_H / 2;
const EDGE = 12;
const OLDER_X = 16;
const BREAK_X = 34;
const OLDER_START = 42;

const TICKS = [
  { frac: 0, label: "60m", anchor: "start" },
  { frac: 0.25, label: "45m", anchor: "middle" },
  { frac: 0.5, label: "30m", anchor: "middle" },
  { frac: 0.75, label: "15m", anchor: "middle" },
  { frac: 1, label: "Now", anchor: "end" },
] as const;

const OPEN: Partial<Record<LaneKind, string>> = { fail: "still broken", need: "still waiting" };
const NEAR_LINE = TOUCHING / 2;
const GONE: Record<LaneKind, string> = { fail: "no longer broken", need: "no longer waiting", done: "older now", start: "older now" };

interface Spot {
  x: number;
  items: LaneItem[];
}

function spotsOf(items: readonly LaneItem[], xOf: (at: number) => number, visit: number | null): Spot[] {
  const out: Spot[] = [];
  const seen = (it: LaneItem) => visit !== null && it.at <= visit;
  const line = visit === null ? 0 : xOf(visit);
  for (const it of [...items].sort((a, b) => a.at - b.at)) {
    const at = xOf(it.at);
    const x = visit === null ? at : seen(it) ? Math.min(at, line - NEAR_LINE) : Math.max(at, line + NEAR_LINE);
    const last = out[out.length - 1];
    if (last && x - last.x < TOUCHING && seen(last.items[0]!) === seen(it)) last.items.push(it);
    else out.push({ x, items: [it] });
  }
  return out;
}

function useWidth(): [number, (el: HTMLElement | null) => (() => void) | undefined] {
  const [w, setW] = useState(LANE_W);
  const ref = useCallback((el: HTMLElement | null) => {
    if (!el) return;
    const read = () => {
      const next = Math.round(el.getBoundingClientRect().width);
      if (next >= 120) setW(next);
    };
    read();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(read);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [w, ref];
}

function sinceText(since: Since, now: number): string {
  if (since.at === null) return "Last hour";
  const same = new Date(since.at).toDateString() === new Date(now).toDateString();
  return same ? `Since ${hmAt(since.at)}` : "Since your last look";
}

function Shape({ x, y, kind, size = 1 }: { x: number; y: number; kind: LaneKind; size?: number }) {
  if (kind === "need") {
    const r = 4.6 * size;
    return <polygon className="hl-shape" points={`${x},${y - r} ${x + r},${y} ${x},${y + r} ${x - r},${y}`} />;
  }
  if (kind === "fail") {
    const r = 5.2 * size;
    return <polygon className="hl-shape" points={`${x},${y - r} ${x + r},${y + r * 0.8} ${x - r},${y + r * 0.8}`} />;
  }
  if (kind === "done") {
    const r = 3.8 * size;
    return <rect className="hl-shape" x={x - r} y={y - r} width={r * 2} height={r * 2} rx={1.2} />;
  }
  const r = 4.2 * size;
  return <polygon className="hl-shape" points={`${x - r * 0.65},${y - r} ${x + r},${y} ${x - r * 0.65},${y + r}`} />;
}

export function LaneKey({ kind }: { kind: LaneKind }) {
  return (
    <svg className="hl-key" data-kind={kind} viewBox="0 0 12 12" aria-hidden="true">
      <Shape x={6} y={6} kind={kind} />
    </svg>
  );
}

interface ListProps {
  lane: HourLane;
  onRow: (key: string) => void;
  onAsk: (card: PlacedCard, from: HTMLElement | null) => void;
}

function LaneList({ lane, onRow, onAsk }: ListProps) {
  const box = useRef<HTMLDivElement>(null);
  const exit = useExit(box);
  const [all, setAll] = useState(false);
  const inUse = useInUse(() => box.current);
  const held = useRef(lane.items);
  if (!inUse) held.current = lane.items;
  const stillIn = (was: LaneItem, it: LaneItem) => lane.kind === "fail" && was.ticket !== null && it.ticket === was.ticket;
  const liveOf = (was: LaneItem): LaneItem | undefined => {
    const exact = lane.items.find((it) => it.id === was.id);
    const same = exact ? [exact] : lane.items.filter((it) => sameItem(it, was));
    if (same.length !== 1) return undefined;
    return sameItem(same[0]!, was) ? { ...same[0]!, href: was.href ?? same[0]!.href, row: same[0]!.row ?? was.row } : was;
  };
  const now = held.current.map((was) => {
    const it = liveOf(was);
    return { it: it ?? was, gone: !it, rowless: !!it && !lane.items.some((x) => sameItem(x, was) && x.row), said: it ? it.said : lane.items.some((x) => stillIn(was, x)) ? OPEN.fail : GONE[lane.kind], key: was.id };
  });
  const shown = now.slice(0, all ? undefined : LISTED);
  const rest = held.current.length - shown.length;
  const late = lane.items.filter((it) => !held.current.some((was) => sameItem(it, was) || stillIn(was, it))).length;
  return (
    <div ref={box} className="hl-list" data-kind={lane.kind} {...exit}>
      <ul aria-label={lane.label}>
        {shown.map(({ key, it, gone, rowless, said }) => (
          <li key={key} data-gone={gone ? "" : undefined}>
            <span className="hl-list-t">
              {!it.title && it.href ? (
                <ThreadLink href={it.href} label={`Open ${it.ref}`}>
                  {it.ref}
                </ThreadLink>
              ) : (
                <TaskTitle text={it.title || it.ref} />
              )}
            </span>
            <span className="hl-list-m">
              {it.ref && it.title ? (
                it.href ? (
                  <ThreadLink href={it.href} label={`Open ${it.ref}`}>
                    {it.ref}
                  </ThreadLink>
                ) : (
                  <span className="hl-list-r">{it.ref}</span>
                )
              ) : null}
              <span>{said}</span>
            </span>
            {it.card ? (
              <button type="button" className="hl-go" aria-label={`Answer ${it.ref || it.title}`} aria-disabled={gone || undefined} onClick={(e) => (gone ? undefined : onAsk(it.card!, e.currentTarget))}>
                Answer
              </button>
            ) : it.row ? (
              <button type="button" className="hl-go" aria-label={`Show the row for ${it.ref || it.title}`} aria-disabled={rowless || undefined} onClick={() => (rowless ? undefined : onRow(it.row!))}>
                Show row
              </button>
            ) : null}
          </li>
        ))}
        {shown.length ? null : <li>None now.</li>}
      </ul>
      {rest > 0 ? (
        <button type="button" className="hl-go hl-all" onClick={() => setAll(true)}>
          {`Show ${rest} more`}
        </button>
      ) : null}
      {late ? <p>{`${late} more since you opened this`}</p> : null}
    </div>
  );
}

export interface HourLanesProps {
  story: ActivityStoryModel;
  since: Since;
  now: number;
  full: boolean;
  sound: boolean;
  steady: boolean;
  sig: string;
  activeTicket: string | null;
  onScrub: (ticket: string | null) => void;
  onRow: (key: string) => void;
  onAsk: (card: PlacedCard, from: HTMLElement | null) => void;
  toSettle: number;
  onSettle: () => void;
}

export function HourLanes({ story, since, now, full, sound, steady, sig, activeTicket, onScrub, onRow, onAsk, toSettle, onSettle }: HourLanesProps) {
  const [open, setOpen] = useState<LaneKind | null>(null);
  const [aim, setAim] = useState<string | null>(null);
  const [width, axis] = useWidth();
  const drawn = useRef<ReadonlySet<LaneKind> | null>(null);
  const busy = steady && drawn.current !== null;
  if (!busy) drawn.current = new Set(story.lanes.filter((l) => l.items.length || l.kind === open).map((l) => l.kind));
  const lanes = story.lanes.filter((l) => drawn.current!.has(l.kind));
  const waiting = story.lanes.filter((l) => l.items.length && !drawn.current!.has(l.kind));
  const items = lanes.flatMap((l) => l.items);
  const known = useRef<{ sig: string; items: readonly LaneItem[] } | null>(null);
  const before = known.current?.sig === sig ? known.current.items : null;
  useEffect(() => {
    known.current = { sig, items };
  });
  const emptied = !steady && open !== null && !story.lanes.some((l) => l.kind === open && l.items.length);
  useEffect(() => {
    if (emptied) setOpen(null);
  }, [emptied]);

  const older = items.some((it) => (it.from ?? it.at) < story.windowStart);
  const start = older ? OLDER_START : EDGE;
  const end = Math.max(start + 60, width - EDGE);
  const xOf = (at: number) => (at < story.windowStart ? OLDER_X : start + Math.min(1, (at - story.windowStart) / (story.windowEnd - story.windowStart)) * (end - start));
  const visit = story.visitAt === null ? null : xOf(story.visitAt);

  const aimed = lanes.flatMap((l) => l.items.map((it) => ({ it, lane: l }))).find((x) => x.it.id === aim) ?? null;
  const ticket = aimed ? aimed.it.ticket : activeTicket;
  const isLit = (it: LaneItem) => it.id === aim || (ticket !== null && it.ticket === ticket);
  const point = (it: LaneItem | null) => {
    setAim(it?.id ?? null);
    onScrub(it?.ticket ?? null);
  };
  const beside = aimed ? (spotsOf(aimed.lane.items, xOf, story.visitAt).find((s) => s.items.includes(aimed.it))?.items.length ?? 1) - 1 : 0;
  const shown = lanes.find((l) => l.kind === open) ?? null;
  const flip = (kind: LaneKind) => setOpen((was) => (was === kind ? null : kind));
  const go = (it: LaneItem, lane: HourLane, from: HTMLElement | null) => {
    if (it.row) onRow(it.row);
    else if (it.card) onAsk(it.card, from);
    else setOpen(lane.kind);
  };

  const onKey = (e: KeyboardEvent<HTMLDivElement>, lane: HourLane) => {
    if (e.key === "Escape" && aim) {
      e.stopPropagation();
      return point(null);
    }
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      const it = aimed?.lane.kind === lane.kind ? aimed.it : null;
      return it ? go(it, lane, e.currentTarget) : flip(lane.kind);
    }
    const line = [...lane.items].reverse();
    const at = line.findIndex((it) => it.id === aim);
    const next = { ArrowLeft: at < 0 ? line.length - 1 : Math.max(0, at - 1), ArrowRight: Math.min(line.length - 1, at + 1), Home: 0, End: line.length - 1 }[e.key];
    if (next === undefined) return;
    e.preventDefault();
    point(line[next]!);
  };

  const life = story.lastLifeAt ? age(new Date(story.lastLifeAt).toISOString(), now) : null;

  return (
    <div className="af-lead hl">
      <div className="hl-top">
        <h3 className="hl-h">{sinceText(since, now)}</h3>
        {sound ? (
          <span className="hl-sound">
            <Mark state="done" word="Nothing failing now" />
          </span>
        ) : null}
        {lanes.length && story.headlineTone !== "done" && !(full && story.changed) ? null : (
          <span className="hl-sub num" data-tone={lanes.length ? undefined : story.headlineTone}>
            {full && story.changed ? story.headline.replace(/^\d+/, "$&+") : story.headline}
          </span>
        )}
        {waiting.map((l) => (
          <span key={l.kind} className="hl-late" data-kind={l.kind}>
            <LaneKey kind={l.kind} />
            {`${l.label} ${l.items.length}`}
          </span>
        ))}
        {toSettle ? (
          <button type="button" className="hl-settle" onClick={onSettle}>
            <span className="num">{toSettle}</span> to settle
            <Icon name="chevron" small />
          </button>
        ) : null}
        {life ? (
          <span className="af-life" data-tone={story.lastLifeTone} data-quiet={story.topSilence ? "" : undefined} title={`Last activity at ${hmAt(story.lastLifeAt!)}`}>
            <span className="af-life-k">{story.silentMs >= 30 * 60_000 ? "Silent" : "Latest"}</span>
            <span className="af-life-v num">
              <span className="af-life-dot" aria-hidden="true" />
              {life}
            </span>
          </span>
        ) : null}
      </div>

      {lanes.length ? (
        <div className="hl-board" role="group" aria-label={`Timeline: ${items.length} ${items.length === 1 ? "event" : "events"}`}>
          {lanes.map((lane) => {
            const n = `${lane.items.length}${lane.atLeast ? "+" : ""}`;
            const state = OPEN[lane.kind];
            const spots = spotsOf(lane.items, xOf, story.visitAt);
            const fresh = since.at !== null && state ? lane.items.filter((it) => (it.from ?? it.at) > since.at!).length : 0;
            const began = lane.items.filter((it) => it.from !== null && xOf(it.at) - xOf(it.from) > BEGAN_W).sort((a, b) => a.from! - b.from!)[0];
            return (
              <div key={lane.kind} className="hl-lane" data-kind={lane.kind} data-open={open === lane.kind ? "" : undefined}>
                <button
                  type="button"
                  className="hl-name"
                  aria-expanded={open === lane.kind}
                  aria-label={`${lane.label}, ${lane.atLeast ? "at least " : ""}${lane.items.length}${fresh ? `, ${fresh} new` : ""}`}
                  title={lane.atLeast ? "The board's record does not cover the whole time" : state ? `Each line runs from when it began to now: ${state}` : undefined}
                  onClick={() => flip(lane.kind)}
                >
                  <LaneKey kind={lane.kind} />
                  <span className="hl-word">{lane.label}</span>
                  <span className="hl-n num">{n}</span>
                </button>
                <div
                  className="hl-track"
                  tabIndex={0}
                  role="group"
                  aria-label={`${lane.label} over time. Arrow keys go through the marks.`}
                  onKeyDown={(e) => onKey(e, lane)}
                  onBlur={() => point(null)}
                >
                  <svg viewBox={`0 0 ${width} ${LANE_H}`} aria-hidden="true">
                    {visit !== null ? <rect className="hl-fresh" x={visit} y={0} width={Math.max(0, end - visit)} height={LANE_H} /> : null}
                    {older ? <line className="hl-break" x1={BREAK_X} x2={BREAK_X} y1={2} y2={LANE_H - 2} /> : null}
                    {TICKS.map((t) => (
                      <line key={t.label} className="hl-tick" x1={start + t.frac * (end - start)} x2={start + t.frac * (end - start)} y1={0} y2={LANE_H} />
                    ))}
                    <line className="hl-rail" x1={start} x2={end} y1={MID} y2={MID} />
                    {visit !== null ? <line className="hl-visit" x1={visit} x2={visit} y1={0} y2={LANE_H} /> : null}
                    {lane.items.map((it) =>
                      it.from === null ? null : <line key={it.id} className="hl-wait" data-lit={isLit(it) ? "" : undefined} x1={xOf(it.from)} x2={end} y1={MID} y2={MID} />,
                    )}
                    {began ? (
                      <text className="hl-began" x={xOf(began.from!)} y={MID - 5}>
                        {began.began}
                      </text>
                    ) : null}
                    {spots.map(({ x, items: here }, i) => {
                      const it = here.find(isLit) ?? here[0]!;
                      const lit = isLit(it);
                      const from = Math.max(x - 9, i ? (spots[i - 1]!.x + x) / 2 : -Infinity);
                      const to = Math.min(x + 9, i < spots.length - 1 ? (x + spots[i + 1]!.x) / 2 : Infinity);
                      return (
                        <g
                          key={here[0]!.id}
                          className="hl-mark"
                          data-lit={lit ? "" : undefined}
                          data-dim={(ticket !== null || aim !== null) && !lit ? "" : undefined}
                          data-new={before && here.some((h) => !before.some((b) => sameItem(b, h))) ? "" : undefined}
                          onMouseEnter={() => point(it)}
                          onMouseLeave={() => point(null)}
                          onClick={(e) => (here.length > 1 ? setOpen(lane.kind) : go(it, lane, e.currentTarget.closest<HTMLElement>(".hl-track")))}
                        >
                          <rect className="hl-hit" x={from} y={0} width={Math.max(0, to - from)} height={LANE_H} />
                          <Shape x={x} y={MID} kind={lane.kind} size={lit ? 1.25 : 1} />
                          {here.length > 1 ? (
                            <text className="hl-many" x={x} y={MID - 6} textAnchor="middle">
                              {here.length}
                            </text>
                          ) : null}
                        </g>
                      );
                    })}
                  </svg>
                </div>
              </div>
            );
          })}
          <div className="hl-foot">
            <span className="hl-visit-key">
              {visit !== null ? (
                <>
                  <svg viewBox="0 0 4 12" aria-hidden="true">
                    <line className="hl-visit" x1={2} x2={2} y1={0} y2={12} />
                  </svg>
                  Last look
                </>
              ) : null}
            </span>
            <div ref={axis} className="hl-axis" aria-hidden="true">
              <svg viewBox={`0 0 ${width} 16`}>
                {older ? (
                  <text x={OLDER_X} y={12} textAnchor="middle">
                    &gt;1h
                  </text>
                ) : null}
                {TICKS.map((t) => (
                  <text key={t.label} x={start + t.frac * (end - start)} y={12} textAnchor={t.anchor}>
                    {t.label}
                  </text>
                ))}
              </svg>
            </div>
            <p className="hl-aim" role="status" data-kind={aimed?.lane.kind}>
              {aimed ? (
                <>
                  <LaneKey kind={aimed.lane.kind} />
                  <span className="hl-aim-t">{aimed.it.title || aimed.it.ref}</span>
                  {aimed.it.title && aimed.it.ref ? <span className="hl-aim-r">{aimed.it.ref}</span> : null}
                  <span className="hl-aim-s">{aimed.it.said}</span>
                  {beside ? <span className="hl-aim-s">{`+${beside} more here`}</span> : null}
                </>
              ) : null}
            </p>
          </div>
        </div>
      ) : null}

      <Exits>{shown ? <LaneList key={shown.kind} lane={shown} onRow={onRow} onAsk={onAsk} /> : null}</Exits>
    </div>
  );
}
