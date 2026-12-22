import type { DockviewApi } from "dockview-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { isApiError } from "../api/errors";
import type { JsonValue } from "../api/generated/serde_json/JsonValue";
import type { LayoutPreset } from "../api/generated/LayoutPreset";
import { defaultPresetFor, FALLBACK_PRESET, GLANCE_PRESET, type Bucket } from "../api/layouts";
import { useBoard, useBoardStore } from "../store/react";
import type { PrefStorage } from "../theme/prefs";
import type { WorkbenchController } from "./controller";
import {
  asJson,
  defaultSource,
  DOC_REV,
  presetIdFor,
  readCache,
  readChoice,
  readKept,
  readLayout,
  serializeLayout,
  serverSource,
  stableKey,
  writeCache,
  writeChoice,
  writeKept,
  type LayoutSource,
} from "./document";
import type { BuiltinPreset } from "./presets";
import type { FitResult } from "./stackedDispatch";
import type { PaneSpec } from "./registry";
import { saveQueueFor } from "./saveQueue";

export interface PresetChoice {
  id: string;
  name: string;
  builtin: boolean;
}

export interface LayoutStore {
  onReady(api: DockviewApi): void;
  settle(api: DockviewApi): boolean;
  fit(api: DockviewApi, allow?: (from: number, to: number) => boolean): FitResult;
  fitting(): string | null;
  begin(): void;
  changed(moved?: boolean): void;
  presets: readonly PresetChoice[];
  active: string;
  beforeGlance: Pick<PresetChoice, "id" | "name"> | undefined;
  apply(id: string): void;
  toggleGlance(): void;
  reset(): void;
  resettable: boolean;
  loadError: string | null;
  reload(): void;
  savePreset(name: string): Promise<string | null>;
  toggle(id: string): void;
  error: string | null;
}

interface Options {
  panes: readonly PaneSpec[];
  base?: readonly PaneSpec[];
  builtins: readonly BuiltinPreset[];
  bucket: Bucket;
  storage: PrefStorage | null;
  controller: WorkbenchController;
}

function message(error: unknown): string {
  return isApiError(error) ? error.message : String(error);
}

function customPresets(data: unknown): LayoutPreset[] {
  const presets = (data as { presets?: unknown } | null)?.presets;
  return Array.isArray(presets) ? (presets as LayoutPreset[]).filter((p) => !p.builtin) : [];
}

const spares = new WeakMap<object, Map<string, string>>();

function spareFor(owner: object): Map<string, string> {
  let spare = spares.get(owner);
  if (!spare) spares.set(owner, (spare = new Map()));
  return spare;
}

function groupSizes(dock: DockviewApi): string {
  return dock.groups.map((group) => `${group.id}:${group.width}x${group.height}`).join(" ");
}

export function useLayoutStore({ panes, base = panes, builtins, bucket, storage, controller }: Options): LayoutStore {
  const store = useBoardStore();
  const queue = saveQueueFor(store.layoutClient);
  const data = useBoard((s) => s.layouts.data);
  const loadFailure = useBoard((s) => (s.layouts.data === null && !s.layouts.loading ? s.layouts.error : null));
  const ids = useMemo(() => panes.map((p) => p.id), [panes]);
  const baseIds = useMemo(() => base.map((p) => p.id), [base]);
  const api = useRef<DockviewApi | null>(null);
  const ready = useRef<DockviewApi | null>(null);
  const applied = useRef<string | null>(null);
  const gesture = useRef<{ layout: string; sizes: string } | null>(null);
  const dirty = useRef(false);
  const loading = useRef(false);
  const pendingSize = useRef<BuiltinPreset["arrangement"] | null>(null);
  const fitter = useRef<BuiltinPreset["arrangement"] | null>(null);
  const own = useRef<JsonValue | null>(null);
  const paused = useRef<{ fit: BuiltinPreset["arrangement"] | null; saves: number } | null>(null);
  const spare = spareFor(store);
  const [active, setActive] = useState(() => defaultPresetFor(bucket));
  const [previous, setPrevious] = useState(() => readChoice(storage, bucket));
  const activeRef = useRef(active);
  const [error, setError] = useState<string | null>(null);
  const [switchError, setSwitchError] = useState<string | null>(null);
  const allCustom = useMemo(() => customPresets(data), [data]);
  const custom = useMemo(() => allCustom.filter((p) => p.bucket === null || p.bucket === bucket), [allCustom, bucket]);
  const allCustomRef = useRef(allCustom);
  allCustomRef.current = allCustom;
  const customRef = useRef(custom);
  customRef.current = custom;

  const builtin = useCallback((id: string) => builtins.find((b) => b.id === id) ?? null, [builtins]);
  const baseOf = useCallback((id: string) => customRef.current.find((p) => p.id === id)?.layout ?? null, []);
  const fallback = builtins.find((b) => b.id === FALLBACK_PRESET) ?? builtins[0];

  const markActive = useCallback((id: string) => {
    setSwitchError(null);
    activeRef.current = id;
    setActive(id);
  }, []);

  const current = useCallback(
    (dock: DockviewApi) => asJson(serializeLayout(dock, baseIds, controller.foldedSizes())),
    [baseIds, controller],
  );

  const settleNow = useCallback(
    (dock: DockviewApi): boolean => {
      if (dock.width === 0 || dock.height === 0) return false;
      pendingSize.current?.size(dock);
      pendingSize.current = null;
      requestAnimationFrame(() => controller.recordDefaults());
      return true;
    },
    [controller],
  );

  const load = useCallback(
    (source: LayoutSource) => {
      const dock = api.current;
      if (!dock) return;
      loading.current = true;
      try {
        controller.reset();
        dock.clear();
        const doc = source.layout === null ? null : readLayout(source.layout, ids);
        let loaded = false;
        if (doc) {
          try {
            dock.fromJSON(doc);
            loaded = dock.panels.length > 0;
          } catch {
            loaded = false;
          }
          if (!loaded) dock.clear();
        }
        const preset = loaded ? null : ((source.layout === null ? builtin(source.preset) : null) ?? fallback);
        fitter.current = null;
        paused.current = null;
        if (loaded && doc) {
          const hidden = new Set(doc.inspan.hidden);
          for (const id of baseIds) if (!hidden.has(id) && !dock.getPanel(id)) controller.show(id);
          if ((doc.inspan.rev ?? 1) < DOC_REV) builtin(source.preset)?.arrangement.adopt?.(dock, panes);
          pendingSize.current = null;
        } else if (preset) {
          preset.arrangement.place(dock, panes);
          pendingSize.current = preset.arrangement;
          fitter.current = preset.arrangement.fit ? preset.arrangement : null;
        }
        markActive(loaded ? source.preset : (preset?.id ?? FALLBACK_PRESET));
        own.current = loaded && stableKey(source.layout) !== stableKey(baseOf(source.preset)) ? source.layout : null;
        applied.current = stableKey(source);
      } finally {
        loading.current = false;
      }
      controller.syncHeaders();
      requestAnimationFrame(() => settleNow(dock));
    },
    [controller, ids, baseIds, panes, builtin, baseOf, fallback, markActive, settleNow],
  );

  const send = useCallback(
    (shown: LayoutSource, layout: JsonValue | null) => {
      writeCache(storage, bucket, shown);
      void queue.save(bucket, { preset: shown.preset, layout }).then(() => {
        if (queue.pending(bucket)) return;
        const writes = queue.writes(bucket);
        void store.refreshLayouts().then(() => {
          if (store.getState().layouts.error === null && queue.writes(bucket) === writes) queue.confirm(bucket);
        });
      });
    },
    [queue, bucket, store, storage],
  );

  useEffect(
    () =>
      queue.watch(bucket, (result) =>
        setError(result.ok ? null : `Layout not saved: ${message(result.error)}`),
      ),
    [queue, bucket],
  );

  const persist = useCallback(
    (dock: DockviewApi) => {
      dirty.current = true;
      fitter.current = null;
      const source = { preset: activeRef.current, layout: current(dock) };
      own.current = source.layout;
      applied.current = stableKey(source);
      send(source, source.layout);
    },
    [current, send],
  );

  const fit = useCallback(
    (dock: DockviewApi, allow?: (from: number, to: number) => boolean): FitResult => {
      if (loading.current || pendingSize.current) return "same";
      const result = fitter.current?.fit?.(dock, allow) ?? "same";
      if (result === "fitted") requestAnimationFrame(() => controller.recordDefaults());
      return result;
    },
    [controller],
  );

  const fitting = useCallback(() => fitter.current?.fits ?? null, []);

  const begin = useCallback(() => {
    const dock = api.current;
    gesture.current = dock ? { layout: stableKey(current(dock)), sizes: groupSizes(dock) } : null;
  }, [current]);

  const changed = useCallback(
    (moved = true) => {
      const dock = api.current;
      const before = gesture.current;
      gesture.current = null;
      if (!dock || loading.current || !moved) return;
      const layout = current(dock);
      if (before !== null && stableKey(layout) === before.layout && (groupSizes(dock) === before.sizes || stableKey({ preset: activeRef.current, layout }) === applied.current)) return;
      persist(dock);
    },
    [current, persist],
  );

  useEffect(() => {
    api.current = ready.current;
    return () => {
      api.current = null;
    };
  }, []);

  const onReady = useCallback(
    (dock: DockviewApi) => {
      ready.current = dock;
      api.current = dock;
      const server = serverSource(store.getState().layouts.data, bucket);
      const cached = readCache(storage, bucket);
      const unsettled = queue.pending(bucket) || queue.unread(bucket);
      load((unsettled ? (cached ?? server) : (server ?? cached)) ?? defaultSource(bucket));
      const failed = queue.failure(bucket);
      if (failed) setError(`Layout not saved: ${message(failed)}`);
    },
    [load, store, bucket, storage, queue],
  );

  useEffect(() => {
    if (!api.current || dirty.current || queue.pending(bucket) || queue.unread(bucket)) return;
    const source = serverSource(data, bucket);
    if (!source) return;
    const preset = source.layout === null ? customRef.current.find((p) => p.id === source.preset) : undefined;
    writeCache(storage, bucket, preset ? { preset: source.preset, layout: preset.layout } : source);
    if (stableKey(source) !== applied.current) load(source);
  }, [data, bucket, storage, load, queue]);

  const choose = useCallback(
    (id: string, mode: "apply" | "reset" | "glance" = "apply") => {
      const preset = customRef.current.find((p) => p.id === id);
      if (!preset && !builtin(id)) return;
      const from = activeRef.current;
      const fresh = mode === "reset";
      if (from !== id) {
        if (own.current !== null) {
          const backedUp = writeKept(storage, spare, bucket, from, baseOf(from), own.current);
          if (mode === "glance" && !backedUp) {
            return setSwitchError("This browser couldn't keep your layout. Save it as a preset in Edit layout before switching.");
          }
        }
        if (id === GLANCE_PRESET) {
          const remembered = writeChoice(storage, bucket, from);
          if (mode === "glance" && !remembered) {
            return setSwitchError("This browser couldn't remember the return preset. Use Menu > Edit layout > Presets to switch manually.");
          }
          setPrevious(from);
        }
      }
      const base = preset ? preset.layout : null;
      if (fresh) writeKept(storage, spare, bucket, id, base, null);
      const kept = fresh ? null : readKept(storage, spare, bucket, id, base);
      dirty.current = true;
      const resolved = { preset: id, layout: kept ?? base };
      load(resolved);
      send(resolved, kept);
    },
    [builtin, baseOf, load, send, storage, spare, bucket],
  );

  const savePreset = useCallback(
    async (name: string): Promise<string | null> => {
      const dock = api.current;
      const trimmed = name.trim();
      if (!dock) return "The layout is not ready yet.";
      if (!trimmed) return "Name the preset.";
      const same = customRef.current.find((p) => p.name.toLowerCase() === trimmed.toLowerCase());
      const id = same?.id ?? presetIdFor(trimmed, new Set(allCustomRef.current.map((p) => p.id)));
      const layout = current(dock);
      const submitted = queue.writes(bucket);
      const chosen = activeRef.current;
      const pause = (paused.current ??= { fit: fitter.current, saves: 0 });
      pause.saves += 1;
      fitter.current = null;
      try {
        await store.layoutClient.savePreset(id, { name: trimmed, layout });
      } catch (e) {
        if ((pause.saves -= 1) === 0 && paused.current === pause) {
          paused.current = null;
          if (api.current === dock && activeRef.current === chosen && queue.writes(bucket) === submitted) fitter.current = pause.fit;
        }
        return message(e);
      }
      if ((pause.saves -= 1) === 0 && paused.current === pause) paused.current = null;
      const mounted = api.current === dock;
      if (mounted && activeRef.current !== chosen) {
        void store.refreshLayouts();
        return null;
      }
      if (mounted) markActive(id);
      writeKept(storage, spare, bucket, id, layout, null);
      if (chosen !== id) writeKept(storage, spare, bucket, chosen, null, null);
      if (queue.writes(bucket) === submitted) {
        if (mounted) {
          own.current = null;
          dirty.current = true;
          applied.current = stableKey({ preset: id, layout: null });
        }
        send({ preset: id, layout }, null);
      } else if (mounted) {
        persist(dock);
      }
      void store.refreshLayouts();
      return null;
    },
    [current, store, markActive, queue, bucket, send, persist, storage, spare],
  );

  const toggle = useCallback(
    (id: string) => {
      const dock = api.current;
      const done = controller.isShown(id) ? controller.hide(id) : controller.show(id);
      if (done && dock) persist(dock);
    },
    [controller, persist],
  );

  const presets = useMemo<PresetChoice[]>(() => {
    const shown = (name: string) => name.trim().replace(/\s+/g, " ").toLowerCase();
    const taken = new Set([...builtins, ...custom].map((p) => shown(p.name)));
    const listed = new Set(builtins.map((b) => shown(b.name)));
    const label = (name: string) => {
      let out = name.trim().replace(/\s+/g, " ");
      if (listed.has(shown(out))) {
        out = `${out} (saved)`;
        while (taken.has(shown(out))) out = `${out} (saved)`;
        taken.add(shown(out));
      }
      listed.add(shown(out));
      return out;
    };
    return [...builtins.map((b) => ({ id: b.id, name: b.name, builtin: true })), ...custom.map((p) => ({ id: p.id, name: label(p.name), builtin: false }))];
  }, [builtins, custom]);

  const beforeGlance = presets.find((p) => p.id === previous && p.id !== GLANCE_PRESET) ?? fallback;
  return {
    onReady,
    settle: settleNow,
    fit,
    fitting,
    begin,
    changed,
    presets,
    active,
    beforeGlance,
    apply: choose,
    toggleGlance: () => {
      if (beforeGlance) choose(activeRef.current === GLANCE_PRESET ? beforeGlance.id : GLANCE_PRESET, "glance");
    },
    reset: () => choose(activeRef.current, "reset"),
    resettable: data !== null,
    loadError: loadFailure === null ? null : message(loadFailure),
    reload: () => void store.refreshLayouts(),
    savePreset,
    toggle,
    error: switchError ?? error,
  };
}
