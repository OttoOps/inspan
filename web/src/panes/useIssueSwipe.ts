import { useCallback, useContext, useLayoutEffect, useRef, useState, type MouseEvent, type PointerEvent } from "react";
import { issueLaunchIdentity, type IssueStep } from "../api/board";
import type { NewIssueView } from "../api/generated/NewIssueView";
import { HapticsContext, SnapFeedback } from "../layout/haptics";
import { insideScreen, Swipe } from "../layout/swipe";

interface Drag {
  id: number;
  swipe: Swipe;
  row: HTMLElement;
  width: number;
  step?: IssueStep;
  feedback?: SnapFeedback;
}

export function useIssueSwipe(issue: NewIssueView, enabled: boolean, canLaunch: boolean, flip: IssueStep, commit: (step: IssueStep) => boolean) {
  const { target, nodeId } = issueLaunchIdentity(issue);
  const play = useContext(HapticsContext)?.play;
  const drag = useRef<Drag | null>(null);
  const swallow = useRef(false);
  const [preview, setPreview] = useState<IssueStep | null>(null);

  const blockFling = useCallback((e: TouchEvent) => {
    if (drag.current?.step && e.touches.length === 1 && e.cancelable) e.preventDefault();
  }, []);
  const reset = useCallback(() => {
    const d = drag.current;
    if (!d) return;
    drag.current = null;
    window.removeEventListener("pointerdown", reset, true);
    window.removeEventListener("blur", reset);
    window.removeEventListener("resize", reset);
    d.row.removeEventListener("touchmove", blockFling);
    d.row.style.removeProperty("--swipe-x");
    d.row.style.removeProperty("--swipe-width");
    d.row.removeAttribute("data-ready");
    setPreview(null);
  }, [blockFling]);
  useLayoutEffect(() => reset, [reset, issue.id, target, nodeId, enabled, canLaunch, flip, play]);

  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    swallow.current = false;
    if (!enabled || !e.isPrimary || e.pointerType !== "touch" || !insideScreen(e.clientX)) return;
    if ((e.target as Element).closest("a, button:not(.ni-t), input, label, .nf-deck, .ni-pane[data-picking]")) return;
    const width = e.currentTarget.clientWidth;
    if (!width) return;
    drag.current = {
      id: e.pointerId, row: e.currentTarget, width, swipe: new Swipe(e.clientX, e.clientY, e.timeStamp),
      feedback: play && new SnapFeedback(play, e.timeStamp),
    };
    window.addEventListener("pointerdown", reset, true);
    window.addEventListener("blur", reset);
    window.addEventListener("resize", reset);
    e.currentTarget.addEventListener("touchmove", blockFling, { passive: false });
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId) return;
    const result = d.swipe.move(e.clientX, e.clientY, e.timeStamp);
    if (result === "wait") return;
    if (result === "cancel") return reset();
    if (!d.step && (document.querySelector(".rmenu") || String(window.getSelection() ?? ""))) return reset();
    swallow.current = true;
    const dx = d.swipe.dx;
    if (dx > 0 && !canLaunch) return reset();
    const step = dx > 0 ? "launch" : flip;
    if (step !== d.step) {
      d.step = step;
      d.row.style.setProperty("--swipe-width", String(d.width));
      setPreview(step);
    }
    const offset = Math.max(-d.width, Math.min(d.width, dx));
    const halfway = d.width / 2;
    d.row.style.setProperty("--swipe-x", String(offset));
    d.row.toggleAttribute("data-ready", Math.abs(dx) >= halfway);
    d.feedback?.move(dx, halfway, e.timeStamp);
  };
  const onPointerUp = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId) return;
    reset();
    if (!enabled || !d.step || d.row.clientWidth !== d.width) return;
    d.swipe.move(e.clientX, e.clientY, e.timeStamp);
    if ((d.swipe.dx > 0) !== (d.step === "launch") || !d.swipe.commit(d.width / 2, e.timeStamp)) return;
    if (d.step === "launch" ? !canLaunch : d.step !== flip) return;
    if (commit(d.step)) d.feedback?.commit();
  };
  const onClickCapture = (e: MouseEvent<HTMLDivElement>) => {
    if (!swallow.current || !e.detail) return;
    swallow.current = false;
    e.preventDefault();
    e.stopPropagation();
  };
  return { preview, handlers: { onPointerDown, onPointerMove, onPointerUp, onPointerCancel: reset, onLostPointerCapture: reset, onClickCapture } };
}
