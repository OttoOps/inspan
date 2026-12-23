import { useLayoutEffect, type RefObject } from "react";

const SCROLLERS = [
  ".phone-page[role=tabpanel]",
  ".phone-pane:not([hidden]) > .pane-body",
  ".phone-pane:not([hidden]) [data-keep-scroll]",
  ".stack",
  ".stack-pane[data-pane=flow] > .pane-body",
  ".pair",
  ".af-list",
  ".fin-list",
];

export function usePhonePosition(root: RefObject<HTMLElement | null>, positions: Map<string, number>, page: string) {
  useLayoutEffect(() => {
    const main = root.current;
    if (!main) return;
    const key = (selector: string) => page + selector;
    const remember = (event: Event) => {
      const el = event.target;
      if (!(el instanceof HTMLElement) || main.inert) return;
      const selector = SCROLLERS.find(s => el.matches(s));
      if (selector && el.clientHeight) positions.set(key(selector), el.scrollTop);
    };
    const restore = () => {
      if (main.contains(document.activeElement)) return;
      for (const selector of SCROLLERS) {
        const top = positions.get(key(selector));
        if (!top) continue;
        const el = main.querySelector<HTMLElement>(selector);
        if (el) el.scrollTop = top;
      }
    };
    restore();
    const frame = requestAnimationFrame(restore);
    main.addEventListener("scroll", remember, true);
    return () => {
      main.removeEventListener("scroll", remember, true);
      cancelAnimationFrame(frame);
    };
  }, [root, positions, page]);
}
