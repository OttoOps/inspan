import { useEffect, useReducer } from "react";
import type { CardAsk } from "../api/generated/CardAsk";

export const FOLD_KEY = "inspan.cardAsks";
const KEEP = 200;

type Flags = Record<string, boolean>;
type Fold = { open: boolean; pairs: Flags; whole: Flags; seen: string[] };
type Stored = Fold & { used: number };
type Patch = { open?: boolean; pairs: Flags; whole: Flags; seen: string[]; auto: Record<string, string[]> };

const memory = new Map<string, Fold>();
const dirty = new Map<string, Patch>();
const viewed = new Set<string>();

export function forgetAskFolds(): void {
  memory.clear();
  dirty.clear();
  viewed.clear();
}

export const foldKey = (token: string) => `d${token.split(".")[0]}`;

function storage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

function readAll(): Record<string, Stored> {
  try {
    const v: unknown = JSON.parse(storage()?.getItem(FOLD_KEY) ?? "{}");
    return v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, Stored>) : {};
  } catch {
    return {};
  }
}

const flags = (v: unknown): Flags => (v && typeof v === "object" && !Array.isArray(v) ? (v as Flags) : {});

function stored(key: string): Fold | null {
  const s = readAll()[key];
  if (!s || !Array.isArray(s.seen)) return null;
  return { open: s.open === true, pairs: flags(s.pairs), whole: flags(s.whole), seen: s.seen.filter((k) => typeof k === "string") };
}

export function flushAskFolds(): void {
  const store = storage();
  if (!dirty.size || !store) return;
  const all = readAll();
  const used = Date.now();
  for (const [key, patch] of dirty) {
    const base = stored(key) ?? memory.get(key);
    const had = new Set(base?.seen ?? []);
    const opened = Object.keys(patch.auto).filter((id) => patch.auto[id]!.some((k) => !had.has(k)));
    const seen = [...new Set([...had, ...patch.seen])];
    if (!seen.length) continue;
    const pairs = { ...base?.pairs, ...Object.fromEntries(opened.map((id) => [id, true])), ...patch.pairs };
    const open = patch.open ?? (opened.length > 0 || (base?.open ?? false));
    all[key] = { open, pairs, whole: { ...base?.whole, ...patch.whole }, seen, used };
  }
  for (const key of viewed) if (all[key] && !dirty.has(key)) all[key] = { ...all[key], used };
  const keys = Object.keys(all).sort((a, b) => (all[b]?.used ?? 0) - (all[a]?.used ?? 0));
  for (const old of keys.slice(KEEP)) delete all[old];
  try {
    store.setItem(FOLD_KEY, JSON.stringify(all));
    dirty.clear();
  } catch {
    return;
  }
}

function put(key: string, fold: Fold, change: Partial<Patch>): Fold {
  memory.set(key, fold);
  const was = dirty.get(key) ?? { pairs: {}, whole: {}, seen: [], auto: {} };
  const arrived = Object.keys(change.auto ?? {});
  const tapped = Object.entries(was.pairs).filter(([id]) => !arrived.includes(id));
  dirty.set(key, {
    open: change.open ?? (arrived.length ? undefined : was.open),
    pairs: { ...Object.fromEntries(tapped), ...change.pairs },
    whole: { ...was.whole, ...change.whole },
    seen: [...was.seen, ...(change.seen ?? [])],
    auto: { ...was.auto, ...change.auto },
  });
  return fold;
}

function textHash(s: string): string {
  let h = 5381;
  for (let i = 0; i < s.length; i++) h = (h * 33) ^ s.charCodeAt(i);
  return (h >>> 0).toString(36);
}

const arrivals = (asked: readonly CardAsk[]) =>
  asked.flatMap((a) => (a.answer ? [a.id, `${a.id}:answer:${a.answer.at}:${textHash(`${a.answer.by}\n${a.answer.text}`)}`] : [a.id]));

function known(key: string, asked: readonly CardAsk[]): Fold {
  viewed.add(key);
  const had = memory.get(key);
  if (had) return had;
  const kept = stored(key);
  if (kept) {
    memory.set(key, kept);
    return kept;
  }
  const seen = arrivals(asked);
  return put(key, { open: false, pairs: {}, whole: {}, seen }, { seen });
}

function freshIds(fold: Fold, asked: readonly CardAsk[]): string[] {
  const seen = new Set(fold.seen);
  return asked.filter((a) => arrivals([a]).some((k) => !seen.has(k))).map((a) => a.id);
}

export function baselineAsks(token: string, asked: readonly CardAsk[]): boolean {
  return freshIds(known(foldKey(token), asked), asked).length > 0;
}

function current(key: string, asked: readonly CardAsk[]): Fold {
  const was = known(key, asked);
  const ids = freshIds(was, asked);
  if (!ids.length) return was;
  const had = new Set(was.seen);
  const now = arrivals(asked);
  const seen = [...new Set([...was.seen, ...now])];
  const auto = Object.fromEntries(asked.filter((a) => ids.includes(a.id)).map((a) => [a.id, arrivals([a]).filter((k) => !had.has(k))]));
  const pairs = Object.fromEntries(ids.map((id) => [id, true]));
  return put(key, { ...was, open: true, pairs: { ...was.pairs, ...pairs }, seen }, { auto, seen });
}

export function useAskFold(key: string, asked: readonly CardAsk[]) {
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const fold = current(key, asked);

  useEffect(flushAskFolds, [key, fold]);

  const save = (change: Partial<Patch>) => {
    put(key, { ...fold, ...change, pairs: { ...fold.pairs, ...change.pairs }, whole: { ...fold.whole, ...change.whole } }, change);
    flushAskFolds();
    redraw();
  };
  return {
    open: fold.open,
    pairOpen: (id: string) => fold.pairs[id] === true,
    wholeOpen: (id: string) => fold.whole[id] === true,
    toggle: () => save({ open: !fold.open }),
    togglePair: (id: string) => save({ pairs: { [id]: !fold.pairs[id] } }),
    toggleWhole: (id: string) => save({ whole: { [id]: !fold.whole[id] } }),
  };
}
