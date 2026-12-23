import { createContext, useMemo, useState } from "react";
import type { PrefStorage } from "../theme/prefs";
import { FLICK_PX_PER_MS } from "./swipe";

const KEY = "t3board.haptics";
const RETREAT_PX = 12;
const MIN_GAP_MS = 80;
const LIGHT = 8;
const FULL = 16;
const MS = { light: LIGHT, ready: FULL, retreat: LIGHT, select: 10, release: [FULL, MIN_GAP_MS - FULL, LIGHT] };

function active() {
  return !document.hidden && navigator.userActivation?.hasBeenActive !== false;
}

function pulse(cue: keyof typeof MS, delay = 0) {
  if (!active()) return;
  if (delay > 0) {
    const stop = new AbortController();
    const timer = window.setTimeout(() => {
      stop.abort();
      pulse(cue);
    }, delay);
    const cancel = () => {
      window.clearTimeout(timer);
      stop.abort();
    };
    window.addEventListener("blur", cancel, { signal: stop.signal });
    for (const event of ["pointerdown", "keydown", "visibilitychange"]) {
      window.addEventListener(event, cancel, { capture: true, signal: stop.signal });
    }
    return;
  }
  try {
    navigator.vibrate(MS[cue]);
  } catch {
    return;
  }
}

interface Haptics {
  play?: typeof pulse;
  setEnabled: (on: boolean) => void;
}

export const HapticsContext = createContext<Haptics | null>(null);

export function useHapticPreference(storage: PrefStorage | null): Haptics | null {
  const [enabled, set] = useState(() => {
    try {
      return storage?.getItem(KEY) === "on";
    } catch {
      return false;
    }
  });
  return useMemo(() => typeof navigator.vibrate !== "function" ? null : {
    play: enabled ? pulse : undefined,
    setEnabled(on: boolean) {
      set(on);
      if (on) pulse("ready");
      try {
        storage?.setItem(KEY, on ? "on" : "off");
      } catch {
        return;
      }
    },
  }, [enabled, storage]);
}

export class SnapFeedback {
  private side = 0;
  private lastPulse = -Infinity;
  private slowRow = false;

  constructor(private play: typeof pulse, private rowDownAt?: number) {}

  move(offset: number, threshold: number, eventTime?: number) {
    if (performance.now() - this.lastPulse < MIN_GAP_MS || !active()) return;
    const distance = Math.abs(offset);
    if (this.rowDownAt !== undefined && eventTime !== undefined) {
      this.slowRow = distance < threshold / 2 && distance < FLICK_PX_PER_MS * (eventTime - this.rowDownAt);
      this.rowDownAt = undefined;
      if (this.slowRow) this.play("light");
    }
    const next = distance >= threshold ? Math.sign(offset) : 0;
    if (this.side === next || (!next && distance > threshold - RETREAT_PX)) return;
    this.side = next;
    this.play(next ? "ready" : "retreat");
    this.lastPulse = performance.now();
  }

  commit() {
    const gap = performance.now() - this.lastPulse;
    if (!this.side && gap >= MIN_GAP_MS) this.play("ready");
    if (this.side && this.slowRow) this.play("release", Math.max(0, Math.ceil(MIN_GAP_MS - gap)));
  }
}
