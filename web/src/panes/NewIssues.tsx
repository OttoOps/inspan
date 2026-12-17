import { Fragment, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, type FocusEvent, type MouseEvent } from "react";
import type { IssueStep } from "../api/board";
import type { IssueCover } from "../api/generated/IssueCover";
import type { NewIssueView } from "../api/generated/NewIssueView";
import { useBoardFilter, useFilterController } from "../filter/FilterProvider";
import { onForge } from "../forge";
import { useRevealPane } from "../layout/nav";
import type { PaneSummary } from "../layout/registry";
import { useRowMenu, type MenuSpec } from "../shell/RowMenu";
import { useBoard, useBoardStore } from "../store/react";
import { safeStorage } from "../theme/prefs";
import { RUN_ASK, useAskJump, useRunJump, useRunOrigin } from "./AskLink";
import { AGE_TICK_MS, useNow } from "./hooks";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { ErrStrip } from "./FlowQueue";
import { activeEl, rowIn, type Back } from "./focusBack";
import { Mark } from "./Mark";
import { usePaneMemory, usePaneScroll } from "./memory";
import { age, safeUrl } from "./needs";
import { CardGo } from "./RefChip";
import { clock, stamp } from "../shell/time";
import {
  actKey,
  coverHref,
  coverOf,
  coversOf,
  DISPOSITION_MARK,
  DONE_WORD,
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
  findNew,
  refOf,
  routeOf,
  rowWhy,
  showCounts,
  type NewBy,
  type NewGroup,
  type NewShow,
  type RouteView,
} from "./newIssues";
import { ThreadLink } from "./NeedsYou";
import "./newIssues.css";

function storedBy(): NewBy {
  try {
    const v = safeStorage()?.getItem(NEW_BY_KEY);
    return NEW_BY.find((b) => b === v) ?? "repo";
  } catch {
    return "repo";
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
const SHOW_HEADING: Readonly<Record<NewShow, string>> = { triage: "New issues to triage", routed: "Routed new issues", closed: "Closed new issues", all: "New issues" };
const NO_ISSUES: readonly NewIssueView[] = [];

const shownEl = (el: Element | null | undefined): el is HTMLElement => el instanceof HTMLElement && el.isConnected && !el.closest("[hidden]");
const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function useNewView(): [boolean, (next: boolean) => void] {
  return usePaneMemory("new:dismissed", false);
}

export function useNewShow(): [NewShow, (next: NewShow) => void] {
  return usePaneMemory<NewShow>("new:show", "triage");
}

const SEEK_FRAMES = 20;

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
          word: `Inspect ${label}`,
          said: r.kind === "ticket" ? r.said : `Follow ${r.issue} under ticket ${label}, where worker ${r.label} is starting`,
          go: (from) => inspect({ kind: "ticket", key: thread, worker: null }, from?.closest(".insp") ? null : from),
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
}

export function shapeOf(r: RouteView, hop: RouteHop | null): RouteShape {
  if (hop) return { el: "button", word: hop.word, said: hop.said };
  if (routeLink(r)) return { el: "a", word: r.word, said: r.said };
  return { el: "text", word: r.label, said: r.said };
}

export function RouteAct({ i, className, stale = false, frozen = null }: { i: NewIssueView; className: string; stale?: boolean; frozen?: RouteShape | null }) {
  const toHop = useRouteGo();
  const r = routeOf(i);
  if (!r) return null;
  const hop = toHop(r);
  const shape = stale && frozen ? frozen : shapeOf(r, hop);
  if (shape.el === "text")
    return (
      <span className="ni-route-t" data-route={r.kind} title={i.why}>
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
        title={i.why}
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
    <a className={className} data-route={r.kind} href={link?.href} target="_blank" rel="noopener noreferrer" aria-label={shape.said} title={i.why}>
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
        aria-label={`${k.said}. Inspect it before launching ${label}`}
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

function Row({ i, now, busy, act, arrive, stale, frozen }: { i: NewIssueView; now: number; busy: readonly string[]; act: Act; arrive: boolean; stale: boolean; frozen: RouteShape | null }) {
  const { current, inspect } = useInspector();
  const target: InspectTarget = { kind: "new", key: i.id };
  const L = newLabels(i);
  const covers = coversOf(i);
  const why = rowWhy(i);
  const gh = safeUrl(i.url);
  const th = safeUrl(i.threadLink);
  const when = i.dismissed ? i.dismissedAt : i.at;
  const ago = when ? age(when, now) : "";
  const local = i.dismissed ? i.dismissedAtLocal : i.atLocal;
  const launching = busy.includes(actKey(i.id, "launch"));
  const flipping = busy.includes(actKey(i.id, L.flipStep));
  const tip = [i.title, i.note].filter(Boolean).join("\n\n") || undefined;
  const click = (e: MouseEvent<HTMLDivElement>) => {
    const el = e.target as HTMLElement;
    if (e.defaultPrevented || e.button !== 0 || el.closest("a, button")) return;
    if (String(window.getSelection?.() ?? "")) return;
    const btn = e.currentTarget.querySelector<HTMLElement>(".ni-t");
    if (btn) inspect(target, btn);
  };
  return (
    <div
      role="listitem"
      className="ni-row"
      data-key={i.id}
      data-covered={covers.length ? "" : undefined}
      data-disposition={i.disposition}
      data-stale={stale ? "" : undefined}
      data-arrive={arrive ? "" : undefined}
      data-inspected={isInspected(current, target) ? "true" : undefined}
      onClick={click}
    >
      <div className="ni-1">
        <span className="ni-l" title={refOf(i)}>
          {gh ? (
            <a href={gh} target="_blank" rel="noopener noreferrer" aria-label={`Open issue ${i.label} ${onForge(gh)}`}>
              {i.label}
            </a>
          ) : (
            i.label
          )}
        </span>
        <button type="button" className="ni-t" title={tip} aria-label={`Inspect ${i.label}${i.title ? `: ${i.title}` : ""}`} onClick={(e) => inspect(target, e.currentTarget)}>
          {i.title || "Inspect"}
        </button>
        {covers.length ? (
          <span className="ni-cov">
            {covers.map((c) => (
              <CoverBadge key={`${c.kind}:${c.thread}`} c={c} label={i.label} />
            ))}
          </span>
        ) : null}
      </div>
      <div className="ni-2">
        <span className="ni-when">
          {i.dismissed ? "dismissed" : "filed"}{" "}
          <span className="num" title={stamp(when) ?? local ?? undefined}>
            {ago || clock(local)}
          </span>
        </span>
        <span className="ni-th" title={i.threadTitle ?? undefined}>
          {th ? (
            <ThreadLink href={th} label={`Open the thread that filed ${i.label}`}>
              {i.threadTitle || "filing thread"}
            </ThreadLink>
          ) : i.threadTitle ? (
            i.threadTitle
          ) : (
            "thread unknown"
          )}
        </span>
        {why ? (
          <span className="ni-why" title={why}>
            <Mark state={DISPOSITION_MARK[i.disposition][0]} word="" />
            <span className="ni-why-t">{why}</span>
          </span>
        ) : null}
      </div>
      <div className="ni-acts">
        {i.dismissed ? null : !L.primary ? (
          <RouteAct i={i} className="ni-btn" stale={stale} frozen={frozen} />
        ) : (
          <button
            type="button"
            className="ni-btn"
            data-quiet={covers.length ? "" : undefined}
            aria-label={stale ? `${L.launchSaid}. ${STALE_SAID}` : L.launchSaid}
            aria-disabled={launching || stale || undefined}
            title={stale ? STALE_SAID : undefined}
            onClick={() => {
              if (!launching && !stale) act(i, "launch", L.launchSaid);
            }}
          >
            {launching ? "Launching..." : L.launch}
          </button>
        )}
        <button
          type="button"
          className="ni-btn"
          data-quiet=""
          aria-label={L.flipSaid}
          aria-disabled={flipping || undefined}
          onClick={() => {
            if (!flipping) act(i, L.flipStep, L.flipSaid);
          }}
        >
          {L.flip}
        </button>
      </div>
    </div>
  );
}

interface Spot {
  key: string;
  index: number;
}

interface ShownRow {
  i: NewIssueView;
  gone: boolean;
  now: string | null;
  stale: boolean;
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
  counts: Record<NewShow, number>;
  shapes: ReadonlyMap<string, RouteShape | null>;
  flip: boolean;
  gone: number;
}

function GoneRow({ i, text, height }: { i: NewIssueView; text: string; height: number | undefined }) {
  return (
    <div role="listitem" className="ni-row ni-gone" data-key={i.id} data-gone="" tabIndex={-1} style={height ? { height, boxSizing: "border-box" } : undefined}>
      <span className="ni-gone-t">{text}</span>
    </div>
  );
}

export function NewIssues() {
  const now = useNow(AGE_TICK_MS);
  const board = useBoard((s) => s.board);
  const busy = useBoard((s) => s.issueBusy);
  const store = useBoardStore();
  const filter = useBoardFilter();
  const { inspect } = useInspector();
  const [dismissed, setDismissed] = useNewView();
  const [show, setShowMem] = useNewShow();
  const [by, setByMem] = usePaneMemory<NewBy>("new:by", INITIAL_BY);
  const [err, setErr] = usePaneMemory<string | null>("new:error", null);
  const [said, setSaid] = useState("");
  const toHop = useRouteGo();
  const pane = useRef<HTMLDivElement>(null);
  const errFrom = useRef<HTMLElement | null>(null);
  const errBack: Back = () => [errFrom.current, rowIn(pane.current), pane.current?.querySelector<HTMLElement>(".ni-flip")];
  const spot = useRef<Spot | null>(null);
  const toward = useRef<Element | null>(null);
  const flipFocus = useRef(false);
  const arrivedFocus = useRef(false);
  const heights = useRef(new Map<string, number>());
  const known = useRef<Set<string> | null>(null);
  const arriving = useRef(new Set<string>());
  const [, bump] = useReducer((n: number) => n + 1, 0);
  const timers = useRef<number[]>([]);
  useEffect(() => () => timers.current.forEach((t) => window.clearTimeout(t)), []);
  const held = useRef<Held | null>(null);
  const scroll = usePaneScroll(`new:scroll:${dismissed ? "dismissed" : "new"}`);
  const doneWord = useRef(new Map<string, string>());
  const [pointerIn, setPointerIn] = useState(false);
  const [focusIn, setFocusIn] = useState(false);

  const open = board?.newIssues ?? NO_ISSUES;
  const gone = board?.dismissedIssues ?? NO_ISSUES;
  const all = dismissed ? gone : open;
  const matched = useMemo(() => (filter.on ? all.filter((i) => filter.newIssue(i)) : all), [all, filter]);
  const counts = useMemo(() => showCounts(matched), [matched]);
  const list = useMemo(() => (dismissed ? matched : matched.filter((i) => inShow(i, show))), [matched, dismissed, show]);
  const groups = useMemo(() => newGroups(list, by), [list, by]);
  const shapeKey = `${by}|${dismissed}|${dismissed ? "" : show}|${filter.sig}`;
  const nowById = useMemo(() => new Map(all.map((i) => [i.id, i])), [all]);
  const shapeFor = (i: NewIssueView): RouteShape | null => {
    const r = i.dismissed ? null : routeOf(i);
    return r ? shapeOf(r, toHop(r)) : null;
  };
  const snap = (): Held => ({
    key: shapeKey,
    groups,
    counts,
    shapes: new Map(groups.flatMap((g) => g.rows.map((i) => [i.id, shapeFor(i)] as const))),
    flip: gone.length > 0 || dismissed,
    gone: gone.length,
  });
  if (!(pointerIn || focusIn) || held.current?.key !== shapeKey) held.current = snap();
  const holding = held.current.groups !== groups;
  const hold = held.current;
  const tally = hold.counts;
  const heldIds = new Set(held.current.groups.flatMap((g) => g.rows.map((i) => i.id)));
  const waiting = holding ? groups.flatMap((g) => g.rows.filter((i) => !heldIds.has(i.id)).map((i) => i.id)) : [];
  const arrived = waiting.length;
  const showArrived = () => {
    held.current = snap();
    arrivedFocus.current = true;
    bump();
  };
  const shown: ShownGroup[] = held.current.groups.map((g) => ({
    id: g.id,
    name: g.name,
    rows: g.rows.map((old) => {
      const cur = nowById.get(old.id);
      const left = !!cur && !dismissed && !inShow(cur, show);
      const frozen = hold.shapes.get(old.id) ?? null;
      const stale =
        holding &&
        !!cur &&
        !left &&
        (cur.disposition !== old.disposition || JSON.stringify(cur.route) !== JSON.stringify(old.route) || JSON.stringify(shapeFor(old)) !== JSON.stringify(frozen));
      return { i: holding || !cur || left ? old : cur, gone: !cur || left, now: left ? DISPOSITION_MARK[cur.disposition][1] : null, stale, frozen };
    }),
  }));

  const act = useCallback<Act>(
    (i, step, aria) => {
      setErr(null);
      errFrom.current = activeEl();
      store.issueAction({ kind: step, id: i.id }).then(
        () => {
          doneWord.current.set(i.id, DONE_WORD[step].toLowerCase());
          setSaid(`${DONE_WORD[step]} ${i.label}.`);
        },
        (e: unknown) => {
          const msg = errText(e) || `${aria} failed.`;
          setErr(msg);
          setSaid(msg);
        },
      );
    },
    [store, setErr],
  );

  const flip = useCallback(
    (next: boolean) => {
      flipFocus.current = !!pane.current?.contains(document.activeElement);
      spot.current = null;
      setDismissed(next);
      setSaid(next ? "Showing dismissed issues." : "Showing new issues.");
    },
    [setDismissed],
  );

  const ready = !!board;
  useEffect(() => {
    const doc = document;
    const sync = () => setFocusIn(!!pane.current?.contains(doc.activeElement));
    const later = () => setTimeout(sync, 0);
    const root = pane.current;
    const enter = () => setPointerIn(true);
    const leave = () => setPointerIn(false);
    doc.addEventListener("focusin", sync);
    doc.addEventListener("focusout", later);
    root?.addEventListener("pointerenter", enter);
    root?.addEventListener("pointerleave", leave);
    return () => {
      doc.removeEventListener("focusin", sync);
      doc.removeEventListener("focusout", later);
      root?.removeEventListener("pointerenter", enter);
      root?.removeEventListener("pointerleave", leave);
    };
  }, [ready]);

  useEffect(() => {
    if (board && dismissed && !gone.length && !(pointerIn || focusIn)) {
      flipFocus.current = !!pane.current?.contains(document.activeElement) || document.activeElement === document.body;
      setDismissed(false);
    }
  }, [board, dismissed, gone.length, pointerIn, focusIn, setDismissed]);

  useLayoutEffect(() => {
    const root = pane.current;
    if (!root) return;
    for (const r of root.querySelectorAll<HTMLElement>(".ni-row[data-key]:not([data-gone])")) heights.current.set(r.dataset.key!, r.getBoundingClientRect().height);
    if (board) {
      const ids = [...board.newIssues, ...board.dismissedIssues].map((i) => i.id);
      if (!known.current) known.current = new Set(ids);
      const held = new Set(waiting);
      const fresh = ids.filter((id) => !known.current!.has(id) && !held.has(id));
      if (fresh.length) {
        for (const id of fresh) {
          known.current.add(id);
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
    if (arrivedFocus.current) {
      arrivedFocus.current = false;
      const listEl = root.querySelector<HTMLElement>(".ni-list");
      if (listEl) listEl.scrollTop = 0;
      root.querySelector<HTMLElement>(".ni-row:not([data-gone]) .ni-t")?.focus();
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
    const els = [...root.querySelectorAll<HTMLElement>(".ni-row")];
    const same = els.find((r) => r.dataset.key === was.key);
    const next = same ?? els[Math.min(was.index, els.length - 1)];
    const to = (next && (next.querySelector<HTMLElement>(".ni-t") ?? next)) ?? root.querySelector<HTMLElement>(".ni-flip, .ni-route") ?? root.querySelector<HTMLElement>('.ni-seg-btn[aria-pressed="true"]');
    if (to && to !== a) to.focus();
  });

  const build = useCallback(
    (row: HTMLElement): MenuSpec | null => {
      const i = row.dataset.gone === undefined && row.dataset.key ? findNew(board, row.dataset.key) : null;
      if (!i) return null;
      const L = newLabels(i);
      const gh = safeUrl(i.url);
      const th = safeUrl(i.threadLink);
      const ref = refOf(i);
      const opener = row.querySelector<HTMLElement>(".ni-t") ?? row;
      const r = i.dismissed ? null : routeOf(i);
      const hop = r ? toHop(r) : null;
      const link = r && !hop ? routeLink(r) : null;
      const launch = i.dismissed ? null : { id: "launch", label: L.launch, name: L.launchSaid, disabled: busy.includes(actKey(i.id, "launch")), run: () => act(i, "launch", L.launchSaid) };
      return {
        label: `Actions for ${i.label}`,
        items: [
          { id: "inspect", label: "Inspect", name: `Inspect ${i.label}`, run: () => inspect({ kind: "new", key: i.id }, opener) },
          gh ? { id: "forge", label: `Open ${onForge(gh)}`, href: gh, name: `Open issue ${i.label} ${onForge(gh)}` } : null,
          th ? { id: "thread", label: "Open filing thread", href: th, thread: true, name: `Open the thread that filed ${i.label}` } : null,
          "sep",
          r && hop ? { id: `route:${hop.said}`, label: hop.word, name: hop.said, run: () => hop.go(opener) } : null,
          r && link ? { id: `route:${link.href}`, label: r.word, name: r.said, href: link.href, thread: link.t3 || undefined } : null,
          L.primary ? launch : null,
          { id: "flip", label: L.flip, name: L.flipSaid, disabled: busy.includes(actKey(i.id, L.flipStep)), run: () => act(i, L.flipStep, L.flipSaid) },
          L.primary ? null : launch,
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
  const [menuOn, menu] = useRowMenu(".ni-row", build);

  if (!board) return <p className="pane-note">Loading the board.</p>;

  const setBy = (b: NewBy) => {
    if (b === by) return;
    setByMem(b);
    storeBy(b);
    setSaid(`New issues grouped by ${NEW_BY_WORD[b]}.`);
  };
  const setShow = (v: NewShow) => {
    if (v === show) return;
    spot.current = null;
    setShowMem(v);
    setSaid(v === "all" ? "Showing every new issue." : `Showing ${SHOW_HEADING[v].toLowerCase()}.`);
  };

  const track = (e: FocusEvent<HTMLDivElement>) => {
    toward.current = null;
    if (!(e.target instanceof Node) || !e.currentTarget.contains(e.target)) return;
    const row = (e.target as HTMLElement).closest<HTMLElement>(".ni-row");
    const els = [...(pane.current?.querySelectorAll<HTMLElement>(".ni-row") ?? [])];
    spot.current = row?.dataset.key ? { key: row.dataset.key, index: els.indexOf(row) } : null;
  };
  const untrack = (e: FocusEvent<HTMLDivElement>) => {
    const to = e.relatedTarget as Node | null;
    toward.current = to && e.currentTarget.contains(to) ? (to as Element) : null;
    if (to ? !e.currentTarget.contains(to) : shownEl(e.target)) spot.current = null;
  };

  const none = !dismissed && !open.length;
  const heading = dismissed ? "Dismissed issues" : "New issues";
  const word = NEW_SHOW_WORD[show];
  const empty = dismissed
    ? gone.length
      ? "No dismissed issues match the filter."
      : "No dismissed issues."
    : !open.length
      ? "No new issues."
      : filter.on && !matched.length
        ? "No new issues match the filter."
        : show === "triage"
          ? filter.on
            ? "No new issues to triage match the filter."
            : "Nothing to triage."
          : filter.on
            ? `No ${word} new issues match the filter.`
            : `No ${word} new issues.`;

  return (
    <div ref={pane} className="ni-pane" data-view={dismissed ? "dismissed" : "open"} onFocus={track} onBlur={untrack}>
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      <div className="ni-ctl">
        {dismissed ? null : (
          <div className="ni-seg ni-show" role="group" aria-label="Which new issues">
            {NEW_SHOWS.map((v) => (
              <button
                key={v}
                type="button"
                className="ni-seg-btn"
                data-show={v}
                aria-pressed={show === v}
                aria-label={`${NEW_SHOW_LABEL[v]}, ${tally[v]} ${tally[v] === 1 ? "issue" : "issues"}`}
                onClick={() => setShow(v)}
              >
                {NEW_SHOW_LABEL[v]}
                <span className="ni-seg-n num">{tally[v]}</span>
              </button>
            ))}
          </div>
        )}
        <button
          type="button"
          className="ni-btn ni-more"
          data-off={arrived ? undefined : ""}
          aria-hidden={arrived ? undefined : true}
          tabIndex={arrived ? undefined : -1}
          aria-label={arrived ? `Show ${arrived} new in ${heading}` : undefined}
          onClick={arrived ? showArrived : undefined}
        >
          {arrived || 1} new
        </button>
        <div className="ni-seg" role="group" aria-label="Group new issues by">
          {NEW_BY.map((b) => (
            <button key={b} type="button" className="ni-seg-btn" aria-pressed={by === b} onClick={() => setBy(b)}>
              {NEW_BY_LABEL[b]}
            </button>
          ))}
        </div>
        {held.current.flip ? (
          <button
            type="button"
            className="ni-flip"
            aria-pressed={dismissed}
            aria-label={dismissed ? "Show new issues" : `Show ${held.current.gone} dismissed issues`}
            onClick={() => flip(!dismissed)}
          >
            {dismissed ? "Show new" : "Show dismissed"}
            {dismissed ? null : <span className="ni-fn num">{held.current.gone}</span>}
          </button>
        ) : null}
      </div>
      {err ? <ErrStrip text={err} back={errBack} onClose={() => setErr(null)} /> : null}
      {shown.some((g) => g.rows.length) ? (
        <div
          ref={scroll.ref}
          onScroll={scroll.onScroll}
          className="ni-list"
          role="list"
          aria-label={heading}
          data-held={holding ? "" : undefined}
          {...menuOn}
        >
          {shown.map((g) => (
            <Fragment key={g.id}>
              {by !== "newest" ? (
                <div role="listitem" className="ni-hd" data-group={g.id} aria-label={`${g.name}, ${g.rows.length} ${g.rows.length === 1 ? "issue" : "issues"}`}>
                  <span className="ni-hd-t">{g.name}</span>
                  <span className="ni-hd-n num">{g.rows.length}</span>
                </div>
              ) : null}
              {g.rows.map((r) =>
                r.gone ? (
                  <GoneRow key={r.i.id} i={r.i} height={heights.current.get(r.i.id)} text={`${r.i.label} ${doneWord.current.get(r.i.id) ?? r.now ?? (dismissed ? "restored" : "gone")}`} />
                ) : (
                  <Row key={r.i.id} i={r.i} now={now} busy={busy} act={act} arrive={arriving.current.has(r.i.id)} stale={r.stale} frozen={r.frozen} />
                ),
              )}
            </Fragment>
          ))}
        </div>
      ) : (
        <div className="ni-empty">
          <p className="pane-note">{empty}</p>
          {none && gone.length ? (
            <button type="button" className="ni-btn ni-route" data-quiet="" aria-label={`Show ${gone.length} dismissed issues`} onClick={() => flip(true)}>
              Dismissed issues <span className="num">{gone.length}</span>
            </button>
          ) : null}
        </div>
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
      return { count: filter.count(n, all.length), text: !all.length ? "None dismissed" : n ? `${n} dismissed` : "None match", urgency: null };
    }
    const all = board.newIssues;
    const total = board.counts.newIssues;
    const n = filter.on ? all.filter((i) => i.disposition === "triage" && filter.newIssue(i)).length : total;
    const count = filter.count(n, total);
    if (!all.length) return { count, text: "None new", urgency: null };
    if (n) return { count, text: `${n} to triage`, urgency: null };
    return { count, text: filter.on && total ? "None match" : "None to triage", urgency: null };
  }, [board, filter, dismissed]);
}
