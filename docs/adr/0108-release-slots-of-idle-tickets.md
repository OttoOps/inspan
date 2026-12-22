---
status: accepted
date: 2026-12-22
---

# Release the slots of tickets that have been idle for a while

## Context

[ADR 0028](0028-execution-slots-beside-the-ticket-cap.md) keeps an idle
ticket's execution slot until someone pauses the ticket, because the count
read no live status. Flow slots follow the same rule.
[#1527](https://github.com/OttoOps/inspan/issues/1527) shows the cost. Tickets
that stopped days ago or wait on an answer fill every slot, so the flow starts
nothing while the board does no work.

The service now reads every open thread on each watcher pass, so it knows
when each one last ran.

## Considered options

1. Keep the slot until a pause or a close, and tell people to pause.
2. Free the slot as soon as nothing runs.
3. Free the slot after a ticket and its open workers have run nothing for a
   set time.
4. Pause the ticket after that time.

## Decision

Choose option 3. `flow.idleReleaseMinutes` sets the time, 120 minutes by
default, and `0` never releases a slot.

A ticket is idle when its own thread and every open link under it have run
nothing for that long. An idle ticket takes no flow slot and no execution
slot, even while it waits on a person, and it takes both back when any of
those threads runs.

A thread's idle time starts when its latest run ended. T3 also moves a
thread's `updatedAt` for changes that run nothing, so the service uses that
only when T3 gives no end time for the run. A thread that waits on another
thread or on a background task is busy, and its idle time starts on the first
read after the wait ends.

A ticket keeps its slots when the service can't tell whether it is idle. That
covers a thread not read since the service started, a failed last read, a last
read more than three watcher passes old, a thread with no time to go by, and a
worker that has not joined.

`maxTicketsTotal` still counts every open ticket, and a flow run's own slots
still count every member it started.

Option 1 is the behavior #1527 reports. ADR 0028 rejected option 2 because a
ticket between turns would lose its slot, and that still holds. Option 4 would
also stop the nudges that get a stalled ticket moving, and someone would have
to resume the ticket.

## Consequences

The flow can fill a slot nobody is using without anyone pausing a ticket.

A ticket that runs again can take the count past `maxTickets` or
`maxActiveWork`. The service stops nothing. The flow waits until the count
drops, as it does when a ticket is resumed or opens more workers.

The default applies to configs written before this release, so their idle
tickets start to free slots on upgrade. Set `0` to keep the old rule.

After a restart, idle tickets hold their slots until the first watcher pass
reads them.

This supersedes ADR 0028 for idle tickets and tickets that wait on a person
keeping their slots, and for counting without live status. The rest of ADR
0028 stands.
