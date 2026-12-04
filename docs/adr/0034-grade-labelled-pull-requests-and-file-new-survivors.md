---
status: "superseded by ADR 0035 for where the comment is posted; the rest stands"
date: 2026-12-04
---

# Grade labelled pull requests and file new survivors

## Context and problem statement

Issue #494 found that mutation grading reached no one. Results sat in job
summaries and short-lived artifacts. Its fourth proposal gives them a reader:
a labelled pull request gets one comment that lists the missed mutants in the
lines it adds, and each nightly run files or updates one issue with the
survivors that are new. Its fourth guardrail keeps grading off the merge path:
pull request grading runs only on demand or when a pull request has the
`mutants` label, and no mutants job is a required check.

Three constraints shape the design:

- An unlabelled pull request starts no mutants job, and that includes a skipped one.
  GitHub records a check run for every job a `pull_request` or
  `pull_request_target` workflow skips with `if:`, and the pull request lists
  it as "skipped". No workflow-level filter on labels exists.
- A pull request can come from a fork. `.github/SECURITY.md` and the review
  rules in `AGENTS.md` forbid running its code with a token that can write.
  Code run on `main`'s behalf, under `workflow_run` or a dispatch on `main`,
  can also write to `main`'s Actions cache.
- `workflow_run` workflows run only from `main`, so they cannot be tried on a
  branch before they merge.

## Decision drivers

- Unlabelled pull requests carry no trace of mutation grading.
- No fork code runs with a write token or in `main`'s cache scope.
- The comment never moves back to an older head.
- An issue about survivors names only the ones nobody has seen.

## Decision outcome

### Starting a run

The `codex-review gate` workflow already runs a job on every pull request
event, labels included, and checks out no code. Its job gains a last step
that runs with `always()`, so a failed status step or a cancel does not skip
it, marked `continue-on-error` with a 2-minute timeout so it can never change
the `codex-review` status.
On `labeled` with `mutants`, or on `synchronize` and `reopened` while the
pull request carries `mutants`, it dispatches `mutants-diff.yml` on the
pull request's branch with `base`, `head` and `pr`. `opened` is left out
because a pull request created with labels also fires `labeled`.

The step dispatches only when the head branch is in this repository. Its
author can already push workflows here, so the dispatched run grants nothing
new: a branch's own push-triggered workflows already run what it says. A
fork's pull request gets a notice in the job log and no run. A maintainer
who has read the fork's commits, and found nothing under `.github/`, pushes
them to `mutants/pr-<number>` and dispatches with `-f pr=<number>`. A fork's
code never runs before a maintainer has read it.

Dispatching `main`'s workflow with the pull request's commit as data would
grade a branch cut before this change and keep the workflow definition out
of the pull request's hands. It was rejected because the grading jobs would
then run the pull request's code in `main`'s Actions cache scope, where it
could poison caches that `main`'s own runs restore. A branch cut before the
label existed has to take `main` in first.

The alternatives each failed a constraint. A `pull_request` trigger on
`labeled` and `synchronize` adds a skipped check to every pull request. A
`workflow_run` dispatcher hanging off `ci` cannot see label events and
cannot be tried before merge.

### Grading

`mutants-diff.yml` runs only on `workflow_dispatch`. It grades what `head`
adds since its merge base with `base`, so a pull request whose base moved on
is graded on its own lines. With `pr`, `base` is the pull request's base, so
a hand dispatch cannot post results for a narrower or wider range. The plan job lists the mutants and sizes shards
with `mutants_nightly.py shards`, from ADR 0033's 205 s a mutant, at most 20
at once, with the nightly's 80-minute scope inside a 90-minute job. When a
scheduled `mutants-nightly.yml` run is in progress, it skips with the same
reason a dispatched nightly gives, and the nightly's gate now counts an
in-progress `mutants-diff.yml` run as a dispatch.

A newer push queues behind a run still grading an older head, in the
per-branch concurrency group, and never cancels it. The old pull request job
had 45 of 138 runs cancelled by a newer push and reported nothing for them.
Queueing finishes each run, and GitHub's one-pending-run rule drops the
pushes in between, so a run of quick pushes grades the first and the last.

### Commenting

`mutants-diff-comment.yml` runs on `workflow_run` from `main` with
`pull-requests: write`. It checks out `main`, downloads the finished run's
`mutants-diff-comment` artifact (graded commits, counts, lost shards,
`missed.txt` and the diff), and builds the comment with
`.github/scripts/mutants_pr.py`. It never runs the pull request's code. The
artifact names the pull request, so the run is bound to it before anything
posts: the run's branch, from the trusted `workflow_run` payload, must be the
pull request's head branch, or `mutants/pr-<number>` for a fork, and the
graded commit must be the pull request's head or behind it, by the compare
API. The merge base of the pull request's current base with the graded commit,
and with the pull request's current head, must both still be the run's base,
so a retarget or a merge of the base during grading posts nothing. A
compare call that fails fails the job, so an unknown answer never lets an
older head through.

The comment starts with a hidden marker that holds the run's creation time,
run id and graded head. The workflow finds the comment by that marker among
`github-actions[bot]`'s comments, and edits it in place. Results for the
pull request's current head replace anything else, unless the comment
already holds a later run of that head. Results for an earlier commit never
replace the current head's, nor those of a commit they are behind, and
otherwise go by run creation time and id. Since each pull request is graded
from one branch, comment jobs grouped by branch never create two comments at
once. The list stops at 100 survivors or 60,000 characters, under GitHub's
65,536-character limit.

A survivor is in a line the pull request adds when the line cargo-mutants
reports for it is a `+` line of the diff. `--in-diff` also grades mutants
that only overlap the change, mostly a whole-function mutant reported at the
first line of a body the pull request edited. The comment counts those and
leaves them to the run summary.

### Survivors issue

A `file new survivors` job runs after each `mutants-nightly.yml` report on
`main` that finishes. It names a survivor by its file and mutation, without
the line and column, so a survivor that a later edit moved is not new, and it
compares the names as a multiset, so a second copy of a known mutation is new.

The previous report is a list of known survivors carried as the
`mutants-nightly-survivors` artifact, 90 days, from the newest earlier run on
the same branch that left one. The previous run's merged artifact alone does
not work: a diff run grades a few lines, so comparing the next run against it
would report every survivor outside those lines as new. A list kept in the
issue body would hit GitHub's 65,536-character limit at the 475 or so
survivors one full sweep finds. A full run that finishes every shard replaces
the list with its own survivors. A diff run, a full run with lost shards and
a drill add theirs.

A run that finds no earlier list files nothing and records its survivors as
the starting list. On a first full sweep every survivor would be new, and an
issue listing hundreds of them is the kind of output #494 says nobody reads.

The issue is separate from the failure issue, with its own title and
concurrency group, and shares `.github/scripts/mutants-issue.sh`. A failed
lookup of the earlier list fails the job instead of passing for a first run,
so a transient API error cannot reset the list. A `drill`
input, a regex for `cargo mutants --re`, grades a few mutants, posts no
`mutants/full`, and files the issue off `main`, so the path can be tested on
a branch with its own list.

### Consequences

- Good: an unlabelled pull request shows no mutants check, and the merge gate
  never waits for one.
- Good: no fork code runs before a maintainer pushes it here.
- Good: the comment and the issue each carry only what changed.
- Bad: label grading depends on the `codex-review gate` workflow's triggers.
  If that workflow stops running on `labeled` or `synchronize`, the label
  stops starting runs.
- Bad: `codex-review gate` cancels its in-progress run on each new event for
  the same pull request. The dispatch step's `always()` still runs it after a
  cancel mid-job, but a run cancelled while queued never starts it. The next
  push or a relabel starts grading.
- Bad: a branch cut before this change cannot take the label until it takes
  `main`.
- Bad: survivors are named without their position, so a second copy of a
  known mutation in the same function, graded by a run that does not grade
  the first, is not reported as new.
- Bad: `mutants-diff-comment.yml` runs only from `main`, so it could not be
  exercised before merge.
- Bad: the budget check is taken when a run starts. Two labelled pull
  requests graded at once use 40 jobs, and a scheduled run that starts
  during them narrows by only 20.
- Bad: if two runs on `main` overlap, both compare against the same earlier
  list, and the later one can repeat survivors the other filed.

## More information

Issue #494; ADR 0032 and ADR 0033. `.github/workflows/mutants-diff.yml`,
`.github/workflows/mutants-diff-comment.yml`,
`.github/workflows/codex-review-gate.yml`,
`.github/workflows/mutants-nightly.yml`, `.github/scripts/mutants_pr.py`
and `.github/scripts/mutants_nightly.py`, with tests in `tests/ci/`.
"Grading a pull request" and "Nightly mutation grading" in
`docs/src/contributing.md` describe how to use them.
