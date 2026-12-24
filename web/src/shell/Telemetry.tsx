import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type RefObject, type FocusEvent, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import type { BoardState } from "../api/generated/BoardState";
import { cramped } from "../filter/cramped";
import { useNeedsYouCount } from "../filter/useNeedsYouCount";
import { Exits, useExit } from "../layout/Exits";
import { Icon } from "../layout/icons";
import { AGE_TICK_MS, useNow } from "../panes/hooks";
import { useInspector } from "../panes/inspect";
import { useAttention } from "../panes/attention";
import { isFail } from "../panes/needs";
import { prRows } from "../panes/prs";
import { capacityRows, executionNote, TICKETS_NOTE } from "../panes/queue";
import { Mark, type MarkState } from "../panes/Mark";
import { activeSlotsOf, cardsByThread, isWatcher, rowState, ticketsOf, type RowState, type Ticket } from "../panes/tickets";
import { useBoard } from "../store/react";
import { isStale } from "../store/store";
import "../layout/lead.css";
import { useOutside, useStripExclusive } from "./popover";
import { QUEUE_HREF, RouteIndicator, useKeepInView } from "./RoutePopover";
import { routeHealth, routingOf, type Routing } from "./routing";
import { connectionView, slotsOf, WAIT_SPOKEN, waitingOf, waitParts, type SlotsView } from "./telemetry";
import type { FlowCapacity } from "../api/generated/FlowCapacity";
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
  return (
    <section className="cap-flow" aria-labelledby="cap-flow-h">
      <h3 className="cap-h" id="cap-flow-h">
        Flow queue
      </h3>
      <dl className="cap-list">
        {capacityRows(v.capacity!, v.launch).map((r) => (
          <Row key={r.key} k={r.key} term={r.term} full={r.full} note={r.note}>
            {r.value}
          </Row>
        ))}
      </dl>
    </section>
  );
}

const CELLS_MAX = 60;

function Cells({ cap, runs }: { cap: number; runs: readonly { tone: MarkState | "used"; n: number }[] }) {
  const used = runs.reduce((n, r) => n + r.n, 0);
  const total = Math.max(cap, used, 1);
  const whole = total > CELLS_MAX;
  const gap = Math.min(0.2, total * 0.006);
  let at = 0;
  const rects = [...runs, { tone: "free" as const, n: total - used }].flatMap(({ tone, n }) => {
    const from = at;
    at += n;
    if (whole) return n ? [<rect key={tone} data-tone={tone} x={from} width={n} height="1" />] : [];
    return Array.from({ length: n }, (_, i) => <rect key={from + i} data-tone={tone} x={from + i + gap / 2} width={1 - gap} height="1" />);
  });
  return (
    <svg className="cap-cells" viewBox={`0 0 ${total} 1`} preserveAspectRatio="none" aria-hidden="true" focusable="false">
      {rects}
    </svg>
  );
}

const SPENT = [
  ["need", "need you"],
  ["fail", "blocked"],
  ["run", "running"],
  ["launch", "launching"],
  ["wait", "waiting"],
  ["idle", "idle"],
] as const;

type Spent = (typeof SPENT)[number][0];

function spentOf(state: RowState): Spent {
  if (state === "blocked" || state === "fail") return "fail";
  return state === "pause" || state === "done" ? "idle" : state;
}

function useSpent(tickets: readonly Ticket[], used: number) {
  const due = useAttention()?.due;
  return useMemo(() => {
    const cards = cardsByThread(due ?? []);
    const by = new Map<Spent, number>();
    let left = used;
    const take = (key: Spent, want: number) => {
      const n = Math.min(left, want);
      left -= n;
      if (n) by.set(key, (by.get(key) ?? 0) + n);
    };
    for (const t of tickets) if (!t.done) take(spentOf(rowState(t, (t.thread && cards.get(t.thread)) || [])), activeSlotsOf(t));
    return { runs: SPENT.flatMap(([tone, word]) => (by.has(tone) ? [{ tone, word, n: by.get(tone)! }] : [])), other: left };
  }, [tickets, due, used]);
}

function Limit({ term, used, cap, free, tag }: { term: string; used: number; cap: number; free: number; tag?: string }) {
  return (
    <div className="cap-limit">
      <p className="cap-line">
        <span>{term}</span>
        <b className="num">{free > 0 ? `${free} free` : "Full"}</b>
      </p>
      <Cells cap={cap} runs={[{ tone: "used", n: used }]} />
      <p className="cap-of num">
        {used} of {cap}
        {tag ? ` · ${tag}` : ""}
      </p>
    </div>
  );
}

function flowLine(c: FlowCapacity, launch: FlowView["launch"]): string {
  if (launch === "off") return "Flow launch is off, so nothing starts by itself.";
  if (c.free <= 0) return `The flow is full${launch === "auto" ? ". The next issue starts" : ". It offers you the next issue"} when ${c.heldBy === "flow" ? "a flow slot" : c.heldBy === "tickets" ? "the ticket cap" : "an execution slot"} frees up.`;
  const n = `${c.free} ${c.free === 1 ? "issue" : "issues"}`;
  return launch === "auto" ? `The flow can start ${n} by itself.` : `The flow can offer you ${n} to start.`;
}

const IN_LINE = 3;
const FLOW_TAG = { ask: "asks first", auto: "auto launch", off: "launch off" } as const;

interface DetailsProps {
  board: BoardState;
  s: SlotsView;
  routing: Routing | null;
  id: string;
  onGo: (e: MouseEvent<HTMLAnchorElement>) => void;
}

function CapacityDetails({ board, s, routing, id, onGo }: DetailsProps) {
  const pop = useRef<HTMLDivElement>(null);
  const exit = useExit(pop);
  useKeepInView(pop);
  const tickets = useMemo(() => ticketsOf(board.tree), [board.tree]);
  const merged = useMemo(() => prRows(tickets, board.cards).filter((r) => r.merged).length, [tickets, board.cards]);
  const watchers = tickets.filter((t) => isWatcher(t) && !t.done).length;
  const spent = useSpent(tickets, s.active.used);
  const waiting = useWaiting(board);
  const w = waitParts(waiting, true);
  const waits = [...(w?.parts.map((p) => `${p.n} on ${WAIT_SPOKEN[p.key]}`) ?? []), ...(waiting.flowUnknown ? ["flow waits unknown"] : [])];
  const execFull = s.full.includes("execution");
  const capFull = s.full.includes("ticket");
  const flow = useBoard((st) => st.flow.data);
  const failed = useBoard((st) => st.flow.error !== null);
  const fv = board.flow && flow?.enabled && flow.capacity ? flow : null;
  const cap = fv?.capacity;
  const room = Math.max(0, s.open.free);
  const line = fv?.queue ?? [];
  const due = useAttention()?.due;
  const stuck = Math.min(waiting.person, (due ?? []).filter(isFail).length);
  const nothing = !waiting.person && !waiting.dep && !waiting.slot && !waiting.flowUnknown;
  return (
    <div className="pop cap-pop" id={id} ref={pop} role="group" aria-label="Capacity details" {...exit}>
      <div className="lead">
        <h2 className="lead-h">{room ? `Room for ${room} more ${room === 1 ? "ticket" : "tickets"}` : "No room for a new issue"}</h2>
        {capFull ? <p className="lead-s">The ticket cap is full, so new launches are refused.</p> : execFull ? <p className="lead-s">Every slot is in use, so the flow starts nothing by itself.</p> : null}
        {cap ? <p className="lead-s">{flowLine(cap, fv.launch)}</p> : null}
        {fv && (failed || fv.stale === true) ? (
          <p className="cap-note" data-part="flow-stale">
            The last flow read, kept after a failed refresh. Flow numbers can be out of date.
          </p>
        ) : null}
      </div>

      <section className="cap-use" aria-label="Who is using the slots">
        <p className="cap-line">
          <span className="num">
            {`${s.open.used} ${s.open.used === 1 ? "issue uses" : "issues use"} ${s.active.used} of ${s.active.cap} slots`}
          </span>
          <b className="num">{execFull ? "Full" : `${s.active.free} free`}</b>
        </p>
        <Cells cap={s.active.cap} runs={spent.other ? [...spent.runs, { tone: "used", n: spent.other }] : spent.runs} />
        <ul className="cap-who">
          {spent.runs.map((r) => (
            <li key={r.tone}>
              <Mark state={r.tone} word={`${r.n} ${r.n === 1 && r.tone === "need" ? "needs you" : r.word}`} />
            </li>
          ))}
          {spent.other ? <li>{spent.other} other</li> : null}
        </ul>
      </section>

      <div className="cap-limits">
        <Limit term="Ticket cap" {...s.open} />
        {cap ? <Limit term="Flow" {...cap.flow} tag={FLOW_TAG[fv.launch ?? "ask"]} /> : null}
      </div>

      <section className="cap-waits" aria-label="What is waiting">
        <div className="cap-line">
          <span>Waiting</span>
          {nothing ? (
            <b>Nothing</b>
          ) : (
            <ul className="cap-who">
              {waiting.person > stuck ? (
                <li>
                  <Mark state="need" word={`${waiting.person - stuck} ${waiting.person - stuck === 1 ? "decision" : "decisions"} for you`} />
                </li>
              ) : null}
              {stuck ? (
                <li>
                  <Mark state="fail" word={`${stuck} ${stuck === 1 ? "blocker" : "blockers"} for you`} />
                </li>
              ) : null}
              {waiting.slot ? (
                <li>
                  <Mark state="launch" word={`${waiting.slot} for a flow slot`} />
                </li>
              ) : null}
              {waiting.dep ? (
                <li>
                  <Mark state="wait" word={`${waiting.dep} on other work`} />
                </li>
              ) : null}
              {waiting.flowUnknown ? <li>Flow queue not loaded</li> : null}
            </ul>
          )}
        </div>
        {line.length ? (
          <ol className="cap-next">
            {line.slice(0, IN_LINE).map((i) => (
              <li key={`${i.repo}#${i.number}`}>
                <span className="cap-next-t">{i.title || i.label}</span>
                {i.title ? <span className="cap-next-l">{i.label}</span> : null}
              </li>
            ))}
          </ol>
        ) : null}
      </section>

      <details className="cap-all">
        <summary>Every count, explained</summary>
        {fv ? <FlowRows v={fv} /> : null}
        <dl className="cap-list">
          <Row term="Execution slots" full={execFull} note={cap ? executionNote(cap) : undefined}>
            {s.active.used} of {s.active.cap} used, {s.active.free} free{execFull ? ". Full" : ""}
          </Row>
          <Row term="Ticket cap" full={capFull} note={cap ? TICKETS_NOTE : undefined}>
            {s.open.used} of {s.open.cap} open tickets, {s.open.free} free{capFull ? ". Full: new launches are refused" : ""}
          </Row>
          <Row term="Workers running">{s.running}</Row>
          {s.maxTickets && !fv ? <Row term="Flow limit">{`${s.maxTickets} flow ${s.maxTickets === 1 ? "slot" : "slots"} at most`}</Row> : null}
          {watchers ? <Row term="Epic watchers">{`${watchers} open, in neither budget`}</Row> : null}
          <Row term="Waiting" k="waiting" note={w?.title.split("\n").join(". ")}>
            {waits.join(" · ") || "Nothing waits"}
          </Row>
          <Row term="Merged">{`${merged} pull ${merged === 1 ? "request" : "requests"} on open tickets`}</Row>
          {routing ? <Row term="Launch pool">{routeHealth(routing)}</Row> : null}
        </dl>
        <p className="why">A ticket takes one execution slot per unpaused worker, at least one. {cap && cap.idleReleaseMinutes > 0 ? "Paused tickets, tickets idle past the limit" : "Paused tickets"} and epic watchers take none.{cap ? "" : " Tickets idle past flow.idleReleaseMinutes take none either, unless that is 0."}</p>
      </details>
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
          <span className="sr">Capacity:</span>{" "}
          <span className="t-running">
            <b className="t-run">{s.running || "No"}</b> {s.running === 1 ? "worker" : "workers"}{" "}
            <span className="t-verb">running</span>
            {" ·"}
          </span>{" "}
          {s.issues} {s.issues === 1 ? "issue" : "issues"} <span className="t-verb">in progress</span>{" "}
          <span className={s.full.length ? "t-room t-full" : "t-room"}>
            {s.full.includes("ticket") ? "· cap full" : s.full.length ? "· slots full"
              : board.flow ? `· ${s.open.free} below ticket cap` : `· room for ${s.open.free}`}
          </span>
        </span>
        <Icon name="chevron" small />
      </button>
      <span id={said} hidden>
        {s.label}
      </span>
      <Exits>{open ? <CapacityDetails key="cap" board={board} s={s} routing={routing} id={id} onGo={go} /> : null}</Exits>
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

const FOLDS = ["words", "route", "wait", "facts", "room"] as const;
const WRAPPED_FOLDS = ["words", "room"] as const;

function useFold(ref: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const group = ref.current;
    const bar = group?.parentElement;
    if (!group || !bar) return;
    let steps: readonly string[] = FOLDS;
    const fold = (n: number, tight = false) => {
      if (n) group.dataset.fold = steps.slice(0, n).join(" ");
      else group.removeAttribute("data-fold");
      bar.toggleAttribute("data-tight", tight);
      return bar.offsetHeight;
    };
    const fit = () => {
      const wraps = getComputedStyle(bar).flexWrap !== "nowrap";
      steps = wraps ? WRAPPED_FOLDS : FOLDS;
      let best = 0;
      let low = fold(0);
      for (let n = 1; n <= steps.length; n += 1) {
        const h = fold(n);
        if (h < low) [best, low] = [n, h];
      }
      if (!wraps && fold(steps.length, true) < low && !cramped(bar)) return;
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
