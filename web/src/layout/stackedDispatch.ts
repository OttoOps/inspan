import type { DockviewApi } from "dockview-react";
import { groupConstraints } from "./controller";
import type { PaneSpec } from "./registry";

export interface Arrangement {
  place(api: DockviewApi, panes: readonly PaneSpec[]): void;
  size(api: DockviewApi): void;
}

const NEEDS_SHARE = 0.34;
const INITIATIVES_HEIGHT = 168;
const ISSUES_SHARE = 1.24 / 2.24;

const PLACEMENT = [
  { id: "needs", below: null, right: null },
  { id: "initiatives", below: "needs", right: null },
  { id: "issues", below: "initiatives", right: null },
  { id: "prs", below: null, right: "issues" },
] as const;

export const stackedDispatch: Arrangement = {
  place(api, panes) {
    const byId = new Map(panes.map((p) => [p.id, p]));
    for (const slot of PLACEMENT) {
      const spec = byId.get(slot.id);
      if (!spec) continue;
      const reference = slot.below ?? slot.right;
      const position =
        reference && api.getPanel(reference)
          ? { referencePanel: reference, direction: slot.below ? ("below" as const) : ("right" as const) }
          : undefined;
      const panel = api.addPanel({ id: spec.id, component: spec.id, title: spec.title, position });
      panel.group.api.setConstraints(groupConstraints(spec.constraints));
    }
  },
  size(api) {
    api.getPanel("needs")?.group.api.setSize({ height: Math.round(api.height * NEEDS_SHARE) });
    api.getPanel("initiatives")?.group.api.setSize({ height: INITIATIVES_HEIGHT });
    api.getPanel("issues")?.group.api.setSize({ width: Math.round(api.width * ISSUES_SHARE) });
  },
};
