---
status: accepted
date: 2026-12-19
---

# Link Unridden from a pinned Git revision

Supersedes the build consequence of
[ADR 0087](0087-prepare-local-decision-rubrics-per-worker.md), which
exercised the linked build in a disposable copy until the Rust source was
available at a portable revision. The rest of ADR 0087 stands.

## Context and problem statement

ADR 0087 kept the Unridden Rust library out of every ordinary build. While
the library existed only in a local checkout, `tests/support/check-unridden.sh`
copied that checkout and the committed Inspan tree into a temporary folder
and added the dependency there. The library is now published at a fixed
commit, so a disposable copy is no longer needed to keep a developer path
out of the dependency graph.

## Decision

Declare `unridden` as an optional Unix dependency behind the `unridden`
feature. Pin it to an exact Git revision of the Unridden repository and
record it in `Cargo.lock`. The default build and the Windows graph do not
include it. `tests/support/check-unridden.sh` builds the committed tree with
`--locked --features unridden` and takes no checkout argument.

When Unridden publishes a release tag that ships the prepared worker
bundles, the pin moves to that tag.

## Consequences

Linking the library requires network access to fetch the pinned revision
once. A moved or rewritten revision fails the locked build rather than
silently changing the library. A different Unridden revision needs a
reviewed change to `Cargo.toml` and `Cargo.lock`.
