import { cardKey, cardThread } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { BoardStore } from "../store/store";

const ROW = ".nc[data-card], .nc-jump[data-jump-card], :is(.ini-inv-row, .ix-row, .pr-row)[data-thread]";
const rowAt = (item: EventTarget | null) => item instanceof Element ? item.closest<HTMLElement>(ROW) : null;

function identity(row: HTMLElement, cards: Map<string, PlacedCard>) {
  const { thread, trackWorker, trackAsk, jumpKey } = row.dataset;
  if (thread) return { thread, worker: trackWorker, ask: trackAsk, pr: row.matches(".pr-row"), gate: false };
  const key = jumpKey ?? row.closest<HTMLElement>(".nc-item")?.dataset.key;
  const card = key && cards.get(key);
  if (!card) return null;
  return { thread: cardThread(card), worker: card.worker?.thread, ask: card.id, pr: false, gate: card.kind === "gate" };
}

type Identity = NonNullable<ReturnType<typeof identity>>;

function related(a: Identity, b: Identity | null) {
  if (!b || b.thread !== a.thread) return false;
  if (a.ask && b.ask) return a.ask === b.ask;
  if ((a.gate && b.pr) || (b.gate && a.pr)) return false;
  return !a.worker || !b.worker || a.worker === b.worker;
}

export function trackTicket(root: HTMLElement, store: BoardStore) {
  let source: HTMLElement | null = null;
  let pending = 0;
  const marked = new Set<HTMLElement>();
  const clear = () => {
    window.clearTimeout(pending);
    watch.disconnect();
    source = null;
    for (const row of marked) delete row.dataset.tracked;
    marked.clear();
  };
  const sync = () => {
    const from = source;
    if (!from || !root.contains(from) || !from.matches(ROW) || from.closest("[hidden]")) return clear();
    const cards = new Map(store.getState().board?.cards.map((c) => [cardKey(c), c]));
    const ticket = identity(from, cards);
    if (!ticket?.thread) return clear();
    const pane = from.closest("[data-pane]");
    const matches = [...root.querySelectorAll<HTMLElement>(ROW)].filter((row) =>
      row === from || (!pane?.contains(row) && !row.closest("[hidden]") && related(ticket, identity(row, cards)))
    );
    const linked = matches.length > 1;
    for (const row of marked) {
      if (linked && matches.includes(row)) continue;
      delete row.dataset.tracked;
      marked.delete(row);
    }
    if (!linked || matches.length === marked.size) return;
    const top = from.getBoundingClientRect().top;
    const arrivals = matches.filter((row) => !marked.has(row)).map((row) => ({
      row,
      side: row === from ? "source" : row.getBoundingClientRect().top < top ? "above" : "below",
    }));
    for (const { row, side } of arrivals) {
      row.dataset.tracked = side;
      marked.add(row);
    }
  };
  const watch = new MutationObserver(sync);
  const follow = (row: HTMLElement | null, delay: boolean) => {
    if (row && row === source) return;
    clear();
    if (!row || !root.contains(row)) return;
    const show = () => {
      source = row;
      watch.observe(root, {
        childList: true, subtree: true,
        attributeFilter: ["hidden", "data-thread", "data-key", "data-jump-key", "data-track-worker", "data-track-ask", "data-card", "data-jump-card"],
      });
      sync();
    };
    if (delay) pending = window.setTimeout(show, 95);
    else show();
  };
  const over = (event: PointerEvent) => {
    if (event.pointerType === "touch" || event.buttons) return;
    const row = rowAt(event.target);
    if (row !== rowAt(event.relatedTarget)) follow(row, true);
  };
  const out = (event: PointerEvent) => {
    if (event.pointerType !== "touch" && rowAt(event.target) !== rowAt(event.relatedTarget)) clear();
  };
  const focus = (event: FocusEvent) => follow(rowAt(event.target), false);
  const blur = (event: FocusEvent) => {
    if (rowAt(event.target) !== rowAt(event.relatedTarget)) clear();
  };

  root.addEventListener("pointerover", over);
  root.addEventListener("pointerout", out);
  root.addEventListener("focusin", focus);
  root.addEventListener("focusout", blur);
  window.addEventListener("blur", clear);
  return () => {
    clear();
    root.removeEventListener("pointerover", over);
    root.removeEventListener("pointerout", out);
    root.removeEventListener("focusin", focus);
    root.removeEventListener("focusout", blur);
    window.removeEventListener("blur", clear);
  };
}
