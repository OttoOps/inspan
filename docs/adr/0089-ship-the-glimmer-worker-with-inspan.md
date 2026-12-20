---
status: accepted
date: 2026-12-19
---

# Ship the linked provider and pin the Glimmer worker

This supersedes the default build choice in
[ADR 0088](0088-link-unridden-from-a-pinned-git-revision.md) and completes the
catalog change in [ADR 0086](0086-select-an-unridden-quant-by-the-workers-hardware.md).

## Context

The release build uses Cargo's default features. A separate build flag kept
the prepared activity path out of the binaries users install. Unridden 0.6.1
provides the Rust crate and four worker archives built with llama.cpp v1.2.0.
The previous installer pins could not load Glimmer's Inkling 2 vocabulary.

## Decision

Link the Unix provider by default and continue to require an explicit
`decisions.unridden.preparedActivity` opt-in. Pin the crate, Python source
and native workers to the same release. Add Glimmer beside both Gemma models
and keep the installed model selection. An eligible Glimmer worker can reuse
the ordered activity rubric. Ask and variable questions retain v1 semantics.

On Linux x86-64 the worker inherits a soft stack limit of at least 64 MiB
where the existing hard limit allows it. This applies only to Glimmer.
A long tokenizer check exceeded the common 8 MiB limit. The board's limits
stay unchanged. A custom launcher that resets resource limits needs to
preserve the worker allowance.

## Consequences

The ordinary Unix binary includes the Rust adapter. Installing a model
still downloads the appropriate native worker separately. Windows builds
omit the library, as do builds with `--no-default-features`. The test-only
dependency on Inspan must respect that choice too.

The upgrade requires a runtime repair for old installs. Matching model
files can be reused. Disabling prepared activity returns labeling to the
ordinary prompt on the next start. Neither path needs a hosted fallback.
