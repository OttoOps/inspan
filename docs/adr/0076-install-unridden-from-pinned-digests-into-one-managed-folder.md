---
status: "superseded by ADR 0081 for the pinned Unridden version, the platforms it installs on and the probe that refuses the rest; the rest stands"
date: 2026-12-17
---

# Install Unridden from pinned digests into one managed folder

## Context

[ADR 0073](0073-pick-one-board-decision-provider-with-no-hosted-fallback.md)
added the `unridden` decision provider. [#1279](https://github.com/OttoOps/inspan/issues/1279)
asks that a user get it running from Settings alone: no TypeSafe account, no
separate checkout, no service to set up and no terminal commands. The install
must check the platform and free space first, reuse files it already
verified, survive a cancel or a failed download without losing the working
install, and keep both models on disk with one active.

Unridden 0.4.0 has three parts. Its decision API is a Python package that
depends on FastAPI, httpx, pydantic and uvicorn, locked with hashes in its
`uv.lock`. Its native worker ships as a prebuilt bundle per flavor (`cpu`,
`cuda12`, `cuda13`), for Linux x86-64 with glibc 2.39 or newer only. Its
weights are separate Gemma 4 GGUFs on Hugging Face: E4B (5.13 GB) and 26B-A4B
(17 GB), both Apache-2.0. No macOS arm64 bundle is published yet
([potto007/unridden#49](https://github.com/potto007/unridden/issues/49)).
Unridden publishes no wheel, and building its package from source would fetch
its build backend without a hash.

## Considered options

1. Pin every artifact inspan downloads by URL, size and sha256 in the
   binary, and install Python and the API's dependencies with a pinned `uv`
   from Unridden's own `uv.lock`, without building or installing the package.
2. Use the system Python and `pip install` the package from its source.
3. Ask the user to install Unridden and point inspan at it.

## Decision

Chosen option 1.

- **The pins live in the binary.** `src/unridden_pins.rs` names the Unridden
  source archive at commit `48ec3a9`, `uv` 0.13.13, the three Linux x86-64
  worker bundles from the v0.4.0 release, and both GGUFs at a fixed Hugging
  Face revision, each with its size, sha256 and license. A new pin ships in a
  new inspan release.
- **Verify, then activate.** A download is hashed as it arrives and refused
  once it passes its pinned size. A file that ends short stays as a `.part`
  that a retry resumes with an HTTP range request. A file whose digest
  doesn't match is deleted. Nothing is unpacked, installed or recorded until
  every download it needs is verified.
- **Dependencies come from hashes.** `uv sync --frozen --no-dev
  --no-install-project --no-build` installs a uv-managed CPython 3.12 and the
  locked wheels into the runtime folder, so every dependency is checked
  against a hash that `uv` or `uv.lock` pins, and nothing is built. The child
  gets a cleared environment with only `PATH`, the temporary folder and the
  proxy and certificate variables, a `HOME` inside the install's staging
  folder, and `UV_NO_CONFIG=1`, so no uv config, `.netrc` or token on the
  machine changes what it installs.
- **One folder, one record.** Everything lives under `unridden/` in inspan's
  state folder: `runtime/<version>-<flavor>-<install id>/`, `models/<digest
  prefix>-<file>`, `downloads/`, `staging/` and `install.json`. A runtime is
  built in a new folder, and the record switches to it only after it is
  complete. The old folder is then deleted. An install that fails or is
  cancelled deletes its own new folder, and the record still names the runtime
  that worked. A model file is named by its digest, so a new pin never
  overwrites the file the record names, and the record keeps each file's size,
  modification and change times, device and inode, so a file changed or
  replaced on disk reads as not installed until it verifies again. A file left
  in `models/` by a crash before the record was written is hashed in place and
  kept when it matches its pin. Verified weights reach `models/` by a rename,
  so an install refuses before downloading when a folder under `unridden/` is
  on another disk or can't be read and written. A record that can't be read,
  lacks or repeats a field or a model, or names a runtime folder that isn't
  one of inspan's install folders stops every change but a full removal with
  an error, and a file lock that stays in place beside it keeps two inspan
  processes from installing into the folder at once.
- **Both models, one active.** Each model is recorded with its file and
  digest. The first model installed becomes active. Installing another one
  never changes an active model that is usable: only `PUT
  /api/settings/unridden/active` does. When the active model's file is gone,
  changed or behind a newer pin, none is active, and the next install sets it.
- **Remove only what inspan wrote.** Inspan overwrites a file at a model's
  name only when the record names it with the same device and inode or its
  bytes hash to the pin, moves one only when its bytes hash to the pin, and
  deletes one only when its device, inode and times are unchanged or its bytes
  hash to the recorded or pinned digest. Any other file there, a link
  included, stays, and an install that would overwrite it fails before the
  weights download. Removal otherwise deletes only runtime and staging folders
  named by an install id and downloads named by a sha256 digest, with or
  without `.part`. A removal that can't read one of its folders fails and
  keeps the record, so it can be repeated. The record's file names can't hold
  a path separator, so a record edited by hand can't point outside the folder,
  and removal doesn't walk a managed folder that is a link. Only `models/` may
  be a link, and an install refuses a linked `downloads/`, `runtime/` or
  `staging/`, so removal can find every file inspan wrote. A runtime counts as
  installed only while its `uv.lock`, `uv`, worker build file, worker
  executable and Python environment are all there. A file inspan didn't write
  stays, and so does any folder that still holds one.
- **Refuse first.** An unsupported platform, glibc older than 2.39, a missing
  `libgomp.so.1` or too little free space refuses the install before anything
  is downloaded, and so does a probe that can't tell. A CUDA worker is picked
  only for a GPU whose compute capability its bundle was built for (8.0, 8.6,
  8.9, 9.0 and 12.0); any other GPU gets the `cpu` worker. A Mac is refused
  with a message that names potto007/unridden#49. Nothing hosted is used in
  its place.

Option 2 depends on which Python the machine has, and `pip` builds the package
with a backend it fetches unpinned. Option 3 is the separate setup #1279 rules
out.

## Consequences

Each Unridden or model upgrade is a code change to the pins and a new inspan
release, which keeps every installed byte reviewable. The source archive comes
from GitHub's generated tarball for a commit. GitHub keeps those stable, but
if one ever changes, installs fail closed with a digest mismatch until the pin
is updated. The install needs `tar` on the `PATH`. Installation never runs the
worker: inspan only starts it once decisions can run through Unridden, and
until then the `unridden` provider reports `unavailable`, naming whether
Unridden is installed. A macOS arm64 bundle is added as a pin once Unridden
publishes and verifies one.
