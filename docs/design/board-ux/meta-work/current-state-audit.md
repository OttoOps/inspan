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
- The epic `widgets#100` reads as idle at row 11 while three of its
  sub-issue tickets run above it and a fourth waits on the operator. The parent chip that names the epic is in
  the DOM for 6 tickets and visible on none, in either layout.
- `widgets#103` holds 5 issues directly and 6 in all, one of them in
  another repository's flow run. No view ranks it or prints those counts.
  The only transitive view is a highlight on the graph, which is a view
  switch and two scrolls away: the main pane to its end, then the graph
  pane inside it.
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
the graph traced from `widgets#103` [in Dispatch](current/probe-queue-runs-and-graph.webp)
and [in Workspace](current/probe-workspace-runs-and-graph.webp), and [the Workspace overview](current/probe-workspace-overview.webp).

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
operator. The only progress on its row is its own last message, which
`node_view` sends as `last` (`src/board.rs:3513`). The fixture's watcher
sent "run-1: 2 done, 4 running, 6 waiting" as a note 3 minutes before the
clock, so the line is text the thread wrote, and it repeats the run's count
of the blocked `widgets#103` as running.

The nested epic `widgets#110` has no row at all. `widgets#111` names `#110`
as its parent, and nothing in Issues in progress connects `#110` to `#100`.
The drawer does, one hop at a time: `#111`'s drawer links to `#110`, and
`#110`'s links to `#100` (`drDeps`, `src/board.html:9510-9595`). The graph
draws both parent edges, on Queue & Graph.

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
| `widgets#103` in the graph | Graph pane, starting 1294 px down, which scrolls inside the main pane | Scroll the main pane to its end, 1273 px, then the graph pane, 417 px, then click the node | Scroll 1285 px, then 417 px, then click. The pane starts 1299 px down |
| What `#103` holds | Drawer or graph trace | 1 click on the row for the 5 direct issues, or the trace above for all 6 | Same |
| Back to the lists | Dispatch | 1 tab switch | 1 nav switch |

That is two view switches, four separate scrolls and three clicks, and the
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
| Which blocker holds the most downstream work? | The `widgets#103` card says "Blocked" with no count. The drawer lists 5 direct unlocks, `ledger#58` in the Billing run among them. The sixth, `widgets#108`, which waits on `#105`, appears only as a highlighted node in the graph trace, after a view switch, two scrolls and a click, and the operator counts the 6. Nothing ranks blockers against each other. | Buried, 4 actions, then manual. Ranking is unanswerable. | [`datadog-ci-critical-path-dashboard.webp`](references/datadog-ci-critical-path-dashboard.webp), [`beads-critical-path-transcript.webp`](references/beads-critical-path-transcript.webp) |
| Is a run healthy? | The `run-1` row reads "4 running" while one of the four is blocked on the operator. | Misleading | [`temporal-workflow-list-status-counts.webp`](references/temporal-workflow-list-status-counts.webp) shows the same failure |
| How are ticket slots spread across initiatives? | The header reads "13 running · flow 14 · cap 14". The run rows show "4 slots" and "2 slots". To split the 13 the operator counts rows per initiative after rebuilding membership. | Manual | [`buildkite-queue-metrics.webp`](references/buildkite-queue-metrics.webp), [`jira-plans-program-board.webp`](references/jira-plans-program-board.webp) |
| Where is model-pool capacity going? | The routing pane on Queue & Graph counts running threads per account (`rpLive`, `src/board.html:7847-7852`), with no link to a ticket or initiative. The fixture configures no pools, so the pane is hidden and this row rests on the code alone. | Unanswerable | [`jira-plans-program-board.webp`](references/jira-plans-program-board.webp), [`asana-capacity-plan.webp`](references/asana-capacity-plan.webp) |
| What landed recently, by outcome? | Recently merged, which Workspace hides (`src/board.html:1582`), shows 1 PR, `#41`, and the header says "1 merged". The fixture merged 11 PRs in its eight hours: 4 on tickets now done, which `prRows` skips (`src/board.html:4631-4632`), and 6 on tickets already settled. Done tickets sit on Activity & Settled, and finished flow runs on Queue & Graph under the open ones (`paintRuns`, `src/board.html:5628-5642`). The fixture has no finished run. No epic or milestone completion shows anywhere. | Buried, 1 switch, then manual. Initiative outcomes are unanswerable. | [`linear-initiatives-list.webp`](references/linear-initiatives-list.webp) |
| What is ready work waiting on: a person, a dependency or a slot? | Cards on Dispatch, then Queue & Graph for "1 of 14 slots free", 13 Ready and 11 Blocked. `ledger#45` is first in Ready, and its launch card on Dispatch offers it the one free slot, so the other 12 ready issues wait for a slot. | Buried, 1 switch, then manual | [`buildkite-queue-metrics.webp`](references/buildkite-queue-metrics.webp) |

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
tall, 2.1 to 2.4 screens, inside a graph pane that scrolls on its own, 740 px
tall at 1440x900. 0 of 50 nodes are in view on arrival at every captured
width in both layouts. To reach `widgets#103` at 1440x900, the probes
scrolled the main pane 1273 px in Dispatch and 1285 px in Workspace, then
the graph pane 417 px. The nine lanes merge Sync engine v2 and its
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

## Where the board sits on the cohort gaps

[`cohorts.md`](cohorts.md#why-no-single-product-combines-both) names five
gaps that keep each product to one half of the job. The board already has
what Cohorts 2 and 3 each lack, live execution and work items, and it holds
the inputs for the last two gaps. None of that reaches the landing views as
an answer about an initiative.

| Gap in the cohorts | The board under the fixture |
| --- | --- |
| Cohort 2 has no live execution, and agent state never rolls up to the epic | Live execution is on every row (J1). The rollup failure is the same as Cohort 2's: `widgets#100` reads Idle while its sub-issues run, and the only progress on its row is text its own thread sent. |
| Cohort 3 has no work items, and computes the critical path one run at a time | The unit is the issue, PR and epic, and the graph crosses repositories and runs: `widgets#103` holds `ledger#58` in the Billing run. The drawer lists that edge among 5 direct unlocks, and the full set of 6 shows only as a highlight on the graph. |
| Cohort 1 stops one level above the session | The landing views stop at the ticket. Two flow-run rows on Queue & Graph are the only level above it, with no portfolio of goals and no capacity per goal. The dependency view exists, on a second view. |
| Nobody ranks blockers across work items | `/api/flow` carries `unlocks` across repositories, and nothing ranks by it. `sortCards` orders cards by kind (`src/board.html:3442-3446`). |
| Nobody counts slots per initiative | Slots are counted in the header for the whole board and per run on Queue & Graph. Nothing splits the 13 in use by initiative. |

## Against the steal and avoid matrix

Each pattern from [`cohorts.md`](cohorts.md#steal-and-avoid-matrix), with
what v0.18.0 does under the fixture. A steal pattern is Has, Partial or
Missing. An avoid pattern is Avoided or Present.

### (a) Individual items

| Pattern | Verdict | Board | Evidence |
| --- | --- | --- | --- |
| Group by what the item waits on, attention first, a count on every group including zero | steal | Partial | Dispatch's dividers group by state with Needs you first and print a count, "Needs you 3" and "Running 6", and only for groups that have rows (`paintGroups`, `src/board.html:4400-4412`). Workspace hides them. |
| One row model under a group-by switch | steal | Missing | Facets only remove rows (`FACETS`, `src/board.html:3508-3512`). There is no grouping control. |
| Children nested under their parent, with progress on the parent row | steal | Missing | The watcher sits at row 11 as Idle, and the parent chip is hidden (`src/board.html:870`). |
| Collapsed by default, expanded where something needs the operator | steal | Missing | No group in Issues in progress or PRs in progress collapses. |
| The gate's own sentence as the row status | steal | Has | A row with a card shows its question under the title. `atlas#9` reads "Choose" and the reply it asks for, cut to one line in Workspace. |
| State counts kept in collapsed group headers | steal | Missing | Nothing collapses. The Dispatch divider counts come closest, and Workspace hides them. |
| Hide children and show a child count | steal | Partial | Workspace hides worker lists and route tracks with no count (`src/board.html:1609-1610`), and `ledger#40` keeps a "Step 2/3" pill. Dispatch shows all 11 worker chips. |
| Fade healthy and finished items | steal | Partial | Done tickets leave for Activity & Settled. No CSS rule fades a row by state, so the Idle and Paused rows read like the Running ones. |
| A separate state for "failed, retry pending" | steal | Partial | Failed means the thread itself failed (`ownState`, `src/board.html:2696-2702`), so a running worker with a failing PR keeps its ticket in Running. No state says a retry is pending. |
| Landing as a state between review and done | steal | Has | PR verdicts include Merge gate and Ready: `#44` and `#61`, `#211`. |
| Machine, host or worktree as the top grouping | avoid | Avoided | No list groups by machine or worktree. |
| Phases set by dragging cards | avoid | Avoided | State comes from the thread and its workers (`ticketState`, `src/board.html:2711-2717`). |
| Chips in the title cell that truncate titles | avoid | Avoided | At 1440x900 the label chip sits before the title and the state pill, age and actions take a right-hand column. At 390 px the title wraps under the chip. |
| A large idle or done group expanded under the active ones | avoid | Present for idle | Idle, 3 rows, and Paused, 1 row, render in full at the end of the list. Done tickets leave the view. |
| The status icon repeated inside its own status group | avoid | Present in Dispatch | Under "Needs you" each row carries a state mark and a state pill. Workspace drops the groups and keeps the pill. |
| Agent prompt text as the item title | avoid | Avoided | Each row's title is `humanTitle` (`titleOf`, `src/board.html:2538-2539`), which in the fixture is the issue title. |

### (b) Meta-level visibility

| Pattern | Verdict | Board | Evidence |
| --- | --- | --- | --- |
| One row per initiative: target, health word, done over total, child health tally, momentum | steal | Partial | Only flow runs get a row, on Queue & Graph, with target, slots, a bar and counts (`runRow`, `src/board.html:5582-5644`). No health word or momentum, and no row for an epic outside a run, a track or a milestone. |
| Progress split by state group, started work included | steal | Has, one view away | The run bar splits done, running, ready and waiting. |
| A per-initiative home led by what waits on the operator | steal | Missing | Show issues lists `run-1`'s 12 members and calls `widgets#103` "A ticket is running". |
| Parent status from its most active child | steal | Missing | `widgets#100` reads Idle, from its own thread and workers (`ticketState`). |
| Health from run state and age, with a stale state | steal | Missing | No stall state. The stall report fires only for busy links (`src/wf.rs:1813-1828`), so Offline mode, silent for six hours, raises nothing. |
| Done-only progress | avoid | Avoided | The run bar counts running and waiting members beside done ones. |
| Health as a field a person posts | avoid | Avoided | The board has no health field, posted or derived. |
| Windowed percentages as the progress signal | avoid | Avoided | Run rows read done over total, "2 of 12 done". |
| Rank blockers by how much they hold | steal | Missing | `sortCards` ranks by card kind (`src/board.html:3442-3446`). |
| A critical-path toggle that greys everything off the path | steal | Partial | Clicking a graph node dims the rest and marks what is upstream and downstream (`graphMark`, `src/board.html:7146-7183`). For `widgets#103`, 42 nodes dim and 6 are marked downstream. No blocker is picked to trace first. |
| Dependency edges colored by whether they hold | steal | Missing | Edge classes follow the edge kind and nothing else (`edgeBaseClass`, `src/board.html:6422-6430`). |
| Waiting work split by cause: a person, a dependency, a slot | steal | Partial | Queue & Graph shows 13 Ready, 11 Blocked and 1 of 14 slots free. Waiting on the operator is the card count on Dispatch, which includes the launch card that offers `ledger#45` the free slot. The operator works out that the other 12 ready issues wait for a slot. |
| A callout that names the blocker, its chain and the action | steal | Missing | The card names the question and nothing it holds. |
| A gate shown in place, beside the work it holds | steal | Partial | A graph node whose ticket has a card takes the card's state mark (`graphState`, `src/board.html:6315-6329`). The question stays on the card. |
| Groups collapsed to one node with aggregated edges | steal | Missing | Nine lanes and no collapse. The Sync engine v2 lane holds 19 issues. |
| Collapsed nodes with no status or count | avoid | Avoided | Nothing collapses. |
| Dependencies only between projects, only on a time axis | avoid | Avoided | Edges join issues: 20 blocked-by and 18 parent edges in the fixture. |
| Gates found only by opening each run | avoid | Avoided | All 4 cards sit in Needs you. No initiative row counts its gates, because there are no initiative rows. |
| Supply beside demand, with a freshness stamp | steal | Partial | "1 of 14 slots free" sits beside the 13 Ready on Queue & Graph. The header says "Live" and gives no age. |
| A persistent meter per account with its reset time | steal | Partial | With routing configured, the header shows only the first account, with a status dot, its share and, when limited, the time the limit lifts (`routeLabel`, `src/board.html:7660-7663`). CSS hides the full list (`src/board.html:343`), and the header's tooltip lists every account (`routeTip`, `src/board.html:7675-7701`). The routing pane on Queue & Graph adds usage left and its reset time per account as text (`rpMember`, `src/board.html:7857-7883`). The one meter is the share, which is the share of recent picks, or the configured weight when there were none (`src/board.html:7681`). The fixture configures no routing, so this row rests on the code. |
| A resource-by-initiative grid with used over cap | steal | Missing | `running_by_instance` counts per account and keeps no thread list (`src/pools.rs:632-640`). |
| A slot bar on the landing view | steal | Partial | The header prints "13 running · flow 14 · cap 14" as text, with no bar and no split. |
| Capacity as cost or planned hours only | avoid | Avoided | Capacity is live ticket slots. |
| One global capacity bar | avoid | Present | The header count is the only capacity on the landing views. |

## Presentation gap and backend data gap

A presentation gap means the data reaches the browser, or one existing
endpoint already returns it, and the landing views do not show it. A
derivable gap means the inputs reach the browser and no code adds them up.
A backend gap means no endpoint carries the data or its inputs.

| Data | Where it is computed | In `/api/state` | In `/api/flow` | Where the board shows it | Gap |
| --- | --- | --- | --- | --- | --- |
| A ticket's parent epic | GitHub sub-issues, read into `GraphNode.parent` and `subIssues` (`src/flow.rs:322-351`) | Raw `parentIssue` string only (`src/board.rs:3460-3481`) | Yes | Drawer and graph. The row chip is rendered, then hidden (`src/board.html:870`) | Presentation |
| Root epic of a nested sub-issue | `resolve_epic` (`src/flow.rs:861-891`), used only to pick a track | No | Each node's `parent`, and `nested` on a run | Graph lane only | Derivable. The browser can follow `parent` from `#111` to `#110` to `#100` |
| Track and how it was chosen | Five tiers in `src/flow.rs:1350-1450` | No | `track`, `trackBy` | Graph lanes only | Presentation |
| Milestone and due date | `src/flow.rs` GraphQL read | No | `milestone` | Queue rows and drawer only | Presentation |
| A ticket's flow run | `RunView.members` (`src/flow_run.rs:175-188`) | No | `runs[].members` | Queue & Graph lists members, and no row links to its run | Presentation |
| Run progress | `progress` (`src/flow_run.rs:535-547`) | No | `runs[].progress` | Queue & Graph only | Presentation, plus a logic gap: a blocked member counts as running |
| Finished runs | Up to 10 kept (`KEEP_FINISHED`, `src/flow_run.rs:23`) | No | Finished entries in `runs` | Queue & Graph, under the open runs (`src/board.html:5628-5642`) | Presentation |
| Direct downstream issues | `unlocks` (`src/flow.rs:1225`) | No | Yes | Drawer only | Presentation |
| Transitive downstream count and blocker ranking | Nowhere. `graphWalk` (`src/board.html:6362-6382`) walks `unlocks` in the browser, only to highlight | No | Inputs only, as `unlocks` | Graph highlight only | Derivable in the browser, with no total and no ranking |
| Rollup per epic: sub-issues by state, done over total | Nowhere | Ticket states | `subIssues` and each node's state, closed sub-issues included: `widgets#106`, `#109` and `#113`. The read takes the first 100 sub-issues (`src/flow.rs:37`) and sets `moreSubIssues` when there are more (`src/flow.rs:340`) | No | Derivable for an epic of up to 100 sub-issues |
| Open work per repo, track or milestone, by state | Nowhere | Each ticket's state and `issue` | Each open node's `repo`, `track`, `milestone` and `ticket` | No | Derivable by joining the two endpoints. `analyze.py` makes a narrower join that maps each open ticket to one initiative |
| Done over total per repo, track or milestone | Nowhere | Done tickets until they settle, such as `atlas#5`, with no track or milestone | Closed issues only when an epic or run lists them, so `atlas#5` is absent | No | Backend. No endpoint lists every closed issue with its track and milestone |
| Slots in use per initiative | Global `openTickets` (`src/board.rs:2788-2798`), per-run `slots` | Open tickets | Run membership, `free` | Header total only | Derivable from run membership and the open tickets, as `analyze.py` does |
| Health and stall per initiative | Per link only: `busy_since`, `gate_since`, `nudges` (`src/store.rs:91-133`), stall report (`src/wf.rs:1813-1828`) | `upAt` only | No | Row age only | Backend. The link record never leaves the server |
| Model-pool capacity per initiative | `running_by_instance` (`src/pools.rs:632-640`), tokens per thread summed per account (`src/routing.rs:418-440`) | No | No | Routing pane, per account | Backend |
| Outcomes and momentum of epics, tracks and milestones | Closed issues read for body references only | Settled tickets | No | No | Backend |
| Track, priority and parent of a new issue | Passed to `wf.issue`, written to GitHub when it syncs | No: `NewIssue` has no field for them (`src/store.rs:446-463`) | Only once GitHub has the labels | No | Backend |

Every Presentation and Derivable row needs no new data. A Dispatch view could group tickets
and PRs by run, epic and track, nest a watcher's run under it, and show
run progress on the landing view with what `/api/flow` returns today, and
Dispatch already fetches `/api/flow` whenever the flow queue is on
(`flowNeeded`, `src/board.html:5144-5146`). For the Derivable rows the
browser holds the inputs, and a server-side total would only save each
client the walk. Stall state needs new fields from the link record the
server already keeps. Done over total above the epic, model-pool use per
initiative, outcomes above the run and a new issue's track and parent need
data no endpoint carries.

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
| Initiatives of more than one ticket with a rollup the board computes on the landing view | 0 of 3 | 0 of 3 |
| Graph nodes in view when Queue & Graph opens | 0 of 50 | 0 of 50 |
| Actions to see one initiative's card, tickets, PRs, run and graph node | 2 view switches, 4 scrolls, 3 clicks | 2 nav switches, 4 scrolls, 3 clicks |
| Blockers with a printed downstream count | 0 | 0 |
