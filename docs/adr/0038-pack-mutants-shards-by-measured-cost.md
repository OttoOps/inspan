---
status: accepted
date: 2026-12-04
---

# Pack mutants shards by measured cost and finish the leftovers

## Context and problem statement

[ADR 0033](0033-size-and-share-the-nightly-mutation-runs.md) deals a full
run's mutants round-robin into shards of 9, planned at 205 s a mutant and
680 s of fixed cost. The first staged full run on `main`,
[47409586213](https://github.com/OttoOps/inspan/actions/runs/47409586213)
(2c225b4, 55 wide, 4 h 47 min), planned 2,684 mutants into 254 shards and
graded 2,674 of them. Eight shards (2, 4, 19, 34, 101, 153, 172 and 202) hit
the 80-minute stop 1 or 2 mutants short, so the run posted no
`mutants/full`.

The run's own figures, from its `outcomes.json` files:

| outcome | mutants | mean s | median s |
| --- | ---: | ---: | ---: |
| caught | 2,035 | 229 | 228 |
| missed | 412 | 429 | 410 |
| timeout | 14 | 817 | 735 |
| unviable | 213 | 6 | 4 |
| all | 2,674 | 245 | - |

The unmutated baseline took 544 s on average (median build 86 s, median test
396 s) and up to 876 s. A mutant costs 245 s on average, not 205, and a
survivor or a timeout costs two to four times what a caught mutant does.
Round-robin gives every shard the same count, so a shard that draws 3 or 4
survivors or a timeout runs long. Planned with the run's own times, the
254-shard round-robin plan puts its heaviest shard at 84 minutes, and its
eight heaviest shards include six of the eight that stopped.

More shards is not the fix: 254 already sits beside GitHub's 256-job matrix
limit.

## Decision drivers

- Every planned mutant gets an outcome, so a full run can post
  `mutants/full`.
- The heaviest shard decides when the run ends and whether it hits the stop,
  so plan for the heaviest shard, not the average.
- Stay inside the 256-job matrix and the 55-job total of
  [ADR 0036](0036-let-a-dispatch-grade-55-wide.md).
- cargo-mutants 27.1 shards only by `--shard k/n`, so a shard that grades a
  chosen set of mutants has to name them.

## Considered options

- Pack shards by each mutant's measured time, and grade what stopped shards
  leave in a finish job
- Round-robin at 245 s a mutant
- Raise the 80-minute stop

## Decision outcome

Chosen: pack by measured time, and finish the leftovers.

### Packing

The plan job looks for the newest completed full run on the same branch, not
a drill, whose `mutants-nightly` artifact has not expired, and reads each
graded mutant's time from that artifact's merged `outcomes.json`: the sum of
its build and test phases. A drill also looks on `main` when its own branch
has none, so a drill on a test branch exercises the packing. A mutant that
run did not grade gets the mean time of that run's mutants with the same
file and mutation, which finds a mutant whose line moved, or else the mean of
all its mutants.

It packs longest first: each mutant, from the most to the least expensive,
goes to the shard with the least planned time. It starts from the fewest
shards whose average fits the 45-minute budget and adds shards until the
heaviest fits, up to 256. Each shard keeps the order of `cargo mutants
--list`. A shard's planned time is 680 s of fixed cost plus its mutants'
times; 680 s stays above the baseline's 544 s mean, since a shard pays for
setup too.

On run 47409586213's data, 2,684 mutants pack into 256 shards and the
heaviest is planned at 54 minutes, the average of all shards. Round-robin
into the same 256 shards plans its heaviest at 77 minutes. The 45-minute
budget does not fit in 256 shards at this crate's size, so the plan job
reports the heaviest shard's planned time in its summary.

With no earlier run to read, the plan job deals the mutants round-robin as
ADR 0033 does, sized at 245 s a mutant: shards of 8, at most 254 plus
`run_number % 3`.

### Naming the mutants

The plan uploads `shards.json`, which lists each shard's mutants by name with
their planned seconds. A shard job passes cargo-mutants one `--re` per
mutant: the name, anchored with `^` and `$`, with each character Rust's
`regex` crate treats as a meta character (`\ . + * ? ( ) | [ ] { } ^ $ # &
- ~`) escaped and nothing else. Python's `re.escape` is not safe here, since
`regex` 1.10 reads `\<` and `\>` as word boundaries, and mutant names hold
`<impl ...>`. cargo-mutants matches `--re` against the name with its line
and column, as `--list` prints it, and those names are unique. Every one of
run 47409586213's 2,684 names, escaped this way, matches itself and no other
under `regex` 1.10.

A drill's own regex filters `--list` in the plan job only, since cargo-mutants
ORs its `--re` patterns. For the same reason the plan job fails when
`.cargo/mutants.toml` sets `examine_re`. A diff run's shards still pass `--in-diff`, which
selects the same mutants as the plan.

### Finishing the leftovers

After the matrix, a `find leftovers` job lists each planned mutant that no
shard's `outcomes.json` holds: the ones a stopped shard did not reach, and
all of a lost shard's. It packs them the same way, from the times they were
planned at, into at most the run's width of shards. A `finish` matrix grades
them under the same 10G scope and 80-minute stop, at the run's width. It
starts only once every matrix shard has ended, so it never adds to the jobs
the run holds.

A mutant counts as graded only when its outcome is caught, missed, timeout or
unviable; an unclassified failure, such as a killed test process, is graded
again. The report takes one such outcome per mutant from all the shards'
`outcomes.json` files and writes the counts, `missed.txt` and the other
lists, and the merged `outcomes.json` from it, so the counts, the survivors
and the ungraded list always agree. It posts `mutants/full`
only when every planned mutant has an outcome and every shard artifact
downloaded, even if a matrix shard failed and the finish job graded its
mutants. The `file the failure` job still files the failed shard on a
scheduled run.

When mutants still have no outcome after the finish job, the run is
partial: the summary names each one (up to 100, the rest in `ungraded.txt` in
the `mutants-nightly` artifact), the counts are marked partial, it posts no
`mutants/full`, and the survivors job adds to the known list rather than
replacing it. A shard stopped at 80 minutes is a warning, as under ADR 0033,
so a run whose only gaps come from stops still passes; a shard or finish job
that fails any other way still fails the run.
The report's `lost` output, and the `mutants-nightly-state` artifact, now
hold the count of ungraded mutants instead of shard indexes, so a scheduled
run files the failure issue when it and the scheduled run before it both left
mutants ungraded.

A scheduled run's name now says its mode, as `mutants-nightly full,
scheduled`, so the plan job can tell a scheduled full run from a diff run.

### Testing the stop

A `stop` dispatch input sets the minutes before each matrix shard is
stopped, from 1 to 80, default 80. The finish job always gets 80. A drill
with a short `stop` makes shards stop short, so the finish job can be tested
without waiting 80 minutes.

### Consequences

- Good: on run 47409586213's data, the heaviest planned shard drops from 84
  minutes under the old 254-shard plan to 54, the same as the average shard.
- Good: a shard that runs long costs a few minutes of a finish shard, not
  the run's `mutants/full`.
- Bad: the planned time comes from one earlier run, and runners differ by
  about 30%. A 54-minute shard can still run past 70 minutes on a slow
  runner.
- Bad: the first full run on a branch, and every run after its last full
  run's artifact expires after 30 days, deals round-robin from the 245 s
  average.
- Bad: the finish job adds a tail to the run. A few leftovers grade in one
  shard of 11 minutes of fixed cost plus their time, and the run waits for
  its slowest matrix shard before the finish starts.
- Bad: when a whole run's shards fail, for example on a broken baseline, the
  finish job grades the same mutants again, up to the run's width of shards,
  and fails the same way.
- Bad: each shard passes cargo-mutants one regex per mutant, about 10 a
  shard, and a finish shard after lost shards passes many more.
- Neutral: the plan keeps 680 s of fixed cost where the run measured 544 s
  of baseline, so a shard is planned a few minutes long.

## Pros and cons of the options

### Pack by measured time, and finish the leftovers

- Good: balances survivors and timeouts across shards, which round-robin
  cannot see.
- Good: the finish job grades what any shard leaves, whatever the cause.
- Bad: depends on an earlier run's artifact, and on naming each mutant by
  regex.

### Round-robin at 245 s a mutant

- Good: no state between runs.
- Bad: at 245 s the crate needs 336 shards of 8, past the matrix limit, so
  shards stay at 10 or 11 and the survivors still cluster by chance.

### Raise the 80-minute stop

- Good: one line.
- Bad: the stop sits inside an 84-minute step and a 90-minute job so a
  stopped shard can still upload, and guardrail 1 plans shards at 45
  minutes. Raising it moves the problem to the job timeout.

## More information

Issue #494; ADR 0033, whose sharding (shards of 9 dealt round-robin, in
"Sharding") and whose "Running long" result for the report this ADR
supersedes; ADR 0036; `.github/workflows/mutants-nightly.yml`,
`.github/scripts/mutants_nightly.py`, `.github/scripts/mutants-grade.sh`, and
the tests in `tests/ci/test_mutants_nightly.py`, which pack run
47409586213's times from `tests/ci/fixtures/run-47409586213.json.gz`. The
"Nightly mutation grading" section of `docs/src/contributing.md` describes
the sizing and the finish job.
