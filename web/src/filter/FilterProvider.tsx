import { createContext, useContext, useEffect, useLayoutEffect, useMemo, useState, useSyncExternalStore, type ReactNode } from "react";
import { cardInstance } from "../api/board";
import type { HistoryEvent } from "../api/generated/HistoryEvent";
import type { NewIssueView } from "../api/generated/NewIssueView";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { FeedEntry, SettledItem } from "../panes/activity";
import { newDesc } from "../panes/newIssues";
import type { PrRow } from "../panes/prs";
import type { Ticket, TicketGroup } from "../panes/tickets";
import { modalOpen, typingInto } from "../shell/keys";
import { useBoard, useBoardStore } from "../store/react";
import { browserStorage, normSpec, specOf, type CtxStorage } from "./contexts";
import { useSnoozeSplit } from "../panes/snooze";
import { cardSeen, FilterController, type FilterSnapshot } from "./controller";
import {
  cardDesc,
  extOf,
  feedDesc,
  filterCtx,
  historyDescs,
  historyMatches,
  filtering,
  groupMatches,
  matches,
  NO_FILTER,
  prDesc,
  settledDesc,
  shownCount,
  ticketDesc,
  type Desc,
  type Filter,
} from "./match";

const FilterContext = createContext<FilterController | null>(null);

const IDLE: FilterSnapshot = { filter: NO_FILTER, draft: "", contexts: [], activeId: "", active: null, busy: false, base: null, note: null };
const none = () => () => {};
const idle = () => IDLE;

export interface FilterProviderProps {
  children: ReactNode;
  storage?: CtxStorage | null;
  delayMs?: number;
}

export function FilterProvider({ children, storage, delayMs }: FilterProviderProps) {
  const store = useBoardStore();
  const [ctl] = useState(() => new FilterController({ api: store, storage: storage === undefined ? browserStorage() : storage, delayMs }));
  const board = useBoard((s) => s.board);

  useLayoutEffect(() => ctl.attach(board), [ctl, board]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || typingInto(e.target) || modalOpen()) return;
      if (ctl.clearSearch()) e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      ctl.dispose();
    };
  }, [ctl]);

  return <FilterContext.Provider value={ctl}>{children}</FilterContext.Provider>;
}

export function useFilterController(): FilterController | null {
  return useContext(FilterContext);
}

export function useFilterState(): FilterSnapshot {
  const ctl = useContext(FilterContext);
  return useSyncExternalStore(ctl ? ctl.subscribe : none, ctl ? ctl.getSnapshot : idle);
}

export interface BoardFilter {
  readonly on: boolean;
  readonly filter: Filter;
  readonly sig: string;
  card(c: PlacedCard): boolean;
  ticket(t: Ticket): boolean;
  ticketWith(t: Ticket, extra: readonly unknown[]): boolean;
  pr(r: PrRow): boolean;
  group(g: TicketGroup): boolean;
  newIssue(i: NewIssueView): boolean;
  flowIssue(i: FlowIssueLike, phase: readonly string[]): boolean;
  feed(f: FeedEntry): boolean;
  history(e: HistoryEvent): boolean;
  historyTicket(e: HistoryEvent, i: number): boolean;
  settled(it: SettledItem): boolean;
  count(n: number, total: number): number | string;
}

const yes = () => true;

export interface FlowIssueLike {
  repo: string;
  label: string;
  title: string | null;
  extra?: readonly (string | null)[];
}

export function flowIssueDesc(i: FlowIssueLike, phase: readonly string[]): Desc {
  return { place: i.repo ? { id: "", repo: i.repo, title: "" } : null, phase: phase.length ? phase : null, text: [i.label, i.title, i.repo, ...(i.extra ?? [])] };
}

function everything(on: boolean, filter: Filter): BoardFilter {
  return { on, filter, sig: "", card: yes, ticket: yes, ticketWith: yes, pr: yes, group: yes, newIssue: yes, flowIssue: yes, feed: yes, history: yes, historyTicket: yes, settled: yes, count: (n, total) => shownCount(n, total, on) };
}

export function useBoardFilter(): BoardFilter {
  const { filter } = useFilterState();
  const board = useBoard((s) => s.board);
  const flow = useBoard((s) => s.flow.data);
  const sends = useBoard((s) => s.sends);
  return useMemo(() => {
    const on = filtering(filter);
    if (!on || !board) return everything(on, filter);
    const ctx = filterCtx(board, extOf(board.flow ? flow : null));
    const moving = new Set(sends.filter((s) => s.phase !== "failed").map((s) => `${s.id}\u0000${s.inst}`));
    const spec = normSpec(specOf(filter));
    return {
      on,
      filter,
      sig: JSON.stringify({ ...spec, q: spec.q.toLowerCase() }),
      card: (c) => moving.has(`${c.id}\u0000${cardInstance(c)}`) || matches(cardDesc(c, ctx), filter, ctx.known),
      ticket: (t) => matches(ticketDesc(t, ctx), filter, ctx.known),
      ticketWith: (t, extra) => {
        const d = ticketDesc(t, ctx);
        return matches({ ...d, text: [...d.text, ...extra] }, filter, ctx.known);
      },
      pr: (r) => matches(prDesc(r, ctx), filter, ctx.known),
      group: (g) => groupMatches(g, filter, ctx),
      newIssue: (i) => matches(newDesc(i), filter, ctx.known),
      flowIssue: (i, phase) => matches(flowIssueDesc(i, phase), filter, ctx.known),
      feed: (f) => matches(feedDesc(f, ctx), filter, ctx.known),
      history: (e) => historyMatches(e, filter, ctx),
      historyTicket: (e, i) => {
        const d = historyDescs(e, ctx)[i];
        return !d || matches(d, filter, ctx.known);
      },
      settled: (it) => matches(settledDesc(it), filter, ctx.known),
      count: (n, total) => shownCount(n, total, true),
    };
  }, [filter, board, flow, sends]);
}

export function useHiddenCards(): PlacedCard[] {
  const { base } = useFilterState();
  const cards = useSnoozeSplit().awake;
  const f = useBoardFilter();
  return useMemo(() => (f.on && cards ? cards.filter((c) => !f.card(c) && !base?.has(cardSeen(c))) : []), [f, cards, base]);
}
