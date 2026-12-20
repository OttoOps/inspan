import type { DockviewApi, SerializedDockview } from "dockview-react";
import type { BoardLayouts } from "../api/generated/BoardLayouts";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import { BUCKETS, defaultPresetFor, isBuiltinPreset, resolveLayout, type Bucket } from "../api/layouts";
import type { PrefStorage } from "../theme/prefs";

export const DOC_SCHEMA = 1;
export const DOC_REV = 2;
export const CACHE_PREFIX = "inspan.layout.";

function tryWrite(write: () => void): boolean {
  try {
    write();
    return true;
  } catch {
    return false;
  }
}

function savedChoice(storage: PrefStorage | null, key: string): string | null | undefined {
  try {
    return storage?.getItem(key);
  } catch {
    return undefined;
  }
}

function fallbackChoice(value: unknown) {
  if (!isObject(value) || typeof value.id !== "string" || typeof value.at !== "number" || !Number.isSafeInteger(value.at)) return null;
  return { id: value.id, at: value.at, base: value.base };
}

function tabChoice(key: string) {
  let tab = null;
  try {
    const raw = window.sessionStorage.getItem(key);
    if (raw) tab = fallbackChoice(JSON.parse(raw));
  } catch {
    tab = null;
  }
  try {
    const state: unknown = window.history.state;
    const entry = isObject(state) ? fallbackChoice(state[key]) : null;
    return entry && (!tab || entry.at > tab.at) ? entry : tab;
  } catch {
    return tab;
  }
}

function choiceTime(saved: string | null | undefined): number {
  const time = Number(saved?.split(":")[1]);
  return Number.isSafeInteger(time) ? time : 0;
}

const revisions = new Map<Bucket, number>();

function currentChoice(storage: PrefStorage | null, bucket: Bucket, key: string) {
  const saved = savedChoice(storage, key);
  const kept = tabChoice(key);
  const revision = Math.max(revisions.get(bucket) ?? 0, choiceTime(saved), kept?.at ?? 0);
  revisions.set(bucket, revision);
  return { saved, kept, revision };
}

export function readChoice(storage: PrefStorage | null, bucket: Bucket): string | null {
  const key = `${CACHE_PREFIX}choice.${bucket}`;
  if (bucket === "phone") return savedChoice(storage, key) ?? null;
  const { saved, kept } = currentChoice(storage, bucket, key);
  if (kept) {
    if (saved === undefined || kept.base === saved) return kept.id;
    if (kept.base === undefined && kept.at >= choiceTime(saved)) return kept.id;
  }
  return saved?.split(":", 1)[0] ?? null;
}

export function writeChoice(storage: PrefStorage | null, bucket: Bucket, id: string): boolean {
  const key = `${CACHE_PREFIX}choice.${bucket}`;
  if (bucket === "phone") return storage !== null && tryWrite(() => storage.setItem(key, id));
  const { saved: base, kept, revision } = currentChoice(storage, bucket, key);
  const at = Math.max(Date.now(), revision + 1);
  revisions.set(bucket, at);
  const choice = `${id}:${at}:${nonce()}`;
  const saved = storage !== null && tryWrite(() => storage.setItem(key, choice));
  const fallback = { id, at, base: saved ? choice : base };
  const inTab = tryWrite(() => window.sessionStorage.setItem(key, JSON.stringify(fallback)));
  if (saved && !kept) return true;
  const remembered = tryWrite(() => {
    const state: unknown = window.history.state;
    window.history.replaceState({ ...(isObject(state) ? state : {}), [key]: fallback }, "");
  });
  return saved || inTab || remembered;
}

export interface LayoutMeta {
  schema: typeof DOC_SCHEMA;
  rev?: number;
  hidden: string[];
}

export type LayoutDoc = SerializedDockview & { inspan: LayoutMeta };

export interface LayoutSource {
  preset: string;
  layout: JsonValue | null;
}

export function defaultSource(bucket: Bucket): LayoutSource {
  return { preset: defaultPresetFor(bucket), layout: null };
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export interface FoldedSize {
  id: string;
  size: number;
  row: boolean;
}

interface GridNode {
  type: string;
  data: unknown;
  size?: number;
}

function pathTo(node: GridNode, id: string): GridNode[] | null {
  if (node.type === "leaf") {
    const views = isObject(node.data) && Array.isArray(node.data.views) ? node.data.views : [];
    return views.includes(id) ? [node] : null;
  }
  for (const child of Array.isArray(node.data) ? (node.data as GridNode[]) : []) {
    const path = pathTo(child, id);
    if (path) return [node, ...path];
  }
  return null;
}

export function unfold(root: GridNode, folds: readonly FoldedSize[], least: (node: GridNode, depth: number) => number = () => 0): void {
  const done = new Set<GridNode>();
  for (const fold of folds) {
    const path = pathTo(root, fold.id);
    const at = path ? path.length - (fold.row ? 2 : 1) : -1;
    const target = path?.[at];
    const parent = path?.[at - 1];
    if (!target || !parent || done.has(target) || typeof target.size !== "number") continue;
    const donors = (parent.data as GridNode[]).filter((n) => n !== target && typeof n.size === "number").reverse();
    const spare = (n: GridNode) => Math.max(0, (n.size ?? 0) - least(n, at));
    if (!donors.length) continue;
    let delta = Math.min(fold.size - target.size, donors.reduce((sum, n) => sum + spare(n), 0));
    done.add(target);
    target.size += delta;
    for (const n of donors) {
      const give = delta < 0 ? delta : Math.min(delta, spare(n));
      n.size = (n.size ?? 0) - give;
      delta -= give;
      if (delta === 0) break;
    }
  }
}

function paneIdsUnder(node: GridNode): string[] {
  if (node.type === "leaf") return isObject(node.data) && Array.isArray(node.data.views) ? node.data.views.filter((v): v is string => typeof v === "string") : [];
  return (Array.isArray(node.data) ? (node.data as GridNode[]) : []).flatMap(paneIdsUnder);
}

export function serializeLayout(api: DockviewApi, paneIds: readonly string[], folds: readonly FoldedSize[] = []): LayoutDoc {
  const doc = structuredClone(api.toJSON());
  const { maximizedNode: _maximized, ...grid } = doc.grid as SerializedDockview["grid"] & { maximizedNode?: unknown };
  const across = String(grid.orientation) === "HORIZONTAL";
  unfold(grid.root as unknown as GridNode, folds, (node, depth) => {
    const axis = (depth % 2 === 1) === across ? "minimumWidth" : "minimumHeight";
    return Math.max(0, ...paneIdsUnder(node).map((id) => api.getPanel(id)?.group[axis] ?? 0));
  });
  const shown = new Set(api.panels.map((p) => p.id));
  return { ...doc, grid, inspan: { schema: DOC_SCHEMA, rev: DOC_REV, hidden: paneIds.filter((id) => !shown.has(id)) } };
}

function leafViews(node: unknown, out: string[]): boolean {
  if (!isObject(node)) return false;
  if (node.type === "leaf") {
    const views = isObject(node.data) ? node.data.views : null;
    if (!Array.isArray(views) || views.length === 0 || !views.every((v) => typeof v === "string")) return false;
    const activeView = isObject(node.data) ? node.data.activeView : undefined;
    if (activeView !== undefined && (typeof activeView !== "string" || !views.includes(activeView))) return false;
    out.push(...(views as string[]));
    return true;
  }
  return node.type === "branch" && Array.isArray(node.data) && node.data.every((child) => leafViews(child, out));
}

export function asJson(doc: LayoutDoc): JsonValue {
  return doc as unknown as JsonValue;
}

export function readLayout(value: unknown, paneIds: readonly string[]): LayoutDoc | null {
  if (!isObject(value) || !isObject(value.inspan) || value.inspan.schema !== DOC_SCHEMA) return null;
  const { grid, panels } = value;
  if (!isObject(grid) || !isObject(grid.root) || grid.root.type !== "branch" || !isObject(panels)) return null;
  const known = new Set(paneIds);
  const ids = Object.keys(panels);
  if (ids.length === 0 || !ids.every((id) => known.has(id))) return null;
  if (!ids.every((id) => isObject(panels[id]) && panels[id].id === id && panels[id].contentComponent === id)) return null;
  const views: string[] = [];
  if (!leafViews(grid.root, views) || views.length !== ids.length || stableKey([...views].sort()) !== stableKey([...ids].sort())) return null;
  const shown = new Set(ids);
  const hidden = Array.isArray(value.inspan.hidden)
    ? value.inspan.hidden.filter((id): id is string => typeof id === "string" && known.has(id) && !shown.has(id))
    : [];
  const rev = typeof value.inspan.rev === "number" ? value.inspan.rev : undefined;
  return { ...(value as unknown as SerializedDockview), inspan: { schema: DOC_SCHEMA, ...(rev === undefined ? {} : { rev }), hidden } };
}

export function stableKey(value: unknown): string {
  return JSON.stringify(value, (_key, v: unknown) =>
    isObject(v) ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, v[k]])) : v,
  );
}

function isBoardLayouts(value: unknown): value is BoardLayouts {
  return isObject(value) && Array.isArray(value.buckets) && Array.isArray(value.presets) && typeof value.defaultPreset === "string";
}

export function serverSource(layouts: unknown, bucket: Bucket): LayoutSource | null {
  if (!isBoardLayouts(layouts)) return null;
  const resolved = resolveLayout(layouts, bucket);
  return { preset: resolved.presetId, layout: resolved.layout };
}

export function readCache(storage: PrefStorage | null, bucket: Bucket): LayoutSource | null {
  try {
    const raw = storage?.getItem(CACHE_PREFIX + bucket);
    if (!raw) return null;
    const value: unknown = JSON.parse(raw);
    if (!isObject(value) || typeof value.preset !== "string" || !("layout" in value)) return null;
    return { preset: value.preset, layout: (value.layout ?? null) as JsonValue | null };
  } catch {
    return null;
  }
}

export function writeCache(storage: PrefStorage | null, bucket: Bucket, source: LayoutSource): void {
  try {
    storage?.setItem(CACHE_PREFIX + bucket, JSON.stringify({ preset: source.preset, layout: source.layout }));
  } catch {
    return;
  }
}

function keptKey(bucket: Bucket, preset: string): string {
  return `${CACHE_PREFIX}kept.${bucket}.${preset}`;
}

export function readKept(storage: PrefStorage | null, spare: Map<string, string>, bucket: Bucket, preset: string, base: JsonValue | null): JsonValue | null {
  const key = keptKey(bucket, preset);
  try {
    const raw = spare.has(key) ? spare.get(key) : storage?.getItem(key);
    if (!raw) return null;
    const value: unknown = JSON.parse(raw);
    if (!isObject(value) || value.base !== stableKey(base) || !isObject(value.layout)) return null;
    return value.layout as JsonValue;
  } catch {
    return null;
  }
}

export function writeKept(storage: PrefStorage | null, spare: Map<string, string>, bucket: Bucket, preset: string, base: JsonValue | null, layout: JsonValue | null): boolean {
  const key = keptKey(bucket, preset);
  const value = layout === null ? "" : JSON.stringify({ base: stableKey(base), layout });
  spare.delete(key);
  if (storage) {
    if (layout === null && tryWrite(() => storage.removeItem(key))) return true;
    if (tryWrite(() => storage.setItem(key, value))) return true;
  }
  spare.set(key, value);
  return false;
}

const MAX_ID = 64;

function nonce(): string {
  return Math.random().toString(36).slice(2, 7).padEnd(5, "0");
}

export function presetIdFor(name: string, taken: ReadonlySet<string>, suffix: () => string = nonce): string {
  const slug = name
    .toLowerCase()
    .normalize("NFKD")
    .replace(/[^a-z0-9_-]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, MAX_ID - 14);
  const base = slug && !isBuiltinPreset(slug) && !(BUCKETS as readonly string[]).includes(slug) ? slug : `preset-${slug}`.replace(/-+$/, "");
  let id = `${base}-${suffix()}`;
  while (taken.has(id)) id = `${base}-${suffix()}`;
  return id;
}
