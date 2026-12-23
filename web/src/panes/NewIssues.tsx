import {
  Fragment,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
  type FocusEvent,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
} from "react";
import type { IssueStep } from "../api/board";
import type { IssueCover } from "../api/generated/IssueCover";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { useBoardFilter, useFilterController } from "../filter/FilterProvider";
import { onForge } from "../forge";
import { Cue } from "../layout/Cue";
import { useGlide } from "../layout/glide";
import { still } from "../layout/spring";
import { Icon } from "../layout/icons";
import { useRevealPane } from "../layout/nav";
import type { PaneSummary } from "../layout/registry";
import { Ago, TaskTitle } from "../layout/TaskTitle";
import { chordOpen, modalOpen, typingInto } from "../shell/keys";
import { useRowMenu, type MenuSpec } from "../shell/RowMenu";
import { shortcutsOn, useShortcutsOn } from "../shell/shortcuts";
import { clock, stamp } from "../shell/time";
import { useBoard, useBoardStore } from "../store/react";
import { safeStorage } from "../theme/prefs";
import { RUN_ASK, useAskJump, useRunJump, useRunOrigin } from "./AskLink";
import { ErrStrip } from "./FlowQueue";
import { activeEl, rowIn, type Back } from "./focusBack";
import { AGE_TICK_MS, useNow } from "./hooks";
import { minsSince } from "./initiatives";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { TOUCH_MS } from "./liveEdge";
import { Glyph, Mark } from "./Mark";
import { usePaneMemory, usePaneScroll } from "./memory";
import { age, safeUrl } from "./needs";
import { ThreadLink } from "./NeedsYou";
import { useOptionalComposer } from "../launch/ComposerProvider";
import { CalmPlate, useClearFilterAction } from "./Calm";
import { useAttention } from "./attention";
import { offlineStamp } from "./calm";
import {
  actKey,
  coverHref,
  coverOf,
  coversOf,
  DISPOSITION_MARK,
  DONE_WORD,
  evidenceRouteOf,
  findNew,
  inShow,
  NEW_BY,
  NEW_BY_KEY,
  NEW_BY_LABEL,
  NEW_BY_WORD,
  NEW_SHOW_LABEL,
  NEW_SHOW_WORD,
  NEW_SHOWS,
  newGroups,
  newLabels,
  refOf,
  rowWhy,
  selectionScopeText,
  sharedStarts,
  showCounts,
  statusOf,
  type NewBy,
  type NewLabels,
  type NewGroup,
  type NewShow,
  type RouteView,
} from "./newIssues";
import { CardGo } from "./RefChip";
import { useSense, type ReportKind } from "./sense";
import { ticketsOf, titleOf, type Ticket } from "./tickets";
import { TriageFocus, UndoBar, type UndoEntry } from "./TriageFocus";
import { GroupMarkTally, MarkKey, MarkShape, ReportGlyph, SimilarGlyph } from "./TriageGlyphs";
import {
  ageBandsOf,
  ageShapeOf,
  arrangeGroups,
  clusterSimilar,
  groupMarkCounts,
  launchRoomOf,
  markCountWords,
  overlapWord,
  relatedWorkOf,
  severityOf,
  type AgeShape,
  type DuplicateCluster,
  type LaunchRoom,
  type RelatedTicket,
  type SeverityInfo,
} from "./triageJudge";
import { TriageLead, type LaneTo } from "./TriageLead";
import { SortedLead, SortedTriage, TriageStart } from "./SortedTriage";
import { labelsOn, sortedReports } from "./sortedTriage";
import "./newIssues.css";

function storedBy(): NewBy | null {
  try {
    const v = safeStorage()?.getItem(NEW_BY_KEY);
    return NEW_BY.find((b) => b === v) ?? null;
  } catch {
    return null;
  }
}

function storeBy(by: NewBy): void {
  try {
    safeStorage()?.setItem(NEW_BY_KEY, by);
  } catch {
    return;
  }
}

const INITIAL_BY = storedBy();
const SHOW_HEADING: Readonly<Record<NewShow, string>> = {
  triage: "Triage",
  unverified: "Unverified reports",
  routed: "Routed work",
  closed: "Closed history",
  all: "All reports",
};
const NO_ISSUES: readonly NewIssueView[] = [];
const NO_CARDS: readonly PlacedCard[] = [];
const NO_LOOSE: readonly JsonValue[] = [];
const ROWS = ".ni-row, .st-row";
const TITLES = ".ni-t, .st-title";
const OPENERS = ".ni-row:not([data-gone]) .ni-t, .st-row:not([data-left]) .st-title";

const shownEl = (el: Element | null | undefined): el is HTMLElement => el instanceof HTMLElement && el.isConnected && !el.closest("[hidden]");
const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
const batchBusyFor = (keys: readonly string[], id: string, step: "dismiss" | "restore"): boolean =>
  keys.includes(actKey(id, step)) || (step === "dismiss" && keys.includes(actKey(id, "launch")));
const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

export function useNewView(): [boolean, (next: boolean) => void] {
  return usePaneMemory("new:dismissed", false);
}

export function useNewShow(): [NewShow, (next: NewShow) => void] {
  return usePaneMemory<NewShow>("new:show", "triage");
}

const SEEK_FRAMES = 20;
const DAY = 24 * 60;
const SPLIT_MIN = 1040;
const EDGE_PX = 28;
const SWIPE_TRIGGER = 84;
const SWIPE_MAX = 128;

function landOn(selector: string): void {
  let left = SEEK_FRAMES;
  const seek = () => {
    const el = document.querySelector<HTMLElement>(selector);
    if (el && el.isConnected && !el.closest("[hidden]")) {
      if (el.tabIndex < 0 && !el.hasAttribute("tabindex")) el.tabIndex = -1;
      el.scrollIntoView?.({ block: "start" });
      el.focus({ preventScroll: true });
    } else if (left-- > 0) requestAnimationFrame(seek);
  };
  requestAnimationFrame(seek);
}

export type RouteGo = (from: HTMLElement | null) => void;

export interface RouteHop {
  go: RouteGo;
  word: string;
  said: string;
}

const FLOW_WAIT_MS = 15_000;

let runWait: (() => void) | null = null;

function cancelRunWait(): void {
  const end = runWait;
  runWait = null;
  end?.();
}

export function useRouteGo(): (r: RouteView) => RouteHop | null {
  const { inspect, close } = useInspector();
  const store = useBoardStore();
  const tree = useBoard((s) => s.board?.tree);
  const cards = useBoard((s) => s.board?.cards);
  const ctl = useFilterController();
  const say = useCallback((text: string) => ctl?.announce(text), [ctl]);
  const goCard = useContext(CardGo);
  const askJump = useAskJump(say);
  const runJump = useRunJump(say);
  const markRun = useRunOrigin();
  const reveal = useRevealPane();
  return useCallback(
    (r: RouteView): RouteHop | null => {
      const leave = (from: HTMLElement | null) => {
        const box = from?.closest<HTMLElement>(".insp");
        if (box && box.dataset.docked === undefined) close(false);
      };
      const id = r.id;
      const hop = (go: RouteGo): RouteHop => ({ go, word: r.word, said: r.said });
      if (r.kind === "card" && id)
        return hop((from) => {
          cancelRunWait();
          const c = from?.closest(".insp") ? undefined : cards?.find((x) => x.id === id);
          if (c) return askJump(c, from);
          leave(from);
          goCard?.(id);
        });
      if (r.kind === "run" && id)
        return hop((from) => {
          cancelRunWait();
          leave(from);
          markRun(id, from);
          const ready = () => {
            const f = store.getState().flow;
            return (f.data?.runs ?? []).some((x) => x.id === id) || (!f.loading && !!(f.data || f.error));
          };
          const land = () => {
            const f = store.getState().flow;
            if (!f.error || (f.data?.runs ?? []).some((x) => x.id === id)) return runJump(id, null);
            reveal("runs");
            say(`Flow runs did not load, so ${id} is not shown.`);
          };
          if (ready()) return land();
          reveal("runs");
          let check = 0;
          const stop = store.subscribe(() => {
            window.clearTimeout(check);
            check = window.setTimeout(() => {
              if (!ready()) return;
              cancelRunWait();
              land();
            }, 0);
          });
          const timer = window.setTimeout(() => {
            cancelRunWait();
            say(`Flow runs has not loaded, so ${id} is not shown yet.`);
          }, FLOW_WAIT_MS);
          const quit = () => cancelRunWait();
          document.addEventListener("pointerdown", quit, true);
          document.addEventListener("keydown", quit, true);
          window.addEventListener("hashchange", quit);
          window.addEventListener("popstate", quit);
          runWait = () => {
            stop();
            window.clearTimeout(check);
            window.clearTimeout(timer);
            document.removeEventListener("pointerdown", quit, true);
            document.removeEventListener("keydown", quit, true);
            window.removeEventListener("hashchange", quit);
            window.removeEventListener("popstate", quit);
          };
        });
      if (r.kind === "queue")
        return hop((from) => {
          cancelRunWait();
          leave(from);
          reveal("flow");
          landOn("#pane-flow-title");
        });
      const thread = r.thread;
      const ticket = thread && (r.kind === "ticket" || r.kind === "worker") ? (tree ?? []).find((t) => (t as { thread?: unknown } | null)?.thread === thread) : undefined;
      if (thread && ticket) {
        const label = r.kind === "ticket" ? r.label : String((ticket as { label?: unknown }).label ?? "its ticket");
        return {
          word: "Follow work",
          said: r.kind === "ticket" ? r.said : `Follow ${r.issue} under ticket ${label}, where worker ${r.label} is starting`,
          go: (from) => inspect({ kind: "ticket", key: thread, worker: r.worker }, from?.closest(".insp") ? null : from),
        };
      }
      return null;
    },
    [inspect, close, store, tree, cards, say, goCard, askJump, runJump, markRun, reveal],
  );
}

export function routeLink(r: RouteView): { href: string; t3: boolean } | null {
  if (r.href) return { href: r.href, t3: false };
  if (r.t3 && r.kind !== "card" && r.kind !== "run" && r.kind !== "queue") return { href: r.t3, t3: true };
  return null;
}

export const STALE_SAID = "It changed while you were here. Move away to see it now.";

export interface RouteShape {
  el: "button" | "a" | "text";
  word: string;
  said: string;
  target: string;
}

export function shapeOf(r: RouteView, hop: RouteHop | null): RouteShape {
  if (hop) return { el: "button", word: hop.word, said: hop.said, target: `hop:${r.kind}|${r.id ?? ""}|${r.thread ?? ""}|${r.worker ?? ""}` };
  const link = routeLink(r);
  if (link) return { el: "a", word: r.word, said: r.said, target: `${link.t3 ? "t3" : "href"}:${link.href}` };
  return { el: "text", word: r.label, said: r.said, target: `text:${r.kind}|${r.label}` };
}

export function RouteAct({
  i,
  route,
  className,
  stale = false,
  frozen = null,
}: {
  i: NewIssueView;
  route?: RouteView | null;
  className: string;
  stale?: boolean;
  frozen?: RouteShape | null;
}) {
  const toHop = useRouteGo();
  const r = route !== undefined ? route : evidenceRouteOf(i);
  if (!r) return null;
  const hop = toHop(r);
  const shape = stale && frozen ? frozen : shapeOf(r, hop);
  if (shape.el === "text")
    return (
      <span className="ni-route-t" data-route={r.kind} title={r.why || undefined}>
        {shape.word}
      </span>
    );
  if (stale) {
    const off = { className, "data-route": r.kind, "aria-label": `${shape.said}. ${STALE_SAID}`, "aria-disabled": true, title: STALE_SAID, onClick: (e: MouseEvent) => e.stopPropagation() };
    return shape.el === "button" ? (
      <button type="button" {...off}>
        <span className="route-w">{shape.word}</span>
      </button>
    ) : (
      <a role="link" {...off}>
        <span className="route-w">{shape.word}</span>
      </a>
    );
  }
  if (hop)
    return (
      <button
        type="button"
        className={className}
        data-route={r.kind}
        data-ask={r.kind === "card" ? r.id : r.kind === "run" && r.id ? `${RUN_ASK}${r.id}` : undefined}
        aria-label={shape.said}
        title={r.why || undefined}
        onClick={(e) => {
          e.stopPropagation();
          hop.go(e.currentTarget);
        }}
      >
        <span className="route-w">{shape.word}</span>
      </button>
    );
  const link = routeLink(r);
  if (link?.t3)
    return (
      <ThreadLink href={link.href} label={shape.said} className={className}>
        <span className="route-w">{shape.word}</span>
      </ThreadLink>
    );
  return (
    <a className={className} data-route={r.kind} href={link?.href} target="_blank" rel="noopener noreferrer" aria-label={shape.said} title={r.why || undefined}>
      <span className="route-w">{shape.word}</span>
    </a>
  );
}

export function CoverBadge({ c, label }: { c: IssueCover; label: string }) {
  const { inspect } = useInspector();
  const onBoard = useBoard((s) => !!c.ticketThread && (s.board?.tree ?? []).some((t) => (t as { thread?: unknown } | null)?.thread === c.ticketThread));
  const k = coverOf(c);
  if (!k) return null;
  const pill = <Mark state={k.mark} word={k.word} pill />;
  if (onBoard) {
    return (
      <button
        type="button"
        className="ni-cov-b"
        title={k.said}
        aria-label={`${k.said}. Follow work for ${label}`}
        onClick={(e) => {
          e.stopPropagation();
          inspect({ kind: "ticket", key: c.ticketThread, worker: c.thread || c.worker || null }, e.currentTarget.closest(".insp") ? null : e.currentTarget);
        }}
      >
        {pill}
      </button>
    );
  }
  const href = coverHref(c);
  return href ? (
    <a className="ni-cov-b" href={href} target="_blank" rel="noopener noreferrer" title={k.said} aria-label={k.said}>
      {pill}
    </a>
  ) : (
    <span className="ni-cov-b" title={k.said}>
      {pill}
    </span>
  );
}

type Act = (i: NewIssueView, step: IssueStep, said: string) => void;

export function flashMs(): number {
  return typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches ? 1500 : 4100;
}

interface RowProps {
  i: NewIssueView;
  labels: NewLabels;
  index: number;
  total: number;
  now: number;
  busy: readonly string[];
  act: Act;
  arrive: boolean;
  live: boolean;
  stale: boolean;
  frozen: RouteShape | null;
  shared: string | undefined;
  again: boolean;
  checked: boolean;
  failed: boolean;
  short: boolean;
  active: boolean;
  narrow: boolean;
  inCluster: boolean;
  severity: SeverityInfo;
  ageShape: AgeShape;
  cluster: DuplicateCluster | null;
  related: readonly RelatedTicket[];
  tickets: readonly Ticket[];
  cards: readonly PlacedCard[];
  rows: readonly NewIssueView[];
  kinds?: Readonly<Record<string, ReportKind>>;
  senseBy?: string | null;
  room: LaunchRoom | null;
  undo: UndoEntry | null;
  goneWords: ReadonlyMap<string, string>;
  onToggle: (id: string) => void;
  onActivate: (id: string | null) => void;
  onStep: (delta: -1 | 1) => void;
  onInspect: (i: NewIssueView, from: HTMLElement | null) => void;
  onUndo: (u: UndoEntry) => void;
  onClearUndo: () => void;
}

function sameDay(i: NewIssueView, before: NewIssueView | undefined, now: number): boolean {
  const said = (x: NewIssueView) => age((x.dismissed ? x.dismissedAt : x.at) ?? "", now);
  return !!before && /^\d+d$/.test(said(i)) && said(i) === said(before);
}

function RefText({ i, short }: { i: NewIssueView; short: boolean }) {
  const cut = short ? i.label.search(/[#!][^#!]*$/) : 0;
  if (cut <= 0) return <>{i.label}</>;
  return (
    <>
      <span className="ni-l-repo">{i.label.slice(0, cut)}</span>
      {i.label.slice(cut)}
    </>
  );
}

function Row({
  i,
  labels: L,
  index,
  total,
  now,
  busy,
  act,
  arrive,
  live,
  stale,
  frozen,
  again,
  checked,
  failed,
  short,
  shared,
  active,
  narrow,
  inCluster,
  severity,
  ageShape,
  cluster,
  related,
  tickets,
  cards,
  rows,
  kinds,
  senseBy,
  room,
  undo,
  goneWords,
  onToggle,
  onActivate,
  onStep,
  onInspect,
  onUndo,
  onClearUndo,
}: RowProps) {
  const { current, inspect } = useInspector();
  const target: InspectTarget = { kind: "new", key: i.id };
  const st = statusOf(i);
  const covers = coversOf(i);
  const why = rowWhy(i);
  const plain = st.word === "open" && !covers.length;
  const gh = safeUrl(i.url);
  const th = safeUrl(i.threadLink);
  const when = i.dismissed ? i.dismissedAt : i.at;
  const ago = when ? age(when, now) : "";
  const filed = minsSince(i.at, now);
  const local = i.dismissed ? i.dismissedAtLocal : i.atLocal;
  const launching = busy.includes(actKey(i.id, "launch"));
  const flipping = busy.includes(actKey(i.id, L.flipStep));
  const tip = [i.title, i.note].filter(Boolean).join("\n\n") || undefined;
  const topRelated = related[0] ?? null;

  const rowRef = useRef<HTMLDivElement>(null);
  const drag = useRef<{ id: number; x0: number; y0: number; active: boolean; dx: number } | null>(null);
  const [swipeDir, setSwipeDir] = useState<"launch" | "dismiss" | null>(null);

  const abandon = useCallback(() => {
    window.removeEventListener("pointerdown", abandon, true);
    drag.current = null;
    setSwipeDir(null);
    rowRef.current?.style.removeProperty("--swipe-x");
  }, []);
  useEffect(() => () => window.removeEventListener("pointerdown", abandon, true), [abandon]);
  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.pointerType !== "touch" || e.clientX < EDGE_PX || e.clientX > innerWidth - EDGE_PX || (e.target as HTMLElement).closest("a, button, input, label, .nf-deck")) return;
    if (!e.isPrimary) return;
    window.addEventListener("pointerdown", abandon, true);
    drag.current = { id: e.pointerId, x0: e.clientX, y0: e.clientY, active: false, dx: 0 };
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId) return;
    const dx = e.clientX - d.x0;
    const dy = e.clientY - d.y0;
    if (!d.active) {
      if (Math.abs(dy) > 12 && Math.abs(dy) > Math.abs(dx)) {
        abandon();
        return;
      }
      if (Math.abs(dx) < 16) return;
      d.active = true;
    }
    const allowRight = L.canLaunch && !stale && !launching;
    const clamped = Math.max(-SWIPE_MAX, Math.min(allowRight ? SWIPE_MAX : 0, dx));
    d.dx = clamped;
    rowRef.current?.style.setProperty("--swipe-x", `${clamped}px`);
    setSwipeDir(clamped > 24 ? "launch" : clamped < -24 ? "dismiss" : null);
  };
  const onPointerEnd = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId) return;
    const moved = d.active ? d.dx : 0;
    abandon();
    if (moved >= SWIPE_TRIGGER && L.canLaunch && !stale && !launching) {
      act(i, "launch", L.launchSaid);
    } else if (moved <= -SWIPE_TRIGGER && !flipping) {
      act(i, L.flipStep, L.flipSaid);
    }
  };

  const click = (e: MouseEvent<HTMLDivElement>) => {
    const el = e.target as HTMLElement;
    if (e.defaultPrevented || e.button !== 0 || el.closest("a, button, input, label, .nf-deck")) return;
    if (String(window.getSelection?.() ?? "")) return;
    const solo = !!e.currentTarget.closest(".solo-pane");
    if (solo && !active) {
      onActivate(i.id);
      return;
    }
    onActivate(i.id);
    const btn = e.currentTarget.querySelector<HTMLElement>(".ni-t");
    if (btn) inspect(target, btn);
  };

  return (
    <div
      ref={rowRef}
      role="listitem"
      className="ni-row peeks"
      data-key={i.id}
      data-active={active ? "true" : undefined}
      data-tier={severity.tier}
      data-kind={severity.kind}
      data-age-band={ageShape.band}
      data-clustered={inCluster ? "" : undefined}
      data-swipe={swipeDir ?? undefined}
      data-covered={covers.length ? "" : undefined}
      data-disposition={i.disposition}
      data-reason={i.reason}
      data-plain={plain ? "" : undefined}
      data-live={live ? "" : undefined}
      data-stale={stale ? "" : undefined}
      data-arrive={arrive ? "" : undefined}
      data-new={!i.dismissed && filed !== null && filed < DAY ? "" : undefined}
      data-selected={checked ? "true" : undefined}
      data-failed={failed ? "" : undefined}
      data-inspected={isInspected(current, target) ? "true" : undefined}
      onClick={click}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerEnd}
      onPointerCancel={abandon}
    >
      <label className="ni-pick" onClick={(e) => e.stopPropagation()}>
        <input type="checkbox" className="ni-chk" checked={checked} aria-label={`Select ${i.label}`} onChange={() => onToggle(i.id)} />
      </label>
      <div className="ni-sev-col">
        <ReportGlyph info={severity} />
      </div>
      <div className="ni-body">
        <div className="ni-2 peek-line">
          <span className="ni-l" data-rest="" title={refOf(i)}>
            {gh ? (
              <a href={gh} target="_blank" rel="noopener noreferrer" aria-label={`Open issue ${i.label} ${onForge(gh)}`}>
                <RefText i={i} short={short} />
              </a>
            ) : (
              <RefText i={i} short={short} />
            )}
          </span>
          <span className="ni-when" data-rest="" data-band={ageShape.band}>
            <span className="sr">{i.dismissed ? "dismissed" : "filed"} </span>
            <span className="num" title={stamp(when) ?? local ?? undefined}>
              {ago ? again ? <span className="ni-again">{ago}</span> : <Ago text={ago} /> : clock(local)}
            </span>
          </span>
          <span className="ni-th" title={i.threadTitle ?? undefined}>
            {th ? (
              <ThreadLink href={th} label={`Open the thread that filed ${i.label}`} title={i.threadTitle || "Open filing thread"}>
                <Icon name="discuss" />
                <span className="ni-th-t">{i.threadTitle || "filing thread"}</span>
              </ThreadLink>
            ) : i.threadTitle ? (
              i.threadTitle
            ) : (
              "thread unknown"
            )}
          </span>
        </div>
        <div className="ni-1">
          <button
            type="button"
            className="ni-t"
            title={tip}
            aria-label={`Inspect ${i.label}${i.title ? `: ${i.title}` : ""}`}
            onClick={(e) => {
              const solo = !!e.currentTarget.closest(".solo-pane");
              if (solo && !active && e.detail > 0) {
                onActivate(i.id);
                return;
              }
              onActivate(i.id);
              inspect(target, e.currentTarget);
            }}
          >
            {i.title ? <TaskTitle text={i.title} shared={shared} /> : "Inspect"}
          </button>
          <span className="ni-tags">
            {severity.shortCue && plain ? (
              <span className="ni-cue" data-tier={severity.tier} data-topic={severity.shortCue === "billing?" ? "" : undefined} title={severity.reason}>
                {severity.shortCue}
              </span>
            ) : null}
            {cluster && !inCluster ? (
              <span className="ni-sim-chip" title={`Similar title to ${plural(cluster.size - 1, "other report")} ${cluster.repo ? `in ${cluster.repo}` : "across repositories"}`}>
                <SimilarGlyph />
                <span>{cluster.size} similar</span>
              </span>
            ) : null}
            {live ? (
              <span className="ni-live" title="Arrived live during this session">
                Live
              </span>
            ) : null}
            <span className="ni-st" title={why ?? undefined}>
              <Mark state={st.mark} word={st.word} pill={i.disposition !== "triage"} />
            </span>
            {why ? (
              <span className="ni-why" title={why}>
                <span className="ni-why-t">{why}</span>
              </span>
            ) : null}
            {covers.length ? (
              <span className="ni-cov">
                {covers.map((c) => (
                  <CoverBadge key={`${c.kind}:${c.thread}`} c={c} label={i.label} />
                ))}
              </span>
            ) : topRelated ? (
              <span
                className="ni-rel-chip"
                title={`Possible overlap (guess): ${related.length} active ${related.length === 1 ? "ticket" : "tickets"} in ${i.repo} sharing "${(topRelated.sharedWords.length ? topRelated.sharedWords : topRelated.shared).map((w) => w.toLowerCase()).join(", ")}" (${topRelated.ticket.label}: ${titleOf(topRelated.ticket)}). Not confirmed coverage.`}
              >
                <Glyph state={topRelated.state} />
                <span>
                  <span className="sr">Possible overlap, {overlapWord(topRelated.state)}: </span>
                  {topRelated.ticket.label}
                  {related.length > 1 ? ` +${related.length - 1}` : ""}
                  {topRelated.sharedWords[0] ? ` · ${topRelated.sharedWords[0].toLowerCase()}?` : topRelated.shared[0] ? ` · ${topRelated.shared[0]}?` : ""}
                </span>
              </span>
            ) : null}
          </span>
        </div>
      </div>
      <div className="ni-acts">
        {L.primary === "route" ? (
          <RouteAct i={i} route={L.route} className="ni-btn" stale={stale} frozen={frozen} />
        ) : L.primary === "review" ? (
          <button
            type="button"
            className="ni-btn"
            aria-label={stale ? `${L.reviewSaid}. ${STALE_SAID}` : L.reviewSaid}
            aria-disabled={stale || undefined}
            title={stale ? STALE_SAID : why ?? undefined}
            onClick={(e) => {
              e.stopPropagation();
              if (!stale) inspect(target, e.currentTarget);
            }}
          >
            {L.review}
          </button>
        ) : L.primary === "launch" ? (
          <button
            type="button"
            className="ni-btn"
            aria-label={stale ? `${L.launchSaid}. ${STALE_SAID}` : L.launchSaid}
            aria-disabled={launching || stale || undefined}
            title={stale ? STALE_SAID : room?.detail ?? why ?? undefined}
            onClick={(e) => {
              e.stopPropagation();
              if (!launching && !stale) act(i, "launch", L.launchSaid);
            }}
          >
            {launching ? "Launching..." : <Cue icon="resume" word={L.launch} rest />}
          </button>
        ) : null}
        <button
          type="button"
          className="ni-btn"
          data-quiet=""
          aria-label={L.flipSaid}
          aria-disabled={flipping || undefined}
          onClick={(e) => {
            e.stopPropagation();
            if (!flipping) act(i, L.flipStep, L.flipSaid);
          }}
        >
          <Cue icon={i.dismissed ? "restore" : "dismiss"} word={L.flip} rest />
        </button>
      </div>
      {narrow && active ? (
        <div className="ni-inline-deck">
          <TriageFocus
            item={i}
            labels={L}
            index={index}
            total={total}
            rows={rows}
            kinds={kinds}
            senseBy={senseBy}
            now={now}
            busy={busy}
            stale={stale}
            frozen={frozen}
            severity={severity}
            ageShape={ageShape}
            cluster={cluster}
            related={related}
            tickets={tickets}
            cards={cards}
            room={room}
            undo={undo}
            gone={goneWords}
            inline
            onAct={act}
            onStep={onStep}
            onSelectId={(id) => onActivate(id)}
            onCollapse={() => onActivate(null)}
            onInspect={onInspect}
            onUndo={onUndo}
            onClearUndo={onClearUndo}
          />
        </div>
      ) : null}
    </div>
  );
}

interface Spot {
  key: string;
  index: number;
}

interface FrozenRow {
  labels: NewLabels;
  route: RouteShape | null;
}

interface ShownRow {
  i: NewIssueView;
  gone: boolean;
  now: string | null;
  stale: boolean;
  labels: NewLabels;
  frozen: RouteShape | null;
}

interface ShownGroup {
  id: string;
  name: string;
  rows: ShownRow[];
}

interface Held {
  key: string;
  groups: NewGroup[];
  open: readonly NewIssueView[];
  dismissed: readonly NewIssueView[];
  tickets: readonly Ticket[];
  cards: readonly PlacedCard[];
  loose: readonly JsonValue[];
  routes: ReadonlyMap<string, RouteShape | null>;
  counts: Record<NewShow, number>;
  globalCounts: Record<NewShow, number>;
  frozen: ReadonlyMap<string, FrozenRow>;
  flip: boolean;
  gone: number;
  at: number;
}

interface Judged {
  hold: Held;
  related: ReadonlyMap<string, RelatedTicket[]>;
  kinds: Readonly<Record<string, ReportKind>> | undefined;
  by: string | undefined;
  tickets: readonly Ticket[];
  cards: readonly PlacedCard[];
}

interface BatchFailureItem {
  id: string;
  label: string;
  error: string;
}

interface BatchFailState {
  step: "dismiss" | "restore";
  failed: BatchFailureItem[];
}

interface BatchDoneState {
  step: "dismiss" | "restore";
  items: Array<{ id: string; label: string }>;
}

function mergeBatchItems(
  prev: readonly { id: string; label: string }[],
  add: readonly { id: string; label: string }[],
): Array<{ id: string; label: string }> {
  const seen = new Set(prev.map((x) => x.id));
  const out = [...prev];
  for (const item of add) {
    if (!seen.has(item.id)) {
      seen.add(item.id);
      out.push(item);
    }
  }
  return out;
}

function GoneRow({ i, text, outcome, height }: { i: NewIssueView; text: string; outcome: "launched" | "dismissed" | "restored" | "gone"; height: number | undefined }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    if (height) el.style.setProperty("--gone-h", `${height}px`);
    else el.style.removeProperty("--gone-h");
  }, [height]);
  return (
    <div ref={ref} role="listitem" className="ni-row ni-gone" data-key={i.id} data-gone="" data-outcome={outcome} tabIndex={-1}>
      {outcome === "launched" ? (
        <span className="ni-gone-mark s-launch">
          <Glyph state="launch" />
        </span>
      ) : outcome === "restored" ? (
        <span className="ni-gone-mark s-done">
          <Glyph state="done" />
        </span>
      ) : null}
      <span className="ni-gone-t">{text}</span>
    </div>
  );
}

interface RowRun {
  cluster: DuplicateCluster | null;
  rows: ShownRow[];
}

function segmentRuns(rows: readonly ShownRow[], byIssue: ReadonlyMap<string, DuplicateCluster>, groupClusters: boolean): RowRun[] {
  if (!groupClusters) return rows.map((r) => ({ cluster: null, rows: [r] }));
  const runs: RowRun[] = [];
  for (const r of rows) {
    const c = !r.gone ? (byIssue.get(r.i.id) ?? null) : null;
    const prev = runs[runs.length - 1];
    if (c && prev?.cluster?.id === c.id) {
      prev.rows.push(r);
    } else {
      runs.push({ cluster: c, rows: [r] });
    }
  }
  return runs.map((run) => (run.cluster && run.rows.length < 2 ? { cluster: null, rows: run.rows } : run));
}

export function NewIssues() {
  const now = useNow(AGE_TICK_MS);
  const board = useBoard((s) => s.board);
  const busy = useBoard((s) => s.issueBusy);
  const liveNewIssues = useBoard((s) => s.liveNewIssues);
  const liveIds = useMemo(() => new Set(liveNewIssues), [liveNewIssues]);
  const store = useBoardStore();
  const filter = useBoardFilter();
  const { inspect } = useInspector();
  const keysOn = useShortcutsOn();
  const [dismissed, setDismissed] = useNewView();
  const [show, setShowMem] = useNewShow();
  const sense = useSense();
  const [picked, setByMem] = usePaneMemory<NewBy | null>("new:by", INITIAL_BY);
  const [err, setErr] = usePaneMemory<string | null>("new:error", null);
  const [said, setSaid] = useState("");
  const [selected, setSelected] = useState<ReadonlySet<string>>(() => new Set());
  const [activeId, setActiveId] = useState<string | null | undefined>(undefined);
  const [selectMode, setSelectMode] = useState(false);
  const [singleUndo, setSingleUndo] = useState<UndoEntry | null>(null);
  const [revealed, setRevealed] = useState<readonly string[]>([]);
  const pinned = useRef<{ hold: Held; id: string } | null>(null);
  const lately = useRef<{ active: string | null; visible: ReadonlySet<string> }>({ active: null, visible: new Set() });
  const [narrow, setNarrow] = useState(false);
  const [batchBusy, setBatchBusy] = useState(false);
  const [batchFails, setBatchFails] = useState<{ dismiss: BatchFailState | null; restore: BatchFailState | null }>({ dismiss: null, restore: null });
  const [batchDone, setBatchDone] = useState<BatchDoneState | null>(null);
  const toHop = useRouteGo();
  const pane = useRef<HTMLDivElement>(null);
  const errFrom = useRef<HTMLElement | null>(null);
  const errBack: Back = () => [errFrom.current, rowIn(pane.current), pane.current?.querySelector<HTMLElement>(".ni-flip")];
  const spot = useRef<Spot | null>(null);
  const toward = useRef<Element | null>(null);
  const flipFocus = useRef(false);
  const arrivedFocus = useRef<string | null>(null);
  const batchFocus = useRef<"done" | "fail:dismiss" | "fail:restore" | "list" | null>(null);
  const barsRef = useRef<HTMLDivElement>(null);
  const lastBarsH = useRef(0);
  const heldBarsH = useRef(0);
  const heights = useRef(new Map<string, number>());
  const flashed = useRef<Set<string> | null>(null);
  const arriving = useRef(new Set<string>());
  const [, bump] = useReducer((n: number) => n + 1, 0);
  const timers = useRef<number[]>([]);
  useEffect(() => () => timers.current.forEach((t) => window.clearTimeout(t)), []);
  const held = useRef<Held | null>(null);
  const scroll = usePaneScroll(`new:scroll:${dismissed ? "dismissed" : "new"}`);
  const doneWord = useRef(new Map<string, string>());
  const doneStep = useRef(new Map<string, IssueStep>());
  const landedDismissed = useRef(new Set<string>());
  const landedSingle = useRef(false);
  const [pointerIn, setPointerIn] = useState(false);
  const [focusIn, setFocusIn] = useState(false);

  const tickets = useMemo(() => ticketsOf(board?.tree ?? []), [board?.tree]);
  const cards = useAttention()?.due ?? NO_CARDS;
  const room = useMemo(() => launchRoomOf(board?.capacity), [board?.capacity]);

  const open = board?.newIssues ?? NO_ISSUES;
  const gone = board?.dismissedIssues ?? NO_ISSUES;
  const all = dismissed ? gone : open;
  const globalCounts = useMemo(() => showCounts(open), [open]);
  const matched = useMemo(() => (filter.on ? all.filter((i) => filter.newIssue(i)) : all), [all, filter]);
  const counts = useMemo(() => showCounts(matched), [matched]);
  const list = useMemo(() => (dismissed ? matched : matched.filter((i) => inShow(i, show))), [matched, dismissed, show]);
  const sorted = !!sense && list.some((i) => sense.reports[i.id]);
  const isHeld = pointerIn || focusIn;
  const kindOn = useRef(sorted);
  if (!isHeld) kindOn.current = sorted;
  const by: NewBy = kindOn.current ? (picked ?? "kind") : picked === "kind" || !picked ? "repo" : picked;

  const rawGroups = useMemo(() => newGroups(list, by, sense?.reports), [list, by, sense]);
  const clusters = useMemo(() => clusterSimilar(list), [list]);
  const groups = useMemo(
    () => arrangeGroups(rawGroups, { by, clusters, kinds: sense?.reports, now }),
    [rawGroups, by, clusters, sense, now],
  );

  const shapeKey = `${by}|${dismissed}|${dismissed ? "" : show}|${filter.sig}`;
  const openById = useMemo(() => new Map(open.map((i) => [i.id, i])), [open]);
  const goneById = useMemo(() => new Map(gone.map((i) => [i.id, i])), [gone]);
  const nowById = dismissed ? goneById : openById;

  const shapeOn = (r: RouteView | null): RouteShape | null => (r ? shapeOf(r, toHop(r)) : null);
  const loose = board?.loosePrs ?? NO_LOOSE;
  const labelsFor = (i: NewIssueView) => labelsOn(i, { tickets, cards, loose });
  const shapeFor = (i: NewIssueView) => shapeOn(labelsFor(i).route);
  const freezeRow = (i: NewIssueView): FrozenRow => ({ labels: labelsFor(i), route: shapeFor(i) });
  const snap = (): Held => ({
    key: shapeKey,
    groups,
    open,
    dismissed: gone,
    tickets,
    cards,
    loose,
    routes: new Map(open.map((i) => [i.id, shapeFor(i)] as const)),
    counts,
    globalCounts,
    frozen: new Map(groups.flatMap((g) => g.rows).map((i) => [i.id, freezeRow(i)] as const)),
    flip: gone.length > 0 || dismissed,
    gone: gone.length,
    at: now,
  });
  if (!isHeld || held.current?.key !== shapeKey) {
    held.current = snap();
    heldBarsH.current = 0;
  } else {
    heldBarsH.current = Math.max(heldBarsH.current, lastBarsH.current);
  }
  const holding = held.current.groups !== groups;
  const hold = held.current;
  const tally = hold.counts;
  const globalTally = hold.globalCounts;
  const heldRows = useMemo(() => hold.groups.flatMap((g) => g.rows), [hold.groups]);
  const clearShortcuts = !dismissed && show === "triage" && !filter.on && !heldRows.length;
  const heldIds = new Set(heldRows.map((i) => i.id));
  const sortedIds = clearShortcuts ? new Set([...hold.open, ...hold.dismissed].map((i) => i.id)) : null;
  const listing = groups.some((g) => g.rows.length > 0);
  const waiting = holding
    ? [...groups.flatMap((g) => g.rows.filter((i) => !heldIds.has(i.id))), ...(sortedIds && !listing ? open.filter((i) => !sortedIds.has(i.id)) : [])].map((i) => i.id)
    : [];
  const arrived = waiting.length;
  const waitingLive = waiting.filter((id) => liveIds.has(id));
  const waitingEntered = arrived - waitingLive.length;
  const showArrived = () => {
    held.current = snap();
    arrivedFocus.current = waiting[0] ?? null;
    setRevealed(waiting);
    bump();
  };
  const shown: ShownGroup[] = held.current.groups.map((g) => ({
    id: g.id,
    name: g.name,
    rows: g.rows.map((old) => {
      const cur = nowById.get(old.id);
      const left = !!cur && !dismissed && !inShow(cur, show);
      const frozen = hold.frozen.get(old.id) ?? { labels: labelsFor(old), route: null };
      const stale =
        isHeld &&
        !!cur &&
        !left &&
        (cur.disposition !== old.disposition ||
          cur.reason !== old.reason ||
          Boolean(cur.github?.stale) !== Boolean(old.github?.stale) ||
          JSON.stringify(cur.route) !== JSON.stringify(old.route) ||
          labelsFor(cur).primary !== frozen.labels.primary ||
          JSON.stringify(shapeFor(cur)) !== JSON.stringify(frozen.route) ||
          JSON.stringify(shapeFor(old)) !== JSON.stringify(frozen.route));
      const leftWord = left ? (show === "unverified" ? statusOf(cur).word : DISPOSITION_MARK[cur.disposition][1]) : null;
      return { i: holding || !cur || left ? old : cur, gone: !cur || left, now: leftWord, stale, labels: frozen.labels, frozen: frozen.route };
    }),
  }));

  const heldClusters = useMemo(() => clusterSimilar(heldRows), [heldRows]);
  const shared = useMemo(() => sharedStarts(heldRows), [heldRows]);
  const allShown = shown.flatMap((g) => g.rows);
  const visibleShown = allShown.filter((r) => !r.gone);
  const stepFor = (id: string) => {
    const step = doneStep.current.get(id);
    return dismissed === (step === "restore") ? step : undefined;
  };
  const wordFor = (r: ShownRow) => (stepFor(r.i.id) ? doneWord.current.get(r.i.id) : undefined) ?? r.now ?? (dismissed ? "restored" : "gone");
  const goneWords = new Map(allShown.filter((r) => r.gone).map((r) => [r.i.id, wordFor(r)]));
  const visibleRows = visibleShown.map((r) => r.i);
  const visibleIndexById = useMemo(() => new Map(visibleRows.map((r, idx) => [r.id, idx] as const)), [visibleRows]);
  const shownIds = new Set(shown.flatMap((g) => g.rows.map((r) => r.i.id)));
  const visibleSelected = visibleRows.filter((i) => selected.has(i.id));
  const batchStep: "dismiss" | "restore" = dismissed ? "restore" : "dismiss";
  const eligibleSelected = visibleSelected.filter((i) => !batchBusyFor(busy, i.id, batchStep));
  const busySelectedCount = visibleSelected.length - eligibleSelected.length;
  const hiddenSelectedCount = [...selected].filter((id) => !shownIds.has(id) && nowById.has(id)).length;
  const failedIds = useMemo(
    () => new Set((dismissed ? batchFails.restore : batchFails.dismiss)?.failed.map((f) => f.id) ?? []),
    [batchFails, dismissed],
  );

  const pinnedId = isHeld && pinned.current?.hold === hold ? pinned.current.id : null;
  const shownAs = (id: string | null | undefined) => (id ? allShown.find((r) => r.i.id === id && (isHeld || !r.gone)) : undefined);
  const resolvedActive = activeId === null && narrow ? null : (shownAs(activeId) ?? shownAs(pinnedId) ?? visibleShown[0] ?? null);
  pinned.current = resolvedActive ? { hold, id: resolvedActive.i.id } : null;
  const activeIdx = !resolvedActive ? 0 : resolvedActive.gone ? allShown.slice(0, allShown.indexOf(resolvedActive)).filter((r) => !r.gone).length : (visibleIndexById.get(resolvedActive.i.id) ?? 0);

  const liveRelated = useMemo(() => {
    const map = new Map<string, RelatedTicket[]>();
    for (const r of heldRows) map.set(r.id, relatedWorkOf(r, tickets, cards));
    return map;
  }, [heldRows, tickets, cards]);
  const judged = useRef<Judged | null>(null);
  if (!pointerIn || judged.current?.hold !== hold) judged.current = { hold, related: liveRelated, kinds: sense?.reports, by: sense?.by, tickets, cards };
  const J = judged.current!;

  const ready = !!board;
  useLayoutEffect(() => {
    const el = pane.current;
    if (!el) return;
    const measure = () => {
      const box = el.closest<HTMLElement>(".pane") ?? el;
      const w = box.getBoundingClientRect().width;
      setNarrow(w > 0 && w < SPLIT_MIN);
    };
    measure();
    if (typeof ResizeObserver !== "function") return;
    const ro = new ResizeObserver(measure);
    ro.observe(el.closest<HTMLElement>(".pane") ?? el);
    return () => ro.disconnect();
  }, [ready]);

  useEffect(() => {
    setSelected((prev) => {
      let changed = false;
      const next = new Set<string>();
      for (const id of prev) {
        if (nowById.has(id)) next.add(id);
        else changed = true;
      }
      return changed ? next : prev;
    });
    setBatchFails((prev) => {
      const prune = (entry: BatchFailState | null, source: ReadonlyMap<string, NewIssueView>): BatchFailState | null => {
        if (!entry) return null;
        const still = entry.failed.filter((f) => source.has(f.id));
        if (still.length === entry.failed.length) return entry;
        return still.length ? { ...entry, failed: still } : null;
      };
      const nextDismiss = prune(prev.dismiss, openById);
      const nextRestore = prune(prev.restore, goneById);
      return nextDismiss === prev.dismiss && nextRestore === prev.restore ? prev : { dismiss: nextDismiss, restore: nextRestore };
    });
    setBatchDone((prev) => {
      if (!prev) {
        landedDismissed.current.clear();
        return null;
      }
      for (const item of prev.items) {
        if (goneById.has(item.id)) landedDismissed.current.add(item.id);
      }
      const still = prev.items.filter((item) => goneById.has(item.id) || !landedDismissed.current.has(item.id));
      if (still.length === prev.items.length) return prev;
      for (const id of [...landedDismissed.current]) {
        if (!still.some((item) => item.id === id)) landedDismissed.current.delete(id);
      }
      return still.length ? { ...prev, items: still } : null;
    });
    setSingleUndo((prev) => {
      if (!prev) {
        landedSingle.current = false;
        return null;
      }
      if (goneById.has(prev.id)) landedSingle.current = true;
      if (landedSingle.current && !goneById.has(prev.id)) {
        landedSingle.current = false;
        return null;
      }
      return prev;
    });
  }, [nowById, openById, goneById]);

  const toggleSelect = useCallback((id: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const selectVisible = () => {
    const ids = visibleRows.map((i) => i.id);
    setSelected(new Set(ids));
    setSaid(`Selected ${plural(ids.length, "visible report")}.`);
  };

  const clearSelection = () => {
    if (pane.current?.contains(document.activeElement) && document.activeElement?.closest(".ni-selbar")) batchFocus.current = "list";
    setSelected(new Set());
    setSelectMode(false);
    setSaid("Selection cleared.");
  };

  const stepActive = useCallback(
    (delta: -1 | 1, focusRow = false) => {
      if (!visibleRows.length) return;
      const step = resolvedActive?.gone && delta > 0 ? 0 : delta;
      const nextIdx = Math.max(0, Math.min(visibleRows.length - 1, activeIdx + step));
      const next = visibleRows[nextIdx];
      if (!next) return;
      setActiveId(next.id);
      const el = pane.current?.querySelector<HTMLElement>(`.ni-row[data-key="${CSS.escape(next.id)}"]`);
      el?.scrollIntoView?.({ block: "nearest" });
      if (focusRow && el) {
        if (!el.hasAttribute("tabindex")) el.tabIndex = -1;
        el.focus({ preventScroll: true });
      }
    },
    [visibleRows, resolvedActive, activeIdx],
  );

  const act = useCallback<Act>(
    (i, step, aria) => {
      setErr(null);
      errFrom.current = activeEl();
      const idx = visibleIndexById.get(i.id);
      const after = idx === undefined ? [] : [...visibleRows.slice(idx + 1), ...visibleRows.slice(0, idx).reverse()].map((r) => r.id);
      store.issueAction({ kind: step, id: i.id }).then(
        () => {
          doneWord.current.set(i.id, DONE_WORD[step].toLowerCase());
          doneStep.current.set(i.id, step);
          const next = after.find((id) => lately.current.visible.has(id));
          if (next && lately.current.active === i.id) setActiveId(next);
          if (step === "dismiss") {
            const goneNow = new Set((store.getState().board?.dismissedIssues ?? []).map((x) => x.id));
            landedSingle.current = goneNow.has(i.id);
            setSingleUndo({ id: i.id, label: i.label, title: i.title });
          } else if (step === "restore") {
            setSingleUndo((prev) => (prev?.id === i.id ? null : prev));
          }
          setSelected((prev) => {
            if (!prev.has(i.id)) return prev;
            const next = new Set(prev);
            next.delete(i.id);
            return next;
          });
          setBatchFails((prev) => {
            const drop = (entry: BatchFailState | null): BatchFailState | null => {
              if (!entry) return null;
              const still = entry.failed.filter((f) => f.id !== i.id);
              return still.length === entry.failed.length ? entry : still.length ? { ...entry, failed: still } : null;
            };
            const nextDismiss = step === "dismiss" ? drop(prev.dismiss) : prev.dismiss;
            const nextRestore = step === "restore" ? drop(prev.restore) : prev.restore;
            return nextDismiss === prev.dismiss && nextRestore === prev.restore ? prev : { dismiss: nextDismiss, restore: nextRestore };
          });
          if (step === "restore") {
            setBatchDone((prev) => {
              if (!prev) return null;
              const left = prev.items.filter((x) => x.id !== i.id);
              return left.length ? { ...prev, items: left } : null;
            });
          }
          setSaid(`${DONE_WORD[step]} ${i.label}.`);
        },
        (e: unknown) => {
          const msg = errText(e) || `${aria} failed.`;
          setErr(msg);
          setSaid(msg);
        },
      );
    },
    [store, setErr, visibleIndexById, visibleRows],
  );

  const undoSingle = useCallback(
    (u: UndoEntry) => {
      if (store.getState().issueBusy.includes(actKey(u.id, "restore"))) return;
      setErr(null);
      store.issueAction({ kind: "restore", id: u.id }).then(
        () => {
          doneWord.current.set(u.id, "restored");
          doneStep.current.set(u.id, "restore");
          setSingleUndo(null);
          setActiveId(u.id);
          setSaid(`Restored ${u.label}.`);
        },
        (e: unknown) => {
          const msg = errText(e) || `Restore ${u.label} failed.`;
          setErr(msg);
          setSaid(msg);
        },
      );
    },
    [store, setErr],
  );

  const runBatch = useCallback(
    async (step: "dismiss" | "restore", targets: readonly { id: string; label: string }[], opts?: { mergeDone?: boolean }) => {
      if (!targets.length || batchBusy) return;
      const inFlight = store.getState().issueBusy;
      const runnable = targets.filter((t) => !batchBusyFor(inFlight, t.id, step));
      if (!runnable.length) {
        setSaid(`Selected ${plural(targets.length, "report")} already in progress.`);
        return;
      }
      const fromPane = !!pane.current?.contains(document.activeElement);
      setBatchBusy(true);
      setErr(null);
      errFrom.current = activeEl();
      const outcomes = await Promise.allSettled(runnable.map((t) => store.issueAction({ kind: step, id: t.id })));
      const succeeded: Array<{ id: string; label: string }> = [];
      const failed: BatchFailureItem[] = [];
      outcomes.forEach((res, idx) => {
        const t = runnable[idx]!;
        if (res.status === "fulfilled") {
          doneWord.current.set(t.id, DONE_WORD[step].toLowerCase());
          doneStep.current.set(t.id, step);
          succeeded.push(t);
        } else {
          failed.push({ id: t.id, label: t.label, error: errText(res.reason) || `${DONE_WORD[step]} failed` });
        }
      });
      const okIds = new Set(succeeded.map((s) => s.id));
      const failIds = new Set(failed.map((f) => f.id));
      const inCurrentView = (step === "restore") === dismissed;
      setSelected((prev) => {
        const next = new Set(prev);
        for (const id of okIds) next.delete(id);
        if (inCurrentView) {
          for (const id of failIds) next.add(id);
        }
        return next;
      });
      if (step === "dismiss") {
        setSingleUndo(null);
        if (succeeded.length) {
          const goneNow = new Set((store.getState().board?.dismissedIssues ?? []).map((x) => x.id));
          for (const s of succeeded) {
            if (goneNow.has(s.id)) landedDismissed.current.add(s.id);
            else landedDismissed.current.delete(s.id);
          }
          setBatchDone((prev) => ({
            step: "dismiss",
            items: opts?.mergeDone && prev ? mergeBatchItems(prev.items, succeeded) : succeeded,
          }));
        } else if (!opts?.mergeDone) {
          setBatchDone(null);
        }
      } else if (okIds.size) {
        setBatchDone((prev) => {
          if (!prev) return null;
          const left = prev.items.filter((x) => !okIds.has(x.id));
          return left.length ? { ...prev, items: left } : null;
        });
      }
      setBatchBusy(false);
      const activeNow = document.activeElement;
      const focusLostToBody = !activeNow || activeNow === document.body;
      const focusStillInPane = !!pane.current?.contains(activeNow);
      const keepFocus = focusStillInPane || (fromPane && focusLostToBody);
      const attemptedIds = new Set(runnable.map((t) => t.id));
      setBatchFails((prev) => {
        const existing = prev[step];
        const kept = existing ? existing.failed.filter((f) => !attemptedIds.has(f.id)) : [];
        const mergedFailed = [...kept, ...failed];
        if (!mergedFailed.length) {
          return existing ? { ...prev, [step]: null } : prev;
        }
        return {
          ...prev,
          [step]: {
            step,
            failed: mergedFailed,
          },
        };
      });
      if (failed.length) {
        if (keepFocus) batchFocus.current = step === "restore" ? "fail:restore" : "fail:dismiss";
        const verb = step === "dismiss" ? "Dismissed" : "Restored";
        const msg = succeeded.length
          ? `${verb} ${succeeded.length} of ${runnable.length}. ${plural(failed.length, "report")} failed and stayed actionable to retry.`
          : `Could not ${step} ${plural(failed.length, "report")}. Failed items remain actionable.`;
        setSaid(msg);
      } else {
        if (step === "dismiss") {
          if (keepFocus) batchFocus.current = "done";
          setSaid(`Dismissed ${plural(succeeded.length, "report")} locally. GitHub issues were not changed.`);
        } else {
          if (keepFocus) batchFocus.current = "list";
          setSaid(`Restored ${plural(succeeded.length, "report")} to Triage.`);
        }
      }
    },
    [batchBusy, dismissed, store, setErr],
  );

  const flip = useCallback(
    (next: boolean) => {
      flipFocus.current = !!pane.current?.contains(document.activeElement);
      spot.current = null;
      setSelected(new Set());
      setBatchFails({ dismiss: null, restore: null });
      setBatchDone(null);
      setSingleUndo(null);
      setSelectMode(false);
      setDismissed(next);
      setSaid(next ? "Showing dismissed issues." : "Showing triage.");
    },
    [setDismissed],
  );

  useEffect(() => {
    const doc = document;
    const sync = () => setFocusIn(!!pane.current?.contains(doc.activeElement));
    const later = () => setTimeout(sync, 0);
    const root = pane.current;
    let lifted: number | undefined;
    const enter = () => {
      window.clearTimeout(lifted);
      setPointerIn(true);
    };
    const down = (e: globalThis.PointerEvent) => {
      if (e.pointerType === "touch") enter();
    };
    const up = (e: globalThis.PointerEvent) => {
      if (e.pointerType !== "touch") return;
      window.clearTimeout(lifted);
      lifted = window.setTimeout(() => setPointerIn(false), TOUCH_MS);
    };
    const leave = (e: globalThis.PointerEvent) => {
      if (e.pointerType === "touch") up(e);
      else setPointerIn(false);
    };
    doc.addEventListener("focusin", sync);
    doc.addEventListener("focusout", later);
    root?.addEventListener("pointerenter", enter);
    root?.addEventListener("pointerleave", leave);
    root?.addEventListener("pointerdown", down);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
    return () => {
      window.clearTimeout(lifted);
      doc.removeEventListener("focusin", sync);
      doc.removeEventListener("focusout", later);
      root?.removeEventListener("pointerenter", enter);
      root?.removeEventListener("pointerleave", leave);
      root?.removeEventListener("pointerdown", down);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
  }, [ready]);

  useEffect(() => {
    if (board && dismissed && !gone.length && !(pointerIn || focusIn)) {
      flipFocus.current = !!pane.current?.contains(document.activeElement) || document.activeElement === document.body;
      setSelected(new Set());
      setBatchFails({ dismiss: null, restore: null });
      setDismissed(false);
    }
  }, [board, dismissed, gone.length, pointerIn, focusIn, setDismissed]);

  useLayoutEffect(() => {
    const root = pane.current;
    if (!root) return;
    const bh = barsRef.current?.getBoundingClientRect().height ?? 0;
    lastBarsH.current = bh;
    if (pointerIn || focusIn) heldBarsH.current = Math.max(heldBarsH.current, bh);
    if (barsRef.current) {
      if (heldBarsH.current) barsRef.current.style.setProperty("min-height", `${heldBarsH.current}px`);
      else barsRef.current.style.removeProperty("min-height");
    }
    for (const r of root.querySelectorAll<HTMLElement>(".ni-row[data-key]:not([data-gone])")) heights.current.set(r.dataset.key!, r.getBoundingClientRect().height);
    if (board) {
      const ids = [...board.newIssues, ...board.dismissedIssues].map((i) => i.id);
      if (!flashed.current) flashed.current = new Set(ids);
      const heldSet = new Set(waiting);
      const fresh = ids.filter((id) => liveIds.has(id) && !flashed.current!.has(id) && !heldSet.has(id));
      if (fresh.length) {
        for (const id of fresh) {
          flashed.current.add(id);
          arriving.current.add(id);
        }
        const t = window.setTimeout(() => {
          for (const id of fresh) arriving.current.delete(id);
          bump();
        }, flashMs());
        timers.current.push(t);
        bump();
      }
    }
    if (batchFocus.current) {
      const mode = batchFocus.current;
      batchFocus.current = null;
      const target =
        mode === "fail:dismiss"
          ? root.querySelector<HTMLElement>('.ni-batch-err[data-step="dismiss"] button:not([disabled])')
          : mode === "fail:restore"
            ? root.querySelector<HTMLElement>('.ni-batch-err[data-step="restore"] button:not([disabled])')
            : mode === "done"
              ? root.querySelector<HTMLElement>(".ni-done button:not([disabled])")
              : null;
      const fallback =
        target ??
        root.querySelector<HTMLElement>(OPENERS) ??
        root.querySelector<HTMLElement>(".ni-flip, .ni-empty button") ??
        root.querySelector<HTMLElement>('.ni-seg-btn[aria-pressed="true"]');
      fallback?.focus({ preventScroll: pointerIn });
      return;
    }
    if (arrivedFocus.current) {
      const id = arrivedFocus.current;
      arrivedFocus.current = null;
      const listEl = root.querySelector<HTMLElement>(".ni-list");
      if (listEl) listEl.scrollTop = 0;
      (root.querySelector<HTMLElement>(`.st-row[data-key="${CSS.escape(id)}"] .st-title`) ?? root.querySelector<HTMLElement>(OPENERS))?.focus();
      return;
    }
    if (flipFocus.current) {
      flipFocus.current = false;
      (root.querySelector<HTMLElement>(".ni-flip") ?? root.querySelector<HTMLElement>('.ni-seg-btn[aria-pressed="true"]'))?.focus();
      return;
    }
    const was = spot.current;
    const a = document.activeElement;
    if (!was || (a && a !== document.body && !(root.contains(a) && !shownEl(a)))) return;
    if (shownEl(toward.current) && !toward.current.matches("[data-off]")) return;
    const els = [...root.querySelectorAll<HTMLElement>(ROWS)];
    const same = els.find((r) => r.dataset.key === was.key);
    const next = same ?? els[Math.min(was.index, els.length - 1)];
    const to = (next && (next.querySelector<HTMLElement>(TITLES) ?? next)) ?? root.querySelector<HTMLElement>(".ni-flip, .ni-route") ?? root.querySelector<HTMLElement>('.ni-seg-btn[aria-pressed="true"]');
    if (to && to !== a) to.focus({ preventScroll: true });
  });

  const frozenRoute = (i: NewIssueView): RouteShape | null => {
    const was = hold.routes.get(i.id) ?? null;
    const cur = openById.get(i.id);
    return isHeld && was && cur && (cur.disposition !== i.disposition || JSON.stringify(shapeFor(cur)) !== JSON.stringify(was)) ? was : null;
  };
  const labelsNow = useRef(labelsFor);
  labelsNow.current = labelsFor;
  const changed = useRef<(id: string) => boolean>(() => false);
  changed.current = (id) => allShown.some((r) => r.i.id === id && r.stale) || (clearShortcuts && hold.open.some((i) => i.id === id && frozenRoute(i) !== null));

  const build = useCallback(
    (row: HTMLElement): MenuSpec | null => {
      const i = row.dataset.gone === undefined && row.dataset.key ? findNew(board, row.dataset.key) : null;
      if (!i) return null;
      const L = labelsNow.current(i);
      const gh = safeUrl(i.url);
      const th = safeUrl(i.threadLink);
      const ref = refOf(i);
      const opener = row.querySelector<HTMLElement>(TITLES) ?? row;
      const r = changed.current(i.id) ? null : L.route;
      const hop = r ? toHop(r) : null;
      const link = r && !hop ? routeLink(r) : null;
      const inspectItem =
        L.primary === "review"
          ? { id: "review", label: L.review, name: L.reviewSaid, run: () => inspect({ kind: "new", key: i.id }, opener) }
          : { id: "inspect", label: "Inspect", name: `Inspect ${i.label}`, run: () => inspect({ kind: "new", key: i.id }, opener) };
      const launchItem = L.canLaunch
        ? { id: "launch", label: L.launch, name: L.launchSaid, disabled: busy.includes(actKey(i.id, "launch")), run: () => act(i, "launch", L.launchSaid) }
        : null;
      return {
        label: `Actions for ${i.label}`,
        items: [
          inspectItem,
          gh ? { id: "forge", label: `Open ${onForge(gh)}`, href: gh, name: `Open issue ${i.label} ${onForge(gh)}` } : null,
          th ? { id: "thread", label: "Open filing thread", href: th, thread: true, name: `Open the thread that filed ${i.label}` } : null,
          "sep",
          r && hop ? { id: `route:${hop.said}`, label: hop.word, name: hop.said, run: () => hop.go(opener) } : null,
          r && link ? { id: `route:${link.href}`, label: r.word, name: r.said, href: link.href, thread: link.t3 || undefined } : null,
          launchItem,
          { id: "flip", label: L.flip, name: L.flipSaid, disabled: busy.includes(actKey(i.id, L.flipStep)), run: () => act(i, L.flipStep, L.flipSaid) },
          "sep",
          {
            id: "copy",
            label: "Copy reference",
            name: `Copy reference ${ref}`,
            run: () => {
              const fail = () => setSaid(`Could not copy ${ref}. It is ${ref}.`);
              try {
                navigator.clipboard.writeText(ref).then(() => setSaid(`Copied ${ref}.`), fail);
              } catch {
                fail();
              }
            },
          },
        ],
      };
    },
    [board, busy, act, inspect, toHop],
  );
  const [menuOn, menu] = useRowMenu(ROWS, build);
  const prevShape = useRef(shapeKey);
  const regrouped = prevShape.current !== shapeKey;
  prevShape.current = shapeKey;
  useGlide({ root: pane, rows: ".ni-row[data-key]", signature: `${shapeKey}|${shown.map((g) => `${g.id}:${g.rows.map((r) => r.i.id).join()}`).join("|")}`, paused: holding || regrouped });
  const offline = useBoard((s) => s.connection !== "live");
  const lastLiveAt = useBoard((s) => s.boardAt ?? s.offlineSince);
  const composer = useOptionalComposer();
  const clearFilter = useClearFilterAction();

  if (!board) return <p className="pane-note">Loading the board.</p>;

  const setBy = (b: NewBy) => {
    if (b === by) return;
    setByMem(b);
    storeBy(b);
    setSaid(`Triage grouped by ${NEW_BY_WORD[b]}.`);
  };
  const setShow = (v: NewShow) => {
    if (v === show) return;
    spot.current = null;
    setSelected(new Set());
    setBatchFails({ dismiss: null, restore: null });
    setBatchDone(null);
    setSingleUndo(null);
    setSelectMode(false);
    setShowMem(v);
    setSaid(`Showing ${SHOW_HEADING[v].toLowerCase()}.`);
  };

  const track = (e: FocusEvent<HTMLDivElement>) => {
    toward.current = null;
    if (!(e.target instanceof Node) || !e.currentTarget.contains(e.target)) return;
    const row = (e.target as HTMLElement).closest<HTMLElement>(ROWS);
    const els = [...(pane.current?.querySelectorAll<HTMLElement>(ROWS) ?? [])];
    if (row?.dataset.key) {
      spot.current = { key: row.dataset.key, index: els.indexOf(row) };
      if (row.matches(".ni-row:not([data-gone])") && e.target.matches(":focus-visible")) setActiveId(row.dataset.key);
    } else if (!(e.target as HTMLElement).closest(".nf-deck")) {
      spot.current = null;
    }
  };
  const untrack = (e: FocusEvent<HTMLDivElement>) => {
    const to = e.relatedTarget as Node | null;
    toward.current = to && e.currentTarget.contains(to) ? (to as Element) : null;
    if (to ? !e.currentTarget.contains(to) : shownEl(e.target)) spot.current = null;
  };

  const onPaneKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
    const target = e.target as HTMLElement | null;
    if (typingInto(target) || modalOpen() || chordOpen()) return;
    const key = e.key;
    if (!shortcutsOn()) return;
    if (key === "x") {
      const row = target?.closest<HTMLElement>(".ni-row[data-key]:not([data-gone])");
      if (!row?.dataset.key) return;
      e.preventDefault();
      if (narrow) setSelectMode(true);
      toggleSelect(row.dataset.key);
      return;
    }
    if (key === "u") {
      if (singleUndo) {
        e.preventDefault();
        undoSingle(singleUndo);
      } else if (batchDone && !batchBusy) {
        e.preventDefault();
        void runBatch("restore", batchDone.items);
      }
      return;
    }
    const sortedKey = key === "e" ? target?.closest<HTMLElement>(".st-row[data-key]:not([data-left])")?.dataset.key : undefined;
    const settled = sortedKey ? findNew(board, sortedKey) : null;
    if (settled) {
      const { flipStep, flipSaid } = newLabels(settled);
      e.preventDefault();
      if (!busy.includes(actKey(settled.id, flipStep))) act(settled, flipStep, flipSaid);
      return;
    }
    const inRow = target?.closest<HTMLElement>(".ni-row[data-key]:not([data-gone])")?.dataset.key;
    const aimed = inRow ? visibleShown.find((r) => r.i.id === inRow) : target?.closest(".nf-deck") ? resolvedActive : null;
    if (!aimed) return;
    if (aimed.gone && (key === "s" || key === "e")) return;
    const L = labelsFor(aimed.i);
    if (key === "s" && L.canLaunch && !aimed.stale && !busy.includes(actKey(aimed.i.id, "launch"))) {
      e.preventDefault();
      setActiveId(aimed.i.id);
      act(aimed.i, "launch", L.launchSaid);
    } else if (key === "e" && !busy.includes(actKey(aimed.i.id, L.flipStep))) {
      e.preventDefault();
      setActiveId(aimed.i.id);
      act(aimed.i, L.flipStep, L.flipSaid);
    } else if (target?.closest(".nf-deck") && (key === "j" || key === "k")) {
      e.preventDefault();
      stepActive(key === "j" ? 1 : -1);
    }
  };

  const toLane = (to: LaneTo, calm: boolean) => {
    if ("row" in to) setActiveId(to.row);
    const els = [...(pane.current?.querySelectorAll<HTMLElement>("group" in to ? ".ni-hd" : ".ni-row") ?? [])];
    const el = els.find((x) => ("group" in to ? x.dataset.group === to.group : x.dataset.key === to.row));
    if (!el) return;
    if (!el.hasAttribute("tabindex")) el.tabIndex = -1;
    el.scrollIntoView?.({ block: "start", behavior: calm ? "auto" : "smooth" });
    el.focus({ preventScroll: true });
  };

  const openInspect = (i: NewIssueView, from: HTMLElement | null) => inspect({ kind: "new", key: i.id }, from);

  const lanes = by === "newest" ? ageBandsOf(shown.flatMap((g) => g.rows), (r) => (r.i.dismissed ? r.i.dismissedAt : r.i.at), hold.at) : shown;
  const keyed = by !== "kind" || lanes.some((g) => g.id === "unsorted");
  const heading = dismissed ? "Dismissed issues" : "Triage";
  const word = NEW_SHOW_WORD[show];
  const liveInView = dismissed ? 0 : heldRows.filter((i) => liveIds.has(i.id)).length;
  const backlogInView = dismissed ? 0 : heldRows.length - liveInView;
  const liveNote = liveInView ? `${plural(liveInView, "live arrival")}${backlogInView ? ` · ${backlogInView} in backlog` : ""}` : "";

  const scopeParts: string[] = [];
  if (dismissed) {
    if (filter.on) scopeParts.push(`Showing ${heldRows.length} of ${hold.gone} dismissed matching filter`);
    else scopeParts.push(`Showing ${plural(hold.gone, "dismissed report")} · ${globalTally.triage} to triage globally`);
  } else if (filter.on) {
    if (show === "triage") scopeParts.push(`Showing ${tally.triage} of ${globalTally.triage} to triage matching filter (${plural(globalTally.all, "report")} total)`);
    else scopeParts.push(`Showing ${tally[show]} of ${globalTally[show]} ${word} matching filter · ${tally.triage} of ${globalTally.triage} to triage globally`);
  } else if (show !== "triage") {
    scopeParts.push(`Showing ${tally[show]} ${word} · ${globalTally.triage ? `${globalTally.triage} to triage globally` : "Triage is clear (0 to triage)"}`);
  }
  if (liveNote) scopeParts.push(liveNote);
  const scopeLine = scopeParts.join(" · ");

  const moreText = !arrived
    ? "99 changes"
    : waitingLive.length && waitingEntered
      ? `${arrived} changes`
      : waitingLive.length
        ? `${waitingLive.length} new`
        : `${waitingEntered} updated`;
  const moreLabel = !arrived
    ? undefined
    : waitingLive.length && waitingEntered
      ? `Show ${plural(waitingLive.length, "live arrival")} and ${plural(waitingEntered, "updated report")} in ${heading}`
      : waitingLive.length
        ? `Show ${plural(waitingLive.length, "live arrival")} in ${heading}`
        : `Show ${plural(waitingEntered, "updated report")} in ${heading}`;
  const activeFails = [batchFails.dismiss, batchFails.restore].filter((x): x is BatchFailState => x !== null);
  const hasBars = Boolean(scopeLine || visibleSelected.length || batchDone || activeFails.length || err);

  const empty = dismissed
    ? gone.length
      ? `No dismissed issues match the filter (${gone.length} dismissed globally).`
      : "No dismissed issues."
    : show === "triage"
      ? filter.on && globalCounts.triage
        ? `No triage reports match the filter (${globalCounts.triage} waiting globally).`
        : "No reports to triage."
      : filter.on && globalCounts[show]
        ? `No ${word} reports match the filter (${globalCounts[show]} ${word} globally).`
        : `No ${word} reports.`;

  const reports = clearShortcuts ? sortedReports(hold) : null;
  const listed = !!reports && (["look", "covered", "closed", "dismissed"] as const).some((p) => reports[p].length > 0);
  const leftWord = (i: NewIssueView): string | null => {
    if (i.dismissed) return goneById.has(i.id) ? null : openById.has(i.id) ? "Restored" : "Left the list";
    const cur = openById.get(i.id);
    if (cur) return cur.disposition === "triage" ? "Back to triage" : null;
    return goneById.has(i.id) ? "Dismissed" : "Left the list";
  };

  const activeItem = resolvedActive?.i ?? null;
  lately.current = { active: activeItem?.id ?? null, visible: new Set(visibleRows.map((r) => r.id)) };
  const activeSev = activeItem ? severityOf(activeItem, J.kinds?.[activeItem.id]) : null;
  const activeAge = activeItem ? ageShapeOf(activeItem.dismissed ? activeItem.dismissedAt : activeItem.at, now) : null;
  const activeCluster = activeItem ? (heldClusters.byIssue.get(activeItem.id) ?? null) : null;
  const activeRelated = activeItem ? (J.related.get(activeItem.id) ?? []) : [];

  const topControls = (
    <div className="ni-ctl">
      <button
        type="button"
        className="ni-btn ni-more"
        data-off={arrived ? undefined : ""}
        aria-hidden={arrived ? undefined : true}
        tabIndex={arrived ? undefined : -1}
        aria-label={moreLabel}
        onClick={arrived ? showArrived : undefined}
      >
        {moreText}
      </button>
      {dismissed ? null : (
        <div className="ni-seg ni-show" role="group" aria-label="Triage views">
          {NEW_SHOWS.map((v) => {
            const label = filter.on
              ? `${NEW_SHOW_LABEL[v]}, ${tally[v]} of ${globalTally[v]} matching filter`
              : `${NEW_SHOW_LABEL[v]}, ${plural(tally[v], "report")}`;
            const quiet = !filter.on && show !== v && tally[v] === 0;
            return (
              <button
                key={v}
                type="button"
                className="ni-seg-btn"
                data-show={v}
                data-zero={quiet ? "" : undefined}
                aria-pressed={show === v}
                aria-label={label}
                onClick={() => setShow(v)}
              >
                {NEW_SHOW_LABEL[v]}
                <span className={!filter.on && (show === v || !tally[v]) ? "sr" : "ni-seg-n num"}>{filter.on ? `${tally[v]}/${globalTally[v]}` : tally[v]}</span>
              </button>
            );
          })}
        </div>
      )}
      <div className="ni-ctl-end">
        <span className="ni-ctl-sep" aria-hidden="true" />
        <div className="ni-seg ni-by" role="group" aria-label="Group triage by">
          {NEW_BY.filter((b) => b !== "kind" || kindOn.current).map((b) => (
            <button
              key={b}
              type="button"
              className="ni-seg-btn"
              aria-label={NEW_BY_LABEL[b]}
              aria-pressed={by === b}
              title={b === "kind" && J.by ? `Sorted by ${J.by} from each title. It never changes a report's status.` : undefined}
              onClick={() => setBy(b)}
            >
              {b === "repo" ? "Repo" : b === "thread" ? "Thread" : NEW_BY_LABEL[b]}
            </button>
          ))}
        </div>
        {held.current.flip ? (
          <button
            type="button"
            className="ni-flip"
            aria-pressed={dismissed}
            aria-label={dismissed ? "Show triage" : `Show ${plural(held.current.gone, "dismissed issue")}`}
            onClick={() => flip(!dismissed)}
          >
            {dismissed ? "Show triage" : "Dismissed"}
            {dismissed ? null : <span className="ni-fn num">{held.current.gone}</span>}
          </button>
        ) : null}
        {narrow && visibleRows.length > 0 ? (
          <button
            type="button"
            className="ni-seg-btn ni-pick-toggle"
            aria-pressed={selectMode || visibleSelected.length > 0}
            onClick={() => {
              if (selectMode || visibleSelected.length > 0) clearSelection();
              else setSelectMode(true);
            }}
          >
            {selectMode || visibleSelected.length > 0 ? "Done" : "Select"}
          </button>
        ) : null}
      </div>
    </div>
  );

  return (
    <div
      ref={pane}
      className="ni-pane"
      data-view={dismissed ? "dismissed" : "open"}
      data-picking={visibleSelected.length || selectMode ? "" : undefined}
      onFocus={track}
      onBlur={untrack}
      onKeyDown={onPaneKey}
    >
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      <TriageLead groups={hold.groups} by={by} show={show} dismissed={dismissed} now={now} room={room} showRoom={narrow && !activeItem} onLane={toLane} clear={reports ? <SortedLead reports={reports} /> : null} right={topControls} />
      {hasBars || heldBarsH.current > 0 ? (
        <div ref={barsRef} className="ni-bars">
          {scopeLine ? (
            <p className="ni-scope" data-live-count={liveInView || undefined}>
              {scopeLine}
            </p>
          ) : null}
          {visibleSelected.length ? (
            <div className="ni-selbar" role="region" aria-label="Selection actions">
              <span className="ni-sel-info">
                {selectionScopeText(eligibleSelected.length ? eligibleSelected : visibleSelected, dismissed)}
                {busySelectedCount ? ` ${plural(busySelectedCount, "selected report")} already in progress and excluded.` : ""}
                {hiddenSelectedCount ? ` ${plural(hiddenSelectedCount, "selected report")} hidden by the filter and not included.` : ""}
              </span>
              <span className="ni-sel-acts">
                {visibleSelected.length < visibleRows.length ? (
                  <button type="button" className="ni-btn" data-quiet="" disabled={batchBusy} onClick={selectVisible}>
                    {`Select visible (${visibleRows.length})`}
                  </button>
                ) : null}
                <button
                  type="button"
                  className="ni-btn"
                  aria-disabled={batchBusy || !eligibleSelected.length || undefined}
                  aria-label={
                    dismissed
                      ? `Restore ${plural(eligibleSelected.length, "selected report")}`
                      : `Dismiss ${plural(eligibleSelected.length, "selected report")} locally`
                  }
                  onClick={() => {
                    if (!batchBusy && eligibleSelected.length)
                      void runBatch(
                        batchStep,
                        eligibleSelected.map((i) => ({ id: i.id, label: i.label })),
                      );
                  }}
                >
                  {batchBusy
                    ? dismissed
                      ? "Restoring..."
                      : "Dismissing..."
                    : !eligibleSelected.length
                      ? dismissed
                        ? "Restoring..."
                        : "Dismissing..."
                      : dismissed
                        ? `Restore ${eligibleSelected.length}`
                        : `Dismiss ${eligibleSelected.length} locally`}
                </button>
                <button type="button" className="ni-btn" data-quiet="" disabled={batchBusy} onClick={clearSelection}>
                  Clear selection
                </button>
              </span>
            </div>
          ) : null}
          {batchDone ? (
            <div className="ni-done" role="status">
              <span className="ni-done-text">
                {`Dismissed ${plural(batchDone.items.length, "report")} locally. GitHub issues were not changed.`}
              </span>
              <span className="ni-sel-acts">
                <button type="button" className="ni-btn" data-quiet="" disabled={batchBusy} onClick={() => void runBatch("restore", batchDone.items)}>
                  {`Restore ${batchDone.items.length}`}
                </button>
                {gone.length ? (
                  <button type="button" className="ni-btn" data-quiet="" onClick={() => flip(true)}>
                    Show dismissed
                  </button>
                ) : null}
                <button
                  type="button"
                  className="ni-btn"
                  data-quiet=""
                  onClick={() => {
                    if (pane.current?.contains(document.activeElement) && document.activeElement?.closest(".ni-done")) batchFocus.current = "list";
                    setBatchDone(null);
                  }}
                >
                  Close
                </button>
              </span>
            </div>
          ) : null}
          {activeFails.map((fail) => (
            <div key={fail.step} className="ni-err ni-batch-err" data-step={fail.step} role="alert">
              <div className="ni-err-body">
                <span className="ni-err-text">
                  {fail.step === "dismiss"
                    ? `${plural(fail.failed.length, "report")} could not be dismissed locally and stayed actionable:`
                    : `${plural(fail.failed.length, "report")} could not be restored and stayed actionable:`}
                </span>
                <ul className="ni-err-list">
                  {fail.failed.map((f) => (
                    <li key={f.id}>
                      <span className="ni-err-id">{f.label}</span>: {f.error}
                    </li>
                  ))}
                </ul>
              </div>
              <span className="ni-sel-acts">
                <button
                  type="button"
                  className="ni-btn"
                  disabled={batchBusy}
                  onClick={() =>
                    void runBatch(
                      fail.step,
                      fail.failed.map((f) => ({ id: f.id, label: f.label })),
                      { mergeDone: fail.step === "dismiss" },
                    )
                  }
                >
                  {`Retry failed (${fail.failed.length})`}
                </button>
                <button
                  type="button"
                  className="ni-btn"
                  data-quiet=""
                  onClick={() => {
                    if (pane.current?.contains(document.activeElement) && document.activeElement?.closest(".ni-batch-err")) batchFocus.current = "list";
                    setBatchFails((prev) => ({ ...prev, [fail.step]: null }));
                  }}
                >
                  Close
                </button>
              </span>
            </div>
          ))}
          {err ? <ErrStrip text={err} back={errBack} onClose={() => setErr(null)} /> : null}
        </div>
      ) : null}
      {singleUndo && (!activeItem || (narrow && resolvedActive?.gone && singleUndo.id === activeItem.id)) ? <UndoBar undo={singleUndo} keyed={keysOn} onUndo={undoSingle} onClose={() => setSingleUndo(null)} /> : null}
      {shown.some((g) => g.rows.length) ? (
        <div className="ni-work">
          <div className="ni-list-col">
            <div
              ref={scroll.ref}
              onScroll={scroll.onScroll}
              className="ni-list"
              role="list"
              aria-label={heading}
              data-held={holding ? "" : undefined}
              {...menuOn}
              onKeyDown={(e) => {
                menuOn.onKeyDown(e);
              }}
            >
            {lanes.map((g, at) => {
              const runs = segmentRuns(g.rows, heldClusters.byIssue, by !== "newest");
              let prevRow: NewIssueView | undefined;
              const renderRow = (r: ShownRow, inCluster: boolean) => {
                const before = prevRow;
                prevRow = r.i;
                if (r.gone) {
                  const step = stepFor(r.i.id);
                  const outcome = step === "launch" ? "launched" : step === "dismiss" ? "dismissed" : step === "restore" ? "restored" : "gone";
                  const wordDone = wordFor(r);
                  return (
                    <GoneRow
                      key={r.i.id}
                      i={r.i}
                      outcome={outcome}
                      height={heights.current.get(r.i.id)}
                      text={outcome === "launched" ? `${r.i.label} ${wordDone} · sent to work` : `${r.i.label} ${wordDone}`}
                    />
                  );
                }
                const sev = severityOf(r.i, J.kinds?.[r.i.id]);
                const ag = ageShapeOf(r.i.dismissed ? r.i.dismissedAt : r.i.at, now);
                const cl = heldClusters.byIssue.get(r.i.id) ?? null;
                const rel = J.related.get(r.i.id) ?? [];
                return (
                  <Row
                    key={r.i.id}
                    i={r.i}
                    labels={r.labels}
                    index={visibleIndexById.get(r.i.id) ?? 0}
                    total={visibleRows.length}
                    shared={shared.get(r.i.id)}
                    now={now}
                    busy={busy}
                    act={act}
                    arrive={arriving.current.has(r.i.id)}
                    live={!dismissed && liveIds.has(r.i.id)}
                    stale={r.stale}
                    frozen={r.frozen}
                    again={sameDay(r.i, before, now)}
                    checked={selected.has(r.i.id)}
                    failed={failedIds.has(r.i.id)}
                    short={by === "repo"}
                    active={resolvedActive?.i.id === r.i.id}
                    narrow={narrow}
                    inCluster={inCluster}
                    severity={sev}
                    ageShape={ag}
                    cluster={cl}
                    related={rel}
                    tickets={J.tickets}
                    cards={J.cards}
                    rows={visibleRows}
                    kinds={J.kinds}
                    senseBy={J.by}
                    room={room}
                    undo={singleUndo}
                    goneWords={goneWords}
                    onToggle={toggleSelect}
                    onActivate={setActiveId}
                    onStep={stepActive}
                    onInspect={openInspect}
                    onUndo={undoSingle}
                    onClearUndo={() => setSingleUndo(null)}
                  />
                );
              };
              const gCounts = groupMarkCounts(g.rows.map((r) => r.i), J.kinds);
              const kindTier = g.id === "broken" ? 2 : g.id === "experience" ? 1 : g.id === "upkeep" ? 0 : null;
              const said = by !== "kind" ? markCountWords(gCounts) : g.id === "broken" && gCounts.risky ? [`${gCounts.risky} risky`] : [];
              const next = lanes[at + 1];
              return (
                <Fragment key={g.id}>
                  {by !== "newest" || lanes.length > 1 ? (
                    <div role="listitem" className="ni-hd" data-group={g.id} aria-label={[g.name, plural(g.rows.length, "report"), ...said].join(", ")}>
                      {by === "kind" && kindTier !== null ? (
                        <span className="ni-hd-ico" data-tier={kindTier}>
                          <MarkShape tier={kindTier} small />
                        </span>
                      ) : null}
                      <span className="ni-hd-t">{g.name}</span>
                      <span className="ni-hd-n num">{g.rows.length}</span>
                      {by === "kind" && g.id === "broken" && gCounts.risky > 0 ? (
                        <span className="ni-hd-risky" aria-hidden="true">
                          <span className="ni-hd-sep">·</span>
                          <span className="ni-hd-ico" data-tier="3">
                            <MarkShape tier={3} small />
                          </span>
                          <span className="num">{gCounts.risky}</span> risky
                        </span>
                      ) : by !== "kind" ? (
                        <GroupMarkTally counts={gCounts} />
                      ) : null}
                      {next ? (
                        <button
                          type="button"
                          className="ni-hd-next"
                          title={`Go to ${next.name}`}
                          aria-label={`Go to ${next.name}, ${plural(next.rows.length, "report")}`}
                          onClick={() => toLane({ group: next.id }, still())}
                        >
                          <Icon name="next" small />
                        </button>
                      ) : null}
                    </div>
                  ) : null}
                  {runs.map((run) =>
                    run.cluster ? (
                      <div key={run.cluster.id} className="ni-cluster" data-cluster={run.cluster.id}>
                        <div className="ni-cluster-hd">
                          <SimilarGlyph />
                          <span>
                            {run.cluster.size} similar titles
                            {by === "repo" ? "" : run.cluster.repo ? ` · ${run.cluster.repo.split("/").pop()}` : " · across repositories"}
                          </span>
                        </div>
                        {run.rows.map((r) => renderRow(r, true))}
                      </div>
                    ) : (
                      <Fragment key={run.rows[0]!.i.id}>{run.rows.map((r) => renderRow(r, false))}</Fragment>
                    ),
                  )}
                </Fragment>
              );
            })}
            {narrow && keyed ? <MarkKey inList /> : null}
            </div>
            {!narrow && keyed ? <MarkKey /> : null}
          </div>
          {!narrow && activeItem && activeSev && activeAge ? (
            <div className="ni-side">
              <TriageFocus
                item={activeItem}
                labels={resolvedActive?.labels ?? labelsFor(activeItem)}
                index={activeIdx}
                total={visibleRows.length}
                rows={visibleRows}
                by={by}
                kinds={J.kinds}
                senseBy={J.by}
                now={now}
                busy={busy}
                stale={resolvedActive?.stale ?? false}
                frozen={resolvedActive?.frozen ?? null}
                severity={activeSev}
                ageShape={activeAge}
                cluster={activeCluster}
                related={activeRelated}
                tickets={J.tickets}
                cards={J.cards}
                room={room}
                undo={singleUndo}
                gone={goneWords}
                left={resolvedActive?.gone ? wordFor(resolvedActive) : null}
                onAct={act}
                onStep={stepActive}
                onSelectId={setActiveId}
                onInspect={openInspect}
                onUndo={undoSingle}
                onClearUndo={() => setSingleUndo(null)}
              />
            </div>
          ) : null}
        </div>
      ) : offline && !globalCounts.all && !gone.length ? (
        <CalmPlate
          kind="offline"
          size="compact"
          className="ni-empty"
          title="Offline. Triage unconfirmed."
          meta={offlineStamp(lastLiveAt)}
        />
      ) : filter.on ? (
        <CalmPlate
          kind="filtered"
          size="compact"
          className="ni-empty"
          title={empty}
          action={clearFilter}
        />
      ) : reports && listed ? (
        <SortedTriage reports={reports} live={{ now, busy, liveIds, arriving: arriving.current, revealed, menu: menuOn, leftWord, frozen: frozenRoute, onAct: act, onInspect: openInspect }} />
      ) : reports ? (
        <TriageStart onLaunch={composer ? (from) => composer.show("launch", from) : null} />
      ) : (
        <CalmPlate
          kind="empty"
          size="inline"
          icon="newIssues"
          className="ni-empty"
          title={empty}
          action={
            !dismissed && show !== "triage" && globalCounts.triage > 0
              ? { label: "To triage", count: globalCounts.triage, onClick: () => setShow("triage") }
              : dismissed && globalCounts.triage > 0
                ? { label: "Back to triage", count: globalCounts.triage, onClick: () => flip(false) }
                : null
          }
        />
      )}
      {menu}
    </div>
  );
}

export function useNewIssuesSummary(): PaneSummary {
  const board = useBoard((s) => s.board);
  const filter = useBoardFilter();
  const [dismissed] = useNewView();
  return useMemo(() => {
    if (!board) return { count: null, text: "Loading", urgency: null };
    if (dismissed) {
      const all = board.dismissedIssues;
      const n = filter.on ? all.filter((i) => filter.newIssue(i)).length : all.length;
      return {
        count: filter.count(n, all.length),
        text: !all.length ? "None dismissed" : filter.on ? (n ? `${n} of ${all.length} dismissed` : `0 of ${all.length} dismissed`) : `${n} dismissed`,
        urgency: null,
      };
    }
    const all = board.newIssues;
    const total = board.counts.newIssues;
    const n = filter.on ? all.filter((i) => i.disposition === "triage" && filter.newIssue(i)).length : total;
    const count = filter.count(n, total);
    if (!total) return { count, text: "Triage clear", urgency: null };
    if (filter.on) return { count, text: n ? `${n} of ${total} to triage` : `None match (${total} to triage)`, urgency: null };
    return { count, text: `${n} to triage`, urgency: null };
  }, [board, filter, dismissed]);
}
