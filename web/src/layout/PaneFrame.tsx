import type { DockviewPanelApi } from "dockview-react";
import { useContext, useEffect, useLayoutEffect, useRef, type UIEvent } from "react";
import { Icon, type IconName } from "./icons";
import { countUrgency, type PaneSpec, type PaneSummary, type PaneTally, type Urgency } from "./registry";
import { GlanceOverviewSlot, useWorkbench, useWorkbenchValue } from "./context";
import { FOCUS_PANE, useTriageFocus } from "./triageFocus";
import "dockview-react/dist/styles/dockview.css";
import "./workbench.css";

const MIN_TRACKED_HEIGHT = 24;
const KEEP_SCROLL = "[data-keep-scroll]";

const scrolls = (el: HTMLElement) => getComputedStyle(el).overflowY !== "visible";
const offsetIn = (el: HTMLElement, body: HTMLElement) => el.getBoundingClientRect().top - body.getBoundingClientRect().top + body.scrollTop;

const SIGNAL: Record<Urgency | PaneTally["tone"], IconName> = { blocker: "blocker", gate: "gate", clear: "clear", stalled: "pause", working: "resume", look: "search" };

export function TallyMarks({ tallies }: { tallies: readonly PaneTally[] }) {
  return tallies.map(({ tone, n, word, parts }) => (
    <span key={`${tone}:${word}`} className={`pane-signal is-${tone}`} data-tally={tone} role="img" aria-label={`${n} ${word}${parts ? `: ${parts}` : ""}`} title={`${n} ${word}${parts ? `: ${parts}` : ""}`}>
      <Icon name={SIGNAL[tone]} small />
      <span className="num">{n}</span>
      <span className="pane-signal-word">{word}</span>
    </span>
  ));
}

export function SummaryView({ summary: given, folded = false, quietCount = false }: { summary: PaneSummary; folded?: boolean; quietCount?: boolean }) {
  const tallies = given.tallies?.length ? given.tallies : null;
  const summary = { ...given, text: tallies ? given.note ?? "" : given.text };
  return (
    <p className="pane-summary">
      {summary.count !== null ? (
        <span className="pane-count num" data-urgency={countUrgency(summary, quietCount)} data-share={String(summary.count).includes("/") ? "" : undefined}>
          {summary.count}
        </span>
      ) : null}
      {tallies ? <TallyMarks tallies={tallies} /> : null}
      {summary.urgency && !tallies ? (
        <span className={`pane-signal is-${summary.urgency}`} title={summary.title ?? summary.text}>
          <Icon name={SIGNAL[summary.urgency]} small />
          <span className="pane-signal-word">{summary.text}</span>
        </span>
      ) : summary.text ? (
        <span className="pane-summary-text" title={summary.title}>
          {summary.text}
        </span>
      ) : null}
      {folded && given.folded ? <TallyMarks tallies={[given.folded]} /> : null}
    </p>
  );
}

export function BackToOverview() {
  const overview = useContext(GlanceOverviewSlot);
  const home = overview?.target;
  if (!home) return null;
  return (
    <button type="button" className="glance-return" aria-label="Back to overview" title="Back to overview" onClick={() => {
      overview.reset?.current?.();
      home.focus({ preventScroll: true });
      home.scrollIntoView({ block: "start" });
    }}>
      <Icon name="overview" small /><span>Back to overview</span>
    </button>
  );
}

export function PaneFrame({ spec, panel }: { spec: PaneSpec; panel: DockviewPanelApi }) {
  const controller = useWorkbench();
  const folded = useWorkbenchValue((c) => c.foldedAxis(spec.id));
  const maximized = useWorkbenchValue((c) => c.isMaximized(spec.id));
  const anyMaximized = useWorkbenchValue((c) => c.anyMaximized());
  const canCollapse = useWorkbenchValue((c) => c.canCollapse(spec.id));
  const editing = useWorkbenchValue((c) => c.isEditing());
  const focus = useTriageFocus();
  const focusable = spec.id === FOCUS_PANE && (focus.can || focus.on);
  const summary = spec.useSummary();
  const body = useRef<HTMLDivElement>(null);
  const scrollTop = useRef(controller.scrollOf(spec.id));
  const settling = useRef(0);
  const { Body, Tools } = spec;
  const headingId = `pane-${spec.id}-title`;
  const bodyId = `pane-${spec.id}-body`;

  const innerKey = (el: HTMLElement) => `${spec.id}>${el.dataset.keepScroll}`;

  const restoreScroll = () => {
    const el = body.current;
    if (!el) return;
    if (el.scrollTop !== scrollTop.current) el.scrollTop = scrollTop.current;
    for (const inner of el.querySelectorAll<HTMLElement>(KEEP_SCROLL)) {
      const top = controller.scrollOf(innerKey(inner));
      if (scrolls(inner)) {
        if (inner.scrollTop !== top) inner.scrollTop = top;
        continue;
      }
      const offset = offsetIn(inner, el);
      el.scrollTop = top > 0 ? offset + top : Math.min(el.scrollTop, offset);
    }
  };

  const settle = () => {
    cancelAnimationFrame(settling.current);
    settling.current = requestAnimationFrame(() => {
      settling.current = requestAnimationFrame(() => {
        settling.current = 0;
        restoreScroll();
      });
    });
  };

  const tracked = (el: HTMLElement, was: number) =>
    el.clientHeight >= MIN_TRACKED_HEIGHT && panel.isVisible && settling.current === 0 && !(el.scrollTop < was && el.scrollTop >= el.scrollHeight - el.clientHeight - 1);

  const trackScroll = (e: UIEvent<HTMLDivElement>) => {
    const el = e.currentTarget;
    if (!tracked(el, scrollTop.current)) return;
    scrollTop.current = el.scrollTop;
    controller.keepScroll(spec.id, el.scrollTop);
    for (const inner of el.querySelectorAll<HTMLElement>(KEEP_SCROLL)) {
      if (!scrolls(inner)) controller.keepScroll(innerKey(inner), Math.max(0, el.scrollTop - offsetIn(inner, el)));
    }
  };

  const trackInner = (e: UIEvent<HTMLDivElement>) => {
    const el = e.target;
    if (!(el instanceof HTMLElement) || el === e.currentTarget || !el.matches(KEEP_SCROLL)) return;
    if (!tracked(el, controller.scrollOf(innerKey(el)))) return;
    controller.keepScroll(innerKey(el), el.scrollTop);
    scrollTop.current = e.currentTarget.scrollTop;
    controller.keepScroll(spec.id, e.currentTarget.scrollTop);
  };

  useLayoutEffect(() => {
    restoreScroll();
    settle();
  }, [folded, anyMaximized, focus.on]);

  useEffect(() => () => cancelAnimationFrame(settling.current), []);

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
        {spec.id === FOCUS_PANE && !folded ? <BackToOverview /> : null}
        <h2 className="pane-title" id={headingId} aria-label={spec.title} title={folded === "width" ? spec.title : undefined}>
          <Icon name={spec.icon} />
          <span className="pane-title-text">{folded === "width" ? spec.short ?? spec.title : spec.title}</span>
        </h2>
        <SummaryView summary={summary} folded={folded !== null} quietCount={spec.quietCount} />
        <div className="pane-slot" />
        {Tools ? <Tools /> : null}
        <div className="pane-actions">
          {focusable ? (
            <button
              type="button"
              className="pane-btn"
              aria-label={`Focus on ${spec.title}`}
              title={focus.on ? "Back to the overview (F or Esc)" : `Focus on ${spec.title} and details (F)`}
              aria-pressed={focus.on}
              aria-keyshortcuts="f"
              disabled={editing}
              onClick={focus.toggle}
            >
              <Icon name="focus" />
            </button>
          ) : null}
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
      <div className="pane-body" id={bodyId} ref={body} hidden={folded !== null} onScroll={trackScroll} onScrollCapture={trackInner}>
        <Body />
      </div>
    </section>
  );
}
