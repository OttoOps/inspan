---
status: "superseded by ADR 0081 for watching the worker's exit and group off Linux, the device values, and where a too-long socket path goes; the rest stands"
date: 2026-12-17
---

# Supervise one Unridden worker over a private Unix socket

## Context

[ADR 0076](0076-install-unridden-from-pinned-digests-into-one-managed-folder.md)
installs Unridden's runtime and Gemma 4 weights into inspan's state folder,
but nothing runs them, so the `unridden` provider of
[ADR 0073](0073-pick-one-board-decision-provider-with-no-hosted-fallback.md)
answers `unavailable`. [#1279](https://github.com/OttoOps/inspan/issues/1279)
asks that board decisions run on the installed model with no separate service
to set up, work offline once installed, and never fall back to TypeSafe.

Unridden 0.4.0 serves its decision API with `python -m unridden.api.cli serve`.
The process loads one model, answers one request at a time and returns 429
while busy, and can bind a Unix socket (`--uds`) in place of a TCP port. Its
`--model-sha256` makes startup refuse any other weights file. Both GGUFs report
the same API model id, `local-gemma-unridden-v1`, so the id can't tell them
apart, while each answer's diagnostics carry the loaded file's sha256. Loading
the 26B model takes minutes and about 18 GiB of GPU memory, far longer than a
board feature can wait.

## Considered options

1. Inspan starts the worker as its own child process, on a Unix socket in a
   folder only the user can open, and stops only that child.
2. Inspan writes a systemd or launchd unit for the worker and drives it.
3. The user runs the worker and points inspan at its address.
4. Option 1 on a loopback TCP port.

## Decision

Chosen option 1.

- **One owned process.** Inspan starts the worker on demand: from Settings,
  or in the background when a board question finds it idle. The question that
  started it fails with `unavailable` at once, so loading never runs inside a
  decision's deadline. The child runs in a process group of its own. A stop
  sends that group SIGTERM, then SIGKILL after 10 seconds. On Linux a pidfd,
  or polling `/proc` where no pidfd opens, tells inspan when the child exits
  without reaping it, and inspan reaps it only once the rest of its group has
  exited, holding the worker lock until then, so the group id can't name
  anyone else's process and a stop returns only when a wrapper's children or
  Unridden's native backend are gone too. Inspan never looks for a worker by
  name, port or pid file, and on Linux the child is also sent SIGTERM when
  inspan dies, through `PR_SET_PDEATHSIG`. Each lifecycle step runs in a task
  of its own, so a dropped request can't leave the old worker running while
  another starts. A worker that exits on its own, fails its checks, or
  reports that its model backend stopped stays down until Settings starts it,
  so a broken install can't loop. A running worker holds a lock on the
  folder, and the worker process inherits it, so the lock lasts as long as
  the worker even if inspan dies. A second inspan service sharing the folder
  neither starts a worker nor removes files in use, and after shutdown
  nothing starts one.
- **Private transport.** The socket and the worker's log live in a new
  folder of mode 0700 under `unridden/run/`, or under the temporary folder
  when that path would be too long for a socket. Inspan keeps that folder and
  its parent open and removes files through them, so a path swapped for a
  link later can't redirect a removal. The socket is removed with the worker,
  and the folder at the next start. No port is opened.
- **Check before use.** Startup passes the pinned sha256 as
  `--model-sha256`. Before answering anything, inspan reads `/v1/models` and
  requires choice, score and noul primitives with generation off, keeps its
  question, option, score and request-size limits, and sends a synthetic
  question set with `?diagnostics=true` whose `model_sha256` must equal the
  pin. Every later answer is checked the same way, must answer exactly the
  questions asked with their own kinds, and a digest mismatch stops the
  worker.
- **Fail to the feature.** A request over the limits fails with
  `unsupported` before it is sent. A second request while one runs fails with
  `busy`, a slow one with `timeout` inside the feature's deadline, and an
  answer that arrives after a switch or restart with `stale`, by comparing
  the launch it was sent to, and its weights and runtime, with the current
  ones. One deadline, set when the decision starts, bounds the whole call.
  The worker checks the context length itself, since that needs the model's
  tokenizer. Nothing retries, and the
  local provider holds no TypeSafe config. Each answer is recorded under the
  `unridden` service with the weights digest and rubric version.
- **Generic launch.** `decisions.unridden.launcher` puts a wrapper in front
  of the command, so a machine that queues GPU work can route the worker
  through its own tool. Inspan carries no machine's GPU policy.
  `decisions.unridden.device` picks the GPU: `auto` takes the first GPU
  `nvidia-smi` lists, the one the install chose the flavor for, and inspan
  names the chosen GPU to CUDA by its UUID, because `nvidia-smi`'s index and
  CUDA's device number can differ. A GPU the installed worker wasn't built
  for is refused before launch.

Option 2 needs a different service manager per platform, writes outside
inspan's folder and outlives inspan's own removal of Unridden. Option 3 is
the separate setup #1279 rules out. Option 4 lets any local user's process
reach the worker.

## Consequences

Decisions run offline with no TypeSafe account once a model is installed. The
first question after inspan starts, and the one after an unload, is answered
by the feature's own rules while the model loads. The worker's GPU memory
stays held until an unload, a stop or inspan's shutdown. A machine with more
than one GPU runs on the first one unless `device` names another. The worker
keeps its own warnings in `worker.log` in its launch folder, which the next
start removes.
On Linux the worker shares inspan's service cgroup and its memory limit, so the
CPU worker needs the shipped unit's `MemoryHigh` and `MemoryMax` raised, and
inspan refuses a CPU start that can't fit. Tests run a fake worker binary that
speaks the same routes, so no test loads a model or touches a GPU.
