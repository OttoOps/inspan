import { useLayoutEffect, useRef, type RefObject } from "react";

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

export function usePhonePosition(bar: RefObject<HTMLElement | null>, page: string) {
  const positions = useRef(new Map<string, number>());
  useLayoutEffect(() => {
    const main = bar.current?.closest(".app")?.querySelector("main");
    if (!main) return;
    const key = (selector: string) => page + selector;
    const remember = (event: Event) => {
      const el = event.target;
      if (!(el instanceof HTMLElement)) return;
      const selector = SCROLLERS.find(s => el.matches(s));
      if (selector && el.clientHeight) positions.current.set(key(selector), el.scrollTop);
    };
    const frame = requestAnimationFrame(() => {
      if (main.contains(document.activeElement)) return;
      for (const selector of SCROLLERS) {
        const top = positions.current.get(key(selector));
        if (!top) continue;
        const el = main.querySelector<HTMLElement>(selector);
        if (el) el.scrollTop = top;
      }
    });
    main.addEventListener("scroll", remember, true);
    return () => {
      main.removeEventListener("scroll", remember, true);
      cancelAnimationFrame(frame);
    };
  }, [bar, page]);
}
