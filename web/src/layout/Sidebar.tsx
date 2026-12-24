import { useCallback, useContext, useEffect, useState, type MouseEvent } from "react";
import { BrandMark, BrandVersion } from "../shell/Brand";
import { useWorkbench, useWorkbenchValue } from "./context";
import { Icon } from "./icons";
import { PaneNavHostContext, useRevealPane } from "./nav";
import { countUrgency, type PaneSpec } from "./registry";

const NOUN: Readonly<Record<string, readonly [string, string]>> = {
  needs: ["waiting", "waiting"],
  initiatives: ["active", "active"],
  issues: ["open", "open"],
  prs: ["pull request", "pull requests"],
};

function spoken(count: number | string): string {
  return typeof count === "number" ? String(count) : count.replace(/^(\d+)\s*\/\s*(\d+)$/, "$1 of $2");
}

export function sideLabel(spec: PaneSpec, count: number | string | null): string {
  if (count === null || count === 0 || count === "") return spec.title;
  const [one, many] = NOUN[spec.id] ?? ["", ""];
  const noun = count === 1 ? one : many;
  return `${spec.title}, ${spoken(count)}${noun ? ` ${noun}` : ""}`;
}

function SideItem({ spec, rail, current, onGo }: { spec: PaneSpec; rail: boolean; current: boolean; onGo: () => void }) {
  const summary = spec.useSummary();
  const label = sideLabel(spec, summary.count);
  const warning = spec.quietCount && !rail && summary.tallies?.find(t => t.tone === "blocker");
  return (
    <li>
      <button
        type="button"
        className="side-item"
        title={rail ? label : undefined}
        aria-label={label}
        aria-description={warning ? summary.text : undefined}
        aria-current={current ? "page" : undefined}
        onClick={onGo}
      >
        {warning ? (
          <span className="side-warning num" title={`${warning.n} ${warning.word}`}>
            <Icon name="blocker" small />
            {warning.n}
          </span>
        ) : <Icon name={spec.icon} />}
        <span className="side-label">{spec.title}</span>
        {summary.count !== null ? (
          <span className="side-count num" data-urgency={warning ? undefined : countUrgency(summary, spec.quietCount)}>
            {summary.count}
          </span>
        ) : null}
      </button>
    </li>
  );
}

function topPane(nav: HTMLElement | null): HTMLElement | null {
  const panes = Array.from(nav?.closest(".bench")?.querySelectorAll<HTMLElement>(".bench-dock [data-pane]") ?? [], (el) => ({
    el,
    r: el.getBoundingClientRect(),
  }));
  panes.sort((a, b) => a.r.top - b.r.top || a.r.left - b.r.left);
  return panes[0]?.el ?? null;
}

function DockedItem({ spec, rail, current, onGo }: { spec: PaneSpec; rail: boolean; current: boolean; onGo: () => void }) {
  const shown = useWorkbenchValue((c) => c.isShown(spec.id));
  return shown ? <SideItem spec={spec} rail={rail} current={current} onGo={onGo} /> : null;
}

export function Sidebar({ panes, docked = [], rail, onToggle }: { panes: readonly PaneSpec[]; docked?: readonly PaneSpec[]; rail: boolean; onToggle: () => void }) {
  const controller = useWorkbench();
  const reveal = useRevealPane();
  const [current, setCurrent] = useState<string | null>(null);
  const host = useContext(PaneNavHostContext);
  const front = useWorkbenchValue((c) => (current === null ? null : c.frontOf(current)));
  const listed = useCallback((id: string) => panes.some((p) => p.id === id) || docked.some((p) => p.id === id), [panes, docked]);

  useEffect(() => {
    if (current !== null && front !== null && front !== current && listed(front)) setCurrent(front);
  }, [current, front, listed]);

  useEffect(() => host?.watch((id) => listed(id) && setCurrent((was) => (was === null ? null : id))), [host, listed]);

  const overview = (e: MouseEvent<HTMLButtonElement>) => {
    setCurrent(null);
    controller.restore();
    const nav = e.currentTarget.closest<HTMLElement>(".sidebar");
    requestAnimationFrame(() => topPane(nav)?.scrollIntoView?.({ block: "nearest" }));
  };

  return (
    <nav className="sidebar" aria-label="Workspace" data-rail={rail ? "" : undefined}>
      <div className="side-head">
        {rail ? null : (
          <span className="side-brand">
            <BrandMark />
            <span className="side-label">Inspan</span>
            <BrandVersion />
          </span>
        )}
        <button
          type="button"
          className="side-item side-toggle"
          aria-expanded={!rail}
          aria-label={rail ? "Expand sidebar" : "Collapse sidebar"}
          aria-keyshortcuts="["
          title={rail ? "Expand sidebar ([)" : "Collapse sidebar ([)"}
          onClick={onToggle}
        >
          <Icon name="rail" />
        </button>
      </div>
      <ul className="side-list">
        <li>
          <button
            type="button"
            className="side-item"
            title={rail ? "Overview" : undefined}
            aria-label="Overview"
            aria-current={current === null ? "page" : undefined}
            onClick={overview}
          >
            <Icon name="overview" />
            <span className="side-label">Overview</span>
          </button>
        </li>
        {panes.map((spec) => (
          <SideItem
            key={spec.id}
            spec={spec}
            rail={rail}
            current={current === spec.id}
            onGo={() => {
              setCurrent(spec.id);
              reveal(spec.id);
            }}
          />
        ))}
        {docked.map((spec) => (
          <DockedItem
            key={spec.id}
            spec={spec}
            rail={rail}
            current={current === spec.id}
            onGo={() => {
              setCurrent(spec.id);
              reveal(spec.id);
            }}
          />
        ))}
      </ul>
    </nav>
  );
}
