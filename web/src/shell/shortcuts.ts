import { useSyncExternalStore } from "react";
import type { PrefStorage } from "../theme/prefs";

export const SHORTCUTS_KEY = "t3board.keys";

let on = true;
let store: PrefStorage | null = null;
const listeners = new Set<() => void>();

export function shortcutsOn(): boolean {
  return on;
}

export function loadShortcuts(storage: PrefStorage | null): void {
  store = storage;
  let saved: string | null = null;
  try {
    saved = storage?.getItem(SHORTCUTS_KEY) ?? null;
  } catch {
    saved = null;
  }
  publish(saved !== "off");
}

function save(next: boolean): void {
  try {
    store?.setItem(SHORTCUTS_KEY, next ? "on" : "off");
  } catch {
    return;
  }
}

export function setShortcutsOn(next: boolean): void {
  save(next);
  publish(next);
}

function publish(next: boolean): void {
  if (next === on) return;
  on = next;
  for (const listener of [...listeners]) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useShortcutsOn(): boolean {
  return useSyncExternalStore(subscribe, shortcutsOn);
}
