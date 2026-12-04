import { useCallback, useEffect, useState } from "react";
import { cardKey } from "../api/board";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import { InspectorDrawer } from "../inspector";
import { PaneNavContext, PaneNavHost, PaneNavHostContext } from "../layout/nav";
import { focusStop, stopsIn } from "../layout/rowNav";
import { useRowNav } from "../layout/useRowNav";
import { BUILTIN_ARRANGEMENTS } from "../layout/presets";
import { Workbench } from "../layout/Workbench";
import { DISPATCH_PANES } from "../panes";
import { InspectProvider, useInspector } from "../panes/inspect";
import { PaneMemoryProvider } from "../panes/memory";
import { useBoard, useBoardStore } from "../store/react";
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

const SKIPS: ReadonlyArray<readonly [string, string]> = [
  ["needs", "Needs you"],
  ["issues", "Issues in progress"],
  ["prs", "PRs in progress"],
  ["initiatives", "Initiatives"],
];

function paneEl(id: string): HTMLElement | null {
  return document.querySelector<HTMLElement>(`[data-pane="${id}"]`);
}

function focusBody(el: HTMLElement): void {
  const target = el.querySelector<HTMLElement>(".pane-body") ?? el;
  target.tabIndex = -1;
  target.focus();
}

function focusPane(el: HTMLElement): void {
  const first = stopsIn(el.querySelector<HTMLElement>(".pane-body") ?? el)[0];
  if (first) focusStop(first);
  else focusBody(el);
}

function whenPane(id: string, then: (pane: HTMLElement) => boolean, miss: () => void, frames = FIND_FRAMES): void {
  requestAnimationFrame(() => {
    const pane = paneEl(id);
    if (pane && then(pane)) return;
    if (frames > 0) whenPane(id, then, miss, frames - 1);
    else miss();
  });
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

  const store = useBoardStore();
  const [said, setSaid] = useState("");
  const goToCard = useCallback(
    (id: string | null) => {
      const now = id ? (store.getState().board?.cards ?? []).find((c) => c.id === id) : undefined;
      const key = now ? cardKey(now) : null;
      nav.reveal("needs");
      setSaid("");
      whenPane(
        "needs",
        (pane) => {
          const item = key ? [...pane.querySelectorAll<HTMLElement>(".nc-item")].find((el) => el.dataset.key === key) : undefined;
          const card = item?.querySelector<HTMLElement>("article.nc") ?? null;
          if (card) {
            focusStop(card);
            return true;
          }
          if (id) return false;
          const top = pane.querySelector<HTMLElement>("article.nc") ?? pane.querySelector<HTMLElement>(".all-clear");
          if (top) focusStop(top);
          return top !== null;
        },
        () => {
          const pane = paneEl("needs");
          if (pane) focusBody(pane);
          const held = !!key && (store.getState().board?.cards ?? []).some((c) => cardKey(c) === key);
          if (id) setSaid(held ? `${id} is hidden by the filter.` : `${id} is no longer waiting.`);
        },
      );
    },
    [nav, store],
  );
  const skipTo = useCallback(
    (id: string) => {
      nav.reveal(id);
      whenPane(
        id,
        (pane) => {
          focusPane(pane);
          return true;
        },
        () => {},
      );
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
      {auth ? null : (
        <nav className="skips" aria-label="Skip links">
          {SKIPS.map(([id, name]) => (
            <a
              key={id}
              className="skip"
              href={`#pane-${id}-body`}
              onClick={(e) => {
                e.preventDefault();
                skipTo(id);
              }}
            >
              {`Skip to ${name}`}
            </a>
          ))}
        </nav>
      )}
      <p className="sr" role="status" aria-live="polite">
        {said}
      </p>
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
