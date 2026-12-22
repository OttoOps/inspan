import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import { Icon } from "../layout/icons";
import { TaskTitle } from "../layout/TaskTitle";
import { hmAt } from "../shell/time";
import type { Moves, Since } from "./digest";
import { evidenceOf, leadTicket, ticketName, type Links } from "./movement";
import { age } from "./needs";
import { ThreadLink } from "./NeedsYou";
import {
  AXIS_END,
  AXIS_START,
  BREAK_X,
  TRACK_W,
  type ActivityStoryModel,
  type ChronoDot,
  type StoryStep,
  type StoryTone,
} from "./story";
import { titleOf, type Ticket } from "./tickets";

const LISTED = 6;
const HEAD_H = 56;
const BASE_Y = 26;
const RULER_Y = 51;
const LANE_H = 24;
const LANE_MID = 12;

const TICKS: readonly { frac: number; label: string; anchor: "start" | "middle" | "end" }[] = [
  { frac: 0, label: "60m", anchor: "start" },
  { frac: 0.25, label: "45m", anchor: "middle" },
  { frac: 0.5, label: "30m", anchor: "middle" },
  { frac: 0.75, label: "15m", anchor: "middle" },
  { frac: 1, label: "Now", anchor: "end" },
];

export function useMeasuredWidth(ref: RefObject<HTMLElement | null>, fallback = TRACK_W): number {
  const [w, setW] = useState(fallback);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const read = () => {
      const next = Math.round(el.getBoundingClientRect().width);
      if (next >= 160) setW(next);
    };
    read();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(read);
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return w;
}

function scaleX(baseX: number, w: number): number {
  if (baseX < BREAK_X) return baseX;
  const frac = (baseX - AXIS_START) / Math.max(1, AXIS_END - AXIS_START);
  const end = Math.max(AXIS_START + 40, w - 8);
  return AXIS_START + frac * (end - AXIS_START);
}

function axisEndFor(w: number): number {
  return Math.max(AXIS_START + 40, w - 8);
}

function tickX(frac: number, w: number): number {
  return AXIS_START + frac * (axisEndFor(w) - AXIS_START);
}

function sinceText(since: Since, now: number): string {
  if (since.at === null) return "last hour";
  const same = new Date(since.at).toDateString() === new Date(now).toDateString();
  return same ? `since ${hmAt(since.at)}` : "since last visit";
}

function dotY(d: ChronoDot): number {
  if (d.tone === "fail") return Math.min(RULER_Y - 12, BASE_Y + 9 + d.stack * 4);
  if (d.tone === "need") return BASE_Y - d.stack * 5.5;
  if (d.tone === "done") return Math.max(6, BASE_Y - 17 - d.stack * 3.5);
  return Math.max(8, BASE_Y - 10 - d.stack * 3.5);
}

function StepNode({ x, y, tone, size = 1 }: { x: number; y: number; tone: StoryTone; size?: number }) {
  if (tone === "need") {
    const r = 4 * size;
    return <polygon className="af-node-mark" points={`${x},${y - r} ${x + r},${y} ${x},${y + r} ${x - r},${y}`} />;
  }
  if (tone === "fail") {
    const r = 5 * size;
    return <polygon className="af-node-fail" points={`${x},${y - r} ${x + r},${y + r * 0.8} ${x - r},${y + r * 0.8}`} />;
  }
  if (tone === "done") {
    const s = 3 * size;
    return <rect className="af-node-mark" x={x - s} y={y - s} width={s * 2} height={s * 2} rx={1.3} />;
  }
  if (tone === "pause") {
    const h = 3.5 * size;
    return <path className="af-node-pause" d={`M ${x - 1.5} ${y - h} V ${y + h} M ${x + 1.5} ${y - h} V ${y + h}`} />;
  }
  return <circle className="af-node-mark" cx={x} cy={y} r={2.8 * size} />;
}

function Key({ tone }: { tone: StoryTone }) {
  return (
    <svg className="af-key" data-tone={tone} viewBox="0 0 8 8" aria-hidden="true">
      <StepNode x={4} y={4} tone={tone} />
    </svg>
  );
}

function MoveItem({ e, links, tickets }: { e: HistoryEvent; links: Links; tickets: readonly Ticket[] }) {
  const to = evidenceOf(e, links);
  const lead = leadTicket(e);
  const t = lead ? tickets.find((x) => x.thread === lead.thread) : undefined;
  const ref = to?.text.split("/").pop() ?? ticketName(lead);
  const title = e.pr?.title || (t ? titleOf(t) : "");
  return (
    <li>
      {title ? (
        <span className="af-move-t">
          <TaskTitle text={title} />
        </span>
      ) : null}
      {to ? (
        <ThreadLink href={to.href} label={`Open ${to.text}`}>
          {ref}
        </ThreadLink>
      ) : (
        <span>{ref}</span>
      )}
    </li>
  );
}

export interface HourLoomProps {
  story: ActivityStoryModel;
  since: Since;
  now: number;
  full: boolean;
  moves: Moves | null;
  links: Links;
  tickets: readonly Ticket[];
  activeTicket: string | null;
  onScrubTicket: (ticket: string | null) => void;
  onJumpRow: (groupKey: string) => void;
  onJumpNeeds: () => void;
  toneFilter: StoryTone | null;
  onToneFilter: (tone: StoryTone | null) => void;
}

export function HourLoom({
  story,
  since,
  now,
  full,
  moves,
  links,
  tickets,
  activeTicket,
  onScrubTicket,
  onJumpRow,
  onJumpNeeds,
  toneFilter,
  onToneFilter,
}: HourLoomProps) {
  const [drawer, setDrawer] = useState<"merges" | "starts" | null>(null);
  const [scrubIdx, setScrubIdx] = useState<number | null>(null);
  const clockRef = useRef<HTMLDivElement>(null);
  const width = useMeasuredWidth(clockRef, TRACK_W);
  const { verdict, dots, visitX } = story;

  const focusedDot = scrubIdx !== null ? dots[scrubIdx] ?? null : null;
  const highlightTicket = focusedDot?.ticket ?? activeTicket;

  const arcPath = useMemo(() => {
    if (!highlightTicket) return null;
    const pts = dots.filter((d) => d.ticket === highlightTicket);
    if (pts.length < 2) return null;
    const first = pts[0]!;
    const last = pts[pts.length - 1]!;
    const x1 = scaleX(first.x, width);
    const x2 = scaleX(last.x, width);
    const y1 = dotY(first);
    const y2 = dotY(last);
    const midX = (x1 + x2) / 2;
    const midY = Math.max(3, Math.min(y1, y2) - 8);
    return `M ${x1} ${y1} Q ${midX} ${midY} ${x2} ${y2}`;
  }, [dots, highlightTicket, width]);

  const onStripKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (!dots.length) return;
    if (e.key === "Escape") {
      setScrubIdx(null);
      onScrubTicket(null);
      return;
    }
    if (e.key === "Enter" || e.key === " ") {
      if (focusedDot?.groupKey) {
        e.preventDefault();
        onJumpRow(focusedDot.groupKey);
      }
      return;
    }
    const cur = scrubIdx ?? dots.length - 1;
    let next: number | null = null;
    if (e.key === "ArrowLeft") next = Math.max(0, cur - 1);
    else if (e.key === "ArrowRight") next = Math.min(dots.length - 1, cur + 1);
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = dots.length - 1;
    if (next === null) return;
    e.preventDefault();
    setScrubIdx(next);
    onScrubTicket(dots[next]?.ticket ?? null);
  };

  const lifeAge = verdict.lastLifeAt ? age(new Date(verdict.lastLifeAt).toISOString(), now) : null;
  const lifeClock = verdict.lastLifeAt ? hmAt(verdict.lastLifeAt) : null;
  const shown = drawer ? (moves?.[drawer] ?? []) : [];
  const toggleDrawer = (k: "merges" | "starts") => setDrawer((cur) => (cur === k ? null : k));

  const endX = axisEndFor(width);
  const vX = visitX !== null ? scaleX(visitX, width) : null;
  const hasInteractiveHeadline = verdict.merged > 0 || verdict.broken > 0;
  const mergesInMoves = moves?.merges.length ?? 0;

  return (
    <div className="af-lead af-loom-head">
      <div className="af-loom-top">
        <div className="af-loom-summary">
          <div className="af-verdict-line">
            {hasInteractiveHeadline ? (
              <h3 className="af-verdict-h">
                {verdict.broken > 0 ? (
                  <button
                    type="button"
                    className="af-hero-btn"
                    data-tone="fail"
                    aria-pressed={toneFilter === "fail"}
                    onClick={() => onToneFilter(toneFilter === "fail" ? null : "fail")}
                  >
                    <Icon name="blocker" small />
                    <span className="num">{verdict.broken}</span>
                    <span> broken</span>
                  </button>
                ) : null}
                {verdict.merged > 0 && verdict.broken > 0 ? <span className="af-hero-sep" aria-hidden="true">·</span> : null}
                {verdict.merged > 0 ? (
                  mergesInMoves > 0 ? (
                    <button
                      type="button"
                      className="af-hero-btn"
                      data-tone="done"
                      aria-expanded={drawer === "merges"}
                      onClick={() => toggleDrawer("merges")}
                    >
                      <Key tone="done" />
                      <span className="num">{verdict.merged}</span>
                      <span>{` merged${moves?.span ?? ""}`}</span>
                      <Icon name={drawer === "merges" ? "collapse" : "chevron"} small />
                    </button>
                  ) : (
                    <span className="af-hero-stat" data-tone="done">
                      <Key tone="done" />
                      <span className="num">{verdict.merged}</span> merged
                    </span>
                  )
                ) : null}
                <span className="af-period">{sinceText(since, now)}</span>
              </h3>
            ) : (
              <h3 className="af-verdict-h" data-tone={verdict.headlineTone}>
                <span className="af-verdict-strong">{verdict.headline}</span>
                <span className="af-period">{sinceText(since, now)}</span>
              </h3>
            )}
          </div>

          <div className="af-pills" role="group" aria-label="Hour details">
            {verdict.needs > 0 ? (
              <button type="button" className="af-pill af-pill-go" data-tone="need" onClick={onJumpNeeds}>
                <Icon name="gate" small />
                <span className="num">{verdict.needs}</span>
                <span>{verdict.needs === 1 ? "new ask" : "new asks"}</span>
                <Icon name="chevron" small />
              </button>
            ) : null}
            {moves?.starts.length ? (
              <button
                type="button"
                className="af-pill"
                data-tone="move"
                aria-expanded={drawer === "starts"}
                onClick={() => toggleDrawer("starts")}
              >
                <Icon name="resume" small />
                <span className="num">{moves.starts.length}</span>
                <span>{`started${moves.span}`}</span>
                <Icon name={drawer === "starts" ? "collapse" : "chevron"} small />
              </button>
            ) : null}
            {verdict.changed > 0 && hasInteractiveHeadline ? (
              <span className="af-verdict-sub num">
                <Key tone="move" />
                {full ? `${verdict.changed}+` : verdict.changed} {verdict.changed === 1 ? "ticket" : "tickets"} changed
              </span>
            ) : null}
            {toneFilter ? (
              <button type="button" className="af-pill af-pill-clear" onClick={() => onToneFilter(null)}>
                Show all
              </button>
            ) : null}
          </div>
        </div>

        <div ref={clockRef} className="af-loom-clock">
          <div
            className="af-chrono-wrap"
            role="group"
            aria-label={`Last hour timeline: ${verdict.headline}. ${dots.length} events plotted. Use left and right arrows to inspect.`}
            tabIndex={dots.length ? 0 : undefined}
            onKeyDown={onStripKey}
            onBlur={() => {
              setScrubIdx(null);
              onScrubTicket(null);
            }}
          >
            <svg className="af-chrono" viewBox={`0 0 ${width} ${HEAD_H}`} aria-hidden="true">
              {vX !== null ? (
                <rect className="af-chrono-fresh" x={vX} y={2} width={Math.max(0, endX - vX)} height={RULER_Y - 12} rx={2} />
              ) : null}
              <line className="af-chrono-break" x1={BREAK_X} x2={BREAK_X} y1={5} y2={RULER_Y - 12} />
              {TICKS.map((t) => {
                const tx = tickX(t.frac, width);
                return (
                  <g key={t.label}>
                    <line className="af-chrono-tick" x1={tx} x2={tx} y1={BASE_Y - 3} y2={BASE_Y + 3} />
                    <text className="af-ruler-txt" x={tx} y={RULER_Y} textAnchor={t.anchor}>
                      {t.label}
                    </text>
                  </g>
                );
              })}
              <text className="af-ruler-txt" x={15} y={RULER_Y} textAnchor="middle">
                &gt;1h
              </text>
              <line className="af-chrono-axis" x1={AXIS_START} x2={endX} y1={BASE_Y} y2={BASE_Y} />
              {vX !== null ? <line className="af-chrono-visit" x1={vX} x2={vX} y1={2} y2={RULER_Y - 11} /> : null}
              {arcPath ? <path className="af-chrono-arc" d={arcPath} /> : null}
              {dots.map((d, idx) => {
                const dx = scaleX(d.x, width);
                const y = dotY(d);
                const lit =
                  (highlightTicket !== null && d.ticket === highlightTicket) ||
                  (toneFilter !== null && d.tone === toneFilter) ||
                  scrubIdx === idx;
                const dim =
                  (highlightTicket !== null && d.ticket !== highlightTicket) ||
                  (toneFilter !== null && d.tone !== toneFilter);
                return (
                  <g
                    key={d.id}
                    className="af-chrono-node"
                    data-tone={d.tone}
                    data-lit={lit ? "" : undefined}
                    data-dim={dim ? "" : undefined}
                    onMouseEnter={() => {
                      setScrubIdx(idx);
                      if (d.ticket) onScrubTicket(d.ticket);
                    }}
                    onMouseLeave={() => {
                      setScrubIdx(null);
                      onScrubTicket(null);
                    }}
                    onClick={() => {
                      if (d.groupKey) onJumpRow(d.groupKey);
                    }}
                  >
                    <circle className="af-chrono-hit" cx={dx} cy={y} r={8} />
                    <line className="af-chrono-stem" x1={dx} x2={dx} y1={BASE_Y} y2={y} />
                    <StepNode x={dx} y={y} tone={d.tone} />
                  </g>
                );
              })}
            </svg>
          </div>
        </div>

        {lifeAge ? (
          <div className="af-life" data-tone={verdict.lastLifeTone} title={lifeClock ? `Last activity at ${lifeClock}` : undefined}>
            <span className="af-life-k">{verdict.silentMs >= 30 * 60_000 ? "Silent" : "Latest"}</span>
            <span className="af-life-v num">
              <span className="af-life-dot" aria-hidden="true" />
              {lifeAge}
            </span>
          </div>
        ) : null}
      </div>

      {focusedDot ? (
        <div className="af-chrono-tip" role="status" data-tone={focusedDot.tone}>
          <span className="af-chrono-tip-t">{focusedDot.title}</span>
          <span className="af-chrono-tip-s">{focusedDot.summary}</span>
        </div>
      ) : null}

      {shown.length ? (
        <ul className="af-moves" aria-label={drawer === "merges" ? "Merged" : "Started"}>
          {shown.slice(0, LISTED).map((e) => (
            <MoveItem key={e.id} e={e} links={links} tickets={tickets} />
          ))}
          {shown.length > LISTED ? <li className="af-rest">{`and ${shown.length - LISTED} more on Glance`}</li> : null}
        </ul>
      ) : null}
    </div>
  );
}

export function spanText(first: StoryStep, last: StoryStep): string {
  const span = first.iso ? age(first.iso, last.at) : "";
  const took = span === "now" ? "<1m" : span;
  if (first.label === last.label) return took ? `${took} · ${last.label}` : last.label;
  return took ? `${took} from ${first.label}` : `From ${first.label}`;
}

export function TicketLane({
  steps,
  windowStart,
  windowEnd,
  visitX,
  now,
  n,
  open,
  history,
  onFlip,
}: {
  steps: readonly StoryStep[];
  windowStart: number;
  windowEnd: number;
  visitX: number | null;
  now: number;
  n: number;
  open: boolean;
  history: string;
  onFlip: () => void;
}) {
  const laneRef = useRef<HTMLDivElement>(null);
  const width = useMeasuredWidth(laneRef, TRACK_W);
  const endX = axisEndFor(width);
  const vX = visitX !== null ? scaleX(visitX, width) : null;

  const placed = useMemo(() => {
    const oldSteps = steps.filter((s) => !s.inHour);
    return steps.map((s) => {
      let x: number;
      if (!s.inHour) {
        if (oldSteps.length > 1) {
          const oi = oldSteps.indexOf(s);
          x = 9 + (oi / (oldSteps.length - 1)) * 16;
        } else {
          x = 16;
        }
      } else {
        const frac = Math.max(0, Math.min(1, (s.at - windowStart) / Math.max(1, windowEnd - windowStart)));
        x = AXIS_START + frac * (endX - AXIS_START);
      }
      return { step: s, x };
    });
  }, [steps, windowStart, windowEnd, endX]);

  const first = placed[0];
  const last = placed[placed.length - 1];
  const spansBreak = first && last && !first.step.inHour && last.step.inHour;
  const inHourPoints = placed.filter((p) => p.step.inHour);
  const firstInHour = inHourPoints[0];

  const tip = steps
    .map((s) => `${s.label}${s.iso ? ` (${age(s.iso, now)})` : ""}`)
    .join(" → ");

  return (
    <div ref={laneRef} className="af-lane" data-single={steps.length < 2 ? "" : undefined} title={tip}>
      <svg className="af-lane-svg" viewBox={`0 0 ${width} ${LANE_H}`} aria-hidden="true">
        {vX !== null ? (
          <rect className="af-lane-fresh" x={vX} y={0} width={Math.max(0, endX - vX)} height={LANE_H} />
        ) : null}
        <line className="af-lane-break" x1={BREAK_X} x2={BREAK_X} y1={2} y2={LANE_H - 2} />
        {TICKS.map((t) => {
          const tx = tickX(t.frac, width);
          return <line key={t.label} className="af-lane-grid" x1={tx} x2={tx} y1={0} y2={LANE_H} />;
        })}
        <line className="af-lane-rail" x1={AXIS_START} x2={endX} y1={LANE_MID} y2={LANE_MID} />
        {vX !== null ? <line className="af-lane-visit" x1={vX} x2={vX} y1={0} y2={LANE_H} /> : null}
        {spansBreak && first && firstInHour ? (
          <line className="af-lane-bridge" x1={first.x} x2={firstInHour.x} y1={LANE_MID} y2={LANE_MID} data-tone={last.step.tone} />
        ) : null}
        {inHourPoints.length >= 2 ? (
          <line
            className="af-lane-thread"
            x1={inHourPoints[0]!.x}
            x2={inHourPoints[inHourPoints.length - 1]!.x}
            y1={LANE_MID}
            y2={LANE_MID}
            data-tone={last!.step.tone}
          />
        ) : null}
        {placed.map(({ step, x }, i) => {
          const isLatest = i === placed.length - 1;
          return (
            <g key={step.key} className="af-lane-pt" data-tone={step.tone} data-latest={isLatest ? "" : undefined}>
              <StepNode x={x} y={LANE_MID} tone={step.tone} size={isLatest ? 1.05 : 0.85} />
            </g>
          );
        })}
      </svg>
      {steps.length >= 2 ? (
        <div className="af-lane-foot">
          <span className="af-lane-arc num">
            {spanText(first!.step, last!.step)}
          </span>
          {n > 0 ? (
            <button
              type="button"
              className="af-more af-history"
              aria-expanded={open}
              aria-label={history}
              title={history}
              onClick={onFlip}
            >
              {open ? `Hide ${n}` : `+${n} earlier`}
            </button>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
