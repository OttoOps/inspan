---
status: accepted
date: 2026-12-23
---

# Accept a changed Sidepull prompt by its exact profile

Extends [ADR 0111](0111-check-a-sidepull-candidate-against-the-linked-server.md),
whose Glimmer prompt check had no way to pass a release that a person has
reviewed.

## Context

Sidepull turns Inspan's questions into the prompt a model reads. A change to
that compiler can move a score across the confidence and margin limits Inspan
acts on, with no change in Inspan. `sidepull.yml` holds every release whose
compiler differs from the pinned one and proposes only the newest. Every
release since 0.10.0 differs, so the linked pin can't move
([#1558](https://github.com/OttoOps/inspan/issues/1558)).

Reviewing a release means running it on real weights and hardware, which
GitHub's runners can't do. The result has to reach the scan some other way,
and the scan's proposal ends in a release of Inspan.

## Considered options

1. Drop the compiler check and rely on Sidepull's own comparison of releases.
2. Record an accepted version.
3. Record an accepted compiler digest, and pass any release that has it.
4. Record one exact release and compiler, with the evidence for it.

## Decision

Choose option 4.

- `.github/scripts/sidepull_accepted.json` holds `null` or one profile: the
  version, the commit, the digest of its `SHA256SUMS`, the SHA-256 of
  `rust/src/compiler.rs`, and the path of a page under `docs/` with the
  evidence.
- The scan passes a changed compiler only when all four values match. It holds
  any other release with a changed compiler, and holds them all when the record
  is missing, malformed or names evidence that isn't there.
- The record is read from the checkout of `main` and no job writes it. A
  proposal, an artifact or a Sidepull release can't supply it. Changing it
  takes a code owner's review.
- The job that opens the proposal checks the tag, the compiler and the record
  again instead of trusting the artifact of the job before it.
- Acceptance lifts this one hold. Provenance, asset and worker identity checks
  still apply.
- A decision check supplies the evidence. It asks a release held-out examples
  through Inspan's own prompts, worker and limits, keeps every score, and fails
  when a decision gets worse than on the pinned release. CI runs it with a fake
  worker. A person runs it on real weights, as
  [Compare a Sidepull release](../src/unridden-checks.md#compare-a-sidepull-release)
  describes.

Option 1 leaves Inspan's prompts and limits unchecked, since Sidepull doesn't
know them. Option 2 would pass a tag that moved or an asset that was replaced.
Option 3 would pass a later release whose calibration or native code nobody
reviewed.

## Consequences

- Each accepted release needs its own review. A Sidepull release published
  after an acceptance is held until someone accepts it, and the scan doesn't
  fall back to the accepted one.
- The check fails only on a changed decision. A score can move toward a limit
  and still pass, so the report lists the examples close to a limit and the
  largest move for the reviewer to weigh.
- The examples are few and written by hand. They catch a changed decision on
  common requests and don't measure accuracy.
- Changing an example, a prompt or a limit makes old records unusable. Both
  releases then need new ones.
