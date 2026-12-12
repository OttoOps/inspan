import type { DockviewPanelApi } from "dockview-react";
import { useEffect, useLayoutEffect, useRef, type UIEvent } from "react";
import { Icon, type IconName } from "./icons";
import type { PaneSpec, PaneSummary, Urgency } from "./registry";
import { useWorkbench, useWorkbenchValue } from "./context";
import "dockview-react/dist/styles/dockview.css";
import "./workbench.css";

const MIN_TRACKED_HEIGHT = 24;

const SIGNAL: Record<Urgency, IconName> = { blocker: "blocker", gate: "gate", clear: "clear" };

export function SummaryView({ summary: given, folded = false }: { summary: PaneSummary; folded?: boolean }) {
  const text = folded && given.folded ? [given.text, given.folded].filter(Boolean).join(" · ") : given.text;
  const summary = { ...given, text };
  return (
    <p className="pane-summary">
      {summary.count !== null ? (
        <span className="pane-count num" data-urgency={summary.urgency ?? undefined}>
          {summary.count}
        </span>
      ) : null}
      {summary.urgency ? (
        <span className={`pane-signal is-${summary.urgency}`} title={summary.text}>
          <Icon name={SIGNAL[summary.urgency]} small />
          <span className="pane-signal-word">{summary.text}</span>
        </span>
      ) : summary.text ? (
        <span className="pane-summary-text" title={summary.title}>
          {summary.text}
        </span>
      ) : null}
    </p>
  );
}

export function PaneFrame({ spec, panel }: { spec: PaneSpec; panel: DockviewPanelApi }) {
  const controller = useWorkbench();
  const folded = useWorkbenchValue((c) => c.foldedAxis(spec.id));
  const maximized = useWorkbenchValue((c) => c.isMaximized(spec.id));
  const anyMaximized = useWorkbenchValue((c) => c.anyMaximized());
  const canCollapse = useWorkbenchValue((c) => c.canCollapse(spec.id));
  const editing = useWorkbenchValue((c) => c.isEditing());
  const summary = spec.useSummary();
  const body = useRef<HTMLDivElement>(null);
  const scrollTop = useRef(0);
  const { Body, Tools } = spec;
  const headingId = `pane-${spec.id}-title`;
  const bodyId = `pane-${spec.id}-body`;

  const restoreScroll = () => {
    const el = body.current;
    if (el && el.scrollTop !== scrollTop.current) el.scrollTop = scrollTop.current;
  };

  const trackScroll = (e: UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    if (el.clientHeight >= MIN_TRACKED_HEIGHT && panel.isVisible) scrollTop.current = el.scrollTop;
  };

  useLayoutEffect(restoreScroll, [folded, anyMaximized]);

  useEffect(() => {
    const visibility = panel.onDidVisibilityChange((e) => {
      if (e.isVisible) requestAnimationFrame(restoreScroll);
    });
    const dimensions = panel.onDidDimensionsChange(() => requestAnimationFrame(restoreScroll));
    return () => {
      visibility.dispose();
      dimensions.dispose();
    };
  }, [panel]);

  return (
    <section
      className="pane"
      data-pane={spec.id}
      data-folded={folded ?? undefined}
      data-maximized={maximized ? "" : undefined}
      aria-labelledby={headingId}
    >
      <header className="pane-bar">
        <h2 className="pane-title" id={headingId}>
          <Icon name={spec.icon} />
          <span className="pane-title-text">{spec.title}</span>
        </h2>
        <SummaryView summary={summary} folded={folded !== null} />
        <div className="pane-slot" />
        {Tools ? <Tools /> : null}
        <div className="pane-actions">
          <button
            type="button"
            className="pane-btn"
            aria-label={folded ? `Expand ${spec.title}` : `Collapse ${spec.title}`}
            title={folded ? "Expand" : "Collapse"}
            aria-expanded={folded === null}
            aria-controls={bodyId}
            disabled={maximized || (folded === null && !canCollapse)}
            onClick={() => controller.toggleCollapse(spec.id)}
          >
            <Icon name={folded ? "expand" : "collapse"} />
          </button>
          <button
            type="button"
            className="pane-btn"
            aria-label={maximized ? `Restore ${spec.title}` : `Maximize ${spec.title}`}
            title={maximized ? "Restore (Esc)" : "Maximize"}
            aria-pressed={maximized}
            disabled={editing}
            onClick={() => controller.toggleMaximize(spec.id)}
          >
            <Icon name={maximized ? "restore" : "maximize"} />
          </button>
        </div>
      </header>
      <div className="pane-body" id={bodyId} ref={body} hidden={folded !== null} onScroll={trackScroll}>
        <Body />
      </div>
    </section>
  );
}
