import { useCallback, useEffect, useRef, useState } from "react";
import { safeStorage, type PrefStorage } from "../theme/prefs";

export const FEED_VISIT_KEY = "inspan.activity.visit.v1";
const WEEK = 7 * 86_400_000;
const SETTLE_MS = 1500;
export const SAME_LOOK_MS = 5 * 60_000;

export interface Look {
  at: number;
  through: number;
}

interface Kept extends Look {
  prior: Look | null;
}

const okLook = (l: unknown, now: number): l is Look => {
  const { at, through } = (l ?? {}) as Partial<Look>;
  return Number.isSafeInteger(at) && Number.isSafeInteger(through) && (at as number) > 0 && (through as number) > 0 && (at as number) <= now && now - (at as number) < WEEK;
};

function readKept(store: PrefStorage | null, now: number): Kept | null {
  try {
    const raw = store?.getItem(FEED_VISIT_KEY);
    if (!raw || raw.length > 512) return null;
    const v: unknown = JSON.parse(raw);
    if (!okLook(v, now)) return null;
    const { prior } = v as Partial<Kept>;
    return { at: v.at, through: v.through, prior: okLook(prior, now) ? { at: prior.at, through: prior.through } : null };
  } catch {
    return null;
  }
}

export function lastLook(store: PrefStorage | null, now: number): Look | null {
  const kept = readKept(store, now);
  if (!kept) return null;
  if (now - kept.at < SAME_LOOK_MS) return kept.prior;
  return { at: kept.at, through: kept.through };
}

export function saveLook(store: PrefStorage | null, through: number, now: number, before: Look | null): void {
  try {
    const old = readKept(store, now);
    store?.setItem(FEED_VISIT_KEY, JSON.stringify({ at: now, through: Math.max(through, old?.through ?? 0), prior: before }));
  } catch {
    return;
  }
}

export function useFeedVisit(through: number, onReturn: () => void): Look | null {
  const [before, setBefore] = useState(() => lastLook(safeStorage(), Date.now()));
  const shown = useRef(through);
  shown.current = through;
  const looked = useRef(false);
  const [turn, setTurn] = useState(0);
  const from = useRef(before);
  from.current = before;
  const save = useCallback(() => {
    if (looked.current && shown.current) saveLook(safeStorage(), shown.current, Date.now(), from.current);
  }, []);
  const back = useRef(onReturn);
  back.current = onReturn;

  useEffect(() => {
    if (!through) return;
    const timer = window.setTimeout(() => {
      if (document.visibilityState !== "visible") return;
      looked.current = true;
      save();
    }, SETTLE_MS);
    return () => window.clearTimeout(timer);
  }, [through, turn, save]);

  useEffect(() => {
    let left = 0;
    const flip = () => {
      if (document.visibilityState !== "visible") {
        left = Date.now();
        save();
        looked.current = false;
        return;
      }
      if (!left || Date.now() - left < SAME_LOOK_MS) {
        looked.current = left > 0;
        return;
      }
      setBefore(lastLook(safeStorage(), Date.now()));
      setTurn((n) => n + 1);
      back.current();
    };
    document.addEventListener("visibilitychange", flip);
    return () => {
      document.removeEventListener("visibilitychange", flip);
      save();
    };
  }, [save]);

  return before;
}
