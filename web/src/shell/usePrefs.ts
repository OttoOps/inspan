import { useCallback, useEffect, useState } from "react";
import { applyPrefs, savePrefs, type PrefStorage, type Prefs } from "../theme/prefs";

const DARK_QUERY = "(prefers-color-scheme: dark)";

function systemDark(): boolean {
  return typeof window.matchMedia === "function" ? window.matchMedia(DARK_QUERY).matches : true;
}

export function usePrefs(initial: Prefs, storage: PrefStorage | null): [Prefs, (patch: Partial<Prefs>) => void] {
  const [prefs, setPrefs] = useState(initial);

  useEffect(() => {
    applyPrefs(document.documentElement, prefs, systemDark());
    if (prefs.theme !== "system" || typeof window.matchMedia !== "function") return;
    const query = window.matchMedia(DARK_QUERY);
    const follow = () => applyPrefs(document.documentElement, prefs, query.matches);
    query.addEventListener("change", follow);
    return () => query.removeEventListener("change", follow);
  }, [prefs]);

  const update = useCallback(
    (patch: Partial<Prefs>) => {
      setPrefs((current) => {
        const next = { ...current, ...patch };
        savePrefs(storage, next);
        return next;
      });
    },
    [storage],
  );

  return [prefs, update];
}
