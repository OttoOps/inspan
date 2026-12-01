---
status: accepted
date: 2026-11-30
---

# An epic's run preview runs before its board row, under an in-memory claim

## Context and problem statement

ADR 0021 has every GitHub launch check whether the issue is an epic and, when
it is, preview a flow run over its sub-issues before the ticket thread starts.
Issue #442 found that this preview ran after `reserve_label` had written the
ticket's `pending` row and told the board, and while the launch held
`flow_lock`. The preview reads the whole flow graph, which takes 10-30
seconds, so the board showed a `launching` row for that long, and every flow
pick and every other launch waited behind it. A client that gave up during the
wait left the row on the board until the launch finished.

The launch still needs what the reservation gave it during the preview: no
second launch of the same issue, and a ticket slot counted against
`maxTicketsTotal` and `flow.maxTickets`, so a flow pick running at the same
time does not plan past the caps.

## Decision drivers

- Nothing reaches SQLite or the board until the preview has finished.
- `flow_lock` is not held across the preview's GitHub and git reads.
- A launch whose preview fails or times out leaves nothing behind, and one
  whose caller leaves mid-preview still launches once.
- ADR 0021 holds: an epic with sub-issues to start or wait on still gets its
  watcher brief and its run card once it joins.

## Considered options

1. Keep the `pending` row and release `flow_lock` during the preview.
2. Launch the thread first and preview in the background, raising the card
   when the preview finishes.
3. Hold an in-memory claim on the issue during the preview, then reserve the
   row under `flow_lock` once the preview is done.

## Decision outcome

Chosen: option 3.

- **The claim.** Before the preview, t3cm records the issue in an in-memory
  claim list, under the board lock and only when the issue is not on the
  board and a slot is free. The ticket count, the "already on the board"
  check, and the plans of flow picks and launch cards all count claims, so
  caps and duplicate checks see the launch as they saw its `pending` row,
  while nothing is written to SQLite or broadcast to the board. Flow views,
  which runs and run previews read, leave claims out, because a run that
  started or was cancelled during a preview used to read a claim as a running
  ticket and could leave the issue with no run, no launch and no ticket. The reservation drops the claim
  under the same lock that writes the `pending` row. A launch runs detached
  from its caller (issue #440), so the claim outlives a caller that leaves
  mid-preview and stays until the launch writes its row or fails.
- **The preview.** It runs without `flow_lock`, within a budget of 6 seconds.
  When it takes longer than that, or fails, the epic launches as a plain
  ticket. The launch checks again under the lock for a run that opened on the
  epic during the preview, so the ticket still takes the watcher brief.
- **Flow picks.** A pick claims every issue it plans to launch before it lets
  go of `flow_lock` for the first preview, then takes the lock again for each
  launch. Before it launches, it checks again that the issue's run is still
  active and holds it, or for an issue with no run, that no run took it
  during the preview, and that the issue's parent and file conflicts still
  allow it. An issue another launch claimed first is deferred to the next pick and is
  not marked skipped.
- **Launch cards.** The answer to a launch card checks the card against a
  fresh flow view and resolves it under `flow_lock`, so a flow pick during the
  preview cannot retire it. It then claims the issue, previews without the
  lock, and runs the same checks as a flow pick once it has the lock back.

Option 1 still shows the row for the whole preview, which is the bug #442
reported. Option 2 starts the thread before the preview, but the brief has to
say whether the ticket is an epic, and ADR 0021 already ruled out a second
launch path.

### Consequences

- Good: a slow epic preview delays only its own launch, and the board shows
  the ticket once t3cm starts its thread.
- Good: a launch that fails or times out leaves no row and no claim, and one
  whose caller leaves mid-preview launches once.
- Bad: claims live only in memory and do not survive a restart, which costs
  nothing because the launch a claim covers dies with the process too.
- Bad: an epic whose preview takes more than 6 seconds launches without its
  run card, until the preview reads only the epic's own repositories
  (issue #442, part 2).
