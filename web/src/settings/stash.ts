import { useEffect, useRef } from "react";
import { useBoardStore } from "../store/react";
import { copyJson, getAt, hasOwn, isObj, sameJson, setAt, within, type Json, type JsonObj, type Path, type Section } from "./conf";
import { STASH_PREFIX as PREFIX, SECRET, secretText } from "./stashKey";

export type StashPart = "dialog" | "conf" | "workflow" | `models:${string}`;

function storage(): Storage | null {
  try {
    return window.sessionStorage;
  } catch {
    return null;
  }
}

export function stashPut(part: StashPart, value: unknown): void {
  const s = storage();
  try {
    if (value === null || value === undefined) s?.removeItem(PREFIX + part);
    else s?.setItem(PREFIX + part, JSON.stringify(value));
  } catch {
    return;
  }
}

export function stashTake<T>(part: StashPart): T | null {
  let v: T | null = null;
  try {
    const raw = storage()?.getItem(PREFIX + part);
    v = raw ? (JSON.parse(raw) as T) : null;
  } catch {
    v = null;
  }
  stashPut(part, null);
  return v;
}

export function useAuthStash(part: StashPart, get: () => unknown): void {
  const store = useBoardStore();
  const latest = useRef(get);
  latest.current = get;
  useEffect(
    () => () => {
      const v = store.getState().auth ? latest.current() : null;
      if (v !== null && v !== undefined) stashPut(part, v);
    },
    [store, part],
  );
}

const secretJson = (v: Json | undefined): boolean =>
  typeof v === "string" ? secretText(v) : !!v && typeof v === "object" && Object.entries(v).some(([k, x]) => secretText(k) || secretJson(x));

const secretEdit = (e: ConfEdit): boolean => e.path[0] === "upstreams" || e.path.some((s) => secretText(s)) || secretJson(e.value) || secretJson(e.was);

const secretBad = (key: string, text: string): boolean => key === "" || within(key, "upstreams") || SECRET.test(key) || secretText(text);

export interface ConfEdit {
  path: Path;
  value?: Json;
  was?: Json;
}

export interface ConfStash {
  revision: string | null;
  tab: Section;
  edits: ConfEdit[];
  bad: [string, { message: string; text: string }][];
  renames: [string, string][];
  newPool: string;
  renaming: string | null;
  renameText: string;
  stale: string[] | null;
  held: boolean;
}

export function confEdits(base: Json | undefined, draft: Json | undefined, at: Path = []): ConfEdit[] {
  if (sameJson(base, draft)) return [];
  if (isObj(base) && isObj(draft)) return [...new Set([...Object.keys(base), ...Object.keys(draft)])].flatMap((k) => confEdits(getAt(base, [k]), getAt(draft, [k]), [...at, k]));
  return [{ path: at, ...(draft === undefined ? {} : { value: copyJson(draft) }), ...(base === undefined ? {} : { was: copyJson(base) }) }];
}

export function editClashes(base: JsonObj | null, edits: readonly ConfEdit[]): Path[] {
  return edits.filter((e) => !sameJson(getAt(base ?? undefined, e.path), e.was)).map((e) => e.path);
}

export function confStash(o: {
  revision: string | null;
  tab: Section;
  base: JsonObj | null;
  draft: JsonObj | null;
  bad: ReadonlyMap<string, { message: string; text?: string }>;
  renames: ReadonlyMap<string, string>;
  newPool: string;
  renaming: string | null;
  renameText: string;
  stale?: readonly string[] | null;
}): ConfStash | null {
  if (!o.draft) return null;
  const all = confEdits(o.base ?? undefined, o.draft);
  const bad = [...o.bad].flatMap(([k, b]) => (b.text === undefined ? [] : [[k, { message: b.message, text: b.text }] as [string, { message: string; text: string }]]));
  const typed = o.renaming !== null && o.renameText.trim() !== o.renaming;
  const pools =
    all.some((e) => e.path[0] === "pools" && secretEdit(e)) ||
    bad.some(([k, b]) => within(k, "pools") && secretBad(k, b.text)) ||
    [...o.renames].some(([a, b]) => secretText(a) || secretText(b)) ||
    secretText(o.newPool) ||
    (typed && (secretText(o.renaming ?? "") || secretText(o.renameText)));
  const edits = all.filter((e) => !secretEdit(e) && !(pools && e.path[0] === "pools"));
  const kept = bad.filter(([k, b]) => !secretBad(k, b.text) && !(pools && within(k, "pools")));
  const renames = pools ? [] : [...o.renames];
  const newPool = pools ? "" : o.newPool;
  const renaming = typed && !pools ? o.renaming : null;
  const stale = o.stale ? o.stale.filter((k) => !secretText(k)) : null;
  const held = edits.length < all.length || kept.length < bad.length || pools;
  if (!edits.length && !kept.length && !renames.length && !newPool.trim() && renaming === null && !held) return null;
  return { revision: o.revision, tab: o.tab, edits, bad: kept, renames, newPool, renaming, renameText: renaming === null ? "" : o.renameText, stale, held };
}

export function applyEdits(base: JsonObj | null, edits: readonly ConfEdit[]): JsonObj {
  let draft: JsonObj = copyJson(base) ?? {};
  for (const e of edits) {
    if (!e.path.length) continue;
    if (e.value !== undefined) {
      draft = setAt(draft, e.path, copyJson(e.value));
      continue;
    }
    const parent = getAt(draft, e.path.slice(0, -1));
    const last = e.path[e.path.length - 1] as string;
    if (isObj(parent) && hasOwn(parent, last)) delete parent[last];
  }
  return draft;
}
