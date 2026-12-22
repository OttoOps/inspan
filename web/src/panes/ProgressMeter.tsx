import type { InitRow } from "./initiatives";
import "./initiatives.css";

export function ProgressMeter({ x, expanded = false }: { x: InitRow; expanded?: boolean }) {
  const p = x.progress;
  const done = /^(\d+\/\d+) done$/.exec(p.lead);
  return (
    <span className="ini-prog" title={p.rest ? `${p.lead} · ${p.rest}` : undefined}>
      {x.total ? (
        <span className="ini-bar" aria-hidden="true">
          <span className="g-done" style={{ transform: `scaleX(${x.done / x.total})` }} />
        </span>
      ) : null}
      <span className="ini-txt num">
        <b>{done ? done[1] : p.lead}{done ? <span className="ini-done"> done</span> : null}</b>
        {p.rest ? <span className={expanded ? "ini-rest" : "ini-rest sr"}>{` · ${p.rest}`}</span> : null}
      </span>
    </span>
  );
}
