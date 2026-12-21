---
status: accepted
date: 2026-12-21
---

# Fetch the runtime source from a release asset

Supersedes the source archive consequence of
[ADR 0076](0076-install-unridden-from-pinned-digests-into-one-managed-folder.md),
which fetched the runtime source from GitHub's generated tarball for a commit.
The rest of ADR 0076 stands.

## Context and problem statement

Unridden was renamed Sidepull and moved to
[OttoOps/sidepull](https://github.com/OttoOps/sidepull). After the move, GitHub
regenerated the v0.6.1 tarball under both the old and new codeload URLs.
The new bytes fail the pinned size and digest, so fresh installs and repairs
fail closed unless the original archive is already cached
([#1476](https://github.com/OttoOps/inspan/issues/1476)). A generated
tarball is not a stable artifact.

## Decision

Fetch the runtime source from the `sidepull-source-<version>.tar.gz` asset
of the pinned Sidepull release, the same place the worker bundles come from.
The asset holds the original archive, so the pinned size and SHA-256 stay
unchanged. Every Sidepull release that Inspan pins publishes its source as
such an asset.

## Consequences

Installs no longer depend on how GitHub generates tarballs. Runtimes already
installed from the same digest stay current, and the download cache, which is
keyed by digest, still serves them. An ignored test downloads the pinned
source through the installer and checks its digest.
