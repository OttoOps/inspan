import { useCallback, useMemo, useSyncExternalStore } from "react";
import { cardKey } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { BoardStore, CardSend } from "../store/store";
import { useBoard, useBoardStore } from "../store/react";

const MAX_TIMER_MS = 2 ** 31 - 1;
const NONE: ReadonlySet<string> = new Set();

export type Standing = "due" | "snoozed" | "pending";

export interface SnoozedAsk {
  key: string;
  card: PlacedCard;
  target: string;
  reason: string | null;
  wakes: number;
}

export interface Attention {
  at: number;
  cards: readonly PlacedCard[];
  held: ReadonlySet<string>;
  open: readonly PlacedCard[];
  awake: readonly PlacedCard[];
  due: readonly PlacedCard[];
  pending: readonly PlacedCard[];
  snoozed: readonly PlacedCard[];
  waits: readonly SnoozedAsk[];
  nextWake: number | null;
  standing: ReadonlyMap<string, Standing>;
}

export interface Tally {
  due: number;
  snoozed: number;
  pending: number;
  hidden: number;
  notices: number;
  nextWake: number | null;
  live: boolean;
}

export function wakeAt(card: Pick<PlacedCard, "snoozedUntil">): number | null {
  const t = Date.parse(card.snoozedUntil ?? "");
  return Number.isFinite(t) ? t : null;
}

export function isSnoozed(card: Pick<PlacedCard, "snoozedUntil">, now: number): boolean {
  const t = wakeAt(card);
  return t !== null && t > now;
}

const heldBySends = new WeakMap<readonly CardSend[], ReadonlySet<string>>();

export function heldReplies(sends: readonly CardSend[]): ReadonlySet<string> {
  const cached = heldBySends.get(sends);
  if (cached) return cached;
  const keys = sends.filter((s) => s.kind !== "discuss" && s.phase !== "failed").map((s) => s.key);
  const held = keys.length ? new Set(keys) : NONE;
  heldBySends.set(sends, held);
  return held;
}

export function targetOf(card: PlacedCard): string {
  return card.worker?.label || card.label || card.ticket || card.id;
}

export function attentionOf(cards: readonly PlacedCard[], at: number, held: ReadonlySet<string> = NONE): Attention {
  const seen = new Set<string>();
  const open: PlacedCard[] = [];
  const awake: PlacedCard[] = [];
  const due: PlacedCard[] = [];
  const pending: PlacedCard[] = [];
  const snoozed: PlacedCard[] = [];
  const standing = new Map<string, Standing>();
  for (const c of cards) {
    const k = cardKey(c);
    if (seen.has(k)) continue;
    seen.add(k);
    open.push(c);
    if (isSnoozed(c, at)) {
      snoozed.push(c);
      standing.set(k, "snoozed");
      continue;
    }
    awake.push(c);
    const s: Standing = held.has(k) ? "pending" : "due";
    (s === "pending" ? pending : due).push(c);
    standing.set(k, s);
  }
  const waits = snoozed
    .map((card) => ({ key: cardKey(card), card, target: targetOf(card), reason: card.readyWhen?.trim() || null, wakes: wakeAt(card) ?? at }))
    .sort((a, b) => a.wakes - b.wakes || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
  return {
    at,
    cards,
    held,
    open: open.length === cards.length ? cards : open,
    awake: awake.length === cards.length ? cards : awake,
    due,
    pending,
    snoozed: waits.map((w) => w.card),
    waits,
    nextWake: waits[0]?.wakes ?? null,
    standing,
  };
}

export function visibleAttention(a: Attention, keep: (c: PlacedCard) => boolean): Attention {
  const due = a.due.filter(keep);
  if (due.length === a.due.length) return a;
  return { ...a, due, awake: a.awake.filter((c) => a.standing.get(cardKey(c)) !== "due" || keep(c)) };
}

export function tallyOf(a: Attention, keep: (c: PlacedCard) => boolean = () => true, opts: { notices?: number; live?: boolean } = {}): Tally {
  const due = a.due.filter(keep).length;
  const shownWaits = a.waits.filter((w) => keep(w.card));
  return {
    due,
    snoozed: shownWaits.length,
    pending: a.pending.filter(keep).length,
    hidden: a.due.length - due,
    notices: opts.notices ?? 0,
    nextWake: shownWaits[0]?.wakes ?? null,
    live: opts.live ?? true,
  };
}

export function nextWakeAfter(cards: readonly PlacedCard[] | undefined, at: number): number | null {
  let next: number | null = null;
  for (const c of cards ?? []) {
    const t = wakeAt(c);
    if (t !== null && t > at && (next === null || t < next)) next = t;
  }
  return next;
}

interface WakeClock {
  last: Attention | null;
  at: number;
  cards: readonly PlacedCard[] | undefined;
  timer: number | null;
  listeners: Set<() => void>;
  stop: (() => void) | null;
}

const clocks = new WeakMap<BoardStore, WakeClock>();

function clockOf(store: BoardStore): WakeClock {
  let c = clocks.get(store);
  if (!c) {
    c = { last: null, at: Date.now(), cards: store.getState().board?.cards, timer: null, listeners: new Set(), stop: null };
    clocks.set(store, c);
  }
  return c;
}

function readClock(c: WakeClock, store: BoardStore): boolean {
  const cards = store.getState().board?.cards;
  if (cards === c.cards) return false;
  c.cards = cards;
  c.at = Date.now();
  return true;
}

function armClock(c: WakeClock, store: BoardStore): void {
  if (c.timer !== null) window.clearTimeout(c.timer);
  c.timer = null;
  const next = nextWakeAfter(c.cards, c.at);
  if (next === null || !c.listeners.size) return;
  c.timer = window.setTimeout(() => tickClock(c, store), Math.min(MAX_TIMER_MS, Math.max(0, next - Date.now())));
}

function tickClock(c: WakeClock, store: BoardStore): void {
  readClock(c, store);
  c.at = Date.now();
  armClock(c, store);
  for (const l of [...c.listeners]) l();
}

function subscribeClock(store: BoardStore, listener: () => void): () => void {
  const c = clockOf(store);
  c.listeners.add(listener);
  if (!c.stop) {
    const off = store.subscribe(() => {
      const changed = readClock(c, store);
      armClock(c, store);
      if (changed) for (const l of [...c.listeners]) l();
    });
    const resume = () => {
      if (document.visibilityState === "visible") tickClock(c, store);
    };
    document.addEventListener("visibilitychange", resume);
    window.addEventListener("focus", resume);
    c.stop = () => {
      off();
      document.removeEventListener("visibilitychange", resume);
      window.removeEventListener("focus", resume);
    };
  }
  armClock(c, store);
  return () => {
    c.listeners.delete(listener);
    if (c.listeners.size) return;
    c.stop?.();
    c.stop = null;
    armClock(c, store);
  };
}

export function useWakeClock(): number {
  const store = useBoardStore();
  const subscribe = useCallback((l: () => void) => subscribeClock(store, l), [store]);
  const read = useCallback(() => {
    const c = clockOf(store);
    readClock(c, store);
    return c.at;
  }, [store]);
  return useSyncExternalStore(subscribe, read);
}

export function useHeldReplies(): ReadonlySet<string> {
  const sends = useBoard((s) => s.sends);
  return useMemo(() => heldReplies(sends), [sends]);
}

export function useDueCount(): number {
  return useAttention()?.due.length ?? 0;
}

export function sharedAttention(store: BoardStore, cards: readonly PlacedCard[], at: number, held: ReadonlySet<string>): Attention {
  const c = clockOf(store);
  const last = c.last;
  if (last && last.at === at && last.cards === cards && last.held === held) return last;
  c.last = attentionOf(cards, at, held);
  return c.last;
}

export function useAttention(): Attention | undefined {
  const store = useBoardStore();
  const cards = useBoard((s) => s.board?.cards);
  const at = useWakeClock();
  const held = useHeldReplies();
  return useMemo(() => (cards ? sharedAttention(store, cards, at, held) : undefined), [store, cards, at, held]);
}
