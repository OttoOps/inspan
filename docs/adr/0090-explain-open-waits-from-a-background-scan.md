---
status: accepted
date: 2026-12-19
---

# Explain open waits from a background scan

## Context

[#1343](https://github.com/OttoOps/inspan/issues/1343) asks Glance to say why
a quiet ticket waits. Structured evidence answers some cases: a card, a pause,
or a pull request whose checks are pending. A free-text wait, opened with
`wf.gate({ open: "..." })`, has only its words. The first part of #1343 shows
the activity label of a running ticket; this part covers idle ones.

[ADR 0073](0073-pick-one-board-decision-provider-with-no-hosted-fallback.md)
gives the board one decision provider, off, TypeSafe or Unridden, with no
hosted fallback. The activity labels from #1218 already send redacted
excerpts through it under the `decisions.activity` opt-in, and promise that
refreshing the board never starts a check.

## Considered options

1. Ask when the board tree is built, for each wait it has no answer for.
2. Ask from a background scan of the stored waits in the board server, and
   have board reads only show answers already known.
3. Ask when a thread opens the wait, inside `wf.gate`.

## Decision

Chosen option 2. Option 1 would break the activity labels' promise that a
refresh never starts a check, and option 3 asks while the thread is still
running, before anyone knows whether the wait will be the only explanation
for an idle ticket.

- **Under the activity opt-in.** Wait reasons use `decisions.activity` and
  the selected provider, with no setting of their own. Off, the opt-in off,
  TypeSafe disabled, or Unridden not installed, nothing is read or sent.
  Unridden never falls back to TypeSafe.
- **Only free text that nothing else explains.** A wait is eligible on an
  open, unsettled board ticket or one of its open workers while T3 Code last
  reported the ticket and its workers idle with no failed read since, the
  ticket has no open card, nothing is paused, and no pull request waits on
  its checks or sits in a merge queue, which are the rows Glance could
  explain. A ticket with a protocol wait such as `merge`, `review`, `user`,
  `epic_run`, `delivery:...` or `relay:...` sends nothing.
  Each job rechecks eligibility before it sends, through TypeSafe's
  per-attempt gate before every hosted retry, after it gets the local
  worker's serving lock, and before it keeps an answer. A dropped job frees
  its attempt, and a job still running holds its attempt even while its
  words are off the board.
- **Only the wait's words leave, whole or not at all.** The store keeps a
  wait's words joined by underscores, which hides where a credential starts
  and ends, so partial redaction could leave part of one. A wait that the
  activity redaction would change, or that holds a known credential prefix,
  is never sent. Otherwise the request holds the wait text with long opaque
  tokens replaced, cut to 200 characters. One fixed question offers
  external approval, missing input, CI, review or unclear, and the activity
  confidence, top probability and margin thresholds decide whether the
  answer is sure. On Unridden the question has its own fixed rubric over the
  standard route, even when the prepared activity route of
  [ADR 0087](0087-prepare-local-decision-rubrics-per-worker.md) is on, so
  its answers carry no render day.
- **Asked from a background scan.** The HTTP board server scans every 5
  seconds, and a refresh only reads. Each wait, its thread and exact words,
  is asked about once per provider, model, rubric and settings generation,
  with at most one request queued or running for it. Wait jobs run up to
  four hosted requests at a time beside the activity labels' own four, and
  the local worker's serving lock admits one local request at a time across
  both. The stdio server does not scan, so two processes on one store don't
  both ask.
- **In-memory answers, dropped when stale.** Answers live in memory, keyed by
  the wait and each model that answered it, and go when the wait changes or
  closes. A wait reopened with the same words may reuse an answer still in
  hand, since the same words get the same reason. A TypeSafe request pins the
  alias version activity labels resolved, so its answer matches the model the
  board shows answers for, and a job queued under an older model key is
  dropped. A restart or a settings change asks once more. An answer that
  arrives after its wait or the settings changed is dropped under the
  activity commit lock. An unsure answer is kept, so it is not asked again; a
  timeout or error is not retried for those words until a restart or a
  settings change.
- **Shown apart, acting on nothing.** The tree carries a sure answer as
  `inferredWait` on its node. Glance shows it only beside a lone idle or
  silent fact, marked as inferred with its source, after structured evidence
  and never in place of an activity chip. Priority, counts, health, snoozes,
  routing, capacity and actions never read it.

## Consequences

- Refreshing the board or opening another browser costs no request, and an
  unchanged wait costs one request per process start or settings change.
- A wait opened while only a stdio server runs gets no reason until an HTTP
  board server runs.
- A store table for answers would survive restarts, at the cost of a schema
  change and pruning rules. The scan's keys allow adding one later without
  changing what is sent or shown.
- A new protocol wait name must join the protocol list on both the server and
  the board page, or its name would be sent and could be labeled.
