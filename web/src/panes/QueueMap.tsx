import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { FlowView } from "../api/generated/FlowView";
import { useFilterController } from "../filter/FilterProvider";
import { useGlide } from "../layout/glide";
import { AskLink, useAskJump } from "./AskLink";
import { AGE_TICK_MS, useNow } from "./hooks";
import { useInspector } from "./inspect";
import { Mark } from "./Mark";
import { usePaneMemory } from "./memory";
import { decisionOf, isFail, isMergeGate, parseAsk, refKey, tilePr } from "./needs";
import { boardPrUrl } from "./NeedsYou";
import { useNodeTarget } from "./nodeTarget";
import type { Lead } from "./queueLead";
import { firstSlot, MAP_FOCUS, occupants, releases, type Occupant } from "./queueMap";
import { QueuePath } from "./QueuePath";
import { useDispatch } from "./useDispatch";
import "./queueMap.css";

type Slots = NonNullable<Lead["slots"]>;
const FAN_LIMIT = 12;

function SlotFan({ rows, chosen, select }: { rows: Occupant[]; chosen: Occupant; select: (id: string) => void }) {
  const bar = useRef<HTMLDivElement>(null);
  const [held, hold] = useState<string[] | null>(null);
  const live = new Map(rows.map(row => [row.key, row]));
  const order = held ?? [...live.keys()];
  useGlide({ root: bar, rows: ".qm-cell", cue: ".mark", paused: !!held, signature: JSON.stringify(order.map(id => [id, live.get(id)?.word])) });
  useLayoutEffect(() => {
    const item = bar.current?.querySelector<HTMLElement>('[aria-pressed="true"]');
    const list = item?.parentElement;
    if (!item || !list || list.scrollHeight <= list.clientHeight || list.matches(":hover, :focus-within")) return;
    const above = item.offsetTop - list.scrollTop;
    if (above < 0 || above + item.offsetHeight > list.clientHeight) list.scrollTop = item.offsetTop - (list.clientHeight - item.offsetHeight) / 2;
  }, [chosen.key, rows.length]);
  return (
    <div className={`qm-fan s-${chosen.state}`} ref={bar}
      onPointerEnter={e => { if (e.pointerType === "mouse") hold(order); }} onPointerLeave={() => hold(null)}>
      <div role="group" aria-label="Tickets occupying flow slots" className="qm-cells">
        {order.map(id => {
          const r = live.get(id);
          if (!r) return <span className="qm-cell" key={id} aria-hidden="true" />;
          const split = r.label.lastIndexOf("#");
          return (
            <button type="button" key={r.key} className={`qm-cell s-${r.state}`} aria-pressed={chosen === r}
              data-key={r.key} aria-label={`Show ${r.id}, ${r.word}, ${r.title}`} onClick={() => select(r.key)}>
              <Mark state={r.state} word={r.word} mins={r.mins} />
              <span className="qm-label"><span>{split < 0 ? r.label : r.label.slice(0, split)}</span>{split < 0 ? "" : r.label.slice(split)}</span>
            </button>
          );
        })}
      </div>
      {order.length <= FAN_LIMIT ? (
        <div className="qm-paths" aria-hidden="true">
          <svg viewBox="0 0 160 300" preserveAspectRatio="none">
            {order.map((id, i) => {
              const r = live.get(id);
              if (!r) return null;
              const y = (i + .5) * 300 / order.length;
              return <path key={r.key} d={`M0,${y} C82,${y} 80,150 158,150`} className={`s-${r.state}`} data-active={chosen === r || undefined} vectorEffect="non-scaling-stroke" pathLength="1" />;
            })}
          </svg>
        </div>
      ) : null}
    </div>
  );
}

function Budget({ slots, rows }: { slots: Slots; rows: readonly Occupant[] }) {
  const { used, limit, free, mode, label } = slots;
  const launch = mode === "off" ? "Launch off" : mode === "auto" ? "Auto launch" : "Ask first";
  return (
    <div className="ql-budget meta" title={label}>
      <span className="qm-heading">Flow slots</span>
      <span className="qm-launch">{launch}</span>
      <span className="ql-used num" data-full={used >= limit || undefined}>
        <b>{used}/{limit}</b> {limit > 0 && used === limit ? "full" : "used"}
      </span>
      {limit > 0 && limit <= 48 && used <= limit ? (
        <span className="ql-slots" aria-hidden="true">
          {Array.from({ length: limit }, (_, i) => <span key={i} data-busy={i < used || undefined} className={i < used && rows[i] ? `s-${rows[i].state}` : undefined} />)}
        </span>
      ) : null}
      {used > limit ? <b>{used - limit} over</b> : null}
      {free < Math.max(0, limit - used) ? <b>{free} free</b> : null}
    </div>
  );
}

export function QueueMap({ v, slots, full }: { v: FlowView; slots: Slots; full: boolean }) {
  const view = useDispatch(useNow(AGE_TICK_MS));
  const { inspect, current } = useInspector();
  const targetOf = useNodeTarget();
  const ctl = useFilterController();
  const jump = useAskJump(ctl?.announce);
  const [focus, setFocus] = usePaneMemory<string | null>(MAP_FOCUS, null);
  const rows = useMemo(() => view && view.fx.view === v ? occupants(view, v) : [], [view, v]);
  const map = useMemo(() => releases(v), [v]);
  const selected = current?.kind === "ticket"
    ? rows.find(r => r.thread === current.key)?.key ?? view?.fx.byThread.get(current.key)?.id
    : current?.kind === "issue" ? map.nodes.get(refKey(current.key))?.id : null;
  useEffect(() => {
    if (selected) setFocus(selected);
  }, [selected, setFocus]);
  const picked = rows.find(r => r.key === focus) ?? rows.find(r => refKey(r.id) === refKey(focus));
  const trace = map.nodes.get(refKey(picked?.id ?? focus));
  const { best } = map;
  const chosen = picked ?? rows.find(r => refKey(r.id) === refKey(best?.id)) ?? firstSlot(rows);
  const card = chosen?.card;
  const pill = card ? tilePr(card) : null;
  const decision = view && card && isMergeGate(card)
    ? decisionOf(card, pill, view.board.tree, pill?.tok && !pill.url ? boardPrUrl(view.board, { ...pill, tok: pill.tok }) : null)
    : null;
  const ask = card && (isFail(card) || card.kind === "question")
    ? parseAsk({ ...card, text: card.text.split(/\r?\n\s*\r?\n/, 1)[0] ?? "" })
    : null;
  const detail = ask && [card?.cause || ask.detail, card?.ask || ask.ask].filter(Boolean).join(" ");
  const node = map.nodes.get(refKey(chosen?.id));
  const target = chosen?.thread ? { kind: "ticket", key: chosen.thread, worker: null } as const : node ? targetOf(node) : null;
  const root = trace && (trace !== node || map.up.has(refKey(trace.id)) || map.down.has(refKey(trace.id))) ? trace : best;
  return (
    <>
      <div className="qm" data-focus={picked ? "" : undefined}>
        {chosen ? <SlotFan rows={rows} chosen={chosen} select={setFocus} /> : null}
        <div className="qm-hub">
          <Budget slots={slots} rows={rows} />
          {chosen ? (
            <div className="qm-info" data-key={`decision:${chosen.key}`}>
              <div className="qm-text" key={chosen.key}>
                <div className="qm-sig"><Mark state={chosen.state} word={chosen.word} mins={chosen.mins} /> <span>{chosen.label}</span></div>
                {target ? <button type="button" className="qm-title" onClick={e => inspect(target, e.currentTarget)}>{chosen.title}</button> : <strong>{chosen.title}</strong>}
                {detail ? <p className="qm-detail">{detail}</p> : null}
                {card ? <AskLink key={card.id} card={card} target={chosen.id} jump={jump} text={decision?.text} /> : null}
              </div>
            </div>
          ) : null}
        </div>
        {full ? <svg viewBox="0 0 100 16" className="qm-out" aria-hidden="true"><path d="M0 8h96m-7-6 7 6-7 6" /></svg> : null}
      </div>
      {root ? <QueuePath map={map} root={root} select={setFocus} pinned={!!trace} inSlot={root === node} /> : null}
    </>
  );
}
