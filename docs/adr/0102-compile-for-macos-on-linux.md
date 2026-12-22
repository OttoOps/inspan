---
status: accepted
date: 2026-12-21
---

# Compile for macOS on Linux

Extends [ADR 0026](0026-macos-runners-on-demand.md),
[ADR 0099](0099-build-one-release-target-on-most-pull-requests.md) and
[ADR 0100](0100-build-a-release-on-main-before-its-tag.md).

## Context and problem statement

macOS was the last thing to finish everywhere it ran. A pull request with macOS
checks took 17 to 20 minutes, and every other job was done after 7. Most of that
was compiling: the macOS job spent about 12 minutes on clippy and the test build
and 4 on running the tests. The macOS release build took 9 minutes with a warm
cache, against 3 to 5 for each Linux target, so a release merged right after a
fix (17 of the 23 up to v0.130.1) waited for it.

The macOS binary loads two system libraries, `libSystem` and `libiconv`, and no
Apple framework. Nothing in it needs Apple's SDK.

## Decision drivers

- The same tests still run on a real Mac before a change merges.
- A release still runs on macOS 11 and is still signed and notarized.
- QuickJS runs untrusted scripts, so its C code keeps every protection that
  Apple's compiler gave it.

## Considered options

1. Rent larger macOS runners.
2. Run the macOS tests after the merge instead of on the pull request.
3. Compile on Linux, and use a Mac only to run the tests, sign and install.

## Decision outcome

Chosen: option 3, with [`cargo-zigbuild`](https://github.com/rust-cross/cargo-zigbuild).
Zig supplies a linker that writes Mach-O files, a C compiler for macOS and the
list of functions `libSystem` provides. `.github/actions/macos-cross` installs
both at pinned versions and hashes on an ARM Linux runner, the fastest of the
free ones for this build.

- **Tests.** `ci` lints and compiles the tests on Linux and packs them for
  `check (macos-15)`, which runs them. They compile in absolute paths, so Linux
  mounts the checkout at the path the Mac uses. `main` compiles and lints too,
  to keep the caches that pull requests restore, and uses no Mac.
- **Release.** `release-build.yml` builds the macOS target the same way. Signing,
  notarizing and the install test stay on a Mac.
- **Protections.** Zig's C compiler drops assertions, stack canaries and stack
  probes, which Apple's has on. Three `CFLAGS` restore them.
  `check_macho.py` fails the build when QuickJS lost one or SQLite lost its
  canaries. SQLite turns its own assertions off, and its probes aren't checked.
  The script also fails a binary that needs a newer macOS than 11 or loads a
  library that not every Mac has.
- **Fallback.** A pull request can't notarize, so the first release is the first
  time Apple sees a binary built this way. When `sign-macos` fails on a tag, the
  run builds on a Mac, signs that and publishes it. The run then passes, and it
  fails when the Mac build can't be signed either. Remove `build-on-mac`,
  `sign-mac-build` and the `continue-on-error` on `sign-macos` once a release has
  been notarized without them.

On the same source, five runs of tests compiled on Linux gave the same result for
each of 3,984 tests as a run compiled on a Mac.

### Consequences

- Good: compiling and running the macOS tests takes 6.5 to 7.6 minutes with a
  warm cache, and the macOS release build 3.3 to 4.9.
- Good: a pull request holds a macOS runner for about 5 minutes, not 12 to 20.
- Good: a change that no longer compiles on macOS fails on `main`, not on the
  tag, even when ADR 0026 kept macOS off its pull request.
- Bad: releases depend on two more build tools. Dependabot doesn't update them,
  because a new Zig can change which protections are on by default.
- Bad: the binary names the macOS SDK that Zig's library list came from, which
  is newer than the Xcode on the runner. macOS can turn on newer behaviour for
  such a binary.
