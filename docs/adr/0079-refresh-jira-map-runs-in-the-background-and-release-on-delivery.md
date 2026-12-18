---
status: "superseded by ADR 0080 for keeping refresh graphs and coverage in memory only; the rest stands"
date: 2026-12-17
---

# Refresh Jira map runs in the background and release on delivery

## Context

[ADR 0074](0074-start-a-jira-map-run-from-its-approved-membership.md) reads
every active map run's graph inside each flow pick, up to four maps at once
under one 20-second deadline. A map whose read takes longer never advances.
The read asks no thread, so on a site the service reaches only through an
agent's Jira connector
([ADR 0068](0068-read-jira-through-an-approved-agent-connector.md)) a run
advances only while some other read keeps answers fresh. The planner also
frees a dependent as soon as its blocker is done in Jira, while the
blocker's own ticket may still be delivering it.
[#1206](https://github.com/OttoOps/inspan/issues/1206) asks that a merged
change, an idle thread and a Jira status count together. A child counts as
finished only when both Jira and its ticket say so. Each project names its own
terminal statuses.
[ADR 0077](0077-show-a-jira-map-run-from-its-last-read.md) shows each map run
on the board from the last graph a pick or a start read, and has each pick
read paused runs too, so the board depends on the pick's reads.

## Considered options

1. Refresh each active map in the background on its own schedule, keep the
   last graph per run, and plan picks from it. Ask the map's board ticket for
   connector reads. Free a dependent only once its blocker is delivered in
   Jira and its ticket has closed.
2. Keep reading in the pick and raise the deadline.
3. Free a dependent when its blocker's ticket closes, whatever Jira says.

## Decision

Chosen option 1.

- **Refresh.** On each watcher pass, the service starts a read for every
  active map run that has none under way and whose last read finished at
  least 60 seconds ago. Each read runs in its own task, at most four at once,
  with a 10-minute limit. A read that returns the map's graph keeps it as the
  run's graph, with the time the read started. A read that fails, runs out of
  time or finds the map under another key drops the run's graph. A read never
  replaces the graph or the failure of a read that started after it. Each
  graph keeps the run's children that had an open ticket when its read
  began. When the kept graph changes anything a plan reads (statuses, read
  verdicts, links or diagnostics; read times don't count) or those children,
  the service marks a pick due and wakes the watcher. A start keeps the graph
  it read. A pause or a cancel drops the run's graph, a read under way when the
  run is paused never lands, and a resume reads the map again at once, even
  while an earlier read is under way; picks plan nothing for the run until a
  read started after the resume lands. Graphs live in memory, so after a restart a run
  plans nothing until its first read, and a process that runs no watcher,
  such as a thread's stdio process
  ([ADR 0066](0066-register-codex-over-stdio.md)), leaves map runs to the
  service.
- **Picks.** A flow pick plans each active map run from its kept graph,
  when that graph is at most 30 minutes old, and reads no run's map. A run
  with no graph waits. A pick still reads the map of each open run card that
  [ADR 0078](0078-offer-a-jira-map-run-from-launch.md) offers, within 20
  seconds, to close a spent card. The checks before each launch stay as ADR 0074 has
  them: the child and each blocker it names are read from Jira again, and a
  blocker that read names also needs its ticket closed, checked again as
  the launch reserves its board ticket.
- **Run list.** Every refresh read and every start keeps its graph as ADR
  0077's last read. The service also reads each paused run's map on the same
  schedule, only for the run list, asking no agent. This replaces ADR 0077's
  reads in each pick.
- **Connector reads.** A refresh reads on behalf of the map's watcher, the
  open board ticket whose issue is the map. On a connector-only site, the
  reads ask that thread, and only while it holds the link the refresh found:
  a thread that rejoins as other work is not asked, a request still queued
  for it is dropped before delivery, and an answer from a thread that
  rejoined after it was asked is refused. A map with no open board
  ticket asks no one, as before.
- **Completion.** A child is delivered or dropped only when its read is
  `complete` with no gaps and its status is terminal. An inaccessible,
  partial, stale or requested read is never terminal. A blocker frees the
  children it blocks only once it is delivered and has no open board ticket
  or pending launch. A blocker that is dropped holds them as `blockerDropped`
  until a person drops the link or settles the child. A run turns `done` only
  from a graph whose read began after every approved child's ticket closed,
  once it shows each approved child still in the map delivered or dropped.
  The first refresh that finds none of them with an open ticket drops their
  stored connector answers and open read requests before it reads, and
  drops them again once a child that drop did not cover joins or a child a
  read in full left off the map comes back, so an answer
  to a request made while a ticket was open never finishes the run. A read
  that finds an approved child's ticket open never finishes it, and a pause,
  resume or cancel starts the rule over.
- **Terminal statuses.** `trackers.jira.<KEY>.terminal` names `delivered`
  statuses and, optionally, `dropped` ones, matched by status name ignoring
  case. With it, only the statuses it names are terminal. Without it, Jira's
  done status category means delivered and no status means dropped, as
  before. On a key whose entry names a `site`, it applies only to that site.

This supersedes ADR 0074 for when a map run reads its maps, for the agent
reads a refresh makes, and for when a blocker frees its children; the rest
of ADR 0074 stands.

Option 2 still holds every GitHub pick on Jira and still drops a map whose
read outlasts the deadline. Option 3 frees dependent work when a ticket
closes, not when the team has delivered it, and reads a cancelled ticket as
finished.

## Consequences

- Good: a slow map still advances, and GitHub picks never wait on a map's
  read. They still wait on the few reads before a map child's launch.
- Good: a run on a connector-only site keeps advancing while its map's
  ticket answers read requests.
- Good: dependent work waits for delivery in Jira and for its blocker's
  ticket to close, and a dropped blocker never frees it.
- Bad: a change in Jira reaches a pick after one refresh, about a minute plus
  the read's own time.
- Bad: on a connector-only site, the map's ticket is asked again for each
  ticket of the map once its stored answer is five minutes old.
- Bad: after a restart a run launches nothing until its first refresh ends.
- Bad: a blocker whose ticket never closes holds its dependents until a
  person closes or settles that ticket.
- Neutral: recovering stalled or failed children, launches across a restart
  and notices to the map's ticket are left to the later parts of #1206.
