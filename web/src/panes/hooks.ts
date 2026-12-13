import { useEffect, useEffectEvent, useState } from "react";

export const AGE_TICK_MS = 30000;

export function useDeadline(at: number, onExpire: (now: number) => void): void {
  const expire = useEffectEvent(onExpire);
  useEffect(() => {
    if (!Number.isFinite(at)) return;
    const check = () => {
      const now = Date.now();
      if (now < at) timer = window.setTimeout(check, at - now);
      else expire(now);
    };
    let timer = window.setTimeout(check, Math.max(0, at - Date.now()));
    return () => window.clearTimeout(timer);
  }, [at]);
}

export function useNow(every: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), every);
    return () => clearInterval(timer);
  }, [every]);
  return now;
}
