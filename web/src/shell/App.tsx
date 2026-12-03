import { stackedDispatch } from "../layout/stackedDispatch";
import { Workbench } from "../layout/Workbench";
import { DISPATCH_PANES } from "../panes";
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
        {auth ? (
          <p className="notice" role="alert">
            {auth.message}
          </p>
        ) : (
          <Workbench panes={DISPATCH_PANES} arrangement={stackedDispatch} sidebar={prefs.skin === "workspace"} />
        )}
      </main>
    </div>
  );
}
