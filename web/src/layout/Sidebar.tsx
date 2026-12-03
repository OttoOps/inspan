import { useWorkbench } from "./context";
import { Icon } from "./icons";
import type { PaneSpec } from "./registry";

function SideItem({ spec, rail }: { spec: PaneSpec; rail: boolean }) {
  const controller = useWorkbench();
  const summary = spec.useSummary();
  return (
    <li>
      <button
        type="button"
        className="side-item"
        title={rail ? spec.title : undefined}
        aria-label={rail ? spec.title : undefined}
        onClick={() => controller.reveal(spec.id)}
      >
        <Icon name={spec.icon} />
        <span className="side-label">{spec.title}</span>
        {summary.count !== null ? (
          <span className="side-count num" data-urgency={summary.urgency ?? undefined}>
            {summary.count}
          </span>
        ) : null}
      </button>
    </li>
  );
}

export function Sidebar({ panes, rail, onToggle }: { panes: readonly PaneSpec[]; rail: boolean; onToggle: () => void }) {
  return (
    <nav className="sidebar" aria-label="Workspace" data-rail={rail ? "" : undefined}>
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
        <span className="side-label">Workspace</span>
      </button>
      <ul className="side-list">
        {panes.map((spec) => (
          <SideItem key={spec.id} spec={spec} rail={rail} />
        ))}
      </ul>
    </nav>
  );
}
