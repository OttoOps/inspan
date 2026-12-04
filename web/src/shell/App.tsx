import { useCallback, useEffect, useState } from "react";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import { InspectorDrawer } from "../inspector";
import { PaneNavContext, PaneNavHost, PaneNavHostContext } from "../layout/nav";
import { useRowNav } from "../layout/useRowNav";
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
  const [nav] = useState(() => new PaneNavHost());
  return (
    <PaneNavHostContext.Provider value={nav}>
      <PaneNavContext.Provider value={nav.reveal}>
        <InspectProvider>
          <FilterProvider>
            <Shell initialPrefs={initialPrefs} storage={storage} nav={nav} />
          </FilterProvider>
        </InspectProvider>
      </PaneNavContext.Provider>
    </PaneNavHostContext.Provider>
  );
}

const FIND_FRAMES = 20;

function focusCard(id: string | null, frames = FIND_FRAMES): void {
  const pane = document.querySelector<HTMLElement>('[data-pane="needs"]');
  const card = id ? pane?.querySelector<HTMLElement>(`article.nc[data-card="${CSS.escape(id)}"]`) : null;
  const el = card ?? pane?.querySelector<HTMLElement>("article.nc") ?? pane?.querySelector<HTMLElement>(".all-clear");
  if (el && (!id || card)) {
    el.focus();
    el.scrollIntoView?.({ block: "nearest" });
    return;
  }
  if (frames > 0) requestAnimationFrame(() => focusCard(id, frames - 1));
  else el?.focus();
}

function Shell({ initialPrefs, storage, nav }: AppProps & { nav: PaneNavHost }) {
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

  const goToCard = useCallback(
    (id: string | null) => {
      nav.reveal("needs");
      requestAnimationFrame(() => focusCard(id));
    },
    [nav],
  );
  const onNeedsJump = useCallback(() => {
    closeInspector(false);
    goToCard(null);
  }, [closeInspector, goToCard]);
  const inspect = inspector.inspect;
  useRowNav(useCallback((id: string, from: HTMLElement) => inspect({ kind: "card", key: id }, from), [inspect]));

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
      {auth ? null : <InspectorDrawer onGoToCard={goToCard} />}
      <ShortcutsDialog open={keysOpen} onClose={() => setKeysOpen(false)} />
    </div>
  );
}
