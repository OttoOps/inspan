import { useMemo, type ReactNode } from "react";
import type { BoardState } from "../api/generated/BoardState";
import { useNeedsYouCount } from "../filter/useNeedsYouCount";
import { AGE_TICK_MS, useNow } from "../panes/hooks";
import { useInspector } from "../panes/inspect";
import { prRows } from "../panes/prs";
import { ticketsOf } from "../panes/tickets";
import { useBoard } from "../store/react";
import { isStale } from "../store/store";
import { QUEUE_HREF, RouteIndicator } from "./RoutePopover";
import { routingOf } from "./routing";
import { connectionView, slotsOf, waitingOf, waitParts } from "./telemetry";

export function SlotsLink({ board }: { board: BoardState }) {
  const s = slotsOf(board);
  return (
    <a className="t-btn t-slots" href={QUEUE_HREF} aria-label={`${s.label}. Open Queue`} title="Open Queue">
      <span className="dot" data-tone={s.full.length ? "warn" : "info"} aria-hidden="true" />
      <span className="num">
        {s.active.used}/{s.active.cap} active<span className="t-long"> ({s.active.free} free)</span> · {s.open.used}/{s.open.cap} open · {s.running}
        <span className="t-long">{s.running === 1 ? " worker" : " workers"}</span> running
      </span>
    </a>
  );
}

function Waiting({ board }: { board: BoardState }) {
  const flow = useBoard((s) => s.flow.data);
  const w = waitParts(waitingOf(board, flow));
  if (!w) return null;
  return (
    <span className="t-item t-wait" role="group" aria-label={w.label} title={w.title}>
      <span aria-hidden="true">
        Waiting:{" "}
        {w.parts.map((p, i) => (
          <span key={p.key}>
            {i ? " · " : ""}
            <b className="num">{p.n}</b> {p.word}
          </span>
        ))}
      </span>
    </span>
  );
}

function Merged({ board }: { board: BoardState }) {
  const merged = useMemo(() => prRows(ticketsOf(board.tree), board.cards).filter((r) => r.merged).length, [board.tree, board.cards]);
  if (!merged) return null;
  return (
    <span className="t-item t-merged">
      <span className="dot" data-tone="ok" aria-hidden="true" />
      <span>
        <b className="num">{merged}</b> merged
      </span>
    </span>
  );
}

function NeedsJump({ onNeedsJump }: { onNeedsJump: () => void }) {
  const inspecting = useInspector().current !== null;
  const n = useNeedsYouCount();
  if (!inspecting || n <= 0) return null;
  return (
    <button type="button" className="t-need" aria-label={`Go to Needs you, ${n} ${n === 1 ? "card" : "cards"}`} onClick={onNeedsJump}>
      Needs you <span className="num">{n}</span>
    </button>
  );
}

export interface TelemetryProps {
  onNeedsJump: () => void;
  children?: ReactNode;
}

export function Telemetry({ onNeedsJump, children }: TelemetryProps) {
  const connection = useBoard((s) => s.connection);
  const board = useBoard((s) => s.board);
  const boardAt = useBoard((s) => s.boardAt);
  const stale = useBoard(isStale);
  const auth = useBoard((s) => s.auth);
  const now = useNow(AGE_TICK_MS);
  const conn = connectionView(connection, board, boardAt, now);
  const live = board && !auth ? board : null;
  const labels = useBoard((s) => s.models.data?.instanceLabels);
  const routing = useMemo(() => routingOf(live?.routing, labels), [live?.routing, labels]);

  return (
    <section className="tele" aria-label="Live status and filters">
      <div className="t-group">
        {live ? <NeedsJump onNeedsJump={onNeedsJump} /> : null}
        <span className="conn" data-tone={conn.tone} title={conn.title}>
          <span className="dot" aria-hidden="true" />
          <span className="conn-short" role="status">
            {conn.short}
          </span>
          {conn.facts !== conn.short ? <span className="conn-facts">{conn.facts}</span> : null}
        </span>
        {stale && !auth ? <span className="stale">Stale</span> : null}
        {live ? <SlotsLink board={live} /> : null}
        {live ? <Waiting board={live} /> : null}
        {live ? <Merged board={live} /> : null}
        {routing ? <RouteIndicator routing={routing} /> : null}
      </div>
      {children ? <div className="t-end">{children}</div> : null}
    </section>
  );
}
