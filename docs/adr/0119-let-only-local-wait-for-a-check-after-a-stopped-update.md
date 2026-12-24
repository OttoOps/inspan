---
status: accepted
date: 2026-12-24
---

# Let only Local wait for a check when an update found it stopped

Changes two parts of earlier ADRs. The rest of both stands.

- [ADR 0109](0109-pair-sidepull-and-delegate-drawbar.md) keeps the old pair,
  the Inspan executable included, until a local decision succeeds. That now
  holds only when Local was running at the update.
- [ADR 0113](0113-prepare-local-after-a-skipped-update.md) has the updater
  refuse another release while a check is pending, and names the pair's file and
  its `skipped` field. The refusal now covers only a check that is running, and
  the pair has a file of its own.

## Context

An update that finds Local stopped stages the new worker and leaves its check
to Local's next start. Until that start, every route to another Inspan release
refused. Someone who keeps Local stopped therefore stayed on one release until
they started a model they didn't need
([#1613](https://github.com/OttoOps/inspan/issues/1613)).

The refusal protected the runtime that last answered a decision, because a
second update would have replaced it with one that never did. It also protected
`inspan.old`, which a failed check would have put back, however many days later.

The updater that runs is always the old release's, and either release can be the
newer one. Released updaters read `paired-update.json` and end their wait when
the pair in it is deferred and Local isn't active.

## Considered options

1. Keep the refusal and explain it better.
2. Check the new worker during the update by starting Local for a moment.
3. Skip staging while Local is stopped, and prepare the runtime at its next
   start.
4. Let the check wait on its own, apart from the update that staged it.

## Decision

Choose option 4.

- **Only Local goes back.** When an update found Local stopped, a failed check
  restores Local's record and runtime and leaves the Inspan executable alone, as
  ADR 0113 does after a skipped update. Settings then offers another try or
  **Repair runtime**.
- **The check has its own file.** `local-check-<version>.json` in the Sidepull
  folder holds the check of that release. `paired-update.json` stays the
  handoff between the updater and the next release. When Local was stopped, the
  new release writes the check, then Local's record, and sets `hostStays: true`
  in the handoff last. From then on the handoff only tells the updater that it
  can finish.
- **The next update starts from the runtime that last answered.** Right before
  it replaces the executable, the updater writes that record back and names it
  as the original in the handoff, for any number of updates in a row. The
  runtime that was never checked is deleted after the update.
- **A failed or cancelled update leaves the check as it was.** The check's file
  stays until the next release serves. If this release comes back, its service
  switches to the unchecked runtime again and Local's next start checks it.
- **A running check still refuses an update.** In turn, Local can't start once
  the update is ready to switch releases. When a check passes or fails
  while a newer update is being staged, that update starts from the runtime the
  check left in use.
- **`inspan.old` goes when the new service answers**, as in an update without
  Local. An update with `--no-restart` keeps it, as before.

An update that finds Local running keeps the check, the deadline and the
rollback of ADR 0109. If Local is stopped before it answers, a failure at its
next start still restores the previous executable. That ends when another update
starts to stage its worker. From then on only Local depends on the check, even
if that update fails.

Option 1 leaves people on old releases. Option 2 loads a model that someone
stopped on purpose, often to free its memory. Option 3 makes the first start
wait for a download, and a missing artifact would then show up at that start
instead of stopping the update.

## Consequences

- The first update to benefit is the one after the release that ships this,
  because the installed release's updater runs.
- A release that doesn't write `hostStays` is an older one, reached by going
  back. The updater keeps `inspan.old` for it, and that release refuses further
  updates until its check is decided, as it always did.
- A worker that fails days later can't bring the previous Inspan back. Install
  the earlier release to go back, and choose **Repair runtime** if Local doesn't
  start there.
- Each update with Local stopped still downloads and builds its runtime, even
  if no one ever starts it. At most three runtimes are on disk while an update
  runs, and two after it.
- A release installed by hand still drops another release's check, as ADR 0113
  has it. The runtime in use then counts as the last one that worked.
- Local's settings or active model can change between staging and the switch.
  The new release then still refuses the staged pair, and the update rolls back.
