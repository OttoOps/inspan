---
status: accepted
date: 2026-12-01
---

# An unconfirmed launch keeps its reservation and resends its stored request

## Context and problem statement

A board launch and a board question each call `t3_thread_launch` with a
`clientRequestId`. Until issue #440, that id was random per call and lived
only in memory. When the call failed, t3cm dropped the ticket's `pending`
row and refunded its pool pick, even when T3 had made the thread and only the
reply was lost. Retrying then made a second thread, and the first one ran
untracked with no pick to account for it.

T3's tool contract says to retry "after an error or lost reply" with the
same `clientRequestId`, and T3 answers that retry with the thread it already
made.

## Decision drivers

- One launch makes at most one thread, across lost replies and restarts.
- A pool pick is refunded once, and only when no thread came of it.
- A launch that T3 refused still fails at once, with an error card.
- `pending` rows stored before this change still load.

## Considered options

1. Keep the random id and treat every error as a failure.
2. Retry the call once in place with the same id, then give up.
3. Store the id and the whole request before the call, and resend the stored
   request until T3 either confirms or refuses it.

## Decision outcome

Chosen: option 3.

- **Stages.** A board launch's `pending` row carries a `stage`:
  `preparing` when the label is reserved, `dispatching` once the request is
  stored, and `awaiting_join` once T3 names the thread. The row stores its
  `clientRequestId` from `preparing` on, and in `dispatching` it also stores
  the request and the pick (its sequence number, pool and credit debit). A
  board question stores the same things in its own `ask_launches` row before
  the call, and that row becomes the question's `asks` row in one
  transaction once T3 names the thread.
- **What counts as unconfirmed.** A `T3Error::Unavailable` (T3 unreachable,
  a timeout, a dropped connection) is unconfirmed: the row and the pick stay.
  A tool error, or a reply with no `threadId`, is a refusal: the row goes,
  the pick is refunded, and the board gets an error card.
- **Resending.** Each board pass resends every `dispatching` row and
  `ask_launches` row that no launch in this process is still waiting on,
  with its stored request and id. The first pass after a restart does the
  same, and drops any `preparing` row left by the old process, because T3
  was never called for it. A confirmed resend binds the thread and the pick;
  a refused one drops the row and refunds the pick once; an unconfirmed one
  waits for the next pass.
- **Matching the request.** A reply, first or resent, acts only on the row
  that still holds its `clientRequestId`. A late reply for a row that a new
  launch of the same label has replaced leaves the new row alone. A refusal
  refunds the pick and drops the row in one transaction, so a restart cannot
  leave one done without the other.
- **Early joins.** A ticket can join before T3 confirms its launch. The join
  saves the link but leaves a `dispatching` row, its stored request and its
  pick as they are, because the join alone does not prove the joining thread
  is the one T3 launched. The row settles once T3 names the thread, from the
  caller's reply or a resend.
- **Post-launch steps.** A `dispatching` row also stores the steps its caller
  runs once T3 names the thread: an epic's run card offer, taking the issue
  off the new issues, moving its project status, and noting a dispatch on the
  board question that asked for it. Once T3 names the thread, the steps move
  to the `launch_after` queue, keyed by thread,
  and leave it only after the last step runs. The caller that saw the launch
  confirmed runs them; otherwise each board pass runs every queued entry that
  no caller is running. A restart between the confirmation and the last step
  leaves the entry queued for the next pass. Each step is idempotent, so an
  entry run twice does no harm.

Option 1 is the bug. Option 2 still loses the thread when T3 is down for
longer than one retry, and a restart in between still loses it.

### Consequences

- Good: a lost reply, a T3 restart, or a t3cm restart mid-launch ends in one
  thread with its pick bound, or in one refund.
- Good: rows without a stage, written before this change, are left as they
  were.
- Good: a launch confirmed by a resend, or one cut short by a restart, still
  gets its post-launch steps.
- Good: a stray join or a late reply cannot take another launch's pick or
  drop its stored request.
- Bad: a launch made while T3 is down holds its board slot and its pick until
  T3 answers, and the caller gets an "unconfirmed" result instead of a
  failure.
- Bad: post-launch steps run up to one board pass late when the caller did
  not see the launch confirmed.
- Bad: a ticket that joins while T3 is down shows as both joined and
  launching until a resend confirms it.
