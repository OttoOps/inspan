import { createContext, useMemo, useState } from "react";
import type { PrefStorage } from "../theme/prefs";

const KEY = "t3board.haptics";
const MS = { ready: 16, retreat: 8, select: 10 };
const RETREAT_PX = 12;
const MIN_GAP_MS = 80;

function active() {
  return !document.hidden && navigator.userActivation?.hasBeenActive !== false;
}

function pulse(cue: keyof typeof MS) {
  if (!active()) return;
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
  private last = -Infinity;

  constructor(private play: typeof pulse) {}

  move(offset: number, threshold: number, time: number) {
    if (time - this.last < MIN_GAP_MS) return;
    const distance = Math.abs(offset);
    const next = distance >= threshold ? Math.sign(offset) : 0;
    if (this.side === next || (!next && distance > threshold - RETREAT_PX) || !active()) return;
    this.side = next;
    this.last = time;
    this.play(next ? "ready" : "retreat");
  }

  commit(time: number) {
    if (!this.side && time - this.last >= MIN_GAP_MS) this.play("ready");
  }
}
