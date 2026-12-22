import {
  DockviewDefaultTab,
  DockviewReact,
  type DockviewApi,
  type DockviewReadyEvent,
  type IDockviewPanelHeaderProps,
  type IDockviewPanelProps,
} from "dockview-react";
import { createPortal, flushSync } from "react-dom";
import { useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type FunctionComponent, type RefObject } from "react";
import { GLANCE_PRESET, type Bucket } from "../api/layouts";
import { modalOpen, singleKey, typingInto } from "../shell/keys";
import { useBoardStore } from "../store/react";
import type { PrefStorage } from "../theme/prefs";
import { GlanceContext, GlanceOverviewSlot, PhoneTabsContext, WorkbenchContext } from "./context";
import { WorkbenchController, type FoldState } from "./controller";
import { dockSpan } from "./dock";
import { EditBar } from "./EditBar";
import { PaneNavContext, useRegisterReveal } from "./nav";
import { BackToOverview, PaneFrame } from "./PaneFrame";
import { PhoneTabs } from "./PhoneTabs";
import type { BuiltinPreset } from "./presets";
import type { PaneSpec } from "./registry";
import { refreshSashes, watchSashes } from "./sashes";
import { Sidebar } from "./Sidebar";
import { setRoom } from "./stackedDispatch";
import { trackTicket } from "./trackTicket";
import { FOCUS_PANE, useTriageFocus } from "./triageFocus";
import { useLayoutStore, type LayoutStore } from "./useLayoutStore";

const THEME = { name: "inspan", className: "dockview-theme-inspan" };

export interface WorkbenchProps {
  panes: readonly PaneSpec[];
  dock?: readonly PaneSpec[] | undefined;
  presets: readonly BuiltinPreset[];
  sidebar: boolean;
  bucket: Bucket;
  editing: boolean;
  onEditingChange: (editing: boolean) => void;
  storage: PrefStorage | null;
  glanceSlot?: HTMLElement | null;
  onDashboardChange?: (visible: boolean) => void;
}

interface Squeeze {
  squeezed: boolean;
  auto: boolean;
}

export function Workbench(props: WorkbenchProps) {
  const [rail, setRail] = useState(false);
  const squeeze = useRef<Squeeze>({ squeezed: false, auto: false });
  if (props.bucket === "phone") return (
    <PhoneTabsContext.Provider value={true}>
      <PhoneTabs panes={props.panes} storage={props.storage} />
    </PhoneTabsContext.Provider>
  );
  return <DockBench key={props.bucket} {...props} rail={rail} setRail={setRail} squeeze={squeeze} />;
}

function contentWidth(el: HTMLElement): number {
  const style = getComputedStyle(el);
  return el.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
}

const REVEAL_MS = 1000;
const GLANCE_HOME = "initiatives";

function scrollToPane(dock: HTMLElement, id: string): boolean {
  const el = dock.querySelector(`[data-pane="${id}"]`)?.closest(".dv-groupview");
  if (!el) return true;
  const { left, right } = dockSpan(dock);
  const shown = () => {
    const r = el.getBoundingClientRect();
    return r.left >= left - 1 && (r.right <= right + 1 || r.left <= left + 1);
  };
  if (shown()) return true;
  if (!dock.hasAttribute("data-overflow")) return false;
  const r = el.getBoundingClientRect();
  if (r.left < left) dock.scrollLeft -= left - r.left;
  else dock.scrollLeft += Math.min(r.right - right, r.left - left);
  return shown();
}

function sidebarSqueezes(bench: HTMLElement, room: number, need: number): boolean {
  const open = parseFloat(getComputedStyle(bench).getPropertyValue("--sidebar-w"));
  const side = bench.querySelector(".sidebar")?.getBoundingClientRect().width ?? 0;
  return need > room + side - open;
}

function Tab(props: IDockviewPanelHeaderProps) {
  return <DockviewDefaultTab {...props} hideClose />;
}

const NO_DOCK: readonly PaneSpec[] = [];

const CLOSE_KEYS = new Set(["Delete", "Backspace"]);

function watchGestures(root: HTMLElement, api: DockviewApi, begin: () => void, changed: (moved?: boolean) => void): () => void {
  let start: { at: number; across: boolean } | null = null;
  const down = (e: PointerEvent) => {
    const sash = e.target instanceof Element ? e.target.closest(".dv-sash") : null;
    if (!sash) return;
    if (e.button !== 0) {
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    const across = sash.closest(".dv-split-view-container")?.classList.contains("dv-horizontal") ?? false;
    start = { at: across ? e.clientX : e.clientY, across };
    begin();
  };
  const cancel = () => {
    if (start) changed(false);
    start = null;
  };
  const key = (e: KeyboardEvent) => {
    if (CLOSE_KEYS.has(e.key) && e.target instanceof Element && e.target.closest(".dv-tab")) {
      e.preventDefault();
      e.stopPropagation();
    }
  };
  const up = (e: PointerEvent) => {
    if (!start) return;
    const moved = (start.across ? e.clientX : e.clientY) !== start.at;
    start = null;
    changed(moved);
  };
  root.addEventListener("pointerdown", down, true);
  root.addEventListener("keydown", key, true);
  const doc = root.ownerDocument;
  doc.addEventListener("pointerup", up);
  doc.addEventListener("pointercancel", cancel);
  doc.addEventListener("contextmenu", cancel, true);
  const mutate = api.onDidMutateLayout((e) => {
    if (e.origin === "user" && e.kind !== "maximize") changed();
  });
  return () => {
    root.removeEventListener("pointerdown", down, true);
    root.removeEventListener("keydown", key, true);
    doc.removeEventListener("pointerup", up);
    doc.removeEventListener("pointercancel", cancel);
    doc.removeEventListener("contextmenu", cancel, true);
    mutate.dispose();
  };
}

function inFocus(controller: WorkbenchController): boolean {
  return controller.isMaximized(FOCUS_PANE) && controller.frontOf(FOCUS_PANE) === FOCUS_PANE;
}

const POPUP = '[role="menu"], [role="dialog"], [role="listbox"], dialog[open]';

export function watchFit(root: HTMLElement, api: DockviewApi, controller: WorkbenchController, layout: () => LayoutStore) {
  const doc = root.ownerDocument;
  const win = doc.defaultView;
  let wanted = false;
  let frame = 0;
  let under: Element | null = null;
  let underPane: Element | null = null;
  const point = (el: Element | null) => {
    under = el;
    underPane = el?.closest("[data-pane]") ?? null;
  };
  let pointerX: number | null = null;
  let pointerY: number | null = null;
  let pressed = false;
  let away = !doc.hasFocus() || doc.visibilityState === "hidden";
  const active = () => (doc.hasFocus() ? doc.activeElement : null);
  const still = (el: Element | null, home: Element | null) => {
    if (!el || el === doc.body) return true;
    if (!root.contains(el)) return !el.closest(POPUP);
    return !!home?.contains(el) && (home.querySelector(".pane-body")?.scrollTop ?? 0) === 0;
  };
  const reread = () => {
    if (!under || under.isConnected || pointerX === null || pointerY === null) return;
    const hit = doc.elementFromPoint?.(pointerX, pointerY) ?? null;
    if (hit && underPane && hit.closest("[data-pane]") === underPane) under = hit;
    else point(null);
  };
  const stays = (home: Element, from: number, to: number) => {
    if (to >= from) return true;
    const bottom = home.getBoundingClientRect().bottom - (from - to);
    const focus = active();
    if (under && home.contains(under) && pointerY !== null && pointerY >= bottom) return false;
    return !(focus && home.contains(focus) && focus.getBoundingClientRect().bottom > bottom);
  };
  const parks = () => controller.anyMaximized() || controller.foldedSizes().length > 0;
  const fit = () => {
    const id = layout().fitting();
    const home = id ? root.querySelector(`[data-pane="${id}"]`) : null;
    if (!home || api.width === 0 || api.height === 0) {
      if (!id) for (const el of root.querySelectorAll<HTMLElement>(".pane-body[data-room]")) setRoom(el, null);
      wanted = false;
      controller.release();
      return;
    }
    const parked = parks();
    if (parked) {
      for (const el of root.querySelectorAll<HTMLElement>(".pane-body[data-room]")) setRoom(el, null);
      controller.release();
    }
    const busy = pressed || !!doc.querySelector("dialog:modal") || controller.isEditing() || parked;
    reread();
    const releasing = controller.awaitsFit();
    const focus = active();
    wanted = busy || !still(under, home) || (releasing && !!under && home.contains(under)) || !(still(focus, home) || (releasing && home.contains(focus)));
    if (wanted) return;
    if (releasing) flushSync(() => controller.release());
    wanted = layout().fit(api, releasing ? undefined : (from, to) => stays(home, from, to)) === "held";
  };
  const request = () => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(fit);
  };
  const retry = () => {
    if (wanted) request();
  };
  const watched = new WeakSet<Element>();
  const content = new ResizeObserver(request);
  const scan = () => {
    for (const el of root.querySelectorAll("[data-fit], [data-fit] [data-fit-row]")) {
      if (watched.has(el)) continue;
      watched.add(el);
      content.observe(el);
    }
    request();
  };
  const mutations = new MutationObserver(scan);
  mutations.observe(root, { childList: true, subtree: true });
  scan();
  const over = (e: PointerEvent) => {
    const to = e.target instanceof Element ? e.target : null;
    if (!away) point(to);
    else if (to && underPane && to.closest("[data-pane]") === underPane) under = to;
    else point(null);
    pointerX = e.clientX;
    pointerY = e.clientY;
    retry();
  };
  const move = (e: PointerEvent) => {
    point(e.target instanceof Element ? e.target : null);
    pointerX = e.clientX;
    pointerY = e.clientY;
    retry();
  };
  const leave = () => {
    point(null);
    pointerX = null;
    pointerY = null;
    retry();
  };
  const leaveWindow = () => {
    away = true;
    point(null);
    pointerX = null;
    pointerY = null;
    pressed = false;
    retry();
  };
  const back = () => {
    away = !doc.hasFocus() || doc.visibilityState === "hidden";
    retry();
  };
  const vis = () => (doc.visibilityState === "hidden" ? leaveWindow() : back());
  const down = () => {
    pressed = true;
  };
  const up = () => {
    pressed = false;
    retry();
  };
  root.addEventListener("pointerover", over);
  root.addEventListener("pointermove", move, { passive: true });
  root.addEventListener("pointerleave", leave);
  root.addEventListener("pointerdown", down, true);
  doc.addEventListener("pointerup", up);
  doc.addEventListener("pointercancel", up);
  doc.addEventListener("focusin", retry);
  doc.addEventListener("focusout", retry);
  doc.addEventListener("close", retry, true);
  doc.addEventListener("visibilitychange", vis);
  win?.addEventListener("blur", leaveWindow);
  win?.addEventListener("focus", back);
  root.addEventListener("scroll", retry, true);
  const unsubscribe = controller.subscribe(retry);
  const detach = controller.attachFitter({ fits: (id) => layout().fitting() === id && !parks(), request });
  return {
    request,
    stop() {
      detach();
      cancelAnimationFrame(frame);
      content.disconnect();
      mutations.disconnect();
      root.removeEventListener("pointerover", over);
      root.removeEventListener("pointermove", move);
      root.removeEventListener("pointerleave", leave);
      root.removeEventListener("pointerdown", down, true);
      doc.removeEventListener("pointerup", up);
      doc.removeEventListener("pointercancel", up);
      doc.removeEventListener("focusin", retry);
      doc.removeEventListener("focusout", retry);
      doc.removeEventListener("close", retry, true);
      doc.removeEventListener("visibilitychange", vis);
      win?.removeEventListener("blur", leaveWindow);
      win?.removeEventListener("focus", back);
      root.removeEventListener("scroll", retry, true);
      unsubscribe();
    },
  };
}

interface DockBenchProps extends WorkbenchProps {
  rail: boolean;
  setRail: (update: (rail: boolean) => boolean) => void;
  squeeze: RefObject<Squeeze>;
}

function DockBench({ panes: base, dock: docks = NO_DOCK, presets, sidebar, bucket, editing, onEditingChange, storage, glanceSlot, onDashboardChange, rail, setRail, squeeze }: DockBenchProps) {
  const extra = useMemo(() => docks.filter((d) => !base.some((p) => p.id === d.id)), [base, docks]);
  const panes = useMemo(() => [...base, ...extra], [base, extra]);
  const controller = useMemo(() => new WorkbenchController(panes), [panes]);
  const dock = useRef<HTMLDivElement>(null);
  const bench = useRef<HTMLDivElement>(null);
  const [api, setApi] = useState<DockviewApi | null>(null);
  const reveal = useRef<{ id: string; until: number } | null>(null);
  const requestCheck = useRef<() => void>(() => {});
  const railRef = useRef(rail);
  railRef.current = rail;
  const toggleRail = useCallback(() => {
    squeeze.current.auto = false;
    setRail((r) => !r);
  }, [setRail, squeeze]);
  const layout = useLayoutStore({ panes, base, builtins: presets, bucket, storage, controller });
  const layoutRef = useRef(layout);
  layoutRef.current = layout;
  const focus = useTriageFocus();
  const focusRef = useRef(focus);
  focusRef.current = focus;
  const needsMaximized = useSyncExternalStore(controller.subscribe, () => controller.isMaximized(FOCUS_PANE));
  const glanceSelected = layout.active === GLANCE_PRESET;
  const beforeGlance = layout.beforeGlance;
  const glance = glanceSelected && !needsMaximized;
  const [target, setTarget] = useState<HTMLDivElement | null>(null);
  const place = useCallback((node: HTMLDivElement | null) => {
    setTarget(node);
    onDashboardChange?.(!!node);
  }, [onDashboardChange]);
  const maximized = useSyncExternalStore(controller.subscribe, () => !!controller.maximizedPane());
  const hasInitiatives = useSyncExternalStore(controller.subscribe, () => controller.isShown("initiatives"));
  const resetOverview = useRef<(() => void) | null>(null);
  const needsVisible = useSyncExternalStore(controller.subscribe, () => controller.frontOf("needs") === "needs" && !controller.foldedAxis("needs"));
  const store = useBoardStore();
  const dashboard = glance && hasInitiatives && !editing && !maximized;
  useEffect(() => {
    if (!dock.current || glance || editing || maximized || bucket === "phone") return;
    return trackTicket(dock.current, store);
  }, [store, glance, editing, maximized, bucket, layout.active]);
  const overview = useMemo(() => dashboard ? {
    target,
    reset: resetOverview,
    revealInitiatives: () => controller.reveal("initiatives"),
    details() {
      dock.current?.focus({ preventScroll: true });
      dock.current?.scrollIntoView?.({ block: "start" });
    },
  } : null, [controller, dashboard, target]);
  const glanceButton = useRef<HTMLButtonElement>(null);
  const [retry, setRetry] = useState<HTMLButtonElement | null>(null);
  useLayoutEffect(() => {
    if (!retry || (!layout.loadError && !layout.resettable)) return;
    if (layout.resettable && document.activeElement === retry) glanceButton.current?.focus();
    setRetry(null);
  }, [retry, layout.loadError, layout.resettable]);
  const prior = useRef<{ max: string | null; front: string | null; folded: FoldState | null } | null>(null);
  const applying = useRef(false);

  const components = useMemo(() => {
    const entries = panes.map((spec): [string, FunctionComponent<IDockviewPanelProps>] => [spec.id, (props) => <PaneFrame spec={spec} panel={props.api} />]);
    return Object.fromEntries(entries);
  }, [panes]);

  const onReady = useCallback(
    (event: DockviewReadyEvent) => {
      controller.attach(event.api);
      layoutRef.current.onReady(event.api);
      setApi(event.api);
    },
    [controller],
  );

  const revealPane = useCallback(
    (id: string) => {
      if (!controller.isShown(id) && base.some((p) => p.id === id)) controller.show(id);
      controller.reveal(id);
      const current = layoutRef.current;
      if (api && id === FOCUS_PANE && current.fitting() === id && current.active !== GLANCE_PRESET &&
          !controller.isEditing() && !controller.anyMaximized() && !controller.foldedSizes().length) {
        current.fit(api, (from, to) => to > from);
      }
      if (current.active === GLANCE_PRESET) dock.current?.scrollIntoView?.({ block: "start" });
      reveal.current = { id, until: performance.now() + REVEAL_MS };
      requestCheck.current();
    },
    [api, controller, base],
  );
  const ownsPane = useCallback((id: string) => controller.isShown(id), [controller]);
  useRegisterReveal(revealPane, ownsPane);
  const outer = useContext(PaneNavContext);
  const revealHere = useCallback(
    (id: string) => (controller.isShown(id) || base.some((p) => p.id === id) ? revealPane(id) : outer(id)),
    [controller, base, revealPane, outer],
  );

  useEffect(() => () => controller.dispose(), [controller]);

  useEffect(() => {
    controller.setEditing(editing);
  }, [controller, editing, api]);

  useEffect(() => {
    if (!api) return;
    if (focus.on) {
      if (prior.current) return;
      if (!controller.isShown(FOCUS_PANE)) return focusRef.current.lost();
      const max = controller.maximizedPane();
      applying.current = true;
      try {
        if (max && max !== FOCUS_PANE) controller.restore();
        prior.current = { max, front: controller.frontOf(FOCUS_PANE), folded: controller.foldState(FOCUS_PANE) };
        controller.activate(FOCUS_PANE);
        if (!controller.isMaximized(FOCUS_PANE)) controller.maximize(FOCUS_PANE);
      } finally {
        applying.current = false;
      }
      return;
    }
    const was = prior.current;
    prior.current = null;
    if (!was || was.max === FOCUS_PANE || !inFocus(controller)) return;
    controller.restore();
    if (was.front && was.front !== FOCUS_PANE) controller.activate(was.front);
    if (was.folded) controller.refold(was.folded);
    if (was.max) controller.maximize(was.max);
  }, [api, controller, focus.on]);

  useEffect(
    () =>
      controller.subscribe(() => {
        if (applying.current || !prior.current || !focusRef.current.on || inFocus(controller)) return;
        prior.current = null;
        focusRef.current.lost();
      }),
    [controller],
  );

  useEffect(() => {
    const root = dock.current;
    if (!api || !root) return;
    let sized = false;
    let frame = 0;
    const settle = () => {
      if (!sized) sized = layoutRef.current.settle(api);
    };
    const fitter = watchFit(root, api, controller, () => layoutRef.current);
    const observer = new ResizeObserver(() => {
      frame = requestAnimationFrame(() => {
        settle();
        fitter.request();
      });
    });
    observer.observe(root);
    const stopSashes = watchSashes(root, controller);
    const layoutChange = api.onDidLayoutChange(() => refreshSashes(root, controller));
    const stopGestures = watchGestures(
      root,
      api,
      () => layoutRef.current.begin(),
      (moved) => layoutRef.current.changed(moved),
    );
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
      fitter.stop();
      stopSashes();
      layoutChange.dispose();
      stopGestures();
    };
  }, [api, controller]);

  useEffect(() => {
    const root = bench.current;
    const box = dock.current;
    const host = box?.firstElementChild;
    if (!api || !root || !box || !(host instanceof HTMLElement)) return;
    let frame = 0;
    const fold = (now: boolean): boolean => {
      const state = squeeze.current;
      if (now === state.squeezed) return false;
      state.squeezed = now;
      if (now && !railRef.current) {
        state.auto = true;
        setRail(() => true);
        return true;
      }
      if (!now && state.auto) {
        state.auto = false;
        setRail(() => false);
        return true;
      }
      return false;
    };
    const check = () => {
      frame = 0;
      const room = contentWidth(box);
      if (room <= 0) return;
      const need = api.minimumWidth;
      if (sidebar && !controller.anyMaximized() && fold(sidebarSqueezes(root, room, need))) return;
      const over = need > room;
      host.style.minWidth = over ? `${need}px` : "";
      box.toggleAttribute("data-overflow", over);
      const pick = reveal.current;
      if (!pick) return;
      if (scrollToPane(box, pick.id) || performance.now() > pick.until) reveal.current = null;
      else request();
    };
    const request = () => {
      if (!frame) frame = requestAnimationFrame(check);
    };
    const observer = new ResizeObserver(request);
    observer.observe(root);
    observer.observe(box);
    requestCheck.current = request;
    const layoutChange = api.onDidLayoutChange(request);
    const unsubscribe = controller.subscribe(request);
    request();
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
      layoutChange.dispose();
      unsubscribe();
      requestCheck.current = () => {};
      host.style.minWidth = "";
      box.removeAttribute("data-overflow");
    };
  }, [api, controller, sidebar, setRail, squeeze]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (e.key === "Escape" && focusRef.current.on) {
        if (typingInto(e.target) || modalOpen()) return;
        e.preventDefault();
        focusRef.current.leave();
        return;
      }
      if (e.key === "Escape" && controller.restore()) {
        e.preventDefault();
        return;
      }
      if (e.key === "Escape" && editing && !typingInto(e.target)) {
        e.preventDefault();
        onEditingChange(false);
        return;
      }
      if (e.key === "Escape" && layoutRef.current.active === GLANCE_PRESET && !typingInto(e.target) && !modalOpen() && controller.bringBack(GLANCE_HOME, e.target)) {
        e.preventDefault();
        return;
      }
      if (sidebar && e.key === "[" && singleKey(e)) {
        e.preventDefault();
        toggleRail();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [controller, sidebar, toggleRail, editing, onEditingChange]);

  return (
    <WorkbenchContext.Provider value={controller}>
      <GlanceContext.Provider value={glance}>
        <PaneNavContext.Provider value={revealHere}>
          {glanceSlot && beforeGlance ? createPortal(
            <button
              ref={glanceButton}
              type="button"
              className="glance-toggle"
              aria-pressed={glanceSelected}
              title={glanceSelected ? `Return to ${beforeGlance.name}` : "See what’s moving, what’s stuck and why"}
              disabled={!api || !layout.resettable}
              onClick={layout.toggleGlance}
            >
              Glance
            </button>,
            glanceSlot,
          ) : null}
          <div className="bench" ref={bench} data-preset={layout.active} data-sidebar={sidebar ? (rail ? "rail" : "open") : undefined} data-editing={editing ? "" : undefined}>
            {sidebar ? <Sidebar panes={base} docked={extra} rail={rail} onToggle={toggleRail} /> : null}
            <div className="bench-main" data-navigate-scroll={dashboard ? "" : undefined}>
              {editing ? <EditBar panes={base} dock={extra} layout={layout} onDone={() => onEditingChange(false)} /> : null}
              {!editing && glanceSlot && (layout.loadError || retry) ? (
                <div className="layout-problem" role="alert">
                  {layout.loadError ? `Glance needs your saved layouts. ${layout.loadError}` : "Loading saved layouts…"}{" "}
                  <button
                    type="button"
                    className="edit-btn"
                    aria-disabled={!!retry}
                    onClick={(event) => {
                      if (retry) return;
                      setRetry(event.currentTarget);
                      layout.reload();
                    }}
                  >
                    Try again
                  </button>
                </div>
              ) : null}
              {layout.error ? (
                <p className="layout-problem" role="alert">
                  {layout.error}
                </p>
              ) : null}
              {dashboard ? <div className="glance-home" tabIndex={-1} ref={place} /> : null}
              <div className="bench-dock" ref={dock} tabIndex={dashboard ? -1 : undefined}>
                <GlanceOverviewSlot.Provider value={overview}>
                  {dashboard && !needsVisible ? <BackToOverview /> : null}
                  <DockviewReact
                    className="workbench"
                    theme={THEME}
                    components={components}
                    defaultTabComponent={Tab}
                    onReady={onReady}
                    disableDnd={!editing}
                    disableFloatingGroups
                    singleTabMode="fullwidth"
                  />
                </GlanceOverviewSlot.Provider>
              </div>
            </div>
          </div>
        </PaneNavContext.Provider>
      </GlanceContext.Provider>
    </WorkbenchContext.Provider>
  );
}
