---
status: accepted
date: 2026-12-04
---

# Let a dispatch grade 55 wide

## Context and problem statement

[ADR 0033](0033-size-and-share-the-nightly-mutation-runs.md) runs every
hand-dispatched `mutants-nightly.yml` run 20 shards wide, guardrail 5's cap
in issue #494. At 20 wide a full run takes about ten hours, against about
four at the weekly sweep's 55. Before the schedule goes on, #494 runs three
full and three diff runs on `main`, one after another. On 2026-12-04 Paul
chose to run those six at 55 wide.

A wider dispatch has to keep guardrail 5's total: all mutants jobs running
at once, across `mutants-nightly.yml` and `mutants-diff.yml`, never exceed
55, so at least 5 of OttoOps' 60 job slots stay free. ADR 0033's gate knew
only which kinds of run were going, not how wide they were: a scheduled run
took 20 off its width when any dispatch or `mutants-diff.yml` run was in
progress, and a `mutants-diff.yml` run checked only for a scheduled run.

## Decision drivers

- A dispatch that does not ask for more stays at guardrail 5's 20.
- The 55-job total holds in every overlap of a dispatch, a scheduled run and
  labelled pull requests' grading runs.
- A run that does not get its full width, or any width, says why in its
  summary.

## Decision outcome

### The `width` input

`mutants-nightly.yml` gains a `workflow_dispatch` input, `width`, a choice of
`20` or `55` that defaults to `20`. Scheduled widths do not change: 55 for
the weekly full sweep, 40 for the nightly diff run.

55 is for the six staged runs of #494's re-enable. After them, a dispatch
asks for 55 only when Paul says so for that run. The default stays 20
because a 55-wide run takes every slot mutants runs share: while it runs, a
labelled pull request's grading run and a scheduled run grade nothing.
A 20-wide dispatch leaves room for both, and the command the cargo-lane shim
prints when it refuses a local whole-crate run asks for no width.

### How a run learns the width of the runs already going

A dispatched run's name carries the width it asked for, as
`mutants-nightly full, 55 wide` (`run-name`, set when the run is queued).
The gate in each workflow lists the other runs of both workflows in
progress, with their names, and counts the slots they hold:

- a dispatched `mutants-nightly.yml` run holds the width in its name, or 20
  when its name has none, as a run dispatched before this input ran at 20;
- each other `mutants-diff.yml` run holds 20, its most;
- a scheduled run in progress stops a dispatch and a `mutants-diff.yml` run,
  as in ADR 0033, so its width is never counted.

Counting the jobs each run has in progress was rejected: a run still in its
gate or plan job holds no shard jobs yet but will take them minutes later.
The name exists from the moment the run is queued, so of two gates the later
one always sees the earlier run's claim, and two gates that run at the same
moment each see the other's.

### The budget

Each run grades `min(its width, 55 - held)` shards at a time. A run that
narrows says in its summary from what width to what, and which runs hold
the rest. A run left with no slot skips, and its summary names the runs that
hold them and when to try again: a dispatch says to dispatch again, a pull
request's run (whose comment shows the reason) says to push again or
relabel, a skipped weekly sweep says to dispatch a full run or wait for the
next sweep, and a skipped nightly says the next nightly grades its lines.
Skipping, not waiting, keeps a gate job from holding a runner for the hours
a 55-wide run takes.

| Already going | Scheduled sweep (55) | Scheduled nightly (40) | Dispatch 20 | Dispatch 55 | Labelled PR (20) |
| --- | ---: | ---: | ---: | ---: | ---: |
| nothing | 55 | 40 | 20 | 55 | 20 |
| dispatch 20 | 35 | 35 | queues | queues | 20 |
| dispatch 55 | skips | skips | queues | queues | skips |
| one PR run | 35 | 35 | 20 | 35 | 20 |
| scheduled run | queues | queues | skips | skips | skips |

Dispatched runs share a concurrency group, as do scheduled runs, so a run
of the same group queues rather than overlapping.

### Consequences

- Good: a staged full run takes about four hours instead of ten.
- Good: the total holds with any number of labelled pull requests. Under
  ADR 0033 a scheduled run took 20 off however many runs were going, and a
  dispatch beside two labelled pull requests' runs reached 60.
- Bad: a run counts at the width it asked for, not the width its gate gave
  it, and a `mutants-diff.yml` run counts 20 from its plan job until its
  comment job ends. Both overcount, so another run may narrow or skip with
  slots free.
- Bad: while a 55-wide dispatch runs, labelled pull requests grade nothing
  and a scheduled run skips without filing the failure issue; only its
  summary says why.
- Bad: a pull request branch whose `mutants-diff.yml` predates this ADR
  still checks only for a scheduled run, so its label run can start beside
  a 55-wide dispatch. Rebasing the branch onto `main` fixes it.
- Neutral: beside a 20-wide dispatch the scheduled nightly runs 35 wide,
  where ADR 0033 ran it 20 wide.
- Bad: the budget counts shard jobs, the ones `max-parallel` caps as
  guardrail 5 sets it. Each run's gate, plan, report and comment jobs take
  one more slot for a few minutes, so beside a 55-wide dispatch the free
  buffer can dip to four while a labelled pull request's plan job decides
  to skip.
- Bad: the cap is enforced by the workflow file on the branch a run is
  dispatched from, as every check in these workflows is (ADR 0035). There
  is no trusted place to enforce it from, since the label dispatch itself
  runs from the pull request's branch.
- Neutral: ADR 0033's note that the budget holds when a run starts, not
  across reruns, now covers both workflows: a rerun of failed shards reuses
  its gate's width, so rerun shards only while no other mutants run is in
  progress, or start a fresh run, whose gate counts the slots again.

## More information

Issue #494 and its split comment; ADR 0033, whose dispatch width in "Run
type" and job-budget rule in "Concurrency and the job budget" this ADR
supersedes; `.github/workflows/mutants-nightly.yml`,
`.github/workflows/mutants-diff.yml`, `run_type` and `pr_width` in
`.github/scripts/mutants_nightly.py`, and their tests in
`tests/ci/test_mutants_nightly.py`. The "Nightly mutation grading" section of
`docs/src/contributing.md` names the input.
