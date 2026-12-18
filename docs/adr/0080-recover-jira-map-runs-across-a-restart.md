---
status: accepted
date: 2026-12-17
---

# Recover Jira map runs across a restart

## Context

[ADR 0079](0079-refresh-jira-map-runs-in-the-background-and-release-on-delivery.md)
refreshes each active Jira map run in the background and keeps the run's last
graph, `closed` coverage and reset epoch in memory only. That leaves four gaps
across restarts and multiple processes:

1. A crash between T3 launching a child's ticket thread and `dispatch_map`
   saving `launched: true` on `FlowRun` leaves the child marked unlaunched.
   Once that ticket closes with Jira still open, the run launches the child a
   second time.
2. A child launched as a board ticket outside the run is held while its ticket
   is open, but once that ticket closes undone the run still has `launched:
   false` and launches a duplicate.
3. A failed (`launchFailed`) or stalled (`stalled`) child has no run-level
   recovery action: a person cannot retry it or drop it from the run without
   working around it in Jira.
4. Keeping `MapRefresh` state in memory means an active run waits for a fresh
   refresh after every restart, a pause and resume made by another process
   (such as `inspan stdio`) between watcher passes can go unseen by the
   service ([#1314](https://github.com/OttoOps/inspan/issues/1314)), and a
   ticket that opens and closes between two refreshes on a connector-only site
   can leave a stale stored answer behind
   ([#1313](https://github.com/OttoOps/inspan/issues/1313)).

## Considered options

1. Record each child's launch intent on `FlowRun` before calling T3, match
   intents to store links, pending rows and T3 threads on recovery, adopt
   external open tickets, add `retry` and `drop` child actions, persist
   `MapRefresh` snapshots in SQLite, and guard reads with stored control and
   ticket epochs on `FlowRun`.
2. Rely only on board `pending` launch recovery and drop all refresh state on
   restart.
3. Add a separate per-child journal table outside `flow_runs`.

## Decision

Chosen option 1.

- **Launch intent and crash recovery.** Before `dispatch_map` calls
  `launch_unlocked`, it mints the launch's `launchId` and `clientRequestId`
  and atomically saves `intent: { launchId, clientRequestId, at, project? }`
  on that `MapMember` in `flow_runs`, then passes both ids into `Prelaunch`
  so the board `pending` row, ticket brief and T3 request use those exact ids.
  On `board_tick` (after `resume_launches`) and before planning in `flow_pass`,
  `reconcile_map_runs` resolves every pending `intent`:
  - A matching board `Link` (open or closed) by `launchId`, a `Pending` row
    with a bound `thread`, an open board ticket on that Jira issue, or a
    closed board link opened at or after `intent.at` promotes the member to
    `launched: true` and records `thread`.
  - An unbound `Pending` row keeps the intent while `resume_launches` finishes
    it.
  - Otherwise recovery checks T3 (`launch_status_with_namespace`, then a
    bounded `list_threads` scan checking opening messages for `launchId`). A
    match promotes the member to `launched: true`; an inconclusive or
    unavailable T3 check holds the intent fail-closed; only a clean negative
    scan clears `intent` so the next pick launches the child once.
  - While `intent` is set, planning treats the child as running (holds its run
    slot and file conflicts, and never launches a duplicate or finishes the
    run).
- **External tickets and manual completions.** When a board ticket opens for an
  approved child of an open map run (on `join`, `map_start` or
  `reconcile_map_runs`), the run adopts it (`launched: true`, `thread`,
  clearing `failed` and `dropped`). Manual completions in Jira continue to
  take precedence over `failed`, `stalled` and `dropped`, freeing dependents
  once delivered with no open ticket.
- **Retry and drop.** `wf.flow.retry({ run, child })` and
  `POST /api/flow/runs/{id}/retry` clear `launched`, `failed`, `dropped` and
  `thread` on a failed, stalled or dropped child with no open ticket or
  in-flight launch, and run a flow pick when the run is active.
  `wf.flow.drop({ run, child })` and `POST /api/flow/runs/{id}/drop` mark a
  failed or stalled child `dropped: true` without mutating Jira, hold
  dependents blocked by it as `blockerDropped`, and let the run finish once no
  unsettled work remains.
- **Persisted refresh state and cross-process epochs.** A `map_refresh` table
  in `store.db` persists each active map run's `controlEpoch`, latest graph
  (preserving `unsure` candidates separately since `JiraMapGraph.unsure` is
  skipped in public JSON), `startedAt`, `open`, `covered` and `closed`
  coverage. `FlowRun` stores two monotonic counters (omitted from public
  summaries):
  - `controlEpoch`, bumped atomically with deleting the run's `map_refresh`
    row on every `pause`, `resume` or `cancel`. Every refresh write, hydration
    and pick checks `controlEpoch`, so a pause/resume/cancel from another
    process between watcher passes immediately invalidates the service's
    in-memory graph, in-flight reads and `closed` coverage (#1314).
  - `ticketEpoch`, bumped whenever an approved child's board ticket opens or
    closes (and closing also drops that child's stored Jira connector answer
    and open read requests). `MapRead::last` requires both `controlEpoch` and
    `ticketEpoch` to match the live run, preventing a connector answer or
    in-flight read from before a ticket closed from finishing the run (#1313).
  Active runs hydrate their fresh (`<= 30 min`) persisted refresh state after a
  restart without waiting for a first refresh, while paused and cancelled runs
  clear their persisted refresh row so they launch nothing across a restart
  and resume always rechecks Jira.

This supersedes ADR 0079 for keeping refresh graphs and coverage in memory
only; the rest of ADR 0079 stands.

Option 2 still loses `launched` on a crash after `bind_launched` and still
stalls every active run on restart. Option 3 splits member state across two
tables without avoiding transactional updates to `flow_runs`.

## Consequences

- Good: a crash at any point of a child launch ends with at most one T3 launch
  per child, and active runs resume planning immediately after a restart when
  their persisted refresh is fresh.
- Good: cross-process pause, resume, cancel and ticket close events are
  linearized through `store.db` without relying on watcher polling windows.
- Good: operators can recover failed or stalled map children directly with
  `retry` or `drop`.
- Bad: reconciling a post-crash intent whose `Pending` row was lost requires a
  T3 status check and, on harnesses without `launch_status`, a bounded thread
  list scan.
- Neutral: watcher notices on start, finish, cancel and child decisions remain
  for PR 3 of #1206.
