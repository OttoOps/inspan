import { useId, useLayoutEffect, useRef, useState } from "react";
import { STATUS_LABEL, type glancePortfolio, type GlanceState } from "./glance";
import { Icon } from "../layout/icons";

type Bands = ReturnType<typeof glancePortfolio>["statuses"];
interface Layout {
  width: number;
  height: number;
  bands: { top: number; height: number; rows: Record<string, number> }[];
}

interface StreamProps {
  bands: Bands;
  selected: GlanceState | null;
  onSelect: (state: GlanceState) => void;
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

function Drawing({ bands, selected, onSelect, layout, prefix }: StreamProps & { layout: Layout; prefix: string }) {
  const { width, height } = layout;
  const total = bands.reduce((n, b) => n + b.count, 0);
  const individual = total <= 16 && bands.every((band, i) => {
    const h = layout.bands[i]?.height ?? 0;
    return band.count <= 1 || h >= band.count * 5 + 8;
  });
  const paths = bands.flatMap(({ state, items, count }, i) => {
    const box = layout.bands[i];
    if (!box || !count) return [];
    const rows = items.filter(s => !s.gone);
    const aligned = individual && rows.every(s => box.rows[s.key] !== undefined);
    if (aligned) rows.sort((a, b) => box.rows[a.key]! - box.rows[b.key]!);
    const lines = individual ? rows : rows.slice(0, 1);
    const step = Math.min(11, (box.height - 10) / lines.length);
    const spread = (lines.length - 1) * step / 2;
    const center = box.top + Math.min(20 + spread, box.height / 2);
    return lines.map(({ key, x }, j) => {
      const end = aligned ? box.rows[key]! : center + j * step - spread;
      const separate = aligned || state === "moving" || state === "done";
      return {
        state, key, end, center: separate ? end : center,
        marker: separate || j === 0, radius: separate ? 6 : spread + 6,
        weight: individual ? 3.6 : Math.min(10, 3 + Math.sqrt(count)),
        active: individual ? x.motion : rows.some(s => s.x.motion),
      };
    });
  });
  const gap = Math.min(10, height * .54 / Math.max(1, paths.length - 1));
  const x = width - 10;
  const routes = paths.map((line, i) => {
    const y = height / 2 + (i - (paths.length - 1) / 2) * gap;
    const tip = x - (line.state === "moving" ? 0 : line.state === "blocked" ? 5 : 8);
    return { ...line, d: `M3 ${y} C${width*.43} ${y} ${width*.47} ${line.end} ${tip} ${line.end}` };
  });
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
      {routes.map(({ state, key, d }) => (
        <path key={key} className="pg-zone" d={d} data-state={state} stroke="transparent" strokeOpacity="0" strokeWidth="18" onClick={() => onSelect(state)} />
      ))}
      {routes.map(({ state, key, d, center, radius, marker, weight, active }) => (
        <g key={key} data-state={state} data-dim={selected && selected !== state ? "" : undefined} onClick={() => onSelect(state)}>
          <path className="pg-route" d={d} strokeWidth={weight} stroke={`url(#${prefix}-${state})`} />
          {active && state !== "moving" ? <path d={d} pathLength="100" className="pg-current" /> : null}
          {active ? <path d={d} pathLength="100" className="pg-pulse" /> : null}
          {marker ? endpoint(state, x, center, radius) : null}
        </g>
      ))}
    </svg>
  );
}

export function GlanceStream(props: StreamProps) {
  const { bands, selected, onSelect } = props;
  const root = useRef<HTMLDivElement>(null);
  const [layout, setLayout] = useState<Layout>();
  const prefix = useId();
  const states = JSON.stringify(bands.map(b => [b.state, b.items.map(s => s.key)]));
  useLayoutEffect(() => {
    const el = root.current;
    if (!el) return;
    const buttons = [...el.querySelectorAll("button")];
    const lanes = [...(el.parentElement?.querySelectorAll<HTMLElement>(".pg-lane") ?? [])];
    const measure = () => {
      const box = el.getBoundingClientRect();
      const left = buttons[0]?.getBoundingClientRect().left;
      if (!box.height || left === undefined || left <= box.left) return;
      const tops = buttons.map(button => button.getBoundingClientRect().top - box.top);
      const bands = tops.map((top, i) => {
        const rows: Record<string, number> = Object.create(null);
        for (const row of lanes[i]?.querySelectorAll<HTMLElement>("[data-work]") ?? []) {
          const name = row.querySelector(".pg-name")?.getBoundingClientRect();
          if (name && row.dataset.work) rows[row.dataset.work] = name.top + name.height / 2 - box.top;
        }
        return { top, height: (tops[i+1] ?? box.height) - top, rows };
      });
      const next = { width: Math.max(1, left - box.left - 10), height: box.height, bands };
      setLayout(was => JSON.stringify(was) === JSON.stringify(next) ? was : next);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    for (const lane of lanes) {
      watch.observe(lane);
      for (const row of lane.children) watch.observe(row);
    }
    for (const button of buttons) watch.observe(button);
    return () => watch.disconnect();
  }, [states, selected]);
  return (
    <div className="pg-summary" ref={root} role="group" aria-label="Filter by initiative status">
      {layout && bands.length ? <Drawing {...props} layout={layout} prefix={prefix} onSelect={state => {
        root.current?.querySelector<HTMLButtonElement>(`button[data-state="${state}"]`)?.focus({ preventScroll: true });
        onSelect(state);
      }} /> : null}
      {bands.map(({ state, count }, i) => (
        <button key={state} type="button" data-state={state} aria-pressed={state === selected} aria-disabled={!count || undefined}
          style={{ gridRow: i * 2 + 1 }} onClick={() => { if (count) onSelect(state); }}>
          <Icon name="chevron" small />
          <span>{count} {state === "needs" && count === 1 ? "needs you" : STATUS_LABEL[state]}</span>
        </button>
      ))}
    </div>
  );
}
