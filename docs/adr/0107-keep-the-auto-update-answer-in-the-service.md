---
status: accepted
date: 2026-12-22
---

# Keep the answer to the automatic updates offer in the service

## Context

`autoUpdate` ([ADR 0105](0105-install-releases-from-the-service.md)) is off by
default and sits in the Runtime settings, so many users never find it.
[#1526](https://github.com/OttoOps/inspan/issues/1526) asks the board to offer
it once and never again after an answer. People open the same board from
several browsers. Whether an install can update itself takes calls to the
service manager and `gh` to find out.

## Considered options

1. Keep the answer in each browser's `localStorage`, as the board does for a
   hidden release.
2. Keep the answer in the service's store and tell the board when to show the
   offer.
3. Add a config key for the answer.

## Decision

Choose option 2. The service writes the first answer to the `meta` table and
never changes it. `/api/state` carries the offer only while it stands, and
`POST /api/update/offer/dismiss` sits behind the same guard as the settings
routes.

Seeing `autoUpdate` on counts as an answer, however it was turned on. The
service records it when it starts and whenever it publishes or saves a
config. **Enable auto-updates** is therefore an ordinary settings save, and a
save that fails leaves no answer.

A background task checks whether the install can update itself, every five
minutes until there is an answer. Reading the state uses its last result.

## Consequences

One answer holds for every browser, restart and release. Someone who deletes
the state directory sees the offer again.

A user who turned `autoUpdate` on and off again before this release sees the
offer once, because the service kept no record of it.

Anyone who may change settings answers for everyone who uses the board.
