import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type ReactNode, type RefObject } from "react";
import type { FlowView } from "../api/generated/FlowView";
import { useFilterController } from "../filter/FilterProvider";
import { useGlide } from "../layout/glide";
import { Icon } from "../layout/icons";
import { still } from "../layout/spring";
import { AskLink, useAskJump } from "./AskLink";
import { useDecisionSnapshot, VerdictMark } from "./Decision";
import { AGE_TICK_MS, useNow } from "./hooks";
import { useInspector } from "./inspect";
import { Mark } from "./Mark";
import { usePaneMemory } from "./memory";
import { isFail, parseAsk, plain, refKey } from "./needs";
import { useNodeTarget } from "./nodeTarget";
import { capacityOf, slotFrees, slotlessLine } from "./queue";
import type { Lead } from "./queueLead";
import { firstSlot, MAP_FOCUS, occupants, releases, slotCounts, type Occupant } from "./queueMap";
import type { ProjectSource } from "./projects";
import { QueuePath } from "./QueuePath";
import { PRESS_ONLY, useSteady } from "./steady";
import { useDispatch } from "./useDispatch";
import "./queueMap.css";

type SlotUse = NonNullable<Lead["slots"]>;
const MAX_OPEN_BAYS = 3;

function MoreSlots({ rack, keys }: { rack: RefObject<HTMLDivElement | null>; keys: string }) {
  const [page, setPage] = useState<{ target: HTMLElement; below: number; above: number } | null>(null);
  useEffect(() => {
    const root = rack.current?.querySelector(".qm-cells");
    if (!root || typeof IntersectionObserver === "undefined") return;
    const items = [...root.querySelectorAll<HTMLElement>(".qm-cell:not([aria-hidden])")];
    const visible = new Set<Element>();
    const observer = new IntersectionObserver(entries => {
      for (const e of entries) {
        if (e.intersectionRatio >= 0.8) visible.add(e.target);
        else visible.delete(e.target);
      }
      const above = items.findIndex(item => visible.has(item));
      const next = items.findLastIndex(item => visible.has(item)) + 1;
      const target = items[next] ?? items[0];
      const below = items.slice(next).reduce((sum, item) => sum + Number(item.dataset.slots ?? 1), 0);
      setPage(target && above >= 0 && (above > 0 || below > 0) ? { target, above, below } : null);
    }, { root, threshold: 0.8 });
    for (const item of items) observer.observe(item);
    return () => observer.disconnect();
  }, [rack, keys]);
  if (!page) return null;
  const { target, below, above } = page;
  return (
    <button
      type="button"
      className="qm-more num"
      aria-label={below ? `Show ${below} more ${below === 1 ? "slot" : "slots"} below` : `Back to first slot, ${above} above`}
      onClick={e => {
        if (!e.detail) target.focus({ preventScroll: true });
        target.parentElement?.scrollTo({ top: target.offsetTop, behavior: still() ? "instant" : "smooth" });
      }}
    >
      {below ? `${below} more` : `${above} above`}
      <Icon name={below ? "expand" : "collapse"} small />
    </button>
  );
}

function SlotRack({ rows, chosen, select, read }: { rows: Occupant[]; chosen: Occupant | undefined; select: (id: string) => void; read: QueueRead }) {
  const { limit, free, used } = read.slots;
  const bar = useRef<HTMLDivElement>(null);
  const focused = useRef<HTMLElement | null>(null);
  const positioned = useRef(false);
  const [held, hold] = useState<string[] | null>(null);
  const live = new Map(rows.map(row => [row.key, row]));
  const order = held ?? [...live.keys()];
  useGlide({ root: bar, rows: ".qm-cell", cue: ".mark", paused: !!held, signature: JSON.stringify(order.map(id => [id, live.get(id)?.markState, live.get(id)?.shortState])) });
  useLayoutEffect(() => {
    const item = bar.current?.querySelector<HTMLElement>('[aria-pressed="true"]');
    const list = item?.parentElement;
    if (!item || !list || list.scrollHeight <= list.clientHeight || list.matches(":hover, :focus-within")) return;
    const above = item.offsetTop - list.scrollTop;
    if (!positioned.current || above < 0 || above + item.offsetHeight > list.clientHeight) {
      list.scrollTop = item.offsetTop - (list.clientHeight - item.offsetHeight) / 2;
      positioned.current = true;
    }
  }, [chosen?.key, rows.length]);
  useLayoutEffect(() => {
    if (!focused.current || focused.current.isConnected) return;
    focused.current = null;
    if (document.activeElement && document.activeElement !== document.body) return;
    const next = bar.current?.querySelector<HTMLElement>('[aria-pressed="true"]') ?? bar.current?.querySelector<HTMLElement>("button");
    next?.focus({ preventScroll: true });
  });
  const onBlur = (e: FocusEvent<HTMLElement>) => {
    if (e.target.isConnected) focused.current = null;
  };
  const unnamed = Math.max(0, used - rows.length);
  const openRoom = Math.min(free, Math.max(0, limit - used));
  const openShown = Math.min(openRoom, MAX_OPEN_BAYS);
  const openMore = openRoom - openShown;
  const rack = (
    <div className="qm-rack" ref={bar}
      onPointerEnter={e => { if (e.pointerType === "mouse") hold(order); }} onPointerLeave={() => hold(null)}>
      {rows.length || unnamed ? <div role="group" aria-label="Tickets occupying flow slots" className="qm-cells" onFocus={e => { focused.current = e.target; }} onBlur={onBlur}>
        {order.map(id => {
          const r = live.get(id);
          if (!r) return <span className="qm-cell" key={id} aria-hidden="true" />;
          const split = r.label.lastIndexOf("#");
          const labelDesc = r.staleIdle ? `idle ${r.age}` : r.decision?.target ? `${r.decision.target}, ${r.word}` : r.word;
          return (
            <button
              type="button"
              key={r.key}
              className={`qm-cell s-${r.markState}`}
              data-ci={r.verdict?.ci}
              aria-pressed={chosen === r}
              data-key={r.key}
              data-stale={r.staleIdle || undefined}
              title={`${r.id} · ${r.staleIdle ? `Idle ${r.age}` : r.word}${r.age && r.state !== "idle" ? `, reported ${r.age} ago` : ""}\n${r.title}`}
              aria-label={`Show ${r.id}, ${labelDesc}, ${r.title}`}
              onClick={() => select(r.key)}
            >
              <Mark state={r.markState} word={r.shortState} mins={r.state === "run" ? r.mins : null} />
              <span className="qm-label"><span>{split < 0 ? r.label : r.label.slice(0, split)}</span>{split < 0 ? "" : r.label.slice(split)}</span>
              {r.state !== "idle" && r.age ? <span className="qm-age num" aria-hidden="true">{r.age}</span> : null}
              {r.title !== r.label ? <span className="qm-cell-t" aria-hidden="true">{r.title}</span> : null}
            </button>
          );
        })}
        {unnamed ? (
          <span className="qm-cell qm-unnamed" data-slots={unnamed} tabIndex={-1} title="Slots in use by launches or tickets this page cannot name yet">
            {rows.length ? `${unnamed} more in use` : `${unnamed} in use`}
          </span>
        ) : null}
      </div> : null}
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
  return (
    <>
      <div className="qm-guide">
        <SlotNote v={read.v} />
        {rows.length ? <MoreSlots rack={bar} keys={JSON.stringify([order.map(id => live.has(id) ? id : null), unnamed])} /> : null}
      </div>
      {rack}
    </>
  );
}

const LAUNCH_WORD = { off: "Launch off", auto: "Auto launch", ask: "Ask first" } as const;

function Used({ slots: { used, limit, free } }: { slots: SlotUse }) {
  const over = Math.max(0, used - limit);
  const word = over ? `${over} over` : !limit ? "no slots" : used === limit ? "full" : `${free} free`;
  return (
    <span className="ql-used num" data-full={used >= limit || undefined} data-over={over ? "" : undefined}>
      <b>{used}/{limit}</b>{" "}
      <span className="qm-cap-word" data-free={!over && used < limit && free ? "" : undefined}>{word}</span>
    </span>
  );
}

function SlotNote({ v }: { v: FlowView }) {
  const cap = capacityOf(v);
  const frees = cap.flow.cap && cap.flow.used >= cap.flow.cap ? `A slot frees when ${slotFrees(cap)}.` : null;
  const says = [frees, slotlessLine(v.running)].filter(Boolean).join(" ");
  return says ? <p className="qm-note">{says}</p> : null;
}

export interface QueueRead {
  v: FlowView;
  slots: SlotUse;
}

interface QueueMapProps {
  read: QueueRead | null;
  loading: boolean;
  full: boolean;
  openLaunch: ((from: HTMLButtonElement) => void) | null;
  actions: ReactNode;
}

export function QueueMap({ read, loading, full, openLaunch, actions }: QueueMapProps) {
  const view = useSteady(useDispatch(useNow(AGE_TICK_MS)), PRESS_ONLY);
  const ready = !!view && !!read && view.fx.view === read.v;
  const snapshot = useDecisionSnapshot();
  const rows = useMemo(() => ready ? occupants(view, read.v, snapshot) : [], [ready, view, read, snapshot]);
  const counts = slotCounts(rows);
  const over = read && read.slots.used > read.slots.limit;
  const mode = read?.slots.mode && LAUNCH_WORD[read.slots.mode];
  return (
    <div className="qm" data-over={over ? "" : undefined} data-full={full ? "" : undefined}>
      <div className="qm-head" title={read?.slots.label}>
        <div className="qm-head-main">
          <span className="qm-heading">Flow slots</span>{" "}
          {read ? <Used slots={read.slots} /> : loading ? <span className="qm-ph" aria-hidden="true" /> : <span className="qm-cap-word">unknown</span>}
          {counts.length ? (
            <span className="qm-mix" role="group" aria-label="Slot breakdown">
              {counts.map((c) => (
                <Fragment key={c.text}>
                  <span className={`qm-mix-item s-${c.state}`}>{c.text}</span>{" "}
                </Fragment>
              ))}
            </span>
          ) : null}
        </div>
        <div className="qm-acts">
          {mode && openLaunch ? (
            <button
              type="button"
              className="ni-btn qm-launch"
              data-quiet=""
              data-setting="flow.launch"
              aria-label={`${mode}, open Launch mode settings`}
              aria-haspopup="dialog"
              title="Open Launch mode settings"
              onClick={e => openLaunch(e.currentTarget)}
            >
              <Icon name="settings" small />
              {mode}
            </button>
          ) : mode ? <span className="qm-launch">{mode}</span> : null}
          {actions}
        </div>
      </div>
      {ready ? <Slots read={read} rows={rows} view={view} offline={snapshot !== undefined} /> : read ? <SlotNote v={read.v} /> : null}
    </div>
  );
}

function Slots({ read, rows, view, offline }: { read: QueueRead; rows: Occupant[]; view: ProjectSource; offline: boolean }) {
  const { v, slots } = read;
  const { inspect, current } = useInspector();
  const targetOf = useNodeTarget();
  const ctl = useFilterController();
  const jump = useAskJump(ctl?.announce);
  const [focus, setFocus] = usePaneMemory<string | null>(MAP_FOCUS, null);
  const map = useMemo(() => releases(v), [v]);
  const selected = current?.kind === "ticket"
    ? rows.find(r => r.thread === current.key)?.key ?? view.fx.byThread.get(current.key)?.id
    : current?.kind === "issue" ? map.nodes.get(refKey(current.key))?.id : null;
  useEffect(() => {
    if (selected) setFocus(selected);
  }, [selected, setFocus]);
  const picked = rows.find(r => r.key === focus) ?? rows.find(r => refKey(r.id) === refKey(focus));
  const trace = map.nodes.get(refKey(picked?.id ?? focus));
  const { best } = map;
  const resting = rows.find(r => refKey(r.id) === refKey(best?.id)) ?? firstSlot(rows);
  const chosen = picked ?? resting;
  const card = chosen?.card;
  const verdict = chosen?.verdict;
  const change = chosen?.decision?.target;
  const ask = card && (isFail(card) || card.kind === "question")
    ? parseAsk({ ...card, text: card.text.split(/\r?\n\s*\r?\n/, 1)[0] ?? "" })
    : null;
  const detail = ask && [card?.cause || ask.detail, (card?.ask && plain(card.ask)) || ask.ask].filter(Boolean).join(" ");
  const node = map.nodes.get(refKey(chosen?.id));
  const target = chosen?.thread ? { kind: "ticket", key: chosen.thread, worker: null } as const : node ? targetOf(node) : null;
  const root = trace && (trace !== node || map.up.has(refKey(trace.id)) || map.down.has(refKey(trace.id))) ? trace : best;
  const showFocusBar = Boolean(picked || card || detail || root);
  const toggleFocus = (id: string) => setFocus(focus === id ? null : id);
  return (
    <>
      {chosen || slots.used || slots.free ? <SlotRack rows={rows} chosen={showFocusBar ? chosen : undefined} select={toggleFocus} read={read} /> : <SlotNote v={v} />}
      {showFocusBar && (chosen || root) ? (
        <div className="qm-focus-bar" data-focus={picked ? "" : undefined} data-same={root && root === node && !card ? "" : undefined}>
          {chosen ? (
            <div className="qm-info" data-key={`decision:${chosen.key}`}>
              <div className="qm-text" key={chosen.key}>
                <div className="qm-sig">
                  {verdict ? <VerdictMark verdict={verdict} /> : (
                    <Mark state={chosen.markState} word={chosen.staleIdle || chosen.state === "pr-green" ? chosen.shortState : chosen.word} mins={chosen.state === "run" ? chosen.mins : null} />
                  )}
                  <span className="qm-sig-l">{chosen.label}</span>
                  {chosen.state !== "idle" && chosen.age ? <span className="qm-sig-age num">{verdict && !offline ? "" : "reported "}{chosen.age} ago</span> : null}
                </div>
                {target ? <button type="button" className="qm-title" onClick={e => inspect(target, e.currentTarget)}>{chosen.title}</button> : <strong>{chosen.title}</strong>}
                {detail ? <p className="qm-detail">{detail}</p> : null}
                {card ? <AskLink key={card.id} card={card} target={change ?? chosen.id} jump={jump} text={change ? `View the decision for ${change}` : chosen.decision?.text} /> : null}
              </div>
            </div>
          ) : null}
          {root ? <QueuePath map={map} root={root} select={setFocus} pinned={!!trace} inSlot={root === node} /> : null}
          {picked && !root && (picked !== resting || !card) ? (
            <button
              type="button"
              className="ni-btn qp-reset"
              data-quiet=""
              aria-label="Close slot detail"
              onClick={(e) => {
                e.currentTarget.closest(".qm")?.querySelector<HTMLElement>(`.qm-cell[data-key="${CSS.escape(picked.key)}"]`)?.focus({ preventScroll: true });
                setFocus(null);
              }}
            >
              Close
            </button>
          ) : null}
        </div>
      ) : null}
    </>
  );
}
