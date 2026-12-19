---
status: accepted
date: 2026-12-18
---

# Answer common Ask questions from board data

## Context

[#1220](https://github.com/OttoOps/inspan/issues/1220) points out that Ask
launches a scratch thread even for questions inspan can answer from its own
board data, such as what needs you, which pull requests have failing checks,
or how much room is left. A thread costs a model run, a pool pick and a wait.
[ADR 0073](0073-pick-one-board-decision-provider-with-no-hosted-fallback.md)
gives board features one decision provider for bounded questions, with no
thread.

A model that writes the answer can name tickets, counts and states that are
not on the board. A classifier that misreads a request to act as a read would
drop the action without saying so.

## Considered options

1. Ask the decision provider only which of a few fixed read-only questions the
   request is, then build the answer in Rust from the board's own data.
2. Send the board snapshot to the provider and let it write the answer.
3. Match the question against fixed phrases, with no model.

## Decision

Chosen option 1, behind its own opt-in, `decisions.ask`, off by default even
while TypeSafe is on.

- **Only the question leaves.** The provider gets the question and the fixed
  intent and scope definitions. Board data never goes with it.
- **Rust writes the answer.** Names, counts and references come from the same
  data the board shows. An unknown check result stays unknown, a check read
  that is old says so, judged by each pull request's own last successful read
  rather than the last attempt, and a ticket that watches its epic's flow run is never
  called waiting on you.
- **Doubt takes the thread.** A request that names an action, such as "retry",
  or has a sentence or clause that doesn't read as a question, never counts as
  a read, whatever the provider says. A request the provider
  calls something else, an uncertain or failed classification, or a scope
  inspan can't resolve to one repository or project goes down the thread path
  once, as it did before.
- **A local answer is an ordinary Ask.** It is recorded in Ask history,
  closed and answered, with no thread, and settles like any other answer. It
  starts no launch, pool pick, poll or dispatch.

Option 2 sends board content to a hosted service and lets the model invent
facts. Option 3 breaks on ordinary rewording and has no confidence to fall
back on.

## Consequences

Each new local question needs an intent definition, a Rust answer and tests
for its empty, scoped and unavailable cases. Changing the definitions changes
the rubric version, so usage stays apart by version. A user who turns the
setting on with the provider `off` or TypeSafe disabled gets the thread path,
as before.
