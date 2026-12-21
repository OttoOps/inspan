import { useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useReducer, useRef, useState, type FocusEvent, type MouseEvent, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import { createPortal } from "react-dom";
import { cardKey } from "../api/board";
import type { HistoryKind } from "../api/generated/HistoryKind";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useBoardFilter, type BoardFilter } from "../filter/FilterProvider";
import { matchingInitiatives } from "../filter/initiatives";
import { FLOW_FORGE } from "../forge";
import { useTraceOnGraph } from "../graph/trace";
import { GlanceContext, GlanceOverviewSlot, PhoneTabsContext } from "../layout/context";
import { usePaneSlot } from "../layout/paneSlot";
import type { PaneSummary } from "../layout/registry";
import { useRevealPane } from "../layout/nav";
import { focusStop } from "../layout/rowNav";
import { measureFit } from "../layout/stackedDispatch";
import { hm, stamp } from "../shell/time";
import { useBoard, useBoardStore } from "../store/react";
import { AskLink, askWord, useAskJump } from "./AskLink";
import { EvidenceLink, GlanceMovement, MOVE_WORD, whenTitle } from "./GlanceMovement";
import { AGE_TICK_MS, useNow } from "./hooks";
import { capacityOf, doneOf, glanceRows, initRows, INV_SHAPE, investigations, invTally, invTarget, invWord, keepSlots, placerOf, type GlanceRow, type InitRow, type Investigation, type Kept } from "./initiatives";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { usePaneHold } from "./liveEdge";
import { glancePortfolio, type GlanceList, type GlanceScope } from "./glance";
import { GlanceOverview } from "./GlanceOverview";
import { ProjectDisclosure, useProjectDetails } from "./GlanceProjectDetails";
import { Mark, type MarkState } from "./Mark";
import { evidenceOf, heldMile, leadTicket, milestones, moveKey, ticketName, useMovement, type Links, type Milestone, type Placer } from "./movement";
import { age, FlowIndex, shortRef } from "./needs";
import { visibleAttention } from "./attention";
import { dispatchOf, healthCtx, minsText } from "./tickets";
import { useDispatch, type DispatchView } from "./useDispatch";
import "./initiatives.css";

interface InitView {
  source: DispatchView;
  rows: InitRow[];
  all: InitRow[];
  inv: Investigation[];
  asOf: number | null;
  t3Down: boolean;
  filter: BoardFilter;
  place: Placer;
}

function useInitRows(now: number, portfolio: boolean): InitView | null {
  const view = useDispatch(now);
  const filter = useBoardFilter();
  const offline = useBoard((s) => (s.connection === "live" ? null : (s.boardAt ?? s.offlineSince ?? now)));
  const flow = useBoard((s) => s.flow.data);
  const graphStale = useBoard((s) => s.flow.error !== null || s.flow.data?.stale === true);
  const graph = useMemo(() => new FlowIndex(flow), [flow]);
  return useMemo(() => {
    if (!view) return null;
    const { board, fx, d } = view;
    const read = offline === null ? view.now : Math.min(view.now, offline);
    const ctx = healthCtx(d, fx, board.stallThresholdMins, portfolio ? read : view.now);
    const all = initRows(d, ctx, portfolio);
    const t3Down = board.service?.t3?.connected === false;
    const inv = investigations(d, { ...ctx, now: read, graph, graphStale, graphGroups: board.flow === true, t3Down });
    const asOf = offline === null ? null : read;
    const place = placerOf(d, fx);
    if (!filter.on) return { source: view, rows: all, all, inv, asOf, t3Down, filter, place };
    const matches = matchingInitiatives(d, fx, filter, portfolio);
    if (portfolio) {
      const rows = all.filter((x) => matches.has(x.id)).map((x) => ({
        ...x,
        asks: x.asks.filter((a) => filter.card(a.card)),
        offers: x.offers.filter((a) => filter.card(a.card)),
      }));
      return { source: view, rows, all, inv: inv.filter((x) => matches.has(x.init)), asOf, t3Down, filter, place };
    }
    const seen = dispatchOf(board.tree, board.cards, fx, { stallThresholdMins: board.stallThresholdMins, now: view.now, attention: visibleAttention(d.attention, filter.card) });
    const nth = new Map(all.flatMap((x) => x.asks.map((a) => [cardKey(a.card), a.nth] as const)));
    const rows = initRows(seen, healthCtx(seen, fx, board.stallThresholdMins, view.now))
      .map((x) => ({ ...x, asks: x.asks.map((a) => ({ ...a, nth: nth.get(cardKey(a.card)) ?? a.nth })) }));
    return { source: view, rows: rows.filter((x) => matches.has(x.id)), all, inv: inv.filter((x) => matches.has(x.init)), asOf, t3Down, filter, place };
  }, [view, now, offline, graph, graphStale, filter, portfolio]);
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

function InvCells({ x, on, inspect, trace }: { x: Investigation; on: boolean; inspect: (t: InspectTarget, from: HTMLElement) => void; trace: (ref: string) => void }) {
  const dur = x.mins !== null ? minsText(x.mins) : "";
  const why = x.kind === "silent" ? `${x.reason} ${dur}`.trim() : dur ? `${x.reason} · ${dur}` : x.reason;
  const since = dur ? `${SINCE[x.kind][0]} ${dur}${SINCE[x.kind][1]}` : undefined;
  return (
    <>
      <span className={`ini-inv-why num ${INV_SHAPE[x.kind] === "pause" ? "a-stall" : "a-blk"}`} title={since}>
        <Mark state={INV_SHAPE[x.kind]} word={why} />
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
        <button type="button" className="ini-inv-btn ini-inv-go" aria-label={`Inspect ${x.work} in ${x.name}`} aria-pressed={on} onClick={(e) => inspect(invTarget(x), e.currentTarget)}>
          Inspect
        </button>
      </span>
    </>
  );
}

function Investigate({
  items,
  count,
  asOf,
  t3,
  current,
  inspect,
  pinned,
}: {
  items: Kept<Investigation>[];
  count: number;
  asOf: string;
  t3: string;
  current: InspectTarget | null;
  inspect: (t: InspectTarget, from: HTMLElement) => void;
  pinned: boolean;
}) {
  const trace = useTraceOnGraph();
  const head = useId();
  if (!items.length && !t3) return null;
  const tally = pinned ? invTally(items.filter((x) => !x.gone).map((x) => x.x)) : "";
  const title = (
    <h3 className={`ini-inv-hd${pinned ? " ini-inv-pin" : ""}`} id={head} aria-label={tally ? `Needs investigation ${count}, ${tally}` : undefined}>
      Needs investigation <span className="ini-inv-n num">{count}</span>
      {tally ? <span className="ini-inv-tally">{tally}</span> : null}
    </h3>
  );
  return (
    <>
      {pinned ? title : null}
      <section className="ini-inv" aria-labelledby={head}>
        {pinned ? null : title}
        {asOf ? <p className="ini-inv-note" data-fit-row={items.length ? undefined : ""}>{asOf}</p> : null}
        {t3 ? <p className="ini-inv-note" data-fit-row={items.length ? undefined : ""}>{t3}</p> : null}
        <ul className="ini-inv-list">
          {items.map(({ key, x, gone }) => {
            if (gone) {
              return (
                <li key={key} className="ini-inv-row ini-gone" data-fit-row="" data-key={key} data-gone="" tabIndex={-1}>
                  <span className="ini-gone-ghost" aria-hidden="true">
                    <InvCells x={x} on={false} inspect={inspect} trace={trace} />
                  </span>
                  <span className="ini-gone-t">{`${x.work} no longer needs investigation`}</span>
                </li>
              );
            }
            const on = isInspected(current, invTarget(x));
            return (
              <li key={key} className="ini-inv-row" data-fit-row="" data-key={key} data-inv={x.key} data-kind={x.kind} data-inspected={on ? "true" : undefined}>
                <InvCells x={x} on={on} inspect={inspect} trace={trace} />
              </li>
            );
          })}
        </ul>
      </section>
    </>
  );
}

function slotsText(x: InitRow): string {
  return `${x.slots} ${x.slots === 1 ? "slot" : "slots"}${x.watchers ? " + watcher" : ""}`;
}

const ASKS_SHOWN = 2;

type Jump = (card: PlacedCard, from: HTMLElement | null) => void;

type OnInspect = (id: string, from: HTMLElement) => void;

const rowClick = (e: MouseEvent<HTMLTableRowElement>) => {
  const t = e.target as HTMLElement;
  if (e.defaultPrevented || e.button !== 0 || t.closest("a, button")) return;
  const go = e.currentTarget.querySelector<HTMLButtonElement>(".ini-summary, .ini-go");
  if (!go) return;
  go.focus({ preventScroll: true });
  go.click();
};

function GoButton({ x, inspected, onInspect }: { x: InitRow; inspected: boolean; onInspect: OnInspect }) {
  return (
    <button type="button" className="ini-go" aria-haspopup="dialog" aria-label={`Inspect ${x.name}`} title={`Inspect ${x.name}`} aria-pressed={inspected} onClick={(e) => onInspect(x.id, e.currentTarget)}>
      ›
    </button>
  );
}

const glanceAskWord = (c: PlacedCard) => (c.flow ? "launch offer" : askWord(c));

function mileWhat(x: Milestone): string {
  const lead = leadTicket(x.e);
  if (x.e.kind === "start") return `${ticketName(lead) || "a ticket"}${lead?.part ? ` PR ${lead.part}` : ""}`;
  const tickets = x.e.tickets.map(ticketName).filter(Boolean);
  return `PR ${x.e.pr?.reference ?? "unknown"}${tickets.length ? ` for ${tickets.join(", ")}` : ""}`;
}

const moreText = (n: number, atLeast: boolean) => `${atLeast ? "at least " : ""}${n} more ${n === 1 ? "change" : "changes"} on this initiative in the last hour`;

function mileTitle(x: Milestone): string {
  return `${mileWhat(x)} · ${whenTitle(x.e)}${x.more ? ` · ${moreText(x.more, x.atLeast)}` : ""}`;
}

const MILE_MARK: Record<HistoryKind, MarkState> = { merge: "pr-merged", start: "launch" };

function MileRef({ text }: { text: string }) {
  const [, head = text, num] = /^(.*?)([#/-]\d+(?: \(\d+\))?)?$/.exec(text) ?? [];
  return (
    <>
      <span className="ini-g-repo">{head}</span>
      {num ? <span className="ini-g-num">{num}</span> : null}
    </>
  );
}

function MileCell({ mile, links }: { mile: Milestone | null; links: Links }) {
  if (!mile) return <td className="ini-g-mile" />;
  const { e, more, atLeast } = mile;
  const ev = evidenceOf(e, links);
  const text = shortRef(ev?.text ?? (e.kind === "merge" ? (e.pr?.reference ?? "a PR") : ticketName(leadTicket(e)) || "a ticket"));
  return (
    <td className="ini-g-mile" data-kind={e.kind} title={mileTitle(mile)}>
      <span className="ini-g-lead">
        <span className="ini-g-mk">
          <Mark state={MILE_MARK[e.kind]} word={MOVE_WORD[e.kind]} />
        </span>
        {ev ? (
          <EvidenceLink key={`${moveKey(e)}\u0000${ev.href}`} e={e} ev={ev} className="ini-g-ev">
            <MileRef text={text} />
          </EvidenceLink>
        ) : (
          <span className="ini-g-ev">
            <MileRef text={text} />
          </span>
        )}
      </span>
      {more ? (
        <span className="ini-g-mmore num">
          <span aria-hidden="true">+{more}</span>
          <span className="sr">{`, ${moreText(more, atLeast)},`}</span>
        </span>
      ) : null}
      <time className="ini-g-mt num" dateTime={e.observedAt}>
        {hm(e.observedAt)}
      </time>
    </td>
  );
}

function GlanceLine({ x, inspected, onInspect, jump, links, removed }: { x: GlanceRow; removed: ReadonlySet<string>; inspected: boolean; onInspect: OnInspect; jump: Jump; links: Links }) {
  const details = useProjectDetails(x, onInspect, { label: x.name });
  const done = doneOf(x);
  const cap = capacityOf(x);
  const p = x.progress;
  const sig = x.sig;
  const asks = [...(sig?.ask ? x.asks.filter((a) => a.card.id !== sig.ask) : x.asks), ...x.offers];
  const ask = asks[0];
  const silent = sig?.kind === "silent";
  const facts = x.stall && sig?.kind !== "stalled" ? [x.stall, ...x.aside.facts] : silent ? x.aside.facts.filter((f) => !f.startsWith("Silent ")) : x.aside.facts;
  const ph = x.phase;
  const wt = x.wait;
  const aside = ph ? `${ph.fact}, current activity ${ph.label}` : wt ? `${wt.fact}, ${wt.label.charAt(0).toLowerCase()}${wt.label.slice(1)}` : facts.slice(0, x.asks.length ? 1 : 2).join(" · ");
  const askText = ask ? `${ask.target} ${glanceAskWord(ask.card)}${ask.nth ? ` ${ask.nth}` : ""}` : "";
  const tone = silent ? "" : x.aside.tone;
  const said = [
    sig ? `${invWord(sig)} · ${sig.work}${x.sigs > 1 ? ` +${x.sigs - 1}` : ""}` : "",
    ask ? `${askText}${asks.length > 1 ? ` +${asks.length - 1}` : ""}` : "",
    x.launch,
    aside,
  ].filter(Boolean);
  const line = (
    <tr data-init={x.id} data-key={x.id} data-fit-row="" data-mark={x.mark} data-inspected={inspected ? "true" : undefined} onClick={rowClick}>
      <td className="ini-g-name" title={x.name + (x.meta ? ` · ${x.meta}` : "")}>
        {details.inline ? (
          <button type="button" className="ini-summary ini-name" {...details.trigger}>{x.name}</button>
        ) : <span className="ini-name">{x.name}</span>}
        {x.meta ? <span className="ini-meta">{x.meta}</span> : null}
        {x.tag ? <span className="ini-tag">{x.tag}</span> : null}
      </td>
      <td className="ini-g-health">
        <Mark state={x.mark} word={x.word} />
      </td>
      <td className="ini-g-done" title={done.label}>
        {done.bar ? (
          <span className="ini-bar" aria-hidden="true">
            {[...p.segs, ["g-rest", Math.max(0, (x.total ?? 0) - p.sum)] as const].map(([cls, n]) =>
              n > 0 ? <span key={cls} className={cls} data-n={n} style={{ flexGrow: n }} /> : null,
            )}
          </span>
        ) : null}
        <span className="ini-g-n num" aria-hidden="true">
          <b>{done.n}</b>
          {done.rest}
          {done.word ? <span className="ini-g-w">{done.word}</span> : null}
        </span>
        <span className="sr">{done.label}</span>
      </td>
      <td className="ini-g-state" title={said.join(" · ") || undefined}>
        {sig ? (
          <>
            <span className={`ini-g-sig ${INV_SHAPE[sig.kind] === "pause" ? "a-stall" : "a-blk"}`}>
              <Mark state={INV_SHAPE[sig.kind]} word={invWord(sig)} />
            </span>
            <span className="ini-g-ref">
              {sig.work}
              {x.sigs > 1 ? <span className="ini-g-more num"> +{x.sigs - 1}</span> : null}
            </span>
          </>
        ) : null}
        {ask ? (
          <>
            <AskLink card={ask.card} changed={removed.has(cardKey(ask.card))} target={ask.nth ? `${ask.target} (${ask.nth})` : ask.target} text={askText} className="ini-ask" jump={jump} />
            {asks.length > 1 ? <span className="ini-ask-more num">+{asks.length - 1} in Needs you</span> : null}
          </>
        ) : null}
        {x.launch ? <span className="ini-g-launch">{x.launch}</span> : null}
        {ph ? (
          <span className={`ini-att ini-att-phase${tone ? ` ${tone}` : ""}`}>
            <span className="ini-att-fact">{ph.fact}</span>
            <span className="ini-g-phase" data-activity={ph.code} title={`Current activity of ${ph.ref}, from its latest progress note`}>
              <span className="sr">, current activity </span>
              {ph.label}
            </span>
          </span>
        ) : wt ? (
          <span className={`ini-att ini-att-phase${tone ? ` ${tone}` : ""}`}>
            <span className="ini-att-fact">{wt.fact}</span>
            <span className="ini-g-wait" data-wait={wt.code} data-inferred={wt.inferred ? "" : undefined} title={wt.source}>
              <span className="sr">, </span>
              {wt.label}
            </span>
          </span>
        ) : aside ? (
          <span className={`ini-att${tone ? ` ${tone}` : ""}`}>{aside}</span>
        ) : null}
      </td>
      <MileCell mile={x.mile} links={links} />
      <td className="ini-g-cap num" title={cap.label}>
        <span aria-hidden="true">{cap.text}</span>
        <span className="sr">{cap.label}</span>
      </td>
      <td className="ini-g-go">
        <GoButton x={x} inspected={inspected} onInspect={onInspect} />
      </td>
    </tr>
  );
  return <>{line}{details.panel ? <tr className="ini-details" data-key={x.id}><td colSpan={7}>{details.panel}</td></tr> : null}</>;
}

function Row({ x, inspected, onInspect, jump }: { x: GlanceRow; inspected: boolean; onInspect: OnInspect; jump: Jump }) {
  const { progress: p } = x;
  const asks = x.asks;
  const prog = p.lead + (p.rest ? ` · ${p.rest}` : "");
  return (
    <tr data-init={x.id} data-key={x.id} data-fit-row="" data-mark={x.mark} data-inspected={inspected ? "true" : undefined} onClick={rowClick}>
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
        {x.queued !== null && x.launch ? <span className="ini-launch">{x.launch}</span> : null}
        {x.aside.text ? (
          <span className={`ini-att${x.aside.tone ? ` ${x.aside.tone}` : ""}`} title={x.aside.text}>
            {x.aside.text}
          </span>
        ) : null}
      </td>
      <td className="ini-c-go">
        <GoButton x={x} inspected={inspected} onInspect={onInspect} />
      </td>
    </tr>
  );
}

function GoneRow({ id, name, height, span, request }: { request?: string | null; id: string; name: string; height: number | undefined; span: number }) {
  return (
    <tr className="ini-gone" data-fit-row="" data-key={id} data-gone="" tabIndex={-1} style={{ height }}>
      <td className="ini-gone-t" colSpan={span}>
        {`${name} is no longer active`}
        {request ? <button type="button" className="ini-ask" data-ask={request} aria-disabled="true">Request changed</button> : null}
      </td>
    </tr>
  );
}

const NEWS_ROOM = 88;
const SCOPE_LABEL: Record<GlanceList, string> = {
  all: "All groups",
  current: "Current work",
  moving: "Moving groups",
  blocked: "Blocked groups",
  stalled: "Stalled groups",
  needs: "Groups that need you",
  waiting: "Waiting groups",
  done: "Completed groups",
  tickets: "Open tickets",
  workers: "Running workers",
};

const invKey = (x: Investigation) => (x.worker ? `${x.key}@${x.worker}` : x.key);

interface Frame {
  inv: string[];
  body: string[];
  foot: string[];
  notes: [string, string, string];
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

function rowHeight(el: HTMLElement) {
  const next = el.nextElementSibling;
  const end = next?.matches(".ini-details") ? next : el;
  return end.getBoundingClientRect().bottom - el.getBoundingClientRect().top;
}

export function Initiatives() {
  const now = useNow(AGE_TICK_MS);
  const store = useBoardStore();
  useEffect(() => store.watchFlow(), [store]);
  const moved = useMovement();
  const glance = useContext(GlanceContext);
  const phone = glance === "phone";
  const portfolio = useContext(PhoneTabsContext) || !!glance;
  const shown = useInitRows(now, portfolio);
  const [chosen, choose] = useState<GlanceScope | null>(null);
  const [pick, select] = useState<GlanceList>("all");
  const [project, setProject] = useState<string | null>(null);
  const overview = useContext(GlanceOverviewSlot);
  const revealPane = useRevealPane();
  const flow = useBoard((s) => (s.board?.flow === true ? s.flow : null));
  const { current, inspect } = useInspector();
  const [said, setSaid] = useState("");
  const jump = useAskJump(setSaid);
  const hold = usePaneHold<HTMLElement, HTMLDivElement>(false);
  const { ref: bodyRef } = hold.body;
  const { ref: listRef } = hold.list;
  const pane = useRef<HTMLDivElement | null>(null);
  const [frameEl, setFrameEl] = useState<HTMLElement | null>(null);
  const paneRef = useCallback(
    (el: HTMLDivElement | null) => {
      pane.current = el;
      const frame = el?.closest<HTMLElement>(".pane") ?? el;
      bodyRef(frame);
      listRef(el?.closest<HTMLDivElement>(".pane-body") ?? el);
      setFrameEl(frame);
    },
    [bodyRef, listRef],
  );
  const pointer = useRef(hold.body);
  pointer.current = hold.body;
  useEffect(() => {
    if (!frameEl) return;
    const on = (name: "onPointerEnter" | "onPointerLeave" | "onPointerDown" | "onPointerOver") => (e: globalThis.PointerEvent) => {
      const { pointerType, target, currentTarget, relatedTarget, clientX, clientY } = e;
      pointer.current[name]({ nativeEvent: e, pointerType, target, currentTarget, relatedTarget, clientX, clientY } as unknown as ReactPointerEvent<HTMLElement>);
    };
    const handlers = [
      ["pointerenter", on("onPointerEnter")],
      ["pointerleave", on("onPointerLeave")],
      ["pointerdown", on("onPointerDown")],
      ["pointerover", on("onPointerOver")],
    ] as const;
    for (const [type, fn] of handlers) frameEl.addEventListener(type, fn);
    return () => {
      for (const [type, fn] of handlers) frameEl.removeEventListener(type, fn);
    };
  }, [frameEl]);
  const slot = usePaneSlot(pane, NEWS_ROOM, false, true);
  const newsBtn = useRef<HTMLButtonElement>(null);
  const newsAt = useRef<HTMLElement | null>(null);
  const frame = useRef<Frame | null>(null);
  const lastInv = useRef(new Map<string, Investigation>());
  const lastRow = useRef(new Map<string, GlanceRow>());
  const sizes = useRef(new Map<string, number>());
  const focusKey = useRef<string | null>(null);
  const focusAsk = useRef<string | null>(null);
  const land = useRef<string | null>(null);
  const sig = useRef<string | null>(null);
  const [, bump] = useReducer((x: number) => x + 1, 0);
  useLayoutEffect(() => {
    const root = pane.current;
    if (!root) return;
    for (const el of root.querySelectorAll<HTMLElement>("tr[data-init]")) {
      sizes.current.set(el.dataset.init ?? "", rowHeight(el));
    }
    const a = document.activeElement;
    const k = focusKey.current;
    const spot = k && (!a || a === document.body) ? [...root.querySelectorAll<HTMLElement>("[data-key]")].find((el) => el.dataset.key === k) : undefined;
    if (spot) (spot.dataset.gone !== undefined ? spot.querySelector<HTMLElement>(".ini-ask") ?? spot : spot.querySelector<HTMLElement>(".ini-inv-go, .ini-go"))?.focus({ preventScroll: true });
    const to = land.current;
    if (to === null) return;
    land.current = null;
    const go = [...root.querySelectorAll<HTMLElement>("[data-inv], tr[data-init]")].find((el) => el.dataset.key === to)?.querySelector<HTMLElement>(".ini-inv-go, .ini-go");
    if (go) focusStop(go);
  });
  useTightBody(pane, !!shown);
  if (!shown) return <p className="pane-note">Loading the board.</p>;
  const signature = JSON.stringify([!!glance, shown.filter.sig]);
  if (sig.current !== signature) {
    sig.current = signature;
    const previous = overview?.selection?.current;
    const saved = glance && previous?.filter === shown.filter.sig ? previous : null;
    select(saved?.status ?? saved?.scope ?? "all");
    setProject(null);
    choose(saved?.scope ?? null);
    frame.current = null;
  }
  const { rows, inv, asOf } = shown;
  const v = flow?.data?.enabled ? flow.data : null;
  const freshNow = v && (v.stale || flow?.error) ? `${FLOW_FORGE.name} sync ${v.syncedAt ? `${age(v.syncedAt, now)} ago` : "stale"}` : "";
  const asOfNow = asOf !== null ? `Board offline · times as of ${minsText(Math.floor((now - asOf) / 60000))} ago` : "";
  const t3Now = shown.t3Down ? "T3 is not connected, so thread states may be stale and silence is not judged" : "";
  const was = hold.held ? frame.current : null;
  const invSlots = keepSlots(inv, was?.inv ?? null, invKey, lastInv.current);
  const miles = glance ? milestones(moved.movement, shown.place, { keep: shown.filter.historyTicket, linked: (e) => evidenceOf(e, moved.links) !== null }) : new Map<string, Milestone>();
  const ordered = glanceRows(
    rows.map((x) => ({ ...x, asks: [...x.asks].sort((a, b) => Number(!shown.filter.card(a.card)) - Number(!shown.filter.card(b.card))) })),
    inv,
    v && !v.stale && !flow?.error ? v : null,
    miles,
  );
  const read = moved.movement !== null && moved.movement.state !== "unknown";
  const settle = (k: Kept<GlanceRow>): Kept<GlanceRow> => {
    if (!was || k.gone || !k.x.mile) return k;
    const x = { ...k.x, mile: heldMile(k.x.mile, miles.get(k.key)) };
    if (x.mile || read) lastRow.current.set(k.key, x);
    return { ...k, x };
  };
  const bodySlots = keepSlots(was ? ordered : ordered.filter((x) => !x.foot), was?.body ?? null, (x) => x.id, lastRow.current).map(settle);
  const footSlots = keepSlots(was ? ordered : ordered.filter((x) => x.foot), was?.foot ?? null, (x) => x.id, lastRow.current).map(settle);
  const [fresh, asOfText, t3Text] = was?.notes ?? [freshNow, asOfNow, t3Now];
  const placed = new Set([...invSlots, ...bodySlots, ...footSlots].map((x) => x.key));
  const arrived = [...inv.map(invKey), ...rows.map((x) => x.id)].filter((k) => !placed.has(k));
  const target = overview?.target;
  frame.current = { inv: invSlots.map((x) => x.key), body: bodySlots.map((x) => x.key), foot: footSlots.map((x) => x.key), notes: [fresh, asOfText, t3Text] };
  if (!was) {
    lastInv.current = new Map(invSlots.map((x) => [x.key, x.x]));
    lastRow.current = new Map([...bodySlots, ...footSlots].map((x) => [x.key, x.x]));
  }
  const onInspect = (id: string, from: HTMLElement) => inspect({ kind: "init", key: id, ...(portfolio && { includeRollup: true }) }, from);
  const leaving = (key: string) => {
    const el = [...(pane.current?.querySelectorAll<HTMLElement>("tr[data-init]") ?? [])].find((r) => r.dataset.init === key);
    if (el) sizes.current.set(key, rowHeight(el));
    return sizes.current.get(key);
  };
  const row = ({ key, x, gone }: Kept<GlanceRow>) => {
    if (gone) return <GoneRow key={key} id={key} name={x.name} height={leaving(key)} span={7} request={glance && focusKey.current === key ? focusAsk.current : null} />;
    const on = isInspected(current, { kind: "init", key: x.id });
    return glance ? <GlanceLine key={key} x={x} removed={lists.removed} inspected={on} onInspect={onInspect} jump={jump} links={moved.links} /> : <Row key={key} x={x} inspected={on} onInspect={onInspect} jump={jump} />;
  };
  const showHeld = () => {
    setProject(null);
    select("all");
    choose("all");
    land.current = arrived[0] ?? null;
    frame.current = null;
    hold.list.toTop();
    setSaid(`Showing ${arrived.length} new in Initiatives.`);
    bump();
  };
  const track = (e: FocusEvent<HTMLDivElement>) => {
    focusAsk.current = (e.target as HTMLElement).dataset.ask ?? null;
    focusKey.current = (e.target as HTMLElement).closest<HTMLElement>("[data-key]")?.dataset.key ?? null;
  };
  const untrack = (e: FocusEvent<HTMLDivElement>) => {
    if (!e.currentTarget.contains(e.relatedTarget as Node | null) && e.target.isConnected) focusKey.current = null;
  };
  if (!newsBtn.current?.matches(":focus, :hover")) newsAt.current = slot;
  const news = arrived.length ? (
    <button ref={newsBtn} type="button" className="ini-new" aria-label={`Show ${arrived.length} new in Initiatives`} onClick={showHeld} onBlur={bump} onPointerLeave={bump}>
      {arrived.length} new
    </button>
  ) : null;
  const total = bodySlots.length + footSlots.length;
  const lists = glancePortfolio(bodySlots, footSlots, was ? ordered : null, chosen);
  const status = lists.statuses.find(({ state }) => state === pick);
  const scope = status?.state ?? (pick === "tickets" || pick === "workers" || pick === "current" ? pick : "all");
  const work = scope === "workers" || scope === "tickets" ? lists[scope] : null;
  const selected = status ?? (scope === "current" ? lists.current : lists.all);
  const show = (next: GlanceList | null, stay = false) => {
    setProject(null);
    if (next === null) return select(chosen ?? "all");
    if (next === "all" || next === "current") choose(next);
    select(next);
    if (stay) return overview?.revealInitiatives?.();
    if (!phone) revealPane("initiatives");
    const origin = document.activeElement;
    requestAnimationFrame(() => {
      if (document.activeElement !== origin && document.activeElement !== document.body) return;
      const el = pane.current?.querySelector<HTMLElement>(next !== "all" ? ".ini-scope h2" : phone ? ".phone-heading" : "tr[data-init]");
      if (el) focusStop(el);
    });
  };
  const showDetails = (what: "initiatives" | "history" | "needs" | "details") => {
    if (what === "details") return overview?.details?.();
    if (!phone || what === "needs") revealPane(what === "history" ? "initiatives" : what);
    requestAnimationFrame(() => {
      const visible = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)]
        .find(el => !el.closest("[hidden], [inert]") && (el.checkVisibility?.({ visibilityProperty: true }) ?? true));
      const node = what === "needs"
        ? visible('[data-pane="needs"] .nc-undo:enabled') ??
          visible('[data-pane="needs"] .nc :is(button:enabled, a[href]), [data-pane="needs"] .nc-all[aria-controls]:not([aria-disabled="true"])') ??
          visible('[data-pane="needs"] .nc-glance-say')
        : pane.current?.querySelector<HTMLElement>(what === "history" ? ".mv-head" : work ? ".ini-scope h2" : "tbody tr[data-init], tfoot tr[data-init], .phone-heading");
      if (node) {
        if (node.matches("tr") || what === "needs") focusStop(node);
        else {
          node.focus({ preventScroll: true });
          node.scrollIntoView?.({ block: phone && what === "history" ? "start" : "nearest" });
        }
      }
    });
  };
  const progress = overview && target ? (
    <GlanceOverview
      key={shown.filter.sig}
      view={shown.source}
      moved={moved}
      refresh={() => { frame.current = null; bump(); }}
      onInspect={onInspect}
      onDetails={showDetails}
      lists={lists}
      chosen={chosen}
      selected={status?.state ?? null}
      onShow={show}
      jump={jump}
    />
  ) : null;
  const content = (
    <div
      ref={paneRef}
      className="ini-pane"
      data-fit=""
      data-glance={glance ? "" : undefined}
      onFocus={track}
      onBlur={untrack}
    >
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {target && progress ? createPortal(<div {...hold.also}>{progress}</div>, target) : null}
      {glance ? <GlanceMovement held={hold.held} moved={moved} /> : null}
      {phone && scope === "all" ? <h2 className="phone-heading" tabIndex={-1}>All initiatives</h2> : null}
      {fresh ? (
        <p className="ini-fresh" title={v?.syncedAt ? `Last ${FLOW_FORGE.name} sync ${stamp(v.syncedAt) ?? v.syncedAt}. Live ticket state is current.` : undefined}>
          {fresh}
        </p>
      ) : null}
      <Investigate items={invSlots} count={invSlots.filter((x) => !x.gone).length} asOf={asOfText} t3={t3Text} current={current} inspect={inspect} pinned={!!glance} />
      {scope !== "all" ? (
        <div className="ini-scope">
          <h2 tabIndex={-1}>{SCOPE_LABEL[scope]} · {work ? work.count : selected.count}</h2>
          <button type="button" onClick={() => show("all")}>All groups</button>
        </div>
      ) : null}
      {work ? (
        <ul className="ini-work" aria-label={SCOPE_LABEL[scope]}>
          {work.items.map(({ x: link, gone }) => (
            <li key={link.key} data-gone={gone ? "" : undefined}>
              <button type="button" aria-disabled={gone} onClick={(event) => !gone && inspect(link.target, event.currentTarget)}>
                {link.label}{gone ? " · No longer listed" : ""}
              </button>
            </li>
          ))}
        </ul>
      ) : total === 0 ? (
        <p className="pane-note ini-empty" data-fit-row="">{shown.filter.on ? "No initiatives match the filter." : "No active initiatives"}</p>
      ) : glance ? (
        <table className="ini-glance" aria-label="Initiatives">
          <thead>
            <tr>
              <th scope="col">Initiative</th>
              <th scope="col">Health</th>
              <th scope="col">Done</th>
              <th scope="col">Constraint</th>
              <th className="ini-g-mile" scope="col">
                Milestone
              </th>
              <th scope="col">Capacity</th>
              <th scope="col">
                <span className="sr">Inspect</span>
              </th>
            </tr>
          </thead>
          <tbody>{selected.items.filter(({ x }) => !x.foot).map(row)}</tbody>
          {selected.items.some(({ x }) => x.foot) ? <tfoot>{selected.items.filter(({ x }) => x.foot).map(row)}</tfoot> : null}
        </table>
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
          <tbody>{bodySlots.map(row)}</tbody>
          {footSlots.length ? <tfoot>{footSlots.map(row)}</tfoot> : null}
        </table>
      )}
      {news && newsAt.current ? createPortal(news, newsAt.current) : news}
    </div>
  );
  return <ProjectDisclosure.Provider value={target && !phone ? { open: project, select: setProject } : null}>{content}</ProjectDisclosure.Provider>;
}

export function useInitiativesSummary(): PaneSummary {
  const now = useNow(AGE_TICK_MS);
  const glance = useContext(GlanceContext);
  const portfolio = useContext(PhoneTabsContext) || !!glance;
  const shown = useInitRows(now, portfolio);
  return useMemo(() => {
    if (!shown) return { count: null, text: "Loading", urgency: null };
    const all = portfolio ? shown.rows : shown.rows.filter((x) => !x.foot);
    const blocked = all.filter((x) => x.mark === "fail").length;
    const total = portfolio ? shown.all.length : shown.all.filter((x) => !x.foot).length;
    const count = shown.filter.count(all.length, total);
    const needing = all.filter((x) => x.mark === "fail" || x.mark === "need").length;
    const folded = shown.inv.length ? `${shown.inv.length} to investigate` : undefined;
    if (!all.length) return { count, text: total ? "None match" : "None active", urgency: null, folded };
    if (portfolio && blocked) return { count, text: `${blocked} blocked`, urgency: "blocker", folded };
    if (needing) return { count, text: `${needing} ${needing === 1 ? "needs you" : "need you"}`, urgency: blocked ? "blocker" : "gate", folded };
    return { count, text: "", urgency: null, folded };
  }, [shown, portfolio]);
}
