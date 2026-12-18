---
status: accepted
date: 2026-12-17
---

# Offer a Jira map run from Launch

This supersedes the board API 400 refusal for Jira map previews in
[ADR 0073](0073-preview-a-jira-map-run-from-its-graph.md) and the board API
400 refusal for Jira map starts in
[ADR 0074](0074-start-a-jira-map-run-from-its-approved-membership.md).

## Context

[ADR 0073](0073-preview-a-jira-map-run-from-its-graph.md) and
[ADR 0074](0074-start-a-jira-map-run-from-its-approved-membership.md) left
`POST /api/flow/runs/preview` and `POST /api/flow/runs` refusing Jira maps
with a 400 while the board could not show a map run.
[ADR 0077](0077-show-a-jira-map-run-from-its-last-read.md) added map runs to
`wf.flow.runs()` and the Flow runs panel.
[#1205](https://github.com/OttoOps/inspan/issues/1205) asks Launch to
recognize a Jira map from the same entry point as an individual ticket,
resolve its T3 project before reading Jira, offer the epic start-or-decline
decision with a dependency preview, retry partial reads, pass the previewed
membership on start, and keep unreadable or plain Jira tickets on the plain
ticket path.

## Considered options

1. Reuse the epic launch offer path (`epic_run` gate card, `RunCard`,
   `RunDialog`, and `POST /api/flow/runs/preview` + `POST /api/flow/runs`),
   resolving the T3 project before any Jira read and carrying `site`, `key`,
   and confirmed `membership` on the offer card.
2. Add a separate board API and Launch flow exclusively for Jira maps.
3. Read Jira before resolving the T3 project so Launch can decide whether to
   ask for a project.

## Decision

Chosen option 1.

- **Project resolution first.** Before reading Jira for a map preview, Launch
  resolves the T3 project from `trackers.jira`, `trackers.hosts`, or an
  explicit `project`. A `trackers` target or explicit project title that
  matches more than one active T3 project is treated as ambiguous rather than
  picking the first project. Both the Launch drawer's project picker and
  `POST /api/launch` ask which project to use and make no Jira call until one
  project is chosen.
- **Map offer and watcher.** When the flow is on and `flow.launch` is not
  `off`, Launch previews a resolved Jira ticket after claiming it (excluding
  its own in-flight claim from its free slot count).
  - If an open map run already holds the map, the ticket launches as its
    watcher (`epicRun: { run }`) with no card.
  - If the preview finds children to start or wait on, or a partial read with
    candidate children or diagnostics, the ticket launches as a watcher and
    raises the `epic_run` gate card on join. Complete reads carry
    `run: { epic, site, key, membership }` and offer `start run` and
    `split serially`. Partial reads omit `membership` and offer only
    `split serially` on the card so the user opens the preview, sees what is
    missing, and retries before starting.
  - Declining (`split serially`) goes to the watcher ticket as a normal gate
    answer and starts no run and no children.
  - A plain Jira ticket with no runnable children launches on the plain ticket
    path with no `epicRun`. An unreadable Jira ticket still launches as a
    plain ticket with `epicRun: { unread }` carrying the reason.
- **Board API and RunDialog.** `POST /api/flow/runs/preview` and
  `POST /api/flow/runs` accept a Jira key (any case) or browse URL in `epic`,
  sharing the same planner and membership check as `wf.flow.preview` and
  `wf.flow.start`. `Preview` is exported to `web/src/api/generated/` as the
  union of `RunPreview` and `MapPreview`. `RunDialog` takes a `map` target,
  shows child counts, free slots, starts, waits with reasons, skipped entries,
  Jira links, and a partial-read notice with a **Retry** button, and passes
  the previewed `membership` sha256 on start. Starting a map run resolves any
  open offer card for that map and wakes its watcher ticket.

Option 2 duplicates the epic decision UI, card lifecycle and board routes for
no user benefit. Option 3 leaks Jira reads before routing is settled and lets
ambiguous project titles pick the wrong workspace.

## Consequences

- Good: Jira maps share the same Launch box, start-or-decline card, and run
  preview dialog as GitHub epics while enforcing ADR 0074's membership check.
- Good: ambiguous or unmapped Jira refs never read Jira until the user picks a
  T3 project.
- Good: unreadable Jira tickets stay launchable as plain tickets with the
  reason shown to the caller and in Launch results.
- Bad: `POST /api/flow/runs/preview` now returns a two-shape union
  (`RunPreview | MapPreview`) on the board API, which typed clients branch on
  by `target.kind === "jiraMap"`.
- Neutral: `RunCard` carries optional `site`, `key`, and `membership` fields
  for Jira maps while staying unchanged for GitHub epics.
