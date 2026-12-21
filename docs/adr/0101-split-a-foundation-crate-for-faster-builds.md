---
status: accepted
date: 2026-12-21
---

# Split a foundation crate for faster builds

## Context and problem statement

`inspan` was one crate of about 170,000 lines. rustc runs a crate's front end
on one thread, so builds spent long stretches on one unit while other cores
waited. Two crates can overlap: Cargo starts the upper one as soon as the lower
one's metadata exists.

## Considered options

1. Keep one crate.
2. Move a lower layer into its own crate, only where code moves without
   changing what it does.
3. Also split the store, the workflow layer and the board, or the one
   integration test crate, `tests/all`.

## Decision outcome

Chosen: option 2. `crates/inspan-core` holds about 53,000 lines, not counting
its unit tests, and `inspan` about 97,000. `src/lib.rs` re-exports the moved
modules, so `crate::config` and `inspan::config` still work.

**What goes where.**

- `inspan-core` holds code that needs no workflow state: code hosts, config,
  slots, issue and flow parsing, harness launching, MCP upstreams, themes, and
  the test fakes for them.
- `inspan` holds everything that touches `Store`, `Wf`, the sandbox, the MCP
  server or the board.
- `inspan-core` never depends on `rusqlite`, `rquickjs` or `oxc_*`. SQLite's C
  build is the last dependency to finish, and a crate that waits for it can't
  start early.
- Rust allows `impl Wf` only in the crate that defines `Wf`. A module with
  both parts keeps its `impl Wf` in `src/<module>.rs` and re-exports the rest
  from `inspan-core`.

**Measured result.** Base and split alternated in the same 4-CPU sandbox. Each
change is the geometric mean of the paired ratios.

| Build | Before | After | Change | Pairs |
|---|---|---|---|---|
| `cargo test --no-run`, dependencies built | 115.3 s | 101.7 s | -11.5% (-19% to -5%) | 6 |
| `cargo build --profile dist`, clean | 288.4 s | 277.9 s | -2.4% (-17% to +24%) | 12 |
| `cargo clippy --all-targets`, dependencies built | 75.7 s | 76.8 s | +1.3% (-2% to +6%) | 3 |

### Consequences

- Good: the test build, which CI runs on every code change, is about 11% faster,
  and all six pairs were faster.
- Bad: the clean release build is not measurably faster. Its last step, the
  thin LTO link of the binary, took 75 to 140 seconds and still covers all of
  the code.
- Bad: `tests/all` is still one crate and the longest step in the test build
  and in clippy. Splitting it is the next thing to try.
- `inspan-core` keeps version `0.0.0`. Its build script reads the release
  version from the root `Cargo.toml`, and its code uses `INSPAN_VERSION` where
  it used `CARGO_PKG_VERSION`.
- release-plz releases only `inspan`. It leaves a nested crate's files out of
  the root package and can count that crate's commits only as patches, so
  `.github/release-plz/inspan-core` links to the crate's sources and makes them
  count as the root package's. A commit that changes only `inspan-core`'s
  `Cargo.toml` or `build.rs`, and not `Cargo.lock`, starts no release by itself.
