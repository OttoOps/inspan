export interface Span {
  left: number;
  right: number;
}

export function dockSpan(el: Element | null | undefined): Span {
  const dock = el?.closest(".bench-dock");
  if (!dock) return { left: -Infinity, right: Infinity };
  const left = dock.getBoundingClientRect().left + dock.clientLeft;
  return { left, right: left + dock.clientWidth };
}

export function offDock(b: Span, dock: Span): boolean {
  return b.right <= dock.left || b.left >= dock.right;
}

export function watchClips(watch: ResizeObserver, el: Element | null | undefined): void {
  for (const box of [el?.closest(".pane-body"), el?.closest(".bench-dock")]) if (box) watch.observe(box);
}
