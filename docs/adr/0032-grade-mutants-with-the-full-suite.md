---
status: accepted
date: 2026-12-03
---

# Grade mutants with the full test suite

## Context and problem statement

`.cargo/mutants.toml` graded every mutant with the `pr_chaos` tests only, so
a mutant survived whenever `pr_chaos` never ran its line, even when another
test checked that line closely. On the PR branches in #494 almost nothing was
caught, and `fix/440-launch-request-id` came back 2 caught and 78 missed. The
nightly paid for that grading at 45-63 s a mutant on `ubuntu-latest`, about
80% of it rebuilding the `--test all` binary, and five of its eight shards ran
out of time.

The planned `mutants-nightly.yml` sizes its shards from a measured
seconds-per-mutant figure, so this ADR records the grading setup and what it
costs.

## Decision drivers

- A survivor should mean no test notices the change, so that a survivor is
  worth someone's time to read.
- Seconds per mutant, split into build and test, measured on the runner the
  grading will use.
- Grading runs only on GitHub Actions, which is free for this public
  repository; the desktop's cargo-lane shim refuses whole-crate mutants.

## Considered options

- The whole `--test all` suite under nextest
- A per-file test map built from coverage
- `pr_chaos` only, the status quo

## Decision outcome

Chosen: the whole `--test all` suite under nextest, with
`timeout_multiplier = 2.0` and `build_timeout_multiplier = 2.0`, so a test
run that takes twice the unmutated baseline's time is a timeout and one mutant
cannot hold a shard. The `mutants` profile moves from `Cargo.toml` to
`.cargo/config.toml` and sets `incremental = true` and `debug = "none"`, with
Rust's default codegen units and linker.

The profile lives in `.cargo/config.toml` because cargo lets a config profile
override `Cargo.toml` key by key, so an older commit can be graded with
today's settings. `mutants-diff.yml` takes `base`, `head` and `shards`
inputs, and when `head` is not the dispatched commit it checks `head` out and
copies `.cargo/mutants.toml` and `.cargo/config.toml` over it.
Each shard runs inside a `systemd-run` scope with `MemoryMax=10G` and
`MemorySwapMax=0`, as drawbar does, and a report job merges whatever shards
finished.

### Measurements

Every run below was a dispatch of `mutants-diff.yml` on `ubuntu-latest`, which has 4
vCPU and 16 GB for a public repository, with cargo-mutants 27.1.0 and
nextest 0.9.151, grading the diff of a merged PR as it landed on `main`. #467,
`17ac00a5..9834552b`, holds 42 mutants. #462, the
`fix/440-launch-request-id` branch from the #494 table, holds 100, and #487,
the `fix/481-board-open-pr-visible` branch, holds 27. Times
are from each shard's `outcomes.json`, and the mean includes unviable
mutants, which fail to build in a few seconds.

| run | diff | tests | profile | caught | missed | unviable | median build s | median test s | mean s per mutant |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [47183742856](https://github.com/OttoOps/inspan/actions/runs/47183742856) | #467 | `pr_chaos` | incremental, rust-lld | 10 | 31 | 1 | 10.2 | 18.8 | 27.6 |
| [47186713644](https://github.com/OttoOps/inspan/actions/runs/47186713644) | #467 | full | incremental, rust-lld | 40 | 1 | 1 | 13.4 | 33.8 | 83.1 |
| [47191685289](https://github.com/OttoOps/inspan/actions/runs/47191685289) | #467 | full | `incremental = false` | 40 | 1 | 1 | 54.3 | 36.3 | 116.1 |
| [47198327216](https://github.com/OttoOps/inspan/actions/runs/47198327216) | #467 | full | incremental, mold | 40 | 1 | 1 | 14.1 | 29.0 | 95.4 |
| [47204032362](https://github.com/OttoOps/inspan/actions/runs/47204032362) | #467 | full | incremental, `codegen-units = 16` | 40 | 1 | 1 | 15.7 | 39.9 | 88.2 |
| [47210378704](https://github.com/OttoOps/inspan/actions/runs/47210378704) | #462 | full | chosen | 68 | 12 | 20 | 12.6 | 51.9 | 105.7 |
| [47224938802](https://github.com/OttoOps/inspan/actions/runs/47224938802) | #487 | full | chosen | 24 | 3 | 0 | 12.7 | 47.0 | 92.7 |

On #462 the chosen setup catches 68 mutants where the `pr_chaos` grading
caught 2, and on #487 it catches 24 where `pr_chaos` caught 1. By outcome, a caught mutant cost a mean of 93 s, since nextest stops
at the first failing test, and a missed one cost 342 s because it runs the
whole suite. Each shard also pays a fixed cost before its first mutant, about
20 s of setup and then the unmutated baseline. The baseline took 290-580 s,
with 120-175 s of build on a warm cache and 240-410 s of tests. Survivors cluster, so shards of
equal count finish unevenly. On #462 the shard that drew 6 of the 12
survivors took 64 minutes, while the others took 16-35.

For sizing shards, plan on 10 minutes of fixed cost per shard and about 110 s
a mutant, so a 45-minute shard holds about 19 mutants. A full sweep of the
2,299 mutants in today's `examine_globs` would take about 70 runner-hours.

### Build cost

The 45-63 s per mutant in #494 came from non-incremental builds.
`dtolnay/rust-toolchain` exports `CARGO_INCREMENTAL=0`, which overrides the
profile, and the nightly passed it to cargo-mutants. The first two runs above
were incremental only because the outer `sudo` of the memory cap resets the
environment, which also dropped the workflow's `RUSTFLAGS` and so the mold
linker. Setting `incremental = false` in the profile brought the old build
time back, 54.3 s median against 13.4 s, so the profile sets
`incremental = true` and the grading step runs cargo-mutants with
`env -u CARGO_INCREMENTAL`. With incremental builds on, the build is about
15% of a mutant's time, and the test run is the rest.

mold made no measurable difference against Rust's default linker, rust-lld,
at 14.1 s against 13.4 s, which is inside the run-to-run spread, so the job no longer
installs it. Sixteen codegen units made the build slower, at 15.7 s, so the
profile keeps the test profile's default.

### Consequences

- Good: a survivor now means no test in the suite noticed the change. On #467
  the one mutant left, `!=` to `==` in `Wf::bind`, survives every test.
- Good: an older commit can be graded with the current setup, which is how
  every run above graded a PR that had already merged.
- Bad: a mutant costs about three times what `pr_chaos` grading cost, 83 s
  against 28 s on #467, and a missed mutant pays the whole suite. The full
  sweep cannot fit in one night's shards at today's `examine_globs`.
- Bad: the paused mutation job in `chaos-nightly.yml` reads the same
  `.cargo/mutants.toml` and now grades with the whole suite too, with
  `CARGO_INCREMENTAL=0` still set, so a dispatch with `mutants` checked
  would run far past its 300-minute shards. `mutants-nightly.yml` replaces
  it.
- Neutral: test time varies by about 30% between runs of the same diff,
  depending on the runner, so compare medians across runs, not single
  mutants.

## Pros and cons of the options

### The whole `--test all` suite under nextest

- Good: catches 40 of 41 viable mutants on #467 and 68 of 80 on #462.
- Good: nothing to build or keep current beside the tests themselves.
- Bad: a missed mutant runs the whole suite, about 5-6 minutes on a 4-vCPU
  runner.

### A per-file test map built from coverage

- Good: a smaller test set per file would cut test time for files the slow
  tests never reach.
- Bad: no such map exists. `chaos-nightly`'s coverage measures `pr_chaos`
  alone, so a map needs coverage per test or per module, collected and kept
  current.
- Bad: on #467, the tests that caught the `wf.rs` and `board.rs` mutants were
  in `board::`, `pending::` and `flow::`, the modules that hold most of the
  suite's time. On the desktop, `board::` alone took 723 of the suite's 1,486
  test-seconds. A map would keep those modules for these files and save little.

### `pr_chaos` only

- Good: cheapest per mutant, at 27.6 s on #467.
- Bad: caught 10 of 41 viable mutants on #467 and 2 of 80 on #462, so a
  survivor says almost nothing.

## More information

Issue #494; `.cargo/mutants.toml`, `.cargo/config.toml`,
`.github/workflows/mutants-diff.yml`, and `.github/scripts/mutants-timing.py`,
which prints the per-outcome table in each run's job summary. The
"Diff mutation check" section of `docs/src/contributing.md` describes how to
dispatch a run.
