---
status: accepted
date: 2026-11-30
---

# Split the config into a service file and a workflow file

## Context and problem statement

Epic #434 renames t3-codemode to Inspan. Today its settings live in four
places:

- `~/.config/t3-codemode/config.json`, the service config.
- `~/.config/t3-workflow/config.json`, the user's workflow slots.
- `.t3-workflow.json`, a repo's workflow slots.
- `~/.local/state/t3-codemode/`, the state (SQLite and logs). On Windows it is
  `%LOCALAPPDATA%\t3-codemode`.

Issue #436 moves all of them under one `inspan` directory. We had to decide
whether that directory holds one config file or two, and which keys go in
each.

## Decision drivers

- Agents write workflow slots through the setup skill and `slots set`.
  Agents must not write service config, which can add a command for the host
  to run or loosen `deny` ([ADR 0010](0010-keep-config-edits-local.md)).
- A repo file overlays the user's workflow config, and both should go
  through one schema and one validator.
- Some keys only take effect on restart
  ([ADR 0009](0009-reload-config-in-place.md)). Whoever edits a file should
  know whether a save needs a restart.
- A bad workflow edit must not stop the service from starting.
- Existing installs keep working through the move.

## Considered options

- One file holding service and workflow keys
- Two files: a service `config.json` and a workflow `workflow.json`

## Decision outcome

Chosen option: two files in one directory.

| File | Holds | Who writes it |
|---|---|---|
| `~/.config/inspan/config.json` | `upstreams`, `deny`, `board` (with `board.remote`), `trackers`, limits, and `harness` ([ADR 0023](0023-harness-interface.md)) | the person, through `t3cm config`, the board's Settings, or an editor |
| `~/.config/inspan/workflow.json` | review, passes, credentials, delivery, models, profiles, routes, flow | agents and the person, through `slots set`, the setup skill or the board |
| `.inspan.json` in a repo | the `workflow.json` keys for that repo | agents and the person, in the repo |
| `~/.local/state/inspan/` | `store.db` and the release check cache | the service |

On macOS the config and the state share
`~/Library/Application Support/inspan/`. On Windows they share
`%LOCALAPPDATA%\inspan\`.

- **The repo overlay.** `.inspan.json` uses the `workflow.json` schema, and
  one validator (`validate_slots`) checks both files.
- **Restart-only keys.** `maxConcurrentRuns`, `upstreams`, `board.remote` and
  `harness` are all service keys, so a save to `workflow.json` never needs a
  restart.
- **One home per key.** No key belongs to both files. The legacy `board.*`
  ticket-model keys move to `models.ticket` in `workflow.json`.
- **Legacy paths.** For one release, each file falls back to its legacy
  path. When the new file exists, it wins, and the two are never merged. An
  install that has only the legacy files reads and edits them where they
  are. On first start, the service renames the legacy state directory to the
  new one when the new one is empty or absent, and neither the config file the
  service reads nor a `${file:}` reference in it points inside the legacy one.
  On macOS and Windows the legacy config shares that
  directory, so those installs keep the legacy state until `migrate` moves the
  config. While the new directory holds no `store.db` and the legacy one does,
  the service keeps using the legacy store.

Issue #436 lands this in three steps. The first moves the service config and
the state. The second moves the workflow config. The third adds `migrate`,
which copies legacy files to the new paths, and `doctor` checks that name
each file still at a legacy path.

### Consequences

- Good, because what an agent may write and what it may not are separate
  files.
- Good, because a malformed `workflow.json` leaves the service config valid,
  and the service still starts.
- Good, because the user file and the repo file cannot drift apart in
  schema.
- Bad, because a person has to know which file a key lives in, and the
  board's Settings and Models controls save to different files.
- Bad, because during the fallback release a new file shadows its legacy
  file completely. A key set only in the legacy file stops applying once the
  new file exists, until `migrate` or a hand copy carries it over.

Reversing this means merging `workflow.json` into `config.json` and writing a
reader for both layouts.

## Pros and cons of the options

### One file holding service and workflow keys

- Good, because there is a single file to find and back up.
- Bad, because every agent that writes slots can write `upstreams` and
  `deny` in the same file.
- Bad, because one bad slot edit fails config load and stops the service.

### Two files: a service `config.json` and a workflow `workflow.json`

- Good, because the trust line in ADR 0010 follows the file line.
- Good, because the repo overlay and the user file share a schema.
- Bad, because the board's Settings and Models save to different files.
