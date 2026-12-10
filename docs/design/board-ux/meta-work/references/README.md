# Meta-work reference UIs

Thirty screenshots of products that organize many pieces of concurrent work,
or show progress, bottlenecks and capacity above the single item. They back
the cohort analysis in [`../cohorts.md`](../cohorts.md) for issue #381, and
the Phase 3 rubric and blind judging in #383 will cite them by file name.

The [earlier reference set](../../references/README.md) from #28 covers flat
queues, pinned composers and alert lists, so this set leaves those views out,
and `cohorts.md` cites an earlier still from `../../references/` where it
also fits.

## How they were collected

Three research agents each took one cohort lens on 2026-11-29, and the lead
checked every image by eye against its description and confirmed that its
source page carries it. Every image is a screenshot the vendor published on
its own product page, docs or changelog, or an image committed to the
product's own open-source repository. Nothing was captured while signed in,
and no live capture was needed.

Privacy rules follow the earlier set. An image that showed real people's
names, handles or portrait photos was either left out or edited, with grey
or dark bars over each name, handle and photo, and crops that remove a
signed-in user's name or a decorative marketing frame. Vendor-staged demo
data and avatars of 24 px or less stay, since they identify nobody, and the
"Edited" line on each entry says exactly what changed.

Each entry records its source page and image URL. The images stay their
owners' property. Eight images taken from an open-source repository carry
that repository's license, named in the entry, and
[`LICENSES/`](LICENSES/README.md) holds the license texts and copyright
notices those licenses require. The rest are kept here under fair use, for
design commentary, with attribution to the vendor named in the entry. None
of them is covered by this repository's Apache 2.0 license.

The stills cannot show motion, live arrival or keyboard behavior, so an
entry that describes behavior the image does not show names its doc source.
Product facts in the entries were checked against vendor docs on the capture
date, and since these products change every few weeks, each fact holds for
2026-11-29.

## How to reproduce

1. Download the image URL in the entry. For the animated Shortcut AVIF,
   take the last of its 117 frames.
2. Apply the edits below to the downloaded image, bars first and then the
   crop. Coordinates are left, top, right, bottom, measured on the image
   scaled to 1600 px wide, so for a wider original multiply each one by the
   original width divided by 1600. For an original 1600 px wide or less,
   they are its own pixels.
3. If the result is wider than 1600 px, resize it to 1600 px wide with
   Lanczos resampling.
4. Save as WebP at quality 78. The folder weighs about 1.5 MB.

The saved sizes this gives are 645 x 1077 for the Copilot pane, 1600 x 853
for GitHub Projects, 1449 x 1243 for Paradev, 1600 x 864 for the Buildkite
canvas and 1600 x 790 for the Dagster lineage.

| File | Edit |
| --- | --- |
| `github-copilot-app-project-overview.webp` | Crop to 948, 100, 1378, 818: the Overview pane only. The rest of the window shows a staff member's name and photo. |
| `github-projects-hierarchy-view.webp` | Bar over the Assignees cells at 731, 309, 896, 723, which held GitHub handles and photo avatars. Then crop to the window at 222, 112, 1378, 728. |
| `asana-capacity-plan.webp` | Bars over both portrait photos and full names, at 456, 494, 650, 525 and 456, 494, 508, 548, and the same 192 px lower. |
| `paradev-workspaces-list-grouped-by-state.webp` | Bars over two branch names that start with personal GitHub handles, at 794, 616, 1018, 642 and 794, 706, 1018, 732. Then crop to the card at 274, 38, 1328, 942. |
| `plane-initiative-overview.webp` | Bars over the two person names in the Properties panel, at 1346, 404, 1462, 428 and 1346, 536, 1440, 560. |
| `dagster-asset-lineage-collapsed-groups.webp` | Crop to 0, 0, 1600, 790, which removes the signed-in user's first name in the sidebar footer. |
| `buildkite-canvas-groups-auto-expanded.webp` | Crop to the window at 110, 110, 1490, 855, which removes the gradient frame. |
| `linear-initiatives-list.webp` | Crop to 100, 110, 1244, 960, which removes the empty frame. |
| `shortcut-roadmap-table.webp` | Last frame of the animation. Mid-grey bars over five face-photo avatars, at 944, 232, 965, 253; 607, 426, 645, 448; 944, 460, 965, 481; 944, 496, 965, 518; and 616, 530, 637, 551. |

## Index

| File | Cohort | Product and view | Source page | Basis |
| --- | --- | --- | --- | --- |
| [conductor-sidebar-grouped-by-status.webp](conductor-sidebar-grouped-by-status.webp) | 1 | Conductor, workspace sidebar grouped by status | https://www.conductor.build/changelog/0.35.0-workspace-status | vendor image, fair use |
| [conductor-usage-by-workspace.webp](conductor-usage-by-workspace.webp) | 1 | Conductor, Usage page with cost per workspace | https://www.conductor.build/changelog/0.98.0-see-where-your-usage-goes | vendor image, fair use |
| [vibe-kanban-workspace-sidebar-by-attention.webp](vibe-kanban-workspace-sidebar-by-attention.webp) | 1 | Vibe Kanban, workspace sidebar with Needs Attention first | https://vibekanban.com/docs/workspaces/interface | vendor image, fair use |
| [paradev-workspaces-list-grouped-by-state.webp](paradev-workspaces-list-grouped-by-state.webp) | 1 | Paradev, formerly Superset, Workspaces list grouped by state | https://paradev.com/changelog | vendor image, fair use |
| [nimbalyst-session-kanban.webp](nimbalyst-session-kanban.webp) | 1 | Nimbalyst, session kanban beside a session list grouped by worktree | https://nimbalyst.com/kanban-for-claude-code/ | vendor image, fair use |
| [orca-host-project-worktree-tree.webp](orca-host-project-worktree-tree.webp) | 1 | Orca, host, project and worktree tree, coordinator and workers, usage strip | https://github.com/stablyai/orca | MIT, image in repo |
| [orca-bot-home-needs-you.webp](orca-bot-home-needs-you.webp) | 1 | Orca, a bot's Home with Needs you, In progress, Planned, Closed | https://orca.dev/docs/bots | vendor image, fair use |
| [beads-critical-path-transcript.webp](beads-critical-path-transcript.webp) | 1 | Beads, an agent's "Critical Path Forward" written in a terminal | https://github.com/gastownhall/beads | MIT, image in repo |
| [devin-all-bots-list-grouped-by-bot.webp](devin-all-bots-list-grouped-by-bot.webp) | 1 | Devin, All Bots list grouped by bot | https://docs.devin.ai/work-with-devin/bots/all-bots | vendor image, fair use |
| [claude-code-projects-start-threads.webp](claude-code-projects-start-threads.webp) | 1 | Claude Code Projects, "Start new threads" proposal card | https://claude.com/blog/projects-redesigned | vendor image, fair use |
| [github-copilot-app-project-overview.webp](github-copilot-app-project-overview.webp) | 1 | GitHub Copilot app, project Overview pane | https://github.blog/changelog/2026-10-28-github-copilot-app-universe-releases/ | vendor image, fair use |
| [linear-initiatives-list.webp](linear-initiatives-list.webp) | 2 | Linear, Initiatives list with nested initiatives and health | https://linear.app/docs/initiatives | vendor image, fair use |
| [linear-timeline-project-dependencies.webp](linear-timeline-project-dependencies.webp) | 2 | Linear, Timeline with violated and satisfied project dependencies | https://linear.app/docs/project-dependencies | vendor image, fair use |
| [github-projects-hierarchy-view.webp](github-projects-hierarchy-view.webp) | 2 | GitHub Projects, hierarchy view grouped by team | https://github.blog/changelog/2026-03-19-hierarchy-view-in-github-projects-is-now-generally-available/ | vendor image, fair use |
| [jira-plans-program-board.webp](jira-plans-program-board.webp) | 2 | Jira Plans, Program board with team capacity per iteration | https://support.atlassian.com/jira-software-cloud/docs/plan-your-next-quarter-using-a-program-board/ | vendor image, fair use |
| [shortcut-roadmap-table.webp](shortcut-roadmap-table.webp) | 2 | Shortcut, Roadmap table grouped by team, with health updates | https://www.shortcut.com/help/views/roadmap-overview | vendor image, fair use |
| [plane-initiatives-list.webp](plane-initiatives-list.webp) | 2 | Plane, Initiatives list with child health counts | https://docs.plane.so/core-concepts/projects/initiatives | vendor image, fair use |
| [plane-initiative-overview.webp](plane-initiative-overview.webp) | 2 | Plane, Initiative overview with progress by state group | https://docs.plane.so/core-concepts/projects/initiatives | vendor image, fair use |
| [plane-agent-sessions.webp](plane-agent-sessions.webp) | 2 | Plane, an agent's Sessions tab | https://docs.plane.so/ai/agents/agent-sessions | vendor image, fair use |
| [asana-capacity-plan.webp](asana-capacity-plan.webp) | 2 | Asana, Capacity plan by person and project | https://asana.com/features/resource-management/capacity-planning | vendor image, fair use |
| [dagster-overview-timeline.webp](dagster-overview-timeline.webp) | 3 | Dagster, Overview timeline grouped by code location | https://docs.dagster.io/guides/operate/webserver | Apache-2.0, image in repo |
| [dagster-asset-lineage-collapsed-groups.webp](dagster-asset-lineage-collapsed-groups.webp) | 3 | Dagster+, Global Asset Lineage with every group collapsed | https://docs.dagster.io/guides/operate/webserver | Apache-2.0, image in repo |
| [dagster-catalog-group-by-health.webp](dagster-catalog-group-by-health.webp) | 3 | Dagster+, Catalog selection grouped by health | https://docs.dagster.io/guides/observe/asset-health-status | Apache-2.0, image in repo |
| [airflow-home-dashboard.webp](airflow-home-dashboard.webp) | 3 | Apache Airflow 3, Home with state rollups and the pool slot bar | https://airflow.apache.org/docs/apache-airflow/stable/ui.html | Apache-2.0, image in repo |
| [airflow-hitl-required-action.webp](airflow-hitl-required-action.webp) | 3 | Apache Airflow 3, approval task waiting on a person, in the graph | https://airflow.apache.org/docs/apache-airflow/stable/tutorial/hitl.html | Apache-2.0, image in repo |
| [temporal-workflow-list-status-counts.webp](temporal-workflow-list-status-counts.webp) | 3 | Temporal Web UI, workflow list with status counts and child workflows hidden | https://temporal.io/blog/the-dark-magic-of-workflow-exploration | vendor image, fair use |
| [buildkite-canvas-groups-auto-expanded.webp](buildkite-canvas-groups-auto-expanded.webp) | 3 | Buildkite, build canvas with failing groups expanded | https://buildkite.com/resources/changelog/342-collapsed-group-steps-on-the-build-canvas/ | vendor image, fair use |
| [buildkite-queue-metrics.webp](buildkite-queue-metrics.webp) | 3 | Buildkite, cluster queue with live agent and job counts | https://buildkite.com/docs/pipelines/insights/queue-metrics | MIT, image in repo |
| [datadog-ci-critical-path-trace.webp](datadog-ci-critical-path-trace.webp) | 3 | Datadog CI Visibility, pipeline flame graph with the critical path on | https://docs.datadoghq.com/continuous_integration/guides/identify_highest_impact_jobs_with_critical_path/ | vendor image, fair use |
| [datadog-ci-critical-path-dashboard.webp](datadog-ci-critical-path-dashboard.webp) | 3 | Datadog, "CI Visibility - Critical Path" dashboard ranking jobs across runs | https://docs.datadoghq.com/continuous_integration/guides/identify_highest_impact_jobs_with_critical_path/ | vendor image, fair use |

`cohorts.md` defines the three cohorts: multi-agent coding orchestrators
and agent control planes, engineering work and portfolio trackers, and live
execution DAG and control-plane observability UIs. Each entry's
observations follow the two design questions from #380, so grouping and
density bear on question (a), organizing individual active items for low
cognitive load, and progress, bottlenecks, capacity and gates bear on
question (b), the meta-level view.

## Cohort 1: multi-agent coding orchestrators

These products are good at grouping running sessions by state and weak above
the single task, and no image in this group lines several initiatives up
with their progress, a critical path, or the blocker that holds the most
work.

### conductor-sidebar-grouped-by-status.webp

![Conductor, workspace sidebar grouped by status](conductor-sidebar-grouped-by-status.webp)

- Product / view: Conductor, the workspace History sidebar grouped by status, release 0.35.0
- Source page: https://www.conductor.build/changelog/0.35.0-workspace-status
- Image URL: https://conductor-marketing.t3.tigrisfiles.io/uploads/1770849671156-image.png
- Captured: 2026-11-29
- Basis: vendor-published changelog image, fair use for design commentary, attribution to Conductor
- Shows: a dark floating panel "History" with an "All repos" filter and five status groups, each with a count: Done 1, In review 1, In progress 1, Backlog 2, Canceled 0. Each row has a repo tile, a status icon, a title and a diff-size chip such as "+4199 -10475".
- Observations:
  - Grouping and hierarchy: one level of status groups. The repo appears only as a letter tile on each row.
  - Progress and rollups: a count on every group header, including the empty one.
  - Bottleneck, capacity and gates: none visible. Later releases mark plan, question and permission waits with separate icons (changelog 0.101.1).
  - Density and status signaling: about 30 px rows. Status is an icon shape and color, and the diff chip stands in for work size.
  - Steal this: a count on every group, zero included; a repo mark on every row so mixed-repo lists stay readable.
  - Avoid: repeating the status icon on each row inside its own status group.

### conductor-usage-by-workspace.webp

![Conductor, Usage page with cost per workspace](conductor-usage-by-workspace.webp)

- Product / view: Conductor, Usage page, release 0.98.0
- Source page: https://www.conductor.build/changelog/0.98.0-see-where-your-usage-goes
- Image URL: https://www.conductor.build/changelog/usage-0.98.0.png?dpl=dpl_FJ4vt26WWQB1nxXtX1Qeto7Ta5zP
- Captured: 2026-11-29
- Basis: vendor-published changelog image, fair use for design commentary, attribution to Conductor
- Shows: a 7D / 30D / 90D toggle, three tiles (CHATS 321, EST. COST $1,582, TOKENS 1.2B, each with a change percent), a daily bar chart stacked by model with a model legend, and a WORKSPACES table ranked by cost, from $925 down to $52.91, each row with a proportional bar.
- Observations:
  - Grouping and hierarchy: by model in the legend and by workspace in the table. Nothing above the workspace.
  - Capacity: spend and tokens over a window. It does not show slots, limits or headroom.
  - Steal this: a ranked table with an in-row proportional bar. With initiatives as rows, it answers "where is agent capacity going".
  - Avoid: cost as the only capacity measure. The board's question is slots and pool headroom.

### vibe-kanban-workspace-sidebar-by-attention.webp

![Vibe Kanban, workspace sidebar with Needs Attention first](vibe-kanban-workspace-sidebar-by-attention.webp)

- Product / view: Vibe Kanban, workspace sidebar in its accordion layout
- Source page: https://vibekanban.com/docs/workspaces/interface
- Image URL: https://mintcdn.com/vibekanban/QA35mU65cg2kMRzj/images/workspaces-sidebar-accordion.png?fit=max&auto=format&n=QA35mU65cg2kMRzj&q=85&s=1e4fc551ae42439497a74ae2557a2cfd
- Captured: 2026-11-29
- Basis: vendor-published docs image, fair use for design commentary, attribution to Vibe Kanban. The app is Apache-2.0 and community maintained since its company shut down in April 2026 (https://www.vibekanban.com/blog/shutdown).
- Shows: a narrow sidebar "Workspaces" with search and three collapsible sections: Needs Attention, which reads "No workspaces"; Idle, with five rows of prompt-text titles, ages and diff counts; Running, cut off at the bottom.
- Observations:
  - Grouping and hierarchy: state groups with the attention group first. No project or issue level.
  - Human gates: Needs Attention holds pending approvals, per the docs.
  - Steal this: the attention group pinned first, with an explicit empty state that confirms nothing waits.
  - Avoid: group headers without counts; the agent prompt used as the item title.

### paradev-workspaces-list-grouped-by-state.webp

![Paradev, Workspaces list grouped by state](paradev-workspaces-list-grouped-by-state.webp)

- Product / view: Paradev, formerly Superset, Workspaces page in list layout grouped by state
- Source page: https://paradev.com/changelog, entry of 2026-08-16
- Image URL: https://paradev.com/changelog/2026-08-16-workspaces-triage.png
- Edited: bars over two branch names that began with personal GitHub handles; cropped to the card.
- Captured: 2026-11-29
- Basis: vendor-published changelog image, fair use for design commentary, attribution to Paradev. The app is MIT (https://github.com/ParadevAI/Paradev).
- Shows: a filter toolbar (search, All projects, PR state, Agent, This device, Archived: past week, Last activity, list or board toggle) over one table with collapsible groups WORKING 2, NEEDS REVIEW 9 and IDLE 44. Rows carry a status dot, title, PR chip with a check result, agent icon, diff stat, branch, project and age.
- Observations:
  - Grouping and hierarchy: state groups. Project is a column and a filter, and the changelog adds group by project, host or creator over the same rows.
  - Progress and rollups: a count per group and a CI result on each PR chip.
  - Density and status signaling: about 56 px rows with fixed columns.
  - Steal this: one row model under a group-by switch, so the operator can regroup by state or by project without losing the list; list and board views that keep the same groups.
  - Avoid: titles cut to one or two words because the PR chip shares the title cell; the Idle 44 group expanded under the active ones.

### nimbalyst-session-kanban.webp

![Nimbalyst, session kanban beside a session list grouped by worktree](nimbalyst-session-kanban.webp)

- Product / view: Nimbalyst, Session Kanban with the agent sessions list
- Source page: https://nimbalyst.com/kanban-for-claude-code/
- Image URL: https://nimbalyst.com/_astro/feature-session-kanban.CPa-_1cP_Z1PEj87.webp
- Captured: 2026-11-29
- Basis: vendor-published product image, fair use for design commentary, attribution to Nimbalyst. The app is MIT.
- Shows: a rail with two usage gauges, a session list grouped by day and by worktree ("feature/db-migration-v2, 2 sessions"), and a board with a collapsed INBOX 6 column, then BACKLOG 4, PLANNING 5, IMPLEMENTING 4, VALIDATING 2 and a faded COMPLETE column.
- Observations:
  - Grouping and hierarchy: day, then worktree group with a session count, then session.
  - Capacity: two unlabeled gauges in the rail; the repo source shows they are provider usage meters.
  - Human gates: not visible in a still. The attention list is a separate popover, per the docs.
  - Steal this: a collapsed Inbox column that keeps unsorted work visible but thin; worktree groups that state "n sessions".
  - Avoid: phases set by dragging cards. Nothing on a card says whether its agent is running or waiting.

### orca-host-project-worktree-tree.webp

![Orca, host, project and worktree tree, coordinator and workers, usage strip](orca-host-project-worktree-tree.webp)

- Product / view: Orca desktop app, README hero image
- Source page: https://github.com/stablyai/orca
- Image URL: https://raw.githubusercontent.com/stablyai/orca/main/docs/assets/readme-hero.jpg
- Captured: 2026-11-29
- Basis: MIT, image in the stablyai/orca repo. Staged "acme" data.
- Shows: a sidebar tree of hosts, then projects, then worktrees, then sessions with model name and age; a coordinator chat with "Started worker" and "Update from worker" cards ending in "Both workers are done ... Want me to open the PR?"; two worker panes; a phone mockup; and a bottom status bar with one usage meter per provider, each with percent used and time to reset.
- Observations:
  - Grouping and hierarchy: host, project, worktree, session. Workers sit under the worktree they serve.
  - Capacity: the status bar meters, always visible. The docs add a warning chip past 80 percent (https://orca.dev/docs/agents/usage-tracking).
  - Human gates: the coordinator's question in chat. No gate list in this still.
  - Steal this: a persistent capacity strip with one meter per account and a reset time, which maps to the board's model pools.
  - Avoid: host as the top grouping when the operator thinks in tickets; four levels of nesting before the session.

### orca-bot-home-needs-you.webp

![Orca, a bot's Home](orca-bot-home-needs-you.webp)

- Product / view: Orca, a bot's Home pane beside its chat
- Source page: https://orca.dev/docs/bots
- Image URL: https://orca.dev/docs/bots/needs-you.webp
- Captured: 2026-11-29
- Basis: vendor-published docs image, fair use for design commentary, attribution to Orca. The vendor caption says it shows demo data.
- Shows: the header "Scout, 1 needs you · 2 working", then collapsible sections Needs you (one issue with an orange dot), In progress (three issues with ages), Planned (two), Closed (two and "Show 12 more") and Automations (two triggers).
- Observations:
  - Grouping and hierarchy: one owner, then its items by state.
  - Progress and rollups: the header sentence with counts; Closed truncated with a "Show 12 more" link.
  - Human gates: Needs you first, with an attention dot. The docs add a Waiting state with a reason for items held on CI, review or deploy.
  - Steal this: a per-initiative home in the order Needs you, In progress, Planned, Closed, with a one-line count summary in its header.
  - Avoid: a home per owner with no screen that lines several owners up.

### beads-critical-path-transcript.webp

![Beads, an agent's critical path written in a terminal](beads-critical-path-transcript.webp)

- Product / view: Beads, an agent's terminal output after creating dependent issues
- Source page: https://github.com/gastownhall/beads, file `.github/images/agent-using-beads.jpg`
- Image URL: https://raw.githubusercontent.com/gastownhall/beads/main/.github/images/agent-using-beads.jpg
- Captured: 2026-11-29
- Basis: MIT, image in the gastownhall/beads repo
- Shows: white monospace text on blue. "Created Issues" lists vc-231 and what it depends on. "Critical Path Forward" says "vc-172 is now BLOCKING" and draws the chain vc-172, vc-231, vc-221 with down arrows. "Next Steps" offers three numbered choices.
- Observations:
  - This is not a UI. It is kept because it is the only image in cohort 1 that names a blocker, the chain behind it and the action that clears it.
  - Bottlenecks and dependencies: explicit, in prose. Beads computes ready work with `bd ready` from its dependency graph (README), but no view draws it.
  - Steal this: the sentence shape of a critical-path callout: the blocker, why it blocks, the chain behind it and the one action that unblocks it.
  - Avoid: leaving the callout in an agent's prose. The board should compute it and keep it current.

### devin-all-bots-list-grouped-by-bot.webp

![Devin, All Bots list grouped by bot](devin-all-bots-list-grouped-by-bot.webp)

- Product / view: Devin, All Bots page, List view grouped by bot
- Source page: https://docs.devin.ai/work-with-devin/bots/all-bots
- Image URL: https://mintcdn.com/cognitionai/pZxfiqBHMPm4VdvO/images/bots/all-bots-list.png?fit=max&auto=format&n=pZxfiqBHMPm4VdvO&q=85&s=b414d3ad0da79931b462e7a03b17ad00
- Captured: 2026-11-29
- Basis: vendor-published docs image, fair use for design commentary, attribution to Cognition. Staged data with robot avatars.
- Shows: a sidebar of five bots and one list with grey group headers (Release Captain 4, Oncall Triage 3, Docs Keeper 3, PR Reviewer 4, Dependency Bumper 2). Most rows show "Working" or an age. Three rows show the gate's own sentence in orange instead of a status: "Approve the release branch", "Pick which alert to fix first", "Answer a question on retries".
- Observations:
  - Grouping and hierarchy: owner, then sessions. The docs add group by status, a "Needs you first" sort, Fold all and a compact mode.
  - Progress and rollups: a count per group only.
  - Human gates: inline, as the question itself in the status column.
  - Density and status signaling: about 33 px rows; a spinner for working, orange text for a wait, grey ages.
  - Steal this: the gate's own sentence as the row status; one list grouped by owner with every group visible at once; "Needs you first" across groups.
  - Avoid: no per-group progress or oldest-wait age, so a group with a two-hour-old question looks like any other.

### claude-code-projects-start-threads.webp

![Claude Code Projects, Start new threads card](claude-code-projects-start-threads.webp)

- Product / view: Claude Code Projects, the coordinator's "Start new threads" card
- Source page: https://claude.com/blog/projects-redesigned
- Image URL: https://assets.claude.com/e51d818a287f89b01a7a308b5f01c3779ef7791c.png
- Captured: 2026-11-29
- Basis: vendor-published blog image, fair use for design commentary, attribution to Anthropic
- Shows: "A few things I could pick up now:" above a card with three proposed threads. Each has a title, a one-line reason written as a prerequisite ("Without a recorded baseline, no edit ... can be checked for regressions."), a Start button, and on one row a dismiss X. A "Start 3 threads" button closes the card.
- Observations:
  - Human gates: a launch gate with per-item start, per-item dismiss and a batch start that states its count.
  - Bottlenecks and dependencies: the reasons name prerequisites, but no edges are drawn.
  - Capacity: not visible in a still. The docs say a thread limit is a preference the coordinator may follow, with no hard cap (https://code.claude.com/docs/en/claude-projects).
  - Steal this: a launch tray for new issues with a one-line reason per item and a batch launch that states the count.
  - Avoid: the low density. At 8 to 15 items the card would need a compact row form.

### github-copilot-app-project-overview.webp

![GitHub Copilot app, project Overview pane](github-copilot-app-project-overview.webp)

- Product / view: GitHub Copilot app, the Overview pane of project "Atlas"
- Source page: https://github.blog/changelog/2026-10-28-github-copilot-app-universe-releases/
- Image URL: https://github.com/user-attachments/assets/37b3573f-d42f-439f-a136-9613293cf984
- Edited: cropped to the Overview pane. The full image shows a staff member's name and photo in the window's account row.
- Captured: 2026-11-29
- Basis: vendor-published GitHub blog image, fair use for design commentary, attribution to GitHub. It is not a GitHub Docs image, so CC BY 4.0 does not apply.
- Shows: the project title "Atlas" with a coordinator status line "Heads down for now. I'll check in when it's your turn.", then collapsible groups with counts: Needs input 0 ("Decisions, reviews, and permission requests"), Open 7 (each with a one-line status and a PR icon), Working 2 ("4/6 · Verifying offline in DevTools", "1/5 · Vendoring Leaflet and Plex fonts") and Done 0.
- Observations:
  - Grouping and hierarchy: one goal, then its sessions by state. Needs input comes first even when empty.
  - Progress and rollups: a count per group, and step progress "n/m" on working rows.
  - Human gates: Needs input holds decisions, reviews and permission requests (https://docs.github.com/en/copilot/how-tos/github-copilot-app/working-with-projects).
  - Bottleneck and capacity: none.
  - Steal this: a per-initiative overview that leads with what waits on the operator; a one-line status sentence for the whole initiative; "n/m" step progress on running rows.
  - Avoid: the pane covers one project. Nothing lines several projects up.

### Cross-cutting patterns: cohort 1

- Every product groups live sessions by what they wait on: needs you, working, in review, done. Most put the attention group first.
- Counts sit in group headers. Conductor and the Copilot app keep empty groups on screen with a count of zero.
- The best rows carry the gate's own words as the status (Devin), or a one-line status per item (Copilot app, Claude Code Projects).
- Grouping above the session is new and shallow: a project, bot or goal with its own home. Only Orca nests deeper, by host and project, and that order does not match how an operator thinks about tickets.
- Capacity appears as provider quota meters (Orca, Nimbalyst) and spend tables (Conductor). None shows how many slots are in use, or by which initiative.
- Dependencies and critical paths exist only as data or prose (Beads, Orca orchestration, Vibe Kanban issue relations). No product in this cohort draws them.

### Could not get: cohort 1

- Gas Town dashboard, `gt feed` agent tree, convoy panel and problems view: no images in the repo or docs. Capturing them would mean running the tool.
- Orca orchestration panel with its task graph: the docs say the panel is "temporarily unavailable" (https://orca.dev/docs/cli/orchestration). Only CLI output exists.
- Cursor Projects task tracker, with parent tasks that take the status of their most active subtask: no screenshot in the docs or release notes (https://cursor.com/docs/release-notes/cloud-agents).
- Claude Code Projects Overview pane: the docs carry only a diagram, and the blog's animation starts on a blank frame.
- Paradev board view and Tasks list, Vibe Kanban board and sub-issue images, Conductor 0.44.0 hover card, Emdash README image: each shows personal handles, first names or a face photo on most rows. Left out.
- Devin All Bots Canvas: the published image has ghosted text from a captured transition and a photo avatar on the user card.
- OpenAI Codex: cloud tasks now run inside the ChatGPT apps, and the docs use illustrations. Pruned in `cohorts.md`.

## Cohort 2: engineering work and portfolio trackers

These products hold the hierarchy and the rollups, but their status comes
from fields and updates that people post, so it trails the work it
describes.

### linear-initiatives-list.webp

![Linear, Initiatives list with nested initiatives and health](linear-initiatives-list.webp)

- Product / view: Linear, Initiatives list, Active tab, with nested sub-initiatives
- Source page: https://linear.app/docs/initiatives
- Image URL: https://webassets.linear.app/images/ornj730p/production/5d7fe012f553e761f905a74ccef97a6faa2a7482-1344x960.png?q=95&auto=format&dpr=2
- Edited: cropped to the app card.
- Captured: 2026-11-29
- Basis: vendor-published docs image, fair use for design commentary, attribution to Linear (Linear Orbit, Inc.). Staged workspace "RideShare".
- Shows: columns Name, Target, Health, Projects, Active projects and Activity. "Core product" (On track, 23 / 102, active projects 28 green, 8 yellow, 4 grey) has children "Infra stability", "Autonomous systems" (At risk) and "Mobile apps", and "Autonomous systems" has two children, one Off track in red. Connector lines draw the tree. A second, faded group "APAC Expansion" sits below.
- Observations:
  - Grouping and hierarchy: three levels of initiatives in one indented tree.
  - Progress and rollups: done over total projects, and a tally of child project health by color, on one row. Per the docs, grey means no current update.
  - Bottlenecks and dependencies: not on this view. Project dependencies live on the timeline.
  - Density and status signaling: about 36 px rows; health as an icon and a word; a chevron stack in Activity as a momentum cue, or a dash when idle.
  - Steal this: one row per initiative carrying target, health word, done over total and a tally of child health; a momentum glyph that separates advancing from stalled.
  - Avoid: fading a live group so it reads as disabled.

### linear-timeline-project-dependencies.webp

![Linear, Timeline with project dependencies](linear-timeline-project-dependencies.webp)

- Product / view: Linear, Timeline with blocked and blocking projects
- Source page: https://linear.app/docs/project-dependencies
- Image URL: https://webassets.linear.app/images/ornj730p/production/09ba034e341bdc7d30000031f69b7d4760f58f01-1752x482.png?q=95&auto=format&dpr=2
- Captured: 2026-11-29
- Basis: vendor-published docs image, fair use for design commentary, attribution to Linear
- Shows: a list of "Blocking project", "Blocked project #1" and "Blocked project #2" beside a timeline. A dotted red connector with a stop marker runs from the end of the blocking project back to the start of blocked project #1, which starts too early. A dotted blue connector links blocked project #1 to #2.
- Observations:
  - Bottlenecks and dependencies: the docs say "Blue lines show dependencies that are satisfied. Red lines show violated dependencies". A filter finds projects with violated dependencies.
  - Steal this: color the dependency edge by whether it is violated, and mark the violating edge.
  - Avoid: dependency edges only between projects and only on a time axis. The board needs them between issues, in lists and on its graph.

### github-projects-hierarchy-view.webp

![GitHub Projects, hierarchy view grouped by team](github-projects-hierarchy-view.webp)

- Product / view: GitHub Projects, table view "Epics" with the hierarchy view on, grouped by team
- Source page: https://github.blog/changelog/2026-03-19-hierarchy-view-in-github-projects-is-now-generally-available/
- Image URL: https://github.blog/wp-content/uploads/2026/03/565147926-f41183e4-0876-4f4b-b745-c36145001cd0.jpeg
- Edited: bar over the Assignees column, which showed GitHub handles with photo avatars; cropped to the window.
- Captured: 2026-11-29
- Basis: vendor-published GitHub blog image, fair use for design commentary, attribution to GitHub. It is not a GitHub Docs image, so CC BY 4.0 does not apply.
- Shows: project "OctoArcade", filter `type:Epic` with 9 results, group header "Mobile team 3", and three epics. "Incorporate mobile ads #33" is expanded into features and tasks with disclosure chevrons and indentation. Parents show sub-issue progress as "2 / 7", a segmented bar and "28%", and a custom Trending column reads done, at risk or on track.
- Observations:
  - Grouping and hierarchy: team group, then epic, feature and task, each level with a colored type pill.
  - Progress and rollups: closed over total sub-issues on every parent. The group header shows only an item count.
  - Bottleneck and gates: not visible in a still. Blocked-by links and an `is:blocked` filter exist (https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/creating-issue-dependencies), and agent session states show on items (https://github.blog/changelog/2026-03-26-agent-activity-in-github-issues-and-projects).
  - Steal this: an outer group, nested expand and collapse inside it, and progress on every parent row; type pills that tell an epic from a leaf.
  - Avoid: progress that counts only closed children, so an epic with every PR in review reads 0%; health kept in a hand-set custom field.

### jira-plans-program-board.webp

![Jira Plans, Program board](jira-plans-program-board.webp)

- Product / view: Jira Plans, Program board, annotated by the vendor
- Source page: https://support.atlassian.com/jira-software-cloud/docs/plan-your-next-quarter-using-a-program-board/
- Image URL: https://images.ctfassets.net/zsv3d0ugroxu/5xLAtNnovRCdp9cSxdeIlN/4413dd77a0097119e31aa43ddc82b5b0/Program_Board_-_Annotated.png
- Captured: 2026-11-29
- Basis: vendor-published support image, fair use for design commentary, attribution to Atlassian. Fictional team names.
- Shows: a "Drag issues to schedule" drawer grouped by team, beside a grid of team swimlanes by six iteration columns. Cells read "0 / 400 hours (1 issue)" or "5 / 400 hours (1 issue)". Five purple callouts mark parts of the screen.
- Observations:
  - Capacity: the point of the view. Each cell shows used over capacity and an item count for one team in one iteration.
  - Bottleneck: cards carry link icons; dependency lines are not visible in this still.
  - Steal this: "used / cap (N items)" in a lane-by-window grid. For the board, lanes are model pools or initiatives and the window is now.
  - Avoid: a grid of future sprints for live supervision; vendor callouts and empty padding.

### shortcut-roadmap-table.webp

![Shortcut, Roadmap table grouped by team](shortcut-roadmap-table.webp)

- Product / view: Shortcut, Roadmap Table view grouped by team, last frame of the health-update animation
- Source page: https://www.shortcut.com/help/views/roadmap-overview
- Image URL: https://www.shortcut.com/help/assets/adjust-epic-health-roadmap.avif
- Edited: last frame of 117; mid-grey bars over five face-photo avatars in the Owners and Latest Health Update columns.
- Captured: 2026-11-29
- Basis: vendor-published help image, fair use for design commentary, attribution to Shortcut. Initials avatars remain.
- Shows: filters for Teams, Health and Epic States, then two team groups. Each group header states counts by state, such as "2 In Progress" and "1 Complete". Epic rows carry a health chip with a comment count, owners, state, a progress bar and the latest health update with its date, such as "Waiting on approvals and reviews, Tue, Mar 17".
- Observations:
  - Grouping and hierarchy: team, then epic. Collapsed groups keep their state counts.
  - Progress and rollups: a bar per epic. Several in-progress epics read 0%.
  - Human gates: the closest thing is a free-text health reason. It is not a gate object.
  - Steal this: state counts in each group header; the latest update and its date as a column; a status change that asks for a one-line reason.
  - Avoid: 0% bars on epics that are moving.

### plane-initiatives-list.webp

![Plane, Initiatives list](plane-initiatives-list.webp)

- Product / view: Plane, Initiatives list
- Source page: https://docs.plane.so/core-concepts/projects/initiatives
- Image URL: https://docs.plane.so/images/core-concepts/projects/initiatives/initiatives-list.webp
- Captured: 2026-11-29
- Basis: vendor-published docs image, fair use for design commentary, attribution to Plane. Plane's code is AGPL-3.0, but the docs site states no license for its images. Owners appear as initials only.
- Shows: "All Initiatives 5". Each row is a chain of chips: child health counts such as "3 On track" and "1 Off track", state, projects, work items, owner initials, a date range that turns red when overdue, and labels.
- Observations:
  - Progress and rollups: health as counts of the children's latest updates, such as "3 On track" beside "1 Off track". Plane initiatives cannot post their own updates, per the docs.
  - Steal this: child health shown as counts by color; an overdue date chip that turns red.
  - Avoid: chip chains long enough to truncate the title.

### plane-initiative-overview.webp

![Plane, Initiative overview with progress by state group](plane-initiative-overview.webp)

- Product / view: Plane, Initiative overview with progress and scope breakdown
- Source page: https://docs.plane.so/core-concepts/projects/initiatives
- Image URL: https://docs.plane.so/images/core-concepts/projects/initiatives/initiative-overview-and-properties.webp
- Edited: bars over the two person names in the Properties panel.
- Captured: 2026-11-29
- Basis: vendor-published docs image, fair use for design commentary, attribution to Plane. Demo workspace "Acme".
- Shows: initiative "Faster onboarding for new teams" with chips "3 On track" and "1 Off track" and a 47% ring. A Progress bar is split by state group with counts and shares: Backlog 17, 16%; Unstarted 22, 21%; Started 15, 14%; Completed 48, 46%; Cancelled 2, 2%. A Scope breakdown and a Properties panel follow.
- Observations:
  - Progress and rollups: a stacked bar by state group that counts each work item once. It shows started work, unlike a done-only bar.
  - Steal this: the state-group bar with counts under it, and a ring for the done share.
  - Avoid: nothing specific, since it is a detail page for one initiative.

### plane-agent-sessions.webp

![Plane, an agent's Sessions tab](plane-agent-sessions.webp)

- Product / view: Plane, an agent's Sessions tab
- Source page: https://docs.plane.so/ai/agents/agent-sessions
- Image URL: https://docs.plane.so/images/ai/agents/agent-sessions/agent-sessions-tab.webp
- Captured: 2026-11-29
- Basis: vendor-published docs image, fair use for design commentary, attribution to Plane
- Shows: six runs, newest first, each with a trigger icon, work item ID, title, status pill and timestamp. Four read Completed, one reads Needs Input in blue and one reads Failed in red.
- Observations:
  - Human gates: "Needs Input" is a run state. The docs say replying in the work item thread resumes the same session.
  - Grouping and hierarchy: flat and per agent.
  - Steal this: the run state names, including Needs Input and Stale; a compact run row.
  - Avoid: runs grouped by agent. The operator needs them grouped by initiative with Needs Input first.

### asana-capacity-plan.webp

![Asana, Capacity plan by person and project](asana-capacity-plan.webp)

- Product / view: Asana, Capacity plan, People tab, with the Reporting create menu
- Source page: https://asana.com/features/resource-management/capacity-planning
- Image URL: https://assets.asana.biz/transform/531e129b-04ec-4aec-8af0-3ae8cc3a87dd/WEB-PNG-features-capacity-planning-1-en_us?io=transform:fill,width:2560&format=webp
- Edited: bars over two portrait photos and full names; the job titles remain.
- Captured: 2026-11-29
- Basis: vendor-published marketing image, fair use for design commentary, attribution to Asana
- Shows: a timeline for March and April with a "Total hours" row (314h, 200h), then two people, each with project sub-rows carrying allocation bars in hours, such as "Data Warehouse Migration 80h" and "Metrics Consolidation 160h".
- Observations:
  - Capacity: allocation of each resource across projects over time, with a total row.
  - Steal this: a resource-by-initiative matrix with a total row. For the board, the resource is a model pool or account and the cells are slots in use.
  - Avoid: planned hours as capacity. The board's capacity is live slots.

### Cross-cutting patterns: cohort 2

- Hierarchy is a tree in one list: initiatives nest (Linear), epics nest features and tasks (GitHub Projects), and an outer group by team or owner wraps the tree.
- Each parent row carries its rollup on the same line: done over total, a progress bar, and child health as counts by color (Linear, Plane).
- Health is a word a person posts. Linear and Plane mark staleness when no update arrives in time.
- Dependencies are drawn on timelines and colored by whether they hold (Linear, and Plane per its docs). None ranks them by how much downstream work they block.
- Capacity is planned hours per team or person per iteration (Jira Plans, Asana). None is live, and none counts concurrent slots.
- Agent runs appear per item or per agent (GitHub Projects, Plane, Linear), never rolled up to the initiative row.

### Could not get: cohort 2

- Linear initiative graph: shows a real person's photo and first name in a tooltip.
- Linear Timeline with a red predicted-overrun extension: clean and usable, left out to keep the set small. Alternate for a "predicted slip" example: https://linear.app/docs/timeline.
- GitHub Projects with "Show agent sessions" on in a table or board: the changelog publishes only an issue-sidebar image.
- GitHub Projects roadmap with grouping and field sums: the docs images are small menu crops.
- Jira Plans Dependencies view and the Sprint capacity view: the published images use real celebrity names as task titles.
- Asana Workload and Portfolios images: named people with face photos on every row.
- Shortcut Objectives: the help article has no images, and the product-page renders blank out the titles.

## Cohort 3: live execution DAG and control-plane observability

These products show live execution, collapse large graphs and measure
capacity, and their unit is a run or a job, so none of them models a ticket.

### dagster-overview-timeline.webp

![Dagster, Overview timeline grouped by code location](dagster-overview-timeline.webp)

- Product / view: Dagster UI, Overview page, Timeline tab
- Source page: https://docs.dagster.io/guides/operate/webserver
- Image URL: https://raw.githubusercontent.com/dagster-io/dagster/master/docs/static/images/guides/operate/webserver/factory-floor.png
- Captured: 2026-11-29
- Basis: Apache-2.0, image in the dagster-io/dagster repo
- Shows: a "Group by Job" control and a 24-hour axis with a Now line. Collapsible group headers per code location carry green and red count chips, such as "batch_enrichment 45, 6" and "data-eng-pipeline 146, 2". Job rows show green ticks, red failure blocks and numbered blocks where runs overlap.
- Observations:
  - Grouping and hierarchy: code location, then job, with a caret on each group.
  - Progress and rollups: success and failure counts on each group header, which stay visible when the group collapses.
  - Density and status signaling: very dense. Color carries status.
  - Steal this: a lane per initiative whose header keeps done and failed counts when collapsed.
  - Avoid: a wall-clock axis as the main layout for work that runs for hours or days; status by red and green alone.

### dagster-asset-lineage-collapsed-groups.webp

![Dagster+, Global Asset Lineage with every group collapsed](dagster-asset-lineage-collapsed-groups.webp)

- Product / view: Dagster+, Global Asset Lineage with all asset groups collapsed
- Source page: https://docs.dagster.io/guides/operate/webserver
- Image URL: https://raw.githubusercontent.com/dagster-io/dagster/master/docs/static/images/guides/operate/webserver/global-asset-lineage.png
- Edited: cropped above the sidebar footer, which showed the signed-in user's first name.
- Captured: 2026-11-29
- Basis: Apache-2.0, image in the dagster-io/dagster repo
- Shows: a nav, a tree of seven code locations, and a canvas where every asset group is one small pill (RAW_DATA, CLEANED, ANALYTICS, MARKETING and others) joined by aggregated edges. A "Materialize all (51)" button sits above.
- Observations:
  - Grouping and hierarchy: code location in the tree, asset group as a collapsed node, assets hidden.
  - Bottlenecks and dependencies: edges between groups, with no highlight.
  - Steal this: collapse each epic or track to one node with aggregated edges, with a tree beside the canvas.
  - Avoid: collapsed nodes with no status or count. Nothing here says which group needs attention.

### dagster-catalog-group-by-health.webp

![Dagster+, Catalog selection grouped by health](dagster-catalog-group-by-health.webp)

- Product / view: Dagster+ Catalog, a saved selection grouped by health status
- Source page: https://docs.dagster.io/guides/observe/asset-health-status
- Image URL: https://raw.githubusercontent.com/dagster-io/dagster/master/docs/static/images/guides/observe/group-by-health-status.png
- Captured: 2026-11-29
- Basis: Apache-2.0, image in the dagster-io/dagster repo
- Shows: "6 assets" grouped as Degraded (4) and Healthy (2). Each row has a five-bar recent-status strip, an age and a health icon. Each section header has a select-all box and a caret.
- Observations:
  - Progress and rollups: each asset's health is the most severe of its parts, and a failure with a retry pending reads Warning where a final failure reads Degraded (docs).
  - Steal this: attention groups first with counts; a short recent-history strip per row; a separate state for "failed, retry pending" so self-healing work does not page the operator.
  - Avoid: relative age as the only freshness signal for long-running work.

### airflow-home-dashboard.webp

![Apache Airflow 3, Home](airflow-home-dashboard.webp)

- Product / view: Apache Airflow 3, Home page
- Source page: https://airflow.apache.org/docs/apache-airflow/stable/ui.html
- Image URL: https://raw.githubusercontent.com/apache/airflow/main/airflow-core/docs/img/ui-light/home_light.png
- Captured: 2026-11-29
- Basis: Apache-2.0, image in the apache/airflow repo
- Shows: stat links (1 Failed Dags, 0 Running Dags, 4 Active Dags), component health chips, a full-width "Pool Slots" bar reading 128 with a Manage Pools link, then 24-hour rollups: 34 Dag Runs by state with percentages and bars, 1354 Task Instances by state, and an Asset Events feed.
- Observations:
  - Capacity: the pool slot bar. Its segments are running, queued, open and deferred (`PoolBar.tsx` in the Airflow UI source). All 128 slots are open in this still.
  - Progress and rollups: counts and shares by state over a time window.
  - Steal this: a capacity bar and a health strip at the top of the landing page; every stat links to the filtered list.
  - Avoid: windowed percentages as the main progress signal; one global capacity bar not split by initiative.

### airflow-hitl-required-action.webp

![Apache Airflow 3, approval task waiting on a person](airflow-hitl-required-action.webp)

- Product / view: Apache Airflow 3, an ApprovalOperator task waiting for a response, in the graph with its details panel
- Source page: https://airflow.apache.org/docs/apache-airflow/stable/tutorial/hitl.html
- Image URL: https://raw.githubusercontent.com/apache/airflow/main/airflow-core/docs/img/ui-light/hitl_approve_reject.png
- Captured: 2026-11-29
- Basis: Apache-2.0, image in the apache/airflow repo
- Shows: a graph where the task `valid_input_and_options` is highlighted with a purple "deferred" state, upstream of a branch task and three tasks waiting on it. The right panel opens a "Required Action (1)" tab with the question "Are the following input and options valid?", the inputs, and Approve and Reject buttons.
- Observations:
  - Human gates: the question, its inputs and its answers sit next to the graph position the gate blocks. The tab carries a count. Current UI source adds a Required Actions page across all Dags (`router.tsx` in apache/airflow).
  - Bottlenecks and dependencies: the work held behind the gate is visible downstream of it.
  - Steal this: a gate that shows its exact question and answers in place, beside what it holds up.
  - Avoid: one "deferred" state for both human waits and machine triggers.

### temporal-workflow-list-status-counts.webp

![Temporal Web UI, workflow list](temporal-workflow-list-status-counts.webp)

- Product / view: Temporal Web UI, workflow list with status count chips and the "Show Child Workflows" setting
- Source page: https://temporal.io/blog/the-dark-magic-of-workflow-exploration, published 2024-04-23
- Image URL: https://images.ctfassets.net/0uuz8ydxyd9p/6UY2CJG2StKj5Fnn4DXJp7/77746e861cb8275dac15fb1c70ac7ab1/ChildWorkflow2.png
- Captured: 2026-11-29
- Basis: vendor-published blog image, fair use for design commentary, attribution to Temporal Technologies. Test namespace "canary". The image is from 2024, and the current UI may differ.
- Shows: "3,341 Workflows" with chips "3 Running", "116 Timed Out", "1,880 Completed", "648 Failed", "694 Canceled", a settings popover with "Show Child Workflows" off, and a table whose rows each start with a hierarchy button.
- Observations:
  - Grouping and hierarchy: parent and child workflows. Children can be hidden, and a row button opens them (blog).
  - Human gates: none distinguishable. A workflow waiting on a person's signal shows as Running.
  - Steal this: count chips that double as filters; a "hide children" switch that flattens the list to top-level items.
  - Avoid: raw IDs as the main label; letting a wait on a person read as Running.

### buildkite-canvas-groups-auto-expanded.webp

![Buildkite, build canvas with failing groups expanded](buildkite-canvas-groups-auto-expanded.webp)

- Product / view: Buildkite build page, Canvas view of a failed build filtered to "State is Failed"
- Source page: https://buildkite.com/resources/changelog/342-collapsed-group-steps-on-the-build-canvas/
- Image URL: https://www.datocms-assets.com/29977/1774484883-20260325-step-groups-auto-expanded-failures.png
- Edited: cropped to the window, removing the gradient frame.
- Captured: 2026-11-29
- Basis: vendor-published changelog image, fair use for design commentary, attribution to Buildkite. A public open-source pipeline with no names or avatars.
- Shows: build "#42036, Failed in 3h 23m" with Table, Canvas and Waterfall views. Group containers with failures are expanded, with count badges such as 5/5 and 6/6. Passed steps are faded green with durations, and failed steps have red borders. A group with no failure stays collapsed as one node, "aarch64 0/4" with a clock icon. "Follow mode" sits bottom left.
- Observations:
  - Grouping and hierarchy: group, step, jobs. Groups are collapsed by default and expand on their own when they hold a failure or a step waiting for input (changelog 342).
  - Density and status signaling: dense, made readable by fading healthy steps and outlining failed ones.
  - Steal this: collapse by default and expand only what needs the operator; fade healthy items; a follow mode that pans to active work.
  - Avoid: a full canvas as the default for very large graphs. Buildkite's docs advise against it.

### buildkite-queue-metrics.webp

![Buildkite, cluster queue metrics](buildkite-queue-metrics.webp)

- Product / view: Buildkite cluster queue details, Overview tab
- Source page: https://buildkite.com/docs/pipelines/insights/queue-metrics
- Image URL: https://raw.githubusercontent.com/buildkite/docs/main/images/docs/pipelines/insights/queue_metrics/queue-metrics-overview.png
- Captured: 2026-11-29
- Basis: MIT, image in the buildkite/docs repo
- Shows: an Agents card "Updated 15s ago" (953 Connected; In use 949, Idle 4, Paused 0, Draining 0) and a Jobs card: 949 on agents; "NOT RUNNABLE YET · 4785", split into "Waiting on user input 3900" and "Waiting on dependency 885"; "17 Scheduled (needs agent)"; and wait-time percentiles. A two-hour chart of agents and jobs follows. Each count has a magnifier.
- Observations:
  - Capacity: supply (in use, idle, paused, draining) beside demand that needs a slot.
  - Bottleneck and gates: work that cannot run is split by cause: a person, a dependency, or capacity.
  - Steal this: three numbers for "blocked on a person", "blocked on a dependency" and "waiting for a slot", beside slot supply, with a freshness stamp.
  - Avoid: an inline drill-down capped at a sample of 25 jobs, with anything past it in a prefilled GraphQL query (docs); slots not attributed to pipelines or initiatives.

### datadog-ci-critical-path-trace.webp

![Datadog CI Visibility, flame graph with the critical path on](datadog-ci-critical-path-trace.webp)

- Product / view: Datadog CI Visibility, pipeline execution flame graph with "Critical path" checked
- Source page: https://docs.datadoghq.com/continuous_integration/guides/identify_highest_impact_jobs_with_critical_path/
- Image URL: https://raw.githubusercontent.com/DataDog/documentation/master/hugo/static/images/continuous_integration/critical_path_highlight_pipeline.png
- Captured: 2026-11-29
- Basis: vendor-published docs image, fair use for design commentary, attribution to Datadog. The file is also in the DataDog/documentation repository.
- Shows: a "Critical path 8" checkbox with a "1/8" stepper. Eight stage and job spans on the path stay saturated and the rest turn grey.
- Observations:
  - Bottlenecks and dependencies: the path is shown by saturation on the existing graph, with next and previous stepping.
  - Steal this: a critical-path toggle that greys everything off the path and counts what is on it.
  - Avoid: one color channel for both stage and path membership.

### datadog-ci-critical-path-dashboard.webp

![Datadog, CI Visibility Critical Path dashboard](datadog-ci-critical-path-dashboard.webp)

- Product / view: Datadog dashboard template "CI Visibility - Critical Path", aggregated across runs
- Source page: https://docs.datadoghq.com/continuous_integration/guides/identify_highest_impact_jobs_with_critical_path/
- Image URL: https://raw.githubusercontent.com/DataDog/documentation/master/hugo/static/images/continuous_integration/critical_path_dashboard.png
- Captured: 2026-11-29
- Basis: vendor-published docs image, fair use for design commentary, attribution to Datadog. The file is also in the DataDog/documentation repository. Demo app "shopist".
- Shows: a histogram of the exclusive time of jobs on the critical path, then a table "Jobs on critical path" sorted by total exclusive time with inline bars, and a "Rate on critical path" column: build_image 82.4%, static-deploy-docs 100%, kpi-metrics 93.3%. A second table ranks stages.
- Observations:
  - Bottlenecks and dependencies: a ranked list of what most often holds up the whole pipeline, weighted by the time removing it would save.
  - Steal this: rank blockers by how often they sit on the critical path and by how much they delay. This is the closest existing answer to "which blocker holds up the most work".
  - Avoid: a generic dashboard frame with seven template variables as the operator's entry point.

### Cross-cutting patterns: cohort 3

- Large graphs collapse by default: groups become single nodes (Dagster, Buildkite), and a wide fan-out becomes first, "N hidden nodes", last (Argo, from its UI source, no image). The earlier set's `github-actions-workflow-graph.webp` shows the same with "3/3 jobs are completed".
- Collapsed groups expand on their own only when they hold a failure or a wait on a person (Buildkite).
- Group headers keep their counts when collapsed (Dagster timeline).
- The critical path is a toggle on the existing graph, and the ranking across runs is a separate table (Datadog).
- Capacity is supply beside demand, with demand split by why it cannot run (Buildkite), or one slot bar on the landing page (Airflow).
- Gates are steps inside one run. Only Airflow lists them across runs, and only Buildkite counts them.

### Could not get: cohort 3

- Argo Workflows "N hidden nodes": no image in the repo docs. The behavior is cited from `ui/src/workflows/components/workflow-dag/workflow-dag.tsx`.
- Buildkite build page with the sidebar grouped by state: the docs images show a face-photo avatar.
- Datadog current Service Map with team grouping: the docs image shows full names of incident commanders.
- Datadog Monitor Summary widget: clean, left out to keep the set small.
- Dagster+ catalog home with health tiles per saved selection: the image greets the signed-in user by first name.
- Dagster concurrency pool occupancy: the docs show only a pool name and limit.
