import { useSyncExternalStore } from "react";

export interface PaneNews {
  label: string;
  urgent: boolean;
  show: () => void;
}

const news = new Map<string, PaneNews>();
const subs = new Set<() => void>();

export function setPaneNews(id: string, next: PaneNews | null): void {
  if (next) news.set(id, next);
  else news.delete(id);
  for (const fn of subs) fn();
}

function subscribe(fn: () => void): () => void {
  subs.add(fn);
  return () => subs.delete(fn);
}

export function usePaneNews(id: string): PaneNews | null {
  return useSyncExternalStore(subscribe, () => news.get(id) ?? null);
}
