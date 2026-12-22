import { runningAt, markOf, type IssueRow } from "./issues";
import { Glyph, type MarkState } from "./Mark";
import { minsSince } from "./initiatives";
import { ticketState } from "./tickets";
import "./pips.css";

const ROOM = 9;
const ORDER: readonly MarkState[] = ["need", "fail", "alert", "run", "launch", "pause", "external", "wait", "idle"];

export function Pips({ rows, now }: { rows: readonly IssueRow[]; now: number }) {
  const pips = rows
    .filter((r) => !r.watcher)
    .map((r) => ({ key: r.key, thread: r.t.thread, state: markOf(ticketState(r.t, r.cards), r.cards), mins: minsSince(runningAt(r.t), now) }))
    .sort((a, b) => ORDER.indexOf(a.state) - ORDER.indexOf(b.state));
  const shown = pips.length > ROOM ? pips.slice(0, ROOM - 1) : pips;
  return (
    <span className="pips" aria-hidden="true">
      {shown.map((p) => (
        <span key={p.key} className={`pip s-${p.state}`} data-pip={p.state} data-pip-thread={p.thread}>
          <Glyph state={p.state} mins={p.mins} />
        </span>
      ))}
      {pips.length > shown.length ? <span className="num">+{pips.length - shown.length}</span> : null}
    </span>
  );
}
