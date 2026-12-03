import type { PlacedCard } from "../api/generated/PlacedCard";
import { useBoard } from "../store/react";
import { isStale, type Connection } from "../store/store";
import type { PrefStorage, Prefs, ThemePref } from "../theme/prefs";
import { usePrefs } from "./usePrefs";

const CONNECTION_LABEL: Record<Connection, string> = {
  connecting: "Connecting",
  live: "Live",
  offline: "Offline, reconnecting",
  auth: "Signed out",
};

const NEXT_THEME: Record<ThemePref, ThemePref> = { dark: "light", light: "system", system: "dark" };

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

function NeedsYou({ cards }: { cards: readonly PlacedCard[] }) {
  if (cards.length === 0) {
    return (
      <p className="all-clear" role="status">
        All clear. Nothing is waiting on you.
      </p>
    );
  }
  return (
    <section className="panel" aria-labelledby="needs-h">
      <div className="panel-head">
        <h2 id="needs-h">Needs you</h2>
        <span className="num">{cards.length}</span>
      </div>
      <ul className="rows">
        {cards.map((card) => (
          <GateCard key={card.id} card={card} />
        ))}
      </ul>
    </section>
  );
}

export interface AppProps {
  initialPrefs: Prefs;
  storage: PrefStorage | null;
}

export function App({ initialPrefs, storage }: AppProps) {
  const [prefs, setPrefs] = usePrefs(initialPrefs, storage);
  const connection = useBoard((s) => s.connection);
  const board = useBoard((s) => s.board);
  const stale = useBoard(isStale);
  const auth = useBoard((s) => s.auth);

  return (
    <div className="app">
      <header className="top">
        <span className="brand">Inspan</span>
        <div className="tools">
          <button className="hbtn" type="button" onClick={() => setPrefs({ theme: NEXT_THEME[prefs.theme] })}>
            Theme: {prefs.theme}
          </button>
          <button
            className="hbtn"
            type="button"
            aria-pressed={prefs.density === "compact"}
            onClick={() => setPrefs({ density: prefs.density === "compact" ? "comfortable" : "compact" })}
          >
            Compact
          </button>
          <button
            className="hbtn"
            type="button"
            onClick={() => setPrefs({ skin: prefs.skin === "dispatch" ? "workspace" : "dispatch" })}
          >
            Layout: {prefs.skin}
          </button>
        </div>
      </header>
      <div className="tele" role="status" aria-live="polite">
        <span className="conn" data-conn={connection}>
          <span className="dot" aria-hidden="true" />
          {CONNECTION_LABEL[connection]}
        </span>
        {stale && !auth ? <span className="stale">Stale</span> : null}
        {board && !auth ? (
          <span className="num">
            {board.capacity.slotsUsed} / {board.capacity.slotsCap} slots
          </span>
        ) : null}
        {board && !auth ? <span className="num">{board.counts.tickets} tickets</span> : null}
      </div>
      <main className="main">
        <div className="workspace">
          {auth ? (
            <p className="notice" role="alert">
              {auth.message}
            </p>
          ) : board ? (
            <NeedsYou cards={board.cards} />
          ) : (
            <p className="row-meta">Loading the board.</p>
          )}
        </div>
      </main>
    </div>
  );
}
