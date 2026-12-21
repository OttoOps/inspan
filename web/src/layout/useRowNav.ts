import { useEffect, useRef } from "react";
import { useFilterController } from "../filter/FilterProvider";
import { modalOpen, singleKey, typingInto } from "../shell/keys";
import { backToList, edgeRow, moveRow, openerOf, ROW_STOPS, stopOf } from "./rowNav";

const STEPS: Readonly<Record<string, 1 | -1>> = { ArrowDown: 1, ArrowUp: -1 };
const EDGES: Readonly<Record<string, "first" | "last">> = { Home: "first", End: "last" };

function onRow(target: EventTarget | null): target is HTMLElement {
  return target instanceof HTMLElement && target.matches(ROW_STOPS);
}

function plainKey(e: KeyboardEvent): boolean {
  return !e.defaultPrevented && !e.isComposing && !e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey;
}

export function useRowNav(onCard: (id: string, from: HTMLElement) => void): void {
  const card = useRef(onCard);
  card.current = onCard;
  const filter = useFilterController();
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (plainKey(e) && onRow(e.target) && !modalOpen()) {
        const step = STEPS[e.key];
        const edge = EDGES[e.key];
        if (step && moveRow(document, e.target, step)) return e.preventDefault();
        if (edge && edgeRow(document, e.target, edge)) return e.preventDefault();
      }
      if (!singleKey(e)) return;
      if (e.key === "j" || e.key === "k") {
        if (moveRow(document, document.activeElement, e.key === "j" ? 1 : -1)) e.preventDefault();
        return;
      }
      if (e.key !== "Enter" && e.key !== " ") return;
      const row = onRow(e.target) && e.target.tagName !== "BUTTON" ? e.target : null;
      if (!row) return;
      const id = row.matches("article.nc") ? row.dataset.card : undefined;
      if (id) {
        e.preventDefault();
        card.current(id, row);
        return;
      }
      const opener = row.querySelector<HTMLElement>(".ini-summary") ?? openerOf(row);
      if (!opener) return;
      e.preventDefault();
      opener.click();
    };
    const onEscape = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || !plainKey(e) || modalOpen()) return;
      const t = e.target;
      if (!(t instanceof HTMLElement) || t.closest("[role=dialog], dialog, [role=menu]")) return;
      if (typingInto(t)) {
        e.preventDefault();
        if (!backToList(document, t)) t.blur();
        return;
      }
      const snap = filter?.getSnapshot();
      if (snap && (snap.draft || snap.filter.q)) return;
      const row = stopOf(t);
      if (!row || row === t) return;
      e.preventDefault();
      backToList(document, t);
    };
    document.addEventListener("keydown", onKey);
    window.addEventListener("keydown", onEscape);
    return () => {
      document.removeEventListener("keydown", onKey);
      window.removeEventListener("keydown", onEscape);
    };
  }, [filter]);
}
