---
status: accepted
date: 2026-12-18
---

# Install an Unridden model as several pinned files

## Context

[#1347](https://github.com/OttoOps/inspan/issues/1347) moves local board
decisions toward Qwen4-35B-A3B. Unridden runs that model from two files: the
primary GGUF and an engram shard of about 21 GiB, which the worker takes with
`--shard` and keeps on the CPU. It refuses `--batched` for that model. It
also serves it under its own API model id, `local-qwen4-unridden-v1`, and
answers a request that names any other id with 404 `unknown_model`, so the
single `local-gemma-unridden-v1` constant inspan sent with every request
stops working.

[ADR 0076](0076-install-unridden-from-pinned-digests-into-one-managed-folder.md)
installs one file per model. It records that file and never overwrites,
moves or deletes a file inspan didn't write.
[ADR 0081](0081-run-unridden-on-apple-silicon-macs-with-the-metal-worker.md)
checks memory at install time on Macs only. On Linux, ADR 0077's cgroup check
covers the CPU worker alone. A shard lives in host memory on every device,
so neither check counts it.

## Considered options

1. Pin a model as a primary file plus shards, each with its own URL, size,
   sha256 and license. Install, verify, record and remove each one as ADR
   0076 does one file, and count the shards in the memory checks.
2. Pin one archive that holds every file of a model, and unpack it.
3. Let the user point inspan at shard files they already have.

## Decision

Chosen option 1.

- **One pin per file.** A model in `src/unridden_pins.rs` names its primary
  file and any shards, plus the API model id the worker serves it under.
  Settings shows the model's total size and lists each file still to fetch.
- **Fetch only what is missing.** A file that some model's record already
  names, with the pinned digest and unchanged on disk, is kept, even when
  another model's record names it. Every other file is fetched, resumed and
  verified on its own, and the disk check counts only what is still to fetch.
  A failed or cancelled download leaves the files it already verified in
  `downloads/`, and a retry starts from there.
- **Commit all or nothing.** The install moves each fetched file into
  `models/` and then writes the record. If any move or the record write
  fails, every file moved so far goes back to `downloads/`, newest first,
  unless someone replaced or changed it since the move, in which case it
  stays. The record stays as it was, and so does the active model. As with
  ADR 0076's adoption, a verified copy already at a file's name ends up in
  `downloads/` after a failed commit, with its bytes kept for the retry. A file in the way
  of any of the model's files stops the install before anything downloads.
  If a file appears in the way during the download, the commit stops there
  and moves back what it had already moved. A move into an empty name uses a
  rename that refuses to replace anything, `renameat2` with `RENAME_NOREPLACE`
  on Linux and `renamex_np` with `RENAME_EXCL` on macOS, so a file that
  appears there in the last moment stops the commit the same way. Moving a
  file back to `downloads/` refuses to replace anything too. ADR 0076's rules for overwriting,
  moving and deleting a file apply to each shard as they do to the primary.
- **A record that reads as before.** A model's record keeps the primary's
  `file`, `sha256`, `size` and `stamp` where they were and adds `shards`, a
  list of the same four fields, only when the model has shards. A record
  written before shards existed reads unchanged, and a shard with a missing
  field marks the record as damaged. A model is installed only when every
  file it pins is recorded and unchanged.
- **Remove a shared file last.** Removing a model deletes each of its files
  that no other model's record names. Replacing a model's files does the
  same with the files the old record named. Removing Unridden deletes every
  recorded file, and every pinned file at its name that still matches its
  digest.
- **The primary still identifies the weights.** `--model-sha256`, the
  diagnostics check on each answer and the `weights` in usage and decision
  keys use the primary file's digest. The shard is passed as `--shard <path>`
  after it, and inspan never passes `--batched`. Unridden's `serve` takes one
  `--shard` and keeps only the last one given, so the pin test allows a model
  at most one shard; the record, plan and checks still handle a list.
  Decision and activity cache keys hold the API ID and the primary digest,
  not the shard's, and Unridden fixes each model's API ID. A later pin that
  changes only the shard would keep answers cached under the old shard, so
  that change also adds the shard digest to the cache key.
- **The API model id comes from the installed model.** The worker's startup
  check of `GET /v1/models`, each request's `model`, the check that an answer
  comes from that id, usage records and the activity label cache key all use
  the active model's id. A switch to a model with another id restarts the
  worker, and a worker running one model is never asked as another.
- **Shards count as host memory.** A model's memory need is the
  Unridden-measured GPU need plus its shards on a Mac, where the two share
  unified memory, and its shards alone on Linux. Inspan now reads physical
  memory on Linux too, with `sysconf`, and refuses before anything downloads
  when that need plus 8 GiB is more than the machine has. A Linux model with
  no shards has no install-time check, as before, and counts as fitting when
  Settings suggests a model that fits. At start, the cgroup check counts every
  file plus the context for the CPU worker, and the shards alone for a GPU or
  Metal worker.

This supersedes the part of ADR 0081 that says Linux has no install-time
memory check: a model with shards now has one there.

Option 2 would have needed a second download of every byte whenever one file
changed, and room on disk for the archive and its contents at once. Option 3
breaks ADR 0076's rule that every installed byte is pinned.

## Consequences

The production pins keep their single-file Gemma models until Unridden
publishes a release that runs Qwen4 and public downloads exist for its files.
Pinning those files and retiring 26B-A4B is the second PR of #1347. The
cgroup check at start now reads each shard's size even when the worker runs
on a GPU, so a Linux service with a tight `MemoryMax` refuses a sharded model
with a message to raise it.
