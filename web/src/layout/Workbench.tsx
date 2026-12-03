import { DockviewReact, type DockviewApi, type DockviewReadyEvent, type IDockviewPanelProps } from "dockview-react";
import "dockview-react/dist/styles/dockview.css";
import { useCallback, useEffect, useMemo, useRef, useState, type FunctionComponent } from "react";
import { WorkbenchContext } from "./context";
import { WorkbenchController } from "./controller";
import { PaneFrame } from "./PaneFrame";
import type { PaneSpec } from "./registry";
import { refreshSashes, watchSashes } from "./sashes";
import { Sidebar } from "./Sidebar";
import type { Arrangement } from "./stackedDispatch";
import "./workbench.css";

const THEME = { name: "inspan", className: "dockview-theme-inspan" };

function typingInto(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName);
}

export interface WorkbenchProps {
  panes: readonly PaneSpec[];
  arrangement: Arrangement;
  sidebar: boolean;
}

export function Workbench({ panes, arrangement, sidebar }: WorkbenchProps) {
  const controller = useMemo(() => new WorkbenchController(panes), [panes]);
  const dock = useRef<HTMLDivElement>(null);
  const [api, setApi] = useState<DockviewApi | null>(null);
  const [rail, setRail] = useState(false);
  const toggleRail = useCallback(() => setRail((r) => !r), []);

  const components = useMemo(() => {
    const entries = panes.map((spec): [string, FunctionComponent<IDockviewPanelProps>] => [
      spec.id,
      (props) => <PaneFrame spec={spec} panel={props.api} />,
    ]);
    return Object.fromEntries(entries);
  }, [panes]);

  const onReady = useCallback(
    (event: DockviewReadyEvent) => {
      controller.attach(event.api);
      arrangement.place(event.api, panes);
      controller.syncHeaders();
      setApi(event.api);
    },
    [controller, arrangement, panes],
  );

  useEffect(() => () => controller.dispose(), [controller]);

  useEffect(() => {
    const root = dock.current;
    if (!api || !root) return;
    let sized = false;
    let frame = 0;
    const settle = () => {
      if (sized || api.width === 0 || api.height === 0) return;
      sized = true;
      arrangement.size(api);
      frame = requestAnimationFrame(() => controller.recordDefaults());
    };
    const observer = new ResizeObserver(() => {
      frame = requestAnimationFrame(settle);
    });
    observer.observe(root);
    const stopSashes = watchSashes(root, controller);
    const layout = api.onDidLayoutChange(() => refreshSashes(root, controller));
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
      stopSashes();
      layout.dispose();
    };
  }, [api, arrangement, controller]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (e.key === "Escape" && controller.restore()) {
        e.preventDefault();
        return;
      }
      if (sidebar && e.key === "[" && !e.altKey && !e.ctrlKey && !e.metaKey && !typingInto(e.target)) {
        e.preventDefault();
        toggleRail();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [controller, sidebar, toggleRail]);

  return (
    <WorkbenchContext.Provider value={controller}>
      <div className="bench" data-sidebar={sidebar ? (rail ? "rail" : "open") : undefined}>
        {sidebar ? <Sidebar panes={panes} rail={rail} onToggle={toggleRail} /> : null}
        <div className="bench-dock" ref={dock}>
          <DockviewReact
            className="workbench"
            theme={THEME}
            components={components}
            onReady={onReady}
            disableDnd
            disableFloatingGroups
            singleTabMode="fullwidth"
          />
        </div>
      </div>
    </WorkbenchContext.Provider>
  );
}
