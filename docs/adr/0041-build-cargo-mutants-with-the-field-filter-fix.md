---
status: accepted
date: 2026-12-05
---

# Build cargo-mutants with the field filter fix

## Context and problem statement

[ADR 0038](0038-pack-mutants-shards-by-measured-cost.md) has each nightly
shard grade an explicit list of mutants, one anchored `--re` per name. The
drill that proved its finish job,
[47458293658](https://github.com/OttoOps/inspan/actions/runs/47458293658),
showed every matrix and finish shard finding 22-25 mutants for a list of 6-8.
cargo-mutants 27.1.0's `visit_expr_struct` adds its "delete field" mutants
(genre `StructField`) without calling `allows_mutant`, so `--re` and
`--exclude-re` never filter them. All 20 of them in this crate land in every
shard, and the drill's plan listed all 20 although its regex matched none of
them. A full run with 256 shards would grade each one 256 times, and every
shard would run about 80 minutes longer than planned.

Upstream fixed it in
[sourcefrog/cargo-mutants#634](https://github.com/sourcefrog/cargo-mutants/pull/634),
merged as `b00aff0c6ca0670bccdf4eb2ece9e15c4c35c8b9`, which no release
carries yet. On 2026-12-05 Paul chose to pin that fix.

## Decision drivers

- A shard grades its list and nothing else.
- One run lists and grades with the same cargo-mutants.
- The pin is exact and has a planned way out.

## Considered options

- Build cargo-mutants from the fix's commit, pinned by SHA
- Exclude `StructField` mutants with `--exclude-re`
- Wait for a release

## Decision outcome

Chosen: build from the fix's commit.

`mutants-nightly.yml` sets `CARGO_MUTANTS_REV` to
`b00aff0c6ca0670bccdf4eb2ece9e15c4c35c8b9`. A `build cargo-mutants` job runs
`cargo install --git https://github.com/sourcefrog/cargo-mutants --rev
"$CARGO_MUTANTS_REV" --locked` and caches the result under a key made from
the SHA, the runner's OS and its architecture, so most runs restore it
instead of building. The job uploads the one binary as the
`mutants-nightly-cargo-mutants` artifact, and the plan, matrix and finish
jobs download it and put it first on `PATH`. A run therefore lists and grades
with the same build. `taiki-e/install-action` still installs cargo-nextest.

The commits from 27.1.0 to the pin also add the
`#[mutants::exclude_re]` attribute and honour `#[mutants::skip]` on `const`
and `static` items. This crate uses neither attribute, so the mutants the
pin generates are the ones 27.1.0 generated.

### The guard

Before a matrix or finish shard grades, `mutants-grade.sh` runs `cargo
mutants --list --json` with the shard's own arguments, which lists without
building. When that list holds a mutant outside the shard's planned list,
the shard fails with an error that names each extra mutant, and grades
nothing. A planned mutant missing from the list is a warning, and it stays
ungraded, so the report names it. A future cargo-mutants change that widens
`--re` matching fails each shard before it spends any time grading.

### `mutants-diff.yml`

`mutants-diff.yml` stays on 27.1.0 from `install-action`. It selects with
`--in-diff` and `--shard`, which 27.1.0 applies to the whole list of
mutants after it generates them, and it passes no `--re`, so the bug does
not reach it. Since this crate uses neither new
attribute, a labelled pull request and the nightly grade the same mutant
set for the same lines. Moving it would add a build or cache restore job
to every labelled pull request's run for no change in what it grades.

### The way out

When a cargo-mutants release carries #634, both workflows go back to
`taiki-e/install-action` with that release, the `build cargo-mutants` job and
`CARGO_MUTANTS_REV` go away, and the guard stays.

### Consequences

- Good: each shard grades its own list. The guard catches a repeat before
  any grading time is spent.
- Bad: a cache miss builds cargo-mutants before the plan job can start, once
  per SHA, OS and architecture, and GitHub evicts the cache after 7 days
  unused.
- Bad: the nightly runs an unreleased commit. The pin is exact, and the
  guard checks the one behaviour it was pinned for.
- Bad: the nightly and `mutants-diff.yml` run different cargo-mutants
  builds until the release, so a mutation operator that changes upstream
  between 27.1.0 and the pin would show up only in the nightly. The commits
  in that range change none for this crate.

## Pros and cons of the options

### Build from the fix's commit, pinned by SHA

- Good: fixes the cause, with the same filters on every mutant genre.
- Bad: a build step and a cache to keep.

### Exclude `StructField` mutants with `--exclude-re`

- Bad: 27.1.0's `--exclude-re` misses the same mutants, for the same reason,
  and its other filters work by file or by call, so dropping them would stop
  grading "delete field" mutants at all.

### Wait for a release

- Bad: until then every full run grades each "delete field" mutant once per
  shard and runs past its stops.

## More information

Issue #494; ADR 0038; sourcefrog/cargo-mutants#632 and #634;
`.github/workflows/mutants-nightly.yml`, `.github/scripts/mutants-grade.sh`,
`check-selection` in `.github/scripts/mutants_nightly.py` and its tests in
`tests/ci/test_mutants_nightly.py`. The "Nightly mutation grading" section of
`docs/src/contributing.md` names the pin.
