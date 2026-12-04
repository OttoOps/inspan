import { useId, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type MouseEvent } from "react";
import type { PaneSummary } from "../layout/registry";
import { AGE_TICK_MS, useNow } from "./hooks";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { Mark } from "./Mark";
import { usePaneMemory } from "./memory";
import { age, safeUrl } from "./needs";
import { loosePrs, prBadge, prKeys, prParent, prTally, prTitle, prView, PR_FILTERS, type PrFilter, type PrGroup, type PrRow, type PrView } from "./prs";
import { titleOf } from "./tickets";
import { useShownDispatch, type ShownDispatch } from "./useDispatch";
import "./prs.css";

const FILTER_WORD: Record<PrFilter, string> = { active: "Active", merged: "Merged", all: "All" };
const SHORT_DOCK = 260;
const NO_FOLDS: ReadonlyMap<string, { open: boolean; att: boolean }> = new Map();

type Folds = typeof NO_FOLDS;
interface Spot {
  key: string | null;
  group: string | null;
  foot: boolean;
}

const shownEl = (el: Element | null): el is HTMLElement => el instanceof HTMLElement && el.isConnected && !el.closest("[hidden]");

const cap = (s: string) => (s ? (s[0] ?? "").toUpperCase() + s.slice(1) : s);
const plural = (n: number) => `${n} pull ${n === 1 ? "request" : "requests"}`;

function shownPrs(view: ShownDispatch, mode: PrFilter): PrView {
  const { d, shown, board, filter } = view;
  const loose = loosePrs(board.loosePrs);
  return prView(d, board.cards, mode, filter.on ? { keep: filter.pr, order: shown, loose } : { loose });
}

function targetOf(r: PrRow): InspectTarget | null {
  return r.t.thread ? { kind: "ticket", key: r.t.thread, worker: r.w ? (r.w.thread ?? r.w.label ?? null) : null, pr: r.pr?.url ?? null } : null;
}

function Row({ r, now }: { r: PrRow; now: number }) {
  const { current, inspect } = useInspector();
  const target = targetOf(r);
  const badge = prBadge(r);
  const title = prTitle(r);
  const parent = prParent(r);
  const pt = titleOf(r.t);
  const src = r.w ?? r.t;
  const at = src.upAt && Date.parse(src.upAt) ? src.upAt : null;
  const url = r.pr ? safeUrl(r.pr.url) : null;
  const open = (from: HTMLElement) => {
    if (target) inspect(target, from);
  };
  const click = (e: MouseEvent<HTMLDivElement>) => {
    const t = e.target as HTMLElement;
    if (e.defaultPrevented || e.button !== 0 || t.closest("a, button")) return;
    const btn = e.currentTarget.querySelector<HTMLElement>(".pr-t");
    if (btn) open(btn);
  };
  return (
    <div
      role="listitem"
      className="pr-row"
      data-key={r.key}
      data-kind={r.s.kind}
      data-thread={r.t.thread ?? undefined}
      data-inspected={target && isInspected(current, target) ? "true" : undefined}
      aria-label={`${badge}: ${title}, ${r.s.word}, of ${parent}`}
      onClick={click}
    >
      <div className="pr-1">
        <span className="pr-b num">
          {url ? (
            <a href={url} target="_blank" rel="noopener noreferrer" aria-label={`Open ${badge}`}>
              {badge}
            </a>
          ) : (
            badge
          )}
        </span>
        {target ? (
          <button type="button" className="pr-t" aria-label={`Inspect ${badge}: ${title}`} onClick={(e) => open(e.currentTarget)}>
            {title}
          </button>
        ) : (
          <span className="pr-t">{title}</span>
        )}
        <span className="pr-v">
          <Mark state={r.s.mark} word={cap(r.s.word)} pill />
        </span>
      </div>
      <div className="pr-2">
        <span className="pr-p" title={r.t.issue ?? r.t.label}>
          {parent + (pt && pt !== title ? ` ${pt}` : "")}
        </span>
        <span className="pr-age num" title={at ?? src.lastUp ?? undefined}>
          {at ? age(at, now) : (src.lastUp ?? "")}
        </span>
      </div>
    </div>
  );
}

function Group({ g, open, onToggle, now }: { g: PrGroup; open: boolean; onToggle: () => void; now: number }) {
  const id = useId();
  const tally = prTally(g.rows);
  const keys = open ? "" : prKeys(g.rows);
  return (
    <div role="listitem" className="pr-group" data-group={g.id} data-kind={g.kind} data-attention={g.attention ? "" : undefined}>
      <button
        type="button"
        className="pr-hd"
        aria-expanded={open}
        aria-controls={id}
        aria-label={`${g.name}, ${tally}${open ? "" : `, collapsed: ${keys}`}`}
        onClick={onToggle}
      >
        <span className="pr-chev" aria-hidden="true">
          ▸
        </span>
        <span className="pr-hd-l">
          <span className="pr-hd-t">{g.name}</span>
          {g.sub ? <span className="pr-hd-sub">{g.sub}</span> : null}
          {keys ? <span className="pr-hd-keys">{keys}</span> : null}
        </span>
        <span className="pr-hd-r num">{tally}</span>
      </button>
      <div role="list" id={id} aria-label={`${g.name} pull requests`} hidden={!open}>
        {g.rows.map((r) => (
          <Row key={r.key} r={r} now={now} />
        ))}
      </div>
    </div>
  );
}

export function PrsInProgress() {
  const now = useNow(AGE_TICK_MS);
  const view = useShownDispatch(now);
  const [mode, setMode] = usePaneMemory<PrFilter>("prs:filter", "active");
  const [folds, setFolds] = usePaneMemory<Folds>("prs:folds", NO_FOLDS);
  const [mergedOpen, setMergedOpen] = usePaneMemory("prs:merged", false);
  const [said, setSaid] = useState("");
  const recentId = useId();
  const pane = useRef<HTMLDivElement>(null);
  const spot = useRef<Spot | null>(null);
  const v = useMemo(() => (view ? shownPrs(view, mode) : null), [view, mode]);
  const [short, setShort] = useState(false);
  const loaded = v !== null;

  useLayoutEffect(() => {
    const body = pane.current?.parentElement;
    if (!body) return;
    const measure = () => setShort(body.clientHeight < SHORT_DOCK);
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(body);
    return () => ro.disconnect();
  }, [loaded]);

  useLayoutEffect(() => {
    const was = spot.current;
    const root = pane.current;
    const a = document.activeElement;
    if (!was || !root || (a && a !== document.body && !(root.contains(a) && !shownEl(a)))) return;
    const pick = (sel: string) => {
      const el = root.querySelector(sel);
      return shownEl(el) ? el : null;
    };
    const row = was.key ? [...root.querySelectorAll<HTMLElement>(".pr-row")].find((r) => r.dataset.key === was.key && shownEl(r)) : undefined;
    const group = was.group ? [...root.querySelectorAll<HTMLElement>("[data-group]")].find((g) => g.dataset.group === was.group) : undefined;
    const next =
      row?.querySelector<HTMLElement>(".pr-t, a") ??
      group?.querySelector<HTMLElement>(".pr-hd") ??
      (was.foot ? pick(".pr-mfoot .pr-hd") : null) ??
      pick(".pr-hd") ??
      pick(".pr-seg-btn[aria-pressed='true']");
    if (next && next !== a) next.focus();
  });

  if (!v || !view) return <p className="pane-note">Loading the board.</p>;
  const { filter } = view;
  const foldKey = (g: PrGroup) => `${mode}${filter.on ? `?${filter.sig}` : ""}:${g.id}`;

  const track = (e: FocusEvent<HTMLDivElement>) => {
    const t = e.target as HTMLElement;
    spot.current = {
      key: t.closest<HTMLElement>(".pr-row")?.dataset.key ?? null,
      group: t.closest<HTMLElement>("[data-group]")?.dataset.group ?? null,
      foot: !!t.closest(".pr-mfoot"),
    };
  };
  const untrack = (e: FocusEvent<HTMLDivElement>) => {
    const to = e.relatedTarget as Node | null;
    if (to ? !e.currentTarget.contains(to) : shownEl(e.target)) spot.current = null;
  };

  const isOpen = (g: PrGroup) => {
    const o = folds.get(foldKey(g));
    return o && o.att === g.attention ? o.open : mode !== "active" || !g.quiet || filter.on;
  };
  const toggle = (g: PrGroup) => {
    const was = isOpen(g);
    setFolds(new Map(folds).set(foldKey(g), { open: !was, att: g.attention }));
    setSaid(`${g.name} ${was ? "collapsed" : "expanded"}.`);
  };
  const toggleMerged = () => {
    setMergedOpen(!mergedOpen);
    setSaid(mergedOpen ? "Recently merged collapsed." : "Recently merged expanded.");
  };
  const empty =
    filter.on && mode === "active" && v.recent.length
      ? `No active pull requests match the filter. ${v.recent.length} recently merged ${v.recent.length === 1 ? "does" : "do"}, below.`
      : filter.on
      ? "No pull requests match the filter."
      : mode === "merged"
        ? "No merged pull requests on open tickets."
        : v.all.length
          ? "No pull requests in this filter."
          : "No pull requests in progress.";
  const mkeys = mergedOpen ? "" : prKeys(v.recent);
  const mcount = v.recent.length && v.merged.length > v.recent.length ? `${v.recent.length} of ${v.merged.length}` : String(v.recent.length);

  return (
    <div ref={pane} className="pr-pane" data-filter={mode} data-short={short ? "" : undefined} onFocus={track} onBlur={untrack}>
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      <div className="pr-seg" role="group" aria-label="Which pull requests">
        {PR_FILTERS.map((f) => (
          <button
            key={f}
            type="button"
            className="pr-seg-btn"
            aria-pressed={mode === f}
            aria-label={`${FILTER_WORD[f]}, ${plural(v.counts[f])}`}
            onClick={() => setMode(f)}
          >
            {FILTER_WORD[f]}
            <span className="pr-seg-n num">{v.counts[f]}</span>
          </button>
        ))}
      </div>
      {v.shown.length ? (
        <div className="pr-list" role="list" aria-label="Pull requests">
          {v.groups.map((g) => (
            <Group key={g.id} g={g} open={isOpen(g)} onToggle={() => toggle(g)} now={now} />
          ))}
        </div>
      ) : (
        <p className="pane-note pr-empty">{empty}</p>
      )}
      {v.recent.length ? (
        <div className="pr-mfoot">
          <button
            type="button"
            className="pr-hd"
            aria-expanded={mergedOpen}
            aria-controls={recentId}
            aria-label={`Recently merged, ${mcount}${mergedOpen ? "" : `, collapsed: ${mkeys}`}`}
            onClick={toggleMerged}
          >
            <span className="pr-chev" aria-hidden="true">
              ▸
            </span>
            <span className="pr-hd-l">
              <span className="pr-hd-t">Recently merged</span>
              {mkeys ? <span className="pr-hd-keys">{mkeys}</span> : null}
            </span>
            <span className="pr-hd-r num">{mcount}</span>
          </button>
          <div role="list" id={recentId} aria-label="Recently merged pull requests" hidden={!mergedOpen}>
            {v.recent.map((r) => (
              <Row key={r.key} r={r} now={now} />
            ))}
          </div>
        </div>
      ) : null}
    </div>
  );
}

export function usePrsSummary(): PaneSummary {
  const now = useNow(AGE_TICK_MS);
  const view = useShownDispatch(now);
  const [mode] = usePaneMemory<PrFilter>("prs:filter", "active");
  return useMemo(() => {
    if (!view) return { count: null, text: "Loading", urgency: null };
    const v = shownPrs(view, mode);
    const n = view.filter.count(v.counts[mode], v.total);
    if (v.gates) return { count: n, text: `${v.active.length} active · ${v.gates} ${v.gates === 1 ? "merge gate" : "merge gates"}`, urgency: "gate" };
    return { count: n, text: v.active.length ? `${v.active.length} active` : "None active", urgency: null };
  }, [view, mode]);
}
