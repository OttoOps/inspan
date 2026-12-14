import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type MouseEvent, type RefObject } from "react";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useBoardFilter, type BoardFilter } from "../filter/FilterProvider";
import { FLOW_FORGE } from "../forge";
import { useTraceOnGraph } from "../graph/trace";
import type { PaneSummary } from "../layout/registry";
import { measureFit } from "../layout/stackedDispatch";
import { stamp } from "../shell/time";
import { useBoard, useBoardStore } from "../store/react";
import { AskLink, askWord, useAskJump } from "./AskLink";
import { AGE_TICK_MS, useNow } from "./hooks";
import { initRows, investigations, type InitRow, type Investigation } from "./initiatives";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { Mark } from "./Mark";
import { age, FlowIndex, shortRef } from "./needs";
import { minsText } from "./tickets";
import { useDispatch } from "./useDispatch";
import "./initiatives.css";

interface InitView {
  rows: InitRow[];
  all: InitRow[];
  inv: Investigation[];
  asOf: number | null;
  t3Down: boolean;
  filter: BoardFilter;
}

function useInitRows(now: number): InitView | null {
  const view = useDispatch(now);
  const filter = useBoardFilter();
  const offline = useBoard((s) => (s.connection === "live" ? null : (s.boardAt ?? s.offlineSince ?? now)));
  const flow = useBoard((s) => s.flow.data);
  const graphStale = useBoard((s) => s.flow.error !== null || s.flow.data?.stale === true);
  const graph = useMemo(() => new FlowIndex(flow), [flow]);
  return useMemo(() => {
    if (!view) return null;
    const { board, fx, d } = view;
    const ctx = { fx, cards: board.cards, stallThresholdMins: board.stallThresholdMins, now };
    const all = initRows(d, ctx);
    const read = offline === null ? now : Math.min(now, offline);
    const t3Down = board.service?.t3?.connected === false;
    const inv = investigations(d, { ...ctx, now: read, graph, graphStale, graphGroups: board.flow === true, t3Down });
    const asOf = offline === null ? null : read;
    if (!filter.on) return { rows: all, all, inv, asOf, t3Down, filter };
    const groups = new Map(d.groups.map((g) => [g.id, g]));
    const hit = (id: string) => {
      const g = groups.get(id);
      return !!g && filter.group(g);
    };
    return { rows: all.filter((x) => hit(x.id)), all, inv: inv.filter((x) => hit(x.init)), asOf, t3Down, filter };
  }, [view, now, offline, graph, graphStale, filter]);
}

const SINCE: Record<Investigation["kind"], [string, string]> = {
  silent: ["No progress and no open card for", ""],
  failed: ["Last progress", " ago"],
  stuck: ["Last progress", " ago"],
  gone: ["Last progress", " ago"],
  escalated: ["Idle for", " in total, and the watcher escalated it"],
  blocker: ["Blocker card open for", ""],
  stalled: ["Busy with nothing sent for", ""],
};

const SHAPE: Record<Investigation["kind"], "pause" | "fail" | "alert"> = {
  silent: "pause",
  stalled: "pause",
  failed: "fail",
  stuck: "fail",
  gone: "fail",
  escalated: "alert",
  blocker: "alert",
};

function targetOf(x: Investigation): InspectTarget {
  if (x.thread) return { kind: "ticket", key: x.thread, worker: x.worker, card: x.ask };
  return x.pending ? { kind: "issue", key: x.pending } : { kind: "init", key: x.init };
}

function Investigate({
  items,
  asOf,
  t3Down,
  now,
  current,
  inspect,
}: {
  items: Investigation[];
  asOf: number | null;
  t3Down: boolean;
  now: number;
  current: InspectTarget | null;
  inspect: (t: InspectTarget, from: HTMLElement) => void;
}) {
  const trace = useTraceOnGraph();
  const head = useId();
  if (!items.length && !t3Down) return null;
  return (
    <section className="ini-inv" aria-labelledby={head}>
      <h3 className="ini-inv-hd" id={head}>
        Needs investigation <span className="ini-inv-n num">{items.length}</span>
      </h3>
      {asOf !== null ? <p className="ini-inv-note" data-fit-row={items.length ? undefined : ""}>{`Board offline · times as of ${minsText(Math.floor((now - asOf) / 60000))} ago`}</p> : null}
      {t3Down ? <p className="ini-inv-note" data-fit-row={items.length ? undefined : ""}>T3 is not connected, so thread states may be stale and silence is not judged</p> : null}
      <ul className="ini-inv-list">
        {items.map((x) => {
          const target = targetOf(x);
          const on = isInspected(current, target);
          const dur = x.mins !== null ? minsText(x.mins) : "";
          const why = x.kind === "silent" ? `${x.reason} ${dur}`.trim() : dur ? `${x.reason} · ${dur}` : x.reason;
          const since = dur ? `${SINCE[x.kind][0]} ${dur}${SINCE[x.kind][1]}` : undefined;
          return (
            <li key={x.key} className="ini-inv-row" data-fit-row="" data-inv={x.key} data-kind={x.kind} data-inspected={on ? "true" : undefined}>
              <span className={`ini-inv-why num ${SHAPE[x.kind] === "pause" ? "a-stall" : "a-blk"}`} title={since}>
                <Mark state={SHAPE[x.kind]} word={why} />
              </span>
              <span className="ini-inv-name">{x.name}</span>
              <span className="ini-inv-work">
                <span className="ini-inv-ref">{x.work}</span>
                {x.impact ? <span className="ini-inv-imp"> · {x.impact}</span> : null}
              </span>
              <span className="ini-inv-acts">
                {x.ask ? (
                  <button type="button" className="ini-inv-btn" aria-label={`Open the ask on ${x.work}`} onClick={(e) => inspect({ kind: "card", key: x.ask ?? "" }, e.currentTarget)}>
                    Open ask
                  </button>
                ) : null}
                {x.trace ? (
                  <button type="button" className="ini-inv-btn" aria-label={`Trace ${shortRef(x.trace)} on the dependency graph`} onClick={() => trace(x.trace ?? "")}>
                    Trace
                  </button>
                ) : null}
                <button type="button" className="ini-inv-btn ini-inv-go" aria-label={`Inspect ${x.work} in ${x.name}`} aria-pressed={on} onClick={(e) => inspect(target, e.currentTarget)}>
                  Inspect
                </button>
              </span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function slotsText(x: InitRow): string {
  return `${x.slots} ${x.slots === 1 ? "slot" : "slots"}${x.watchers ? " + watcher" : ""}`;
}

const ASKS_SHOWN = 2;

type Jump = (card: PlacedCard, from: HTMLElement | null) => void;

function Row({ x, inspected, onInspect, jump }: { x: InitRow; inspected: boolean; onInspect: (id: string, from: HTMLElement) => void; jump: Jump }) {
  const { progress: p } = x;
  const filter = useBoardFilter();
  const asks = [...x.asks].sort((a, b) => Number(!filter.card(a.card)) - Number(!filter.card(b.card)));
  const prog = p.lead + (p.rest ? ` · ${p.rest}` : "");
  const click = (e: MouseEvent<HTMLTableRowElement>) => {
    const t = e.target as HTMLElement;
    if (e.defaultPrevented || e.button !== 0 || t.closest("a, button")) return;
    const go = e.currentTarget.querySelector<HTMLElement>(".ini-go");
    if (go) onInspect(x.id, go);
  };
  return (
    <tr data-init={x.id} data-fit-row="" data-mark={x.mark} data-inspected={inspected ? "true" : undefined} onClick={click}>
      <td className="ini-c-name" title={x.name + (x.meta ? ` · ${x.meta}` : "")}>
        <span className="ini-name">{x.name}</span>
        {x.meta ? <span className="ini-meta">{x.meta}</span> : null}
        {x.tag ? <span className="ini-tag">{x.tag}</span> : null}
      </td>
      <td className="ini-c-health">
        <Mark state={x.mark} word={x.word} />
      </td>
      <td className="ini-c-prog" title={prog}>
        <div className="ini-prog">
          {p.sum && p.segs.length ? (
            <span className="ini-bar" aria-hidden="true">
              {p.segs.map(([cls, n]) => (
                <span key={cls} className={cls} data-n={n} style={{ flexGrow: n }} />
              ))}
            </span>
          ) : null}
          <span className="ini-txt num">
            <b>{p.lead}</b>
            {p.rest ? ` · ${p.rest}` : ""}
          </span>
        </div>
      </td>
      <td className="ini-c-open" title={x.keys.join(", ") || undefined}>
        {x.keys.map((k, i) => (
          <span key={`${k}-${i}`} className="ini-key">
            {k}
          </span>
        ))}
      </td>
      <td className="ini-c-slots num" title={slotsText(x)}>
        <b>{x.slots}</b>
        {x.watchers ? <span className="ini-w"> +w</span> : null}
      </td>
      <td className="ini-c-att">
        {asks.slice(0, ASKS_SHOWN).map((a) => (
          <AskLink key={a.card.id} card={a.card} target={a.nth ? `${a.target} (${a.nth})` : a.target} text={`${a.target} ${askWord(a.card)}${a.nth ? ` ${a.nth}` : ""}`} className="ini-ask" jump={jump} />
        ))}
        {x.asks.length > ASKS_SHOWN ? <span className="ini-ask-more num">+{x.asks.length - ASKS_SHOWN} in Needs you</span> : null}
        {x.aside.text ? (
          <span className={`ini-att${x.aside.tone ? ` ${x.aside.tone}` : ""}`} title={x.aside.text}>
            {x.aside.text}
          </span>
        ) : null}
      </td>
      <td className="ini-c-go">
        <button
          type="button"
          className="ini-go"
          aria-label={`Inspect ${x.name}`}
          title={`Inspect ${x.name}`}
          aria-pressed={inspected}
          onClick={(e) => onInspect(x.id, e.currentTarget)}
        >
          ›
        </button>
      </td>
    </tr>
  );
}

function useTightBody(pane: RefObject<HTMLDivElement | null>, ready: boolean) {
  useLayoutEffect(() => {
    const el = pane.current;
    const body = el?.parentElement;
    if (!el || !body || typeof ResizeObserver === "undefined") return;
    const check = () => {
      const m = measureFit(body);
      body.toggleAttribute("data-tight", !!m && m.first > body.clientHeight);
    };
    const watch = new ResizeObserver(check);
    watch.observe(body);
    watch.observe(el);
    return () => {
      watch.disconnect();
      body.removeAttribute("data-tight");
    };
  }, [pane, ready]);
}

export function Initiatives() {
  const now = useNow(AGE_TICK_MS);
  const store = useBoardStore();
  useEffect(() => store.watchFlow(), [store]);
  const shown = useInitRows(now);
  const flow = useBoard((s) => (s.board?.flow === true ? s.flow : null));
  const { current, inspect } = useInspector();
  const [said, setSaid] = useState("");
  const jump = useAskJump(setSaid);
  const pane = useRef<HTMLDivElement>(null);
  useTightBody(pane, !!shown);
  if (!shown) return <p className="pane-note">Loading the board.</p>;
  const { rows, inv, asOf } = shown;
  const v = flow?.data?.enabled ? flow.data : null;
  const fresh = v && (v.stale || flow?.error) ? `${FLOW_FORGE.name} sync ${v.syncedAt ? `${age(v.syncedAt, now)} ago` : "stale"}` : "";
  const onInspect = (id: string, from: HTMLElement) => inspect({ kind: "init", key: id }, from);
  const body = rows.filter((x) => !x.foot);
  const foot = rows.filter((x) => x.foot);
  const row = (x: InitRow) => <Row key={x.id} x={x} inspected={isInspected(current, { kind: "init", key: x.id })} onInspect={onInspect} jump={jump} />;
  return (
    <div ref={pane} className="ini-pane" data-fit="">
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {fresh ? (
        <p className="ini-fresh" title={v?.syncedAt ? `Last ${FLOW_FORGE.name} sync ${stamp(v.syncedAt) ?? v.syncedAt}. Live ticket state is current.` : undefined}>
          {fresh}
        </p>
      ) : null}
      <Investigate items={inv} asOf={asOf} t3Down={shown.t3Down} now={now} current={current} inspect={inspect} />
      {rows.length === 0 ? (
        <p className="pane-note ini-empty" data-fit-row="">{shown.filter.on ? "No initiatives match the filter." : "No active initiatives"}</p>
      ) : (
        <table className="ini-tab" aria-label="Initiatives">
          <thead>
            <tr>
              <th className="ini-c-name" scope="col">
                Initiative
              </th>
              <th className="ini-c-health" scope="col">
                Health
              </th>
              <th className="ini-c-prog" scope="col">
                Progress &amp; live state
              </th>
              <th className="ini-c-open" scope="col">
                Open tickets
              </th>
              <th className="ini-c-slots" scope="col">
                Slots
              </th>
              <th className="ini-c-att" scope="col">
                Attention
              </th>
              <th className="ini-c-go" scope="col">
                <span className="sr">Inspect</span>
              </th>
            </tr>
          </thead>
          <tbody>{body.map(row)}</tbody>
          {foot.length ? <tfoot>{foot.map(row)}</tfoot> : null}
        </table>
      )}
    </div>
  );
}

export function useInitiativesSummary(): PaneSummary {
  const now = useNow(AGE_TICK_MS);
  const shown = useInitRows(now);
  return useMemo(() => {
    if (!shown) return { count: null, text: "Loading", urgency: null };
    const active = shown.rows.filter((x) => !x.foot);
    const total = shown.all.filter((x) => !x.foot).length;
    const count = shown.filter.count(active.length, total);
    const blocked = active.filter((x) => x.mark === "fail").length;
    const needing = active.filter((x) => x.mark === "fail" || x.mark === "need").length;
    const folded = shown.inv.length ? `${shown.inv.length} to investigate` : undefined;
    if (!active.length) return { count, text: total ? "None match" : "None active", urgency: null, folded };
    if (needing) return { count, text: `${needing} ${needing === 1 ? "needs you" : "need you"}`, urgency: blocked ? "blocker" : "gate", folded };
    return { count, text: "", urgency: null, folded };
  }, [shown]);
}
