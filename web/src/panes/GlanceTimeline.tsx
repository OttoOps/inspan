import { useRef, useState, type PointerEvent } from "react";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import { hmAt } from "../shell/time";
import type { Kept } from "./initiatives";

const COUNT = 30;
const INTERVAL = 120_000;

export function periodsOf(from: number, slots: readonly Kept<HistoryEvent>[], frozen = false) {
  const clock = frozen ? Array.from({ length: COUNT + 1 }, (_, i) => hmAt(from + i * INTERVAL)) : null;
  const periods = Array.from({ length: COUNT }, (_, i) => ({
    label: clock ? `${clock[i]} to ${clock[i + 1]}`
      : i === COUNT - 1 ? "Last 2 minutes" : `${(COUNT - i) * 2} to ${(COUNT - i - 1) * 2} min ago`,
    keys: new Set<string>(), merge: 0, start: 0,
  }));
  for (const { x, key, gone } of slots) {
    const at = Math.floor((Date.parse(x.observedAt) - from) / INTERVAL);
    const period = periods[Math.min(COUNT - 1, at)];
    if (!period) continue;
    if (!gone) period[x.kind]++;
    period.keys.add(key);
  }
  return periods;
}

interface TimelineProps {
  periods: ReturnType<typeof periodsOf>;
  heldFrom: number | null;
  selected: number | null;
  choose: (i: number | null) => void;
}

export function GlanceTimeline({ periods, heldFrom, selected, choose }: TimelineProps) {
  const [hover, setHover] = useState<number | null>(null);
  const bars = useRef<HTMLSpanElement>(null);
  const origin = useRef(0);
  const dragged = useRef(false);
  const current = hover ?? selected;
  const inspect = current === null ? null : periods[current];
  const max = Math.max(1, ...periods.map((p) => p.merge + p.start));
  const index = (e: PointerEvent<HTMLButtonElement>) => {
    const box = (bars.current ?? e.currentTarget).getBoundingClientRect();
    return Math.min(COUNT - 1, Math.max(0, Math.floor(COUNT * (e.clientX - box.left) / box.width)));
  };
  return (
    <button
      type="button"
      className="pg-timeline"
      aria-label="Inspect two-minute intervals. Use arrow keys, then Enter to see changes. Escape to clear."
      onPointerDown={(e) => {
        origin.current = e.clientX;
        dragged.current = false;
        e.currentTarget.setPointerCapture(e.pointerId);
        setHover(index(e));
      }}
      onPointerMove={(e) => {
        if (e.buttons && Math.abs(origin.current - e.clientX) > 7) dragged.current = true;
        setHover(index(e));
      }}
      onPointerLeave={(e) => { if (e.pointerType === "mouse") setHover(null); }}
      onPointerCancel={() => setHover(null)}
      onBlur={() => setHover(null)}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          if (current !== null) e.preventDefault();
          setHover(null);
          choose(null);
          return;
        }
        const i = current ?? COUNT - 1;
        const keys: Record<string, number> = { ArrowLeft: i - 1, ArrowRight: i + 1, Home: 0, End: COUNT - 1 };
        const to = keys[e.key];
        if (to === undefined) return;
        e.preventDefault();
        setHover(Math.min(COUNT - 1, Math.max(0, to)));
      }}
      onClick={(e) => {
        if (dragged.current && e.detail) return;
        choose(current ?? COUNT - 1);
        setHover(null);
      }}
    >
      <span ref={bars} className="pg-bars" aria-hidden="true">
        {periods.map((p, i) => (
          <span key={i} data-dim={current !== null && current !== i ? "" : undefined}>
            {p.merge ? <i style={{ height: `${p.merge * 100 / max}%` }} /> : null}
            {p.start ? <i data-start="" style={{ height: `${p.start * 100 / max}%` }} /> : null}
          </span>
        ))}
      </span>
      <span className="pg-scale" aria-hidden="true">
        {[60, 45, 30, 15, 0].map((mins) => (
          <span key={mins}>{heldFrom !== null ? hmAt(heldFrom + (60 - mins) * 60_000) : mins ? `${mins}m` : "Now"}</span>
        ))}
      </span>
      <span className="pg-readout" role="status" data-side={(current ?? 0) < COUNT / 2 ? "left" : "right"}>
        {hover !== null && inspect ? <><b>{inspect.label}</b>{inspect.merge} merged · {inspect.start} started</> : null}
      </span>
    </button>
  );
}
