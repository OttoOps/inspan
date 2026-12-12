import { useId, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type MouseEvent } from "react";
import { createPortal } from "react-dom";
import { usePaneSlot } from "../layout/paneSlot";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { forgeTag } from "../forge";
import type { PaneSummary } from "../layout/registry";
import { useRowMenu, type MenuSpec } from "../shell/RowMenu";
import { AskLink, useAskJump } from "./AskLink";
import { AGE_TICK_MS, useNow } from "./hooks";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { Mark } from "./Mark";
import { usePaneMemory } from "./memory";
import { age, safeUrl } from "./needs";
import { loosePrs, prBadge, prKeys, prParent, prTally, prTitle, prView, PR_FILTERS, type PrFilter, type PrGroup, type PrRow, type PrView } from "./prs";
import { ctlItem, linkItem } from "./rowItems";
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
}

const shownEl = (el: Element | null): el is HTMLElement => el instanceof HTMLElement && el.isConnected && !el.closest("[hidden]");

const cap = (s: string) => (s ? (s[0] ?? "").toUpperCase() + s.slice(1) : s);
const plural = (n: number) => `${n} pull ${n === 1 ? "request" : "requests"}`;

function shownPrs(view: ShownDispatch, mode: PrFilter): PrView {
  const { d, shown, board, filter } = view;
  const loose = loosePrs(board.loosePrs);
  return prView(d, board.cards, mode, filter.on ? { keep: filter.pr, order: shown, loose } : { loose });
}

export function prMenu(row: HTMLElement): MenuSpec | null {
  const badge = row.querySelector(".pr-b")?.textContent;
  return {
    label: `Actions for ${badge || "pull request"}`,
    items: [ctlItem(row, "button.pr-t", "Inspect", "inspect"), badge ? linkItem(row, ".pr-b a", `Open ${badge}`, false, "open") : null],
  };
}

function targetOf(r: PrRow): InspectTarget | null {
  return r.t.thread ? { kind: "ticket", key: r.t.thread, worker: r.w ? (r.w.thread ?? r.w.label ?? null) : null, pr: r.pr?.url ?? null } : null;
}

type Jump = (card: PlacedCard, from: HTMLElement | null) => void;

function Row({ r, now, jump }: { r: PrRow; now: number; jump: Jump }) {
  const { current, inspect } = useInspector();
  const target = targetOf(r);
  const badge = prBadge(r);
  const tag = r.pr ? forgeTag(r.pr.url) : "";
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
      data-fit-row=""
      data-key={r.key}
      data-kind={r.s.kind}
      data-thread={r.t.thread ?? undefined}
      data-inspected={target && isInspected(current, target) ? "true" : undefined}
      aria-label={`${badge}${tag}: ${title}, ${r.s.word}, of ${parent}`}
      onClick={click}
    >
      <div className="pr-1">
        <span className="pr-b num">
          {url ? (
            <a href={url} target="_blank" rel="noopener noreferrer" aria-label={`Open ${badge}${tag}`}>
              {badge}
            </a>
          ) : (
            badge
          )}
        </span>
        {target ? (
          <button type="button" className="pr-t" aria-label={`Inspect ${badge}${tag}: ${title}`} onClick={(e) => open(e.currentTarget)}>
            {title}
          </button>
        ) : (
          <span className="pr-t">{title}</span>
        )}
        {r.pr || !r.s.card ? (
          <span className="pr-v">
            <Mark state={r.s.mark} word={cap(r.s.word)} pill />
          </span>
        ) : null}
      </div>
      <div className="pr-2">
        <span className="pr-p" title={r.t.issue ?? r.t.label}>
          {parent + (pt && pt !== title ? ` ${pt}` : "")}
        </span>
        {r.s.card ? <AskLink card={r.s.card} target={`${badge}${tag}`} jump={jump} className="pr-ask" /> : null}
        <span className="pr-age num" title={at ?? src.lastUp ?? undefined}>
          {at ? age(at, now) : (src.lastUp ?? "")}
        </span>
      </div>
    </div>
  );
}

function Group({ g, open, onToggle, now, jump }: { g: PrGroup; open: boolean; onToggle: () => void; now: number; jump: Jump }) {
  const id = useId();
  const tally = prTally(g.rows);
  const shown = prTally(g.rows, open);
  const keys = open ? "" : prKeys(g.rows);
  return (
    <div role="listitem" className="pr-group" data-group={g.id} data-kind={g.kind} data-attention={g.attention ? "" : undefined}>
      <button
        type="button"
        className="pr-hd"
        data-fit-row="head"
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
        <span className="pr-hd-r num">{shown}</span>
      </button>
      <div role="list" id={id} aria-label={`${g.name} pull requests`} hidden={!open}>
        {g.rows.map((r) => (
          <Row key={r.key} r={r} now={now} jump={jump} />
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
  const [said, setSaid] = useState("");
  const pane = useRef<HTMLDivElement>(null);
  const slot = usePaneSlot(pane);
  const spot = useRef<Spot | null>(null);
  const toward = useRef<Element | null>(null);
  const v = useMemo(() => (view ? shownPrs(view, mode) : null), [view, mode]);
  const [short, setShort] = useState(false);
  const loaded = v !== null;
  const [menuOn, menu] = useRowMenu(".pr-row", prMenu);
  const jump = useAskJump(setSaid);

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
    if (shownEl(toward.current)) return;
    const pick = (sel: string) => {
      const el = (root.closest(".pane") ?? root).querySelector(sel);
      return shownEl(el) ? el : null;
    };
    const row = was.key ? [...root.querySelectorAll<HTMLElement>(".pr-row")].find((r) => r.dataset.key === was.key && shownEl(r)) : undefined;
    const group = was.group ? [...root.querySelectorAll<HTMLElement>("[data-group]")].find((g) => g.dataset.group === was.group) : undefined;
    const next =
      row?.querySelector<HTMLElement>(".pr-t, a") ??
      group?.querySelector<HTMLElement>(".pr-hd") ??
      pick(".pr-hd") ??
      pick(".pr-seg-btn[aria-pressed='true']");
    if (next && next !== a) next.focus();
  });

  if (!v || !view) return <p className="pane-note">Loading the board.</p>;
  const { filter } = view;
  const foldKey = (g: PrGroup) => `${mode}${filter.on ? `?${filter.sig}` : ""}:${g.id}`;

  const track = (e: FocusEvent<HTMLDivElement>) => {
    toward.current = null;
    const t = e.target as HTMLElement;
    spot.current = {
      key: t.closest<HTMLElement>(".pr-row")?.dataset.key ?? null,
      group: t.closest<HTMLElement>("[data-group]")?.dataset.group ?? null,
    };
  };
  const untrack = (e: FocusEvent<HTMLDivElement>) => {
    const to = e.relatedTarget as Node | null;
    toward.current = to && e.currentTarget.contains(to) ? (to as Element) : null;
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
  const empty =
    filter.on && mode === "active" && v.counts.merged
      ? `No active pull requests match the filter, but ${v.counts.merged === 1 ? "a merged one does" : "merged ones do"}.`
      : filter.on
      ? "No pull requests match the filter."
      : mode === "merged"
        ? "No merged pull requests on open tickets."
        : v.all.length
          ? "No pull requests in this filter."
          : "No pull requests in progress.";

  const seg = (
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
          {f === mode ? null : <span className="pr-seg-n num">{v.counts[f]}</span>}
        </button>
      ))}
    </div>
  );
  return (
    <div
      ref={pane}
      className="pr-pane"
      data-fit=""
      data-filter={mode}
      data-short={short ? "" : undefined}
      onFocus={track}
      onBlur={untrack}
      {...menuOn}
    >
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      {slot ? createPortal(seg, slot) : seg}
      {v.shown.length ? (
        <div className="pr-list" role="list" aria-label="Pull requests">
          {v.groups.map((g) => (
            <Group key={g.id} g={g} open={isOpen(g)} onToggle={() => toggle(g)} now={now} jump={jump} />
          ))}
        </div>
      ) : (
        <p className="pane-note pr-empty" data-fit-row="">{empty}</p>
      )}
      {menu}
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
    const pick = mode === "active" ? (v.active.length ? "" : "None active") : FILTER_WORD[mode];
    const gates = v.gates ? `${v.gates} ${v.gates === 1 ? "merge gate" : "merge gates"}` : "";
    const text = [pick, gates].filter(Boolean).join(" · ");
    return { count: n, text, urgency: v.gates ? "gate" : null };
  }, [view, mode]);
}
