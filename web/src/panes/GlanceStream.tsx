import { useId, useLayoutEffect, useRef, useState, type MouseEvent } from "react";
import { STATUS_LABEL, type glancePortfolio, type GlanceState } from "./glance";
import { Icon } from "../layout/icons";

type Bands = ReturnType<typeof glancePortfolio>["statuses"];
interface Layout {
  width: number;
  height: number;
  bands: { top: number; height: number }[];
}

interface StreamProps {
  bands: Bands;
  selected: GlanceState | null;
  onSelect: (state: GlanceState, event: MouseEvent<HTMLButtonElement>) => void;
}

function endpoint(state: GlanceState, x: number, y: number, r: number) {
  switch (state) {
    case "blocked": return <path d={`M${x} ${y-r}v${2*r}`} />;
    case "waiting": return <path d={`M${x-2} ${y-r}v${2*r}m7 0v${-2*r}`} />;
    case "moving": return <path d={`M${x-6} ${y-6}l7 6-7 6`} />;
    case "done": return <path d={`M${x-6} ${y}l4 4 8-9`} />;
    case "needs": return <circle cx={x} cy={y} r="5" />;
    case "stalled": return <path d={`M${x-3} ${y-6}v6m0 6v.1`} />;
  }
}

function Drawing({ bands, selected, layout, prefix }: StreamProps & { layout: Layout; prefix: string }) {
  const { width, height } = layout;
  const total = bands.reduce((n, b) => n + b.count, 0);
  const individual = total <= 16;
  const paths = bands.flatMap(({ state, items, count }, i) => {
    const box = layout.bands[i];
    if (!box || !count) return [];
    const rows = items.filter(s => !s.gone);
    const lines = individual ? rows : rows.slice(0, 1);
    const step = Math.min(11, (box.height - 12) / lines.length);
    const center = box.top + box.height / 2;
    return lines.map(({ key, x }, j) => ({
      state, key, center, end: center + (j - (lines.length - 1) / 2) * step,
      size: (lines.length - 1) * step / 2,
      active: individual ? x.motion : rows.some(s => s.x.motion),
    }));
  });
  const gap = Math.min(10, height * .54 / Math.max(1, paths.length - 1));
  const x = width - 10;
  return (
    <svg className="pg-flow" viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" aria-hidden="true">
      <defs>
        {bands.map(({ state }) => (
          <linearGradient id={`${prefix}-${state}`} key={state} data-state={state} x1="0" x2={x} y1="0" y2="0" gradientUnits="userSpaceOnUse">
            <stop stopColor="var(--tone)" stopOpacity=".17" />
            <stop offset=".85" stopColor="var(--tone)" />
          </linearGradient>
        ))}
      </defs>
      {paths.map(({ state, key, end, center, size, active }, i) => {
        const y = height / 2 + (i - (paths.length - 1) / 2) * gap;
        const arrow = state === "moving" || state === "done";
        const tip = x - (state === "moving" ? 0 : state === "blocked" ? 5 : 8);
        const d = `M3 ${y} C${width*.43} ${y} ${width*.47} ${end} ${tip} ${end}`;
        return (
          <g key={key} data-state={state} data-dim={selected && selected !== state ? "" : undefined}>
            <path className="pg-route" d={d} stroke={`url(#${prefix}-${state})`} />
            {active ? <path d={d} pathLength="100" className="pg-pulse" /> : null}
            {arrow || paths[i-1]?.state !== state ? endpoint(state, x, arrow ? end : center, size + 6) : null}
          </g>
        );
      })}
    </svg>
  );
}

export function GlanceStream(props: StreamProps) {
  const { bands, selected, onSelect } = props;
  const root = useRef<HTMLDivElement>(null);
  const [layout, setLayout] = useState<Layout>();
  const prefix = useId();
  const states = bands.map(b => b.state).join(" ");
  const many = bands.reduce((n, band) => n + band.count, 0) > 16;
  useLayoutEffect(() => {
    const el = root.current;
    if (!el) return;
    const buttons = [...el.querySelectorAll("button")];
    const measure = () => {
      const box = el.getBoundingClientRect();
      const left = buttons[0]?.getBoundingClientRect().left;
      if (!box.height || left === undefined || left <= box.left) return;
      const tops = buttons.map(button => button.getBoundingClientRect().top - box.top);
      const bands = tops.map((top, i) => ({ top, height: (tops[i+1] ?? box.height) - top }));
      const next = { width: Math.max(1, left - box.left - 10), height: box.height, bands };
      setLayout(was => JSON.stringify(was) === JSON.stringify(next) ? was : next);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    for (const child of el.parentElement?.children ?? []) watch.observe(child);
    for (const button of buttons) watch.observe(button);
    return () => watch.disconnect();
  }, [states, many]);
  return (
    <div className="pg-summary" ref={root} role="group" aria-label="Filter by initiative status">
      {layout && bands.length ? <Drawing {...props} layout={layout} prefix={prefix} /> : null}
      {bands.map(({ state, count }, i) => (
        <button key={state} type="button" data-state={state} aria-pressed={state === selected} aria-disabled={!count || undefined}
          style={{ gridRow: i * 2 + 1 }} onClick={e => { if (count) onSelect(state, e); }}>
          <span className="pg-hit" aria-hidden="true" style={{ height: layout?.bands[i]?.height, width: layout ? layout.width + 10 : 0 }} />
          <span>{count} {state === "needs" && count === 1 ? "needs you" : STATUS_LABEL[state]}</span>
          <Icon name="chevron" small />
        </button>
      ))}
    </div>
  );
}
