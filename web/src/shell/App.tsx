import { useEffect, useState } from "react";
import { BUILTIN_ARRANGEMENTS } from "../layout/presets";
import { Workbench } from "../layout/Workbench";
import { DISPATCH_PANES } from "../panes";
import { InspectProvider } from "../panes/inspect";
import { PaneMemoryProvider } from "../panes/memory";
import { useBoard } from "../store/react";
import { isStale, type Connection } from "../store/store";
import type { PrefStorage, Prefs, ThemePref } from "../theme/prefs";
import { useViewportBucket } from "./useBucket";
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
  const bucket = useViewportBucket();
  const [editingWanted, setEditing] = useState(false);
  const canEdit = bucket !== "phone" && !auth;
  const editing = editingWanted && canEdit;

  useEffect(() => {
    if (!canEdit) setEditing(false);
  }, [canEdit]);

  return (
    <div className="app">
      <header className="top">
        <span className="brand">Inspan</span>
        <div className="tools">
          {canEdit ? (
            <button className="hbtn" type="button" aria-pressed={editing} onClick={() => setEditing(!editing)}>
              Edit layout
            </button>
          ) : null}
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
          <InspectProvider>
            <PaneMemoryProvider>
              <Workbench
                panes={DISPATCH_PANES}
                presets={BUILTIN_ARRANGEMENTS}
                sidebar={prefs.skin === "workspace"}
                bucket={bucket}
                editing={editing}
                onEditingChange={setEditing}
                storage={storage}
              />
            </PaneMemoryProvider>
          </InspectProvider>
        )}
      </main>
    </div>
  );
}
