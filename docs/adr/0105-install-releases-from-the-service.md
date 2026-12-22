---
status: accepted
date: 2026-12-22
---

# Let the service install releases by itself

## Context

Every update needs a click or a terminal, so a machine nobody looks at stays
on an old release. [#1509](https://github.com/OttoOps/inspan/issues/1509)
asks for an opt-in setting that installs new releases unattended. An update
restarts the service, which under systemd gives tool calls in flight 40
seconds to finish and on macOS and Windows ends them at once.
[ADR 0092](0092-refresh-release-offers-on-push.md) gives the release relay no
authority to choose a download or start an installation.

## Considered options

1. A timer outside the service that runs `inspan update`.
2. Install when the relay announces a release.
3. The service starts its own update after its own lookup, once no tool call
   is in flight.

A call can still start during the download. For those calls:

- a. Refuse new calls from the moment the update starts.
- b. Restart anyway and let the platform's stop timeout decide.
- c. Wait for them after the download, then refuse new calls and restart.

## Decision

Choose option 3 with c. ADR 0092 stands, because a push still only triggers
the lookup, and only a lookup against the configured release source can lead
to an install. The setting is `autoUpdate`. It is off by default and needs
`updateCheck`.

The service waits without a limit until no call is in flight, then starts the
same detached update as **Update now**, marked as automatic in the progress
record and the log. The updater looks up the latest release again, downloads
and verifies it, and asks the service over loopback (`POST /update/ready`)
before it replaces the binary. The service answers `wait` while calls run,
`cancel` when the setting was turned off, and otherwise `go`. It stops
admitting calls in the same step as it answers `go`, so none can start
between the answer and the restart. It admits calls again if the update ends
without a restart.

An automatic update installs nothing unless `gh attestation verify` confirms
the release's build provenance. The checksums come from the same place as the
archive, so on their own they don't stop someone who can change a published
release, and nobody is there to notice. **Update now** keeps skipping the check
when `gh` can't run it. The service looks for a usable `gh` before it starts an
update and every five minutes while there is none, and the updater looks again
before the download. Whenever `gh` can't run the check, the release stays an
offer and keeps its attempt. A check that runs and fails uses it.

Each release gets one automatic attempt. The service writes the version to
`auto-update.json` before it launches the updater, so an attempt that dies
before it reports anything still counts. When the updater finds a newer
release than the service saw, it moves the record to that version before the
download. A rollback marks the release that failed even when a person started
the update, and a manual downgrade marks the release it leaves. A cancelled
update removes its mark. When the service can't read the file, it installs
nothing automatically and the board says why. The file belongs to one state
directory, so a terminal update marks a release for the service only when it
uses the same one.

## Consequences

An unattended update interrupts no tool call on any platform. New calls get
the usual retry message between `go` and the restart, where option a would
refuse them for the whole download too. The updater replaces the binary and
syncs the workflow skills in that time, which takes seconds, or a minute or
more when the sync is slow.

A service that always has a call in flight never updates by itself. The board
shows that it is waiting, and **Update now** skips the wait.

A network failure uses up a release's one attempt, the same as a bad release
does, because the updater can't always tell the two apart. That machine stays
on its old release until someone updates it or the next release comes out.

Automatic updates don't work on a machine without `gh` 2.49 or later, signed in
with `gh auth login` or through the GitHub App. The board says so, and
**Update now** still works there.

Turning the setting off has no effect once the updater is replacing the
binary.

A reverse proxy in front of the board has one more loopback-only path to
refuse, `/update/ready`. The service itself also refuses proxied requests to
it.
