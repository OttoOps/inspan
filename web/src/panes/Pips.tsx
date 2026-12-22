import { useBeat } from "../layout/beat";
import { lastAt, markOf, type IssueRow } from "./issues";
import { Glyph, type MarkState } from "./Mark";
import { minsSince } from "./initiatives";
import { ticketState } from "./tickets";
import "./pips.css";

const ROOM = 9;
const ORDER: readonly MarkState[] = ["need", "fail", "alert", "run", "launch", "pause", "external", "wait", "idle"];

function Pip({ state, mins }: { state: MarkState; mins: number | null }) {
  const ref = useBeat<HTMLSpanElement>(state);
  return (
    <span ref={ref} className={`pip s-${state}`} data-pip={state}>
      <Glyph state={state} mins={mins} />
    </span>
  );
}

export function Pips({ rows, now }: { rows: readonly IssueRow[]; now: number }) {
  const pips = rows
    .filter((r) => !r.watcher)
    .map((r) => ({ key: r.key, state: markOf(ticketState(r.t, r.cards), r.cards), mins: minsSince(lastAt(r.t, []).iso, now) }))
    .sort((a, b) => ORDER.indexOf(a.state) - ORDER.indexOf(b.state));
  const shown = pips.length > ROOM ? pips.slice(0, ROOM - 1) : pips;
  return (
    <span className="pips" aria-hidden="true">
      {shown.map((p) => (
        <Pip key={p.key} state={p.state} mins={p.mins} />
      ))}
      {pips.length > shown.length ? <span className="num">+{pips.length - shown.length}</span> : null}
    </span>
  );
}
