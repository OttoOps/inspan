import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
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
import { firstSlot, MAP_FOCUS, occupants, releases, slotBreakdown, type Occupant } from "./queueMap";
import { QueuePath } from "./QueuePath";
import { useDispatch } from "./useDispatch";
import "./queueMap.css";

type Slots = NonNullable<Lead["slots"]>;
const MAX_OPEN_BAYS = 3;

function SlotRack({ rows, chosen, select, limit, free }: { rows: Occupant[]; chosen: Occupant; select: (id: string) => void; limit: number; free: number }) {
  const bar = useRef<HTMLDivElement>(null);
  const [held, hold] = useState<string[] | null>(null);
  const live = new Map(rows.map(row => [row.key, row]));
  const order = held ?? [...live.keys()];
  useGlide({ root: bar, rows: ".qm-cell", cue: ".mark", paused: !!held, signature: JSON.stringify(order.map(id => [id, live.get(id)?.markState, live.get(id)?.shortState])) });
  useLayoutEffect(() => {
    const item = bar.current?.querySelector<HTMLElement>('[aria-pressed="true"]');
    const list = item?.parentElement;
    if (!item || !list || list.scrollHeight <= list.clientHeight || list.matches(":hover, :focus-within")) return;
    const above = item.offsetTop - list.scrollTop;
    if (above < 0 || above + item.offsetHeight > list.clientHeight) list.scrollTop = item.offsetTop - (list.clientHeight - item.offsetHeight) / 2;
  }, [chosen.key, rows.length]);
  const openRoom = limit > 0 && free > 0 ? Math.min(free, Math.max(0, limit - rows.length)) : 0;
  const openShown = Math.min(openRoom, MAX_OPEN_BAYS);
  const openMore = openRoom - openShown;
  return (
    <div className="qm-rack" ref={bar}
      onPointerEnter={e => { if (e.pointerType === "mouse") hold(order); }} onPointerLeave={() => hold(null)}>
      <div role="group" aria-label="Tickets occupying flow slots" className="qm-cells">
        {order.map(id => {
          const r = live.get(id);
          if (!r) return <span className="qm-cell" key={id} aria-hidden="true" />;
          const split = r.label.lastIndexOf("#");
          const labelDesc = r.staleIdle ? `idle ${r.age}` : r.word;
          return (
            <button
              type="button"
              key={r.key}
              className={`qm-cell s-${r.markState}`}
              aria-pressed={chosen === r}
              data-key={r.key}
              data-stale={r.staleIdle || undefined}
              title={`${r.id} · ${r.staleIdle ? `Idle ${r.age}` : r.word}${r.age && r.state !== "idle" ? `, reported ${r.age} ago` : ""}\n${r.title}`}
              aria-label={`Show ${r.id}, ${labelDesc}, ${r.title}`}
              onClick={() => select(r.key)}
            >
              <span className="qm-cell-top">
                <Mark state={r.markState} word={r.shortState} mins={r.state === "run" ? r.mins : null} />
                {r.state !== "idle" && r.age ? <span className="qm-age num" aria-hidden="true">{r.age}</span> : null}
              </span>
              <span className="qm-label"><span>{split < 0 ? r.label : r.label.slice(0, split)}</span>{split < 0 ? "" : r.label.slice(split)}</span>
              <span className="qm-cell-t" aria-hidden="true">{r.title}</span>
            </button>
          );
        })}
      </div>
      {openShown > 0 ? (
        <div className="qm-opens" aria-hidden="true">
          {Array.from({ length: openShown }, (_, i) => (
            <span key={i} className="qm-open">
              {i === 0 ? "Open" : openMore > 0 && i === openShown - 1 ? `+${openMore + 1} open` : "Open"}
            </span>
          ))}
        </div>
      ) : null}
    </div>
  );
}

function Budget({ slots, rows, actions }: { slots: Slots; rows: readonly Occupant[]; actions: ReactNode }) {
  const { used, limit, free, mode, label } = slots;
  const launch = mode === "off" ? "Launch off" : mode === "auto" ? "Auto launch" : "Ask first";
  const over = used > limit ? used - limit : 0;
  const open = over || used >= limit ? 0 : free;
  const statusWord = over ? `${over} over` : limit > 0 && used === limit ? "full" : open ? `${open} free` : "used";
  const bd = slotBreakdown(rows);
  const parts: Array<{ key: string; state: string; text: string }> = [];
  if (bd.fail) parts.push({ key: "fail", state: "fail", text: `${bd.fail} blocked` });
  if (bd.need) parts.push({ key: "need", state: "need", text: `${bd.need} ${bd.need === 1 ? "needs you" : "need you"}` });
  if (bd.staleIdle) parts.push({ key: "stale", state: "pause", text: `${bd.staleIdle} idle${bd.oldestIdle ? ` (oldest ${bd.oldestIdle})` : ""}` });
  if (bd.ready) parts.push({ key: "ready", state: "pr-green", text: `${bd.ready} PR ready` });
  if (bd.run) parts.push({ key: "run", state: "run", text: `${bd.run} running` });
  if (bd.launch) parts.push({ key: "launch", state: "launch", text: `${bd.launch} launching` });
  if (bd.idle) parts.push({ key: "idle", state: "idle", text: `${bd.idle} idle` });
  return (
    <div className="qm-head" title={label} data-over={over ? "" : undefined}>
      <div className="qm-head-main">
        <span className="qm-heading">Flow slots</span>
        <span className="ql-used num" data-full={used >= limit || undefined} data-over={over ? "" : undefined}>
          <b>{used}/{limit}</b>{" "}
          <span className="qm-cap-word" data-free={open ? "" : undefined}>{statusWord}</span>
        </span>
        {parts.length ? (
          <span className="qm-mix" aria-label="Slot breakdown">
            {parts.map((p) => (
              <span key={p.key} className={`qm-mix-item s-${p.state}`}>{p.text}</span>
            ))}
          </span>
        ) : null}
      </div>
      <div className="qm-acts">
        <span className="qm-launch">{launch}</span>
        {actions}
      </div>
    </div>
  );
}

export function SlotsUnread({ loading, actions }: { loading: boolean; actions: ReactNode }) {
  return (
    <div className="qm">
      <div className="qm-head">
        <div className="qm-head-main">
          <span className="qm-heading">Flow slots</span>{" "}
          {loading ? <span className="qm-ph" aria-hidden="true" /> : <span className="qm-cap-word">unknown</span>}
        </div>
        <div className="qm-acts">{actions}</div>
      </div>
    </div>
  );
}

export function QueueMap({ v, slots, full, actions }: { v: FlowView; slots: Slots; full: boolean; actions: ReactNode }) {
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
  const over = slots.used > slots.limit;
  return (
    <div className="qm" data-focus={picked ? "" : undefined} data-over={over ? "" : undefined} data-full={full ? "" : undefined}>
      <Budget slots={slots} rows={rows} actions={actions} />
      {chosen ? <SlotRack rows={rows} chosen={chosen} select={setFocus} limit={slots.limit} free={slots.free} /> : null}
      {chosen || root ? (
        <div className="qm-focus-bar" data-same={root && root === node ? "" : undefined}>
          {chosen ? (
            <div className="qm-info" data-key={`decision:${chosen.key}`}>
              <div className="qm-text" key={chosen.key}>
                <div className="qm-sig">
                  <Mark state={chosen.markState} word={chosen.staleIdle || chosen.state === "pr-green" ? chosen.shortState : chosen.word} mins={chosen.state === "run" ? chosen.mins : null} />
                  <span className="qm-sig-l">{chosen.label}</span>
                  {chosen.state !== "idle" && chosen.age ? <span className="qm-sig-age num">reported {chosen.age} ago</span> : null}
                </div>
                {target ? <button type="button" className="qm-title" onClick={e => inspect(target, e.currentTarget)}>{chosen.title}</button> : <strong>{chosen.title}</strong>}
                {detail ? <p className="qm-detail">{detail}</p> : null}
                {card ? <AskLink key={card.id} card={card} target={chosen.id} jump={jump} text={decision?.text} /> : null}
              </div>
            </div>
          ) : null}
          {root ? <QueuePath map={map} root={root} select={setFocus} pinned={!!trace} inSlot={root === node} /> : null}
        </div>
      ) : null}
    </div>
  );
}
