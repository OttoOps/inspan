import { useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Icon } from "./icons";
import "./lead.css";

export type LeadTone = "moving" | "blocked" | "stalled" | "needs" | "waiting" | "done" | "news";

export function Tick({ n }: { n: number | string }) {
  const first = useRef(n);
  return (
    <span key={n} className="tick num" data-ticked={first.current === n ? undefined : ""}>
      {n}
    </span>
  );
}

export function Lead({
  id,
  tone,
  focus,
  rest = "",
  children,
  sub,
}: {
  id?: string;
  tone?: LeadTone | undefined;
  focus: number | string;
  rest?: string;
  sub?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="lead" data-state={tone}>
      <h3 className="lead-h" id={id}>
        <strong>
          <Tick n={focus} />
        </strong>
        {rest}
      </h3>
      {sub ? <p className="lead-s">{sub}</p> : null}
      {children}
    </div>
  );
}

export interface Strand {
  key: string;
  count: number | string | null;
  word: string;
  label: string;
  tone: LeadTone;
  weight?: number;
  title?: string;
  open?: boolean;
  go: ((from: HTMLElement) => void) | null;
}

function cap(tone: LeadTone, x: number, y: number) {
  switch (tone) {
    case "blocked":
      return <path d={`M${x} ${y - 7}v14`} />;
    case "waiting":
      return <path d={`M${x - 2} ${y - 6}v12m6 0v-12`} />;
    case "moving":
      return <path d={`M${x - 5} ${y - 5}l6 5-6 5`} />;
    case "done":
      return <path d={`M${x - 6} ${y}l4 4 7-8`} />;
    case "stalled":
      return <path d={`M${x - 2} ${y - 6}v6m0 6v.1`} />;
    default:
      return <circle cx={x} cy={y} r="4" />;
  }
}

interface Shape {
  width: number;
  height: number;
  mids: number[];
}

export function thickness(weights: readonly number[]): number[] {
  const top = Math.max(1, ...weights);
  return weights.map((w) => 2.5 + 5.5 * Math.sqrt(Math.max(0, w) / top));
}

export function Strands({ rows, label, className = "", itemClass = "" }: { rows: readonly Strand[]; label: string; className?: string; itemClass?: string }) {
  const root = useRef<HTMLUListElement>(null);
  const [shape, setShape] = useState<Shape | null>(null);
  const prefix = useId();
  const sig = rows.map((r) => r.key).join("\n");
  useLayoutEffect(() => {
    const el = root.current;
    if (!el) return;
    const measure = () => {
      const box = el.getBoundingClientRect();
      const items = [...el.querySelectorAll<HTMLElement>(".strand")];
      const left = items[0]?.getBoundingClientRect().left;
      if (!box.height || left === undefined) return;
      const next: Shape = {
        width: Math.round(left - box.left),
        height: Math.round(box.height),
        mids: items.map((i) => {
          const r = i.getBoundingClientRect();
          return Math.round((r.top + r.height / 2 - box.top) * 2) / 2;
        }),
      };
      setShape((old) => (JSON.stringify(old) === JSON.stringify(next) ? old : next));
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    for (const item of el.querySelectorAll(".strand")) watch.observe(item);
    return () => watch.disconnect();
  }, [sig]);

  const widths = thickness(rows.map((r) => (typeof r.weight === "number" ? r.weight : typeof r.count === "number" ? r.count : 1)));
  const total = widths.reduce((a, b) => a + b + 2, 0);
  let run = 0;
  const lines =
    shape && shape.width > 24 && shape.mids.length === rows.length
      ? rows.map((r, i) => {
          const w = widths[i]!;
          const y = shape.height / 2 - total / 2 + run + w / 2;
          run += w + 2;
          const end = shape.mids[i]!;
          const x = shape.width - 16;
          return { r, w, end, x, d: `M2 ${y} C${x * 0.45} ${y} ${x * 0.5} ${end} ${x - 6} ${end}` };
        })
      : [];
  return (
    <ul ref={root} className={`strands ${className}`.trim()} aria-label={label}>
      {lines.length && shape ? (
        <li className="strand-art" aria-hidden="true">
          <svg viewBox={`0 0 ${shape.width} ${shape.height}`} width={shape.width} height={shape.height} focusable="false">
            <defs>
              {lines.map(({ r, x }, i) => (
                <linearGradient key={r.key} id={`${prefix}-${i}`} data-state={r.tone} x1="0" x2={x} y1="0" y2="0" gradientUnits="userSpaceOnUse">
                  <stop stopColor="var(--tone)" stopOpacity=".14" />
                  <stop offset=".9" stopColor="var(--tone)" />
                </linearGradient>
              ))}
            </defs>
            {lines.map(({ r, w, end, x, d }, i) => (
              <g key={r.key} data-state={r.tone}>
                <path className="strand-line" d={d} strokeWidth={w} stroke={`url(#${prefix}-${i})`} />
                {cap(r.tone, x + 4, end)}
              </g>
            ))}
          </svg>
        </li>
      ) : null}
      {rows.map((r) => {
        const body = (
          <>
            <span className="strand-n" aria-hidden={r.count === null || undefined}>
              {r.count === null ? "–" : <Tick n={r.count} />}
            </span>
            <span className="strand-w" aria-hidden={r.count === null || undefined}>{` ${r.word}`}</span>
            {r.count === null ? <span className="sr">{`${r.word}: unknown`}</span> : null}
          </>
        );
        return (
          <li key={r.key} className={`strand ${itemClass}`.trim()} data-state={r.tone} data-strand={r.key}>
            {r.go ? (
              <button type="button" className="strand-b" aria-label={r.label} aria-expanded={r.open} title={r.title} onClick={(e) => r.go?.(e.currentTarget)}>
                {body}
                <Icon name="chevron" small />
              </button>
            ) : (
              <span className="strand-b" title={r.title}>
                {body}
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}
