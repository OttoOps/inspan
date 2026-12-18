---
status: "superseded by ADR 0082 for the install-time memory check on Linux, which a model with shards now has; the rest stands"
date: 2026-12-18
---

# Run Unridden on Apple Silicon Macs with the Metal worker

## Context

[ADR 0076](0076-install-unridden-from-pinned-digests-into-one-managed-folder.md)
pins Unridden 0.4.0 and refuses every Mac, because Unridden published no macOS
worker bundle. [ADR 0077](0077-supervise-one-unridden-worker-over-a-private-unix-socket.md)
supervises the worker with Linux tools: a pidfd or `/proc` to see it exit
without reaping it, `/proc` to drain its process group, `PR_SET_PDEATHSIG`,
cgroup memory limits, and `nvidia-smi` for the device. The machines
[#1279](https://github.com/OttoOps/inspan/issues/1279) is for are Apple
Silicon MacBook Pros, so Local has to work there.

Unridden 0.5.0 publishes `unridden-worker-0.5.0-macos-arm64-metal.tar.gz`
(its ADR 0013): the v1 worker built against llama.cpp's Metal backend, with
`@loader_path` run paths, for macOS 14 or newer. Its decision API and worker
command line are the same as at the commit ADR 0076 pinned; the API now
exports `DYLD_LIBRARY_PATH` on macOS itself. Without `--gpu` the Metal bundle
runs the model on the CPU. Unridden measured both models on an M4 Pro with
48 GB of memory (its `docs/results/macos-arm64-metal.md`): with `--gpu` at
the default 2048-token context, E4B raised wired memory by about 4.5 GB and
26B-A4B by about 18.2 GB, and it advises leaving about 6 GiB free for E4B and
18 GiB for 26B-A4B. The first start on a Mac took about 14 seconds longer
than later ones while Metal compiled its kernels. Measurements on smaller
Macs don't exist.

## Considered options

1. Pin Unridden 0.5.0 on every platform, add the Metal bundle and the arm64
   `uv`, and give the installer and the supervisor macOS paths of their own.
2. Pin 0.5.0 for the Mac only and keep Linux on 0.4.0.
3. Keep refusing Macs until Unridden measures a range of them.

## Decision

Chosen option 1.

- **One release everywhere.** The source archive at `ecfe1a4` (the `v0.5.0`
  tag), the three Linux bundles and the Metal bundle all come from v0.5.0,
  each by URL, size and sha256 from the release's `SHA256SUMS`, checked
  against the files themselves. `uv` stays 0.13.13 and adds its
  `aarch64-apple-darwin` build. The GGUF pins don't change. An Intel Mac, and
  an x86-64 inspan under Rosetta, which reports the same, is refused with a
  message to install the `aarch64-apple-darwin` inspan; any other platform
  without a bundle is refused as before.
- **A Mac probe.** On macOS inspan runs neither `getconf`, `ldconfig` nor
  `nvidia-smi`. It reads the macOS version from `kern.osproductversion` and
  refuses one older than 14.0, reads physical memory from `hw.memsize`, and
  reads free space with `statfs`, whose 64-bit counts `statvfs` truncates.
  The flavor is `metal`. The `uv` and worker steps are the same as on Linux.
- **A memory check from the measured needs.** Each model carries the memory
  Unridden advises leaving free on a Mac, 6 GiB and 18 GiB. Inspan installs
  a model only on a Mac whose physical memory covers that plus 8 GiB for
  macOS and the user's apps, so E4B needs 14 GiB and 26B-A4B 26 GiB. A Mac
  short of memory is refused before anything downloads, with a message that
  names the model that fits, and Settings disables that card: a 24 GB Mac
  gets E4B. The check uses total memory, not memory free at the moment, so
  its answer doesn't change with the apps open. Linux keeps ADR 0077's
  cgroup check for the CPU worker and no install-time memory check.
- **The worker on Metal.** The `metal` worker starts with `--gpu` and no
  CUDA variables. `decisions.unridden.device` takes `auto` (the Apple GPU)
  or `cpu` there; an `nvidia-smi` index or GPU UUID is refused at start with
  a message to use one of those. Metal's first-start compile falls in the
  startup budget (`startupTimeoutSecs`, 600 seconds by default) and the
  synthetic warm-up check, never in a question's deadline, as every load
  already does.
- **Exit without reaping on macOS.** A kqueue watching the child for
  `EVFILT_PROC`/`NOTE_EXIT` turns readable when it exits and leaves it
  unreaped, as a pidfd does on Linux. Inspan also reads the child's state
  with `proc_pidinfo` once a second, so a child that exited while the watch
  was being set can't leave a stop waiting, and polls it more often where no
  kqueue can be set. The rest of the group is listed with
  `proc_listpgrppids`, and a stop drains it as on Linux before reaping the
  leader, so the group id still can't name anyone else's process. The worker
  lock and lease work as before.
- **Socket paths.** A socket path stays within 100 bytes, under macOS's
  104-byte `sun_path` and Linux's 108. When the state folder's path is too
  long, inspan now tries `/tmp` after the temporary folder, because a Mac's
  temporary folder under `/private/var/folders` is often too long itself.
  The trust checks on that folder are unchanged.

Option 2 would keep two Unridden versions, two source archives and two
`uv.lock` files in the pins for no gain: 0.5.0 changes nothing in the API or
the worker that Linux uses. Option 3 leaves the fleet #1279 is for without
Local, when the measurement that exists already sizes the models.

## Consequences

This supersedes ADR 0076 for the pinned Unridden version, the platforms it
installs on and the probe that refuses the rest, and ADR 0077 for how the
worker's exit and group are watched off Linux, the `device` values, and
where a too-long socket path goes. The rest of both stands.

macOS has no `PR_SET_PDEATHSIG`, so a worker whose inspan was killed keeps
running and holding the folder lock until it exits, and the next inspan
starts no worker until then; the docs say how to stop it. A clean shutdown
stops it as on Linux. The memory figures are one machine's, and the 8 GiB
reserve is a margin, not a measurement: a Mac that passes the check can
still swap with large apps open, and a Mac smaller than any measured one may
run a model the check refuses. Tests use the fake worker and a fake
platform, so the macOS CI job checks the kqueue, `proc_pidinfo` and socket
code on a real Mac, and no test loads a model or uses Metal. A clean install
on real hardware is a separate check.
