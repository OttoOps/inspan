---
status: "superseded by ADR 0079 for which reads keep a map run's last read; the rest stands"
date: 2026-12-17
---

# Show a Jira map run from its last read

This supersedes the neutral consequence of
[ADR 0074](0074-start-a-jira-map-run-from-its-approved-membership.md) for
`wf.flow.runs()` and the board's run list. The board API's run start still
answers a map with a 400.

## Context

ADR 0074 stores a map run's approved children in the run as Jira members and
plans the run from a fresh read of the map's graph on every flow pick. It
left map runs out of `wf.flow.runs()` and the board's run list.
[#1205](https://github.com/OttoOps/inspan/issues/1205) asks the board to show
each child with its status, the reason it waits, its ticket and a link to
Jira, the map's own ticket as the run's watcher, and the pause, resume and
cancel controls an epic run has.

Every board read builds the run list, and that build must not wait on Jira. A
child's reason comes from ADR 0073's planner, which needs the map's graph:
the children's Jira states, the blockers they name, and the backlinks. The
run itself stores only the approved members and whether each launched or
failed.

## Considered options

1. Keep each map run's last graph read in memory, and plan it again against
   the current board on every run-list build.
2. Store each pick's plan in the run, and show what the last pick decided.
3. Read the map from Jira on every run-list build.

## Decision

Chosen option 1.

- **Last read.** Every flow pick, and every start, keeps the graph it read
  for each holding map run, paused runs included. A pick reads paused runs so
  their children's states stay current, but it plans launches only for active
  runs, and it reads the active runs first so that paused ones never use up
  the read time active ones need. The cache drops a read that started before
  the one it already keeps, so a slow pick never replaces a newer start's
  read. A read that differs from the last one in more than its timestamps
  marks the board changed. The cache keeps reads for open map runs and for
  the finished ones the run list shows, and the next pick drops the rest.
- **Planned on the board.** A run-list build plans each map run with its
  last read and the current board snapshot, through ADR 0073's planner with
  the run's slots, so a child shows `inRun`, `stalled`, `launchFailed`,
  `unapproved` or a blocker as soon as the board changes, without waiting
  for the next pick.
- **Starts.** Only as many children show `start` as the next pick could
  launch. The build takes the room the active GitHub runs leave, as a pick
  does, shares it across map runs oldest first, and plans each run within
  its share, so a file conflict names only a child that launches. The Flow
  queue leaves that share out of the room it shows for other issues, and an
  issue queued behind it names the map runs that take it. While a launch is
  under way, every map row comes from the plan that counts that launch, so
  the run list and the Flow queue never give one slot to two children.
- **Children with tickets or gaps.** An approved child missing from a read
  that was not complete shows `unread`, because only a complete read can
  show that a child left. An approved child with an open ticket shows
  running, as the scheduler counts it, whatever the last read says. A child
  with a ticket the run has not approved holds none of the run's slots, so
  it shows `skipped` with its ticket.
- **Shape.** A map run's `RunView` carries `map: { url, title?, watchers,
  children }`, with no `members`, `nested` or `held`. Each child has its
  site, key, browse URL, title, status, reason, the keys it waits `on`, a
  `why` sentence, and its board ticket when it has one. A queued child's
  `why` names what stops its launch, which is a paused or cancelled run,
  `flow.launch` off, or no free ticket slot. The watchers are the board
  tickets on the map itself, each with its status and whether a decision
  waits on the user. The run's progress counts its children.
- **After a restart.** Until a pick reads the map again, a child with an
  open ticket shows running, a failed one `launchFailed`, a done run's
  children done, and every other child `unread` with a reason that says a
  pick reads the map while `flow.launch` is on.
- **History.** The run list keeps the 10 most recent finished map runs apart
  from the 10 most recent finished GitHub runs, so map runs never push a
  GitHub run out of the list.
- **Controls.** Pause, resume and cancel take a map run's `id` on the board
  as they do through `wf.flow.pause`, `wf.flow.resume` and `wf.flow.cancel`.
  Cancelling a map run adds no label and writes nothing to Jira.

Option 2 shows a plan up to one pick old, so a ticket closed or a gate
answered since then reads wrong until the next pick, and it adds a write per
pick. Option 3 makes the board wait on Jira, one read per child, on every
request, and on a connector-only site it can't read at all.

## Consequences

- Good: a map run reads like an epic run on the board, and its children
  move with the board's tickets between picks.
- Good: the board makes no Jira read, and a map run still writes nothing to
  GitHub.
- Bad: every pick now reads paused map runs too while `flow.launch` is on,
  which costs one more Jira read per child for each paused map.
- Bad: a child's Jira state is as old as the last pick that read its map.
  With `flow.launch` off no pick reads it, so a restart leaves the children
  `unread` until it is on again.
- Neutral: the cache lives in memory only, so a restart forgets the reads.
