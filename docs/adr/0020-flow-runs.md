---
status: accepted
date: 2026-11-28
---

# Run a lane or an epic as a stored flow run over the opt-in label

## Context and problem statement

Issue #352 asks for one action that runs a whole lane, or an epic's
sub-issues, in dependency order, with the ready issues starting at once and
the rest starting as their blockers merge. Until now each launch was its own
decision: under `flow.launch: ask` every ready issue raised a launch card, and
someone had to answer each one as the DAG unwound. This record covers what a
run is, where it lives, how it gets its issues into the flow, and how a pick
treats them. The board controls and the epic entry point from a ticket come in
later pull requests of #352.

## Decision drivers

- The preview must name exactly what the launches will do, so both have to
  come from one planner.
- A run has to survive a t3cm restart, because a diamond DAG takes days to
  unwind.
- Issues outside a run keep the global `flow.launch` mode.
- `maxTicketsTotal` (#353) bounds everything, runs included.
- The opt-in label is already the one switch for whether the flow sees an
  issue (#349), and the board shows it.

## Considered options

For storage:

1. `meta` keys, one per run.
2. A `flow_runs` table, one row of JSON per run, keyed by an autoincrement
   `seq`.

For membership:

1. Hold run members in the run only, and have the planner read them as if
   they carried the opt-in label.
2. Opt each member in through the per-issue toggle, and record the members in
   the run.

## Decision outcome

Chosen: storage option 2 and membership option 2.

- **The run.** A row holds the target (`{kind: "lane", lane}` or
  `{kind: "epic", epic}`), its members, the issues it labelled itself
  (`optedIn`) and the label it used, so a cancel removes that label even
  after `flow.optIn.label` changes, its slot count and its state: `active`, `paused`, `cancelled` or
  `done`. Its id is `run-<seq>`. The member list is fixed at start, so an issue
  added to the lane later does not join the run.
- **One planner.** `plan_run` takes a flow view and a member list and returns
  each member's status and the issues to start now. The preview builds the
  view with its members forced past the opt-in label check, and keeps the
  milestone check, because the start will add that label and nothing else.
  The pick and `wf.flow.runs` call `plan_run` on the view they already built.
- **Picks.** Each pick plans the active runs first, in run order, each within
  its own slots and the room left under `maxTicketsTotal`, and launches their
  starts whatever `flow.launch` says, unless it is `off`. Members of an active
  or paused run are taken out of the queue the global picks see, so they raise
  no launch cards. Advisory `codeDep` edges never hold a member, and
  `fileConflict` edges hold one only with `flow.serializeFileConflicts`,
  because the run reads the same queue as every other pick.
- **Membership.** Start drops the issues the preview skips (closed, external,
  running, in a cycle, in another open run, epics in a lane run) and opts in
  the rest. A member whose opt-in fails is left out of the run.
- **Cancel** removes the label from the issues the run labelled itself,
  except those with a running ticket, so a cancelled run's waiting members
  leave the flow instead of falling through to `flow.launch: auto`. A member
  whose label the cancel cannot remove, because GitHub failed or the issue
  closed or turned external, stays held out of the picks, and a later cancel
  retries it.
- **Done.** A pick marks a run `done` once every member has no ticket and is
  no longer open in the flow, provided every member's repo was read.

Storage option 1 needs a listing by prefix and a counter for ids, which the
table gives for free. Membership option 1 would let the flow launch issues
the board's graph shows as opted out, and every reader of the opt-in label
would need to know about runs.

### Consequences

- Good: a diamond DAG unwinds with one start and no cards, and the preview's
  `start` list is what the first pick launches.
- Good: the board, `wf.flow()` and the graph all show a run's members as
  opted in, because they are.
- Bad: a member whose label someone removes drops out of the flow and counts
  as `done` in the run's progress.
- Bad: starting a run costs one GitHub read and one label write per issue it
  opts in.
- Neutral: a sub-issue of an epic with an open ticket stays held by that
  ticket, as before, and a preview reports it as `parentTicket`. Changing that
  for an epic's own run is the third pull request of #352.
