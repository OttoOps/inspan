---
status: "superseded by ADR 0036 for the dispatch width and the job budget, and by ADR 0038 for the sharding and what a stopped shard means for the report; the rest stands"
date: 2026-12-03
---

# Size and share the nightly mutation runs

## Context and problem statement

`mutants-nightly.yml` replaces the mutation jobs in `chaos-nightly.yml`.
Those ran eight shards of about 288 mutants each into a 300-minute timeout,
lost five shards a night, and reported nothing, because the report needed
every shard. [ADR 0032](0032-grade-mutants-with-the-full-suite.md) chose the
grading setup and measured what it costs on PR diffs: about 10 minutes of
fixed cost per shard and about 110 s a mutant.

Issue #494's guardrails set the rest: a weekly full sweep, a nightly run over
the lines changed since the last full sweep, shards planned at 45 minutes
inside a 90-minute timeout, `max-parallel` of 55, 40 and 20 by run type, a
kill switch, and an issue when runs fail. This ADR records how the workflow
meets them where ADR 0032 and the issue leave the design open.

## Decision drivers

- Every shard finishes inside its 90 minutes, and a shard that runs long
  still counts the mutants it graded.
- The scheduled runs never overlap, a hand-dispatched run never cancels or
  waits on one, and the two together leave five of OttoOps' 60 job slots
  free.
- A scheduled run that fails is seen without anyone reading the Actions tab,
  and one slow shard does not open an issue.
- The schedule can be added later by adding cron lines alone.

## Decision outcome

### Measured cost of a full sweep

The first dispatched full run,
[47246545663](https://github.com/OttoOps/inspan/actions/runs/47246545663),
planned 2,644 mutants into 140 shards of 19 from ADR 0032's figures. In its
first wave of 20 shards, 10 hit the 80-minute stop described below. Their
`outcomes.json` files, 352 graded mutants, give the full sweep's own figures:

| outcome | mutants | mean s | median s |
| --- | ---: | ---: | ---: |
| caught | 248 | 190 | 171 |
| missed | 63 | 396 | 379 |
| unviable | 41 | 5 | 5 |
| all | 352 | 205 | - |

The unmutated baseline took 437-795 s. Eight of the ten shards that ran out
of time had the slowest baselines, 707-795 s, and caught mutants at
184-265 s, which points to slower runners. The other two drew 7 and 3
survivors. 18%
of the graded mutants survived, against 2-15% on ADR 0032's PR diffs. A
caught mutant also costs about twice what it did there: nextest stops at the
first failing test, and the whole crate's mutants are caught later in the
suite than the well-tested lines a PR changes. The run was cancelled once
these figures were in, since its plan could not finish.

### Sharding

The plan job counts the mutants with `cargo mutants --list --json` and plans
shards of `(45 min - 680 s) / 205 s`, 9 mutants, from the measured figures.
Because GitHub caps a matrix at 256 jobs, it plans at most 254 shards, then
adds `run_number % 3` more, so a regrade of the same commit deals its
mutants to a different number of shards. Today's 2,644 mutants plan to
254-256 shards of about 10. On the slowest runner seen, with a 30% survival
rate, a shard of 11 takes about 70 minutes.

Shards use cargo-mutants' `--sharding round-robin`, not its default
`slice`. `slice` gives each shard a consecutive run of mutants, so a function
no test reaches puts all its survivors in one shard: on #462, the shard that
drew 6 of the 12 survivors took 64 minutes while the others took 16-35.
Round-robin deals neighbouring mutants to different shards. With
incremental builds, every mutant rebuilds the one crate whatever its
neighbour was, so round-robin costs no measurable build locality.

### Running long

cargo-mutants runs in its `systemd-run` scope with `RuntimeMaxSec` of 80
minutes, inside an 84-minute step and the 90-minute job, so a shard that
runs long is stopped while there is time to upload its results. The step
reads the scope's `Result` before stopping it, and only `timeout` counts as
running out of time. Such a shard passes with a warning and no completion
marker, the report names it as missing, its counts are partial, and a full
run posts no `mutants/full`. Any other failure fails the job. While grading,
the step copies `outcomes.json` every 10 s once it parses. After the scope
ends it stops the copier, waits for its last copy, and restores that copy if
a stop cut the file short.

### Run type

On `workflow_dispatch`, the `mode` input picks a full or a diff run, at 20
wide. `mode` defaults to `full`, because drawbar's cargo-lane shim prints
`gh workflow run mutants-nightly.yml -f force=true` with no `mode` when it
refuses a local whole-crate run. On `schedule`, the cron that fired picks
it: a cron whose day-of-week field is `*` is the nightly diff run at 40
wide, and any other is the weekly full sweep at 55 wide.

### Diff base

A diff run diffs from the newest commit in the graded commit's first-parent
history with a successful `mutants/full`, found with batched GraphQL reads
of each commit's status. On a scheduled run the graded commit is `main`'s
tip, so this is `main`'s first-parent history. A branch dispatch walks the
branch's history, which reaches `main` at the fork point, so it also finds a
branch commit that a dispatched full run graded. When no such commit exists,
the diff run grades nothing and its summary says to dispatch a full run.
Grading the whole crate instead would turn every nightly into an unplanned
full sweep at the nightly's width until a full run succeeded.

### Concurrency and the job budget

Scheduled runs share the group `mutants-nightly-scheduled` and dispatched
runs share `mutants-nightly-dispatch`, both with `cancel-in-progress: false`.
GitHub keeps one pending run per group and cancels an older pending run when
a newer one queues, so a dispatch in the scheduled group could cancel a
waiting scheduled run. In their own group, dispatched runs queue behind each
other and never touch a scheduled run.

Separate groups alone would let a 20-wide dispatch run beside a 55-wide
sweep, 75 jobs against the 60-job limit. The gate job lists the workflow's
other in-progress runs. A dispatch that finds a scheduled run in progress
skips, and its summary says to dispatch again later. A scheduled run that
finds a dispatched run in progress narrows by 20, to 35 for the sweep and 20
for the nightly. Together they never exceed 55.

### Kill switch

`MUTANTS_NIGHTLY=off` skips scheduled runs in the gate job, before any shard
starts. Dispatched runs ignore it: a person started the run and can cancel
it, and a dispatch while the switch is off is how a fix gets tested.

### Failure issue

An `alert` job runs after every scheduled run with `always()`, since a
cancelled run skips the `!cancelled()` report. It files one issue, or
comments on the open one that `github-actions` filed with the same title,
when a job failed or was cancelled, or when shards did not finish on this
scheduled run and the one before it. Each report job uploads a small
`mutants-nightly-state` artifact naming its unfinished shards, and the alert
job reads the one from the previous scheduled run by run number. A failure
files at once, because it means cargo-mutants itself failed, the baseline
broke, an artifact did not download, or the run was cancelled. A slow shard
waits for a second run, because one long shard is expected now and then.

A run cancelled while still queued, or force-cancelled, never starts its
`alert` job. `mutants-nightly-cancelled.yml` runs on `workflow_run` when a
scheduled run completes as cancelled. It files the same issue unless the open
issue already has an entry for that run attempt, as it does when the run's
own alert job filed one. Both paths share `.github/scripts/mutants-issue.sh` and one concurrency
group, `mutants-nightly-issue`, so two of them never see an empty issue list
at once and file two issues.

### Consequences

- Good: every shard is planned at 45 minutes from the sweep's own measured
  cost, so a full run can post `mutants/full`.
- Good: a long shard costs the mutants it did not reach, not the run's
  results.
- Bad: a full sweep is about 150 runner-hours of grading plus about 50 of
  fixed cost. At 55 wide it takes about five waves, close to four hours. A
  hand-dispatched full run takes about thirteen waves at 20 wide, about ten
  hours.
- Bad: at 254-256 shards, today's crate already fills the matrix, so its
  shards hold 10 or 11 mutants and are planned at about 46-49 minutes, not
  45. Every mutant added past about 2,300 makes each shard longer, so
  widening `examine_globs` needs a second matrix job first. A shard of 11
  still plans at about 70 minutes on the slowest runner seen, inside the
  80-minute stop.
- Bad: the gate's job budget holds when a run starts. Rerunning a scheduled
  run's failed shards while a dispatch is in progress reuses the gate's
  first answer, so whoever reruns them should wait for the dispatch.
- Bad: a dispatch made while a scheduled run is in progress grades nothing,
  and has to be dispatched again.
- Bad: a third dispatch, made while one runs and one waits, replaces the
  waiting one.
- Bad: `run_number % 3` repeats every third run, and a rerun keeps its run's
  number and plan, so only a new run deals the mutants differently.
- Bad: `mutants-nightly-cancelled.yml` runs only from the default branch, as
  every `workflow_run` workflow does, so it could not be exercised before
  merge.
- Neutral: on the day both crons fire, whichever runs second finds the work
  done. A nightly after the full sweep diffs from the commit the sweep graded,
  and a sweep after the nightly grades as usual.

## More information

Issue #494; `.github/workflows/mutants-nightly.yml`,
`.github/workflows/mutants-nightly-cancelled.yml`,
`.github/scripts/mutants_nightly.py` and its tests in
`tests/ci/test_mutants_nightly.py`, and `.github/scripts/mutants-issue.sh`.
The "Nightly mutation grading" section of `docs/src/contributing.md`
describes how to dispatch and read a run.
