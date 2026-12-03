import { useMemo } from "react";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { PaneSummary } from "../layout/registry";
import { useBoard } from "../store/react";

function firstLine(text: string): string {
  return text.split("\n", 1)[0]?.trim() ?? "";
}

function GateCard({ card }: { card: PlacedCard }) {
  const blocker = card.kind === "blocker";
  return (
    <li className={blocker ? "gate-card kind-blocker" : "gate-card"} data-card={card.id}>
      <p className="gate-tag">{blocker ? "Blocker" : "Gate"}</p>
      <p className="row-title">{firstLine(card.text) || card.id}</p>
      <p className="row-meta">
        <span className="badge">{card.label ?? card.id}</span>
      </p>
    </li>
  );
}

export function NeedsYou() {
  const board = useBoard((s) => s.board);
  if (!board) return <p className="pane-note">Loading the board.</p>;
  if (board.cards.length === 0) {
    return (
      <p className="all-clear" role="status">
        All clear. Nothing is waiting on you.
      </p>
    );
  }
  return (
    <ul className="gate-list">
      {board.cards.map((card) => (
        <GateCard key={card.id} card={card} />
      ))}
    </ul>
  );
}

export function useNeedsYouSummary(): PaneSummary {
  const cards = useBoard((s) => s.board?.cards);
  return useMemo(() => {
    if (!cards) return { count: null, text: "Loading", urgency: null };
    const blockers = cards.filter((c) => c.kind === "blocker").length;
    if (blockers > 0) return { count: cards.length, text: blockers === 1 ? "1 blocker" : `${blockers} blockers`, urgency: "blocker" };
    if (cards.length > 0) return { count: cards.length, text: "Waiting", urgency: "gate" };
    return { count: 0, text: "All clear", urgency: "clear" };
  }, [cards]);
}
