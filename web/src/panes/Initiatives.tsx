import { useMemo, type MouseEvent } from "react";
import type { PaneSummary } from "../layout/registry";
import { useBoard } from "../store/react";
import { AGE_TICK_MS, useNow } from "./hooks";
import { initRows, type InitRow } from "./initiatives";
import { isInspected, useInspector } from "./inspect";
import { Mark } from "./Mark";
import { age } from "./needs";
import { useDispatch } from "./useDispatch";
import "./initiatives.css";

function useInitRows(now: number): InitRow[] | null {
  const view = useDispatch(now);
  return useMemo(() => {
    if (!view) return null;
    const { board, fx, d } = view;
    return initRows(d, { fx, cards: board.cards, stallThresholdMins: board.stallThresholdMins, now });
  }, [view, now]);
}

function slotsText(x: InitRow): string {
  return `${x.slots} ${x.slots === 1 ? "slot" : "slots"}${x.watchers ? " + watcher" : ""}`;
}

function Row({ x, inspected, onInspect }: { x: InitRow; inspected: boolean; onInspect: (id: string, from: HTMLElement) => void }) {
  const { progress: p } = x;
  const prog = p.lead + (p.rest ? ` · ${p.rest}` : "");
  const click = (e: MouseEvent<HTMLTableRowElement>) => {
    const t = e.target as HTMLElement;
    if (e.defaultPrevented || e.button !== 0 || t.closest("a, button")) return;
    const go = e.currentTarget.querySelector<HTMLElement>(".ini-go");
    if (go) onInspect(x.id, go);
  };
  return (
    <tr data-init={x.id} data-mark={x.mark} data-inspected={inspected ? "true" : undefined} onClick={click}>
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
      <td className={`ini-c-att${x.attention.tone ? ` ${x.attention.tone}` : ""}`} title={x.attention.text || undefined}>
        {x.attention.text}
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

export function Initiatives() {
  const now = useNow(AGE_TICK_MS);
  const rows = useInitRows(now);
  const flow = useBoard((s) => (s.board?.flow === true ? s.flow : null));
  const { current, inspect } = useInspector();
  if (!rows) return <p className="pane-note">Loading the board.</p>;
  const v = flow?.data?.enabled ? flow.data : null;
  const fresh = v && (v.stale || flow?.error) ? `GitHub sync ${v.syncedAt ? `${age(v.syncedAt, now)} ago` : "stale"}` : "";
  const onInspect = (id: string, from: HTMLElement) => inspect({ kind: "init", key: id }, from);
  const body = rows.filter((x) => !x.foot);
  const foot = rows.filter((x) => x.foot);
  const row = (x: InitRow) => <Row key={x.id} x={x} inspected={isInspected(current, { kind: "init", key: x.id })} onInspect={onInspect} />;
  return (
    <div className="ini-pane">
      {fresh ? (
        <p className="ini-fresh" title={v?.syncedAt ? `Last GitHub sync ${v.syncedAt}. Live ticket state is current.` : undefined}>
          {fresh}
        </p>
      ) : null}
      {rows.length === 0 ? (
        <p className="pane-note ini-empty">No active initiatives</p>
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
  const rows = useInitRows(now);
  return useMemo(() => {
    if (!rows) return { count: null, text: "Loading", urgency: null };
    const active = rows.filter((x) => !x.foot);
    const blocked = active.filter((x) => x.mark === "fail").length;
    const needing = active.filter((x) => x.mark === "fail" || x.mark === "need").length;
    if (!active.length) return { count: 0, text: "None active", urgency: null };
    if (needing) return { count: active.length, text: `${needing} ${needing === 1 ? "needs you" : "need you"}`, urgency: blocked ? "blocker" : "gate" };
    const stalled = active.filter((x) => x.mark === "pause").length;
    return { count: active.length, text: stalled ? `${active.length} active · ${stalled} stalled` : `${active.length} active`, urgency: null };
  }, [rows]);
}
