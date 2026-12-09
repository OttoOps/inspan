import { useCallback, useEffect, useState } from "react";
import { applyPrefs, loadPrefs, PREF_KEYS, savePrefs, serverSkin, withPatch, type PrefStorage, type Prefs, type PrefsPatch } from "../theme/prefs";

const DARK_QUERY = "(prefers-color-scheme: dark)";

const TAKE: ReadonlyMap<string, (current: Prefs, fresh: Prefs) => Prefs> = new Map([
  [PREF_KEYS.theme, (c: Prefs, f: Prefs) => ({ ...c, theme: f.theme })],
  [PREF_KEYS.density, (c: Prefs, f: Prefs) => ({ ...c, density: f.density })],
  [PREF_KEYS.skin, (c: Prefs, f: Prefs) => ({ ...c, skin: f.skin, layout: f.layout })],
  [PREF_KEYS.labels, (c: Prefs, f: Prefs) => ({ ...c, labels: f.labels })],
]);

function systemDark(): boolean {
  return typeof window.matchMedia === "function" ? window.matchMedia(DARK_QUERY).matches : true;
}

export function usePrefs(initial: Prefs, storage: PrefStorage | null): [Prefs, (patch: PrefsPatch) => void] {
  const [prefs, setPrefs] = useState(initial);
  const [fallback] = useState(serverSkin);

  useEffect(() => {
    applyPrefs(document.documentElement, prefs, systemDark());
    if (prefs.theme !== "system" || typeof window.matchMedia !== "function") return;
    const query = window.matchMedia(DARK_QUERY);
    const follow = () => applyPrefs(document.documentElement, prefs, query.matches);
    query.addEventListener("change", follow);
    return () => query.removeEventListener("change", follow);
  }, [prefs]);

  useEffect(() => {
    const sync = (e: StorageEvent) => {
      const take = e.key === null ? (_: Prefs, fresh: Prefs) => fresh : TAKE.get(e.key);
      if (!take) return;
      const fresh = loadPrefs(storage, fallback);
      setPrefs((current) => take(current, fresh));
    };
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, [storage, fallback]);

  const update = useCallback(
    (patch: PrefsPatch) => {
      savePrefs(storage, patch);
      setPrefs((current) => withPatch(current, patch, fallback));
    },
    [storage, fallback],
  );

  return [prefs, update];
}
