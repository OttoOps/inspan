---
status: "superseded by ADR 0108 for idle tickets and tickets that wait on a person keeping their slots, and for counting without live status; the rest stands"
date: 2026-12-01
---

# Count execution slots beside the ticket cap

## Context and problem statement

The board had one budget, `maxTicketsTotal`, and every open ticket took one
slot of it. That one number capped how much work sat open on the board and,
through the flow, how much work ran. A ticket parked
for a review or an approval held a slot as firmly as one with workers
building, so the flow stopped launching while nothing ran. A ticket that ran
two workers in parallel held one slot, so the count said less was running
than was. ADR 0021 added a third case: an epic's watcher held a slot for its
whole run while it only waited on the run's messages, which #529 PR 1
already took out of the count.

Issue #529 asks for two budgets: open work in progress, and work that runs
now.

## Decision drivers

- A config written before the change loads and behaves the same.
- The flow is the only launcher that runs unattended, so it is the one that
  needs a running-work limit. A person launching by hand decides for
  themselves.
- A ticket that has started a piece of work must not be stopped partway
  through it, such as by refusing its second worker.
- The count comes from state the service already holds, with no polling of
  threads.

## Considered options

1. Keep one budget and leave paused and waiting tickets out of it.
2. Add `maxActiveWork`, an execution-slot budget, beside `maxTicketsTotal`,
   and count execution slots per ticket by what it is doing.
3. Count execution slots from each thread's live T3 status (running or idle).

## Decision outcome

Chosen option 2.

- **Config.** `maxActiveWork` is optional and defaults to `maxTicketsTotal`.
  Validation holds `flow.maxTickets <= maxActiveWork <= maxTicketsTotal`, and
  a flow run's `slots` must not be above `maxActiveWork`.
- **Counting.** An epic's watcher takes 0, using the same watcher rule as
  the ticket cap. A paused ticket takes 0. An unpaused ticket takes one slot
  per open, unpaused worker, at least 1, so the hand-off from planning to
  the first worker leaves the count unchanged. A ticket that is idle or waits
  on a person keeps its slot until someone pauses it. A launch or a worker
  still waiting to join takes 1.
- **Gates.** Flow picks and flow runs launch only while both budgets have
  room. Manual launches (the Launch form, `wf.launchTicket`, `wf.dispatch`)
  check `maxTicketsTotal` alone. `wf.openChild` never refuses a worker for
  slots, so the execution cap is soft: a ticket can fan out past it, and the
  flow waits until the count drops.
- **Reporting.** `GET /api/state` adds `maxActiveWork` and
  `capacity.activeWorkUsed`, `activeWorkCap` and `activeWorkFree`, and
  `activeRunningWorkers` counts each running worker, so a ticket with two
  running workers counts twice.

Option 1 would make `maxTicketsTotal` stop meaning open work, and it leaves
a ticket with two workers counted as one. Option 3 ties the flow to a
status that flips with every turn: a ticket between turns would free a slot,
the flow would launch into it, and the ticket would then run over the
budget. Pausing is an explicit act that the user or the thread controls.

### Consequences

- Good: with `maxActiveWork` below `maxTicketsTotal`, tickets parked for
  review or approval stay open without holding back the flow, once paused.
- Good: an old config needs no change, and both budgets match until a
  user sets the new key.
- Bad: an unpaused idle ticket still holds a slot. The flow waits on a
  ticket nobody paused, which is the price of not reading live status.
- Bad: the execution count can go past the cap when a ticket fans out, so
  `activeWorkUsed` can exceed `activeWorkCap`. `activeWorkFree` stops at 0.
- This supersedes ADR 0021's consequence that the watcher takes a ticket
  slot and counts against `maxTicketsTotal` for the whole run: a watcher
  holds neither kind of slot while its run is active or paused.
