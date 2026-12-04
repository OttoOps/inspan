import type { PaneSpec } from "../layout/registry";
import { Initiatives, useInitiativesSummary } from "./Initiatives";
import { IssuesInProgress, useIssuesSummary } from "./IssuesInProgress";
import { NeedsYou, useNeedsYouSummary } from "./NeedsYou";
import { NewIssues, useNewIssuesSummary } from "./NewIssues";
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
    Body: IssuesInProgress,
    useSummary: useIssuesSummary,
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

export const NEW_ISSUES_PANE: PaneSpec = {
  id: "newIssues",
  title: "New issues",
  icon: "newIssues",
  constraints: { minimumWidth: 240, minimumHeight: 120 },
  Body: NewIssues,
  useSummary: useNewIssuesSummary,
};
