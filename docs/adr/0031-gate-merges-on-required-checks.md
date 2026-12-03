---
status: accepted
date: 2026-12-03
---

# Gate merges on required checks only

## Context and problem statement

`wf.pr` ready, the merge card, `wf.merge` and the GitHub reconcile all read
the checks on a pull request's head from `statusCheckRollup`. They treated
every check as blocking: a pending check held the merge card and the merge
wait, and a failed one sent the pull request back to the worker. [ADR
0003](0003-unstable-merge-state.md) chose that on purpose, with the driver
"the board must never queue or merge past a check that failed, required or
not".

That driver stopped fitting once a repository ran slow jobs it does not
require. On #467, `check` and `DCO`, the two checks `main`'s ruleset
requires, had passed, and the advisory `mutants` job was the only thing
holding the merge. A job that is advisory by the repository's own rules
should not hold a merge the repository would allow. Issue #494 has the
history.

## Decision drivers

- A check the base branch requires keeps today's behavior: pending holds,
  failed goes back to the worker.
- A check the base branch does not require never holds the merge card,
  `wf.merge`'s wait or the reconcile's advance. It is still named, so
  nobody loses sight of it.
- A repository whose base branch requires no checks loses nothing: every
  check keeps holding, as before.
- The reconcile reads every tracked pull request in one batched query
  ([ADR 0002](0002-github-reconcile.md)), so "required" has to come back in
  that query.

## Considered options

- `isRequired(pullRequestNumber:)` on each `CheckRun` and `StatusContext`
- The base branch's required status checks from its rules and branch
  protection
- Keep every check blocking

## Decision outcome

Chosen: `isRequired(pullRequestNumber:)`. GitHub answers it per pull request
and folds in rulesets and branch protection alike, so inspan does not
reimplement GitHub's rule evaluation. The reconcile query spreads one
fragment under an alias per pull request, and a fragment cannot take a
different number for each alias. So the checks selection moves out of the
fragment and is written inline under each alias with that alias's own
`$n<i>` variable. `wf.merge` and `wf.pr` ready use the same selection with
`$number`. A live read against this repository returned `isRequired: true`
for `check` and `DCO` and `false` for every other check, at a
`rateLimit.cost` of 1.

A head where no check has `isRequired: true` is read as a repository that
requires none, and every check holds. That also covers a repository whose
required checks have not reported yet, where GitHub shows the pull request
`BLOCKED` anyway.

A check that does not hold lands in `Rollup::advisory`, as `name (state)`.
The merge card says "Every required check passed" and lists it as not
waited on, and the `gated`, `merged`, `queued` and `waiting` results carry
it in `advisory`. The board's `readiness.checks` reads only the checks that
hold.

GitLab merge requests keep judging every status on their pipeline. GitLab
has no per-status "required" flag to map, so this changes nothing there.

### Consequences

- Good: an advisory job, such as a mutation run, no longer holds a merge
  the repository's rules allow.
- Good: one batched read still covers every tracked pull request, at the
  same cost.
- Good: a repository with no required checks behaves exactly as before.
- Bad: on a repository with required checks, a non-required check that
  fails no longer goes back to the worker. The card names it, and the
  person answering the card decides.
- Bad: CodeRabbit's check stops holding the card where it is not required.
  On this repository its approval is enforced by the ruleset's required
  review, which keeps `mergeStateStatus` at `BLOCKED` until it approves.
  The worker skill still waits for the bot's review before it calls ready.
- Neutral: this supersedes ADR 0003's "required or not" driver for
  repositories with required checks. ADR 0003's handling of `UNSTABLE` and
  of cancelled, skipped and neutral runs stands.

## Pros and cons of the options

### `isRequired(pullRequestNumber:)`

- Good: GitHub's own answer, covering rulesets and branch protection.
- Good: comes back in the existing query.
- Bad: the batched query can no longer share the checks selection through
  a fragment, so each alias carries its own copy.

### The base branch's required status checks

- Good: one read per base branch, which every pull request on it shares.
- Bad: rulesets and branch protection are separate reads with different
  shapes, and matching a required context to a check run by name and app
  would repeat GitHub's own matching.

### Keep every check blocking

- Good: no change.
- Bad: an advisory job keeps holding merges, which is the bug.

## More information

Issue #494. `rollup()` in `src/github_host.rs` sorts the checks, and
`ready()` and `check_state()` in `src/merge.rs` read only the ones that
hold. The `wf.pr` and `wf.merge` sections of `docs/src/globals.md` and the
GitHub reconcile section of `docs/src/board.md` describe the behavior.
