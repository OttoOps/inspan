---
status: accepted
date: 2026-12-23
---

# Prepare Local in the service after a skipped update

Extends [ADR 0109](0109-pair-sidepull-and-delegate-drawbar.md) to hosts whose
updater can't stage a worker, and changes one consequence of
[ADR 0110](0110-pin-the-python-server-to-its-own-sidepull-release.md): a
Python runtime that the `linked` server can no longer use is also replaced
when the service starts. The rest of both ADRs stands.

## Context

The updater that runs is the old release's. Before v1.10.0 it replaces the
binary, restarts the service and stages nothing. `deploy/install.sh` and a
manual copy do the same. The runtime Local has then belongs to another Sidepull
release, the new host refuses it, and Local stays unavailable until someone
chooses **Repair runtime**
([#1558](https://github.com/OttoOps/inspan/issues/1558)).

No later release can change those updaters. They poll the new service for 45
seconds, delete `inspan.old` once it answers, and can still roll back until
then. They record neither a handoff nor whether Local ran.

## Considered options

1. Keep the Sidepull pin until every host has passed v1.10.0.
2. Run the old runtime under the new host until someone repairs it.
3. Prepare the runtime before the new service answers.
4. Prepare it in the background after the service starts, with the staging and
   the health check of ADR 0109.

## Decision

Choose option 4.

- The service does this at start when the active model's files are in place and
  only the runtime comes from another release. It downloads nothing on a host
  without Local, without an active model or whose runtime still matches. The
  `python` server keeps its frozen pins. A runtime without Python under the
  `python` server is a settings change and still needs **Repair runtime**.
- The service answers first. Nothing in `install.json` changes while an update
  holds `update.lock`, so an old updater can roll back to a Local that works.
  An update that starts during the preparation goes first, and the download
  resumes later.
- The staged runtime becomes a pair with `skipped: true`. The record switches
  only with the folder lock, the update lock and the worker lease held. The old
  runtime stays until the new worker answers a decision.
- A failed check restores the record and keeps the old runtime. It never stops
  the service or replaces the host. Inspan checks again on a requested start or
  the next service start. A failed preparation also retries by itself, after
  one minute at first and at most an hour.
- Whether Local ran is read from the last launch folder, the only trace the old
  service leaves. Local ran if that worker launched before this executable was
  put in place and ended after it, or if its socket is still there. Otherwise
  Local is stopped, and its first requested start checks the worker.

Option 1 can't be checked and blocks every Sidepull release. Option 2 breaks
the match between client, prompts and calibration that ADR 0109 requires.
Option 3 makes the old updater time out on a slow download and roll back.

## Consequences

- Local is unavailable while the runtime downloads. Settings shows the job, and
  **Cancel** stops it until the next start.
- A rollback restores Local's record and old runtime. It can't restore the
  previous Inspan, because the old updater has deleted that binary or left no
  record of its digest. The old runtime runs only on a release that pins it.
- A release that drops or changes the active model's weights still needs a new
  install. The service doesn't fetch models by itself.
- The launch folder can mislead. Someone who copies the binary, stops Local and
  restarts the service later sees Local start again. When the folder is gone,
  Local counts as stopped and waits for a start.
- After a change from `python` to a newer `linked` release, a service restart
  prepares the linked runtime without **Repair runtime**. The record can't tell
  that case from a skipped update.
- While the check is pending, Inspan's updater refuses to install another
  release, as ADR 0109 has it. A release installed by hand drops the pair, and
  its own service prepares Local again if the pins differ.
- Hosts from v1.10.0 on ignore `skipped` and drop the pair as another release's.
