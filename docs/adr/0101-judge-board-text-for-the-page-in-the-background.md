---
status: accepted
date: 2026-12-21
---

# Judge board text for the page in the background

## Context

[#1485](https://github.com/OttoOps/inspan/issues/1485) makes the board page
quick to read. Three things it wants to show can't be worked out by rules:
which words of a long title name the work, what kind of work a new issue is,
and what a free-text card wants from the person. A small decision model can
answer each as a choice.

[ADR 0073](0073-pick-one-board-decision-provider-with-no-hosted-fallback.md)
gives the board one decision provider, off, TypeSafe or Unridden, with no
hosted fallback. [ADR 0090](0090-explain-open-waits-from-a-background-scan.md)
asks it about open waits from a background scan, so a refresh never sends
anything.

## Considered options

1. Let the model write a short name for each title.
2. Offer the model phrases copied from the title and let it pick one, and ask
   the other two as fixed choices.
3. Put these questions under the `decisions.activity` opt-in, as wait reasons
   are.

## Decision

Chosen option 2, under an opt-in of its own. Option 1 could put words on the
page that nobody wrote. Option 3 would start sending titles and card asks,
which activity labels never did, for everyone who had turned those on.

- **Its own opt-in.** `decisions.glance` is off by default and separate from
  `activity`. Off, with no active provider, with TypeSafe disabled, or with
  Unridden not installed, nothing is read or sent. Unridden never falls back
  to TypeSafe.
- **Three fixed questions.** New issue titles are `broken`, `experience` or
  `upkeep`. Free-text asks are `approve`, `choose`, `provide` or `unblock`. A
  title over 28 characters gets up to 8 phrases, each a run of 1 to 6 words
  and at most 32 characters copied from it, under the keys `c1` to `c8`.
  Inspan maps the key back to the phrase. Each question has its own versioned
  rubric and an `unclear` choice, and the activity confidence, top probability
  and margin thresholds decide whether an answer is sure.
- **Cards that already say it are skipped.** Merge, approval, launch, relaunch
  and other command cards, and any card with buttons, are never asked about.
- **One item per request, whole or not at all.** A request holds one title or
  ask, cut to 300 characters. Text that redaction would change, or that holds
  a credential field or a known credential prefix, is never sent.
- **Asked from the board server's scan.** The scan runs every 5 seconds, as
  for waits, and only in the HTTP server. Each text is asked about once per
  provider, model, rubric and settings generation. Four hosted requests run at
  a time. Flow titles come from the last flow view a page loaded, so the scan
  makes no GitHub request.
- **Last in line for the local worker.** A Glance request starts only while
  activity labels and wait reasons are idle, and takes the worker's serving
  lock only when nobody waits for it. A direct question, such as a reply
  check, normally fails with `busy` when the worker is in use. Behind a Glance
  request it waits instead, within its own time limit, so turning this on
  doesn't cost the board reply checks.
- **In-memory answers, dropped when stale.** An answer goes when its text
  changes or leaves the board, or the settings change. The saved settings are
  read again before each hosted send, and a request is never repeated by the
  client's own retries. A timeout or an error is remembered until a restart or
  a settings change, even if the text leaves and comes back. An unsure answer
  is kept as no answer.
- **For the page alone.** `sense` is one optional field on the board state.
  Counts, status, order, health, wakes, routing and capacity never read it.
  New answers push a board update, at most once a second while more are on
  their way.

## Consequences

- Each long title, new issue and free-text ask costs one request per process
  start or settings change. A new issue with a long title costs two.
- After a restart, the names of initiatives and blocking issues appear only
  once a page has loaded the flow view.
- A hosted model alias that moves to a new version asks nothing again, since
  answers are kept under the model name in the settings.
- A title written without punctuation or joining words has too few phrases to
  choose from, so the page shows it in full.
