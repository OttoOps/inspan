import { useCallback, useEffect, useRef, useState } from "react";
import { cardKey } from "../api/board";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import { RunProvider } from "../graph/RunDialog";
import { InspectorDrawer } from "../inspector";
import { Composer } from "../launch/Composer";
import { ComposerProvider, useComposer } from "../launch/ComposerProvider";
import { PaneNavContext, PaneNavHost, PaneNavHostContext } from "../layout/nav";
import { firstRow, focusStop, openerOf as rowOpener, stopsIn } from "../layout/rowNav";
import { useRowNav } from "../layout/useRowNav";
import { BUILTIN_ARRANGEMENTS } from "../layout/presets";
import { Workbench } from "../layout/Workbench";
import { InspectProvider, useInspector } from "../panes/inspect";
import { useShowFinished } from "../panes/Finished";
import { TICKET_SHOW_KEY } from "../panes/IssuesInProgress";
import { PaneMemoryProvider, usePaneMemory } from "../panes/memory";
import { useBoard, useBoardStore } from "../store/react";
import type { PrefStorage, Prefs } from "../theme/prefs";
import { singleKey } from "./keys";
import { loadShortcuts } from "./shortcuts";
import { AuthScreen } from "./AuthScreen";
import { useBackStep } from "./backStep";
import { CardGo, TicketGo, type TicketWhere } from "../panes/RefChip";
import { ShortcutsDialog } from "./ShortcutsDialog";
import { Telemetry } from "./Telemetry";
import { NEXT_THEME, TopBar } from "./TopBar";
import { useViewportBucket } from "./useBucket";
import { usePrefs } from "./usePrefs";
import { VoiceProvider } from "../voice/Voice";
import { isLoopbackHost } from "../api/csrf";
import { SettingsDialog } from "../settings/SettingsDialog";
import { SettingsProvider, useSettings } from "../settings/SettingsProvider";
import { initialView, PanePair, PaneStack, saveView, SoloPane, viewFromHash, viewOfPane, VIEWS, viewSpec, ViewTabs, type ViewId } from "./views";

export interface AppProps {
  initialPrefs: Prefs;
  storage: PrefStorage | null;
  loopback?: boolean;
}

export function App({ initialPrefs, storage, loopback = isLoopbackHost(window.location.hostname) }: AppProps) {
  useEffect(() => loadShortcuts(storage), [storage]);
  const [nav] = useState(() => new PaneNavHost());
  const [view, setViewState] = useState<ViewId>(() => initialView(storage));
  const setView = useCallback(
    (id: ViewId) => {
      setViewState(id);
      saveView(id, storage);
    },
    [storage],
  );
  const reveal = useCallback(
    (id: string) => {
      const owner = viewOfPane(id);
      if (owner && !nav.owns(id)) setView(owner);
      nav.reveal(id);
    },
    [nav, setView],
  );
  useEffect(() => {
    const onHash = () => {
      const id = viewFromHash(window.location.hash);
      if (id) setView(id);
    };
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, [setView]);
  return (
    <PaneNavHostContext.Provider value={nav}>
      <PaneNavContext.Provider value={reveal}>
        <InspectProvider>
          <FilterProvider>
            <PaneMemoryProvider>
              <VoiceProvider storage={storage}>
                <SettingsProvider loopback={loopback}>
                  <ComposerProvider>
                    <RunProvider>
                      <Shell initialPrefs={initialPrefs} storage={storage} reveal={reveal} view={view} setView={setView} />
                    </RunProvider>
                  </ComposerProvider>
                </SettingsProvider>
              </VoiceProvider>
            </PaneMemoryProvider>
          </FilterProvider>
        </InspectProvider>
      </PaneNavContext.Provider>
    </PaneNavHostContext.Provider>
  );
}

const FIND_FRAMES = 20;
const G_MS = 1500;

const SKIPS: Readonly<Record<ViewId, ReadonlyArray<readonly [string, string]>>> = {
  dispatch: [
    ["needs", "Needs you"],
    ["issues", "Issues in progress"],
    ["prs", "PRs in progress"],
    ["initiatives", "Initiatives"],
  ],
  issues: [["newIssues", "New issues"]],
  queue: [
    ["flow", "Flow queue"],
    ["runs", "Flow runs"],
    ["routing", "Launch routing"],
  ],
  activity: [
    ["activity", "Activity"],
    ["finished", "Finished"],
  ],
};

interface ShellProps extends AppProps {
  reveal: (id: string) => void;
  view: ViewId;
  setView: (id: ViewId) => void;
}

function paneEl(id: string): HTMLElement | null {
  return document.querySelector<HTMLElement>(`[data-pane="${id}"]`);
}

function focusBody(el: HTMLElement): void {
  const target = el.querySelector<HTMLElement>(".pane-body") ?? el;
  target.tabIndex = -1;
  target.focus();
}

function focusPane(el: HTMLElement): void {
  const body = el.querySelector<HTMLElement>(".pane-body");
  const first = stopsIn(body ?? el)[0];
  if (first) return focusStop(first);
  if (body?.hasChildNodes() ?? true) return focusBody(el);
  const tool = el.querySelector<HTMLElement>(".pane-bar button, .pane-bar a[href]");
  if (tool) tool.focus();
  else focusBody(el);
}

function focusMain(): void {
  const main = document.querySelector<HTMLElement>("main.main");
  if (!main) return;
  main.tabIndex = -1;
  main.focus();
}

function whenPane(id: string, then: (pane: HTMLElement) => boolean, miss: () => void, frames = FIND_FRAMES): void {
  requestAnimationFrame(() => {
    const pane = paneEl(id);
    if (pane && then(pane)) return;
    if (frames > 0) whenPane(id, then, miss, frames - 1);
    else miss();
  });
}

function Shell({ initialPrefs, storage, reveal, view, setView }: ShellProps) {
  const [prefs, setPrefs] = usePrefs(initialPrefs, storage);
  const auth = useBoard((s) => s.auth);
  const bucket = useViewportBucket();
  const inspector = useInspector();
  const [editingWanted, setEditing] = useState(false);
  const [keysOpen, setKeysOpen] = useState(false);
  const canEdit = bucket !== "phone" && !auth && view === "dispatch";
  const editing = editingWanted && canEdit;
  const sidebar = prefs.skin === "workspace" && !auth && bucket !== "phone";
  const closeInspector = inspector.close;
  const composer = useComposer();
  const showComposer = composer.show;
  const settings = useSettings();
  const [said, setSaid] = useState("");
  const closeComposer = composer.close;

  const drawerOpen = inspector.current !== null || composer.open;
  const openedOn = useRef(view);
  const wasOpen = useRef(false);
  if (drawerOpen && !wasOpen.current) openedOn.current = view;
  wasOpen.current = drawerOpen;
  useBackStep(
    drawerOpen,
    () => {
      closeInspector(true);
      closeComposer(true);
    },
    () => {
      const shown = viewFromHash(window.location.hash);
      if (shown ? shown !== view : view !== openedOn.current) saveView(view, storage);
      openedOn.current = view;
    },
  );

  useEffect(() => {
    if (!canEdit) setEditing(false);
  }, [canEdit]);

  useEffect(() => {
    if (auth) closeInspector();
  }, [auth, closeInspector]);

  const landFocus = useRef(false);
  const goView = useCallback(
    (id: ViewId, focus = false) => {
      if (id === view) return closeInspector(true);
      closeInspector(false);
      landFocus.current = focus;
      setView(id);
      setSaid(`${viewSpec(id).title}.`);
    },
    [view, closeInspector, setView],
  );
  useEffect(() => {
    if (!landFocus.current) return;
    landFocus.current = false;
    const frame = requestAnimationFrame(() => {
      const main = document.getElementById(`view-${view}`);
      if (!main) return;
      const stop = firstRow(main);
      if (stop) return focusStop(rowOpener(stop) ?? stop);
      const body = main.querySelector<HTMLElement>(".pane-body");
      if (body) focusStop(body);
    });
    return () => cancelAnimationFrame(frame);
  }, [view]);

  const gWait = useRef(0);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const plain = singleKey(e);
      if (!plain && !singleKey(e, ".insp")) return;
      if (gWait.current) {
        const to = VIEWS.find((v) => v.go === e.key);
        window.clearTimeout(gWait.current);
        gWait.current = 0;
        if (to) {
          e.preventDefault();
          goView(to.id, true);
        }
        return;
      }
      if (e.key === "g") {
        window.clearTimeout(gWait.current);
        gWait.current = window.setTimeout(() => (gWait.current = 0), G_MS);
        return;
      }
      if (!plain) return;
      const digit = VIEWS.find((v) => v.digit === e.key);
      if (digit && !(e.target instanceof Element && e.target.closest("article.nc"))) {
        e.preventDefault();
        goView(digit.id, true);
        return;
      }
      if (e.key === "l" || e.key === "a") showComposer(e.key === "l" ? "launch" : "ask");
      else if (e.key === "t") setPrefs({ theme: NEXT_THEME[prefs.theme] });
      else if (e.key === "d") setPrefs({ density: prefs.density === "compact" ? "comfortable" : "compact" });
      else if (e.key === "?") setKeysOpen(true);
      else return;
      e.preventDefault();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [prefs.theme, prefs.density, setPrefs, goView, showComposer]);
  useEffect(() => () => window.clearTimeout(gWait.current), []);

  const store = useBoardStore();
  const seek = useRef(0);
  const goToCard = useCallback(
    (id: string | null, then?: (card: HTMLElement) => void) => {
      const now = id ? (store.getState().board?.cards ?? []).find((c) => c.id === id) : undefined;
      const key = now ? cardKey(now) : null;
      reveal("needs");
      setSaid("");
      const n = ++seek.current;
      whenPane(
        "needs",
        (pane) => {
          if (n !== seek.current) return true;
          const item = key ? [...pane.querySelectorAll<HTMLElement>(".nc-item")].find((el) => el.dataset.key === key) : undefined;
          const card = item?.querySelector<HTMLElement>("article.nc") ?? null;
          if (card) {
            focusStop(card);
            then?.(card);
            return true;
          }
          if (id) return false;
          const top = pane.querySelector<HTMLElement>("article.nc") ?? pane.querySelector<HTMLElement>(".all-clear");
          if (top) focusStop(top);
          return top !== null;
        },
        () => {
          if (n !== seek.current) return;
          const pane = paneEl("needs");
          if (pane) focusBody(pane);
          const held = !!key && (store.getState().board?.cards ?? []).some((c) => cardKey(c) === key);
          if (id) setSaid(held ? `${id} is hidden by the filter.` : `${id} is no longer waiting.`);
        },
      );
    },
    [reveal, store],
  );
  const showFinished = useShowFinished();
  const [, showTicket] = usePaneMemory<string | null>(TICKET_SHOW_KEY, null);
  const goToTicket = useCallback(
    (thread: string, label: string, where: TicketWhere) => {
      const pane = where === "issues" ? "issues" : "finished";
      if (where === "issues") showTicket(thread);
      else showFinished(where, thread);
      const n = ++seek.current;
      reveal(pane);
      setSaid("");
      whenPane(
        pane,
        (el) => {
          if (n !== seek.current) return true;
          const row = [...el.querySelectorAll<HTMLElement>("[role=listitem][data-thread]")].find((x) => x.dataset.thread === thread && !x.closest("[hidden]"));
          if (!row) return false;
          focusStop(rowOpener(row) ?? row);
          return true;
        },
        () => {
          if (n !== seek.current) return;
          const el = paneEl(pane);
          if (el) focusBody(el);
          setSaid(`${label} is hidden by the filter.`);
        },
      );
    },
    [reveal, showFinished, showTicket],
  );
  const skipTo = useCallback(
    (id: string, name: string) => {
      reveal(id);
      whenPane(
        id,
        (pane) => {
          focusPane(pane);
          return true;
        },
        () => {
          focusMain();
          setSaid(`${name} has nothing to show.`);
        },
      );
    },
    [reveal],
  );
  const onNeedsJump = useCallback(() => {
    closeInspector(false);
    goToCard(null);
  }, [closeInspector, goToCard]);
  const inspect = inspector.inspect;
  useRowNav(useCallback((id: string, from: HTMLElement) => inspect({ kind: "card", key: id }, from), [inspect]));

  const spec = viewSpec(view);
  const solo = spec.solo;
  const everConnected = useBoard((s) => s.board !== null);
  const offline = useBoard((s) => s.connection === "offline");

  if (auth) return <AuthScreen error={auth} everConnected={everConnected} />;

  return (
    <CardGo.Provider value={goToCard}>
      <TicketGo.Provider value={goToTicket}>
      <div className="app" data-sidebar={sidebar && !solo && !spec.stack && !spec.pair ? "" : undefined} data-view={view} data-offline={offline ? "" : undefined}>
        <nav className="skips" aria-label="Skip links">
          {SKIPS[view].map(([id, name]) => (
            <a
              key={id}
              className="skip"
              href={`#pane-${id}-body`}
              onClick={(e) => {
                e.preventDefault();
                skipTo(id, name);
              }}
            >
              {`Skip to ${name}`}
            </a>
          ))}
        </nav>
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
          onSettings={(from) => settings.show(null, from)}
          settingsOpen={settings.open}
        >
          <ViewTabs view={view} onPick={goView} />
        </TopBar>
        <Telemetry onNeedsJump={onNeedsJump}>
          <FilterBar />
        </Telemetry>
        <main className="main" id={`view-${view}`} role="tabpanel" aria-labelledby={`vtab-${view}`} aria-busy={offline || undefined}>
          {solo ? (
            <SoloPane spec={solo} />
          ) : spec.stack ? (
            <PaneStack panes={spec.panes} />
          ) : spec.pair ? (
            <PanePair panes={spec.panes} />
          ) : (
            <Workbench
              panes={spec.panes}
              dock={spec.dock}
              presets={BUILTIN_ARRANGEMENTS}
              sidebar={prefs.skin === "workspace"}
              bucket={bucket}
              editing={editing}
              onEditingChange={setEditing}
              storage={storage}
            />
          )}
        </main>
        <InspectorDrawer onGoToCard={goToCard} />
        <Composer />
        <SettingsDialog />
        <ShortcutsDialog open={keysOpen} onClose={() => setKeysOpen(false)} />
      </div>
      </TicketGo.Provider>
    </CardGo.Provider>
  );
}
