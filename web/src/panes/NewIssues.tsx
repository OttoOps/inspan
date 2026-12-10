import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState, type FocusEvent, type MouseEvent } from "react";
import type { IssueStep } from "../api/board";
import type { IssueCover } from "../api/generated/IssueCover";
import type { NewIssueView } from "../api/generated/NewIssueView";
import { useBoardFilter } from "../filter/FilterProvider";
import { onForge } from "../forge";
import type { PaneSummary } from "../layout/registry";
import { useRowMenu, type MenuSpec } from "../shell/RowMenu";
import { useBoard, useBoardStore } from "../store/react";
import { safeStorage } from "../theme/prefs";
import { AGE_TICK_MS, useNow } from "./hooks";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { ErrStrip } from "./FlowQueue";
import { activeEl, rowIn, type Back } from "./focusBack";
import { Mark } from "./Mark";
import { usePaneMemory, usePaneScroll } from "./memory";
import { age, safeUrl } from "./needs";
import { clock, stamp } from "../shell/time";
import {
  actKey,
  coverHref,
  coverOf,
  coversOf,
  DONE_WORD,
  NEW_BY,
  NEW_BY_KEY,
  NEW_BY_LABEL,
  NEW_BY_WORD,
  newGroups,
  newLabels,
  findNew,
  refOf,
  type NewBy,
  type NewGroup,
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
const NO_ISSUES: readonly NewIssueView[] = [];

const shownEl = (el: Element | null | undefined): el is HTMLElement => el instanceof HTMLElement && el.isConnected && !el.closest("[hidden]");
const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function useNewView(): [boolean, (next: boolean) => void] {
  return usePaneMemory("new:dismissed", false);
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

function Row({ i, now, busy, act, arrive }: { i: NewIssueView; now: number; busy: readonly string[]; act: Act; arrive: boolean }) {
  const { current, inspect } = useInspector();
  const target: InspectTarget = { kind: "new", key: i.id };
  const L = newLabels(i);
  const covers = coversOf(i);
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
      </div>
      <div className="ni-acts">
        {i.dismissed ? null : (
          <button
            type="button"
            className="ni-btn"
            data-quiet={covers.length ? "" : undefined}
            aria-label={L.launchSaid}
            aria-disabled={launching || undefined}
            onClick={() => {
              if (!launching) act(i, "launch", L.launchSaid);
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
}

interface ShownGroup {
  id: string;
  name: string;
  rows: ShownRow[];
}

interface Held {
  key: string;
  groups: NewGroup[];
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
  const [by, setByMem] = usePaneMemory<NewBy>("new:by", INITIAL_BY);
  const [err, setErr] = usePaneMemory<string | null>("new:error", null);
  const [said, setSaid] = useState("");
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
  const list = useMemo(() => (filter.on ? all.filter((i) => filter.newIssue(i)) : all), [all, filter]);
  const groups = useMemo(() => newGroups(list, by), [list, by]);
  const shapeKey = `${by}|${dismissed}|${filter.sig}`;
  const nowById = useMemo(() => new Map(all.map((i) => [i.id, i])), [all]);
  if (!(pointerIn || focusIn) || held.current?.key !== shapeKey) held.current = { key: shapeKey, groups };
  const holding = held.current.groups !== groups;
  const heldIds = new Set(held.current.groups.flatMap((g) => g.rows.map((i) => i.id)));
  const waiting = holding ? groups.flatMap((g) => g.rows.filter((i) => !heldIds.has(i.id)).map((i) => i.id)) : [];
  const arrived = waiting.length;
  const showArrived = () => {
    held.current = { key: shapeKey, groups };
    arrivedFocus.current = true;
    bump();
  };
  const shown: ShownGroup[] = held.current.groups.map((g) => ({
    id: g.id,
    name: g.name,
    rows: g.rows.map((old) => {
      const cur = nowById.get(old.id);
      return { i: holding || !cur ? old : cur, gone: !cur };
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
      return {
        label: `Actions for ${i.label}`,
        items: [
          { id: "inspect", label: "Inspect", name: `Inspect ${i.label}`, run: () => inspect({ kind: "new", key: i.id }, opener) },
          gh ? { id: "forge", label: `Open ${onForge(gh)}`, href: gh, name: `Open issue ${i.label} ${onForge(gh)}` } : null,
          th ? { id: "thread", label: "Open filing thread", href: th, thread: true, name: `Open the thread that filed ${i.label}` } : null,
          "sep",
          i.dismissed ? null : { id: "launch", label: L.launch, name: L.launchSaid, disabled: busy.includes(actKey(i.id, "launch")), run: () => act(i, "launch", L.launchSaid) },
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
    [board, busy, act, inspect],
  );
  const [menuOn, menu] = useRowMenu(".ni-row", build);

  if (!board) return <p className="pane-note">Loading the board.</p>;

  const setBy = (b: NewBy) => {
    if (b === by) return;
    setByMem(b);
    storeBy(b);
    setSaid(`New issues grouped by ${NEW_BY_WORD[b]}.`);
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
  const showFlip = gone.length > 0 || dismissed;
  const heading = dismissed ? "Dismissed issues" : "New issues";
  const empty = dismissed
    ? gone.length
      ? "No dismissed issues match the filter."
      : "No dismissed issues."
    : open.length
      ? "No new issues match the filter."
      : "No new issues.";

  return (
    <div ref={pane} className="ni-pane" data-view={dismissed ? "dismissed" : "open"} onFocus={track} onBlur={untrack}>
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      <div className="ni-ctl">
        <div className="ni-seg" role="group" aria-label="Group new issues by">
          {NEW_BY.map((b) => (
            <button key={b} type="button" className="ni-seg-btn" aria-pressed={by === b} onClick={() => setBy(b)}>
              {NEW_BY_LABEL[b]}
            </button>
          ))}
        </div>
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
        {showFlip ? (
          <button
            type="button"
            className="ni-flip"
            aria-pressed={dismissed}
            aria-label={dismissed ? "Show new issues" : `Show ${gone.length} dismissed issues`}
            onClick={() => flip(!dismissed)}
          >
            {dismissed ? "Show new" : "Show dismissed"}
            {dismissed ? null : <span className="ni-fn num">{gone.length}</span>}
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
                  <GoneRow key={r.i.id} i={r.i} height={heights.current.get(r.i.id)} text={`${r.i.label} ${doneWord.current.get(r.i.id) ?? (dismissed ? "restored" : "gone")}`} />
                ) : (
                  <Row key={r.i.id} i={r.i} now={now} busy={busy} act={act} arrive={arriving.current.has(r.i.id)} />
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
    const all = dismissed ? board.dismissedIssues : board.newIssues;
    const n = filter.on ? all.filter((i) => filter.newIssue(i)).length : all.length;
    const count = filter.count(n, all.length);
    if (dismissed) return { count, text: !all.length ? "None dismissed" : n ? `${n} dismissed` : "None match", urgency: null };
    if (!all.length) return { count, text: "None new", urgency: null };
    return { count, text: n ? `${n} new` : "None match", urgency: null };
  }, [board, filter, dismissed]);
}
