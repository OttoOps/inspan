# Current-state audit under multi-initiative load

Phase 2 of [#380](https://github.com/OttoOps/t3-codemode/issues/380), issue
[#382](https://github.com/OttoOps/t3-codemode/issues/382). I ran the shipped
board against a fixture with 13 open tickets across five initiatives and
four repositories, captured both layouts, and traced each gap to the code
that causes it. The board is scored on the jobs J1 to J8 that
[`cohorts.md`](cohorts.md#jobs-a-cohort-member-shares-with-the-board) sets
out, against the references that document names.

With two flow runs, a stalled epic and a blocker that holds work in two
repos, the board still answers what waits on the operator, and it answers
nothing above the ticket. To find out how an initiative is doing, the
operator rebuilds it by hand: they match labels across three
lists, switch to a second view for the run, and scroll a graph that shows
none of its 50 nodes on arrival. The data for most of that already exists
in `src/flow.rs`, and the landing views never ask for it.

Line numbers refer to `main` at `4cac2bfe`, whose `src/` is identical to the
v0.18.0 tag at `a952ae38`. Fixture numbers come from
[`current/`](current/), which [`fixture/`](fixture/README.md) regenerates
with one command.

## Headline numbers

At 1440x900, Dispatch layout, with the fixture's 13 open tickets in six
groups, which are five initiatives plus ad-hoc work:

- Issues in progress shows 4 of 13 tickets in view, sorted by state. Ten of
  the 12 adjacent pairs belong to different initiatives, and Sync engine
  v2's five tickets sit in four separate places, at rows 1, 4, 6, 7 and 11.
- The epic `widgets#100` reads as idle at row 11 while four of its
  sub-issue tickets run above it. The parent chip that names the epic is in
  the DOM for 6 tickets and visible on none, in either layout.
- `widgets#103` holds 5 issues directly and 6 in all, one of them in
  another repository's flow run. No view ranks it or prints those counts.
  The only transitive view is a highlight on the graph, which is a view
  switch and about 1.5 screens of scrolling away.
- Flow run progress, the one per-initiative rollup the board has, sits on
  Queue & Graph. It counts `widgets#103` as running while the ticket is
  blocked on the operator.
- The header says "13 running · flow 14 · cap 14". Six tickets have a
  running worker. Nothing splits the 13 slots by initiative.
- Queue & Graph opens with 0 of 50 graph nodes in view at every captured
  width, because the graph pane starts 1294 px down at 1440x900 and its
  canvas is 1896 px tall.

## How the audit was run

The fixture seeds the real `App` against fake T3 and fake GitHub and stops
the clock at `2026-11-25T18:00:00Z`. Its README lists what it seeds and the
load it reaches against each of #382's targets. In short: four `acme/*`
repositories with 6, 3, 2 and 2 open tickets, 13 of 14 ticket slots in use,
16 workers, 15 PRs, 4 decision cards, 16 new issues and 50 graph nodes in
11 tracks. Sync engine v2, epic `widgets#100`, runs as an epic flow run with a
nested epic and a watcher ticket. Billing runs as a lane flow run. Ledger v2
is `ledger#40`, a ticket at PR 2 of 3. Offline mode, epic `gizmo#20`, has had
no activity for six hours. `atlas#7` works toward milestone `v2.3`, and two
tickets belong to no initiative.

`fixture/capture.js` loads the board in both layouts, opens Dispatch, New
Issues and Queue & Graph at 1440x900, 1280x800 and 390x844 in dark and
light, takes a still of each, and records the DOM: pane boxes, rows per
list, rows in view, row order, group dividers, parent chips and graph
nodes. It then runs four scripted probes. Dark and light stills measured
the same on every list, so the tables below give the light numbers.

These terms have fixed meanings below:

- **In view.** At least 24 px of the row is visible inside its scrolling
  pane and the viewport when the page settles, before any scroll.
- **Initiative.** `fixture/analyze.py` assigns each open ticket from
  `/api/flow` alone. A flow run's members and its epic belong to that run.
  Any other ticket goes to its root epic, then to its label or milestone
  track. Everything left is ad-hoc work. That yields five initiatives and
  one ad-hoc group across 13 tickets, which shows the backend already has
  enough to group them.
- **Initiative switch.** Two adjacent rows in a list that belong to
  different initiatives. **Pieces** counts the separate runs of rows one
  initiative is split into.

## Stills

| Layout | View | 1440x900 | 1280x800 | 390x844 |
| --- | --- | --- | --- | --- |
| Dispatch | Dispatch | [dark](current/dispatch-dispatch-1440-dark.webp), [light](current/dispatch-dispatch-1440-light.webp) | [dark](current/dispatch-dispatch-1280-dark.webp), [light](current/dispatch-dispatch-1280-light.webp) | [dark](current/dispatch-dispatch-390-dark.webp), [light](current/dispatch-dispatch-390-light.webp), [full page](current/dispatch-dispatch-390-light-full.webp) |
| Dispatch | New Issues | [dark](current/dispatch-issues-1440-dark.webp), [light](current/dispatch-issues-1440-light.webp) | [dark](current/dispatch-issues-1280-dark.webp), [light](current/dispatch-issues-1280-light.webp) | [dark](current/dispatch-issues-390-dark.webp), [light](current/dispatch-issues-390-light.webp) |
| Dispatch | Queue & Graph | [dark](current/dispatch-queue-1440-dark.webp), [light](current/dispatch-queue-1440-light.webp) | [dark](current/dispatch-queue-1280-dark.webp), [light](current/dispatch-queue-1280-light.webp) | [dark](current/dispatch-queue-390-dark.webp), [light](current/dispatch-queue-390-light.webp) |
| Workspace | Overview | [dark](current/workspace-dispatch-1440-dark.webp), [light](current/workspace-dispatch-1440-light.webp) | [dark](current/workspace-dispatch-1280-dark.webp), [light](current/workspace-dispatch-1280-light.webp) | [dark](current/workspace-dispatch-390-dark.webp), [light](current/workspace-dispatch-390-light.webp), [full page](current/workspace-dispatch-390-light-full.webp) |
| Workspace | New issues | [dark](current/workspace-issues-1440-dark.webp), [light](current/workspace-issues-1440-light.webp) | [dark](current/workspace-issues-1280-dark.webp), [light](current/workspace-issues-1280-light.webp) | [dark](current/workspace-issues-390-dark.webp), [light](current/workspace-issues-390-light.webp) |
| Workspace | Graph | [dark](current/workspace-queue-1440-dark.webp), [light](current/workspace-queue-1440-light.webp) | [dark](current/workspace-queue-1280-dark.webp), [light](current/workspace-queue-1280-light.webp) | [dark](current/workspace-queue-390-dark.webp), [light](current/workspace-queue-390-light.webp) |

Probes, all at 1440x900 light: [the `widgets#103` drawer](current/probe-ticket-drawer-widgets-103.webp),
[run-1's member list](current/probe-run-1-members.webp),
[the graph traced from `widgets#103`](current/probe-queue-runs-and-graph.webp)
and [the Workspace overview](current/probe-workspace-overview.webp).

![Dispatch layout at 1440x900 under the fixture](current/dispatch-dispatch-1440-light.webp)

![Workspace layout at 1440x900, dark](current/workspace-dispatch-1440-dark.webp)

![Queue & Graph at 1440x900: the flow runs and the queue fill the first screen](current/dispatch-queue-1440-light.webp)

## Problem 1: the cognitive load of individual items

Rows in view when the page settles, from `current/metrics.json`:

| Layout and width | Cards | Issues in progress | PRs in progress | New issues | Group dividers shown | Parent chips shown | Worker chips shown |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Dispatch 1440x900 | 2 of 4 | 4 of 13 | 4 of 10 | 11 of 16 | 4 | 0 of 6 | 11 |
| Dispatch 1280x800 | 2 of 4 | 3 of 13 | 3 of 10 | 9 of 16 | 4 | 0 of 6 | 11 |
| Dispatch 390x844 | 2 of 4 | 0 of 13 | 0 of 10 | 4 of 16 | 4 | 0 of 6 | 11 |
| Workspace 1440x900 | 4 of 4 | 5 of 13 | 6 of 10 | 11 of 16 | 0 | 0 of 6 | 0 |
| Workspace 1280x800 | 4 of 4 | 4 of 13 | 5 of 10 | 10 of 16 | 0 | 0 of 6 | 0 |
| Workspace 390x844 | 3 of 4 | 0 of 13 | 0 of 10 | 5 of 16 | 0 | 0 of 6 | 0 |

At 390 px the tickets start 1450 px down in Dispatch and 1359 px down in
Workspace, and the PRs start 3946 px and 2784 px down, so a phone shows
cards and nothing else. Dividers and chips count as shown when CSS renders
them, whether or not they are scrolled into view.

### Issues in progress sorts by state and never by work

`syncTickets` (`src/board.html:4428-4436`) ranks each open ticket by its
place in `ORDER = ["need", "fail", "run", "wait", "idle", "pause", "done"]`
(`src/board.html:2694`), then by its best card, then by server order.
`paintGroups` (`src/board.html:4400-4412`) inserts a divider wherever the
state changes, and nothing else. No code path groups the rows by repo,
project, epic, parent, track or run.

Both layouts render the same order, because both call the same function:

`widgets#103`, `atlas#9`, `ledger#40`, `widgets#111`, `atlas#7`,
`widgets#102`, `widgets#101`, `ledger#51`, `ledger#52`, `gizmo#21`,
`widgets#100`, `widgets#140`, `gizmo#22`

Ten of the 12 adjacent pairs change initiative, and nine change repository.
Sync engine v2 comes in four pieces, Offline mode and the ad-hoc tickets in
two each. The state order is the right order for what needs the operator, which the
first three rows answer. Past those rows, the order mixes five initiatives
and the ad-hoc tickets by the state of each thread. In Dispatch the
dividers at least say why the rows sit where they do, and Workspace hides
them.

Cohort contrast: [`github-projects-hierarchy-view.webp`](references/github-projects-hierarchy-view.webp)
and [`paradev-workspaces-list-grouped-by-state.webp`](references/paradev-workspaces-list-grouped-by-state.webp)
keep rows that belong together in one group, with a count on each group,
and Paradev lets the operator change the grouping without changing the rows.

### An epic's watcher ticket reads as an idle sibling of its own sub-issues

ADR 0021 keeps the epic's ticket open as the watcher of its flow run, and
the board shows it as one more row. `widgets#100` is row 11 of 13, in
the Idle group, while `widgets#101`, `#102`, `#103` and `#111`, which are
four of its run's members, sit in Needs you and Running above it.
`ticketState` (`src/board.html:2711-2717`) derives a row's state from its
own thread and its workers. The watcher has no workers, so it reads as
idle while three of its run's members run and a fourth is blocked on the
operator. The
nested epic `widgets#110` has no row at all. `widgets#111` names `#110` as its
parent, and nothing on the board connects `#110` to `#100`.

The backend sends no more than that. `node_view` (`src/board.rs:3460-3481`)
gives each ticket `issue` and `parentIssue`, which are the raw strings
stored at launch. It sends no root epic, no run id and no nesting.

Cohort contrast: [`github-projects-hierarchy-view.webp`](references/github-projects-hierarchy-view.webp)
nests children under their parent with progress on the parent row. The
cohorts' steal list takes the parent's status from its most active child,
which here would read "1 waiting on you, 3 running".

### The one hierarchy cue on a ticket row is rendered and hidden

`ticketIds` and `setIds` (`src/board.html:2822-2836`) build an "of #100"
chip from `parentIssue` for every ticket with a parent, and then
`#open .tr .t1 .ids, #open .wi .ids { display: none; }`
(`src/board.html:870`) hides it in Issues in progress for both layouts.
Workspace hides `.tr .ids` a second time (`src/board.html:1609-1610`). The
fixture has 6 tickets with a parent epic. The capture found the chip in the
DOM on all 6 and visible on none, in all six Dispatch-view stills. The only
place an operator can see a ticket's epic is its drawer.

### Workspace removes the remaining structure

The Workspace layout is calmer, and it gets that calm by removing what
little structure Dispatch has:

- `:root[data-layout="workspace"] #p-merged, :root[data-layout="workspace"] .tgroup { display: none; }`
  (`src/board.html:1582`) drops the state dividers and Recently merged.
  The probe found 4 dividers in the DOM and 0 shown.
- `src/board.html:1609-1610` hides each row's state mark, the issue chips,
  the PR chip, the worker list and the route track. The fixture's 11
  worker chips and the `ledger#40` route track all disappear, and the
  multi-PR chain shows only as a "Step 2/3" pill.
- `src/board.html:1561` hides the view tabs. Navigation moves to the side
  nav (`src/board.html:1699-1707`), whose Graph count is the number of
  issues ready to launch (`src/board.html:4743`), 13, and is not a
  count of graph nodes.

Workspace does fit all 4 cards on the first screen where Dispatch fits 2,
because it hides each card's detail line and clamps its question to one
line (`src/board.html:1590-1595`). Every other list in Workspace is the
same flat state-ordered list as in Dispatch, now without its dividers.

Cohort contrast: [`buildkite-canvas-groups-auto-expanded.webp`](references/buildkite-canvas-groups-auto-expanded.webp)
gets its calm by collapsing healthy groups while each keeps its counts, so
the structure stays on screen.

### PRs in progress interleaves initiatives and names the parent by number

`prRows` (`src/board.html:4628-4650`) builds one row per live PR or running
worker across every open ticket, and sorts by station kind, then by most
recent update. The fixture's 10 rows run `#44`, `#203`, `#61`, `#211`, `#62`,
`#202`, `#201`, `#240`, `#12`, `#31`: 8 initiative switches in 9 pairs, with
Sync engine v2's four PRs in three pieces. `patchPr`
(`src/board.html:4678-4681`) writes the subtitle as `#` plus the ticket's
issue number, and adds the ticket title only when it differs from the PR
title. The fixture's subtitles read `#40`, `#103`, `#51`, `#111`, `#52`,
`#102`, `#101`, `#140`, `#7`, `#21`, with no repository, across four
repositories that each have their own issue numbers.

### New issues is a flat filing log

`syncNew` (`src/board.html:5070-5080`) renders `newIssues` in server order,
newest filing first. The 16 rows switch repository 9 times in 15 pairs.
Each row names the thread that filed it, such as
`ledger#51: Billing: proration rules`, and that is the only grouping cue.
The track and priority the filing thread passed to `wf.issue` are not kept:
`NewIssue` (`src/store.rs:446-463`) stores the URL, title, note and filing
thread, and has no field for track, priority, parent or blockers.

### Filters and Contexts subtract by repository

`FACETS` (`src/board.html:3508-3512`) offers Project, Status and Card kind.
Project resolves to the T3 project id or the repository (`placeOf`,
`src/board.html:3538-3544`), and `visible()` (`src/board.html:3655-3663`)
drops what does not match. A repository is the narrowest slice, and in this
fixture it mixes initiatives in three of four repositories. Filtering to
`acme/widgets` keeps Sync engine v2's five tickets together with the ad-hoc
`widgets#140`. Filtering to `acme/ledger` keeps Billing and Ledger v2
together, and drops `widgets#103`, the ticket that holds Billing's
`ledger#58`. No facet reaches epic, track or run, and a filter only
removes rows. The rows it keeps come back in the same state order.

### Connecting one initiative takes a view switch, scrolling and a drawer

The path to see every part of Sync engine v2, flow run `run-1`, from a cold
load at 1440x900:

| Part | Where it is | Dispatch layout | Workspace layout |
| --- | --- | --- | --- |
| Blocker card on `widgets#103` | Needs you | In view, first card | In view, first card |
| Its 5 tickets | Issues in progress, rows 1, 4, 6, 7 and 11 | Rows 1 and 4 in view, then scroll the pane for 6, 7 and 11 | Rows 1 and 4 in view, then scroll the pane |
| Its 4 PRs | PRs in progress, rows 2, 4, 6 and 7 | 2 in view, then scroll the pane | 3 in view, then scroll the pane |
| Which ticket belongs to the run | Nowhere on a row | Match labels by eye | Match labels by eye |
| Run progress | Queue & Graph, Flow runs | 1 tab switch | 1 nav switch to Graph |
| Run members | Flow runs, Show issues | 1 click, 12 rows | 1 click |
| `widgets#103` in the graph | Graph pane, starting 1294 px down | Scroll the page about 1.5 screens, then click the node | Same, the pane starts 1299 px down |
| What `#103` holds | Drawer or graph trace | 1 click on the row for the 5 direct issues, or the trace above for all 6 | Same |
| Back to the lists | Dispatch | 1 tab switch | 1 nav switch |

That is two view switches, three separate scrolls and three clicks, and the
operator still has to carry labels in their head between views, because no
ticket row, PR row or card links to `run-1`. The drawer probe shows the
gap: clicking `widgets#103` lists its parent and its 5 unlocks
(`drDeps`, `src/board.html:9510-9595`), and says nothing about the run that
owns it. `current/report.json` records `mentionsRun: false`.

## Problem 2: meta-level visibility

Each row is a question an operator asks of this fixture, what the board
makes them do to answer it, and the reference that answers it in one view.
"Buried" counts the view switches, clicks and scrolls from a cold load at
1440x900. "Manual" means the operator does the arithmetic across rows.

| Question | What the board requires | Class | Reference that answers it |
| --- | --- | --- | --- |
| Which initiatives are active, and how far along is each? | Runs: switch to Queue & Graph, where Flow runs reads "2 of 12 done" and "1 of 6 done". Ledger v2: "Step 2 of 3" on its row in Dispatch, a "Step 2/3" pill in Workspace. Offline mode and ad-hoc work have no rollup anywhere. | Buried for runs, 1 switch. Unanswerable for the rest. | [`linear-initiatives-list.webp`](references/linear-initiatives-list.webp), [`plane-initiative-overview.webp`](references/plane-initiative-overview.webp) |
| Which initiatives advance, and which stall? | Read the age on each row, then group the rows by initiative by hand. Offline mode's two tickets, rows 10 and 13, last moved at 04:49 and 04:58 MST, about six hours before the clock, and one is paused. No initiative carries a health state. | Manual, and unanswerable at a glance | [`dagster-catalog-group-by-health.webp`](references/dagster-catalog-group-by-health.webp) |
| Which blocker holds the most downstream work? | The `widgets#103` card says "Blocked" with no count. The drawer lists 5 direct unlocks. The transitive 6, including `ledger#58` in the Billing run, appear only as highlighted nodes after a view switch, a scroll and a click, and the operator counts them. Nothing ranks blockers against each other. | Buried, 3 actions, then manual. Ranking is unanswerable. | [`datadog-ci-critical-path-dashboard.webp`](references/datadog-ci-critical-path-dashboard.webp), [`beads-critical-path-transcript.webp`](references/beads-critical-path-transcript.webp) |
| Is a run healthy? | The `run-1` row reads "4 running" while one of the four is blocked on the operator. | Misleading | [`temporal-workflow-list-status-counts.webp`](references/temporal-workflow-list-status-counts.webp) shows the same failure |
| How are ticket slots spread across initiatives? | The header reads "13 running · flow 14 · cap 14". The run rows show "4 slots" and "2 slots". To split the 13 the operator counts rows per initiative after rebuilding membership. | Manual | [`buildkite-queue-metrics.webp`](references/buildkite-queue-metrics.webp), [`jira-plans-program-board.webp`](references/jira-plans-program-board.webp) |
| Where is model-pool capacity going? | The routing pane on Queue & Graph counts running threads per account (`rpLive`, `src/board.html:7847-7852`), with no link to a ticket or initiative. The fixture configures no pools, so the pane is hidden and this row rests on the code alone. | Unanswerable | [`jira-plans-program-board.webp`](references/jira-plans-program-board.webp), [`asana-capacity-plan.webp`](references/asana-capacity-plan.webp) |
| What landed recently, by outcome? | Recently merged shows 1 PR, `#41`, and the header says "1 merged". The fixture merged 11 PRs in its eight hours: 4 on tickets now done, which `prRows` skips (`src/board.html:4631-4632`), and 6 on tickets already settled. Done tickets sit on Activity & Settled. No epic or milestone completion shows anywhere. | Buried, 1 switch, then manual. Initiative outcomes are unanswerable. | [`linear-initiatives-list.webp`](references/linear-initiatives-list.webp) |
| What is ready work waiting on: a person, a dependency or a slot? | Cards on Dispatch, then Queue & Graph for "1 of 14 slots free", 13 Ready and 11 Blocked. | Buried, 1 switch, then manual | [`buildkite-queue-metrics.webp`](references/buildkite-queue-metrics.webp) |

### Run progress is one view away and counts a blocked member as running

`paintRuns` and `runRow` (`src/board.html:5582-5644`) draw each run's
target, slots, a done, running, ready and waiting bar, and `runCounts`
(`src/board.html:5570-5574`). It is the one rollup by initiative on the
board, and it sits on Queue & Graph. `plan_run`
(`src/flow_run.rs:517-521`) marks every member that has a ticket as running,
and `progress` (`src/flow_run.rs:535-547`) counts those. `widgets#103` has a
blocker card and an idle worker with a failing PR, and `run-1` still reads
"4 running". The member list says "A ticket is running" for it, in
[the run-1 probe](current/probe-run-1-members.webp).

### No ranking of blockers, and the graph is the only transitive view

`/api/flow` gives each node its direct `unlocks` (`src/flow.rs:1225`). No
Rust code counts the issues a node holds beyond that one hop. The board
walks the graph in `graphWalk` (`src/board.html:6362-6382`) only to highlight nodes on hover
or click (`graphMark`, `src/board.html:7146-7183`), and prints "unlocks N"
only inside the node's accessible label (`src/board.html:7131`). The trace
probe found 6 downstream nodes from `widgets#103`, one of them in the
Billing run, which is the cross-initiative blocker the cohorts' composite
asks to rank. `sortCards` (`src/board.html:3442-3446`) puts the `widgets#103` card first
because blockers rank above gates, and the issues it holds play no part in
the order.

### Capacity is one global number with a misleading label

`paintTele` (`src/board.html:4747-4761`) prints `openTickets` as "N running"
next to the flow limit and the cap. `openTickets` (`src/board.rs:2788-2798`)
counts open board tickets plus pending launches, so the fixture's "13
running" counts 13 tickets, of which 6 have a running worker, 3 wait on the
operator, 3 are idle and 1 is paused. Model pools count running threads
per account (`running_by_instance`, `src/pools.rs:632-640`) with no list of
which threads they are, and token totals add up per account and provider
(`src/routing.rs:418-440`). Neither can be split by initiative.

### Stalls are tracked per link and never reach the board

The watcher's stall report (`src/wf.rs:1813-1828`) fires for a link that is
busy and silent. Offline mode's tickets are idle and silent, which is what
a stalled initiative usually looks like, so they raise nothing. The link
record keeps `busy_since`, `gate_since`, `nudges` and `escalated`
(`src/store.rs:91-133`), and `node_view` sends none of them. What the
operator sees is a row age on each of two rows that sit eight rows apart.

### The graph opens empty and has one zoom level

`graphLayout` (`src/board.html:5910-5990`) places every node at a fixed
168x62 px (`GEO`, `src/board.html:5746`) in lanes keyed by track
(`src/board.html:5936-5948`). Queue & Graph stacks Flow runs and the flow
queue above the graph, so the graph pane starts 1294 px down at
1440x900, 1294 px at 1280x800 and 2788 px at 390x844. Its canvas is 1896 px
tall, 2.1 to 2.4 screens, and 0 of 50 nodes are in view on arrival at every
captured width in both layouts. The nine lanes merge Sync engine v2 and its
nested epic into one lane of 19 issues, and no lane or epic collapses to a
summary node.

Cohort contrast: [`dagster-asset-lineage-collapsed-groups.webp`](references/dagster-asset-lineage-collapsed-groups.webp)
starts with groups collapsed, and the cohorts' avoid list asks that each
collapsed node keep its state counts, which Dagster's do not.

## Scorecard on the board's jobs

| Job | Board v0.18.0 under the fixture | Evidence |
| --- | --- | --- |
| J1 Live execution | Strong per item: worker state, PR verdicts and gates are live on every row. | 15 PRs with 6 distinct verdicts, 16 workers |
| J2 Work hierarchy | Computed in `src/flow.rs` and absent from the landing views. The epic watcher is a sibling, and the parent chip is hidden. | Parent chips 0 of 6 shown, watcher at row 11 |
| J3 Cross-scope rollup | None above the ticket, apart from two run rows on a secondary view. | No per-repo, per-epic or per-track count in `/api/state` |
| J4 Progress and health | Run counts on Queue & Graph only, and they count a blocked member as running. No stall state. | `run-1` "4 running", Offline mode silent for six hours |
| J5 Bottlenecks and dependencies | Direct unlocks in the drawer, the transitive set only as a highlight, and no ranking. | `widgets#103`: 5 direct, 6 transitive, never printed |
| J6 Human intervention | Strong. Cards rank blockers first and answer in place. | 4 cards, 2 to 4 in view |
| J7 Capacity | One global slot count labelled "running", and run slots on a secondary view. | "13 running" for 6 running workers |
| J8 Grouping and zoom | State dividers in Dispatch, none in Workspace, filters that only remove rows, and a single graph zoom. | 10 of 12 ticket pairs switch initiative, 0 of 50 nodes in view |

## Presentation gap and backend data gap

A presentation gap means the data reaches the browser, or one existing
endpoint already returns it, and the landing views do not use it. A backend
gap means no endpoint carries it.

| Data | Where it is computed | In `/api/state` | In `/api/flow` | Used on Dispatch or Workspace | Gap |
| --- | --- | --- | --- | --- | --- |
| A ticket's parent epic | GitHub sub-issues, read into `GraphNode.parent` and `subIssues` (`src/flow.rs:322-351`) | Raw `parentIssue` string only (`src/board.rs:3460-3481`) | Yes | Chip rendered, then hidden (`src/board.html:870`) | Presentation |
| Root epic of a nested sub-issue | `resolve_epic` (`src/flow.rs:861-891`), used only to pick a track | No | Only as a track name, and as `nested` on a run | No | Presentation, plus a small backend gap: the root epic's id is never emitted |
| Track and how it was chosen | Five tiers in `src/flow.rs:1350-1450` | No | `track`, `trackBy` | Graph lanes only | Presentation |
| Milestone and due date | `src/flow.rs` GraphQL read | No | `milestone` | Queue rows and drawer only | Presentation |
| A ticket's flow run | `RunView.members` (`src/flow_run.rs:175-188`) | No | `runs[].members` | No: Queue & Graph lists members, and no row links to its run | Presentation |
| Run progress | `progress` (`src/flow_run.rs:535-547`) | No | `runs[].progress` | Queue & Graph only | Presentation, plus a logic gap: a blocked member counts as running |
| Direct downstream issues | `unlocks` (`src/flow.rs:1225`) | No | Yes | Drawer only | Presentation |
| Transitive downstream count and blocker ranking | Nowhere in Rust. `graphWalk` (`src/board.html:6362-6382`) only highlights. | No | No | No | Backend, cheap: the graph is already built per request |
| Rollup per repo, epic, track or milestone: counts by state, done over total | Nowhere | No | No | No | Backend, and derivable from `/api/flow` with `/api/state`, as `analyze.py` does |
| Health and stall per initiative | Per link only: `busy_since`, `gate_since`, `nudges` (`src/store.rs:91-133`), stall report (`src/wf.rs:1813-1828`) | `upAt` only | No | Row age only | Backend |
| Slots in use per initiative | Global `openTickets` (`src/board.rs:2788-2798`), per-run `slots` | Global counts | `free`, run slots | Header only | Backend, derivable from membership |
| Model-pool capacity per initiative | `running_by_instance` (`src/pools.rs:632-640`), tokens per thread summed per account (`src/routing.rs:418-440`) | No | No | No | Backend |
| Finished initiatives and momentum | Up to 10 finished runs; closed issues read for body references only | Settled tickets | Finished runs | No | Backend |
| Track, priority and parent of a new issue | Passed to `wf.issue`, written to GitHub when it syncs | No: `NewIssue` has no field for them (`src/store.rs:446-463`) | Only once GitHub has the labels | No | Backend |

The first seven rows need no new data. A Dispatch view could group tickets
and PRs by run, epic and track, nest a watcher's run under it, and show
run progress on the landing view with what `/api/flow` returns today, and
Dispatch already fetches `/api/flow` whenever the flow queue is on
(`flowNeeded`, `src/board.html:5144-5146`). The transitive downstream
count, stall state and per-initiative slot split need new fields. The
first two are computed from data the server already holds when it builds
the response.

## Baseline for Phase 3

These measurements are the v0.18.0 baseline that #383 can set targets
against, all from `current/metrics.json` at 1440x900 unless a row says
otherwise:

| Measure | Dispatch | Workspace |
| --- | --- | --- |
| Initiative switches in Issues in progress | 10 of 12 | 10 of 12 |
| Pieces of the largest initiative in Issues in progress | 4 | 4 |
| Initiative switches in PRs in progress | 8 of 9 | 8 of 9 |
| Tickets in view | 4 of 13 | 5 of 13 |
| Tickets in view at 390x844 | 0 of 13 | 0 of 13 |
| Parent chips shown | 0 of 6 | 0 of 6 |
| Initiatives of more than one ticket with a rollup on the landing view | 0 of 3 | 0 of 3 |
| Graph nodes in view when Queue & Graph opens | 0 of 50 | 0 of 50 |
| Actions to see one initiative's card, tickets, PRs, run and graph node | 2 view switches, 3 scrolls, 3 clicks | 2 nav switches, 3 scrolls, 3 clicks |
| Blockers with a printed downstream count | 0 | 0 |
