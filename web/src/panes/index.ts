import type { PaneSpec } from "../layout/registry";
import { Initiatives, useInitiativesSummary } from "./Initiatives";
import { NeedsYou, useNeedsYouSummary } from "./NeedsYou";
import { placeholderBody, usePlaceholderSummary } from "./Placeholder";
import { PrsInProgress, usePrsSummary } from "./PrsInProgress";

export const DISPATCH_PANES: readonly PaneSpec[] = [
  {
    id: "needs",
    title: "Needs you",
    icon: "gate",
    constraints: { minimumWidth: 240, minimumHeight: 120 },
    Body: NeedsYou,
    useSummary: useNeedsYouSummary,
  },
  {
    id: "initiatives",
    title: "Initiatives",
    icon: "initiatives",
    constraints: { minimumWidth: 240, minimumHeight: 96, maximumHeight: 320 },
    Body: Initiatives,
    useSummary: useInitiativesSummary,
  },
  {
    id: "issues",
    title: "Issues in progress",
    icon: "issues",
    constraints: { minimumWidth: 160, minimumHeight: 120 },
    Body: placeholderBody("Issues in progress"),
    useSummary: usePlaceholderSummary,
  },
  {
    id: "prs",
    title: "PRs in progress",
    icon: "prs",
    constraints: { minimumWidth: 160, minimumHeight: 120 },
    Body: PrsInProgress,
    useSummary: usePrsSummary,
  },
];
