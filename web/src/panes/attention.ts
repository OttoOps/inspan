import { useEffect, useMemo, useState } from "react";
import { cardKey } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { CardSend } from "../store/store";
import { useBoard } from "../store/react";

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
  refused: number;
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

export function heldReplies(sends: readonly CardSend[]): ReadonlySet<string> {
  const held = sends.filter((s) => s.kind !== "discuss" && s.phase !== "failed").map((s) => s.key);
  return held.length ? new Set(held) : NONE;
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

export function tallyOf(a: Attention, keep: (c: PlacedCard) => boolean = () => true, opts: { refused?: number; live?: boolean } = {}): Tally {
  const due = a.due.filter(keep).length;
  const shownWaits = a.waits.filter((w) => keep(w.card));
  return {
    due,
    snoozed: shownWaits.length,
    pending: a.pending.filter(keep).length,
    hidden: a.due.length - due,
    refused: opts.refused ?? 0,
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

export function useWakeClock(cards: readonly PlacedCard[] | undefined): number {
  const [tick, setTick] = useState(0);
  const at = useMemo(() => Date.now(), [cards, tick]);
  const next = nextWakeAfter(cards, at);
  useEffect(() => {
    if (next === null) return;
    const t = window.setTimeout(() => setTick((n) => n + 1), Math.min(MAX_TIMER_MS, Math.max(0, next - Date.now())));
    return () => window.clearTimeout(t);
  }, [next, tick]);
  return at;
}

export function useHeldReplies(): ReadonlySet<string> {
  const sends = useBoard((s) => s.sends);
  return useMemo(() => heldReplies(sends), [sends]);
}

export function useDueCount(): number {
  return useAttention()?.due.length ?? 0;
}

export function useAttention(): Attention | undefined {
  const cards = useBoard((s) => s.board?.cards);
  const at = useWakeClock(cards);
  const held = useHeldReplies();
  return useMemo(() => (cards ? attentionOf(cards, at, held) : undefined), [cards, at, held]);
}
