---
status: accepted
date: 2026-12-19
---

# Check VSIX entry limits with Kani

## Context

The [Open VSX reader](../src/security.md#open-vsx) checks a running byte
total and each entry's expansion ratio before reading any theme. Both
operations use saturating arithmetic on ZIP metadata. Archive fixtures
exercise the reader, but examples near the limits say little about sums
and products that exceed `u64`.

## Decision

Check the loop-free accounting step with [Kani 0.68.0](https://github.com/model-checking/kani/releases/tag/kani-0.68.0).
The standalone harness imports `src/theme/vsix/limits.rs` by path. It
compares the result, including the error when both limits fail, with the
documented bounds in `u128`. All three inputs are unrestricted. Six cover
properties exercise zero, equality, excess and overflow. Kani can report
success with an unsatisfied cover, so the runner checks the JSON report too.

Run the proof as a separate x86-64 Linux job in `ci` for changes to the
reader, harness, runner or workflow. The aggregate check requires that job
to pass when selected. A checksum pins the bundle, which names the exact
Rust nightly it requires. Building the entire service with that compiler
would bring in SQLite, QuickJS and the rest of the dependency graph for
a proof that needs only integer arithmetic.

## Consequences

On one Linux machine the [local command](../src/contributing.md#vsix-byte-limits)
took 8-10 seconds including downloads and cleanup. With the tools already
present, five verifier runs took a median of 309 ms. The proof rejected
changes that made either bound exclusive, wrapped either operation or
discarded the previous total.

The job depends on the release download, Rust distribution server and
Kani's experimental JSON format. Recheck the cover counts and a failing
case when updating the pin. The proof says nothing about how the ZIP
library supplies the sizes or how callers accumulate entries. The
two-entry reader test and Open VSX integration suite still exercise those
boundaries.
