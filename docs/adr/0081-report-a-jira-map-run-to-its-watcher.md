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

- **Unified, link-bound, idempotent watcher routing.** `epic_watchers` handles
  `RunTarget::Map` alongside `RunTarget::Epic`, selecting only open board
  links whose live `jira_ticket(issue.unwrap_or(label))` matches the map (never
  relying on a stale run offer card whose thread rejoined on another issue;
  `epic_offer_on_join` also verifies live map identity inside one transaction
  that consumes the offer and either enqueues a bound start wake or raises the
  offer card and sets the gate, and `close_spent_run_card` uses
  `waiting_resolve_telling_bound` to read the live card target, reject if an
  open run holds the map, verify identity, and bind spent-card wakes inside one
  transaction). Queued map wakes carry `outbox.target_binding`,
  `outbox.target_map`, and a persisted `outbox.client_request_id` (known legacy
  board-sent start wakes in pre-upgrade databases are classified from the full
  `messages` body via handle and migrated via `parse_issue` with verified
  site+key and a persisted request ID, while mismatched, bare-key, site-less
  spent-card, or pruned-body truncated board wakes are deleted). Start wakes,
  offer-card resolution, and retirement of queued spent-card wakes commit inside
  `flow_run_add_map` and `flow_run_edit_map_with_card`, and terminal offer-card
  resolution commits inside `flow_run_finish_map` and `flow_run_cancel_map` so
  late reports never close a newer offer card. `wf::bind`, `offer_epic_run`,
  `move_thread` (locking both source and destination ends), board
  `close_ticket`, watcher self-handoff, and `flush_outbox` serialize on the
  cross-process recipient dispatch lock, `flush_outbox` re-checks both
  `target_binding` and `target_map` per batch under `config_publish_lock` right
  before sending and sends idempotent bound wakes individually with their
  persisted `clientRequestId`, `rebind_checked` validates both the source
  binding and that the destination has no open link and migrates
  `FlowRun.mapNotices` (and pending `map_decision_meta`) to the fork in the
  same transaction, `outbox_ack` releases pending `map_decision_meta`
  signatures when a decision wake is discarded rather than delivered, and
  `wf.adopt` never retargets bound wakes.
  `tell_late_watchers`, `late_notice_on_join`, and durable `board_tick`
  recovery (`deliver_unheard_map_runs`) ensure an unheard finish, cancel, or
  pending active decision reaches a watcher across restarts and late joins,
  distinguishing open replacement runs from already-ended successors.
- **Atomic, generation-checked, per-watcher-binding once-per-decision
  reporting.** `FlowRun` persists `mapNotices` (omitted from public summaries)
  keyed by watcher binding (`thread#binding` -> child key -> signatures):
  `stalled`, `launchFailed`, `blockerDropped:<on>`, `unapproved`, `unresolved`,
  `unconfirmed`, `parents`, `cycle`, `external:<on>`, `blockerUnread:<on>`,
  `unread`, `unrouted`, `inRun`, `left`, and `mapAmbiguous` (for ambiguous
  child links on the map itself).
  - `Store::flow_run_tell_map` runs in one `IMMEDIATE` SQLite transaction that
    reads live open board links, validates the run's `control_epoch`,
    `approvals`, the read's `ticket_epoch`, and the `map_refresh` generation,
    records notice signatures, and inserts `msgs` and bound `outbox` rows
    together; the caller flushes the outbox afterward. `map_refresh` persists
    `approvals` alongside `ticket_epoch` on each graph so stale graphs from an
    earlier approval never pair with a newly approved run at start, during
    planning, or on cancel. Both `wf.flow.retry` and `wf.flow.drop` bump
    `ticket_epoch` to fence stale concurrent planners.
  - Terminal reports keep `unheard = true` until `outbox_ack_delivered` commits
    T3 acceptance, deduplicating live pending terminal rows directly from
    `outbox` (`map_terminal_seq`) so usage-limit moves (`Store::rebind`) never
    duplicate and sole-watcher closes before delivery cleanly replay to a
    replacement watcher.
  - Because signatures are tracked per watcher binding, a replacement watcher
    that joins while a decision is still unresolved receives it once, and
    closed watcher bindings are pruned.
  - A child's signatures clear across all bindings once it returns to a
    non-decision state (`start`, `ready`, `waiting`, `running`, `closed`,
    `dropped`) or when `wf.flow.retry` or `wf.flow.drop` acts on it, so a
    later stall or failure after a retry notifies again once. Transient read
    errors do not clear prior signatures. An approved child that leaves the map
    after `launchFailed` still emits `left` so the watcher can seek
    re-approval.
  - `stalled` requires a complete refresh read taken after the child's ticket
    closed (`read.control_epoch == run.control_epoch && read.ticket_epoch ==
    run.ticket_epoch && !read.open.contains(id)` AND `child.read.fetched_at >=
    member.closed_at`), with `map_start` stamping pre-read `ticket_epoch` and
    ticket closes dropping cached Jira reads. This prevents false stall notices
    on parallel handoffs and membership re-approvals.
  - `unread` and `blockerUnread` wait while a Jira connector read request is
    still in flight (`Reason::Requested` or an open `JiraKind::Read` request).
  - Launch failures recorded in `dispatch_map` notify watchers right after
    dispatch without waiting for the next refresh.
- **Final and cancel reports.** `FlowRun::approve` records departed unlaunched
  members in `mapRemoved` (omitted from public summaries) so re-approval never
  silently drops an approved child from the final accounting. Inside
  `flow_run_finish_map` and `flow_run_cancel_map`, `FlowRun` atomically
  persists `unheard = true`, `mapOutcomes` (every approved child plus
  `mapRemoved`), and `mapExcluded` (unconfirmed, contradictory-parent, `inRun`,
  other outside children, and map-level ambiguous references). On cancel,
  `flow_run_cancel_map` validates `control_epoch`, `ticket_epoch`, `approvals`,
  and refresh generation inside the cancel transaction, requires post-close
  child evidence before confirming a terminal or stalled status, otherwise
  labels Jira status explicitly as unverified or unknown (with last-observed
  time when known), and includes known outside candidates plus an
  incomplete-inventory notice when no fresh full read was available.
- **`inspan-ticket` watcher procedure.** `skills/inspan-ticket/SKILL.md` adds
  `### Jira map runs` beside `### Epic runs`, covering offer/answer, watching
  and answering connector read requests, keeping one `map_decision` gate open
  at a time so concurrent decisions do not supersede earlier cards, acting via
  `wf.flow.retry` / `wf.flow.drop` or membership re-approval, keeping the map
  open until every child has an accounted-for disposition on both finish and
  cancel (checking `wf.flow.runs()` when a report notes a later run), and
  enforcing tracker approvals for every Jira comment, transition or close
  (never substituting `gh issue close` or `wf.issueStatus` for a Jira
  transition).

Option 2 loses deduplication and unheard final/cancel reports across service
restarts. Option 3 leaves the watcher silent until stall nudges fire and
repeats already-seen decisions.

## Consequences

- Good: a map's watcher hears start, each unresolved child decision once per
  watcher binding, and a final or cancel report accounting for every child,
  surviving restarts, multi-process races, replacement watchers, and late joins.
- Good: normal child handoffs, parallel handoffs, and pending connector read
  requests never emit spurious stall or unread notices, and stale offer cards,
  legacy outbox rows, adoption, or held wakes never cross into a different
  issue's thread.
- Bad: `FlowRun` JSON rows carry four additional internal fields
  (`mapNotices`, `mapOutcomes`, `mapExcluded`, `mapRemoved`) stripped from
  public summaries, and `outbox` carries five optional columns
  (`target_binding`, `target_map`, `client_request_id`, `map_terminal_seq`,
  `map_decision_meta`).
- Neutral: `inspan-ticket` launch briefs and spent-card notices for Jira maps
  now point directly to `"Jira map runs"` while GitHub epics keep `"Epic runs"`.
