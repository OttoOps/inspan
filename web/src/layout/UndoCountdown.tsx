import { useLayoutEffect, useRef } from "react";

const UNDO_TICK_MS = 100;
const DRAIN: Keyframe[] = [{ transform: "scaleX(1)" }, { transform: "scaleX(0)" }];

export function UndoCountdown({ until, ms, counting }: { until: number; ms: number; counting: boolean }) {
  const fill = useRef<HTMLSpanElement>(null);
  const secs = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const bar = fill.current;
    if (!bar) return;
    if (!counting || ms <= 0) {
      bar.style.transform = "scaleX(0)";
      return;
    }
    const left = () => Math.max(0, until - performance.now());
    const drain = typeof bar.animate === "function" ? bar.animate(DRAIN, { duration: ms, easing: "linear", fill: "both" }) : null;
    if (drain) drain.startTime = until - ms;
    const paint = () => {
      const l = left();
      if (!drain) bar.style.transform = `scaleX(${(l / ms).toFixed(3)})`;
      if (secs.current) secs.current.textContent = `${Math.ceil(l / 1000)}s`;
    };
    paint();
    const timer = setInterval(paint, UNDO_TICK_MS);
    return () => {
      clearInterval(timer);
      drain?.cancel();
    };
  }, [until, ms, counting]);
  return (
    <span className="nc-undo-bar" aria-hidden="true">
      <span className="nc-undo-track" aria-hidden="true">
        <span className="nc-undo-fill" ref={fill} />
      </span>
      {counting ? <span className="nc-undo-secs num" aria-hidden="true" ref={secs} /> : null}
    </span>
  );
}
