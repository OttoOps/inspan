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

- **Launch intent and crash recovery.** `dispatch_map` passes a
  `MapLaunchGuard` (run seq, `controlEpoch`, child site/key, `launchId`) and
  `clientRequestId` into `board::launch_unlocked`. Inside `reserve_label`, one
  `IMMEDIATE` SQLite transaction verifies the run is still `Active` at that
  `controlEpoch` and no open ticket or pending launch holds the child, inserts
  the `Pending` row (`stage: Preparing`, `mapRun: guard`), and writes
  `intent: { launchId, clientRequestId, at, project?, label?, controlEpoch?,
  dispatched: false }` onto the `MapMember` in `flow_runs`. Right before the
  first HTTP POST to T3 (`pending_launch_target`), another `IMMEDIATE`
  transaction re-checks `Active` and `controlEpoch`, clears `awaitingPost`,
  flips `intent.dispatched = true`, and records the actual T3 session
  `launchNamespace` and `expectedThread` on both `pending` and `flow_runs`.
  On `board_tick` (after `resume_launches`) and before planning in `flow_pass`,
  `reconcile_map_runs` resolves every pending `intent`:
  - `resend_launch` routes guarded map launches through `find_existing_launch_thread`
    first, binds any existing thread (even across T3 session renewal or a
    subsequent pause/cancel), refuses unsent `awaitingPost` rows when the run
    moved, and only resends when the T3 session namespace and expected thread
    still match the original launch.
  - A matching board `Link` (open or closed) by `launchId` or `expectedThread`,
    a `Pending` row with a bound `thread`, an open board ticket on that Jira
    issue, or an unlabeled closed board link verified by `launchId` in its
    opening message promotes the member to `launched: true` and records
    `thread`.
  - An unbound `Pending` row keeps the intent while `resume_launches` finishes
    it; a provably unsent intent (`dispatched: false`) with no `Pending` row
    clears immediately without calling T3.
  - Otherwise recovery checks T3 (`expectedThread`, `launch_status_with_namespace`
    confirming `NotFound`/`Rejected` only in the original namespace, then a
    cursor-resuming `list_threads` scan checking opening messages for
    `launchId`). When T3 finds an orphaned thread whose board `Pending` row is
    gone, recovery restores an `AwaitingJoin` `Pending` row before clearing
    `intent` so the worker's `wf.join` succeeds. The paginated thread-list scan
    is positive-match only: it never clears an intent as absent. Only
    `dispatched: false` with no `Pending` row or a same-namespace `NotFound`/
    `Rejected` from `t3_thread_launch_status` clears an intent automatically;
    an unverified miss (for example, a crash after the pre-POST target commit
    followed by T3 OAuth session renewal before recovery) holds the reservation
    fail-closed until the thread appears or an operator drops the stuck launch.
  - While `intent` is set, planning treats the child as running (holds its run
    slot and file conflicts, and never launches a duplicate or finishes the
    run).
- **External tickets and manual completions.** Board ticket bind (`join` /
  `init`), pending thread bind (`bind_launched`), board ticket close
  (`save_ticket_close_jira`), and pending drop/fail atomically adopt the
  child's thread onto holding map runs and bump `ticketEpoch` inside the same
  SQLite transaction (`map_start` and `reconcile_map_runs` also adopt already
  open tickets). Manual completions in Jira continue to take precedence over
  `failed`, `stalled` and `dropped`, freeing dependents once delivered with no
  open ticket.
- **Retry and drop.** `wf.flow.retry({ run, child })` and
  `POST /api/flow/runs/{id}/retry` clear `launched`, `failed`, `dropped` and
  `thread` on a failed, stalled or dropped child with no open ticket or
  in-flight launch, bump `ticketEpoch`, drop any stored connector answer for
  that child, and run a flow pick when the run is active.
  `wf.flow.drop({ run, child })` and `POST /api/flow/runs/{id}/drop` mark a
  failed or stalled child `dropped: true` without mutating Jira, hold
  dependents blocked by it as `blockerDropped`, and let the run finish once no
  unsettled work remains (re-validating settlement against the live member
  states inside the finish transaction). Unqualified child keys match across
  all approved members and require a browse URL when two sites share a key.
- **Persisted refresh state and cross-process epochs.** A `map_refresh` table
  in `store.db` persists each active map run's `controlEpoch`, store-backed
  monotonic `generation` (updated on both successful and failed refreshes so
  older reads from another process can never restore a cleared or older graph),
  latest graph (preserving `unsure` candidates separately since
  `JiraMapGraph.unsure` is skipped in public JSON), `startedAt`, `open`,
  `covered` and `closed` coverage. `FlowRun` stores two monotonic counters
  (omitted from public summaries):
  - `controlEpoch`, bumped atomically with deleting the run's `map_refresh`
    row on every `pause`, `resume` or `cancel`. Every refresh write, hydration,
    launch reservation, pre-POST target commit and pick checks `controlEpoch`,
    so a pause/resume/cancel from another process between watcher passes
    immediately invalidates the service's in-memory graph, in-flight reads,
    pending unsent dispatches and `closed` coverage (#1314).
  - `ticketEpoch`, bumped atomically whenever an approved child's board ticket
    opens, closes, binds a thread, is dropped/failed pending, or is retried
    (and closing or dropping a pending ticket atomically deletes that child's
    stored Jira connector answer and open read requests in the same SQLite
    transaction). `MapRead::last` requires both `controlEpoch` and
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
