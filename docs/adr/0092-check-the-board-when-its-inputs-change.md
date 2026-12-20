---
status: accepted
date: 2026-12-20
---

# Check the board when its inputs change

## Context and problem statement

In the 24 pull requests through #1399, 29 non-release runs completed all
four browser jobs on the first attempt. Five failed in Playwright. A fixture
that gave supposedly equal rows different timestamps could reorder the PR
list. A phone turned upright also exposed a real 36 px overlap between a
notice and the next card. See [#1400](https://github.com/OttoOps/inspan/issues/1400).

The slowest browser job took a median 409 seconds. Every platform and
browser waited for the web job, including its median 95 seconds of unit
tests. For 13 of the 29 runs the browser inputs were unchanged. Those
browser jobs used 258 runner-minutes in total.

## Decision drivers

- Keep the checks that saw the overlap. Each browser failure counts on its
  first attempt and keeps its trace.
- Check Rust and Chromium against the same bundle. Keep the API fixtures
  and generated board types under test on a Rust change.
- Decide from the code being tested. On five of 32 non-release runs with
  checkout data, the event's base differed from the merge's first parent.
  On #1397 that selected macOS for unrelated changes already on main.

## Considered options

1. Run every browser case on every code change. Playwright serves a static
   Vite build and fixture API responses, so a Rust-only change repeats the
   same browser exercise.
2. Move Playwright to nightly. A real layout failure could then merge.
3. Run it on every change to a board input, on code entering the merge
   queue and on main. Start the other checks as soon as their inputs exist.

## Decision outcome

Choose option 3. On a pull request, CI and the release rehearsal read the
two parents of the checked-out merge. The second must be the reported PR
head. Compare the first with the merge, counting a rename as a deletion and
an addition. A failed comparison or mismatched head fails the check.

The existing docs and pure version bump exceptions stand. For other changes
the `bundle` job builds `web/dist` once. Both Linux runners, any macOS runner
selected by [ADR 0026](0026-macos-runners-on-demand.md), and the sentinel
job require that artifact. The sentinel job type-checks the shared fuzz
harness on stable Rust and checks its resolved dependencies. The separate
`fuzz-nightly` workflow builds and links the target with the pinned nightly
toolchain and runs it under AddressSanitizer.

Only a pull request made up entirely of known native build inputs can omit
the web tests. The list in `.github/scripts/ci_scope.py` includes Rust
sources, Cargo files, tests, skills, fuzz inputs and the embedded service
definitions. Changes to `web/`, `src/pair.html`, `src/pcm-worklet.js`,
`build.rs` or an unrecognized build input run the full suite. A future
browser dependency on a native input must move that input out of this list.

Type checking and Vitest run alongside the bundle build. The four browser
jobs start from the uploaded bundle. Each gets every fourth test across
the two viewports. The web job compares their full inventories with the
unsharded list. The required `check` job fails on a missing decision, a
missing or failed selected job, or a skip outside the selected scope.

### Consequences

- A browser assertion covers the DOM the user sees. Rust tests remain
  responsible for what the server actually returns.
- An unchanged browser suite consumes no browser runners on a native-only
  PR. When both suites run, one more Linux job installs the npm packages.
- A web test failure can now arrive after other jobs have started. The
  final check still waits for every selected result.
