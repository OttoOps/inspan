---
status: proposed
date: 2026-12-23
---

# Give Local a recognizable process name and a small CPU default

## Context

The linked provider and Python server run the executable listed in a
verified Sidepull bundle. The 0.6.1 bundle calls it `unridden-worker`.
The process list still shows that name even when Settings says Sidepull.
An unspecified thread count also let either server take its own default.
The linked path used eight CPU threads.

## Decision

Pass two CPU inference threads by default on both paths. An explicit
`decisions.unridden.threads` value takes precedence. Include the effective
thread count in the prepared activity cache key.

Call the linked server `inspan sidepull-worker` and accept its old spelling
for existing callers. Run the native worker as `sidepull-worker`. Keep
the verification and upgrade rules in [ADR 0109](0109-pair-sidepull-and-delegate-drawbar.md).

For older bundles, verify the original manifest and executable first.
Create a private hard link to the verified executable and give the server
a temporary manifest with only its executable path changed. A symlink
would resolve to the old filename before the server starts the worker.
The server still verifies the hashes of the executable and its libraries.
Bundles that already name the executable `sidepull-worker` run in place.

## Consequences

A launcher that filters the hidden command must accept the new spelling.
Legacy installs need a writable runtime folder that supports hard links.
The temporary files live in that folder and are removed when the worker
is dropped. A forced host exit can leave them behind until uninstall.

Keep existing model identifiers, prompt identities, API routes, settings
and stored records. The release verification workflow selects one worker
name for every platform in a release and checks each archive against it.
Changing the name does not move a pin or authorize an upgrade.
