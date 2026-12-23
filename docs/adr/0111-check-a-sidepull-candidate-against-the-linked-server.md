---
status: accepted
date: 2026-12-23
---

# Check a Sidepull candidate against the linked server

Supersedes the consequence of
[ADR 0096](0096-fetch-the-runtime-source-from-a-release-asset.md) that every
Sidepull release Inspan pins publishes its source as an asset. That now holds
only for the Python server's release. Extends
[ADR 0110](0110-pin-the-python-server-to-its-own-sidepull-release.md).

## Context

`sidepull.yml` compares new Sidepull releases with the linked pin. It blocked
any release without a source archive, `pyproject.toml`, `uv.lock` or the Python
API. Only the Python server uses those, and ADR 0110 froze that server at
0.6.1. Every release it evaluated after 0.9.0 was blocked for files the linked
server never reads, and no workflow checked the frozen files
([#1557](https://github.com/OttoOps/inspan/issues/1557)).

The 0.6.1 source archive can't pass the check a worker passes. That release's
`SHA256SUMS` doesn't list it, and GitHub holds no attestation for it.

## Considered options

1. Keep the source archive as a requirement for the linked pin.
2. Drop every check of the Python files, since they no longer change.
3. Check each server's pins for what that server uses.

## Decision

Choose option 3.

- A candidate needs its `SHA256SUMS` and the four worker bundles. The digest,
  provenance, worker identity and Glimmer prompt checks stay as they were.
  `src/sidepull_release.json` no longer has a `source`.
- A separate job checks `src/sidepull_python.json` against its own release. Its
  workers get the same full check as a candidate's. The one difference is the
  repository their attestations must name. It is `OttoOps/unridden` for 0.6.1,
  which was built before the repository was renamed.
- The Python source archive is checked against its pinned size and digest, the
  digest GitHub reports for the asset, and the files the Python server needs.
- That job also runs on a pull request that changes the Python pins, the
  Sidepull scripts or the workflow.

Option 1 would hold back a linked update for a file no linked install fetches.
Option 2 would leave a bad edit to the Python pins to fail on a user's machine.

## Consequences

- A release that ships no Python is held only when its assets are incomplete or
  its Glimmer prompt compiler changed.
- The Python source archive has no proof of which build made it. The pinned
  digest is what an install trusts, as before.
- A broken Python set fails the workflow and doesn't stop a proposal for the
  linked pin, which never touches that file.
- The full check downloads about 1.5 GB, so a scheduled run repeats it only
  when its inputs change.
