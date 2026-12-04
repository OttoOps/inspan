import { useCallback, useEffect, useState } from "react";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import { BUILTIN_ARRANGEMENTS } from "../layout/presets";
import { Workbench } from "../layout/Workbench";
import { DISPATCH_PANES } from "../panes";
import { InspectProvider, useInspector } from "../panes/inspect";
import { PaneMemoryProvider } from "../panes/memory";
import { useBoard } from "../store/react";
import type { PrefStorage, Prefs } from "../theme/prefs";
import { singleKey } from "./keys";
import { loadShortcuts } from "./shortcuts";
import { ShortcutsDialog } from "./ShortcutsDialog";
import { Telemetry } from "./Telemetry";
import { NEXT_THEME, TopBar } from "./TopBar";
import { useViewportBucket } from "./useBucket";
import { usePrefs } from "./usePrefs";

export interface AppProps {
  initialPrefs: Prefs;
  storage: PrefStorage | null;
}

export function App({ initialPrefs, storage }: AppProps) {
  useEffect(() => loadShortcuts(storage), [storage]);
  return (
    <InspectProvider>
      <FilterProvider>
        <Shell initialPrefs={initialPrefs} storage={storage} />
      </FilterProvider>
    </InspectProvider>
  );
}

function Shell({ initialPrefs, storage }: AppProps) {
  const [prefs, setPrefs] = usePrefs(initialPrefs, storage);
  const auth = useBoard((s) => s.auth);
  const bucket = useViewportBucket();
  const inspector = useInspector();
  const [editingWanted, setEditing] = useState(false);
  const [keysOpen, setKeysOpen] = useState(false);
  const canEdit = bucket !== "phone" && !auth;
  const editing = editingWanted && canEdit;
  const sidebar = prefs.skin === "workspace" && !auth && bucket !== "phone";
  const closeInspector = inspector.close;

  useEffect(() => {
    if (!canEdit) setEditing(false);
  }, [canEdit]);

  useEffect(() => {
    if (auth) closeInspector();
  }, [auth, closeInspector]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!singleKey(e)) return;
      if (e.key === "t") setPrefs({ theme: NEXT_THEME[prefs.theme] });
      else if (e.key === "d") setPrefs({ density: prefs.density === "compact" ? "comfortable" : "compact" });
      else if (e.key === "?") setKeysOpen(true);
      else return;
      e.preventDefault();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [prefs.theme, prefs.density, setPrefs]);

  const onNeedsJump = useCallback(() => closeInspector(), [closeInspector]);

  return (
    <div className="app" data-sidebar={sidebar ? "" : undefined}>
      <TopBar
        prefs={prefs}
        setPrefs={setPrefs}
        canEdit={canEdit}
        editing={editing}
        onEditingChange={setEditing}
        storage={storage}
        onShortcuts={() => setKeysOpen(true)}
      />
      <Telemetry onNeedsJump={onNeedsJump}>{auth ? null : <FilterBar />}</Telemetry>
      <main className="main">
        {auth ? (
          <p className="notice" role="alert">
            {auth.message}
          </p>
        ) : (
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
        )}
      </main>
      <ShortcutsDialog open={keysOpen} onClose={() => setKeysOpen(false)} />
    </div>
  );
}
