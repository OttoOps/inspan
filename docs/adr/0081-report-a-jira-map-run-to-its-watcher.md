---
status: accepted
date: 2026-12-18
---

# Report a Jira map run to its watcher

## Context

[ADR 0078](0078-offer-a-jira-map-run-from-launch.md) launched a Jira map's
board ticket as its watcher and sent a start notice when the run started,
[ADR 0079](0079-refresh-jira-map-runs-in-the-background-and-release-on-delivery.md)
refreshed active map runs in the background, and
[ADR 0080](0080-recover-jira-map-runs-across-a-restart.md) persisted launch
intents and refresh state and added `wf.flow.retry` and `wf.flow.drop`.
However, `epic_watchers`, `tell_watchers`, and `tell_late_watchers` in
`src/flow_run.rs` handled GitHub epics only. A Jira map's watcher never heard
when its run finished or was cancelled, never heard when a child stalled,
failed to launch, hit a dropped blocker, joined unapproved, or was skipped for
an unresolved reference, and the `inspan-ticket` skill had no Jira map watcher
section explaining how to act on those notices or how to respect Jira tracker
approvals.

## Considered options

1. Extend `epic_watchers`, `tell_watchers`, and `tell_late_watchers` to Jira
   map runs, persist per-child decision deduplication and final/cancel
   outcomes on `FlowRun`, and add a `Jira map runs` section to `inspan-ticket`.
2. Send map notices from an in-memory map watcher table outside `FlowRun`.
3. Rely on the watcher polling `wf.flow.runs()` on nudges instead of pushing
   notices.

## Decision

Chosen option 1.

- **Unified watcher routing.** `epic_watchers` handles `RunTarget::Map`
  alongside `RunTarget::Epic`, resolving open map run cards and open board
  links whose `jira_ticket(issue.unwrap_or(label))` matches the map (matching
  `watches_run`, `map_watcher`, and `map_run_view`). `tell_watchers` notifies
  every open watcher ticket and resolves matching run offer cards on start,
  finish, and cancel. `tell_late_watchers` and `late_notice_on_join` cover
  Jira map runs so a finish, cancel, or pending active decision reaches a
  watcher that joins late or after a restart, while skipping GitHub node
  lookups (`late_skipped_reads` / `late_notices_due`) for map runs.
- **Once-per-decision reporting.** `FlowRun` persists `mapNotices` (omitted
  from public summaries) mapping each child (`site|KEY`) to the stable
  decision signatures already sent to a watcher: `stalled`, `launchFailed`,
  `blockerDropped:<on>`, `unapproved`, `unresolved`, `unconfirmed`, `parents`,
  `cycle`, `external:<on>`, `blockerUnread:<on>`, `unread`, `unrouted`,
  `inRun`, and `left`.
  - A decision is recorded in `mapNotices` only when at least one open watcher
    received the notice; with no watcher open, it stays unsent until one joins.
  - A child's entry clears once the child returns to a non-decision state
    (`start`, `ready`, `waiting`, `running`, `closed`, `dropped`) or when
    `wf.flow.retry` or `wf.flow.drop` acts on it, so a later stall or failure
    after a retry notifies again once. Transient read errors do not clear
    prior signatures, avoiding duplicate notices when Jira recovers.
  - `stalled` requires a refresh read taken after the child's ticket closed
    (`read.control_epoch == run.control_epoch && read.ticket_epoch ==
    run.ticket_epoch && !read.open.contains(id)`), preventing false stall
    notices during normal completion handoffs.
  - `unread` and `blockerUnread` wait while a Jira connector read request is
    still in flight (`Reason::Requested` or an open `JiraKind::Read` request),
    preventing spurious notices while the watcher is answering connector reads.
  - Launch failures recorded in `dispatch_map` notify watchers right after
    dispatch without waiting for the next refresh.
- **Final and cancel reports.** Inside `flow_run_finish_map` and
  `run_set(Cancel)`, `FlowRun` atomically persists `unheard = true`,
  `mapOutcomes` (every approved child's outcome: `delivered in Jira`,
  `dropped in Jira`, `dropped from the run by hand`, `left the map`, or cancel
  state such as `ticket still running`, `launch failed`, `stalled`, or
  `not launched`), and any excluded candidates (`mapExcluded`), all omitted
  from public summaries. `tell_watchers` sends the report immediately when a
  watcher is open and clears `unheard` atomically via `save_heard`; otherwise
  `tell_late_watchers` delivers it once a watcher joins (unless a newer run
  has already started for the map).
- **`inspan-ticket` watcher procedure.** `skills/inspan-ticket/SKILL.md` adds
  `### Jira map runs` beside `### Epic runs`, covering offer/answer, watching
  and answering connector read requests, routing child decisions to the user
  and acting via `wf.flow.retry` / `wf.flow.drop` or membership re-approval,
  keeping the map open until every child has an accounted-for outcome, and
  enforcing tracker approvals for every Jira comment, transition or close
  (never substituting `gh issue close` or `wf.issueStatus` for a Jira
  transition).

Option 2 loses deduplication and unheard final/cancel reports across service
restarts. Option 3 leaves the watcher silent until stall nudges fire and
repeats already-seen decisions.

## Consequences

- Good: a map's watcher hears start, each unresolved child decision once, and
  a final or cancel report naming every child's outcome, surviving restarts
  and late watcher joins.
- Good: normal child handoffs and pending connector read requests never emit
  spurious stall or unread notices.
- Bad: `FlowRun` JSON rows carry three additional internal fields
  (`mapNotices`, `mapOutcomes`, `mapExcluded`), stripped from public summaries.
- Neutral: `inspan-ticket` launch briefs and spent-card notices for Jira maps
  now point directly to `"Jira map runs"` while GitHub epics keep `"Epic runs"`.
