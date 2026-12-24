import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useReducer, useRef, useState, type FocusEvent, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { RefTime } from "./RefChip";
import { useBoardFilter } from "../filter/FilterProvider";
import { changeRef, forgeTag, onForge } from "../forge";
import { useGlide } from "../layout/glide";
import { Icon } from "../layout/icons";
import { issueUrl, ticketIds } from "../inspector/model";
import { IdChips } from "../inspector/parts";
import { useRevealPane } from "../layout/nav";
import { focusStop } from "../layout/rowNav";
import type { PaneSummary } from "../layout/registry";
import { useRowMenu, type MenuSpec } from "../shell/RowMenu";
import { useBoard, useBoardStore } from "../store/react";
import type { ArchiveAction, TicketAction } from "../store/store";
import { askRefAt, canSettleAll, closedAskCount, doneFind, doneTickets, feedOf, holdList, longAnswer, settledItems, type Ask, type SettledItem, type SettledTicket } from "./activity";
import { AGE_TICK_MS, useDeadline, useNow } from "./hooks";
import { isInspected, useInspector, type InspectTarget } from "./inspect";
import { lastAt, prChip, type PrChip } from "./issues";
import { Mark } from "./Mark";
import { Markdown } from "./Markdown";
import { mdBlocks } from "./markdown";
import { GONE_MS, useInUse, useLiveEdge } from "./liveEdge";
import { usePaneMemory } from "./memory";
import { ctlItem, linkItem, openChange } from "./rowItems";
import { age, plain, safeUrl } from "./needs";
import { ThreadLink } from "./NeedsYou";
import { useNewView } from "./NewIssues";
import { prAtRef, prAtUrl, samePr } from "./samePr";
import { mergeNote, type MergeNote } from "./story";
import { titleOf, type Ticket } from "./tickets";
import { CalmPlate, useClearFilterAction } from "./Calm";
import { isBoardVirgin, offlineStamp } from "./calm";
import "./activity.css";

export type FinishedTab = "done" | "settled";
const TABS: readonly FinishedTab[] = ["done", "settled"];
const FEW_FINISHED = 5;
const TAB_WORD: Record<FinishedTab, string> = { done: "Done", settled: "Settled" };
export const FINISHED_TAB_KEY = "finished:tab";

export function tabFromHash(hash: string): FinishedTab {
  return /-settled$/.test(hash) ? "settled" : "done";
}

function initialTab(): FinishedTab {
  try {
    return tabFromHash(window.location.hash);
  } catch {
    return "done";
  }
}

const onActivity = (hash: string) => hash === "#activity" || hash === "#activity-settled";
const toActivity = (hash: string) => onActivity(hash) || /^#tickets-(done|settled)$/.test(hash);

let lastTab: FinishedTab = "done";

export function activityHash(): string {
  return lastTab === "settled" ? "#activity-settled" : "#activity";
}

function writeHash(tab: FinishedTab): void {
  try {
    const tag = tab === "settled" ? "#activity-settled" : "#activity";
    if (onActivity(window.location.hash) && window.location.hash !== tag) window.history.replaceState(window.history.state, "", tag);
  } catch {
    return;
  }
}

type Said = string | ((reply: unknown) => string);
type Run = (key: string, go: () => Promise<unknown>, done: Said, aria: string) => void;

export function settledWord(reply: unknown): string {
  const r = (reply ?? {}) as { tickets?: unknown; asks?: unknown };
  const t = typeof r.tickets === "number" ? r.tickets : 0;
  const a = typeof r.asks === "number" ? r.asks : 0;
  if (!t && !a) return "Nothing was settled.";
  const parts = [t ? `${t} ${t === 1 ? "ticket" : "tickets"}` : "", a ? `${a} ${a === 1 ? "question" : "questions"}` : ""].filter(Boolean);
  return `Settled ${parts.join(" and ")}.`;
}

interface Ctx {
  now: number;
  busy: ReadonlySet<string>;
  mergeDetails: ReadonlyMap<string, MergeNote>;
  act: (key: string, a: TicketAction, done: string, aria: string) => void;
  archive: (key: string, a: ArchiveAction, done: Said, aria: string) => void;
}

function Busy({ k, ctx, text, aria, onGo, quiet = false }: { k: string; ctx: Ctx; text: string; aria: string; onGo: () => void; quiet?: boolean }) {
  const busy = ctx.busy.has(k);
  return (
    <button
      type="button"
      className={quiet ? "fin-btn fin-btn-quiet" : "fin-btn"}
      data-act={k.split(":")[0]}
      data-k={k}
      aria-label={aria}
      aria-disabled={busy || undefined}
      onClick={() => {
        if (!busy) onGo();
      }}
    >
      {text}
    </button>
  );
}

function Pr({ chip, owner, detail }: { chip: PrChip | null; owner: string; detail?: MergeNote }) {
  if (!chip) return null;
  const name = `${changeRef(chip.pr)} ${chip.said}`;
  const tag = forgeTag(chip.pr.url);
  const extra = [detail?.commit, detail?.method].filter(Boolean).join(" · ");
  return (
    <>
      <a className="fin-pr" href={chip.pr.url} target="_blank" rel="noopener noreferrer" aria-label={`${name} for ${owner}${tag}`}>
        <Mark state={chip.mark} word={`${changeRef(chip.pr)} ${chip.word}`} />
      </a>
      {extra ? <span className="fin-pr-extra num">{extra}</span> : null}
    </>
  );
}

function Label({ t }: { t: Ticket }) {
  const link = safeUrl(t.link);
  return (
    <span className="fin-l">
      {link ? (
        <ThreadLink href={link} label={`Open thread ${t.label}`}>
          {t.label}
        </ThreadLink>
      ) : (
        t.label
      )}
    </span>
  );
}

export function doneMenu(row: HTMLElement): MenuSpec | null {
  if (!row.matches(".fin-row:not(.fin-settled):not(.fin-ask)")) return null;
  const label = row.querySelector(".fin-l")?.textContent ?? row.dataset.key ?? "";
  return {
    label: `Actions for ${label}`,
    items: [
      ctlItem(row, "button.fin-t", "Inspect", "inspect"),
      linkItem(row, ".fin-l a", "Open thread", true, "thread"),
      linkItem(row, "a.fin-pr", openChange(row, "a.fin-pr"), false, "pr"),
      "sep",
      ctlItem(row, '[data-act="settle"]', "Settle", "settle"),
    ],
  };
}

function rowClick(e: MouseEvent<HTMLDivElement>) {
  const el = e.target as HTMLElement;
  if (e.defaultPrevented || e.button !== 0 || el.closest("a, button")) return;
  e.currentTarget.querySelector<HTMLButtonElement>("button.fin-t")?.click();
}

function DoneRow({ t, ctx }: { t: Ticket; ctx: Ctx }) {
  const { current, inspect } = useInspector();
  const target: InspectTarget | null = t.thread ? { kind: "ticket", key: t.thread, worker: null } : null;
  const title = titleOf(t);
  const at = lastAt(t, []);
  const ids = ticketIds(t);
  const change = prChip(t.pr);
  const issue = ids?.issue && ids.issue.url === issueUrl(t.label, t.repo) ? ids.issue : null;
  const related = ids && { ...ids, issue: issue ? null : ids.issue, pr: ids.pr?.url === change?.pr.url ? null : ids.pr };
  const detail = t.thread ? ctx.mergeDetails.get(t.thread) : undefined;
  return (
    <div
      role="listitem"
      className="fin-row fin-done-card peeks"
      data-key={t.thread ?? t.label}
      data-thread={t.thread ?? undefined}
      data-inspected={target && isInspected(current, target) ? "true" : undefined}
      aria-label={`${t.label}, done`}
      onClick={rowClick}
    >
      <span className="fin-mk fin-mk-done">
        <Mark state="done" word="done" />
      </span>
      <div className="fin-1">
        {target ? (
          <button type="button" className="fin-t" aria-label={`Inspect ${t.label}${title ? `: ${title}` : ""}`} onClick={(e) => inspect(target, e.currentTarget)}>
            {title || "Inspect"}
          </button>
        ) : title ? (
          <span className="fin-t">{title}</span>
        ) : null}
        <span className="fin-meta">
          <Label t={t} />
          <Pr chip={change} owner={t.label} detail={detail} />
          {issue ? (
            <a
              className="fin-source peek"
              href={issue.url}
              target="_blank"
              rel="noopener noreferrer"
              aria-label={`Issue ${issue.ref} for ${t.label} ${onForge(issue.url)}`}
              title={`Issue ${issue.ref} ${onForge(issue.url)}`}
            >
              <Icon name="open" small />
            </a>
          ) : null}
          <span className="fin-ids peek">
            <IdChips ids={related} owner={t.label} repo={t.repo ?? null} />
          </span>
        </span>
      </div>
      <span className="fin-age num" title={at.iso ?? at.local ?? undefined}>
        {at.iso ? age(at.iso, ctx.now) : (at.local ?? "")}
      </span>
      {t.thread ? (
        <Busy
          k={`settle:${t.thread}`}
          ctx={ctx}
          text="Settle"
          aria={`Settle ${t.label}`}
          onGo={() => ctx.act(`settle:${t.thread}`, { kind: "settle", thread: t.thread as string }, `Settled ${t.label}.`, `Settle ${t.label}`)}
        />
      ) : null}
    </div>
  );
}

function SettledTicketRow({ t, ctx }: { t: SettledTicket; ctx: Ctx }) {
  const { current, inspect } = useInspector();
  const target: InspectTarget | null = t.thread ? { kind: "ticket", key: t.thread, worker: null } : null;
  const iso = t.settledIso && Date.parse(t.settledIso) ? t.settledIso : null;
  return (
    <div
      role="listitem"
      className="fin-row fin-settled peeks"
      data-key={`t:${t.thread ?? t.label}`}
      data-thread={t.thread ?? undefined}
      data-inspected={target && isInspected(current, target) ? "true" : undefined}
      onClick={rowClick}
    >
      <span className="fin-mk">
        <Mark state="done" word="settled" />
      </span>
      <div className="fin-1">
        {target ? (
          <button type="button" className="fin-t" aria-label={`Inspect ${t.label}`} onClick={(e) => inspect(target, e.currentTarget)}>
            {titleOf(t) || "Inspect"}
          </button>
        ) : null}
        <span className="fin-meta">
          <Label t={t} />
          <Pr chip={prChip(t.pr)} owner={t.label} />
        </span>
      </div>
      <span className="fin-age num" title={iso ?? t.settledAt ?? undefined}>
        settled {iso ? age(iso, ctx.now) : (t.settledAt ?? "")}
      </span>
      {t.thread ? (
        <Busy
          k={`restore:${t.thread}`}
          ctx={ctx}
          text="Restore"
          aria={`Restore ${t.label}`}
          quiet
          onGo={() => ctx.act(`restore:${t.thread}`, { kind: "restore", thread: t.thread as string }, `Restored ${t.label}.`, `Restore ${t.label}`)}
        />
      ) : null}
    </div>
  );
}

function AskRow({ a, ctx }: { a: Ask; ctx: Ctx }) {
  const [all, setAll] = useState(false);
  const answer = a.answer ?? "";
  const box = useRef<HTMLDivElement>(null);
  const [over, setOver] = useState(false);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const check = () => setOver(el.scrollHeight > el.clientHeight + 1);
    check();
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(check);
    ro?.observe(el);
    return () => ro?.disconnect();
  }, [answer]);
  const said = plain(answer);
  const long = all || over || longAnswer(said);
  const link = safeUrl(a.link);
  const asked = plain(a.question);
  const quoted = `"${asked}"`;
  return (
    <div role="listitem" className="fin-row fin-ask" data-key={`a:${a.id}`} data-open={all ? "" : undefined}>
      <span className="fin-mk">
        <Mark state="done" word="settled" />
      </span>
      <div className="fin-1">
        <span className="fin-q" title={asked}>
          {asked}
        </span>
        {link ? (
          <span className="fin-th">
            <ThreadLink href={link} label={`Open thread for the question ${quoted}`}>
              thread
            </ThreadLink>
          </span>
        ) : null}
      </div>
      <Busy
        k={`restoreAsk:${a.id}`}
        ctx={ctx}
        text="Restore"
        aria={`Restore the question ${quoted}`}
        quiet
        onGo={() => ctx.archive(`restoreAsk:${a.id}`, { kind: "restoreAsk", id: a.id }, `Restored the question ${quoted}.`, `Restore the question ${quoted}`)}
      />
      <div className="fin-a" ref={box} title={said || undefined}>
        {answer ? <RefTime at={askRefAt(a)}>
            <Markdown blocks={mdBlocks(answer, !!a.answerCut)} className="md fin-md" />
          </RefTime> : <p className="meta">no answer</p>}
      </div>
      {long ? (
        <button type="button" className="fin-more" aria-expanded={all} aria-label={`Show all of the answer to ${quoted}`} onClick={() => setAll((x) => !x)}>
          {all ? "Show less" : "Show all"}
        </button>
      ) : null}
    </div>
  );
}

function SettledRow({ it, ctx }: { it: SettledItem; ctx: Ctx }) {
  return it.kind === "t" ? <SettledTicketRow t={it.t} ctx={ctx} /> : <AskRow a={it.a} ctx={ctx} />;
}

function useFinished(q: string) {
  const board = useBoard((s) => s.board);
  const filter = useBoardFilter();
  const allDone = useMemo(() => doneTickets(board), [board]);
  const done = useMemo(() => allDone.filter((t) => doneFind(t, q) && filter.ticket(t)), [allDone, q, filter]);
  const settled = useMemo(() => {
    const items = settledItems(board, q);
    return filter.on ? items.filter((it) => filter.settled(it)) : items;
  }, [board, q, filter]);
  const settledTotal = board ? board.settled.tickets.length + board.settled.asks.length : 0;
  const mergeDetails = useMemo(() => {
    const map = new Map<string, MergeNote>();
    const by = new Map(allDone.map((t) => [t.thread, t]));
    for (const f of feedOf(board)) {
      const t = f.ticket && !map.has(f.ticket) ? by.get(f.ticket) : undefined;
      const note = t ? mergeNote(f.repo ? f : { ...f, repo: t.repo }) : null;
      const own = prAtUrl(t?.pr?.url);
      if (f.ticket && own && note?.commit && samePr(prAtRef(note.pr), own)) map.set(f.ticket, note);
    }
    return map;
  }, [board, allDone]);
  return { board, filter, allDone, done, settled, settledTotal, mergeDetails };
}

export function useFinishedTab() {
  const [start] = useState(initialTab);
  return usePaneMemory<FinishedTab>(FINISHED_TAB_KEY, start);
}

const SHOW_KEY = "finished:show";

export function useShowFinished(): (tab: FinishedTab, thread: string) => void {
  const [, setTab] = useFinishedTab();
  const [, setShow] = usePaneMemory<string | null>(SHOW_KEY, null);
  return useCallback(
    (tab: FinishedTab, thread: string) => {
      lastTab = tab;
      setTab(tab);
      setShow(thread);
    },
    [setTab, setShow],
  );
}

interface HeldListProps<T> {
  items: readonly T[];
  keyOf: (it: T) => string;
  threadOf: (it: T) => string | null;
  goneText: (it: T) => string;
  sig: string;
  label: string;
  name: string;
  empty: ReactNode;
  render: (it: T) => ReactNode;
}

interface Gone {
  text: string;
  until: number;
}

type Slot<T> = { key: string; it: T } | { key: string; gone: Gone };

function GoneRow({ k, g }: { k: string; g: Gone }) {
  return (
    <div role="listitem" className="fin-gone" data-key={k} data-gone="" tabIndex={-1} aria-label={g.text}>
      <span>{g.text}</span>
    </div>
  );
}

function HeldList<T>({ items, keyOf, threadOf, goneText, sig, label, name, empty, render }: HeldListProps<T>) {
  const edge = useLiveEdge<HTMLDivElement>();
  const wrap = useRef<HTMLDivElement>(null);
  const [show, setShow] = usePaneMemory<string | null>(SHOW_KEY, null);
  useEffect(() => {
    if (show) setShow(null);
  }, [show, setShow]);
  const prior = useRef<string[] | null>(null);
  const last = useRef(new Map<string, T>());
  const gone = useRef(new Map<string, Gone>());
  const focusKey = useRef<string | null>(null);
  const was = useRef(sig);
  const land = useRef(false);
  const [, bump] = useReducer((x: number) => x + 1, 0);
  if (was.current !== sig) {
    was.current = sig;
    prior.current = null;
  }
  if (show && items.some((it) => threadOf(it) === show)) prior.current = null;
  const hold = holdList(items, prior.current, edge.live, keyOf);
  const slots: Slot<T>[] = [];
  if (prior.current && !edge.live) {
    const cur = new Map(hold.shown.map((it) => [keyOf(it), it]));
    const at = Date.now();
    for (const k of prior.current) {
      const it = cur.get(k);
      if (it !== undefined) {
        gone.current.delete(k);
        slots.push({ key: k, it });
        continue;
      }
      let g = gone.current.get(k);
      const old = last.current.get(k);
      if (!g && old !== undefined) {
        g = { text: goneText(old), until: at + GONE_MS };
        gone.current.set(k, g);
      }
      if (g && (g.until > at || focusKey.current === k)) slots.push({ key: k, gone: g });
    }
  } else {
    gone.current.clear();
    for (const it of hold.shown) slots.push({ key: keyOf(it), it });
  }
  prior.current = slots.map((x) => x.key);
  for (const x of slots) if ("it" in x) last.current.set(x.key, x.it);
  const next = slots.reduce((m, x) => ("gone" in x ? Math.min(m, x.gone.until) : m), Infinity);
  useDeadline(next, bump);
  useGlide({ root: wrap, rows: ".fin-row[data-key]", signature: slots.map((s) => s.key).join("\n"), paused: !edge.live });
  useLayoutEffect(() => {
    const list = edge.el();
    const k = focusKey.current;
    const a = document.activeElement;
    if (list && k && (!a || a === document.body)) {
      const stand = [...list.querySelectorAll<HTMLElement>("[data-gone]")].find((el) => el.dataset.key === k);
      if (stand) stand.focus();
    }
    if (!land.current) return;
    land.current = false;
    const first = list?.querySelector<HTMLElement>("[role=listitem]:not([data-gone])");
    if (first) focusStop(first);
  });
  const flush = () => {
    prior.current = null;
    land.current = true;
    edge.toTop();
    bump();
  };
  const track = (e: FocusEvent<HTMLDivElement>) => {
    focusKey.current = (e.target as HTMLElement).closest<HTMLElement>("[role=listitem][data-key]")?.dataset.key ?? null;
  };
  const untrack = (e: FocusEvent<HTMLDivElement>) => {
    if (!e.currentTarget.contains(e.relatedTarget as Node | null) && e.target.isConnected) focusKey.current = null;
    edge.props.onBlur(e);
  };
  return (
    <div ref={wrap} className="fin-list-wrap">
      {hold.held ? (
        <button type="button" className="af-new" aria-label={`Show ${hold.held} new in ${name}`} onClick={flush}>
          {hold.held} new
        </button>
      ) : null}
      {slots.length ? (
        <div
          ref={edge.ref}
          className="fin-list"
          role="list"
          aria-label={label}
          {...edge.props}
          onFocus={(e) => {
            track(e);
            edge.props.onFocus();
          }}
          onBlur={untrack}
        >
          {slots.map((x) => ("it" in x ? render(x.it) : <GoneRow key={x.key} k={x.key} g={x.gone} />))}
        </div>
      ) : (
        empty
      )}
    </div>
  );
}

function DismissedRoute() {
  const n = useBoard((s) => (s.board && !s.board.counts.newIssues ? s.board.dismissedIssues.length : 0));
  const [, setDismissed] = useNewView();
  const reveal = useRevealPane();
  if (!n) return null;
  return (
    <button
      type="button"
      className="fin-btn fin-dismissed"
      aria-label={`Show ${n} dismissed ${n === 1 ? "issue" : "issues"}`}
      onClick={() => {
        setDismissed(true);
        reveal("newIssues");
      }}
    >
      Dismissed issues <span className="num">{n}</span>
    </button>
  );
}

const doneKey = (t: Ticket) => t.thread ?? t.label;
const settledKey = (it: SettledItem) => it.key;
const doneThread = (t: Ticket) => t.thread ?? null;
const settledThread = (it: SettledItem) => (it.kind === "t" ? (it.t.thread ?? null) : null);

export function Finished() {
  const now = useNow(AGE_TICK_MS);
  const store = useBoardStore();
  const [tab, setTab] = useFinishedTab();
  const [q, setQ] = usePaneMemory("finished:q", "");
  const [err, setErr] = usePaneMemory<string | null>("finished:error", null);
  const [busy, setBusy] = useState<ReadonlySet<string>>(new Set());
  const [said, setSaid] = useState("");
  const [finding, setFinding] = useState(false);
  const { board, filter, allDone, done, settled, settledTotal, mergeDetails } = useFinished(q);
  const ids = useId();
  const pane = useRef<HTMLDivElement>(null);
  const [menuOn, menu] = useRowMenu(".fin-row", doneMenu);
  const errFrom = useRef<string | null>(null);
  useEffect(() => {
    const apply = () => {
      const hash = window.location.hash;
      if (toActivity(hash)) setTab(tabFromHash(hash));
    };
    apply();
    window.addEventListener("hashchange", apply);
    return () => window.removeEventListener("hashchange", apply);
  }, [setTab]);
  useEffect(() => {
    lastTab = tab;
    writeHash(tab);
  }, [tab]);

  const run = useCallback<Run>(
    (key, go, ok, aria) => {
      setBusy((b) => new Set(b).add(key));
      setErr(null);
      go()
        .then((reply) => setSaid(typeof ok === "string" ? ok : ok(reply)))
        .catch((e: unknown) => {
          const msg = e instanceof Error ? e.message : String(e);
          const text = `${aria}: ${msg || "failed"}`;
          errFrom.current = key;
          setErr(text);
          setSaid(text);
        })
        .finally(() =>
          setBusy((b) => {
            const next = new Set(b);
            next.delete(key);
            return next;
          }),
        );
    },
    [setErr],
  );
  const ctx: Ctx = {
    now,
    busy,
    mergeDetails,
    act: (key, a, ok, aria) => run(key, () => store.ticketAction(a), ok, aria),
    archive: (key, a, ok, aria) => run(key, () => store.archiveAction(a), ok, aria),
  };

  const closeErr = () => {
    setErr(null);
    const k = errFrom.current;
    errFrom.current = null;
    const root = pane.current;
    const from = k ? [...(root?.querySelectorAll<HTMLElement>("[data-k]") ?? [])].find((b) => b.dataset.k === k) : undefined;
    if (from && !from.closest("[hidden]") && from.getAttribute("aria-disabled") !== "true") {
      from.focus();
      if (document.activeElement === from) return;
    }
    root?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.focus();
  };

  const pick = (t: FinishedTab) => setTab(t);
  const tabKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const i = TABS.indexOf(tab);
    const to = e.key === "ArrowRight" || e.key === "ArrowLeft" ? TABS[(i + 1) % TABS.length] : e.key === "Home" ? TABS[0] : e.key === "End" ? TABS[TABS.length - 1] : undefined;
    if (!to) return;
    e.preventDefault();
    pick(to);
    e.currentTarget.querySelector<HTMLElement>(`[data-tab="${to}"]`)?.focus();
  };

  const counts: Record<FinishedTab, number | string> = {
    done: filter.on || q.trim() ? `${done.length}/${allDone.length}` : allDone.length,
    settled: filter.on || q.trim() ? `${settled.length}/${board?.counts.settled ?? settledTotal}` : board?.counts.settled || settledTotal || "",
  };
  const offline = useBoard((s) => s.connection !== "live");
  const lastLiveAt = useBoard((s) => s.boardAt ?? s.offlineSince);
  const flowData = useBoard((s) => s.flow.data);
  const reveal = useRevealPane();
  const clearFilter = useClearFilterAction();
  const virgin = isBoardVirgin(board, flowData);
  const searching = q.trim() !== "";
  const hasAny = allDone.length > 0 || settledTotal > 0 || searching || canSettleAll(board);
  const many = allDone.length + (board?.counts.settled || settledTotal) > FEW_FINISHED;
  const inUse = useInUse(() => pane.current);
  const heldMany = useRef(many);
  if (!inUse) heldMany.current = many;
  const findable = finding || searching || heldMany.current;
  const asks = closedAskCount(board);
  const doneEmpty = !allDone.length && asks ? `${asks} ${asks === 1 ? "question" : "questions"} to settle.` : allDone.length ? `No finished tickets match ${searching ? "the search." : "the filter."}` : "Nothing to settle.";
  const settledEmpty = settledTotal ? "Nothing matches the filter." : "Nothing settled yet.";

  return (
    <div ref={pane} className="fin-pane" data-empty={hasAny ? undefined : ""}>
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
      <div className="fin-top">
        <div className="fin-tabs" role="tablist" aria-label="Ticket lists" onKeyDown={tabKey}>
          {TABS.map((t) => (
            <button
              key={t}
              type="button"
              role="tab"
              className="fin-tab"
              id={`${ids}-tab-${t}`}
              data-tab={t}
              aria-selected={tab === t}
              aria-controls={`${ids}-panel-${t}`}
              tabIndex={tab === t ? 0 : -1}
              aria-label={counts[t] !== "" && counts[t] !== 0 ? `${TAB_WORD[t]}, ${counts[t]}` : TAB_WORD[t]}
              onClick={() => pick(t)}
            >
              {TAB_WORD[t]}
              {counts[t] !== "" && counts[t] !== 0 ? <span className="fin-n num">{counts[t]}</span> : null}
            </button>
          ))}
        </div>
        {findable ? (
          <label className="fin-find">
            <span className="sr">Search Done and Settled</span>
            <input
              type="search"
              className="fin-input"
              data-reload-safe=""
              placeholder="Search finished work"
              autoComplete="off"
              value={q}
              onFocus={() => setFinding(true)}
              onChange={(e) => setQ(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape" && q) {
                  e.preventDefault();
                  e.stopPropagation();
                  setQ("");
                }
              }}
            />
          </label>
        ) : null}
        <DismissedRoute />
        {tab === "done" && canSettleAll(board) ? (
          <Busy k="settleDone:" ctx={ctx} text="Settle all done" aria="Settle all done" onGo={() => ctx.archive("settleDone:", { kind: "settleDone" }, settledWord, "Settle all done")} />
        ) : null}
      </div>
      {err ? (
        <p className="fin-err" role="alert">
          <span className="fin-err-text">{err}</span>
          <button type="button" className="fin-btn" onClick={closeErr}>
            Close
          </button>
        </p>
      ) : null}
      <div className="fin-panel" role="tabpanel" id={`${ids}-panel-${tab}`} aria-labelledby={`${ids}-tab-${tab}`} data-tab={tab} {...menuOn}>
        {tab === "done" ? (
          <HeldList
            items={done}
            keyOf={doneKey}
            threadOf={doneThread}
            goneText={(t) => (allDone.some((x) => x.label === t.label) ? `${t.label} hidden by the filter` : `${t.label} settled`)}
            sig={`${q}|${filter.sig}`}
            label="Done tickets"
            name="Done"
            empty={
              !board ? (
                <CalmPlate kind="loading" size="inline" title="Loading..." />
              ) : offline && !allDone.length ? (
                <CalmPlate kind="offline" size="inline" title="Offline. Finished work unconfirmed." meta={offlineStamp(lastLiveAt)} />
              ) : allDone.length ? (
                <CalmPlate
                  kind="filtered"
                  size="compact"
                  title={doneEmpty}
                  meta={`${allDone.length} hidden`}
                  action={searching ? { label: "Clear search", onClick: () => setQ("") } : clearFilter}
                />
              ) : virgin ? (
                <div className="fin-quiet-line">
                  <span className="fin-quiet-txt">Merged tickets appear here to review and settle.</span>
                </div>
              ) : (
                <div className="fin-quiet-line">
                  {asks ? null : <Mark state="done" word="caught up" />}
                  <span className="fin-quiet-txt">
                    <span>{doneEmpty}</span>
                    {board.openTickets > 0 ? ` ${board.openTickets} open ${board.openTickets === 1 ? "ticket" : "tickets"} in progress.` : null}
                  </span>
                  {settledTotal > 0 ? (
                    <button type="button" className="cm-btn" onClick={() => pick("settled")}>
                      Settled <span className="cm-btn-n num">{settledTotal}</span>
                    </button>
                  ) : board.openTickets > 0 ? (
                    <button type="button" className="cm-btn" onClick={() => reveal("issues")}>
                      Dispatch
                    </button>
                  ) : null}
                </div>
              )
            }
            render={(t) => <DoneRow key={doneKey(t)} t={t} ctx={ctx} />}
          />
        ) : (
          <HeldList
            items={settled}
            keyOf={settledKey}
            threadOf={settledThread}
            goneText={() => "Restored"}
            sig={`${q}|${filter.sig}`}
            label="Settled tickets and asks"
            name="Settled"
            empty={
              !board ? (
                <CalmPlate kind="loading" size="inline" title="Loading..." />
              ) : offline && !settledTotal ? (
                <CalmPlate kind="offline" size="inline" title="Offline. Settled archive unconfirmed." meta={offlineStamp(lastLiveAt)} />
              ) : settledTotal ? (
                <CalmPlate
                  kind="filtered"
                  size="compact"
                  title={settledEmpty}
                  meta={`${settledTotal} hidden`}
                  action={searching ? { label: "Clear search", onClick: () => setQ("") } : clearFilter}
                />
              ) : (
                <CalmPlate
                  kind="empty"
                  size="inline"
                  icon="finished"
                  title={settledEmpty}
                  detail={allDone.length ? undefined : "Settled tickets and closed asks stay here."}
                  action={allDone.length ? { label: "View done", count: allDone.length, onClick: () => pick("done") } : null}
                />
              )
            }
            render={(it) => <SettledRow key={it.key} it={it} ctx={ctx} />}
          />
        )}
      </div>
      {menu}
    </div>
  );
}

export function useFinishedSummary(): PaneSummary {
  const board = useBoard((s) => s.board);
  const filter = useBoardFilter();
  return useMemo(() => {
    if (!board) return { count: null, text: "Loading", urgency: null };
    const all = doneTickets(board);
    const n = filter.on ? all.filter((t) => filter.ticket(t)).length : all.length;
    const count = filter.on ? filter.count(n, all.length) : all.length || null;
    if (!all.length) {
      const asks = closedAskCount(board);
      return { count, text: asks ? `${asks} ${asks === 1 ? "question" : "questions"} to settle` : "", urgency: null };
    }
    return { count, text: n ? `${n} to settle` : "None match", urgency: null };
  }, [board, filter]);
}
