---
status: accepted
date: 2026-11-28
---

# An epic's ticket offers a flow run and watches it

## Context and problem statement

ADR 0020 added flow runs over a lane or an epic's sub-issues, started from
the board. A ticket launched on an epic still split it into serial PRs, and
the flow held every sub-issue of an epic with an open ticket out of the
queue. On an epic with 15 mostly independent sub-issues, all of them waited
behind one worker. Issue #352 asks that a ticket on an epic start a run over
its sub-issues, with the same preview and rules as "Launch epic", and stay on
as the epic's watcher. This record covers where the run is offered, how the
epic's ticket stops holding the run's members, and how nested epics run.

## Decision drivers

- One entry point: `wf.launchTicket` serves the Launch tickets box, a flow
  pick and a launch card, so all of them should take the same path.
- The user still decides whether an epic runs as a flow run, and sees the
  same preview as "Launch epic" first.
- Every open card that names a ticket points at a joined, open link. The
  board and the reconcile rely on it.
- The ticket learns about the run without polling for it.

## Considered options

For the offer:

1. The ticket's skill previews the run and sends its own gate.
2. `wf.launchTicket` previews the run, launches the ticket with a note in its
   brief, and t3cm raises a gate card for the ticket that carries the epic.
3. A preview card with no ticket until the user confirms.

For the timing of the card:

1. As soon as `wf.launchTicket` returns.
2. When the ticket joins the board.

## Decision outcome

Chosen: offer option 2, with the card raised when the ticket joins, which is
timing option 2.

- **Detection.** For a GitHub issue, while the flow is on and `flow.launch`
  is not `off`, the launch reads the issue's sub-issues in one GraphQL read.
  With an open one, it builds the run preview. An epic whose preview has
  nothing to start or wait on launches as a plain ticket.
- **The offer.** The brief tells the ticket that the epic runs as a flow run
  in place of a serial split. t3cm keeps the offer in `meta` under the
  ticket's thread until the ticket joins, then raises a `gate` card with
  `run: { epic }` and the answers "start run" and "split serially", and sets
  the link's `epic_run` gate, so the watcher reads the wait as a wait. The
  card's Preview run… button opens the board's run dialog.
- **Starting.** "start run" calls `run_start` with the default slots; the
  dialog's Start run calls it with the slots the user set. Either way, the
  start resolves the epic's run cards. "split serially" goes to the ticket as
  any other answer does.
- **Watchers.** Each open board ticket on the epic is its watcher. t3cm sends
  each one a `[t3cm reply]` when the run starts, finishes or is cancelled. An
  epic launched while a run over it is open gets the watcher note in its
  brief and no card. A launched ticket that has not joined yet counts as a
  watcher too, so a run that starts before the join reaches it, and the join
  raises no card while a run over the epic is open, matched on the epic's
  canonical repository, so a renamed repository still finds the run. An epic
  run finishes only once every member is done and every sub-issue that
  already had a ticket at the start is closed on GitHub, so the finish
  message never reaches the watcher while one of them is open.
- **The parent hold.** The members of an active or paused epic run are never
  held by a parent's ticket, in `plan_flow` or in a pick's live recheck. The
  epic run's preview builds its forced view the same way. A lane run keeps
  the hold, and its preview still reports `parentTicket`.
- **Nested epics.** An epic run walks nested epics at any depth: their open
  sub-issues become members, and each nested epic is skipped with reason
  `epic` and recorded in the run's `nested`. Nested epics stay out of the
  other picks while the run is open, so a launch card never starts a second
  run under the first. A nested epic with more sub-issues than one read
  returns refuses the run, as the top epic does. Once every member under a
  nested epic is done, and every other sub-issue it had open at the start,
  one with a ticket or one the run skipped, is closed, the watcher hears it
  once and closes that nested epic, so an issue blocked by it can launch
  while the run goes on. Nested epics that
  come due together arrive in one message, deepest first, because a parent
  cannot close before its nested child does.

Offer option 1 leaves the board's preview out of reach, and nothing tests
that a launch offers the run. Option 3 needs a second launch path for the
ticket and leaves no thread to take "split serially". Raising the card at
launch time would make a card name a ticket that has not joined, which the
board's invariants refuse.

### Consequences

- Good: an epic's sub-issues launch in dependency order while its ticket
  watches, with one answer from the user.
- Good: the Launch tickets box, a flow pick and a launch card all offer the
  run, because each launches through `wf.launchTicket`.
- Bad: every launch of a GitHub issue costs one more GraphQL read while the
  flow is on, and an epic launch also reads the flow graph for its preview.
  While an epic run tracks sub-issues outside its members, each pick reads
  their state in one more GraphQL read.
- Bad: the watcher takes a ticket slot and counts against `maxTicketsTotal`
  for as long as the run lasts.
- Neutral: a ticket that never joins leaves its offer in `meta`, and the card
  appears if it joins later.
