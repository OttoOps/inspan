import {
  DockviewDefaultTab,
  DockviewReact,
  type DockviewApi,
  type DockviewReadyEvent,
  type IDockviewPanelHeaderProps,
  type IDockviewPanelProps,
} from "dockview-react";
import "dockview-react/dist/styles/dockview.css";
import { useCallback, useContext, useEffect, useMemo, useRef, useState, type FunctionComponent } from "react";
import type { Bucket } from "../api/layouts";
import { singleKey, typingInto } from "../shell/keys";
import type { PrefStorage } from "../theme/prefs";
import { WorkbenchContext } from "./context";
import { WorkbenchController } from "./controller";
import { EditBar } from "./EditBar";
import { PaneNavContext, useRegisterReveal } from "./nav";
import { PaneFrame } from "./PaneFrame";
import { PhoneTabs } from "./PhoneTabs";
import type { BuiltinPreset } from "./presets";
import type { PaneSpec } from "./registry";
import { refreshSashes, watchSashes } from "./sashes";
import { Sidebar } from "./Sidebar";
import { useLayoutStore } from "./useLayoutStore";
import "./workbench.css";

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
}

export function Workbench(props: WorkbenchProps) {
  if (props.bucket === "phone") return <PhoneTabs panes={props.panes} />;
  return <DockBench key={props.bucket} {...props} />;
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
  const mutate = api.onDidMutateLayout((e) => {
    if (e.origin === "user" && e.kind !== "maximize") changed();
  });
  return () => {
    root.removeEventListener("pointerdown", down, true);
    root.removeEventListener("keydown", key, true);
    doc.removeEventListener("pointerup", up);
    doc.removeEventListener("pointercancel", cancel);
    mutate.dispose();
  };
}

function DockBench({ panes: base, dock: docks = NO_DOCK, presets, sidebar, bucket, editing, onEditingChange, storage }: WorkbenchProps) {
  const extra = useMemo(() => docks.filter((d) => !base.some((p) => p.id === d.id)), [base, docks]);
  const panes = useMemo(() => [...base, ...extra], [base, extra]);
  const controller = useMemo(() => new WorkbenchController(panes), [panes]);
  const dock = useRef<HTMLDivElement>(null);
  const [api, setApi] = useState<DockviewApi | null>(null);
  const [rail, setRail] = useState(false);
  const toggleRail = useCallback(() => setRail((r) => !r), []);
  const layout = useLayoutStore({ panes, base, builtins: presets, bucket, storage, controller });
  const layoutRef = useRef(layout);
  layoutRef.current = layout;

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
    },
    [controller, base],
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
    const root = dock.current;
    if (!api || !root) return;
    let sized = false;
    let frame = 0;
    const settle = () => {
      if (!sized) sized = layoutRef.current.settle(api);
    };
    const observer = new ResizeObserver(() => {
      frame = requestAnimationFrame(settle);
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
      stopSashes();
      layoutChange.dispose();
      stopGestures();
    };
  }, [api, controller]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (e.key === "Escape" && controller.restore()) {
        e.preventDefault();
        return;
      }
      if (e.key === "Escape" && editing && !typingInto(e.target)) {
        e.preventDefault();
        onEditingChange(false);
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
      <PaneNavContext.Provider value={revealHere}>
        <div className="bench" data-sidebar={sidebar ? (rail ? "rail" : "open") : undefined} data-editing={editing ? "" : undefined}>
          {sidebar ? <Sidebar panes={base} docked={extra} rail={rail} onToggle={toggleRail} /> : null}
          <div className="bench-main">
            {editing ? <EditBar panes={base} dock={extra} layout={layout} onDone={() => onEditingChange(false)} /> : null}
            {layout.error ? (
              <p className="layout-problem" role="alert">
                {layout.error}
              </p>
            ) : null}
            <div className="bench-dock" ref={dock}>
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
            </div>
          </div>
        </div>
      </PaneNavContext.Provider>
    </WorkbenchContext.Provider>
  );
}
