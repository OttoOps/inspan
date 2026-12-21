---
status: accepted
date: 2026-12-21
---

# Stop publishing Intel Mac builds

## Context and problem statement

Each release built inspan for five other targets and for
`x86_64-apple-darwin`, cross-compiled on an Apple silicon runner. That build
was the slowest job in four of the six releases up to v0.129.0. In v0.129.0
it took 688 s and the next slowest build took 478 s, so every other platform
waited three and a half minutes for it. CI never ran the binary it produced,
because the job could only check its architecture.

## Considered options

1. Keep the build.
2. Publish the other platforms first and add the Intel archive later. A
   release would then change after `inspan update` had already read its
   `SHA256SUMS`.
3. Stop publishing it.

## Decision outcome

Chosen: option 3. macOS releases are Apple silicon only.

On an Intel Mac, `install.sh` stops before it downloads anything and points to
`--from-source`, which still works. `--target x86_64-apple-darwin` with an
older `--version` still installs a release that has the archive. Under Rosetta
the installer picks the Apple silicon build, as before.

### Consequences

- Good: a release waits for one macOS build and one notarization.
- Bad: an Intel Mac that already runs a release build can't update to a newer
  one. `inspan update` fails on the missing archive and leaves the installed
  binary in place. Its owner has to install from source.
