---
status: accepted
date: 2026-12-21
---

# Build a release on main before its tag

Extends [ADR 0017](0017-release-prs-from-release-plz.md),
[ADR 0026](0026-macos-runners-on-demand.md) and
[ADR 0099](0099-build-one-release-target-on-most-pull-requests.md).

## Context and problem statement

The twelve releases up to v0.129.0 took 11 to 15 minutes from tag to publish,
and the builds were 10 to 12 of those. Every build started without a cache:
GitHub keeps a cache saved on a tag to that tag, and nothing on `main` saved
one. Seven of the eight release pull requests up to v0.129.0 held exactly the
tree that was later tagged, so their archives could have been built before the
merge.

## Decision drivers

- A published archive is built from the tagged tree, by a workflow from `main`.
- A release still works when nothing was built ahead.
- A branch that someone can push to without review can't put anything into a
  release, including through a build cache.

## Considered options

1. Only warm the cache from `main`. The crate itself is most of the build, so
   a release would still wait for it.
2. Build on the release pull request or its branch. GitHub lets a branch
   restore caches that an earlier push to it saved, so a push that was later
   replaced could still change what the release build links.
3. Build the release commit in the `main` run that refreshes the release pull
   request, and publish those archives on the tag.

## Decision outcome

Chosen: option 3.

- **Build.** After release-plz refreshes its pull request, `release-plz.yml`
  looks for a `release-plz-*` branch that is one commit on top of this push
  and passes `is_release_bump.py`. It builds every target from that commit
  with `release-build.yml` and then uploads an artifact named after the
  commit's tree. The run belongs to `main`, so its caches are the ones tags
  and pull requests restore. A newer push cancels an older build of the same
  version.
- **Publish.** The tag run asks GitHub for the `release-plz.yml` run on `main`
  whose commit is the tag's parent, and uses its archives only if it holds the
  artifact named after the tagged tree and an archive for every target. It
  waits up to 25 minutes for a build that is still running.
- **Fall back.** With no such run, a failed or cancelled target, a missing or
  expired archive, an API outage or a search that runs out of time, the tag run
  builds everything itself from the same workflow file.

Signing, checksums, the install test, attestation and publishing stay in the
tag run. The attestation names the tag run, which vouches for archives it
matched to the tagged tree. The macOS binary was already changed after its
build, by signing.

### Consequences

- Good: a release whose build has finished only has to sign, test and publish.
- Good: a target that a pull request didn't build is built when it reaches
  `main`, before any tag.
- Bad: every push to `main` that refreshes the release pull request runs five
  builds, one of them on macOS. Archives are kept for seven days.
- Bad: a release merged right after another pull request waits for the build
  in progress, so it saves little time.
