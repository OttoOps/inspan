import { GLANCE_PRESET, STACKED_DISPATCH } from "../api/layouts";
import { glanceDispatch, ISSUES_SHARE, placeSlots, stackedDispatch, type Arrangement } from "./stackedDispatch";

export interface BuiltinPreset {
  id: string;
  name: string;
  arrangement: Arrangement;
}

const CLASSIC_NEEDS_SHARE = 0.3;
const TRIAGE_NEEDS_SHARE = 0.45;

export const classicThreeColumn: Arrangement = {
  place(api, panes) {
    placeSlots(api, panes, [
      { id: "needs" },
      { id: "issues", right: "needs" },
      { id: "prs", right: "issues" },
    ]);
  },
  size(api) {
    const needs = Math.round(api.width * CLASSIC_NEEDS_SHARE);
    api.getPanel("needs")?.group.api.setSize({ width: needs });
    api.getPanel("issues")?.group.api.setSize({ width: Math.round((api.width - needs) * ISSUES_SHARE) });
  },
};

export const splitTriage: Arrangement = {
  place(api, panes) {
    placeSlots(api, panes, [{ id: "needs" }, { id: "issues", right: "needs" }]);
  },
  size(api) {
    api.getPanel("needs")?.group.api.setSize({ width: Math.round(api.width * TRIAGE_NEEDS_SHARE) });
  },
};

export const BUILTIN_ARRANGEMENTS: readonly BuiltinPreset[] = [
  { id: STACKED_DISPATCH, name: "Stacked Dispatch", arrangement: stackedDispatch },
  { id: "classic-3-column", name: "Classic 3-Column", arrangement: classicThreeColumn },
  { id: "split-triage", name: "Split Triage", arrangement: splitTriage },
  { id: GLANCE_PRESET, name: "Glance", arrangement: glanceDispatch },
];
