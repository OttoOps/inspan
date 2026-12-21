---
status: accepted
date: 2026-12-21
---

# Build one release target on most pull requests

Extends [ADR 0026](0026-macos-runners-on-demand.md), which keeps macOS off
pull requests that can't affect it.

## Context and problem statement

A pull request that touched `src/` or `web/` built all four Linux release
targets with thin LTO, 1,000 to 1,600 runner-seconds a push. The install test
used only one of them. The builds are not a required check, and each pull
request saved its own copy of every build cache, which pushed the repository
past GitHub's 10 GB limit and evicted the caches on `main`.

## Decision outcome

`.github/scripts/release_scope.py` picks the targets:

- A release pull request, which changes only the version and the changelog,
  builds nothing, as before.
- Every other pull request that runs the workflow builds
  `x86_64-unknown-linux-musl`, the build the install test installs.
- The other Linux targets build when the diff touches `Cargo.toml`,
  `Cargo.lock`, `build.rs`, `release.yml` or the script, or a file that
  mentions `target_arch`, `target_env`, `target_feature`,
  `target_pointer_width` or `consts::ARCH` before or after the change.
- macOS builds when ADR 0026 says so.
- A tag builds everything.

In `ci` and `pages`, only `main` saves a Rust cache, and pull requests restore
it. macOS jobs still save on pull requests, because `main` runs no macOS
checks. `release` saves none: GitHub keeps a tag's cache to that tag, and the
workflow never runs on `main`.

### Consequences

- Good: most pull requests run one release build, not four, and leave the
  caches on `main` in place.
- Bad: a release build compiles every dependency until something on `main`
  saves a cache it can restore.
- Bad: a dependency or compiler problem on one target that the diff gives no
  hint of shows up after the merge. `ci` still compiles and tests on x86-64
  and ARM Linux before it.
