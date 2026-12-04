---
status: accepted
date: 2026-12-04
---

# Post the mutants comment from the grading run

## Context and problem statement

ADR 0034 posted the pull request's mutants comment from
`mutants-diff-comment.yml`, a `workflow_run` workflow that ran from `main`
after each `mutants-diff.yml` run. The first labelled pull request after it
merged, #628, was graded by run 47292336317, and no comment run started.
The `codex-review gate` job dispatches `mutants-diff.yml` with
`GITHUB_TOKEN`, so the grading run's actor is `github-actions[bot]`, and
GitHub starts no `workflow_run` for the completion of such a run. The
`workflow_dispatch` exception that lets the token start the grading run does
not carry over to the run's completion event. The comment could only ever
appear for a run a person dispatched by hand.

## Decision outcome

The grading run posts the comment itself, from a last job, `comment the
survivors`, that needs the report job and runs only when the dispatch named a
pull request. It is the only job in the run with `pull-requests: write`; the
plan, shard and report jobs keep `contents: read`. It checks out `main`'s
`.github/scripts` with a sparse checkout, downloads the run's
`mutants-diff-comment` artifact, and runs the same checks and ordering as
ADR 0034's commenter: the branch bound to the pull request, the graded head
in its history, the range unchanged, newer results never replaced by older
ones, and the pull request read again just before the write. The run's own
creation time, from the runs API, orders the comment as `workflow_run`'s
`created_at` did. `mutants-diff-comment.yml` is removed, so a hand dispatch
and a label dispatch post the same way.

The job's definition comes from the graded branch's own `mutants-diff.yml`,
as the rest of the run does, so its author can change what it does. The
label only dispatches for branches in this repository, whose authors can
already push workflows that run with write tokens, and a fork's commits run
here only after a maintainer has checked that they change nothing under
`.github/`, as ADR 0034 says. Checking out `main`'s scripts keeps the
comment logic the reviewed one for every branch that has not changed the
workflow.

Other routes were considered. A personal access token or an App token for
the dispatch would make the actor a user, so `workflow_run` would fire, but
it would put a long-lived write credential in the gate job of every pull
request. Posting from a `pull_request` workflow would add a skipped check to
every unlabelled pull request.

### Consequences

- Good: a label dispatch now posts the comment, which ADR 0034 promised.
- Good: one path posts for both a label dispatch and a hand dispatch.
- Bad: the job that can write to a pull request is defined by the graded
  branch, where ADR 0034's commenter was defined by `main`. Only branches in
  this repository reach it.
- Neutral: runs on one branch already queue in one concurrency group, so two
  comment jobs for one pull request never overlap.

## More information

Issue #494; ADR 0034; `.github/workflows/mutants-diff.yml`; runs 47292336317
(the label dispatch that left no comment) and the hand dispatch that followed
it. "Grading a pull request" in `docs/src/contributing.md` describes the job.
