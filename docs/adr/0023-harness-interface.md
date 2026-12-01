---
status: accepted
date: 2026-11-30
---

# A harness interface over T3 Code

## Context and problem statement

Epic #434 renames the project to Inspan and stops treating T3 Code as its
identity, so T3 Code becomes the first harness behind an interface. Today the
service reaches T3 Code through `trait T3Client`, a raw MCP tool call. About
forty call sites in twelve modules name a T3 tool, build its JSON input and
read fields out of the JSON that comes back, such as `thread["model"]`,
`driverKind` and `pullRequestCount`. A second harness would have to answer
every one of those calls with T3's tool names and T3's JSON.

This record sets the interface those callers move onto, and how the T3 Code
client becomes its first implementation. Issue #435 lands it in three pull
requests. The first adds the interface, the second moves the read callers
onto it, and the third moves the write callers.

## Decision drivers

- Callers should decide on plain data from any harness, never on one
  harness's JSON. ADR 0018 made the same move for code hosts.
- The existing suites must pass unchanged. They are the proof that moving a
  caller changes no behavior.
- The T3 calls keep the same tools and the same inputs.
- `FakeT3` is also the fake behind the `execute` sandbox's `t3` namespace,
  which agents call directly and which stays on T3's tools.

## Considered options

For the interface:

1. A trait with one method per T3 operation the callers use, such as listing
   threads, launching a thread or sending a message.
2. A trait at the level of each caller's need, such as "launch a ticket" or
   "move a limited thread".
3. Keep `T3Client`, and add typed parsing helpers that each caller runs on
   the JSON.

For the fake:

1. A fake of the new trait.
2. Keep `FakeT3` as a fake T3 server, and run the real T3 Code implementation
   against it.

## Decision outcome

Chosen: interface option 1 and fake option 2.

- **The trait.** `Harness` in `src/harness/` has seven required methods, one
  per operation:
  - `capabilities(search)` lists providers, their models and each model's
    options. It wraps `orchestrator_capabilities`.
  - `list_projects(cursor, limit)` and `list_threads(query)` return a page of
    projects or threads.
  - `read_thread(read)` returns the thread with its recent items and runs.
  - `launch_thread(launch)` starts a thread in a project or as a scratch
    thread, with a model selection and an optional first message.
  - `send(message)` sends a message that runs now or waits in the queue.
  - `organize(thread, action)` settles, unsettles or archives a thread.
- **Optional methods.** Three more methods have defaults that return
  `HarnessError::Unsupported`. `features()` advertises which ones a harness
  implements:
  - `interrupt` stops a thread's run.
  - `configure` and `transfer` together move a thread for a pool. `transfer`
    forks a thread into a new one, and `configure` sets the new thread's
    model.
- **How callers degrade.** A caller checks `features()` before it relies on
  an optional method. With `pool_moves` off, the pools never move a limited
  thread, and a pool set to move automatically offers no move. With
  `interrupt` off, stopping a thread reports that the harness cannot stop
  it, and leaves the thread running. #435's third pull request moves the
  callers onto these checks.
- **The types.** The adapter turns T3's JSON into `Capabilities`, `Provider`,
  `Model`, `Project`, `Thread`, `ThreadRead`, `Item`, `Run` and `Launched`.
  Between them they cover every field today's callers read. A field T3 may
  leave out or send as null is an `Option`, so a caller can still tell
  "absent" from "false" or "zero", as `thread_is_stopped` does. A missing
  required id, or a field of the wrong type, fails the call with
  `HarnessError::Malformed`. Page cursors are opaque strings. T3 sends
  integers, and the T3 Code adapter converts them both ways.
- **Errors.** `HarnessError` keeps `T3Error`'s `Tool` and `Unavailable`
  kinds and its `is_not_found`, and adds `Unsupported` and `Malformed`.
- **The T3 Code implementation.** `T3CodeHarness` wraps the existing
  `T3Client`. It sends the tools and inputs the callers send today.
- **The fake.** `FakeT3` stays a fake T3 server, and the tests run
  `T3CodeHarness` against it. Issue #435 proposed making `FakeT3` a fake of
  the trait, but that fake would skip the adapter, which is the code under
  change. The suites also set T3 JSON and assert on T3 tool calls and
  arguments.
- **The config key.** `harness` names the implementation the service runs.
  The default, and today the only value, is `t3code`. The validator rejects
  any other value. The key is restart-only and joins the three keys of
  ADR 0009, because the harness owns the connection and the service builds
  it once, at start. The shown config leaves the key out while it holds the
  default.
- **Outside the boundary.**
  - The `execute` sandbox's `t3` namespace stays on `T3Client`. It holds the
    tools agents call, and `src/app.rs` keeps its tool cache, its deny list
    and the launch hook that records a child thread. It passes T3's own
    tools through by name, so no harness method sits behind it.
  - The CLI commands in `src/main.rs` that build `t3.orchestrator_capabilities`
    scripts and send them to the service's `execute` move to a service route
    in a later pull request.
  - `list_thread_pull_requests` reads T3's record of a thread's pull
    requests. It is not in the method set. The boundary test in #435's third
    pull request covers tools named `t3_*` and `orchestrator_capabilities`.

Interface option 2 would put workflow logic inside each harness, so a second
harness would copy it. Option 3 leaves T3's tool names in every caller.

### Consequences

- Good: callers can decide on typed data, and a second harness implements one
  trait to reach them all.
- Good: the existing suites cover the T3 Code adapter end to end once the
  callers move.
- Bad: the types serialize with T3's field names, which lets the board take a
  typed thread unchanged but leaves a second harness mapping its own data
  onto T3's names.
- Bad: a T3 response with a wrong type in a typed field now fails the whole
  call. A raw read only lost that one field.
- Neutral: until #435's second and third pull requests land, the callers
  still use `T3Client` and the harness has no callers outside its tests.
