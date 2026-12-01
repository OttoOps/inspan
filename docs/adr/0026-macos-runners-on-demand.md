---
status: accepted
date: 2026-12-01
---

# Pull requests use macOS runners only when the change can behave differently on macOS

## Context and problem statement

Every code pull request ran `check (macos-15)` in `ci` and two macOS builds
plus `install (macos-15)` in `release`. macOS runners are the scarce ones:
v0.25.0's tag run waited about 15 minutes for a runner to sign, then again
for its macOS install, while a handful of open pull requests held the same
pool. Most pull requests change the board, the reconciler or the docs, and
those behave the same on Linux and macOS.

## Decision drivers

- A release tag never waits behind pull request jobs for a macOS runner.
- A change that can break on macOS still gets checked on macOS before it
  merges.
- The rule runs without anyone labelling a pull request.

## Considered options

1. Keep macOS on every code pull request.
2. Drop macOS from pull requests and catch macOS breaks on the tag.
3. Run macOS on a pull request only when its diff touches code that can
   behave differently on macOS.

## Decision outcome

Chosen: option 3.

`.github/scripts/macos_scope.py` reads the diff from the base and says
whether it needs macOS. A file does when:

- it is `build.rs`, `deploy/install.sh`, `ci.yml`, `release.yml` or the
  script itself,
- its path names macOS (`macos`, `darwin`, `apple`, `launchd`, a `.plist`),
  or
- its base or head version contains `target_os`, `target_vendor` or
  `consts::OS`. That covers `cfg(target_os = "linux")` too, whose other
  branch is the macOS one, and the target-specific dependencies in
  `Cargo.toml`.

A git error counts as needing macOS. `ci` sets its platform matrix from the
answer, and `release` sets its build and install matrices the same way. Tags
always build, sign and install on macOS. Pushes to `main` check on Linux
only, since the pull request already ran whatever macOS checks it needed.

### Consequences

- Good: most pull requests leave the macOS pool to tags. Over the 40 commits
  before this one, 5 code changes would have used macOS, against 35 before.
- Bad: a macOS-only break in a file with no OS branch (a dependency's own
  macOS bug pulled in through `Cargo.lock`, say) first shows on the tag. Rerun
  the failed jobs after the fix, or cut a patch release.
- Bad: a large file such as `src/setup.rs` that holds one OS branch sends
  every change to it to macOS.
