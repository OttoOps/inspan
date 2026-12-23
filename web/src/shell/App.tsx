import { Suspense, useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { cardKey } from "../api/board";
import { FilterBar } from "../filter/FilterBar";
import { FilterProvider } from "../filter/FilterProvider";
import { RunProvider, useRunAsk } from "../graph/RunDialog";
import { PlanProvider, usePlan } from "../panes/PlanWork";
import { ComposerProvider, useComposer } from "../launch/ComposerProvider";
import { HapticsContext, useHapticPreference } from "../layout/haptics";
import { PaneNavContext, PaneNavHost, PaneNavHostContext } from "../layout/nav";
import { firstRow, focusStop, openerOf as rowOpener, stopsIn } from "../layout/rowNav";
import { useRowNav } from "../layout/useRowNav";
import { BUILTIN_ARRANGEMENTS } from "../layout/presets";
import { FullProvider } from "../panes/FullMessage";
import { InspectProvider, subjectElement, useInspector } from "../panes/inspect";
import { FOCUS_KEY, TriageFocusContext, type TriageFocus } from "../layout/triageFocus";
import { useShowFinished } from "../panes/Finished";
import { WorkChange } from "../panes/WorkChange";
import { useDueCount } from "../panes/attention";
import { TICKET_SHOW_KEY, useTixBy } from "../panes/IssuesInProgress";
import { REPLY_SLOT, restoreJumpFocus, showAllFor, snoozedHeadFor } from "../panes/NeedsYou";
import { TIX_BY_WORD, type TixBy } from "../panes/issues";
import { PaneMemoryProvider, usePaneMemory } from "../panes/memory";
import type { OpenVsxClient, ThemeClient, ThemeSessionClient } from "../api/themes";
import { useBoard, useBoardStore } from "../store/react";
import { SKIN_WORD, type PrefStorage, type Prefs, type PrefsPatch } from "../theme/prefs";
import { ThemeLibrary } from "../theme/library";
import type { PickTarget } from "../theme/picker";
import { PrefsContext } from "../theme/PrefsContext";
import { singleKey, setChord } from "./keys";
import { lazyPart, PartGuard } from "./lazy";
import { settingsWaiting } from "../settings/stashKey";
import { loadShortcuts } from "./shortcuts";
import { AuthScreen } from "./AuthScreen";
import { AutoUpdateOffer } from "./AutoUpdateOffer";
import { DoneToasts } from "./DoneToasts";
import { PhonePager } from "./PhonePager";
import { SwipeUndo } from "./SwipeUndo";
import { useBackStep } from "./backStep";
import { CardGo, GoCheck, HELD_SAID, OPT_EVENT, REPLY_EVENT, TicketGo, type TicketWhere } from "../panes/RefChip";
import { ShortcutsDialog } from "./ShortcutsDialog";
import { Telemetry } from "./Telemetry";
import { NEXT_THEME, THEME_WORD, TopBar } from "./TopBar";
import { useViewportBucket } from "./useBucket";
import { usePrefs } from "./usePrefs";
import { MOVED } from "../voice/dictation";
import { useDictation, VoiceProvider } from "../voice/Voice";
import { isLoopbackHost } from "../api/csrf";
import { SettingsProvider, useSettings } from "../settings/SettingsProvider";
import { initialView, PanePair, paneFromHash, PaneStack, saveView, SoloPane, viewFromHash, viewOfPane, VIEWS, viewSpec, ViewTabs, type ViewId } from "./views";

export interface AppProps {
  initialPrefs: Prefs;
  storage: PrefStorage | null;
  loopback?: boolean;
  themes?: ThemeClient;
  openVsx?: OpenVsxClient;
  themeSessions?: ThemeSessionClient;
}

export function App({ initialPrefs, storage, loopback = isLoopbackHost(window.location.hostname), themes, openVsx, themeSessions }: AppProps) {
  useEffect(() => loadShortcuts(storage), [storage]);
  const [nav] = useState(() => new PaneNavHost());
  const [view, setViewState] = useState<ViewId>(() => initialView(storage));
  const leave = useRef<(id: ViewId) => boolean>(() => true);
  const shown = useRef(view);
  shown.current = view;
  const setView = useCallback(
    (id: ViewId) => {
      if (!leave.current(id)) {
        saveView(shown.current, storage);
        return false;
      }
      setViewState(id);
      saveView(id, storage);
      return true;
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
  const canReveal = useCallback(
    (id: string) => {
      const owner = viewOfPane(id);
      return !owner || nav.owns(id) || leave.current(owner);
    },
    [nav],
  );
  useEffect(() => {
    const onHash = () => {
      const id = viewFromHash(window.location.hash);
      const pane = paneFromHash(window.location.hash);
      if (id) setView(id);
      if (pane) nav.reveal(pane);
    };
    const pane = paneFromHash(window.location.hash);
    if (pane) nav.reveal(pane);
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, [setView, nav]);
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
                      <PlanProvider>
                        <Shell initialPrefs={initialPrefs} storage={storage} themes={themes} openVsx={openVsx} themeSessions={themeSessions} reveal={reveal} canReveal={canReveal} view={view} setView={setView} leave={leave} />
                      </PlanProvider>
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

export const Workbench = lazyPart(() => import("../layout/Workbench").then((m) => m.Workbench));
export const InspectorDrawer = lazyPart(() => import("../inspector").then((m) => m.InspectorDrawer));
const Composer = lazyPart(() => import("../launch/Composer").then((m) => m.Composer));
const SettingsDialog = lazyPart(() => import("../settings/SettingsDialog").then((m) => m.SettingsDialog));

function useOnceTrue(now: boolean): boolean {
  const [seen, setSeen] = useState(now);
  if (now && !seen) setSeen(true);
  return seen || now;
}

const FIND_FRAMES = 20;
const G_MS = 1500;

const GO_PANES: Readonly<Record<string, readonly [string, string]>> = {
  t: ["issues", "Issues in progress"],
  p: ["prs", "PRs in progress"],
};

const GROUP_KEYS: Readonly<Record<string, TixBy>> = { i: "initiative", s: "state", r: "repo" };

const LIVE_CARD = "article.nc[data-card]";
const DECISION_JUMP = "button[data-jump-key]";
const itemKey = (card: Element) => card.closest<HTMLElement>(".nc-item")?.dataset.key ?? null;

function shownCard(el: Element | null): el is HTMLElement {
  return el instanceof HTMLElement && el.isConnected && !el.closest("[hidden], [aria-hidden='true']");
}

function onScreen(el: Element | null | undefined): el is HTMLElement {
  if (!(el instanceof HTMLElement) || el === document.body || !el.isConnected || el.getClientRects().length === 0) return false;
  return typeof el.checkVisibility !== "function" || el.checkVisibility({ visibilityProperty: true });
}

interface FocusEntry {
  open: boolean;
  active: HTMLElement | null;
  moved: HTMLElement | null;
  navigated: boolean;
  stop: () => void;
}

function landIn(view: ViewId) {
  const panel = document.getElementById(`view-${view}`);
  if (!panel) return;
  const main = panel.querySelector<HTMLElement>(".phone-view:not([inert])") ?? panel;
  const lead = main.querySelector<HTMLElement>("[data-lead]");
  if (lead) return focusStop(lead);
  const stop = firstRow(main);
  if (stop) return focusStop(rowOpener(stop) ?? stop);
  const body = main.querySelector<HTMLElement>(".pane-body");
  if (body) focusStop(body);
}

const SKIPS: Readonly<Record<ViewId, ReadonlyArray<readonly [string, string]>>> = {
  dispatch: [
    ["needs", "Needs you"],
    ["issues", "Issues in progress"],
    ["prs", "PRs in progress"],
    ["initiatives", "Initiatives"],
  ],
  issues: [["newIssues", "Triage"]],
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
  canReveal: (id: string) => boolean;
  view: ViewId;
  setView: (id: ViewId) => boolean;
  leave: RefObject<(id: ViewId) => boolean>;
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

function prefsSaid(patch: PrefsPatch): string {
  if (patch.theme) return `Theme: ${THEME_WORD[patch.theme]}.`;
  if (patch.layout !== undefined) return patch.layout ? `Layout: ${SKIN_WORD[patch.layout]}.` : "Layout: board default.";
  if (patch.density) return patch.density === "compact" ? "Compact rows." : "Comfortable rows.";
  if (patch.labels !== undefined) return patch.labels ? "Text labels shown." : "Text labels hidden.";
  return "";
}

function Shell({ initialPrefs, storage, themes, openVsx, themeSessions, reveal, canReveal, view, setView, leave }: ShellProps) {
  const [prefs, storePrefs] = usePrefs(initialPrefs, storage);
  const haptics = useHapticPreference(storage);
  const [said, setSaid] = useState("");
  const setPrefs = useCallback(
    (patch: PrefsPatch) => {
      storePrefs(patch);
      const line = prefsSaid(patch);
      if (line) setSaid(line);
    },
    [storePrefs],
  );
  const auth = useBoard((s) => s.auth);
  const bucket = useViewportBucket();
  const inspector = useInspector();
  const [editingWanted, setEditing] = useState(false);
  const [keysOpen, setKeysOpen] = useState(false);
  const [themesOpen, setThemesOpen] = useState<boolean | "describe">(false);
  const canEdit = bucket !== "phone" && !auth && view === "dispatch";
  const [dashboard, setDashboard] = useState(false);
  const [glanceSlot, setGlanceSlot] = useState<HTMLSpanElement | null>(null);
  const editing = editingWanted && canEdit;
  const sidebar = prefs.skin === "workspace" && !auth && bucket !== "phone";
  const closeInspector = inspector.close;
  const composer = useComposer();
  const showComposer = composer.show;
  const settings = useSettings();
  const [themesNext, setThemesNext] = useState(false);
  const closeSettings = settings.close;
  const openThemes = useCallback(() => {
    closeSettings();
    setThemesNext(true);
  }, [closeSettings]);
  useEffect(() => {
    if (!themesNext || settings.open) return;
    setThemesNext(false);
    setThemesOpen(true);
  }, [themesNext, settings.open]);
  const showSettings = settings.show;
  const importThemes = useCallback(
    (from: HTMLElement | null, target: PickTarget) => {
      setThemesOpen(false);
      showSettings(null, from, "themes", target);
    },
    [showSettings],
  );
  const library = useMemo(() => (themes ? new ThemeLibrary(themes) : undefined), [themes]);
  useEffect(() => {
    if (!library) return;
    library.open();
    return () => library.close();
  }, [library]);
  const themeClients = useMemo(() => (themes && openVsx && library ? { themes, openVsx, library, ...(themeSessions ? { sessions: themeSessions } : {}) } : undefined), [themes, openVsx, library, themeSessions]);
  const prefsControl = useMemo(
    () => ({ prefs, setPrefs, openThemes: themes ? openThemes : undefined, themeClients }),
    [prefs, setPrefs, themes, openThemes, themeClients],
  );
  const [alarm, setAlarm] = useState("");
  const offline = useBoard((s) => s.board !== null && s.connection !== "live");
  const cardCount = useDueCount();
  useEffect(() => setAlarm(offline ? "Disconnected from the board. Reconnecting." : ""), [offline]);
  useEffect(() => {
    if (!auth) document.title = `${cardCount ? `(${cardCount}) ` : ""}Inspan`;
  }, [cardCount, auth]);
  const boardStore = useBoardStore();
  useEffect(() => {
    const onLeave = (e: BeforeUnloadEvent) => {
      const { sends, swipes } = boardStore.getState();
      if (!swipes.some(s => "sending" in s) && !sends.some((x) => x.phase === "waiting" || x.phase === "sending")) return;
      e.preventDefault();
      e.returnValue = "";
    };
    window.addEventListener("beforeunload", onLeave);
    return () => window.removeEventListener("beforeunload", onLeave);
  }, [boardStore]);
  const closeComposer = composer.close;
  const composerOpen = composer.open;
  const plan = usePlan();
  const planOpen = !!plan?.open;
  const closePlan = plan?.close;
  const runAsk = useRunAsk();
  const dict = useDictation();
  const boards = useBoardStore();

  useEffect(() => {
    leave.current = (id) => {
      const live = new Set((boards.getState().board?.cards ?? []).map((c) => REPLY_SLOT + cardKey(c)));
      const notes = Object.entries(dict.getSnapshot().notes).filter(([slot, n]) => slot.startsWith(REPLY_SLOT) && (n.retry || n.text.includes(MOVED) || !live.has(slot)));
      const held = !!dict.active()?.startsWith(REPLY_SLOT) || notes.length > 0;
      if (id === view || !held) return true;
      setSaid(HELD_SAID);
      return false;
    };
  }, [leave, view, dict, boards]);

  const inspectorSeen = useOnceTrue(inspector.current !== null);
  const composerSeen = useOnceTrue(composer.open);
  const [stashed] = useState(settingsWaiting);
  const settingsSeen = useOnceTrue(settings.open || stashed);
  const drawerOpen = inspector.current !== null || composer.open || planOpen;
  const openedOn = useRef(view);
  const wasOpen = useRef(false);
  if (drawerOpen && !wasOpen.current) openedOn.current = view;
  wasOpen.current = drawerOpen;
  const fullBack = useRef<() => boolean>(() => false);
  const [focusOn, setFocusOn] = useState(false);
  const focusOnRef = useRef(false);
  focusOnRef.current = focusOn;
  const focusEntry = useRef<FocusEntry | null>(null);
  const leaveRef = useRef<(layout: boolean) => void>(() => {});
  useBackStep(
    drawerOpen || focusOn,
    () => {
      if (fullBack.current()) return true;
      if (composer.open && focusOnRef.current) {
        closeComposer(true);
        return true;
      }
      if (focusOnRef.current) {
        const stays = !!focusEntry.current?.open && inspector.current !== null;
        leaveRef.current(true);
        return stays ? true : undefined;
      }
      if (planOpen && runAsk.asking) {
        runAsk.dismiss();
        return true;
      }
      if (planOpen) {
        closePlan?.(true);
        return;
      }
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
      if (id === view) {
        if (focusOnRef.current) leaveRef.current(true);
        else closeInspector(true);
        return true;
      }
      if (!setView(id)) return false;
      closeInspector(false);
      landFocus.current = focus;
      setSaid(`${viewSpec(id).title}.`);
      return true;
    },
    [view, closeInspector, setView],
  );
  useEffect(() => {
    if (!landFocus.current) return;
    landFocus.current = false;
    const frame = requestAnimationFrame(() => landIn(view));
    return () => cancelAnimationFrame(frame);
  }, [view]);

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
  const [, pickTixBy] = useTixBy();
  const groupTixBy = useCallback(
    (by: TixBy) => {
      closeInspector(false);
      reveal("issues");
      if (pickTixBy(by)) setSaid(`Issues in progress grouped by ${TIX_BY_WORD[by]}.`);
    },
    [closeInspector, reveal, pickTixBy],
  );
  const lastCard = useRef<{ id: string; key: string | null } | null>(null);
  const resizeJump = useRef<string | undefined>(undefined);
  useEffect(() => {
    const onFocus = (e: FocusEvent) => {
      const card = e.target instanceof Element ? e.target.closest<HTMLElement>(`${LIVE_CARD}, ${DECISION_JUMP}`) : null;
      if (card?.dataset.card) lastCard.current = { id: card.dataset.card, key: itemKey(card) };
      else if (card?.dataset.jumpCard && card.dataset.jumpKey) lastCard.current = { id: card.dataset.jumpCard, key: card.dataset.jumpKey };
    };
    const onResize = () => {
      const jump = document.activeElement;
      resizeJump.current = jump instanceof HTMLElement ? jump.dataset.jumpKey : undefined;
    };
    document.addEventListener("focusin", onFocus);
    window.addEventListener("resize", onResize, true);
    return () => {
      document.removeEventListener("focusin", onFocus);
      window.removeEventListener("resize", onResize, true);
    };
  }, []);
  useEffect(() => {
    const key = resizeJump.current;
    resizeJump.current = undefined;
    if (key) whenPane("needs", (pane) => restoreJumpFocus(pane, key), () => {});
  }, [bucket]);
  const replyCard = useCallback((from: EventTarget | null): HTMLElement | { reveal: HTMLElement; key: string } | null => {
    const inCard = from instanceof Element ? from.closest<HTMLElement>(LIVE_CARD) : null;
    if (inCard) return inCard;
    const jump = from instanceof Element ? from.closest<HTMLElement>(DECISION_JUMP) : null;
    if (jump) return jump.dataset.jumpCard && jump.dataset.jumpKey ? { reveal: jump, key: jump.dataset.jumpKey } : null;
    const cards = [...document.querySelectorAll<HTMLElement>(`[data-pane="needs"] ${LIVE_CARD}`)].filter(shownCard);
    const last = lastCard.current;
    const kept = last && cards.find((c) => (last.key ? itemKey(c) === last.key : c.dataset.card === last.id));
    if (kept) return kept;
    const needs = document.querySelector('[data-pane="needs"]');
    const more = last?.key && needs ? showAllFor(needs, last.key) : null;
    if (more && last?.key) return { reveal: more, key: last.key };
    return cards[0] ?? null;
  }, []);

  const canFocus = view === "dispatch" && bucket !== "phone" && !auth;
  const inspected = inspector.current;
  const inspectedRef = useRef(inspected);
  inspectedRef.current = inspected;
  const inspectNow = inspector.inspect;
  const enterFocus = useCallback(() => {
    if (!canFocus || editing || focusOnRef.current) return;
    const active = document.activeElement;
    const from = onScreen(active) ? active : null;
    if (from?.matches(DECISION_JUMP) && !from.dataset.jumpCard) return;
    const entry: FocusEntry = { open: inspectedRef.current !== null, active: from, moved: null, navigated: false, stop: () => {} };
    const onIn = (e: FocusEvent) => {
      if (e.target instanceof Element && e.target !== entry.moved && e.target.closest(LIVE_CARD)) entry.navigated = true;
    };
    document.addEventListener("focusin", onIn);
    entry.stop = () => document.removeEventListener("focusin", onIn);
    focusEntry.current = entry;
    focusOnRef.current = true;
    setFocusOn(true);
    setSaid("Focused on Needs you and details. Escape goes back to the overview.");
    requestAnimationFrame(() => {
      if (!focusOnRef.current) return;
      let picked: HTMLElement | null = null;
      if (inspectedRef.current === null) {
        const target = replyCard(from);
        picked = target instanceof HTMLElement ? target : null;
        const id = target instanceof HTMLElement ? target.dataset.card : target && boardStore.getState().board?.cards.find((c) => cardKey(c) === target.key)?.id;
        if (id) inspectNow({ kind: "card", key: id }, picked);
      }
      if (onScreen(document.activeElement)) return;
      const sel = inspectedRef.current;
      const back = [picked, sel ? subjectElement(sel) : null].find(onScreen);
      const needs = paneEl("needs");
      entry.moved = back ?? null;
      if (back) focusStop(back);
      else if (needs) focusPane(needs);
      entry.moved = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    });
  }, [canFocus, editing, replyCard, inspectNow, boardStore]);
  const leaveFocus = useCallback(
    (layout: boolean) => {
      if (!focusOnRef.current) return;
      const entry = focusEntry.current;
      focusEntry.current = null;
      entry?.stop();
      focusOnRef.current = false;
      setFocusOn(false);
      const sel = inspectedRef.current;
      const keep = !!entry?.open && sel !== null;
      if (!keep) closeInspector(false);
      if (layout) setSaid("Back to the overview.");
      else if (!paneEl("needs")) setSaid("Focus needs the Needs you pane. Show it in Edit layout.");
      requestAnimationFrame(() => {
        const active = document.activeElement;
        const auto = !!entry && !entry.navigated && active === entry.moved;
        if (!auto && onScreen(active) && (keep || !active.closest(".insp"))) return;
        const needs = paneEl("needs");
        const card = sel ? subjectElement(sel) : null;
        const back = (entry?.navigated ? [card, entry.active] : [entry?.active, card]).find(onScreen);
        if (back) focusStop(back);
        else if (needs) focusPane(needs);
      });
    },
    [closeInspector],
  );
  leaveRef.current = leaveFocus;
  useEffect(() => {
    if (focusOn && (!canFocus || editing)) leaveFocus(false);
  }, [focusOn, canFocus, editing, leaveFocus]);
  const triageFocus = useMemo<TriageFocus>(
    () => ({
      on: focusOn,
      can: canFocus,
      toggle: () => (focusOnRef.current ? leaveFocus(true) : enterFocus()),
      leave: () => leaveFocus(true),
      lost: () => leaveFocus(false),
    }),
    [focusOn, canFocus, enterFocus, leaveFocus],
  );
  const toggleFocus = triageFocus.toggle;

  const gWait = useRef(0);
  const replySeek = useRef(0);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const plain = singleKey(e);
      if (!plain && !singleKey(e, ".insp, #composer")) return;
      if (gWait.current) {
        const to = VIEWS.find((v) => v.go === e.key);
        window.clearTimeout(gWait.current);
        gWait.current = 0;
        setChord(false);
        const pane = GO_PANES[e.key];
        const by = GROUP_KEYS[e.key];
        if ((to || pane || by) && composerOpen) closeComposer(true);
        if (to) {
          e.preventDefault();
          goView(to.id, true);
        } else if (pane) {
          e.preventDefault();
          closeInspector(false);
          skipTo(...pane);
        } else if (by) {
          e.preventDefault();
          groupTixBy(by);
        }
        return;
      }
      if (e.key === "g") {
        window.clearTimeout(gWait.current);
        setChord(true);
        gWait.current = window.setTimeout(() => {
          gWait.current = 0;
          setChord(false);
        }, G_MS);
        return;
      }
      if (e.key === FOCUS_KEY && (canFocus || focusOnRef.current) && singleKey(e, ".insp")) {
        e.preventDefault();
        toggleFocus();
        return;
      }
      if (!plain) return;
      const card = e.target instanceof Element ? e.target.closest<HTMLElement>("article.nc") : null;
      if (card && /^[1-9]$/.test(e.key)) {
        const opt = card.dataset.card ? card.querySelector<HTMLElement>(`[data-opt="${e.key}"]`) : null;
        if (opt) {
          e.preventDefault();
          opt.focus();
          if (document.activeElement !== opt) card.dispatchEvent(new CustomEvent(OPT_EVENT, { detail: e.key }));
        }
        return;
      }
      const digit = VIEWS.find((v) => v.digit === e.key);
      if (digit) {
        e.preventDefault();
        goView(digit.id, true);
        return;
      }
      if (e.key === "r") {
        const target = replyCard(e.target);
        if (!target) return;
        e.preventDefault();
        const n = ++replySeek.current;
        if (target instanceof HTMLElement) target.dispatchEvent(new CustomEvent(REPLY_EVENT));
        else {
          target.reveal.click();
          const from = document.activeElement;
          const moved = () => {
            const now = document.activeElement;
            return n !== replySeek.current || (!!now && now !== from && now !== document.body && !now.matches('[data-pane="needs"] :is(article.nc, .nc-gone)'));
          };
          whenPane(
            "needs",
            (pane) => {
              if (moved()) return true;
              const card = [...pane.querySelectorAll<HTMLElement>(LIVE_CARD)].find((c) => itemKey(c) === target.key);
              card?.dispatchEvent(new CustomEvent(REPLY_EVENT));
              return !!card;
            },
            () => {
              if (target.reveal.matches(DECISION_JUMP) || moved()) return;
              [...document.querySelectorAll<HTMLElement>(`[data-pane="needs"] ${LIVE_CARD}`)].find(shownCard)?.dispatchEvent(new CustomEvent(REPLY_EVENT));
            },
          );
        }
        return;
      }
      if (e.key === "l" || e.key === "a") showComposer(e.key === "l" ? "launch" : "ask");
      else if (e.key === "t") setPrefs({ theme: NEXT_THEME[prefs.theme] });
      else if (e.key === "T" && themes) setThemesOpen(true);
      else if (e.shiftKey && e.key.toLowerCase() === "d" && themes) setThemesOpen("describe");
      else if (e.key === "?") setKeysOpen(true);
      else return;
      e.preventDefault();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [prefs.theme, setPrefs, themes, goView, showComposer, closeInspector, skipTo, groupTixBy, replyCard, composerOpen, closeComposer, canFocus, toggleFocus]);
  useEffect(
    () => () => {
      window.clearTimeout(gWait.current);
      setChord(false);
    },
    [],
  );

  const store = useBoardStore();
  const seek = useRef(0);
  const goToCard = useCallback(
    (id: string | null, then?: (card: HTMLElement) => void) => {
      const now = id ? (store.getState().board?.cards ?? []).find((c) => c.id === id) : undefined;
      const key = now ? cardKey(now) : null;
      if (!canReveal("needs")) return;
      reveal("needs");
      setSaid("");
      const n = ++seek.current;
      whenPane(
        "needs",
        (pane) => {
          if (n !== seek.current) return true;
          const item = key ? [...pane.querySelectorAll<HTMLElement>(".nc-item")].find((el) => el.dataset.key === key) : undefined;
          const card = item?.querySelector<HTMLElement>("article.nc:not([data-stale])") ?? null;
          if (card) {
            focusStop(card);
            then?.(card);
            return true;
          }
          const row = key ? [...pane.querySelectorAll<HTMLElement>(".nc-snz")].find((el) => el.dataset.key === key) : undefined;
          if (row) {
            focusStop(row);
            return true;
          }
          const more = key ? ([...pane.querySelectorAll<HTMLElement>("[data-reveal]")].find((el) => el.dataset.reveal === id) ?? snoozedHeadFor(pane, key) ?? pane.querySelector<HTMLElement>(".nc-new") ?? showAllFor(pane, key)) : null;
          if (more) {
            more.click();
            return false;
          }
          if (id) return false;
          const top = pane.querySelector<HTMLElement>("article.nc:not([data-stale])") ?? pane.querySelector<HTMLElement>(".all-clear");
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
    [reveal, canReveal, store],
  );
  const showFinished = useShowFinished();
  const [, showTicket] = usePaneMemory<string | null>(TICKET_SHOW_KEY, null);
  const goToTicket = useCallback(
    (thread: string, label: string, where: TicketWhere) => {
      const pane = where === "issues" ? "issues" : "finished";
      if (!canReveal(pane)) return;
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
    [reveal, canReveal, showFinished, showTicket],
  );
  const onNeedsJump = useCallback(() => {
    closeInspector(false);
    goToCard(null);
  }, [closeInspector, goToCard]);
  const onQueue = useCallback(() => {
    if (view !== "queue") return goView("queue", true);
    requestAnimationFrame(() => landIn(view));
    return true;
  }, [view, goView]);
  const inspect = inspector.inspect;
  useRowNav(useCallback((id: string, from: HTMLElement) => inspect({ kind: "card", key: id }, from), [inspect]));

  const spec = viewSpec(view);
  const solo = spec.solo;
  const everConnected = useBoard((s) => s.board !== null);
  const paneOffline = useBoard((s) => s.connection === "offline");
  const besideSidebar = sidebar && !solo && !spec.stack && !spec.pair;

  if (auth) return <AuthScreen error={auth} everConnected={everConnected} />;

  const renderView = (id: ViewId) => {
    const panel = viewSpec(id);
    return panel.solo ? (
      <SoloPane spec={panel.solo} />
    ) : panel.stack ? (
      <PaneStack panes={panel.panes} lead={panel.lead} />
    ) : panel.pair ? (
      <PanePair panes={panel.panes} />
    ) : (
      <PartGuard name="The workbench">
        <Suspense fallback={null}>
          <Workbench
            glanceSlot={glanceSlot}
            onDashboardChange={setDashboard}
            panes={panel.panes}
            dock={panel.dock}
            presets={BUILTIN_ARRANGEMENTS}
            sidebar={prefs.skin === "workspace"}
            bucket={bucket}
            editing={editing}
            onEditingChange={setEditing}
            storage={storage}
          />
        </Suspense>
      </PartGuard>
    );
  };

  return (
    <CardGo.Provider value={goToCard}>
      <GoCheck.Provider value={canReveal}>
      <TicketGo.Provider value={goToTicket}>
      <TriageFocusContext.Provider value={triageFocus}>
      <HapticsContext.Provider value={bucket === "phone" ? haptics : null}>
      <FullProvider backRef={fullBack}>
      <div
        className="app"
        data-sidebar={besideSidebar ? "" : undefined}
        data-view={view}
        data-offline={paneOffline ? "" : undefined}
        data-focus={focusOn ? "" : undefined}
      >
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
        <p className="sr" role="alert">
          {alarm}
        </p>
        <TopBar
          phone={bucket === "phone" ? { view, onPick: goView } : undefined}
          prefs={prefs}
          setPrefs={setPrefs}
          canEdit={canEdit}
          editing={editing}
          onEditingChange={setEditing}
          sidebar={besideSidebar}
          storage={storage}
          onShortcuts={() => setKeysOpen(true)}
          onSettings={(from) => settings.show(null, from)}
          themes={themes}
          themeLibrary={library}
          themesOpen={themesOpen}
          onThemesOpen={setThemesOpen}
          onThemesImport={themeClients ? importThemes : undefined}
        >
          <ViewTabs view={view} onPick={goView} />
          {canEdit && !focusOn ? <span ref={setGlanceSlot} className="glance-slot" /> : null}
        </TopBar>
        <Telemetry onNeedsJump={onNeedsJump} onQueue={onQueue}>
          {bucket !== "phone" ? <FilterBar includeRollups={dashboard} glance={dashboard} /> : null}
        </Telemetry>
        <AutoUpdateOffer />
        <main className="main" id={`view-${view}`} role="tabpanel" aria-labelledby={`vtab-${view}`} aria-busy={paneOffline ? "true" : undefined}>
          {bucket === "phone" ? <PhonePager view={view} storage={storage} onPick={goView}>{renderView}</PhonePager> : renderView(view)}
        </main>
        {view === "dispatch" && !dashboard && !editing ? <WorkChange /> : null}
        <SwipeUndo />
        <DoneToasts onActivity={() => (view === "activity" ? landIn(view) : goView("activity", true))} />
        <PartGuard name="Details">
          <Suspense fallback={null}>{inspectorSeen || focusOn ? <InspectorDrawer onGoToCard={goToCard} docked={focusOn} onLeave={triageFocus.leave} /> : null}</Suspense>
        </PartGuard>
        <PartGuard name="Launch and Ask">
          <Suspense fallback={null}>{composerSeen ? <Composer /> : null}</Suspense>
        </PartGuard>
        <PartGuard name="Settings">
          <PrefsContext.Provider value={prefsControl}>
            <Suspense fallback={null}>{settingsSeen ? <SettingsDialog /> : null}</Suspense>
          </PrefsContext.Provider>
        </PartGuard>
        <ShortcutsDialog open={keysOpen} phone={bucket === "phone"} onClose={() => setKeysOpen(false)} />
      </div>
      </FullProvider>
      </HapticsContext.Provider>
      </TriageFocusContext.Provider>
      </TicketGo.Provider>
      </GoCheck.Provider>
    </CardGo.Provider>
  );
}
