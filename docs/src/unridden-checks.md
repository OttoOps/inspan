# Local model install checks

The install checks ran while [Sidepull](https://github.com/OttoOps/sidepull) was
called Unridden, so they use the old name.

## Compare a Sidepull release

Sidepull turns Inspan's questions into the prompt the model reads. When a
release changes how, this check shows whether Inspan would still make the same
decisions. It asks two releases the same examples and compares what Inspan
would do with each answer.

It covers Ask intents and thread activity, with the questions, worker process
and limits Inspan ships. Activity runs both as an ordinary decision and, for a
model that supports it, as the prepared one. The examples are in
`tests/fixtures/decision-check.json`, which says where they come from. Each one
lists the decisions Inspan may act on, and whether it may leave the example
undecided. Don't change a prompt or a limit to make an example pass.

### Record both releases

A recording installs the Sidepull release this checkout pins into a folder of
its own and loads the real model, so it needs the model's disk space and
memory. Run it from a checkout of the pinned release, then from one with the
candidate's pin. Use the same model, quant and device for both.

```sh
INSPAN_DECISIONS_ROOT=/path/to/a/new/folder \
INSPAN_DECISIONS_MODEL=glimmer-1.5-30b INSPAN_DECISIONS_QUANT=ud-q4-k-xl \
INSPAN_DECISIONS_DEVICE=cpu INSPAN_DECISIONS_OUT=/path/to/0.6.1.json \
  cargo test --locked --test all -- --ignored --exact --nocapture \
  unridden_worker::linked::decisions::record_the_pinned_release
```

The folder must be new or left by an earlier recording. Reuse it for the second
release to keep the downloaded model. `INSPAN_DECISIONS_DEVICE` takes the same
values as [`decisions.unridden.device`](config.md#installing-sidepull). Set
`INSPAN_DECISIONS_THREADS`, 1 to 256, to use another CPU thread count than the
default of 2, and use the same count for both releases. Unset `TZ` first. The
worker doesn't get it, so the recorded date could be wrong.

Each record holds every example's decision, confidence, top probability, margin
and probabilities from two passes, with the release, date, model, weights and
device. Sidepull before 0.10.0 puts the local date in Glimmer's prompt, so the
same old release can score an example differently on another day. A recording
that runs past midnight fails.

### Compare them

```sh
INSPAN_DECISIONS_BASELINE=/path/to/0.6.1.json \
INSPAN_DECISIONS_CANDIDATE=/path/to/candidate.json \
  cargo test --locked --test all -- --ignored --exact --nocapture \
  unridden_worker::linked::decisions::compare_two_recorded_releases
```

The comparison fails when the candidate does either of these:

- It leaves an example undecided that it had to decide, or acts where Inspan
  mustn't, and the pinned release did better.
- It makes a wrong decision that the pinned release didn't.

It also refuses two records with different examples, questions, limits, models,
devices or thread counts. The report lists allowed changes, examples within 0.1
of a limit and the largest change in any probability. Read those too, since a
passing release can still have moved closer to a limit.

### Accept the release

A code owner accepts a reviewed release in
`.github/scripts/sidepull_accepted.json`. It holds `null` while nothing is
accepted.

| Field | Value |
| --- | --- |
| `version` | The release, such as `1.2.3` |
| `commit` | The full commit its tag names |
| `sums` | The SHA-256 of its `SHA256SUMS` file |
| `compiler` | The output of `git show v1.2.3:rust/src/compiler.rs \| sha256sum` in a Sidepull clone, without the file name |
| `evidence` | The path of the page with the review, such as `docs/src/unridden-checks.md` |

[Sidepull 0.11.1](https://github.com/OttoOps/inspan/blob/main/docs/evals/sidepull/0.11.1.md)
is held because it hasn't run on real weights.

The release scan passes that one release and holds every other one that changed
the prompt compiler. [ADR 0114](https://github.com/OttoOps/inspan/blob/main/docs/adr/0114-accept-a-changed-sidepull-prompt-by-its-exact-profile.md)
explains why.

## Glimmer and Unridden 0.6.1

On 2026-12-19, the Linux installer selected CUDA 13 and NVFP4 for Muse
Glimmer 1.5 30B on an RTX 5090. The test started with a clean install
directory and a preloaded download cache. It verified all 17,071,940,487
bytes, provisioned Python and activated the expected weights. The installed
worker manifest matched the published archive.

The CPU worker ran six prepared activity decisions on UD-Q4_K_XL. The
first call and the call after invalidation reused zero tokens. Each of
the other four reused 492. Repeated notes kept identical logits, prompt
hashes and answers across intervening notes and cache invalidation.

All four worker archives matched GitHub's published sizes, digests and
the release checksums. Each advertised `rubric-prefix-v1` and the same
llama.cpp v1.2.0 revision. A vocabulary-only check using the CUDA 13
libraries and NVFP4 model matched 2,189 reference cases with a 64 MiB
stack. A long input failed with the default 8 MiB stack on Linux.

These checks cover the CPU decision path, CUDA installation and tokenizer.
The sections below add the CUDA 12 installs and full inference on the
released Metal worker, which set Glimmer's Metal allowance to 16 GiB.

### Glimmer on the CUDA 12 worker

On 2026-12-20, two installs in empty scratch directories selected the
released `linux-x64-cuda12` worker on the same RTX 5090. Its driver,
620.73, qualifies for `cuda13`, so a wrapper made `nvidia-smi` report
driver 575.57.08 during the installs only. Each install started from
preloaded downloads, verified every byte, provisioned Python and activated
the expected weights.

| Install | Quant picked | Bytes verified | Start to installed |
| --- | --- | ---: | ---: |
| `auto` | NVFP4 | 17,227,783,183 | 190.0 s |
| `ud-q4-k-xl` named | UD-Q4_K_XL | 16,555,310,159 | 190.7 s |

Both installed `build.json` files list CUDA architectures `80;86;89;90;120`
and ship `libcublas.so.12`, `libcublasLt.so.12` and `libcudart.so.12`.

Glimmer inference on the CUDA 12 worker remains unmeasured, since the run
needs 24,000 MiB of free VRAM and the card never had that much free during
this check. [#1449](https://github.com/OttoOps/inspan/issues/1449) tracks the
run.

### Compute capability 10.0

Unridden 0.6.1, the latest release, builds its CUDA workers with
`CUDA_ARCHITECTURES` set to `80;86;89;90;120`, and both CUDA bundles record
that set in `build.json`. Inspan's `cuda_archs` matches it and leaves out
10.0. In `auto` mode, a compute 10.0 GPU such as a B200 therefore gets the
CPU worker, and Glimmer runs UD-Q4_K_XL on the CPU.
[OttoOps/sidepull#68](https://github.com/OttoOps/sidepull/issues/68) covers
10.0 builds, and [#1407](https://github.com/OttoOps/inspan/issues/1407)
tracks adding 10.0 to `cuda_archs` once a release ships them.

### Glimmer on the Metal worker

On 2026-12-20, an install into an empty scratch folder on the M4 Pro
MacBook Pro described under [macOS machine and software](#macos-machine-and-software)
selected the released `macos-arm64-metal` worker and UD-Q4_K_XL. It
downloaded and verified all 15,709,015,795 bytes, provisioned Python and
activated the expected weights in 219.9 s from start to installed. The
check called Inspan's install and worker code directly, built from
`69d2b27`, with normal apps open.

| Measure | Glimmer UD-Q4_K_XL, M4 Pro |
| --- | ---: |
| Worker's first start, to ready | 16.73 s |
| Later start | 11.17 s |
| **Test** request, four calls | 3,848 to 3,870 ms |
| Rise in wired memory, idle to loaded | 15,275,442,176 bytes (14.23 GiB) |
| Rise in wired memory, idle to after **Test** | 15,362,965,504 bytes (14.31 GiB) |
| Rise in `IOAccelerator` in use system memory, idle to loaded | 15,262,154,752 bytes (14.21 GiB) |
| Rise in `IOAccelerator` in use system memory, idle to after **Test** | 15,354,118,144 bytes (14.30 GiB) |

All four **Test** calls returned identical answers. The process the worker
status names is Unridden's Python API, at about 64 MiB resident, so the
model's memory shows only in the wired and `IOAccelerator` figures. Stopping
the worker returned wired memory to within 20 MB of idle.

The prepared-activity smoke passed on the Apple GPU. The two cold notes
processed 520 and 523 tokens, the four warm notes each reused 492, and
repeated notes kept identical answers across intervening notes and cache
invalidation. The worker's `build.json` records the `metal` backend, a
macOS 14.0 deployment target and `rubric-prefix-v1`. Removing the install
left only the two empty lock files.

Glimmer's Metal allowance is now 16 GiB, which is the largest measured rise
of 14.31 GiB rounded up to a whole GiB, plus 1 GiB. Unridden's 6 GiB and
18 GiB figures for E4B and 26B-A4B follow the same rule from their measured
rises of 4.20 GiB and 16.94 GiB. With Inspan's 8 GiB reserve, Glimmer
installs on a Mac with at least 24 GiB of memory. This covers one machine
at the default 2,048-token context.

## Gemma and Unridden 0.5.0

These checks record clean installs of **Local (Unridden)** on an RTX 5090 Linux
desktop and an M4 Pro MacBook Pro. Each run started with an empty `unridden`
folder, installed Gemma 4 E4B and Gemma 4 26B-A4B, timed the worker's first and
later starts, measured warm latency and memory, ran **Test**, answered a real
board decision with zero hosted requests, checked offline use, and removed the
install. The Linux run drove the Settings page in a browser; the macOS run
called the same `/api/settings/unridden` routes through the test script. The final section gives an
unmeasured sensitivity estimate for an M5 Pro Mac.

Measured on 2026-12-18 with inspan 0.109.0 (`cf2e054`), which pins Unridden
0.5.0. Both models passed install, startup, warm latency, memory, **Test**,
online board activity decisions, offline startup and **Test**, and removal on
both machines (the offline board activity decision ran on 26B-A4B on each
machine). Both Linux x86-64 and Apple Silicon macOS are verified for this
release; on macOS, the run drove `/api/settings/unridden` directly without
exercising the Settings browser UI (`web/src/settings/Unridden.tsx`).

## Result

Warm latency values are medians over 100 requests after 10 warmup requests,
with `?diagnostics=true` as inspan sends it. Ranges, p95 latencies, and full
memory breakdowns appear in each machine's section below.

| Measure | E4B, RTX 5090 | E4B, M4 Pro | 26B-A4B, RTX 5090 | 26B-A4B, M4 Pro |
| --- | ---: | ---: | ---: | ---: |
| Clean install, start to installed | 84 s | 74 s | 160 s | 226 s |
| Pinned artifact bytes counted | 5.78 GB | 5.15 GB | 17.01 GB | 17.01 GB |
| Worker's first start, to ready | 4.24 s | 17.96 s | 10.51 s | 8.74 s |
| Later start, model file cached | 4.25 s | 3.80 s | 10.28 s | 8.94 s |
| Later start, model file evicted | 5.07 s | 3.99 s | 14.12 s | 8.94 s |
| One Choice question | 17.1 ms | 284.9 ms | 28.3 ms | 337.8 ms |
| One Score question | 16.3 ms | 282.7 ms | 27.3 ms | 326.4 ms |
| One Noul question | 17.1 ms | 230.6 ms | 26.6 ms | 321.2 ms |
| One Choice over about 1,400 input tokens | 128.0 ms | 2,553.2 ms | 204.3 ms | 2,884.9 ms |
| **Test** request | 44 ms | 686 ms | 86 ms | 782 ms |
| Memory held by the worker | 4,165 MiB GPU | 5.47 GB RSS, +5.46 GB `IOAccelerator` | 17,611 MiB GPU | 17.68 GB RSS, +17.53 GB `IOAccelerator` |
| Hosted requests during a real decision | 0 | 0 | 0 | 0 |

On both machines, both models started and passed **Test** and 26B-A4B answered
a board activity decision with outbound network access blocked beyond loopback.
**Remove Unridden** left only the empty `unridden` folder and its two empty
lock files.

## Linux, RTX 5090

### Linux install

Settings detected the machine, selected the `cuda13` worker, and offered both
models. **Download and install** for E4B fetched the runtime and the model. The
26B-A4B install afterwards reused the runtime and fetched only its model file.

| Stage | E4B, first install | 26B-A4B, second install |
| --- | ---: | ---: |
| Unridden source and `uv` | 1.6 s | none |
| `cuda13` worker, 632 MB | 9.4 s | none |
| Model file, including sha256 check | 70.2 s | about 158 s |
| Unpack and build the runtime | 2.6 s | none |
| Total | 83.8 s | about 160 s |
| Pinned artifact bytes counted | 5,778,077,042 | 17,010,980,576 |
| Installed disk usage afterwards, `unridden` folder | 6.11 GB | 23.12 GB |

Inspan counts only the pinned artifacts in the install plan. Building the
runtime also invokes `uv` to fetch CPython 3.12 and the Python packages pinned
by Unridden's `uv.lock` into a temporary per-job staging cache that is deleted
before the job enters `done`. Those extra network transfer bytes were not
measured. The installed disk size (6.11 GB after E4B, 23.12 GB after 26B-A4B)
is reported independently because it includes unpacked archive expansion as
well as the installed Python environment, while excluding the deleted cache.
The two model downloads ran over the same connection at about 75 MB/s and
107 MB/s.

The E4B card showed no memory figure because Unridden has not qualified a
minimum GPU memory size for it, while the 26B-A4B card listed about 18 GiB of
free GPU memory. Installing 26B-A4B left E4B active.

### Linux starts

The worker starts on **Start**, or on the first board question after inspan
starts. Inspan reports a start as ready once the worker passes its health
check, reports its limits, and answers the fixed three-question `synthetic` set
(Choice, Score, and Noul, the same payload **Test** sends) whose weights digest
matches the installed model. The duration runs from the start request to that
point.

| Start | E4B | 26B-A4B |
| --- | ---: | ---: |
| First start after install | 4.24 s | 10.51 s |
| Later starts, model file cached, n=5 | 4.25 s (4.25 to 4.45) | 10.28 s (10.27 to 10.32) |
| Later starts, model file evicted, n=5 | 5.07 s (4.66 to 5.27) | 14.12 s (13.91 to 15.76) |
| Start, then **Test** answered | 4.30 s | 10.36 s |

Ranges are minimum to maximum. During startup, inspan sleeps 200 ms after each
failed health probe (each probe times out after the lesser of 10 s and the
remaining startup budget), and the test driver
separately polls `/api/settings/unridden/worker` every 50 ms, so the measured
durations include those retry and sampling intervals. The CUDA worker compiles no kernels on its first start, so its first
start matches later cached starts.

### Linux warm latency

Each row covers 100 requests timed by the client from send to complete
response, sent straight to the worker over the Unix socket inspan opened for
it, with `?diagnostics=true`. Every repeat of a request returned the identical
answer.

| Request | Input tokens | E4B median | E4B p95 | 26B-A4B median | 26B-A4B p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| One Choice | 147 / 151 | 17.1 ms | 18.5 ms | 28.3 ms | 29.1 ms |
| One Score | 132 / 136 | 16.3 ms | 19.3 ms | 27.3 ms | 28.2 ms |
| One Noul | 126 / 130 | 17.1 ms | 19.1 ms | 26.6 ms | 27.4 ms |
| Choice, Score, and Noul together | 405 / 417 | 47.5 ms | 52.3 ms | 79.1 ms | 81.0 ms |
| One Choice over a long state | 1,394 / 1,398 | 128.0 ms | 133.7 ms | 204.3 ms | 207.5 ms |
| Settings' **Test** question set | 308 / 320 | 44.1 ms | 48.3 ms | 84.6 ms | 86.6 ms |

Input tokens are listed for E4B first and 26B-A4B second, because the two
models tokenize the same text differently.

The same **Test** question set, called 100 times through
`POST /api/settings/unridden/test`, returned a median reported `latencyMs` of
45 ms for E4B and 82 ms for 26B-A4B, and a median client-side HTTP round-trip
of 45.9 ms and 82.8 ms (client-minus-reported delta of +0.9 ms for E4B and
+0.8 ms for 26B-A4B). Inspan starts its internal timer right before the
Unix-socket `POST` (after `request_body`), stops it right after parsing and
checking the answer in `answer`, and truncates `latencyMs` to whole
milliseconds; the client-minus-reported delta covers request construction,
post-call launch-state checks, HTTP framing and serialization, and millisecond
truncation. Compared against the separate 100-round direct-worker batch above
(44.1 ms and 84.6 ms), the route client medians differed by +1.8 ms for E4B and
-1.8 ms for 26B-A4B, so these runs do not isolate individual per-component
costs.

### Linux memory

| Measure | E4B | 26B-A4B |
| --- | ---: | ---: |
| Rise in GPU memory in use (`nvidia-smi`), stopped to ready | 4,165 MiB | 17,611 MiB |
| Worker (`unridden-worker`) resident size, warm | 3.3 GB | 1.6 GB |
| Unridden API process resident size | 56 to 60 MB | 57 MB |

The worker memory-maps the model file, so its resident size counts the mapped
pages touched on the CPU side. E4B's resident size is larger, matching
Unridden's Mac breakdown where llama.cpp keeps 2,288 MiB of E4B's weights on
the CPU side against 748 MiB of 26B-A4B's. Because inspan starts the worker
with warning-level logs, this run recorded no per-buffer breakdown. All GPU
figures reflect the default 2,048-token context.

### Linux decisions, offline use, and removal

- **Test.** In Settings, **Test** returned "The local model answered the
  made-up test question in 44 ms. Nothing left this machine." for E4B, and in
  86 ms for 26B-A4B.
- **Real board decisions.** With activity labeling enabled, E4B labeled a
  ticket progress note ("Ran cargo test --locked: 412 passed, 2 failed in the
  parser module; fixing the failing assertions now.") as `addressing_feedback`
  in 40 ms over 295 input tokens. A second note about waiting for CI after
  pushing review fixes was labeled `waiting_for_ci` by 26B-A4B in 56 ms. Each
  call was recorded under the `unridden` service with the model's weights
  digest and the `activity-v1` rubric, and zero TypeSafe calls were recorded.
- **Offline.** Inspan restarted inside a network namespace holding only
  loopback, where `curl` could reach neither `api.typesafe.ai` nor
  `huggingface.co`. Both models started and passed **Test**, and 26B-A4B
  labeled a note (`testing`, 53 ms); after switching to E4B, E4B was verified
  with startup and **Test** only (no offline activity note was sent on E4B).
- **Removal.** With E4B running, **Remove** on the 26B-A4B card deleted its
  17.01 GB file while keeping the runtime and E4B active. **Remove Unridden**
  then stopped the worker, freed its GPU memory, and deleted the runtime, the
  remaining model, downloads, staging, run folders, and `install.json`. Only
  the empty `unridden` folder and its two empty lock files
  (`.install.json.inspan-lock` and `.worker.inspan-lock`) remained, which a
  later install reuses. Run folders created by other inspan processes under
  `/tmp` were untouched.

### Linux machine and software

- AMD Ryzen 7 9700X, 8 cores, NVIDIA GeForce RTX 5090 with 32,607 MiB VRAM,
  driver 620.73.04, Ubuntu 26.10, Linux 7.3. The desktop session held about
  5.1 GiB of GPU memory throughout, with no other GPU job running.
- Inspan 0.109.0, built from `main` at `cf2e054` with
  `cargo build --release --locked`.
- Unridden 0.5.0 (`ecfe1a4`), `cuda13` worker bundle (sha256
  `3338d6b7a8c5db8b82a9cc957e45539fc30b0e6f1cd2e620cbe69b89319ffdb1`), CPython
  3.12 via `uv` 0.13.13, `gemma-4-E4B-it-UD-Q4_K_XL.gguf` (sha256
  `3cf61de12daa015ee0f7b68e7b7c541405bf220e1e942bad8b47cab827d7df80`), and
  `gemma-4-26B-A4B-it-UD-Q4_K_XL.gguf` (sha256
  `ef728c8e0c337fd1067b947af006e38a9ef2419e56feced4fd29b4bf0636e30c`).
- Worker defaults: GPU 0, context 2,048, 8 threads, `timeoutSecs` 30,
  `startupTimeoutSecs` 600.

## macOS, M4 Pro

### macOS build note

On a default case-insensitive APFS volume, `cargo build --release --locked`
fails at `cf2e054` during `build.rs` when Vite runs `npm run build`, because
`web/src/panes/` holds both `Activity.tsx` and `activity.ts` alongside
`Initiatives.tsx` and `initiatives.ts` (Vite resolves `./Activity` to the `.ts`
helper and reports `MISSING_EXPORT`). That pre-existing web build issue is
tracked in
[#1330](https://github.com/OttoOps/inspan/issues/1330). CI builds `web/dist` on
Linux before copying it into the macOS job, so prebuilt release binaries skip
that step. To avoid modifying inspan's source, the test binary was built from
the same `cf2e054` commit inside a temporary case-sensitive APFS sparse image
in 1m34s, then deleted with the rest of the test folder.

### macOS install

`GET /api/settings/unridden` reported `platform: "macos-arm64"`,
`flavor: "metal"`, 51,539,607,552 bytes of memory, and 500,781,805,568 bytes of
free writable APFS space. Both models were offered with `refused: null` and
their 6 GiB and 18 GiB memory guidance. E4B's install fetched the runtime and its weights; on 26B-A4B's install
(which reused the runtime), the 0.5 s status sampler observed only
`downloading` before `done`. In `src/unridden.rs`, inspan hashes each chunk as
it arrives and sets `verifying` right before comparing the final digest, so
verification can finish between two polls and its duration is included inside
the download interval.

| Stage | E4B, first install | 26B-A4B, second install |
| --- | ---: | ---: |
| Unridden source and `uv` | 2.0 s | none |
| `metal` worker, 3.85 MB | 0.5 s | none |
| Model file, including sha256 check | 67.9 s | 225.9 s |
| Unpack and build the runtime | 3.5 s | none |
| Total | 74.0 s | 225.9 s |
| Pinned artifact bytes counted | 5,147,245,983 | 17,010,980,576 |
| Installed bytes added to `unridden` folder | 5.25 GB | 17.01 GB (22.26 GB total) |

Building the runtime took 0.5 s unpacking and 3.0 s installing. As on Linux,
the counted byte total covers pinned artifacts only; CPython 3.12 and Python
wheel transfers fetched by `uv` into its deleted per-job staging cache were not
measured, and the 5.25 GB installed disk addition reflects unpacked files and
the Python environment independently of network transfer size. Both model downloads ran at about 75 MB/s (75.5 MB/s for E4B and 75.3 MB/s for
26B-A4B). Installing 26B-A4B left E4B active until `PUT /api/settings/unridden/active`
switched it.

### macOS starts

| Start | E4B | 26B-A4B |
| --- | ---: | ---: |
| First start after install | 17.96 s | 8.74 s |
| Later starts, model file cached, n=5 | 3.80 s (3.79 to 4.23) | 8.94 s (8.73 to 9.11) |
| Later starts, model file evicted, n=5 | 3.99 s (3.97 to 4.03) | 8.94 s (8.92 to 8.96) |
| Start, then **Test** answered, cached, n=5 | 4.50 s (4.47 to 4.94) | 9.72 s (9.50 to 9.90) |

The first E4B start took about 14 s longer than later cached starts, matching
Metal's one-time kernel compile on a Mac (26B-A4B started afterwards and reused
the compiled cache, matching its later starts). After `msync(MS_INVALIDATE)`,
`mincore` reported a 0.000 resident fraction, yet evicted starts stayed within
0.2 s of cached starts (3.99 s against 3.80 s for E4B, and 8.94 s both ways for
26B-A4B), which matches Unridden's own M4 Pro run.

### macOS warm latency

Each row covers 100 requests after 10 warmup requests, sent straight to the
worker over its Unix socket with `?diagnostics=true`. Every repeat of a request
returned the identical answer.

| Request | Input tokens | E4B median | E4B p95 | 26B-A4B median | 26B-A4B p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| One Choice | 147 / 151 | 284.9 ms | 289.2 ms | 337.8 ms | 366.5 ms |
| One Score | 132 / 136 | 282.7 ms | 288.8 ms | 326.4 ms | 356.4 ms |
| One Noul | 126 / 130 | 230.6 ms | 237.2 ms | 321.2 ms | 349.8 ms |
| Choice, Score, and Noul together | 405 / 417 | 794.5 ms | 819.9 ms | 988.7 ms | 1,048.8 ms |
| One Choice over a long state | 1,394 / 1,398 | 2,553.2 ms | 2,639.9 ms | 2,884.9 ms | 2,986.7 ms |
| Settings' **Test** question set | 308 / 320 | 680.1 ms | 693.6 ms | 831.5 ms | 938.7 ms |

Compared with the RTX 5090, the 16-core M4 Pro took 13.5 to 17.3 times as long
for a single E4B question and 11.9 to 12.1 times as long for a single 26B-A4B
question. For the long Choice prompt, it took 19.9 times as long for E4B and
14.1 times as long for 26B-A4B.

Each model's benchmark ran about 1,450 consecutive Metal requests (20 to 23
minutes at 99% GPU device utilization) in a fixed order: `?diagnostics=true`
first, plain requests second, and 100 rounds of
`POST /api/settings/unridden/test` last. Across the six shapes, the plain
medians ran 3.5 to 5.0% higher than the earlier `?diagnostics=true` medians for
E4B (707.3 ms against 680.1 ms, or +4.0%, on the **Test** payload) and 1.6 to
2.0% higher for 26B-A4B (847.6 ms against 831.5 ms, or +1.9%, on the **Test**
payload). The post-benchmark 100-round `test` route reported median
`latencyMs` of 714.0 ms for E4B (+4.1% above the 686 ms single call right
after startup, and +5.0% above the 680.1 ms direct-worker diagnostics median)
and 856.5 ms for 26B-A4B (+9.5% above the 782 ms single call right after
startup, and +3.0% above the 831.5 ms direct-worker diagnostics median).
Because the three batches ran sequentially without interleaving, the effect of
`?diagnostics=true` is undetermined and cannot be separated from sustained-load
drift or background activity. Comparing the client-side HTTP timer (715.8 ms
for E4B, 858.0 ms for 26B-A4B) against inspan's reported `latencyMs` on the
same 100-round `test` batch yields a client-minus-reported delta of +1.8 ms for
E4B and +1.5 ms for 26B-A4B, covering request construction, post-call
launch-state checks, HTTP framing and serialization, and whole-millisecond
truncation.

### macOS memory

Values are in decimal GB and MB to match Unridden's macOS report, with binary
GiB in parentheses for comparison against inspan's memory reserve rules.

| Measure | E4B | 26B-A4B |
| --- | ---: | ---: |
| Rise in system wired memory (`vm_stat`), stopped to ready | +5.31 GB (+4.95 GiB) | +17.53 GB (+16.32 GiB) |
| Rise in `IOAccelerator` memory in use (`ioreg`), stopped to ready | +5.46 GB (+5.09 GiB) | +17.53 GB (+16.32 GiB) |
| Worker (`unridden-worker`) resident size, warm | 5.47 GB | 17.68 GB |
| Unridden API process resident size, warm | 67 MB | 67 MB |

Both rises stay inside inspan's 6 GiB (E4B) and 18 GiB (26B-A4B) estimates at
the default 2,048-token context. For 26B-A4B, the baseline `IOAccelerator`
reading 5 s after stopping E4B was 405 MB; in the fresh offline start from a
75 MB baseline, 26B-A4B rose by +17.68 GB (+16.46 GiB). Swap stayed at 0.00 MB
used at the end of the run (`sysctl vm.swapusage`).

### macOS decisions, offline use, and removal

- **Test.** `POST /api/settings/unridden/test` returned `ok: true` in 686 ms
  server (689.6 ms client) for E4B and 782 ms server (785.0 ms client) for
  26B-A4B.
- **Real board decisions.** On the same two notes used on Linux, E4B labeled
  the failing-assertions note `addressing_feedback` in 576 ms over 295 input
  tokens (the same label Linux E4B returned; `testing` would fit that note
  better), and 26B-A4B labeled the CI note `waiting_for_ci` in 612 ms over 298
  input tokens. Both rows were logged under `unridden` with `output: 0`,
  `rubric: "activity-v1"`, and the matching weights digest, with zero TypeSafe
  calls recorded.
- **Offline.** Under `sandbox-exec` with outbound IP denied except
  `localhost:*`, `curl` failed with exit code 7 in 25 to 28 ms against
  `https://api.typesafe.ai/`, `https://huggingface.co/`, and
  `https://example.com`, while an unsandboxed control request to
  `https://example.com` returned HTTP 200. Inside the sandbox, 26B-A4B started
  in 8.52 s, passed three **Test** rounds at a 771 ms median with identical
  answers, and labeled a third note ("Rebased on main and re-running the full
  test suite before asking for review.") as `testing` in 593 ms over 290 input
  tokens. After switching to E4B inside the sandbox, E4B started in 3.43 s and
  passed three **Test** rounds at a 677 ms median with identical answers; no
  offline activity note was sent on E4B, so E4B's offline check covers the
  synthetic worker path without exercising `src/activity.rs`.
- **Removal.** With E4B active and running,
  `DELETE /api/settings/unridden/models/26b-a4b` deleted the 17.01 GB file and
  left the runtime and E4B installed and active. `DELETE /api/settings/unridden`
  then stopped the worker and deleted the runtime, E4B weights, downloads,
  staging, run folder, and `install.json`. Only the empty `unridden` folder and
  its two 0-byte lock files (`.install.json.inspan-lock` and
  `.worker.inspan-lock`) stayed behind. No `inspan-unridden-*` folder remained
  under `$TMPDIR` or `/tmp`, no `unridden-worker` process remained, and status
  reported both models uninstalled and the worker unavailable.

### macOS machine and software

- MacBook Pro `Mac16,8`, Apple M4 Pro (12 CPU cores: 8 performance, 4
  efficiency; 16 GPU cores), 48 GB unified memory, 926 GiB internal SSD
  (469 GiB free). macOS 27.3 (build `26C62`), `arm64`.
- On AC power with battery at 100% throughout, load average 0.8 to 2.9, zero
  thermal or performance warnings from `pmset -g therm`, and `caffeinate -dims`
  preventing idle sleep during the run. Normal apps stayed open (Ghostty,
  1Password, Finder, Activity Monitor, and T3 Code).
- Inspan 0.109.0, built from `cf2e054` with `rustc 1.99.1`, Node `v26.10.0`,
  and npm `11.19.1`.
- Unridden 0.5.0 (`ecfe1a4`), `macos-arm64-metal` worker bundle (3,848,346
  bytes, sha256
  `ed5a224f8988000781dfe55309e1c9d92ff96d5fb3c4555bde1865574fefb684`), `uv`
  0.13.13 (`aarch64-apple-darwin`, 14,775,736 bytes, sha256
  `9e859ab62a9ad9a37ad8f33bb6982fd1529f1d6cd166355b77eb30fec703a5e5`), CPython
  3.12, and the same two pinned GGUF files listed under Linux.
- Worker defaults: `Apple GPU (Metal)`, context 2,048, `timeoutSecs` 30,
  `startupTimeoutSecs` 600.

## Estimated latency on M5 Pro (unmeasured)

No M5 Pro Mac was measured for this page. Every figure in this section is an
**estimate** derived from the measured 16-core M4 Pro inspan medians above and
should be replaced once a real M5 Pro run finishes.

### Basis and sources

Because Unridden decisions generate zero tokens, inference latency is prompt
processing (prefill). M5 Pro adds a Neural Accelerator in each GPU core and
offers up to 307 GB/s of unified memory bandwidth and up to 64 GB of unified
memory; Apple's
[March 2026 MacBook Pro announcement](https://www.apple.com/newsroom/2026/03/apple-introduces-macbook-pro-with-all-new-m5-pro-and-m5-max/)
reports up to 3.9 times faster LLM prompt processing on M5 Pro than on a
previous-generation 20-core M4 Pro with 48 GB of memory.

The `llama.cpp` `v0.4.1` revision pinned by Unridden 0.5.0 (`b29c606`) includes
Metal 4 tensor API support
([`llama.cpp` PR #16634](https://github.com/ggml-org/llama.cpp/pull/16634)).
In
[`ggml-metal-device.m`](https://github.com/ggml-org/llama.cpp/blob/b29c606e28a01b1bc8c1351026a0fa6e616bf6c4/ggml/src/ggml-metal/ggml-metal-device.m#L1131-L1148),
it checks `MTLGPUFamilyMetal4_GGML`, disables the tensor path by default on
pre-M5 and pre-A19 chips (leaving it enabled when the device name contains
`M5`, `M6`, `A19`, or `A20`), and runs a compile-time self-test at Metal
language version 4.0. In
[`kernels/mul_mm.metal`](https://github.com/ggml-org/llama.cpp/blob/b29c606e28a01b1bc8c1351026a0fa6e616bf6c4/ggml/src/ggml-metal/kernels/mul_mm.metal),
both `kernel_mul_mm` (dense layers) and `kernel_mul_mm_id` (MoE layers) have
`GGML_METAL_HAS_TENSOR` paths using `mpp::tensor_ops::matmul2d`.

Reported `llama-bench` `pp2048` runs on an M5 Max toggling the tensor path with
`GGML_METAL_TENSOR_DISABLE=1` showed 2.09 to 2.44 times faster prompt
processing when the tensor path succeeded, summarized in an
[M5 Metal tensor API analysis](https://kmadiar.dev/posts/2026-08-28-m5-tensor-api-prefill-check.html).
That same analysis documents a real risk: if the startup compile check fails,
`llama.cpp` silently falls back to the `simdgroup` kernels with no error.
Unridden 0.5.0 builds its macOS bundle with a macOS 14.0 deployment target, so
whether `has tensor = true` passes on an M5 Mac remains unverified until an M5
run logs worker startup.

### Sensitivity cases (unmeasured)

No matrix-multiply-only profile exists for Gemma 4 on M4 Pro or M5 Pro, and the
two published speedups above measure whole-prompt workloads (Apple's 3.9 times
figure compares a 20-core M5 Pro system against a 20-core M4 Pro system; the
2.09 to 2.44 times figure compares full `pp2048` runs on other models on one M5
Max with tensors toggled on and off). The table below treats those whole-prompt
multipliers as **hypothetical sensitivity inputs** applied to an assumed 75%
matrix-multiply share (`f = 0.75`) in Amdahl's law,
`T_m5 = T_m4 * ((1 - f) + f / S)`, holding the remaining 25% fixed (attention,
norms, dequantization, memory traffic, Python/FastAPI, Unix socket, and
inspan's wrapper). They are illustrative ranges, and actual latency on short
Gemma prompts can fall outside them:

- **M5 Pro, 20-core GPU (tensor path on):** `S` spans `2.1 * (20 / 16) = 2.625`
  at the slower end (2.09 rounded to 2.1, scaled by 20/16) to
  `3.9 * (20 / 16) = 4.875` at the faster end (3.9 scaled by 20/16).
- **M5 Pro, 16-core GPU (tensor path on):** `S` spans `2.1` to `3.9`, which is
  10 to 13% slower end to end under `f = 0.75` (and up to 25% slower on the
  matrix-multiply portion alone). This column also illustrates the case where a
  20-core GPU gains no extra throughput over 16 cores on short 150-token
  prompts or small MoE batches.
- **M5 Pro, 20-core GPU (tensor path off):** if `has_tensor` falls back to
  `false`, `S = 20 / 16 = 1.25`, cutting latency by about 15% over the measured
  16-core M4 Pro.

| Request | Measured M4 Pro (16-core) | Estimated M5 Pro, 20-core | Estimated M5 Pro, 16-core | Estimated M5 Pro, 20-core (no tensor) |
| --- | ---: | ---: | ---: | ---: |
| E4B, one Choice | 284.9 ms | 115 to 153 ms | 126 to 173 ms | 242 ms |
| E4B, one Score | 282.7 ms | 114 to 151 ms | 125 to 172 ms | 240 ms |
| E4B, one Noul | 230.6 ms | 93 to 124 ms | 102 to 140 ms | 196 ms |
| E4B, three questions | 794.5 ms | 321 to 426 ms | 351 to 482 ms | 675 ms |
| E4B, about 1,400-token Choice | 2,553.2 ms | 1.03 to 1.37 s | 1.13 to 1.55 s | 2.17 s |
| E4B, **Test** set | 680.1 ms | 275 to 364 ms | 301 to 413 ms | 578 ms |
| 26B-A4B, one Choice | 337.8 ms | 136 to 181 ms | 149 to 205 ms | 287 ms |
| 26B-A4B, one Score | 326.4 ms | 132 to 175 ms | 144 to 198 ms | 277 ms |
| 26B-A4B, one Noul | 321.2 ms | 130 to 172 ms | 142 to 195 ms | 273 ms |
| 26B-A4B, three questions | 988.7 ms | 399 to 530 ms | 437 to 600 ms | 840 ms |
| 26B-A4B, about 1,400-token Choice | 2,884.9 ms | 1.17 to 1.55 s | 1.28 to 1.75 s | 2.45 s |
| 26B-A4B, **Test** set | 831.5 ms | 336 to 445 ms | 368 to 505 ms | 707 ms |

### Memory on M5 Pro

Because the GGUF weights and default 2,048-token context are unchanged, an M5
Pro holds roughly the same memory as the measured M4 Pro (about 5.5 GB resident
for E4B and 17.7 GB for 26B-A4B). Under inspan's 8 GiB reserve rule
([ADR 0081](https://github.com/OttoOps/inspan/blob/main/docs/adr/0081-run-unridden-on-apple-silicon-macs-with-the-metal-worker.md)),
E4B requires 14 GiB of total memory (6 GiB plus 8 GiB reserve) and 26B-A4B
requires 26 GiB (18 GiB plus 8 GiB reserve). Both models fit comfortably on
any M5 Pro Mac with 48 GB or more of unified memory, leaving roughly 30 GiB for
macOS and other apps even with 26B-A4B loaded.

## How these numbers differ from Unridden's

Unridden measured its own 0.5.0 worker on the same RTX 5090 and the same M4 Pro
the day before, in its
[macOS arm64 Metal results](https://github.com/OttoOps/sidepull/blob/main/docs/results/macos-arm64-metal.md).
The request shapes here match: the questions from `hello.json` one at a time,
all three together, and the Choice over a state padded to about 1,400 tokens.
Inspan adds its own supervision and transport, so the results differ in these
ways:

- **Transport.** Unridden's driver ran `unridden.api.cli serve` on a TCP port
  and timed HTTP requests over loopback. Inspan starts the same command with
  `--uds` and talks over a Unix socket, and these rows were timed over that
  socket. On the RTX 5090, warm requests ran 4 to 16% faster than Unridden's
  rows (17.1 ms against 19.9 ms for one Choice with E4B, 128.0 ms against
  140.1 ms at about 1,400 tokens). On the M4 Pro, warm requests ran 1.0 to 1.4%
  faster for E4B and 1.6 to 3.1% faster for 26B-A4B (284.9 ms against 287.9 ms
  and 337.8 ms against 348.1 ms for one Choice). These runs did not separate
  the effects of Unix socket transport, client implementation, diagnostics, and
  day-to-day system state.
- **Diagnostics.** Inspan sends `?diagnostics=true` on every request to verify
  the weights digest in each answer, whereas Unridden's latency rows left
  diagnostics off. On the RTX 5090, matching rows without diagnostics came
  within 1 ms for one question and within 7 ms (3%) for 26B-A4B at about 1,400
  tokens. On the M4 Pro, the plain rows ran in a fixed order immediately after
  the diagnostics rows and were 1.6 to 5.0% slower across the six shapes, so
  the diagnostics effect is undetermined.
- **Client-minus-reported Test delta.** On the 100-round `test` route batch,
  client HTTP round-trip minus inspan's reported `latencyMs` was +0.9 ms (E4B)
  and +0.8 ms (26B-A4B) on Linux, and +1.8 ms (E4B) and +1.5 ms (26B-A4B) on
  macOS (see [Linux warm latency](#linux-warm-latency) and
  [macOS warm latency](#macos-warm-latency) for timer boundaries).
- **Starts.** Unridden timed launch to the answer of its first request. Inspan
  times a start to the end of its own readiness checks, which ask the
  three-question Choice, Score, and Noul `synthetic` set and sleep 200 ms after
  each failed health probe (each probe times out after the lesser of 10 s and
  the remaining startup budget), and the driver
  samples readiness every 50 ms. Inspan also passes
  the pinned sha256 via `--model-sha256`, and Unridden hashes the model file on
  every start. On the RTX 5090, E4B started in 4.25 s cached and 5.07 s evicted
  against Unridden's 4.06 s and 4.43 s, and 26B-A4B started in 10.28 s and
  14.12 s against 11.46 s and 17.00 s. On the M4 Pro, E4B started in 3.80 s
  cached and 3.99 s evicted against Unridden's 3.41 s and 3.54 s, and 26B-A4B
  started in 8.94 s both ways against 7.83 s and 8.29 s (the first E4B start
  was 17.96 s against 18.23 s).
- **Memory on the Mac.** Warm worker RSS matched Unridden's rows to the hundredth
  of a gigabyte (5.47 GB for E4B and 17.68 GB for 26B-A4B). Wired and
  `IOAccelerator` rises were slightly higher for E4B (+5.31 GB and +5.46 GB
  against Unridden's +4.51 GB and +4.23 GB) and slightly lower for 26B-A4B
  (+17.53 GB and +17.53 GB against +18.19 GB and +18.22 GB).
- **Worker settings.** Inspan starts the worker with warning-level logs, a
  30-second request timeout, and a 600-second startup timeout; Unridden's runs
  used debug logs and its defaults. Context, batch, and thread counts matched.
- **The 1,400-token state.** Unridden's padding text is unpublished, so these
  runs padded `hello.json`'s state with its own sentence until each model
  counted just under 1,400 tokens: 1,394 for E4B and 1,398 for 26B-A4B, against
  Unridden's 1,400 and 1,404.

## Method

A Python driver using only the standard library drove the `/api/settings/unridden`
routes on an isolated inspan instance on port 47791 and sent the warm-latency
requests straight to the worker's Unix socket. On Linux, picking the provider,
both installs, the quoted **Test** calls, and both removals were clicked
through Settings in a browser while the driver polled the same routes to time
them. On macOS, the driver called those routes directly for every step.

- **Isolation.** On each machine, a fresh `--release` build ran with its own
  config file, state folder, port, and no watcher. Its T3 origin pointed at a
  closed loopback port (`127.0.0.1:9`), so it never paired with T3
  Code or touched the live inspan service. On Linux, the test instance ran
  inside the machine's GPU job queue in a transient systemd
  user unit with `LimitNOFILE=1048576`, leaving other local inference servers
  untouched. Both `unridden` folders started empty, and both test instances and
  their downloads were removed afterwards.
- **Installs** ran from the start action to the job's `done` stage, polled
  every 0.5 s to record stage transitions.
- **Starts** ran from `POST /api/settings/unridden/worker/start` to the
  worker's `ready` state, polled every 50 ms. Each later start stopped the
  worker first. Evicted starts dropped the model file from the page cache first
  (`posix_fadvise(POSIX_FADV_DONTNEED)` on Linux, `msync(MS_INVALIDATE)` on
  macOS), and `mincore` confirmed zero resident pages afterwards.
- **Warm requests** used 10 warmup rounds followed by 100 timed rounds per
  shape, sent sequentially and timed by the client from send to end of
  response. Answers were compared across repeats.
- **Memory** used `nvidia-smi` memory in use before start and 2 s after `ready`
  on Linux, `vm_stat` wired bytes and `ioreg` `IOAccelerator` `In use system
  memory` before and after start on macOS, and each worker process's RSS from
  `ps` on both machines.
- **Decisions** were activity labels for progress notes sent with
  `wf.send({ kind: "note" })` through `inspan exec` to a ticket on the test
  instance. The `api_calls` table in the instance's store counted calls by
  service.
- **Offline** ran the Linux instance in the foreground under `unshare -rn` with
  only loopback up inside the GPU job queue (AppArmor blocks user namespaces
  inside systemd units on this host), and the macOS instance under
  `sandbox-exec` with outbound IP denied except `localhost:*`.

## Limits

- Each platform is a single machine and a single session. Normal desktop apps
  remained open during both runs, and the Mac's fixed-order 20 to 23 minute
  batches ran 1.6 to 5.0% slower in the plain phase than in the earlier
  diagnostics phase (and +4.1% for E4B and +9.5% for 26B-A4B on the
  post-benchmark `test` route relative to the single post-startup `test` call).
- The Mac run blocked outbound traffic with `sandbox-exec` while leaving the
  network adapter up, and called `/api/settings/unridden` over HTTP without
  exercising the Settings browser UI (`web/src/settings/Unridden.tsx`), while
  the Linux run clicked through the browser UI.
- The offline `activity-v1` board decision (`wf.send`) ran on 26B-A4B on each
  machine; E4B was checked offline with startup and **Test** only (no offline
  activity note was sent on E4B).
- On the Mac, `inspan.log` contained zero uppercase `ERROR` lines, while 14
  lines matched `error` case-insensitively and were not inspected before the
  test folder was removed.
- The M5 Pro section is an unmeasured estimate; `has_tensor` activation on
  Unridden 0.5.0's macOS bundle has not been checked on M5 hardware.
- Both runs check only the default 2,048-token context and warm single-request
  concurrency.
