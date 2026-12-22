import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type RefObject, type FocusEvent, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import type { BoardState } from "../api/generated/BoardState";
import { cramped } from "../filter/cramped";
import { useNeedsYouCount } from "../filter/useNeedsYouCount";
import { Icon } from "../layout/icons";
import { AGE_TICK_MS, useNow } from "../panes/hooks";
import { useInspector } from "../panes/inspect";
import { useAttention } from "../panes/attention";
import { prRows } from "../panes/prs";
import { CAP_NOTE, capacityRows } from "../panes/queue";
import { isWatcher, ticketsOf } from "../panes/tickets";
import { useBoard } from "../store/react";
import { isStale } from "../store/store";
import { useOutside, useStripExclusive } from "./popover";
import { QUEUE_HREF, RouteIndicator, useKeepInView } from "./RoutePopover";
import { routeHealth, routingOf, type Routing } from "./routing";
import { connectionView, slotsOf, WAIT_SPOKEN, waitingOf, waitParts, type SlotsView } from "./telemetry";
import type { FlowView } from "../api/generated/FlowView";

function useWaiting(board: BoardState) {
  const flow = useBoard((s) => s.flow.data);
  const a = useAttention();
  return waitingOf(board, flow, a ? a.snoozed.length + a.pending.length : 0);
}

function Row({ term, full, children, note, k }: { term: string; full?: boolean; children: ReactNode; note?: string; k?: string }) {
  return (
    <div className="cap-row" data-full={full ? "" : undefined} data-cap={k}>
      <dt>{term}</dt>
      <dd>{children}</dd>
      {note ? <dd className="cap-note">{note}</dd> : null}
    </div>
  );
}

function FlowRows({ v }: { v: FlowView }) {
  const stale = useBoard((st) => st.flow.error !== null) || v.stale === true;
  const rows = capacityRows(v.capacity!, v.launch);
  return (
    <section className="cap-flow" aria-labelledby="cap-flow-h">
      <h3 className="cap-h" id="cap-flow-h">
        Flow queue
      </h3>
      {stale ? (
        <p className="cap-note" data-part="flow-stale">
          The last flow read, kept after a failed refresh. Its numbers can differ from the board counts below until the next read.
        </p>
      ) : null}
      <dl className="cap-list">
        {rows.map((r) => (
          <Row key={r.key} k={r.key} term={r.term} full={r.full} note={r.note}>
            {r.value}
          </Row>
        ))}
      </dl>
    </section>
  );
}

interface DetailsProps {
  board: BoardState;
  s: SlotsView;
  routing: Routing | null;
  id: string;
  onGo: (e: MouseEvent<HTMLAnchorElement>) => void;
}

function CapacityDetails({ board, s, routing, id, onGo }: DetailsProps) {
  const pop = useRef<HTMLDivElement>(null);
  useKeepInView(pop);
  const tickets = useMemo(() => ticketsOf(board.tree), [board.tree]);
  const merged = useMemo(() => prRows(tickets, board.cards).filter((r) => r.merged).length, [tickets, board.cards]);
  const watchers = tickets.filter((t) => isWatcher(t) && !t.done).length;
  const waiting = useWaiting(board);
  const w = waitParts(waiting, true);
  const waits = [...(w?.parts.map((p) => `${p.n} on ${WAIT_SPOKEN[p.key]}`) ?? []), ...(waiting.flowUnknown ? ["flow waits unknown"] : [])];
  const execFull = s.full.includes("execution");
  const capFull = s.full.includes("ticket");
  const flow = useBoard((st) => st.flow.data);
  const fv = board.flow && flow?.enabled && flow.capacity ? flow : null;
  return (
    <div className="pop cap-pop" id={id} ref={pop} role="group" aria-label="Capacity details">
      {fv ? <FlowRows v={fv} /> : null}
      <dl className="cap-list">
        <Row term="Execution slots" full={execFull} note={fv ? CAP_NOTE.execution : undefined}>
          {s.active.used} of {s.active.cap} used, {s.active.free} free{execFull ? ". Full" : ""}
        </Row>
        <Row term="Ticket cap" full={capFull} note={fv ? CAP_NOTE.tickets : undefined}>
          {s.open.used} of {s.open.cap} open tickets, {s.open.free} free{capFull ? ". Full: new launches are refused" : ""}
        </Row>
        <Row term="Workers running">{s.running}</Row>
        {s.maxTickets && !fv ? <Row term="Flow limit">{`${s.maxTickets} unpaused flow ${s.maxTickets === 1 ? "ticket" : "tickets"} at most`}</Row> : null}
        {watchers ? <Row term="Epic watchers">{`${watchers} open, in neither budget`}</Row> : null}
        <Row term="Waiting" k="waiting" note={w?.title.split("\n").join(". ")}>
          {waits.join(" · ") || "Nothing waits"}
        </Row>
        <Row term="Merged">{`${merged} pull ${merged === 1 ? "request" : "requests"} on open tickets`}</Row>
        {routing ? <Row term="Launch pool">{routeHealth(routing)}</Row> : null}
      </dl>
      <p className="why">A ticket takes one execution slot per unpaused worker, at least one. Paused tickets and epic watchers take none.</p>
      <a className="pop-link" href={QUEUE_HREF} onClick={onGo}>
        Open Queue
      </a>
    </div>
  );
}

export function Capacity({ board, routing, onQueue }: { board: BoardState; routing: Routing | null; onQueue?: () => boolean }) {
  const s = slotsOf(board);
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLSpanElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const id = useId();
  const said = useId();
  const execFull = s.full.includes("execution");
  const capFull = s.full.includes("ticket");

  const close = useCallback((focus: boolean) => {
    setOpen(false);
    if (focus) btn.current?.focus();
  }, []);

  useOutside(open, wrap, () => close(false));
  useStripExclusive(open, () => close(!!wrap.current?.contains(document.activeElement)));

  useEffect(() => {
    if (!open) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      close(document.activeElement === document.body || document.activeElement === null);
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [open, close]);

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || !open) return;
    e.preventDefault();
    e.stopPropagation();
    close(true);
  };

  const go = (e: MouseEvent<HTMLAnchorElement>) => {
    if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    if (!onQueue) return close(false);
    e.preventDefault();
    close(!onQueue());
  };

  const onBlur = (e: FocusEvent) => {
    if (e.relatedTarget instanceof Node && !wrap.current?.contains(e.relatedTarget)) setOpen(false);
  };

  return (
    <span className="cap" ref={wrap} data-open={open ? "" : undefined} onKeyDown={onKeyDown} onBlur={onBlur}>
      <button
        ref={btn}
        type="button"
        className="t-btn t-slots"
        aria-describedby={said}
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={() => setOpen(!open)}
      >
        <span className="dot" data-tone={s.full.length ? "warn" : "info"} data-idle={s.running ? undefined : ""} aria-hidden="true" />
        <span className="num">
          <span className="sr">Capacity:</span> {s.active.used}/{s.active.cap} <span className="t-long">execution</span> slots
          {execFull ? " full" : ""}{" "}
          <span className="t-running">
            · <b className="t-run">{s.running}</b> <span className="t-long">{s.running === 1 ? "worker" : "workers"}</span> running
          </span>
          {capFull ? (
            <>
              {" "}
              <span className="t-full">· <span className="t-long">ticket</span> cap full</span>
            </>
          ) : null}
        </span>
        <Icon name="chevron" small />
      </button>
      <span id={said} hidden>
        {s.label}
      </span>
      {open ? <CapacityDetails board={board} s={s} routing={routing} id={id} onGo={go} /> : null}
    </span>
  );
}

function Waiting({ board }: { board: BoardState }) {
  const w = waitParts(useWaiting(board));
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

const FOLDS = ["words", "route", "wait", "facts", "full"] as const;

function useFold(ref: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const group = ref.current;
    const bar = group?.parentElement;
    if (!group || !bar) return;
    const fold = (n: number, tight = false) => {
      if (n) group.dataset.fold = FOLDS.slice(0, n).join(" ");
      else group.removeAttribute("data-fold");
      bar.toggleAttribute("data-tight", tight);
      return bar.offsetHeight;
    };
    const fit = () => {
      if (getComputedStyle(bar).flexWrap !== "nowrap") return void fold(0);
      let best = 0;
      let low = fold(0);
      for (let n = 1; n <= FOLDS.length; n += 1) {
        const h = fold(n);
        if (h < low) [best, low] = [n, h];
      }
      if (fold(FOLDS.length, true) < low && !cramped(bar)) return;
      fold(best);
    };
    fit();
    const mutations = new MutationObserver(fit);
    mutations.observe(bar, { childList: true, subtree: true, characterData: true });
    let frame = 0;
    const sizes = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(fit);
    });
    sizes.observe(bar);
    return () => {
      mutations.disconnect();
      sizes.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [ref]);
}

export interface TelemetryProps {
  onNeedsJump: () => void;
  onQueue?: () => boolean;
  children?: ReactNode;
}

export function Telemetry({ onNeedsJump, onQueue, children }: TelemetryProps) {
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
  const group = useRef<HTMLDivElement>(null);
  useFold(group);

  return (
    <section className="tele" aria-label="Live status and filters">
      <div className="t-group" ref={group}>
        {live ? <NeedsJump onNeedsJump={onNeedsJump} /> : null}
        <span className="conn" data-tone={conn.tone} title={conn.title}>
          <span className="dot" aria-hidden="true" />
          <span className="conn-short" role="status">
            {conn.short}
          </span>
          {conn.facts !== conn.short ? <span className="conn-facts">{conn.facts}</span> : null}
        </span>
        {stale && !auth ? <span className="stale">Stale</span> : null}
        {live ? <Capacity board={live} routing={routing} onQueue={onQueue} /> : null}
        {live ? <Waiting board={live} /> : null}
        {routing ? <RouteIndicator routing={routing} /> : null}
      </div>
      {children ? <div className="t-end">{children}</div> : null}
    </section>
  );
}
