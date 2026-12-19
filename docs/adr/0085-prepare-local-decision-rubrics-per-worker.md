---
status: accepted
date: 2026-12-19
---

# Prepare local decision rubrics per worker

## Context

Activity sends the same six ordered options with each new progress note.
Ask sends two fixed questions. Launch and reply checks can include choices
specific to a request. A rubric name alone cannot identify those choices,
and two JSON objects can compare equal with different option orders.

The Glimmer rubric-first compiler moves the state after the options.
That can change probabilities. Its chat template can also render the
current date. [ADR 0077](0077-supervise-one-unridden-worker-over-a-private-unix-socket.md)
requires a single supervised worker, checked weights and a private socket.

## Decision

Give each launch one immutable v1 request template per fixed question set.
The provider selects these by construction. Caller-supplied questions always
take the ordinary route. Each call encodes its state separately and checks
the size of the complete request, even when only state crosses the socket.

Keep the existing worker by default. Allow an opt-in Inspan child linked to
the Unridden Rust library for a compatible Glimmer bundle. The child inherits
the existing lease, cleared environment, device selection and process group.
It serves the library's v1 routes and one private activity route. Both ends
derive the route from the ordered rubric, adapter and compiler versions.
The manifest and the running engine must both advertise the same exact
prefix capability. A conflicting handshake fails startup.

The child owns one prepared handle. The library binds it to the engine
generation, model, native binary, runtime profile and ordered question.
Only the native backend sees rendered tokens. It must compare the actual
prefix tokens before reuse and discard note tokens. A worker replacement
drops the entire cache. A failed evaluation invalidates the handle or
retires the worker. A disconnected caller cannot publish a late label.

## Consequences

Activity labels from the new layout have a separate key including the
worker pin, launch settings and render day. Model identity and weights
remain part of the decision key. The prepared handle contains no answers.
An invocation across a day boundary is stale. There is no automatic retry
or hosted fallback.

The standard build and pinned bundles continue to use v1. Until the Rust
source is available at a portable revision, the linked build is exercised
in a disposable copy by `tests/support/check-unridden.sh`. This keeps a
developer checkout out of the dependency graph of every ordinary build.
