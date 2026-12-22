---
status: accepted
date: 2026-12-22
---

# Speed up release builds

Extends [ADR 0100](0100-build-a-release-on-main-before-its-tag.md) and
[ADR 0103](0103-compile-for-macos-on-linux.md).

## Context and problem statement

With pre-release builds on `main` (ADR 0100) and Linux cross-compilation for
macOS (ADR 0103), tagging a release takes under 3 minutes once `main`'s build
is finished. The pre-release build itself, however, still took 6.9 to 8.2
minutes across the seven warm-cache runs up to v1.1.0 (median 445 s, v1.1.0
at 489 s):

- **Compilation (284-311 s on the slowest target):** Even on an exact
  dependency cache hit, compiling `inspan` alone took 4-5 minutes. On a 4-core
  profile of `[profile.dist]` (`opt-level = 3`, `lto = "thin"`,
  `codegen-units = 4`), `libinspan.rlib` grew to 214 MB (83 MB `.rmeta` plus
  137 MB of LLVM bitcode), `lib` took 64.6 s and `bin` spent 51.1 s (43% of
  total compile time) re-running cross-crate ThinLTO over all 334 dependency
  crates on every change to `inspan`.
- **Linux build tools (8-114 s):** `release-build.yml` still installed `mold`
  (and `musl-tools` on musl targets) through `apt-get` on every run, pulling
  10 extra transitive packages for `mold` from `azure.archive.ubuntu.com`. In
  v1.1.0's pre-release run that 5 MB download throttled to 47.8 kB/s and
  stalled `x86_64-unknown-linux-musl` for 114 s. Meanwhile `ci.yml` already
  installed `mold` in 1 s with `rui314/setup-mold`, and musl targets link
  statically using rustc's bundled musl CRT without `musl-tools` once C
  dependencies (`ring`, `libsqlite3-sys`, `rquickjs-sys`) are restored from
  cache.
- **Serial workflow hops (89 s median pre-build + 12 s post-build):**
  `release-plz.yml` chained four separate jobs (`release PR` -> `plan release
  build` -> `release build / web` -> `release build / build` -> `release build
  ready`), paying runner queue waits and extra checkouts before compilation
  started and after it finished. `release_ahead.py plan` also fetched stale
  `release-plz-*` branches oldest-first.

## Decision drivers

- Cut pre-release build wall time toward 50% (and at least 25%).
- Keep runtime performance (`inspan bench`), binary size, C-library hardening
  (`check_macho.py`), and test coverage at or better than baseline.
- Avoid invasive file moves across `src/` that would conflict with active
  branches.

## Considered options

1. **Keep `lto = "thin"` and split `inspan` into a Cargo workspace.** Sixty-two
   files in `src/` hold `impl Wf` (79k lines in one strongly connected
   component), and splitting the repo would also require changing `release-plz`,
   `is_release_bump.py`, and dozens of integration tests while conflicting with
   active worktrees.
2. **Switch `[profile.dist]` to `lto = "off"`, `codegen-units = 16`,
   `opt-level = 3`.** Cuts 4-core rebuild from 117.6 s to 64.0 s (-46%), but
   grows the stripped binary from 52.3 MB to 57.4 MB (+10%) and `.tar.gz` from
   21.5 MB to 23.1 MB.
3. **Hybrid `[profile.dist]`: `opt-level = "s"`, `lto = "off"`,
   `codegen-units = 16`, `strip = true`, with `[profile.dist.package."*"]
   opt-level = 3`, plus workflow and Linux tool fixes.** Dependencies
   (`rquickjs`, `oxc_*`, `rusqlite`, `ring`, `tokio`, `axum`, `serde_json`),
   where hot compute lives, stay at `opt-level = 3` and are cached once per
   lockfile. `inspan`'s orchestration code compiles with `opt-level = "s"` and
   no cross-crate LTO.

Measured on 4 cores (`taskset -c 0-3`, warm deps, `inspan bench -n 1000`):

| Profile | 4-core rebuild | Stripped binary | `.tar.gz` | `bench` p50 (triv / call / mem / search) | `bench` p95 |
|---|---:|---:|---:|---|---|
| Baseline (`thin`, `cgu=4`, `opt=3`) | 117.6 s | 52.3 MB | 21.5 MB | 0.33 / 0.38 / 0.40 / 0.38 ms | 0.35 / 0.39 / 0.42 / 0.39 ms |
| `off`, `cgu=16`, `opt=3` | 64.0 s (-46%) | 57.4 MB | 23.1 MB | 0.36 / 0.40 / 0.42 / 0.40 ms | 0.47 / 0.46 / 0.47 / 0.53 ms |
| `off`, `cgu=16`, root `"s"`, deps `3` | 61.7 s (-48%) | 50.5 MB | 20.0 MB | 0.35 / 0.40 / 0.42 / 0.39 ms | 0.40 / 0.43 / 0.46 / 0.40 ms |
| `off`, `cgu=16`, root `"z"`, deps `3` | 59.8 s (-49%) | 47.9 MB | 18.8 MB | 0.36 / 0.42 / 0.44 / 0.40 ms | 0.46 / 0.55 / 0.55 / 0.56 ms |

## Decision outcome

Chosen: option 3.

- **Dist profile:** `[profile.dist]` uses `opt-level = "s"`, `strip = true`,
  `lto = "off"`, `codegen-units = 16`, with `[profile.dist.package."*"]
  opt-level = 3`. `src/upstream/mod.rs` also gates `pub mod fake` behind
  `#[cfg(any(test, feature = "test-faults"))]`.
- **Linux build tools:** `release-build.yml` installs `mold` with the pinned
  `rui314/setup-mold` action already used in `ci.yml` (~1 s, no `apt-get`).
  `musl-tools` is installed with `--no-install-recommends` and bounded HTTP
  timeouts/retries only on a `Swatinem/rust-cache` miss (`cache-hit != 'true'`),
  since exact hits already hold the compiled C libraries and rustc's musl target
  links with its bundled CRT.
- **Workflow pipeline:**
  - `release-build.yml` builds the 2-second Vite board bundle inline (with npm
    caching) instead of blocking all five builds behind a separate `web` job,
    and compresses the `inspan` and `t3cm` archives in parallel.
  - `release-plz.yml` folds `plan release build` and uploading the
    `release-tree-<tree>` marker into `release PR` (passing `GITHUB_SHA`
    explicitly via `RELEASE_AHEAD_PUSH`), removing the `plan-release-build` and
    `release-build-ready` jobs.
  - `release_ahead.py` scans `release-plz-*` branches newest-first, detects an
    incompatible `release-tree-*` immediately instead of waiting for the wrong
    build, fails fast if an archive expires or a target completes without its
    archive, and re-reads artifacts once on completion to avoid a race with the
    last upload.

### Consequences

- Good: Cuts release compilation nearly in half while producing smaller
  binaries and archives with virtually identical `inspan bench` latency and no
  change to C-library protections or tests.
- Good: Eliminates `apt-get` on every warm Linux release build and removes
  three serial job hops from `release-plz.yml`.
- Good: Hand-edited release PRs (such as major version bumps) stop waiting for
  an incompatible `main` build as soon as `release PR` records its tree.
- Bad: Changing `[profile.dist]` creates a new `Swatinem/rust-cache` key, so
  the first run on `main` after merge rebuilds dependencies once.
