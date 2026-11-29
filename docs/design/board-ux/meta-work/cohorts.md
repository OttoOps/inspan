# Meta-work cohorts

Phase 1 of [#380](https://github.com/OttoOps/t3-codemode/issues/380), issue
[#381](https://github.com/OttoOps/t3-codemode/issues/381), decides which
products the board should be measured against when the question is how it
organizes concurrent work and how it shows that work from above. It defines
three cohorts with their criteria, analyzes every product kept or pruned,
maps what to steal and what to avoid against the two design questions, and
names the stills that Phase 3 (#383) uses as blind-judging anchors.

The stills and their sources are in [`references/`](references/README.md),
and two stills from the [earlier reference set](../references/README.md),
which #28 gathered to judge flat queues, composers and alert lists, are cited
where they fit. Every product fact here was checked against the vendor's
docs, changelog or repository on 2026-11-29, and since several of these
products changed name, owner or shape during 2026, each fact holds for that
date.

## The job the board does

The board supervises autonomous coding work that runs in parallel. An
operator hands it GitHub issues, each issue becomes a ticket thread that
splits the work into PRs, and each PR gets a worker thread in its own git
worktree. The board shows these:

- decision cards: blockers, gates such as a merge approval or a review
  finding, and reports;
- issues in progress, PRs in progress and new issues to launch;
- a dependency graph across repos, with blocked-by, PR stack, file conflict
  and code dependency edges;
- epics whose ticket watches its sub-issue tickets (ADR-0021), tracks,
  milestones, and flow runs over an epic or lane with done, running, ready,
  waiting, skipped and total counts (ADR-0020);
- capacity: open tickets against `maxTicketsTotal`, and model pools spread
  across accounts.

#380 sets out the gap in v0.18.0. Its lists are flat and sorted by state,
and although `src/flow.rs` already resolves epics, tracks, milestones, runs
and dependency edges, `/api/state` and the landing view drop that
structure. The epic asks two design questions:

- **(a) Cognitive load of individual active items.** When 8 to 15 tickets
  run across 3 repos and 2 epics, the operator has to rebuild in their head
  which items belong together.
- **(b) The meta-level view.** At a glance the operator cannot tell which
  repos, epics, tracks, runs or milestones advance and which stall, what
  each has finished, which single blocker or gate holds up the most
  downstream work, or how ticket slots and model pools are spread across
  initiatives.

## Cohort criteria

### Jobs a cohort member shares with the board

| Id | Job | What it means here |
| --- | --- | --- |
| J1 | Live concurrent execution | Many units of work run at once and change state without the operator touching them. |
| J2 | Work hierarchy | Work splits into levels, such as initiative, epic, item and PR. |
| J3 | Cross-scope rollup | State adds up across repos, projects or owners. |
| J4 | Progress and health | Each group shows whether it advances or stalls, and how much is done. |
| J5 | Bottlenecks and dependencies | The view shows what is blocked, by what, and how much one blocker holds. |
| J6 | Human intervention | The operator approves, answers or unblocks from the view. |
| J7 | Capacity | Limited slots or budget, how much is in use, and where it goes. |
| J8 | Grouping and zoom | Groups collapse, and the operator moves between the portfolio and one item. |

### Inclusion

A product joins a cohort when all of these hold:

1. It does J1 or J2 natively, which means it either runs live work or
   models a work hierarchy.
2. It does at least three of J3 to J8 in a view a person supervises from,
   terminal views included. A capability that exists only as a CLI command,
   an API or a field in the data model does not count toward the three.
3. It ships or is maintained on the survey date.
4. Its docs, changelog or repository describe each capability this document
   credits to it.

A member whose key views have no public image, viewable without a sign-in,
stays in the analysis as a concept reference and cannot be a judging anchor.
Gas Town and Beads, Orca's orchestration layer, Cursor Projects and Argo
Workflows are concept references for that reason.

### Exclusion

- **Dead or archived.** Height shut down in 2025. Kubernetes Dashboard moved
  to the `kubernetes-retired` organization.
- **A duplicate of a kept product's only useful view.** Jira Product
  Discovery repeats GitHub's sub-issue progress. Prefect repeats Airflow's
  and Argo's gates and pools. GitHub Actions usage metrics are historical,
  and Buildkite's queue view covers live capacity better.
- **Chat-first agent tools with no state grouping.** OpenAI Codex cloud
  tasks now run inside the ChatGPT apps, under a sidebar of projects and
  chats (https://learn.chatgpt.com/docs/projects.md).

### Where the board sits

Each lens is strong on a different set of jobs. The board needs all eight.

| Job | Cohort 1, agent orchestrators | Cohort 2, portfolio trackers | Cohort 3, execution DAG UIs | Board v0.18.0 |
| --- | --- | --- | --- | --- |
| J1 Live execution | strong | weak: agent states on single items | strong | strong |
| J2 Work hierarchy | weak: one goal or bot above the session | strong | none: it models runs only | resolved in `src/flow.rs`, dropped from the landing view |
| J3 Cross-scope rollup | weak: group by repo or owner | strong | partial: by code location or namespace | none above the link |
| J4 Progress and health | counts per state | strong, posted by people | strong, derived from runs | flow run counts on a secondary tab |
| J5 Bottlenecks and dependencies | data or prose only | drawn, never ranked | per-run critical path, ranked across runs | one-zoom graph, no ranking |
| J6 Human intervention | strong | weak: gates live in the code host | per-run gates; Airflow lists them | strong |
| J7 Capacity | provider quotas and spend | planned hours | live machine slots | a slot count, pools in settings |
| J8 Grouping and zoom | state groups | trees, group-by, timelines | collapsed subgraphs | state dividers and filters that hide; no grouping by work |

The board sits where the three overlap. Its units are issues and PRs across
repos, as in cohort 2, and they run live and stop at typed gates such as a
merge approval, a review finding, a blocker or a login, as in cohort 1. Its
dependency graph and its capacity, which is ticket slots plus model pools,
behave like cohort 3's graphs and slots. No surveyed product counts capacity
in concurrent slots per model-account pool, rolls live worker state up into
a run over an epic, or ranks gates by the work they hold across repos, and
the board needs all of these.

## Cohort 1: multi-agent coding orchestrators and agent control planes

This cohort is good at question (a) and weak at question (b). Almost every
product groups live sessions by what they wait on, and the big vendors'
newer project and bot pages add one level above the session, a goal with a
coordinator agent and a count per state. None of them lines several
initiatives up with their progress, a critical path, or the blocker that
holds up the most work. Dependency graphs exist only as data, in Beads, in
Orca's orchestration CLI and in Vibe Kanban's issue relations, and capacity
shows up as provider quota meters and spend pages that never count slots in
use.

| Product | Verdict | Reason |
| --- | --- | --- |
| Vibe Kanban | kept | Clearest attention-first workspace sidebar. The company shut down in April 2026, and the Apache-2.0 app is community maintained. |
| Conductor | kept | Status-grouped sidebar and a usage page by workspace. It joined Meta and then reversed its wind-down in November 2026. |
| Paradev, formerly Superset | kept | Best grouped workspace list, with a group-by switch. Renamed and relicensed to MIT. |
| Nimbalyst | kept | Session kanban, worktree groups and usage gauges. MIT. |
| Emdash | kept, weak | A pinned and per-project task list, and a usage page. Nothing above the task. |
| Orca | kept | Host, project and worktree tree, a usage strip, and a bot home led by "Needs you". MIT. |
| Gas Town and Beads | kept as a concept | Slot cap, stall states and a dependency graph, but terminal and CLI only. MIT. |
| Linear Agents | kept, thin | Agents are delegates on issues. The meta layer is Linear's own planning views, covered in cohort 2. |
| Devin | kept | All Bots page groups every session by bot, with the gate's sentence as status. |
| Claude Code Projects | kept | A coordinator with an Overview grouped by thread state, including a Landing state. |
| GitHub Copilot app | kept | Project Overview grouped as Needs input, Open, Working and Done, with step progress. |
| Cursor Projects | kept as a concept | A parent task takes the status of its most active subtask. No public image. |
| OpenAI Codex | pruned | Cloud tasks moved into the ChatGPT apps, with no status grouping. |

### Vibe Kanban

An open-source local app that pairs a kanban of issues with agent
workspaces, each with a branch and a terminal
(https://vibekanban.com/docs/workspaces/interface).

- (a): the sidebar puts Needs Attention first and says "No workspaces" when
  it is empty. An issue panel lists its linked workspaces with status, age
  and PR state.
- (b): sub-issues are one level deep, and finishing them does not finish the
  parent (https://vibekanban.com/docs/cloud/issues). Blocking relations
  exist in its MCP tools but no view draws them, and it has no capacity
  view.
- Steal: the explicit empty state on the attention group; the issue panel's
  list of linked workers, which matches the board's ticket-to-worker link.
- Avoid: parents that never show their children's state.
- Anchor: reserve for (a). Its headers carry no counts.

### Conductor

A Mac app that runs several coding agents in parallel workspaces, with
optional cloud workspaces (https://www.conductor.build/changelog).

- (a): the sidebar groups by status with a count per group, can group by
  repo, and supports custom sections with their own group, filter and sort
  (0.35.0, 0.95.0). Gate types get separate icons for plan ready, question
  and permission (0.101.1).
- (b): the Usage page ranks workspaces by cost over 7, 30 or 90 days
  (0.98.0). Usage limits show 5-hour and 7-day windows (0.99.0). No
  initiative level, no dependency view, and no cap on concurrent
  workspaces.
- Steal: a count on every group, including zero; distinct icons per gate
  kind; a ranked table with proportional bars, regrouped by initiative.
- Avoid: hand-made sections as the only grouping above the repo.
- Anchor: reserve for (a); partial for (b) capacity.

### Paradev, formerly Superset

An MIT desktop app for running any CLI agent in parallel worktrees, local or
cloud. The README says it "was previously named Superset"
(https://github.com/ParadevAI/Paradev).

- (a): the Workspaces page filters by project, PR state, agent and device,
  and groups by status, project, host or creator over the same rows. List
  and board views keep the same groups. "Needs me" is a built-in view
  (https://paradev.com/changelog).
- (b): no epic or initiative object, no progress per group, no dependency
  view. Usage is quota meters and token cost.
- Steal: one row model under a group-by switch, so the operator can move
  between "by state" and "by epic" without losing the list.
- Avoid: truncating titles to fit a PR chip in the title cell; a 44-item
  Idle group expanded under the active ones.
- Anchor: primary for (a).

### Nimbalyst

An MIT desktop workspace for Claude Code and Codex with a session kanban and
a task tracker (https://nimbalyst.com/kanban-for-claude-code/).

- (a): the session list groups by day and by worktree, with "n sessions" on
  each worktree group. The board collapses its Inbox column to a thin strip
  with a count.
- (b): workstreams group sibling sessions on one effort, with no progress
  measure. Usage gauges sit in the rail, and nothing allocates capacity.
- Steal: a collapsed inbox column with a count; a hover peek that streams
  the live transcript.
- Avoid: phases set by dragging cards instead of derived from agent and PR
  state.
- Anchor: neither.

### Emdash

Emdash Classic is an Apache-2.0 desktop app for parallel agents in
worktrees. Emdash 2.0 is a team platform in early access
(https://github.com/generalaction/emdash).

- (a): a pinned section and a task list per project. From a task the
  operator reviews the diff, follows CI checks and merges, as the README
  says ("Review diffs, create pull requests, inspect CI checks, and merge
  from one place") (https://github.com/generalaction/emdash,
  https://emdash.com/docs/diff-view, https://emdash.com/docs/ci-checks.md).
- (b): nothing above the task. The Usage page shows remaining subscription
  allowance with reset countdowns, and marks a reading stale instead of
  showing zero (https://emdash.com/changelog).
- Steal: mark a capacity reading stale or unavailable instead of zero.
- Avoid: generated whimsical names as the main label in a dense list.
- Anchor: neither.

### Orca

An MIT agent development environment that runs any CLI agent in worktrees,
with bots and an orchestration layer (https://github.com/stablyai/orca).

- (a): the sidebar nests host, project, worktree and session, with model
  and age per session. Workers sit under the worktree they serve.
- (b): a bot's Home lists Needs you, In progress, Planned and Closed under a
  header such as "1 needs you · 2 working" (https://orca.dev/docs/bots). The
  orchestration model has runs, tasks with dependencies, a `blocked` status
  with a reason, and decision gates, but its panel is "temporarily
  unavailable" and only the CLI shows it
  (https://orca.dev/docs/cli/orchestration). The status bar shows each
  provider account's usage and reset time, with a warning past 80 percent
  (https://orca.dev/docs/agents/usage-tracking).
- Steal: the always-visible per-account capacity strip, which maps to the
  board's model pools; the bot Home order and its count sentence; task
  states that match the board's tickets, gates and blocked-by edges.
- Avoid: host as the top level when the operator thinks in tickets.
- Anchor: (b), single initiative and capacity.

### Gas Town and Beads

Gas Town coordinates 20 to 30 agents with persistent work state. Beads is
its git-backed issue tracker with a dependency graph
(https://github.com/gastownhall/gastown, https://github.com/gastownhall/beads).

- (a): an agent tree grouped by project and role, in a terminal UI.
- (b): `bd ready` lists work with no open blockers. The scheduler caps
  workers with `scheduler.max_polecats` and defers dispatch past the cap,
  with a queue you can list
  (https://github.com/gastownhall/gastown/blob/main/docs/design/scheduler.md).
  A problems view separates agents that hold work with no progress, stalled
  agents and dead sessions.
- Steal: "ready" as a computed state; health states that tell
  no-progress-while-holding-work from a dead session and from idle; a hard
  slot cap with a visible deferred queue, which is the board's ticket-slot
  cap.
- Avoid: role vocabulary the operator must learn before reading the screen.
- Anchor: neither as an image. The README's agent transcript
  (`beads-critical-path-transcript.webp`) shows the sentence shape of a
  critical-path callout.

### Linear Agents

Agents and Linear's own coding agent take issues as delegates
(https://linear.app/docs/agents-in-linear).

- (a) and (b): supervision uses Linear's existing views, filtered or sliced
  by Delegate. Agent session states, including `awaitingInput` and `stale`,
  stay on the issue (https://linear.app/developers/agent-interaction).
- Steal: the agent as a field on the same work objects, so every existing
  rollup can count agent load.
- Avoid: making the operator build custom views to see agent work at all.
- Anchor: neither. Linear's planning views are in cohort 2.

### Devin

A bot owns an outcome, starts child Devin sessions for each piece, and comes
back when something needs a person
(https://docs.devin.ai/work-with-devin/bots).

- (a): the All Bots list shows every session grouped by bot or by status,
  with a "Needs you first" sort, Fold all and a compact view. A waiting
  row's status is the gate's own sentence, such as "Approve the release
  branch" (https://docs.devin.ai/work-with-devin/bots/all-bots).
- (b): a count per bot and nothing more. Per-bot ACU and spend limits cap a
  budget and say nothing about live slots
  (https://docs.devin.ai/work-with-devin/bots/usage-limits).
- Steal: the gate's sentence as the row status; every group visible in one
  list; "Needs you first" across groups.
- Avoid: groups with no progress or oldest-wait age.
- Anchor: primary for (a).

### Claude Code Projects

A coordinating conversation that starts threads, usually cloud sessions, and
tracks them in an Overview pane. Public beta since 2026-09-17
(https://code.claude.com/docs/en/claude-projects).

- (a): Overview groups threads as Ready for review, Waiting on you, Working,
  Landing, Idle and Resolved. Landing means the PR is approved or queued to
  merge. Threads resolve after merge or a week idle.
- (b): one project can span many repositories, but nothing lines projects
  up. A thread limit is a preference the coordinator may follow, and the
  docs say it is no hard cap.
- Steal: Landing as its own state between review and done, which matches
  the board's wait on a merge; a launch card with a one-line reason per
  proposed item and a batch start (`claude-code-projects-start-threads.webp`).
- Avoid: gates that can only be answered inside the child thread.
- Anchor: reserve for (a). No still of the Overview pane exists.

### GitHub Copilot app

GitHub's desktop app for agent sessions in worktrees, local or cloud, with
Projects in public preview since 2026-10-28
(https://docs.github.com/en/copilot/how-tos/github-copilot-app/working-with-projects).

- (a): sessions group by repository in the sidebar. A project Overview
  groups its work as Needs input, Open, Working and Done, with a count on
  each group, zero included.
- (b): the Overview is one initiative's live rollup: a coordinator status
  line, step progress "4/6" on working rows, and every open item's one-line
  status. Nothing lines several projects up, and there is no dependency or
  capacity view.
- Steal: an initiative overview that leads with what waits on the operator;
  a one-line status for the whole initiative; "n/m" on running rows.
- Avoid: separate places (app, agents tab, panel, CLI) that each show a
  different slice of the same work.
- Anchor: (b), single initiative with live agent state.

### Cursor Projects

Cursor's cloud agents, formerly Background Agents, with Projects: a
coordinator that plans, delegates and keeps a task tracker
(https://cursor.com/docs/agent/projects).

- (b): parent tasks take the status of their most active subtask and close
  when every subtask is done. The tracker holds up to 3,000 tasks
  (https://cursor.com/docs/release-notes/cloud-agents).
- Steal: derive a parent's status from its most active child, so an epic
  never looks stalled behind finished children.
- Anchor: neither. No public image of the tracker.

## Cohort 2: engineering work and portfolio trackers

This cohort holds the hierarchy and the rollups the board lacks, but its
status comes from fields and updates that people post, so it trails whatever
the running work is doing. Linear, GitHub Projects and Plane track agent
session states on single items only, and Jira and Shortcut treat an agent as
an assignee.

| Product | Verdict | Reason |
| --- | --- | --- |
| Linear | kept | Strongest portfolio row: nested initiatives with health, done over total, and a tally of child health. Violated dependencies in red. |
| GitHub Projects v2 | kept | Same objects as the board: issues across repos. Hierarchy view with progress on every parent. |
| Jira Plans | kept | The only capacity cell per team per iteration, and dependencies rolled up to a level. |
| Shortcut | kept | Team-grouped epic table with state counts in group headers and the latest health update inline. |
| Plane | kept | Progress split by state group, child health as counts, and agent run states including Needs Input. AGPL-3.0. |
| Asana | added | A resource-by-project allocation matrix, which no other product has. |
| Jira Product Discovery | pruned | Its delivery-progress bar repeats GitHub's sub-issue progress. |
| Height | pruned | Shut down in 2025. |

### Linear

An issue tracker with initiatives, which nest, over projects over issues,
plus team cycles (https://linear.app/docs/initiatives).

- (a): initiatives group by status, owner, team, target date or label, and
  the timeline groups projects by initiative.
- (b): one row per initiative carries target, health, projects done over
  total, and a tally of the active projects' health by color. Health comes
  from posted updates, and a project shows "Update Missing" when an update
  is late (https://linear.app/docs/initiative-and-project-updates). Project
  dependencies draw red when violated and blue when satisfied, with a filter
  for violated ones (https://linear.app/docs/project-dependencies). Cycle
  capacity is a velocity forecast. Linear computes no critical path and no
  count of what a blocker holds.
- Steal: the initiative row; child health as a tally; staleness as a health
  state; red and blue edges.
- Avoid: health that changes only when a person writes an update.
- Anchor: primary for (b) rollup.

### GitHub Projects v2

GitHub's planning tool over issues and PRs from any repositories
(https://docs.github.com/en/issues/planning-and-tracking-with-projects).

- (a): the hierarchy view, generally available since 2026-03-19, nests
  sub-issues up to eight levels and keeps collapse state. Group-by wraps the
  tree, and Slice by narrows the view to one field value
  (https://github.blog/changelog/2026-03-19-hierarchy-view-in-github-projects-is-now-generally-available/).
- (b): every parent shows closed over total sub-issues with a bar. Blocked-by
  links come with `is:blocked` and `is:blocking` filters. Agent sessions can
  show in table and board views
  (https://github.blog/changelog/2026-03-26-agent-activity-in-github-issues-and-projects).
  Health and blocked state do not roll up, and there is no capacity.
- Steal: an outer group, nested expand and collapse inside it, and progress
  on every parent; `is:blocked` as a filter any view can apply.
- Avoid: progress that counts only closed children, so an epic whose PRs are
  all in review reads 0%.
- Anchor: primary for (a).

### Jira Plans

Jira's cross-team planning layer, formerly Advanced Roadmaps
(https://www.atlassian.com/software/jira/guides/advanced-roadmaps/overview).

- (b): capacity is set per team per iteration, and each Program board cell
  shows used over capacity with an item count. The Dependencies view rolls
  item links up to a chosen level as one dotted edge labeled "N links"
  (https://support.atlassian.com/jira-software-cloud/docs/refine-the-dependencies-report-in-advanced-roadmaps/).
  The Program board "isn't designed for real-time collaborative planning
  sessions".
- Steal: "used / cap (N items)" in a lane-by-window grid; dependencies
  rolled up to the parent as one labeled edge.
- Avoid: sandbox-then-commit planning and heavy setup before anything
  renders.
- Anchor: (b) capacity, as part of a composite.

### Shortcut

An engineering tracker with objectives over epics over stories, iterations,
and a team-grouped roadmap (https://www.shortcut.com/help/views/roadmap-overview).

- (a): team groups collapse and keep counts by state in their headers.
- (b): epic health with a comment count, and the latest health update with
  its date in the same row. Blocked relations draw only inside one epic or
  iteration, and Shortcut has no capacity view.
- Steal: state counts in each group header; the latest update and its date
  as a column; a status change that asks for a one-line reason.
- Avoid: 0% bars on epics that are moving.
- Anchor: reserve for (a).

### Plane

An AGPL-3.0 project tool with initiatives, epics, modules and cycles, which
now calls itself work infrastructure for people and AI agents
(https://github.com/makeplane/plane).

- (b): the initiative Progress bar splits by state group, Backlog,
  Unstarted, Started, Completed and Cancelled, with counts and shares, and a
  ring for the done share. Initiative rows show child health as counts, such
  as "3 On track, 1 Off track"
  (https://docs.plane.so/core-concepts/projects/initiatives). Agent runs
  have states including Needs Input and Stale, listed per agent
  (https://docs.plane.so/ai/agents/agent-sessions,
  `plane-agent-sessions.webp`). Credits cap spend, not
  concurrency.
- Steal: progress by state group, which shows started work; child health as
  counts; the run state names.
- Avoid: agent runs listed per agent instead of per initiative.
- Anchor: (b) rollup, second to Linear.

### Asana, added

A work management suite with portfolios, workload and capacity planning
(https://asana.com/features/resource-management/capacity-planning).

- (b): the capacity plan allocates each person across projects over time,
  with a total row. Workload bars turn red over capacity
  (https://asana.com/features/resource-management/workload).
- Steal: a resource-by-initiative matrix with a total row. For the board,
  the resource is a model pool or account and the cells are slots in use.
- Avoid: planned hours as capacity; faces and job titles as row identity.
- Anchor: reserve for (b) capacity.

## Cohort 3: live execution DAG and control-plane observability UIs

This cohort collapses large graphs, computes critical paths and measures
live capacity, all for runs, jobs and workflows. "Done" means a run reached
a terminal state, which says nothing about whether anyone accepted the work,
and a gate is a step inside one run.

| Product | Verdict | Reason |
| --- | --- | --- |
| Dagster | kept | Collapsed asset groups, a timeline with counts per group, and one derived health per asset. |
| Argo Workflows | kept, no image | Collapses wide fan-outs and has typed suspend gates. No capacity UI. |
| Buildkite | kept | Groups collapsed by default and expanded on failure or input; queue metrics split waiting work by cause. |
| Temporal Web UI | kept | Status counts, hidden child workflows, and compact event groups. |
| Datadog CI Visibility | kept | The only critical-path highlight, plus a ranking across runs. |
| Apache Airflow 3 | added | Approval tasks with a cross-Dag list, and a slot bar on the Home page. |
| Prefect | pruned | Its gates and pools repeat Airflow's and Argo's. |
| GitHub Actions usage metrics | pruned | Historical usage only, with no live view. |
| Kubernetes Dashboard | pruned | Archived, and it shows cluster resources with no notion of work items. |

### Dagster

An asset-centric data orchestrator, open source with a hosted tier
(https://docs.dagster.io/guides/operate/webserver).

- (a): asset groups collapse to single graph nodes with aggregated edges.
  The timeline groups runs under each code location, and the group header
  keeps success and failure counts.
- (b): each asset's health is the most elevated of its parts, and a failure
  with a retry pending reports Warning, where a final failure reports
  Degraded (https://docs.dagster.io/guides/observe/asset-health-status). Concurrency
  pools cap work, but the docs show no live occupancy and no critical path.
- Steal: collapse an epic or track to one node; group headers that keep
  their counts; a separate state for "failed, retry pending".
- Avoid: collapsed nodes with no status or count.
- Anchor: reserve for (a).

### Argo Workflows

A Kubernetes workflow engine with a web UI in the same repo
(https://github.com/argoproj/argo-workflows).

- (a): a node with more than three children renders as the first child, a
  node labeled "N hidden nodes", and the last child
  (`ui/src/workflows/components/workflow-dag/workflow-dag.tsx`).
- (b): suspend nodes pause for a person to approve or fill in typed
  parameters (https://argo-workflows.readthedocs.io/en/latest/intermediate-inputs/).
  Parallelism and semaphores live in configuration, with no UI.
- Steal: first, "N hidden", last for a wide fan-out; a gate that carries a
  typed question.
- Avoid: gates that can be found only by opening each run.
- Anchor: neither. No clean image.

### Buildkite

A CI platform with agents organized into clusters and queues
(https://buildkite.com/docs/pipelines/build-page).

- (a): canvas groups are collapsed by default and expand on their own when
  they hold a failure or a step waiting for input. Healthy steps fade
  (https://buildkite.com/resources/changelog/342-collapsed-group-steps-on-the-build-canvas/).
  Follow mode pans to active steps.
- (b): queue metrics refresh every 15 seconds and show agents in use, idle,
  paused and draining beside jobs on agents, jobs "Waiting on user input",
  jobs "Waiting on dependency" and jobs that need an agent
  (https://buildkite.com/docs/pipelines/insights/queue-metrics). Buildkite
  computes no critical path and does not attribute slots to pipelines.
- Steal: collapse by default and expand on attention; split work that
  cannot run into waiting on a person, a dependency or a slot.
- Avoid: a full canvas as the default for very large graphs.
- Anchor: primary for (a) clutter control and for (b) capacity.

### Temporal Web UI

The web UI for Temporal durable execution
(https://docs.temporal.io/web-ui).

- (a): the list can hide child workflows and give each row a child count;
  compact event view folds identical siblings into one counted line.
- (b): status count chips per query. A workflow waiting on a person's signal
  shows as Running.
- Steal: hide children with a child count; count chips that filter.
- Avoid: a wait on a person that looks like running work.
- Anchor: neither.

### Datadog CI Visibility

Datadog's CI pipeline traces, with a critical-path mode
(https://docs.datadoghq.com/continuous_integration/guides/identify_highest_impact_jobs_with_critical_path/).

- (b): a checkbox highlights "the longest path through the trace in terms of
  execution time" and greys the rest. A dashboard template ranks jobs across
  runs by exclusive time on the critical path and by the share of runs in
  which each job is on it.
- Steal: a critical-path toggle on the existing graph; a ranking of
  blockers by how often they hold up the whole and by how long.
- Avoid: one color channel for both category and path.
- Anchor: primary for (b) bottlenecks.

### Apache Airflow 3, added

An open-source workflow orchestrator with a React UI in version 3
(https://airflow.apache.org/docs/apache-airflow/stable/ui.html).

- (a): task groups collapse and expand, and a group's grid cell rolls up
  every task in it.
- (b): approval and input tasks wait in place, show their question in a
  "Required Action" tab, and are listed across all Dags on a Required
  Actions page (https://airflow.apache.org/docs/apache-airflow/stable/tutorial/hitl.html).
  The Home page has a pool slot bar beside run and task rollups.
- Steal: a gate shown with its question beside the work it holds; a slot
  bar on the landing view.
- Avoid: one "deferred" state for both human waits and machine triggers;
  windowed percentages as progress.
- Anchor: (b) gates in context.

## Why no single product combines both

- **Cohort 2 has no live execution.** People post health on a schedule,
  agent states sit on single items and never roll up to the epic or
  initiative row, and capacity means planned hours.
- **Cohort 3 has no work items.** Its unit is an execution with no issue,
  PR, epic or milestone behind it, its gates are steps inside one run, and
  it computes the critical path one run at a time.
- **Cohort 1 stops one level above the session.** It shows live agents,
  their gates and one goal above them, with no portfolio of goals, no
  dependency view and no capacity per goal.
- **Nobody ranks blockers across work items.** Linear, Jira and Plane draw
  dependencies and Datadog ranks critical-path jobs inside CI, but no
  product ranks a gate or blocker by how many issues it holds across repos.
- **Nobody counts slots per initiative.** Buildkite and Airflow count live
  slots per queue or pool and Jira and Asana allocate planned hours per lane,
  but no product splits concurrent agent slots by initiative.

## Steal and avoid matrix

### (a) Organizing individual active items for low cognitive load

| Pattern | Verdict | Seen in | For the board |
| --- | --- | --- | --- |
| Group by what the item waits on, attention group first, a count on every group including zero | steal | `github-copilot-app-project-overview.webp`, `conductor-sidebar-grouped-by-status.webp`, `vibe-kanban-workspace-sidebar-by-attention.webp`, earlier `claude-code-agent-view.webp` | Keep the state order inside each group, and keep empty groups with a zero so the operator can confirm nothing waits. |
| One row model under a group-by switch: state, repo, epic, track, run | steal | `paradev-workspaces-list-grouped-by-state.webp`, `dagster-overview-timeline.webp`, `devin-all-bots-list-grouped-by-bot.webp` | Issues in progress and PRs in progress regroup by repo, epic, track or run without changing the rows. |
| Children nested under their parent, with progress on the parent row | steal | `github-projects-hierarchy-view.webp`, `linear-initiatives-list.webp` | An epic ticket contains its sub-issue tickets, and a ticket contains its PR rows. |
| Collapsed by default, expanded only where something needs the operator | steal | `buildkite-canvas-groups-auto-expanded.webp` | Collapse healthy epics and runs. Open the ones holding a gate, a blocker or a failure. |
| The gate's own sentence as the row status | steal | `devin-all-bots-list-grouped-by-bot.webp`, `airflow-hitl-required-action.webp` | A waiting ticket shows the question it waits on in place of the word "waiting". |
| State counts kept in collapsed group headers | steal | `shortcut-roadmap-table.webp`, `dagster-overview-timeline.webp` | A collapsed epic still says "2 running, 1 waiting on you". |
| Hide children and show a child count | steal | `temporal-workflow-list-status-counts.webp` | A top-level mode that hides sub-issue tickets and worker rows behind a count. |
| Fade healthy and finished items | steal | `buildkite-canvas-groups-auto-expanded.webp`, `nimbalyst-session-kanban.webp` | Done and idle rows recede so running and waiting rows stand out. |
| A separate state for "failed, retry pending" | steal | `dagster-catalog-group-by-health.webp` | A worker fixing its own CI failure does not read as needing the operator. |
| Landing as a state between review and done | steal | Claude Code Projects docs | A PR waiting on the merge gate has its own state. |
| Machine, host or worktree as the top grouping | avoid | `orca-host-project-worktree-tree.webp` | Group by work. Machine is a detail. |
| Phases set by dragging cards | avoid | `nimbalyst-session-kanban.webp` | Derive state from the thread and the PR. |
| Chips in the title cell that truncate titles | avoid | `paradev-workspaces-list-grouped-by-state.webp`, `plane-initiatives-list.webp` | Fixed columns for PR, checks and age; the title keeps its width. |
| A large idle or done group expanded under the active ones | avoid | `paradev-workspaces-list-grouped-by-state.webp` | Idle and done groups start collapsed. |
| The status icon repeated inside its own status group | avoid | `conductor-sidebar-grouped-by-status.webp` | Inside a state group, spend the width on something else. |
| Agent prompt text as the item title | avoid | `vibe-kanban-workspace-sidebar-by-attention.webp` | Title is the issue or PR title. |

### (b) Meta-level progress, bottleneck and capacity visibility

| Pattern | Verdict | Seen in | For the board |
| --- | --- | --- | --- |
| One row per initiative: target, health word, done over total, child health tally, momentum glyph | steal | `linear-initiatives-list.webp`, `plane-initiatives-list.webp` | A row per repo, epic, track, run and milestone, with its rollup on the same line. |
| Progress split by state group, started work included | steal | `plane-initiative-overview.webp` | Flow runs already count done, running, ready, waiting, skipped and total. Draw those counts as one bar. |
| A per-initiative home led by what waits on the operator, with a count sentence | steal | `github-copilot-app-project-overview.webp`, `orca-bot-home-needs-you.webp` | Opening an epic or run shows its gates first, then running, ready and done work. |
| Parent status from its most active child | steal | Cursor Projects docs | An epic reads as running while any child runs, and as waiting on the operator while any child waits. |
| Health derived from run state and age, with a stale state after a grace period | steal | `dagster-catalog-group-by-health.webp`, Linear's "Update Missing" | Stalled means no progress for a set time, computed from the threads. |
| Done-only progress | avoid | `github-projects-hierarchy-view.webp`, `shortcut-roadmap-table.webp` | An epic with every PR in review must not read 0%. |
| Health as a field a person posts | avoid | Linear, Shortcut, GitHub status updates | The board derives health from thread state, and the operator can override it. |
| Windowed percentages as the progress signal | avoid | `airflow-home-dashboard.webp` | Show how much work remains in each initiative. |
| Rank blockers by how often and how long they hold up the whole | steal | `datadog-ci-critical-path-dashboard.webp` | Rank each gate and blocker by the issues it holds through blocked-by and PR-stack edges. |
| A critical-path toggle that greys everything off the path | steal | `datadog-ci-critical-path-trace.webp` | On the dependency graph, show the path behind the top blocker. |
| Dependency edges colored by whether they hold, with the failing edge marked | steal | `linear-timeline-project-dependencies.webp` | Linear's red marks a schedule violation between projects, a date check the board has no data for. The board's own signal is live, so it marks the blocked-by edge that holds an issue which would otherwise be ready to launch. |
| Waiting work split by cause: a person, a dependency, a slot | steal | `buildkite-queue-metrics.webp` | Three counts beside capacity: waiting on you, blocked by an issue, waiting for a ticket slot. |
| A callout that names the blocker, the chain behind it and the action that clears it | steal | `beads-critical-path-transcript.webp` | One computed sentence at the top of the meta view. |
| A gate shown in place, beside the work it holds | steal | `airflow-hitl-required-action.webp` | On the graph and in the epic home, a gate sits at the node it blocks. |
| Groups collapsed to one node with aggregated edges | steal | `dagster-asset-lineage-collapsed-groups.webp`, earlier `github-actions-workflow-graph.webp` | Semantic zoom on the graph: epic and track nodes first, issues on demand. |
| Collapsed nodes with no status or count | avoid | `dagster-asset-lineage-collapsed-groups.webp` | Every collapsed node carries its state counts. |
| Dependencies only between projects, only on a time axis | avoid | `linear-timeline-project-dependencies.webp` | Edges between issues, on the graph and in lists. |
| Gates found only by opening each run | avoid | Argo, Temporal | Every gate is in the decisions queue, and each initiative row counts its gates. |
| Supply beside demand, with a freshness stamp | steal | `buildkite-queue-metrics.webp` | Ticket slots in use and free beside work waiting for a slot, with "updated 15 s ago". |
| A persistent meter per account with its reset time | steal | `orca-host-project-worktree-tree.webp` | One meter per model-pool account, always visible. |
| A resource-by-initiative grid with used over cap | steal | `jira-plans-program-board.webp`, `asana-capacity-plan.webp` | Rows are model pools, columns are initiatives, cells are slots in use. |
| A slot bar on the landing view | steal | `airflow-home-dashboard.webp` | Open tickets against `maxTicketsTotal`, split by initiative. |
| Capacity as cost or planned hours only | avoid | `conductor-usage-by-workspace.webp`, `jira-plans-program-board.webp`, `asana-capacity-plan.webp` | The board's capacity is live concurrent slots. |
| One global capacity bar | avoid | `airflow-home-dashboard.webp` | Split the bar by initiative. |

## Blind-judging anchors for Phase 3

### How the anchors are used

[`../rubric.md`](../rubric.md) gives each judged criterion two or three
reference stills, which judges score alongside the candidates on any
criterion a still can show, and a candidate must reach the median of the
references' means. Phase 3 (#383) writes the new criteria and the judging
protocol, and the stills below are the ones it should cite. Three points
bear on how #383 uses them:

- Judges read stills, so a pattern that needs motion, such as Buildkite's
  expand-on-failure or a follow mode, needs a pair of stills taken before
  and after, as the earlier rounds did with t0 and t30 stills.
- Each primary and reserve anchor is one product's real screen, so judges
  can score it as a subject.
- A composite, defined below, is two or three stills that together show
  what no single product does. No product screen matches it, so #383 has to
  decide how judges use it and whether a reference median applies to its
  criterion.

### (a) Cognitive-load organization

| Anchor | Role | Why |
| --- | --- | --- |
| `github-projects-hierarchy-view.webp` | primary | Items that belong together sit together: an outer group, nested parents and children, and progress on every parent. |
| `paradev-workspaces-list-grouped-by-state.webp` | primary | A dense grouped list with counts, fixed columns and a group-by control. It also carries two flaws a judge can name: truncated titles and an expanded idle group. |
| `devin-all-bots-list-grouped-by-bot.webp` | primary | Every group visible in one list, and a waiting row says what it wants in its own words. |
| `buildkite-canvas-groups-auto-expanded.webp` | primary | Clutter control under load: healthy groups collapsed and faded, failing groups open. |
| `shortcut-roadmap-table.webp` | reserve | State counts in group headers. |
| `dagster-overview-timeline.webp` | reserve | Group headers that keep counts, and a group-by control. |
| earlier `claude-code-agent-view.webp` | reserve | Groups by what the session waits on, with the question as row text. |

### (b) Meta-level visibility

| Sub-question | Anchor | Role |
| --- | --- | --- |
| Which initiatives advance or stall, and what each has finished | `linear-initiatives-list.webp` | primary |
| | `plane-initiative-overview.webp` | primary, for progress by state group |
| One initiative's live state and gates | `github-copilot-app-project-overview.webp` | primary |
| | `orca-bot-home-needs-you.webp` | reserve |
| Which blocker holds up the most work | `datadog-ci-critical-path-dashboard.webp` | primary |
| | `datadog-ci-critical-path-trace.webp` | primary, for the path on the graph |
| | `linear-timeline-project-dependencies.webp` | reserve |
| Where capacity goes | `buildkite-queue-metrics.webp` | primary |
| | `jira-plans-program-board.webp` | primary |
| | `asana-capacity-plan.webp` | reserve |
| A gate beside the work it holds | `airflow-hitl-required-action.webp` | primary |

### Composite anchors

No single product combines agent control with portfolio rollups, so four
criteria need a composite.

| Composite | Stills | What each contributes | Why no single still works |
| --- | --- | --- | --- |
| Portfolio of initiatives with live agent state | `linear-initiatives-list.webp` and `github-copilot-app-project-overview.webp` | Linear gives the rows and rollups across initiatives. Copilot gives the live groups and gates inside one. | Linear has no live state. Copilot covers one initiative. |
| The blocker that holds the most work, across work items | `datadog-ci-critical-path-dashboard.webp`, `linear-timeline-project-dependencies.webp` and `beads-critical-path-transcript.webp` | Datadog ranks by impact. Linear draws schedule dependencies between projects and marks the violated one. Beads names the blocker, the chain and the unblocking action. | Datadog ranks CI jobs only, Linear links projects by date and does not rank, and Beads is an agent's prose. |
| Capacity spread across initiatives | `buildkite-queue-metrics.webp` and `jira-plans-program-board.webp` | Buildkite shows live supply and demand by cause. Jira shows used over cap per lane. | Buildkite does not split by initiative, and Jira shows planned hours. |
| Zoom from portfolio to item | `linear-initiatives-list.webp`, `github-projects-hierarchy-view.webp` and `dagster-asset-lineage-collapsed-groups.webp` | Portfolio rows, then an epic opened to its tasks, then a graph collapsed to groups. | Zoom is a sequence, and no product shows all three levels on one screen. |

### Counterexamples for the low end

Each of these stills shows a failure a judge can point to, so it shows what
the low end of the matching criterion looks like. The baseline itself is the v0.18.0 board,
which Phase 2 (#382) captures under the multi-initiative fixture.

- `dagster-asset-lineage-collapsed-groups.webp`: collapsed nodes that say
  nothing about their state.
- `temporal-workflow-list-status-counts.webp`: work waiting on a person
  reads as Running.
- `airflow-home-dashboard.webp`: progress as percentages of recent runs.
- `conductor-usage-by-workspace.webp`: capacity as spend only.
- `vibe-kanban-workspace-sidebar-by-attention.webp`: group headers with no
  counts.

## Open questions for Phase 3

- How judges use a composite, and whether a reference median applies to
  its criterion.
- Whether motion patterns (expand on attention, follow mode) are judged from
  paired stills or from recordings.
- How often to recapture. At least four of the cohort 1 products changed
  name, owner or shape in 2026.
