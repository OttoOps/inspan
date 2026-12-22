---
status: proposed
date: 2026-12-22
---

# Pair Sidepull with Inspan and delegate Drawbar changes to Drawbar

## Context

Inspan links a Sidepull client and pins the local worker. A compatible wire
format alone says little about prompt preparation, calibration or model
support. Updating only Inspan has also left an installed worker unusable
until a second install. Inspan 0.116.0 to 0.117.0 reproduces this with the
same Gemma weights.

Drawbar owns user-wide Git and build routing. A machine can have either
program installed independently. Someone who can open a board on loopback
has no implied authority over the user's other tools.

## Considered options

1. Install each repository's newest release independently.
2. Manage all three installations with a new supervisor.
3. Display releases together, ship the Sidepull client and worker pins as
   part of Inspan, and give Drawbar control of its own changes.

## Decision

Choose option 3. Reuse the settings access checks and the service release
watcher from [ADR 0105](0105-install-releases-from-the-service.md). Keep
discovery, installation and health separate. Remember the last successful
check per project and expose a failed check even when a version is cached.

Propose Sidepull changes through normal review. Stage the worker selected
by the verified target host beside the existing runtime before changing
the service. Retain the old pair until a local decision succeeds. A stopped
worker stays stopped. Skip staging on machines without a local installation.

Ask a verified Drawbar executable to describe its plan. Require confirmation
on the host of the exact plan before installation. Store permission for
automatic updates separately from Inspan's own setting. Use only the
installation Drawbar recognizes, preserve existing links and routing, and
refuse unattended changes if verification or a structured outcome is
unavailable.

## Consequences

The first host with staging must retain the existing pins. Older updaters
cannot prepare a new worker. A newer published Sidepull release may wait for
compatibility review, and older Drawbar versions can remain visible without
becoming managed. Recovery needs the previous host and worker on disk and
must work without the other program's shims.
