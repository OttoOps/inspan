import { useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useReducer, useRef, useState, type FocusEvent, type MouseEvent, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import { createPortal } from "react-dom";
import { cardKey } from "../api/board";
import type { HistoryKind } from "../api/generated/HistoryKind";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { useBoardFilter, type BoardFilter } from "../filter/FilterProvider";
import { matchingInitiatives } from "../filter/initiatives";
import { FLOW_FORGE } from "../forge";
import { useTraceOnGraph } from "../graph/trace";
import { Glide } from "../layout/glide";
import "../layout/peek.css";
import { GlanceContext, GlanceOverviewSlot, PhoneTabsContext, WorkbenchContext } from "../layout/context";
import { Icon } from "../layout/icons";
import { usePaneSlot } from "../layout/paneSlot";
import { tallied, type PaneSummary } from "../layout/registry";
import { useRevealPane } from "../layout/nav";
import { focusStop } from "../layout/rowNav";
import { measureFit } from "../layout/stackedDispatch";
import { ShortName } from "../layout/TaskTitle";
import { hm, stamp } from "../shell/time";
import { useBoard, useBoardStore } from "../store/react";
import { AskLink, askWord, useAskJump } from "./AskLink";
import { EvidenceLink, GlanceMovement, MOVE_WORD, whenTitle } from "./GlanceMovement";
import { AGE_TICK_MS, useNow } from "./hooks";
import { capacityOf, doneOf, INV_SHAPE, invTally, invTarget, invWord, keepSlots, placerOf, stallDetail, type StallNote, type GlanceRow, type InitRow, type Investigation, type Kept } from "./initiatives";
import { feedOf } from "./activity";
import { lastNote } from "./issues";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { usePaneHold } from "./liveEdge";
import { glancePortfolio, glanceState, type GlanceList, type GlanceScope } from "./glance";
import { GlanceOverview } from "./GlanceOverview";
import { ProjectDisclosure, useProjectDetails } from "./GlanceProjectDetails";
import { Mark, type MarkState } from "./Mark";
import { evidenceOf, heldMile, leadTicket, milestones, moveKey, ticketName, useMovement, type Links, type Milestone, type Placer } from "./movement";
import { age, shortRef } from "./needs";
import { usePaneMemory } from "./memory";
import { groupSignature, ISSUE_PROGRESS, oldestIdle, projectRows, projectsOf, readProjects, slotsText, type ProjectReading } from "./projects";
import { ProjectStatus } from "./ProjectStatus";
import { AD_HOC, minsText, type Ticket } from "./tickets";
import { useDispatch, type DispatchView } from "./useDispatch";
import { ProgressMeter } from "./ProgressMeter";
import { CalmPlate, useClearFilterAction } from "./Calm";
import { isBoardVirgin, offlineStamp } from "./calm";

interface InitView extends ProjectReading {
  source: DispatchView;
  all: InitRow[];
  asOf: number | null;
  t3Down: boolean;
  filter: BoardFilter;
  place: Placer;
}

function useInitRows(now: number, portfolio: boolean): InitView | null {
  const view = useDispatch(now);
  const filter = useBoardFilter();
  const offline = useBoard((s) => s.connection !== "live");
  return useMemo(() => {
    if (!view) return null;
    const { board, fx, d } = view;
    const { rows: every, inv, live } = readProjects(view);
    const listed = new Set([...d.groups, ...d.ticketless].map((g) => g.id));
    const all = portfolio ? every : every.filter((x) => listed.has(x.id));
    const t3Down = board.service?.t3?.connected === false;
    const shown = { source: view, all, live, asOf: offline ? view.read : null, t3Down, filter, place: placerOf(d, fx) };
    if (!filter.on) return { ...shown, rows: all, inv };
    const matches = matchingInitiatives(d, fx, filter, portfolio);
    const rows = all.filter((x) => matches.has(x.id)).map((x) => ({
      ...x,
      asks: x.asks.filter((a) => filter.card(a.card)),
      offers: x.offers.filter((a) => filter.card(a.card)),
    }));
    return { ...shown, rows, inv: inv.filter((x) => matches.has(x.init)) };
  }, [view, offline, filter, portfolio]);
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

const UNKNOWN = /^Cause unknown\.?/;
const NO_CAUSE = /^(No progress in [^.]+\. )?Cause unknown\.?/;

interface ProjectLink {
  row: ShownRow;
  combined: boolean;
  paired: boolean;
  jump: Jump;
  stallNote?: StallNote | null;
}

function InvCells({ x, on, inspect, trace, project }: {
  project?: ProjectLink;
  x: Investigation;
  on: boolean;
  inspect: (t: InspectTarget, from: HTMLElement) => void;
  trace: (ref: string) => void;
}) {
  const row = project?.combined ? project.row : null;
  const ask = row?.asks[0];
  const step = project?.paired && ask && x.work.startsWith(ask.target + " ") ? x.work.slice(ask.target.length + 1) : "";
  const work = /^PR \d+\/\d+$/.test(step) ? step : x.work;
  const target = invTarget(x);
  const same = row && target.kind === "init";
  const label = `Inspect ${x.work} in ${x.name}`;
  const cause = row?.why ?? "";
  const detail = cause.startsWith(x.reason + " · ") ? cause.slice(x.reason.length + 3) : cause;
  const rawHint = row?.silent != null ? detail.replace(/^No progress in [^.]+\. /, "") : detail;
  const stall = x.kind === "silent" && UNKNOWN.test(rawHint) ? project?.stallNote : undefined;
  const hint = rawHint.replace(UNKNOWN, () => stall?.text || `${x.work} · no progress`);
  const glance = useContext(GlanceContext);
  const impact = !glance && x.holds === 0 && x.impact === "Nothing waits on it" ? "" : x.impact;
  const refRedundant = !glance && !!hint && (hint.startsWith(work) || !!stall);
  const dur = x.mins !== null ? minsText(x.mins) : "";
  const why = x.kind === "silent" ? `${x.reason} ${dur}`.trim() : dur ? `${x.reason} · ${dur}` : x.reason;
  const since =
    dur && x.kind === "silent" && x.work.includes("/")
      ? `Latest sign of life ${dur} ago across ${x.work.split("/").length} silent tickets`
      : dur
        ? `${SINCE[x.kind][0]} ${dur}${SINCE[x.kind][1]}`
        : undefined;
  return (
    <>
      <span className={`ini-inv-why num ${INV_SHAPE[x.kind] === "pause" ? "a-stall" : "a-blk"}`} title={since}>
        {row ? <ProjectStatus x={row} /> : <Mark state={INV_SHAPE[x.kind]} word={why} />}
      </span>
      {row ? (
        <button
          type="button"
          className={`ini-inv-name ini-project${same ? " ini-inv-go" : ""}`}
          aria-label={same ? label : `View project ${row.name}`}
          aria-haspopup="dialog"
          onClick={(e) => inspect({ kind: "init", key: row.id, includeRollup: true }, e.currentTarget)}
        >
          {row.short || x.name}<Icon name="chevron" small />
        </button>
      ) : <span className="ini-inv-name">{x.name}</span>}
      <span className="ini-inv-work">
        {row ? (
          <span className="ini-inv-sub" title={stall?.full ?? (cause || undefined)}>
            {x.kind !== "silent" ? <b>{why}</b> : null}
            {hint ? <span className="ini-inv-detail">{`${x.kind !== "silent" ? " · " : ""}${hint}`}</span> : null}
          </span>
        ) : null}
        <span className="ini-inv-ref peek" data-redundant={refRedundant ? "" : undefined} title={work === x.work ? undefined : x.work}>{work}</span>
        {impact ? <span className={x.impact === "Nothing waits on it" ? "ini-inv-imp peek" : "ini-inv-imp"}>{refRedundant ? null : <span> · </span>}{impact}</span> : null}
      </span>
      {project ? <span className="ini-inv-progress"><ProgressMeter x={project.row} /></span> : null}
      {ask && project ? (
        <AskLink card={ask.card} target={ask.target} text={`${ask.target} ${askWord(ask.card)}`} jump={project.jump} className="ini-inv-ask" />
      ) : null}
      <span className={glance || x.ask ? "ini-inv-acts" : "ini-inv-acts peek"}>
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
        {!same ? (
          <button type="button" className="ini-inv-btn ini-inv-go" aria-label={label} aria-pressed={on} onClick={(e) => inspect(target, e.currentTarget)}>
            Inspect
          </button>
        ) : null}
      </span>
    </>
  );
}

const ROWS = `:is(.ini-tab tbody tr, .ini-inv-row)[data-init]:not([data-init="${AD_HOC}"])`;

function MoreRows({ list, rows, keys, noun, seen = .99, show }: {
  list: RefObject<HTMLElement | null>;
  rows: string;
  keys: string;
  noun: string;
  seen?: number;
  show: (row: HTMLElement) => void;
}) {
  const [{ more, allHidden }, setOverflow] = useState({ more: 0, allHidden: false });
  const unseen = useRef(new Set<HTMLElement>());
  useLayoutEffect(() => {
    const root = list.current?.closest(".pane-body");
    if (!root || !list.current || typeof IntersectionObserver === "undefined") return;
    const all = list.current.querySelectorAll<HTMLElement>(rows);
    const places = new Map<HTMLElement, "in" | "out" | null>();
    const nameOf = (row: HTMLElement) => (noun === "initiative" ? row.dataset.init : row.dataset.inv);
    const watch = new IntersectionObserver((entries) => {
      for (const e of entries) places.set(e.target as HTMLElement, !e.boundingClientRect.height ? null : e.intersectionRatio < seen ? "out" : "in");
      const named = (place: "in" | "out") => [...places].filter(([, at]) => at === place).map(([row]) => row);
      const inView = new Set(named("in").map(nameOf));
      const out = named("out").filter((row) => !inView.has(nameOf(row)));
      unseen.current = new Set(out);
      setOverflow({ more: new Set(out.map(nameOf)).size, allHidden: !inView.size });
    }, { root, threshold: seen });
    for (const row of all) watch.observe(row);
    if (!all.length) setOverflow({ more: 0, allHidden: false });
    return () => {
      watch.disconnect();
      unseen.current = new Set();
    };
  }, [keys, list, noun, rows, seen]);
  if (!more) return null;
  const whole = noun === "initiative" && allHidden;
  const label = `${noun}${more === 1 ? "" : "s"}`;
  const reveal = () => {
    const next = [...(list.current?.querySelectorAll<HTMLElement>(rows) ?? [])].find(el => unseen.current.has(el));
    if (next) show(next);
  };
  return (
    <button type="button" className="ini-inv-more" onClick={reveal} aria-label={whole ? `Show all ${more} ${label}` : `Show ${more} more ${label}`}>
      {whole ? `Show all ${more}` : `${more} more${noun === "initiative" ? " " + label : ""}`} <Icon name="chevron" small />
    </button>
  );
}

function Investigate({
  items,
  projects,
  count,
  asOf,
  t3,
  current,
  inspect,
  pinned,
  heading,
}: {
  items: Kept<Investigation>[];
  projects: ReadonlyMap<string, ProjectLink>;
  count: number;
  asOf: string;
  t3: string;
  current: InspectTarget | null;
  inspect: (t: InspectTarget, from: HTMLElement) => void;
  pinned: boolean;
  heading: HTMLElement | null;
}) {
  const trace = useTraceOnGraph();
  const head = useId();
  const controller = useContext(WorkbenchContext);
  const list = useRef<HTMLUListElement>(null);
  const opened = useRef<HTMLElement | null>(null);
  const show = (row: HTMLElement) => {
    if (!controller) return;
    opened.current = row;
    controller.maximize("initiatives");
    requestAnimationFrame(() => {
      if (row.isConnected && controller.isMaximized("initiatives")) focusStop(row);
    });
  };
  useLayoutEffect(() => {
    if (!heading || !opened.current) return;
    if (opened.current === document.activeElement) {
      const title = heading.ownerDocument.getElementById(head);
      if (title) focusStop(title, { preventScroll: true });
    }
    opened.current = null;
  }, [heading, head]);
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
        {pinned ? null : heading ? createPortal(
          <div className="ini-inv-bar">
            {title}
            <MoreRows list={list} rows="[data-inv]" noun="investigation" show={show} keys={JSON.stringify(items.filter(x => !x.gone).map(x => x.key))} />
          </div>, heading,
        ) : title}
        {asOf ? <p className="ini-inv-note" data-fit-row={items.length ? undefined : ""}>{asOf}</p> : null}
        {t3 ? <p className="ini-inv-note" data-fit-row={items.length ? undefined : ""}>{t3}</p> : null}
        <ul className="ini-inv-list" ref={list}>
          {items.map(({ key, x, gone }) => {
            if (gone) {
              return (
                <li key={key} className="ini-inv-row ini-gone" data-fit-row="" data-key={key} data-gone="" tabIndex={-1}>
                  <span className="ini-gone-ghost" aria-hidden="true">
                    <InvCells x={x} project={projects.get(x.init)} on={false} inspect={inspect} trace={trace} />
                  </span>
                  <span className="ini-gone-t">{`${x.work} no longer needs investigation`}</span>
                </li>
              );
            }
            const project = projects.get(x.init);
            const row = project?.combined ? project.row : null;
            const on = isInspected(current, invTarget(x));
            const selected = on || (row && isInspected(current, { kind: "init", key: row.id }));
            return (
              <li
                key={key}
                className="ini-inv-row peeks"
                data-fit-row=""
                data-key={key}
                data-inv={x.key}
                data-thread={x.thread ?? undefined}
                data-track-ask={x.ask ?? undefined}
                data-track-worker={x.worker ?? undefined}
                data-init={row?.id}
                data-kind={x.kind}
                data-inspected={selected ? "true" : undefined}
                aria-description={row?.why || undefined}
                onClick={rowClick}
              >
                <InvCells x={x} project={project} on={on} inspect={inspect} trace={trace} />
              </li>
            );
          })}
        </ul>
      </section>
    </>
  );
}

const ASKS_SHOWN = 2;

function keyParts(keys: readonly string[], asks: GlanceRow["asks"]): { text: string; said: boolean }[] {
  const named = new Set(asks.slice(0, ASKS_SHOWN).map((a) => a.target));
  let root = "";
  let last = "";
  return keys.map((k) => {
    const short = k.startsWith("#");
    root = short ? root : k.replace(/#\d+$/, "");
    const full = short ? root + k : k;
    const said = named.has(full);
    const text = said || last === root ? k : full;
    last = said ? last : root;
    return { text, said };
  });
}

type Jump = (card: PlacedCard, from: HTMLElement | null) => void;

type OnInspect = (id: string, from: HTMLElement) => void;

const rowClick = (e: MouseEvent<HTMLElement>) => {
  const t = e.target as HTMLElement;
  if (e.defaultPrevented || e.button !== 0 || t.closest("a, button")) return;
  const go = e.currentTarget.querySelector<HTMLButtonElement>(".ini-summary, .ini-go, .ini-inv-go");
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
        <ProjectStatus x={x} />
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

interface ShownRow extends GlanceRow {
  short?: string;
  why?: string;
}

function Row({ x, inspected, onInspect, jump, concise, stallNote }: { x: ShownRow; inspected: boolean; onInspect: OnInspect; jump: Jump; concise: boolean; stallNote?: StallNote | null }) {
  const { progress: p, why = "" } = x;
  const asks = x.asks;
  const decide = concise && x.mark === "need" && asks.length > 0 && asks.every(a => askWord(a.card) === "decision" && !a.nth);
  const prog = p.lead + (p.rest ? ` · ${p.rest}` : "");
  const rawReason = !x.stale && x.delay && x.briefDelay && why.endsWith(x.delay) ? why.slice(0, -x.delay.length) + x.briefDelay : why;
  const reason = stallNote ? rawReason.replace(NO_CAUSE, () => stallNote.text) : rawReason;
  const launch = x.queued !== null && x.launch !== why ? x.launch : "";
  const aside = x.aside.text !== why ? x.aside.text : "";
  const said = why || aside.startsWith("Silent");
  const busy = asks.length > 0 || !!launch || (!!aside && !said);
  const calm = !busy && ["moving", "done"].includes(glanceState(x));
  return (
    <tr className="peeks" data-init={x.id} data-key={x.id} data-fit-row="" data-mark={x.mark} data-busy={busy ? "" : undefined} data-decide={decide ? "" : undefined} data-inspected={inspected ? "true" : undefined} onClick={rowClick}>
      <td className="ini-c-name" title={x.name + (x.meta ? ` · ${x.meta}` : "")}>
        <span className="ini-name">
          <ShortName full={x.name} short={x.short ?? x.name} />
        </span>
        {x.meta ? <span className="ini-meta">{x.meta}</span> : null}
        {x.tag ? <span className="ini-tag">{x.tag}</span> : null}
        {why ? (
          <span className={calm ? "ini-why peek" : "ini-why"} title={reason === rawReason ? why : stallNote?.full}>
            {reason}
          </span>
        ) : null}
      </td>
      <td className="ini-c-health">
        <ProjectStatus x={x} />
      </td>
      <td className="ini-c-prog" title={prog}>
        <ProgressMeter x={x} />
      </td>
      <td className="ini-c-open" title={x.keys.join(", ") || undefined}>
        {keyParts(x.keys, asks).map((k, i) => (
          <span key={`${k.text}-${i}`} className={k.said ? "sr" : "ini-key"}>
            {k.text}
          </span>
        ))}
      </td>
      <td className="ini-c-slots num peek" title={slotsText(x)}>
        <b>{x.slots}</b>
        {x.watchers ? <span className="sr"> + watcher</span> : null}
      </td>
      <td className="ini-c-att">
        {decide ? <span className="ini-decide" aria-hidden="true">Decide</span> : null}
        {asks.slice(0, ASKS_SHOWN).map((a) => (
          <AskLink key={a.card.id} card={a.card} target={a.nth ? `${a.target} (${a.nth})` : a.target} text={concise && !a.nth && x.mark === "need" && askWord(a.card) === "decision" ? a.target : `${a.target} ${askWord(a.card)}${a.nth ? ` ${a.nth}` : ""}`} className="ini-ask" jump={jump} />
        ))}
        {x.asks.length > ASKS_SHOWN ? <span className="ini-ask-more num">+{x.asks.length - ASKS_SHOWN} in Needs you</span> : null}
        {launch ? <span className="ini-launch">{launch}</span> : null}
        {aside ? (
          <span className={`ini-att${x.aside.tone ? ` ${x.aside.tone}` : ""}`} title={aside} data-said={said ? "" : undefined}>
            {aside}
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
  combined: ReadonlySet<string>;
  pattern: Pattern;
  recap: readonly string[] | null;
  wide: boolean;
  body: string[];
  rest: string[];
  foot: string[];
  notes: [string, string, string];
}

type Pattern = "split" | "across" | "compare" | undefined;

function columnLayout(projects: Kept<ShownRow>[], signals: number): Pattern {
  if (projects.length < 4) return;
  if (signals) return signals < projects.length ? "split" : undefined;
  return projects.some(({ x }) => x.asks.length > 0) ? "across" : "compare";
}

function settledProjects(slots: Kept<ShownRow>[], signature: string) {
  const idle: string[] = [];
  for (const { x, gone } of slots) {
    if (gone || x.sigs || x.asks.length || x.offers.length || x.stale || x.dependency || x.nextWake) return null;
    if ((x.delay && !x.checksOnly) || x.waits.some(w => w.code !== "ci")) return null;
    if (x.word === "Idle") idle.push(x.id);
    else if (x.mark !== "adv") return null;
  }
  return idle.length <= 3 && groupSignature(slots.map(s => s.x)) === signature ? idle : null;
}

function useWideStack(pane: RefObject<HTMLDivElement | null>, ready: boolean) {
  const [wide, setWide] = useState(false);
  useLayoutEffect(() => {
    const el = pane.current;
    const body = el?.parentElement;
    if (!el || !body || typeof ResizeObserver === "undefined") return;
    const check = () => {
      const m = measureFit(body);
      body.toggleAttribute("data-tight", !!m && m.first > body.clientHeight);
      setWide(el.clientWidth >= 1180 && !!el.closest('[data-preset="stacked-dispatch"]') && !el.closest("[data-maximized]"));
    };
    check();
    const watch = new ResizeObserver(check);
    watch.observe(body);
    watch.observe(el);
    return () => {
      watch.disconnect();
      body.removeAttribute("data-tight");
    };
  }, [pane, ready]);
  return wide;
}

const REST_OPEN = "initiatives:rest";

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
  const tabbed = useContext(PhoneTabsContext);
  const portfolio = tabbed || !!glance;
  const shown = useInitRows(now, portfolio);
  const [restOpen, setRestOpen] = usePaneMemory(REST_OPEN, false);
  const restId = useId();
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
  const lastRow = useRef(new Map<string, ShownRow>());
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
    const go = [...root.querySelectorAll<HTMLElement>("[data-inv], tr[data-init]")].find((el) => el.dataset.key === to || el.dataset.init === to)?.querySelector<HTMLElement>(".ini-project, .ini-inv-go, .ini-go");
    if (go) focusStop(go);
  });
  const wide = useWideStack(pane, !!shown);
  const [progressInIssues] = usePaneMemory(ISSUE_PROGRESS, "");
  const controller = useContext(WorkbenchContext);
  const offline = useBoard((s) => s.connection !== "live");
  const lastLiveAt = useBoard((s) => s.boardAt ?? s.offlineSince);
  const flowData = useBoard((s) => s.flow.data);
  const clearFilter = useClearFilterAction();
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
  const projects = projectsOf(shown.source);
  const stuck = (x: InitRow) => !portfolio && projects.get(x.id)?.mark === "fail" && x.queued === null && !x.foot;
  const listed = [...rows.filter(stuck), ...rows.filter((x) => !stuck(x))].map((x) => ({ ...x, asks: [...x.asks].sort((a, b) => Number(!shown.filter.card(a.card)) - Number(!shown.filter.card(b.card))) }));
  const ordered = projectRows(listed, inv, shown.live, miles).map((x): ShownRow => {
    const { short, why } = projects.get(x.id) ?? {};
    return { ...x, short, why };
  });
  const read = moved.movement !== null && moved.movement.state !== "unknown";
  const settle = (k: Kept<ShownRow>): Kept<ShownRow> => {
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
  const idle = tabbed && !glance && !shown.filter.on && bodySlots.some(({ x }) => x.current) ? bodySlots.filter(({ x }) => !x.current).map((k) => k.key) : [];
  const rest = new Set(was?.rest ?? idle);
  const restSlots = bodySlots.filter((k) => rest.has(k.key));
  const restBlocked = restSlots.filter(({ x, gone }) => !gone && x.mark === "fail").length;
  const heldLayout = was?.wide === wide ? was : null;
  const pattern = heldLayout ? heldLayout.pattern : wide && !portfolio && !shown.filter.on && !fresh && !asOfText && !t3Text
    ? columnLayout(bodySlots, invSlots.length) : undefined;
  const combined = heldLayout?.combined ?? new Set(
    bodySlots.flatMap(({ x }) => (tabbed || pattern === "split") && !glance && x.sigs === 1 && !rest.has(x.id) && x.asks.length <= 1 &&
      (x.mark === "fail" || x.mark === "pause") && !x.tag && !x.delay && !x.launch && !x.dependency && !x.stale ? [x.id] : []),
  );
  const recap = pattern !== "compare" || !controller || controller.isMaximized("initiatives") ? null :
    heldLayout ? heldLayout.recap : !footSlots.length && progressInIssues ? settledProjects(bodySlots, progressInIssues) : null;
  frame.current = { pattern, recap, wide, inv: invSlots.map((x) => x.key), combined, body: bodySlots.map((x) => x.key), rest: [...rest], foot: footSlots.map((x) => x.key), notes: [fresh, asOfText, t3Text] };
  if (!was) {
    lastInv.current = new Map(invSlots.map((x) => [x.key, x.x]));
    lastRow.current = new Map([...bodySlots, ...footSlots].map((x) => [x.key, x.x]));
  }
  const onInspect = (id: string, from: HTMLElement) => inspect({ kind: "init", key: id, ...((portfolio || pattern) && { includeRollup: true }) }, from);
  const leaving = (key: string) => {
    const el = [...(pane.current?.querySelectorAll<HTMLElement>("tr[data-init]") ?? [])].find((r) => r.dataset.init === key);
    if (el) sizes.current.set(key, rowHeight(el));
    return sizes.current.get(key);
  };
  const feed = feedOf(shown.source.board);
  const latest = (t: Ticket) => lastNote(t, feed);
  const stallNotes = new Map(shown.source.d.groups.map((g) => [g.id, stallDetail(g, latest, shown.source.read)] as const));
  const row = ({ key, x, gone }: Kept<ShownRow>) => {
    if (gone) return <GoneRow key={key} id={key} name={x.name} height={leaving(key)} span={7} request={glance && focusKey.current === key ? focusAsk.current : null} />;
    const on = isInspected(current, { kind: "init", key: x.id });
    return glance ? <GlanceLine key={key} x={x} removed={lists.removed} inspected={on} onInspect={onInspect} jump={jump} links={moved.links} /> : <Row key={key} concise={!!pattern} x={x} inspected={on} onInspect={onInspect} jump={jump} stallNote={stallNotes.get(x.id)} />;
  };
  const showHeld = () => {
    setProject(null);
    select("all");
    choose("all");
    land.current = arrived[0] ?? null;
    setRestOpen(true);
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
  const showRow = (row: HTMLElement) => {
    if (!controller) return;
    controller.maximize("initiatives");
    requestAnimationFrame(() => {
      if (row.isConnected) focusStop(row);
    });
  };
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
  const links = new Map<string, ProjectLink>();
  if (!glance && invSlots.length) {
    const flagged = new Set(invSlots.map(item => item.x.init));
    for (const { x } of bodySlots) {
      if (!flagged.has(x.id)) continue;
      links.set(x.id, { row: x, combined: combined.has(x.id), paired: pattern === "split", jump, stallNote: stallNotes.get(x.id) });
    }
  }
  const advancing = rows.filter(x => x.mark === "adv").length;
  const idleCount = rows.filter(x => x.word === "Idle").length;
  const virgin = isBoardVirgin(shown.source.board, flowData);
  const healthyVisible = bodySlots.filter((k) => !rest.has(k.key) && !links.get(k.key)?.combined).length;
  const heavyInv = pattern === "split" && invSlots.length > healthyVisible;
  const content = (
    <div
      ref={paneRef}
      className="ini-pane" data-motion-held={hold.held ? "" : undefined}
      data-fit=""
      data-glance={glance ? "" : undefined}
      data-pattern={pattern}
      data-heavy-inv={heavyInv ? "" : undefined}
      style={pattern === "split" ? { gridTemplateRows: `repeat(${Math.max(invSlots.length, bodySlots.length)}, auto) auto` } : undefined}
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
      <Investigate items={invSlots} projects={links} count={invSlots.filter((x) => !x.gone).length} asOf={asOfText} t3={t3Text} current={current} inspect={inspect} pinned={!!glance} heading={pattern === "split" ? slot : null} />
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
        glance ? (
          <p className="pane-note ini-empty" data-fit-row="">{shown.filter.on ? "No initiatives match the filter." : "No active initiatives"}</p>
        ) : offline && !(shown.filter.on && shown.all.length) ? (
          <CalmPlate
            kind="offline"
            size="inline"
            className="ini-empty"
            title="Offline. Initiatives unconfirmed."
            meta={offlineStamp(lastLiveAt)}
            fitRow
          />
        ) : shown.filter.on ? (
          <CalmPlate
            kind="filtered"
            size="inline"
            className="ini-empty"
            title="No initiatives match the filter."
            meta={shown.all.length ? `${shown.all.length} hidden` : undefined}
            action={clearFilter}
            fitRow
          />
        ) : virgin && !tabbed ? (
          <p className="ini-empty ini-virgin" data-fit-row="">
            Epics, tracks and flow runs group here.
          </p>
        ) : (
          <CalmPlate
            kind="empty"
            size="inline"
            icon="initiatives"
            className="ini-empty"
            title="No active initiatives"
            detail={virgin ? "Epics and tracks group here once tickets launch." : undefined}
            fitRow
          />
        )
      ) : recap && controller ? (
        <div className="ini-recap" data-fit-row="">
          <Mark state="adv" word={`${advancing} advancing`} />
          {recap.length ? <span className="ini-recap-label">{idleCount} idle</span> : null}
          {bodySlots.filter(slot => recap.includes(slot.key)).map(({ x, gone }) => {
            const group = shown.source.d.groups.find(g => g.id === x.id);
            const live = projects.get(x.id);
            const status = gone || !live ? "No longer listed" : live.word === "Idle" && group ? oldestIdle(group, shown.source.read) : live.word;
            return (
              <button type="button" data-key={x.id} key={x.id} aria-disabled={gone || !live} onClick={e => !gone && live && onInspect(x.id, e.currentTarget)} title={live?.why}>
                <span className="ini-name"><ShortName full={x.name} short={x.short ?? x.name} /></span>
                {status ? <span className="num">{status}</span> : null}
                <Icon name="chevron" small />
              </button>
            );
          })}
          <button type="button" className="ini-show" aria-label={`Show all ${rows.length} initiatives`} onClick={() => {
            controller.maximize("initiatives");
            requestAnimationFrame(() => pane.current?.querySelector<HTMLButtonElement>(".ini-go")?.focus());
          }}>Show all {rows.length}</button>
        </div>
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
          <tbody>{bodySlots.filter((k) => !rest.has(k.key) && !links.get(k.key)?.combined).map(row)}</tbody>
          {restSlots.length ? (
            <>
              <tbody className="ini-idle">
                <tr>
                  <td colSpan={7}>
                    <button type="button" aria-expanded={restOpen} aria-controls={restId} onClick={() => setRestOpen((v) => !v)}>
                      <Icon name="chevron" small />
                      {restSlots.length} with no active work
                      {restBlocked ? <span> · {restBlocked} blocked</span> : null}
                    </button>
                  </td>
                </tr>
              </tbody>
              <tbody id={restId} hidden={!restOpen}>{restSlots.map(row)}</tbody>
            </>
          ) : null}
          {footSlots.length ? <tfoot>{footSlots.map(row)}</tfoot> : null}
        </table>
      )}
      {news && newsAt.current ? createPortal(news, newsAt.current) : news}
      {!glance && !tabbed && slot
        ? createPortal(<MoreRows list={pane} rows={ROWS} noun="initiative" seen={0.5} show={showRow} keys={JSON.stringify([pattern, !!recap, restOpen, [...rest], [...invSlots, ...bodySlots].map((x) => [x.key, x.gone, !!links.get(x.key)?.combined])])} />, slot)
        : null}
      <Glide
        root={pane}
        rows="tr[data-init]"
        cue=":is(.ini-c-health, .ini-g-health) .mark"
        signature={(glance ? selected.items : [...bodySlots, ...footSlots]).map(({ key, x }) => `${key}:${x.word}`).join("\n")}
        paused={hold.held}
        slide={!glance}
      />
    </div>
  );
  return <ProjectDisclosure.Provider value={target && !phone ? { open: project, select: setProject } : null}>{content}</ProjectDisclosure.Provider>;
}

export function useInitiativesSummary(): PaneSummary {
  const now = useNow(AGE_TICK_MS);
  const glance = useContext(GlanceContext);
  const portfolio = useContext(PhoneTabsContext) || !!glance;
  const shown = useInitRows(now, portfolio);
  const [restOpen] = usePaneMemory(REST_OPEN, false);
  return useMemo(() => {
    if (!shown) return { count: null, text: "Loading", urgency: null };
    const folds = portfolio && !glance && !restOpen && !shown.filter.on && shown.rows.some((x) => x.current);
    const counted = (x: InitRow) => (portfolio ? !folds || x.current || x.foot : !x.foot);
    const listed = shown.rows.filter(counted);
    const total = shown.all.filter(counted).length;
    const count = shown.filter.count(listed.length, total);
    const projects = projectsOf(shown.source);
    const markOf = (x: InitRow) => projects.get(x.id)?.mark ?? x.mark;
    const marks = (mark: string) => listed.filter((x) => markOf(x) === mark).length;
    const told = new Set(listed.filter((x) => markOf(x) === "fail" || markOf(x) === "pause").map((x) => x.id));
    const untold = shown.inv.filter((x) => !told.has(x.init)).length;
    const folded = untold ? ({ tone: "look", n: untold, word: "to investigate" } as const) : undefined;
    if (!listed.length) return { count, text: total ? "None match" : "None active", urgency: null, folded };
    const needing = marks("need");
    return {
      ...tallied(count, [
        { tone: "blocker", n: marks("fail"), word: "blocked" },
        { tone: "gate", n: needing, word: needing === 1 ? "needs you" : "need you" },
        { tone: "stalled", n: marks("pause"), word: "stalled" },
      ]),
      folded,
    };
  }, [shown, portfolio, glance, restOpen]);
}
