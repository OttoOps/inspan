import { GraphBody } from "../graph/lazy";
import { useGraphSummary } from "../graph/summary";
import { GRAPH_PANE_ID } from "../graph/trace";
import { coarsePointer, type PaneSpec } from "../layout/registry";
import { Activity, useActivitySummary } from "./Activity";
import { Finished, useFinishedSummary } from "./Finished";
import { FlowQueue, useFlowShown, useFlowSummary } from "./FlowQueue";
import { FlowRuns, useRunsShown, useRunsSummary } from "./FlowRuns";
import { Initiatives, useInitiativesSummary } from "./Initiatives";
import { LaunchRouting, RoutingFold, useRoutingShown, useRoutingSummary } from "./LaunchRouting";
import { IssuesInProgress, useIssuesSummary } from "./IssuesInProgress";
import { NeedsYou, useNeedsYouHold, useNeedsYouSummary } from "./NeedsYou";
import { NewIssues, useNewIssuesSummary } from "./NewIssues";
import { PrsInProgress, usePrsSummary } from "./PrsInProgress";
import { ROUTING_PANE_ID } from "./routingReveal";

export const DISPATCH_PANES: readonly PaneSpec[] = [
  {
    id: "needs",
    title: "Needs you",
    icon: "gate",
    get constraints() {
      return { minimumWidth: coarsePointer() ? 260 : 240, minimumHeight: 96 };
    },
    Body: NeedsYou,
    useSummary: useNeedsYouSummary,
    useHold: useNeedsYouHold,
  },
  {
    id: "initiatives",
    title: "Initiatives",
    icon: "initiatives",
    constraints: { minimumWidth: 240, minimumHeight: 96, maximumHeight: 320 },
    Body: Initiatives,
    useSummary: useInitiativesSummary,
    quietCount: true,
  },
  {
    id: "issues",
    title: "Issues in progress",
    short: "Issues",
    icon: "issues",
    constraints: { minimumWidth: 160, minimumHeight: 120 },
    Body: IssuesInProgress,
    useSummary: useIssuesSummary,
    quietCount: true,
  },
  {
    id: "prs",
    title: "PRs in progress",
    short: "PRs",
    icon: "prs",
    constraints: { minimumWidth: 160, minimumHeight: 120 },
    Body: PrsInProgress,
    useSummary: usePrsSummary,
    quietCount: true,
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

export const GRAPH_PANE: PaneSpec = {
  id: GRAPH_PANE_ID,
  title: "Dependency graph",
  icon: "graph",
  constraints: { minimumWidth: 240, minimumHeight: 96 },
  Body: GraphBody,
  useSummary: useGraphSummary,
};

export const FLOW_PANE: PaneSpec = {
  id: "flow",
  title: "Flow queue",
  icon: "queue",
  constraints: { minimumWidth: 240, minimumHeight: 120 },
  Body: FlowQueue,
  useSummary: useFlowSummary,
  useShown: useFlowShown,
};

export const RUNS_PANE: PaneSpec = {
  id: "runs",
  title: "Flow runs",
  icon: "runs",
  constraints: { minimumWidth: 240, minimumHeight: 96 },
  Body: FlowRuns,
  useSummary: useRunsSummary,
  useShown: useRunsShown,
};

export const ROUTING_PANE: PaneSpec = {
  id: ROUTING_PANE_ID,
  title: "Launch routing",
  icon: "routing",
  constraints: { minimumWidth: 240, minimumHeight: 96 },
  Body: LaunchRouting,
  useSummary: useRoutingSummary,
  Tools: RoutingFold,
  useShown: useRoutingShown,
};

export const QUEUE_PANES: readonly PaneSpec[] = [GRAPH_PANE, FLOW_PANE, RUNS_PANE, ROUTING_PANE];

export const ACTIVITY_PANE: PaneSpec = {
  id: "activity",
  title: "Activity",
  icon: "activity",
  constraints: { minimumWidth: 240, minimumHeight: 120 },
  Body: Activity,
  useSummary: useActivitySummary,
};

export const FINISHED_PANE: PaneSpec = {
  id: "finished",
  title: "Finished",
  icon: "finished",
  constraints: { minimumWidth: 280, minimumHeight: 160 },
  Body: Finished,
  useSummary: useFinishedSummary,
};

export const ACTIVITY_PANES: readonly PaneSpec[] = [ACTIVITY_PANE, FINISHED_PANE];

export const DOCKABLE_PANES: readonly PaneSpec[] = [NEW_ISSUES_PANE, ACTIVITY_PANE, FINISHED_PANE, ...QUEUE_PANES];
