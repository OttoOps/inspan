---
status: accepted
date: 2026-12-21
---

# Install and start the linked Sidepull worker without Python

Supersedes the Python provisioning consequence of
[ADR 0076](0076-install-unridden-from-pinned-digests-into-one-managed-folder.md)
and the "pin the crate, Python source and native workers" consequence of
[ADR 0089](0089-ship-the-glimmer-worker-with-inspan.md) for linked builds. The
source pin stays for the legacy path. The rest of ADR 0076 and ADR 0089 stands.

## Context and problem statement

Sidepull ("Unridden" in code) is retiring its Python server
([OttoOps/sidepull#86](https://github.com/OttoOps/sidepull/issues/86)). Since
ADR 0089, default Unix builds of Inspan already link the `unridden` Rust crate
and expose `inspan unridden-worker`. However, `inspan unridden-worker` only ran
when prepared activity applied to a Glimmer worker advertising
`rubric-prefix-v1`. Every other model ran `venv/bin/python -m unridden.api.cli
serve`, `spawn_worker` refused to start without `venv/bin/python`,
`runtime_ready` required `source/uv.lock`, `uv/uv` and `venv/bin/python`, and
every install or repair downloaded the source archive and `uv` and provisioned
CPython and Python packages.

## Decision

- **Effective start path (`decisions.unridden.server`).** Add
  `decisions.unridden.server`, accepting `"linked"` (default) or `"python"`,
  applying at the worker's next start. Every install, readiness, start and
  status decision follows this effective path rather than build features alone.
  Builds without the linked provider (Windows or `--no-default-features` on
  Unix) always resolve to `"python"` and log a warning when `"linked"` is
  configured explicitly.
- **Linked worker for all models.** On the `"linked"` path, Inspan starts every
  installed model through `inspan unridden-worker` (passing `--shard` when
  present) with the runtime's `worker` folder as its working directory and no
  `PYTHON*` environment variables. The child always serves
  `unridden::router(engine)` for Sidepull's v1 decision API. Only when
  `--prepared-activity` is passed (prepared activity opted in on a compatible
  Glimmer worker) does it require `rubric-prefix-v1` and the Glimmer model ID
  and mount the prepared activity route. Ask, variable and unprepared questions
  keep v1 semantics, and prepared activity keeps its route, scope fingerprint,
  render-day handling and stale-generation behavior unchanged.
- **Python-free installs and repairs.** On the `"linked"` path, install and
  repair fetch only the pinned native worker bundle and the model weights,
  skipping the source archive, `uv` and provisioning. Per-artifact pinned sizes
  and SHA-256 verification, the digest-keyed download cache, resume, and atomic
  staging with rollback on failure stay unchanged on both paths.
- **Runtime record and readiness.** `install.json` records which server path a
  runtime was built for (`server: "linked"` or `"python"`). A `"linked"`
  runtime records empty `source` and `uv` digests, so an older Inspan release
  still reads the record, sees an out-of-date runtime and offers **Repair
  runtime** instead of treating the record as damaged. A record with no
  `server` field comes from an older release. With both digests empty it is a
  linked runtime that release rewrote, so it still reads as `"linked"`.
  Otherwise it reads as `"python"`, so existing venv installs remain ready on
  both paths without reinstalling. Readiness on `"linked"` requires only current version/commit
  pins and `worker/build.json` plus `worker/build/unridden-worker`; readiness
  on `"python"` keeps today's full checks. Switching to `"python"` on a
  Python-free runtime reports it as not ready so **Repair runtime** adds the
  Python parts while keeping installed weights.
- **Status API and Settings.** `GET /api/settings/unridden` exposes the
  effective `server` (`"linked"` or `"python"`). Settings shows the note about
  downloading CPython and Python packages only when `buildsRuntime` is true and
  `server` is `"python"`.
- **Legacy path and pins.** The v0.6.1 Python serve path stays supported for
  non-linked builds and `decisions.unridden.server: "python"`. Existing pins,
  model IDs, provider IDs, config key prefixes and worker bundle layout do not
  change here.

## Consequences

- Linked Unix builds install, repair and start Sidepull with no Python, `uv`,
  CPython, source archive or venv, including with `PATH` empty of Python and
  `uv`. A linked repair needs no network when the verified worker bundle and
  model files are already in the download cache. A successful install deletes
  the archives it used. A repair on the `"python"` path reuses cached archives
  the same way, but `uv` can still download CPython and packages itself.
- Existing venv installs keep working across upgrades without reinstalling.
  Failed installs or repairs still leave the previous verified runtime intact.
- The source and `uv` pins remain in `src/unridden_pins.rs` to keep the legacy
  `"python"` path working until a future pin upgrade retires them.
- Installs keep trusting only the digests compiled into Inspan. A pin update
  also checks the worker pins against the release's `SHA256SUMS` with an
  ignored test, so no checksum file is fetched at runtime.
