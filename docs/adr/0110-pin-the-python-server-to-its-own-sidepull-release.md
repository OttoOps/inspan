---
status: accepted
date: 2026-12-22
---

# Pin the Python server to its own Sidepull release

Supersedes the shared pins in the "Legacy path and pins" decision of
[ADR 0102](0102-install-and-start-the-linked-worker-without-python.md), and its
consequence that a virtual environment install stays ready on both paths, once
the linked release moves. The rest of ADR 0102 stands.

## Context

One pin set served both Sidepull servers. `src/sidepull_release.json` named
the linked crate's release, its workers and the source archive, and
`src/unridden_pins.rs` added `uv` and the Python version.

Sidepull [retired its Python application](https://github.com/OttoOps/sidepull/blob/v0.10.3/docs/adr/0021-retire-application-python.md)
after 0.9.0. A later release has no `uv.lock` and no Python API. Moving the
shared pin would leave `decisions.unridden.server: "python"` and builds
without the linked provider with nothing to install
([#1557](https://github.com/OttoOps/inspan/issues/1557)).

## Considered options

1. Hold the linked server at the last release that has a Python server.
2. Move Python installs to Sidepull's own Rust server binary.
3. Give each server its own pins, and freeze the Python server's.

## Decision

Choose option 3.

- `src/sidepull_release.json` pins the linked server and moves with the crate.
  `src/sidepull_python.json` pins the Python server's source, `uv`, workers
  and worker manifests at Sidepull 0.6.1. They are separate files because the
  update script rewrites the first one whole.
- Install, repair, staging, worker verification and rollback take their pins
  from the selected server. The type that holds the linked pins has no source,
  `uv` or Python version, so no linked path can ask for one.
- A runtime serves a server only when it was built from that server's release,
  so one with a Python environment still serves both servers while the two
  releases are the same.
- Inspan refuses a machine that a server has no worker or `uv` pin for before
  it downloads anything. When the other server runs there, the refusal names
  the setting that selects it. A pinned file that can't be fetched fails the
  install before it replaces the old runtime.
- Inspan still keeps one runtime. After a change of server, **Repair runtime**
  or the next Inspan update builds the new one and keeps the models.

Option 1 would hold back every linked update for as long as the Python server
stays. Option 2 changes what existing Python installs run, and no migration to
it has been tested.

## Consequences

- A linked release can ship no Python files. Fresh installs and repairs on the
  linked server need only its worker bundle and the model weights.
- An Inspan update that moves only the linked release leaves a Python install
  as it is and downloads nothing for it, unless its worker's files changed or
  the machine now picks another worker, such as CUDA 13 after a driver upgrade.
- The Python server gets no newer Sidepull workers, GPU support or fixes.
  Components & updates says so when a newer release exists.
- `install.json` keeps its format. An older Inspan release still reads it and
  offers **Repair runtime** when its own pins differ.
- The ignored checksum and download tests now cover two sets. The frozen one
  needs them only when someone edits it.
- Removing the Python server later removes its pin file too.
