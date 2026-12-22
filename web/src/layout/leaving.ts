import { createContext, useLayoutEffect, useState, type RefObject } from "react";
import { still } from "./spring";

export const Leaving = createContext(false);

export const LEAVING = { inert: true, "data-leaving": "", role: undefined, "aria-modal": undefined, onClose: undefined } as const;

// A closing dialog focuses whatever had focus when it opened, so nothing has it when the caller places focus itself.
function show(dialog: HTMLDialogElement, refocus: boolean) {
  if (dialog.open) return;
  if (typeof dialog.showModal !== "function") return dialog.setAttribute("open", "");
  if (!refocus && document.activeElement instanceof HTMLElement) document.activeElement.blur();
  if (dialog.hasAttribute("popover")) dialog.hidePopover();
  dialog.showModal();
  dialog.removeAttribute("popover");
}

function shut(dialog: HTMLDialogElement) {
  if (!dialog.open) return;
  if (typeof dialog.close === "function") dialog.close();
  else dialog.removeAttribute("open");
}

// A modal dialog blocks the page until it closes, and a closed one has no box to animate.
// As a manual popover it keeps its place in the top layer with the page live under it.
function release(dialog: HTMLDialogElement) {
  if (!dialog.open || !dialog.isConnected || typeof dialog.showPopover !== "function") return shut(dialog);
  dialog.style.setProperty("--dim", getComputedStyle(dialog, "::backdrop").opacity);
  dialog.setAttribute("popover", "manual");
  dialog.close();
  dialog.showPopover();
}

export function useLeaving(open: boolean, layer: RefObject<HTMLElement | null>, { plays = true, refocus = true } = {}): boolean {
  const [was, setWas] = useState<"in" | "leaving" | "out">("out");
  const now = open ? "in" : was === "out" || !plays || still() ? "out" : "leaving";
  if (now !== was) setWas(now);
  const leaving = now === "leaving";

  useLayoutEffect(() => {
    const el = layer.current;
    const dialog = el instanceof HTMLDialogElement ? el : null;
    if (open) {
      if (dialog) show(dialog, refocus);
      return;
    }
    if (!leaving) {
      if (!dialog) return;
      shut(dialog);
      return dialog.removeAttribute("popover");
    }
    const focused = document.activeElement;
    if (focused instanceof HTMLElement && el?.contains(focused)) focused.blur();
    if (dialog) release(dialog);
    const moving = (el?.getAnimations?.() ?? []).filter((a) => "transitionProperty" in a);
    if (!moving.length) return setWas("out");
    let here = true;
    void Promise.allSettled(moving.map((a) => a.finished)).then(() => {
      if (here) setWas("out");
    });
    return () => {
      here = false;
    };
  }, [open, leaving, layer, refocus]);

  return leaving;
}
