---
status: accepted
date: 2026-12-21
---

# Remember Glance visits in the viewing browser

## Context

A returning operator wants to see which projects changed while away.
The history feed covers starts and merges over a limited window. It cannot
establish that a blocked project is now moving. The current board knows
which work is running but has no per-reader record of prior observations.

## Decision

Compare observations of the same group on the same board service session.
Keep one small record in local storage for this origin. It contains times,
digests of the service session and group identities, the last reported
project state and whether it had concurrent activity. Keep card text,
project names, issue references, worker handles and credentials out of the
record. Treat it as a convenience for display only. Never use it to select
the target of an action.

Take the observation while the overview heading is visible on a live,
unfiltered board. Allow a short read before remembering a new state.
Use the current observation to name groups and open evidence. Compare only
groups present in both observations. A project leaving the list says
nothing about completion. A change from blocked to waiting says nothing
about a restart. Count newly observed starts and merges only when the
available history covers the comparison interval.

## Consequences

A phone and a desktop have independent visits. Reloading the board
service starts a fresh comparison because its session changes. Missing
storage, unavailable browser digest support or a record older than seven
days gives a normal first look. The single record covers up to 256
initiative groups. It is overwritten by subsequent observations.
No new request, server-side reader identifier or cross-device sync is
required. Gaps between visits can conceal intermediate changes of state.
