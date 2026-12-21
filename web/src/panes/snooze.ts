import { useMemo } from "react";
import type { PlacedCard } from "../api/generated/PlacedCard";
import { hmAt, ymdhm } from "../shell/time";
import { useAttention } from "./attention";

export { isSnoozed, wakeAt } from "./attention";

const MIN_MS = 60000;
const HOUR_MS = 60 * MIN_MS;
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

export function useSnoozeSplit(): SnoozeSplit {
  const a = useAttention();
  return useMemo(() => (a ? { awake: a.awake, snoozed: a.snoozed } : { awake: undefined, snoozed: [] }), [a]);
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

export function wakeTime(until: number, now: number): string {
  return new Date(until).toDateString() === new Date(now).toDateString() ? hmAt(until) : ymdhm(new Date(until).toISOString());
}

export function wakeText(until: number, now: number): string {
  return `in ${left(until - now)}, at ${wakeTime(until, now)}`;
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
