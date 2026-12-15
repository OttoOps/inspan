---
status: accepted
date: 2026-12-15
---

# Register Inspan over stdio for Codex

## Context

[ADR 0006](0006-retire-t3wf.md) kept Codex on the shell while T3 Code
could only supply thread identity there. In [#118](https://github.com/OttoOps/inspan/issues/118)
the shared Codex app-server could not derive a different HTTP header for
each thread from its process environment.

## Decision

Use T3 Code's per-thread stdio environment for Codex. Register the installed
binary with the argument `stdio` and set `INSPAN_REQUIRE_T3_THREAD=1`.
Without a caller, that registration advertises no tools and rejects direct
calls. The existing skill fallback uses the shell's thread id with
`inspan exec -`. Standalone stdio registrations keep their existing behavior.

## Consequences

Each connection starts a process and shares the SQLite store with the service.
The service still runs the watcher. Two threads on one Codex app-server must
write and read independent values for the same key. The installer and both
update paths use the same TOML edit so a user can skip the workflow skills.
