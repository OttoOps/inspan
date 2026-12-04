import { useEffect, useRef } from "react";
import { singleKey } from "../shell/keys";
import { moveRow, openerOf, ROW_STOPS } from "./rowNav";

export function useRowNav(onCard: (id: string, from: HTMLElement) => void): void {
  const card = useRef(onCard);
  card.current = onCard;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!singleKey(e)) return;
      if (e.key === "j" || e.key === "k") {
        if (moveRow(document, document.activeElement, e.key === "j" ? 1 : -1)) e.preventDefault();
        return;
      }
      if (e.key !== "Enter" && e.key !== " ") return;
      const row = e.target instanceof HTMLElement && e.target.matches(ROW_STOPS) && e.target.tagName !== "BUTTON" ? e.target : null;
      if (!row) return;
      const id = row.matches("article.nc") ? row.dataset.card : undefined;
      if (id) {
        e.preventDefault();
        card.current(id, row);
        return;
      }
      const opener = openerOf(row);
      if (!opener) return;
      e.preventDefault();
      opener.click();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);
}
