import { useEffect, useMemo, useState } from "react";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { hmAt, ymdhm } from "../shell/time";
import { useBoard } from "../store/react";

const MIN_MS = 60000;
const HOUR_MS = 60 * MIN_MS;
const MAX_TIMER_MS = 2 ** 31 - 1;
const MORNING = 9;
export const READY_WHEN_MAX = 500;

export interface SnoozeSplit {
  awake: readonly PlacedCard[] | undefined;
  snoozed: readonly PlacedCard[];
}

export interface SnoozePreset {
  key: string;
  label: string;
  until: (now: number) => number;
}

export function wakeAt(card: Pick<PlacedCard, "snoozedUntil">): number | null {
  const t = Date.parse(card.snoozedUntil ?? "");
  return Number.isFinite(t) ? t : null;
}

export function isSnoozed(card: Pick<PlacedCard, "snoozedUntil">, now: number): boolean {
  const t = wakeAt(card);
  return t !== null && t > now;
}

export function splitSnoozed(cards: readonly PlacedCard[], now: number): { awake: readonly PlacedCard[]; snoozed: PlacedCard[] } {
  if (!cards.some((c) => isSnoozed(c, now))) return { awake: cards, snoozed: [] };
  const awake: PlacedCard[] = [];
  const snoozed: PlacedCard[] = [];
  for (const c of cards) (isSnoozed(c, now) ? snoozed : awake).push(c);
  snoozed.sort((a, b) => (wakeAt(a) ?? 0) - (wakeAt(b) ?? 0));
  return { awake, snoozed };
}

export function useSnoozeSplit(): SnoozeSplit {
  const cards = useBoard((s) => s.board?.cards);
  const [tick, setTick] = useState(0);
  const split = useMemo<SnoozeSplit>(() => (cards ? splitSnoozed(cards, Date.now()) : { awake: undefined, snoozed: [] }), [cards, tick]);
  const next = split.snoozed.length ? Math.min(...split.snoozed.map((c) => wakeAt(c) ?? Infinity)) : Infinity;
  useEffect(() => {
    if (next === Infinity) return;
    const t = window.setTimeout(() => setTick((n) => n + 1), Math.min(MAX_TIMER_MS, Math.max(0, next - Date.now()) + 1));
    return () => window.clearTimeout(t);
  }, [next, tick]);
  return split;
}

export function tomorrowAt(now: number, hour = MORNING): number {
  const d = new Date(now);
  d.setDate(d.getDate() + 1);
  d.setHours(hour, 0, 0, 0);
  return d.getTime();
}

export function snoozePresets(now: number): SnoozePreset[] {
  return [
    { key: "snooze:1h", label: "Snooze 1 hour", until: (t) => t + HOUR_MS },
    { key: "snooze:4h", label: "Snooze 4 hours", until: (t) => t + 4 * HOUR_MS },
    { key: "snooze:tomorrow", label: `Snooze until tomorrow ${hmAt(tomorrowAt(now))}`, until: (t) => tomorrowAt(t) },
  ];
}

function left(ms: number): string {
  const m = Math.max(1, Math.round(ms / MIN_MS));
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  if (h < 48) return `${h}h ${m % 60}m`;
  return `${Math.floor(h / 24)}d`;
}

export function wakeText(until: number, now: number): string {
  const when = new Date(until).toDateString() === new Date(now).toDateString() ? hmAt(until) : ymdhm(new Date(until).toISOString());
  return `in ${left(until - now)}, at ${when}`;
}

const pad = (n: number) => String(n).padStart(2, "0");

export function localInput(at: number): string {
  const d = new Date(at);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function fromLocalInput(value: string): number | null {
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(:\d{2})?$/.test(value)) return null;
  const t = new Date(value).getTime();
  return Number.isFinite(t) && localInput(t) === value.slice(0, 16) ? t : null;
}

export const tooLong = (note: string) => [...note.trim()].length > READY_WHEN_MAX;
