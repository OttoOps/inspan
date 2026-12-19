---
status: accepted
date: 2026-12-18
---

# Select an Unridden quant by the worker's hardware

## Context

[#1360](https://github.com/OttoOps/inspan/issues/1360) adds Muse Glimmer 1.5
30B as a local board-decision model. Unsloth publishes it in two quants worth
pinning. NVFP4 is 16.4 GB and runs only on Blackwell NVIDIA GPUs, compute
capability 10.0 or newer, through the CUDA worker's NVFP4 kernels.
UD-Q4_K_XL is 15.7 GB and runs on any device: an older NVIDIA GPU, the CPU,
or the Apple GPU through Metal. On Unridden's suites NVFP4 is the more
accurate and faster of the two, so a Blackwell machine should get it.

[ADR 0076](0076-install-unridden-from-pinned-digests-into-one-managed-folder.md)
and [ADR 0082](0082-install-an-unridden-model-as-several-pinned-files.md) pin
one set of files per model. A machine that downloaded NVFP4 without a
Blackwell GPU would spend 16 GB of disk and bandwidth, then fail when the
worker started.

## Considered options

1. Pin each quant as a model of its own, such as `glimmer-nvfp4` and
   `glimmer-ud-q4-k-xl`, and leave the choice to the user.
2. Give a model several quants, each with its own files and the hardware it
   needs. Inspan picks one for the worker's device, the user can pick another
   that device runs, and inspan refuses one it can't run.
3. Download both quants and let the worker choose when it starts.

## Decision

Chosen option 2.

- **A catalog of quants.** A model in `src/unridden_pins.rs` lists its
  quants in the order inspan prefers them. Each quant has an id, such as
  `nvfp4` or `ud-q4-k-xl`, its own primary GGUF and shards, the memory
  Unridden measured on Apple Silicon where it runs there, and a
  `HardwareRequirement`: `Any`, `CudaCompute { major, minor }` or `Metal`.
  Every quant of a model answers as the model's API id. Each Gemma model
  has one quant, `ud-q4-k-xl`.
- **The capabilities come from the worker's device.** Inspan
  works out `HardwareCapabilities` from the worker flavor it would install
  and `decisions.unridden.device`, picking the device the way a worker launch
  picks it. With the CUDA worker, it takes the compute capability of the GPU
  that setting names, or of the first GPU `nvidia-smi` lists for `auto`, but
  only when the worker was built for that GPU. With
  the Metal worker and `auto`, it takes the Apple GPU. Everything else
  counts as the CPU, including `device: "cpu"`, a compute capability inspan
  can't read, and a GPU `nvidia-smi` doesn't list.
- **Auto-selection is the first quant the device runs.** Glimmer lists NVFP4
  first, so a Linux CUDA worker on compute capability 10.0 or newer picks
  NVFP4, and every other machine picks UD-Q4_K_XL. The same probe always
  picks the same quant.
- **An install keeps what works.** `POST /api/settings/unridden/install`
  takes an optional `quant`. Without one, inspan keeps the quant the record
  names when the device still runs it, even when its files need repair, so a
  manual pick stays through a plain install or repair, and otherwise it
  auto-selects. It makes that choice under the install lock, from the record
  as it is then. A named quant overrides the
  selection. Inspan answers 422 for a quant the device can't run, before
  anything downloads, and 404 for an unknown quant.
- **One quant per model at a time.** Installing another quant of an
  installed model fetches its files and then replaces the record entry. The
  old quant's files go once nothing else names them, under ADR 0082's rules
  for replacing a model's files.
- **The record names the quant, and old records still load.** A model's
  entry in `install.json` gains `quant`, written for every new install. An
  entry without it holds the quant whose primary GGUF digest it names, so
  every `install.json` written before this change loads as it did, and
  inspan leaves such an entry as it is until that model is installed again.
- **Refused at every step.** Inspan checks the quant against the
  capabilities before a download, again before the new files replace the
  installed quant, when it makes a model active, and when it starts the
  worker. The second check runs after the new files are moved into place and
  before the record changes, so it catches a device change during the
  download. The install then puts the files back and fails, and the installed
  quant and the downloaded files stay. The new record goes into place only
  while `decisions.unridden.device` still reads the device that check judged,
  with the live config held across the rename, so a reload can't publish
  another device between the check and the rename. An install never makes a
  model active whose quant the device can't run. The activation and start
  checks use the device of the installed worker, so a
  model installed as NVFP4 isn't made active or started when
  `decisions.unridden.device` later says `cpu`, names an older GPU, or the
  installed runtime is the CPU build. The worker reports why as
  `unavailable`.
- **Settings shows the choice.** A model with more than one quant gets a
  quant picker. It marks the quant inspan recommends here, the installed
  one, and any this machine can't take, with the reason. It starts on the
  installed quant, else on the quant a plain install would take. Each card's
  size, disk space, downloads and memory follow the picked quant.

Option 1 would show every machine the same two cards with no sign of which
one it can run, and inspan would still need a hardware check to stop the
wrong download. Option 3 doubles every download,
for a file most machines can never run.

## Consequences

`Manifest::pinned()` keeps Unridden 0.5.0's Gemma models. Glimmer's two
pins live in `Model::muse_glimmer_1_5_30b()`, verified against Unsloth's
repository at one revision. The second PR of #1360 adds Glimmer to the
pinned manifest once an Unridden release runs it.

The CUDA workers are built for compute capability 8.0, 8.6, 8.9, 9.0 and
12.0. An RTX 50-series GPU, at 12.0, picks NVFP4. A data-centre Blackwell
GPU at 10.0 gets the CPU worker and UD-Q4_K_XL until a worker release adds
that architecture.

The weights digest in usage records and decision cache keys is the quant's
primary digest, so an answer cached under one quant is never reused for
another. Each model in the Settings payload gains `quant`, `recommended`
and `quants`, and the install job gains `quant`.
