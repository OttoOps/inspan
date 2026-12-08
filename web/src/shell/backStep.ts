import { useEffect, useRef } from "react";

export const BACK_MARK = "inspanDrawer";

function marked(state: unknown): boolean {
  return !!state && typeof state === "object" && (state as Record<string, unknown>)[BACK_MARK] === true;
}

function stateWithMark(): Record<string, unknown> {
  const s: unknown = window.history.state;
  return { ...(s && typeof s === "object" ? (s as Record<string, unknown>) : {}), [BACK_MARK]: true };
}

export function useBackStep(open: boolean, onBack: () => boolean | void, onLand: () => void): void {
  const held = useRef(false);
  const leaving = useRef<"close" | "skip" | null>(null);
  const kept = useRef<Element | null>(null);
  const url = useRef("");
  const openNow = useRef(open);
  const back = useRef(onBack);
  const land = useRef(onLand);
  openNow.current = open;
  back.current = onBack;
  land.current = onLand;

  const hold = useRef(() => {
    if (held.current || leaving.current) return;
    if (marked(window.history.state)) {
      held.current = true;
      return;
    }
    try {
      window.history.pushState(stateWithMark(), "");
      held.current = true;
    } catch {
      held.current = false;
    }
  });

  useEffect(() => {
    if (open) {
      hold.current();
      return;
    }
    if (!held.current) return;
    const t = setTimeout(() => {
      if (!held.current || openNow.current) return;
      held.current = false;
      if (!marked(window.history.state)) return;
      leaving.current = "close";
      kept.current = document.activeElement;
      url.current = window.location.href;
      try {
        window.history.back();
      } catch {
        leaving.current = null;
      }
    }, 0);
    return () => clearTimeout(t);
  }, [open]);

  useEffect(() => {
    const onPop = (e: PopStateEvent) => {
      const was = leaving.current;
      if (was) {
        leaving.current = null;
        if (was === "close") {
          if (url.current && window.location.href !== url.current) window.history.replaceState(window.history.state, "", url.current);
          const active = document.activeElement;
          const keep = active instanceof HTMLElement && active !== document.body && active.isConnected ? active : kept.current;
          kept.current = null;
          if (keep instanceof HTMLElement && keep !== document.body)
            setTimeout(() => {
              const now = document.activeElement;
              if (keep.isConnected && (!now || now === document.body)) keep.focus({ preventScroll: true });
            }, 0);
          land.current();
        }
        if (openNow.current) hold.current();
        return;
      }
      if (marked(e.state)) {
        if (held.current) return;
        leaving.current = "skip";
        try {
          window.history.back();
        } catch {
          leaving.current = null;
        }
        return;
      }
      if (!held.current) return;
      held.current = false;
      if (back.current() === true) {
        hold.current();
        return;
      }
      land.current();
    };
    window.addEventListener("popstate", onPop);
    return () => window.removeEventListener("popstate", onPop);
  }, []);
}
