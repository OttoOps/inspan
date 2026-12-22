import { createContext, useLayoutEffect, useState, type RefObject } from "react";
import { still } from "./spring";

export const Leaving = createContext(false);

export const LEAVING = { inert: true, "data-leaving": "", role: undefined, "aria-modal": undefined } as const;

export function useLeaving(open: boolean, layer: RefObject<HTMLElement | null>, plays = true): boolean {
  const [was, setWas] = useState<"in" | "leaving" | "out">("out");
  const now = open ? "in" : was === "out" || !plays || still() ? "out" : "leaving";
  if (now !== was) setWas(now);
  const leaving = now === "leaving";

  useLayoutEffect(() => {
    if (!leaving) return;
    const el = layer.current;
    const focused = document.activeElement;
    if (focused instanceof HTMLElement && el?.contains(focused)) focused.blur();
    const moving = (el?.getAnimations?.() ?? []).filter((a) => "transitionProperty" in a);
    if (!moving.length) return setWas("out");
    let here = true;
    void Promise.allSettled(moving.map((a) => a.finished)).then(() => {
      if (here) setWas("out");
    });
    return () => {
      here = false;
    };
  }, [leaving, layer]);

  return leaving;
}
