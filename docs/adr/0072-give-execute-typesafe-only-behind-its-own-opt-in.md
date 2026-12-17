---
status: accepted
date: 2026-12-16
---

# Give execute TypeSafe only behind its own opt-in

## Context

[#1216](https://github.com/OttoOps/inspan/issues/1216) asks for a sandbox
namespace, `typesafe.ask`, so agents can ask Jev a bounded question from
`execute`. [ADR 0068](0068-keep-the-typesafe-key-in-a-reference-and-pin-its-hosts.md)
keeps the key in a reference and pins the client to two hosts, and it left
the client reachable only from service code. A sandbox namespace is the first
host function that spends money with every call and sends `execute` content to
a third party. A user who turns on `typesafe.enabled` for a board feature
hasn't necessarily agreed to let every agent thread do that. The sandbox has
no network access and must not gain a general network primitive.

## Considered options

1. A second switch, `typesafe.sandbox`, that adds a `typesafe` global with one
   fixed operation only while both switches are on. The host function builds
   the request.
2. Expose `typesafe.ask` whenever `typesafe.enabled` is on.
3. Route TypeSafe through `tools.call` like an upstream MCP server.

## Decision

Chosen option 1.

- **Two switches.** `execute` gets the `typesafe` global, and `search` lists
  `typesafe.ask`, only while `typesafe.enabled` and `typesafe.sandbox` are
  both `true`. The host function checks both again on every call, so a reload
  that turns either off stops the next call even in a run that started
  earlier. The config refuses agent access while an enabled upstream is named
  `typesafe`, and a run with such an upstream still running gets no
  `typesafe` global.
- **Content only.** The input is an allowlist: state, questions, model,
  assets, the images and long-context flags, and a shorter timeout. Any other
  field is refused before anything is sent, so the code can't name a URL, a
  header or a key reference. The model must pass the same ID check as the
  config. The host function reads the key through the config's reference and
  sends to the configured host, so the code never sees the key. It checks
  both switches again once the call has a slot, and sends with that same
  snapshot of the config, so a call that gets its slot after access is
  turned off sends nothing.
- **The run's budgets.** The call's deadline is the shortest of the caller's
  `timeoutMs`, `typesafe.timeoutSecs`, and the time left in the run less a
  margin of a quarter of it, at most 250 ms, and it covers the wait for a
  slot. The margin lets the code catch `timeout` and take its fallback. A run
  hands the host at most 8 calls and 32 Mi characters of input JSON at once,
  and the rest wait in the run before their input leaves the sandbox, so a run
  can't pile copies of large inputs onto the host. At most 8 calls are in
  flight at once across all runs. A call waits for its slot inside the run, so
  one still waiting when the run ends is dropped unsent, and one that can't
  get a slot before its deadline throws `timeout`. A call with a slot runs in
  its own task and holds the slot until it ends, so one the code didn't wait
  for still finishes inside its deadline and is counted, and still counts
  against later runs. The result goes through the same output cap as any other
  `execute` result.
- **No wait on T3.** `execute` no longer lists T3's tools before a run.
  Before the T3 catalog is loaded, `t3.<name>` resolves on its first call,
  which lists the tools then, so a TypeSafe-only run sends nothing to T3.
- **No key in an answer.** The client refuses an answer that repeats the key
  anywhere, with `bad_response`, so a reply can't hand the key to the code.
- **Typed errors.** A failure throws an `Error` named `TypesafeError` with the
  client's error `code`, and with `retryAfterMs` for a rate limit, so code can
  branch without parsing messages.

Option 2 grants paid API access to every agent as a side effect of a board
setting. Option 3 would make TypeSafe look like a user-configured upstream,
reachable by qualified name through `tools.call`, with the MCP manager's
connection and catalog paths in front of a plain HTTPS call.

## Consequences

A user who wants agents to use TypeSafe turns on two settings. Agents learn of
the namespace through `search`, so a thread whose run started before the
switch changed sees it on its next run. The `search` and `execute` tool
descriptions add a line about `typesafe` only while both settings are on, so
with agent access off they stay the text the T3 routing eval chose. Adding
another TypeSafe operation to the sandbox, or another field to the input,
needs a change to this allowlist. Letting the sandbox choose a host or headers
would supersede this ADR and ADR 0068.

As shipped, the run's input budget counts the characters of each input's JSON,
so non-ASCII input can hand the host up to three times 32 MiB. A call waiting
in the run leaves only when a call ahead of it ends, so one whose deadline
passes there throws `timeout` late, possibly after the run's own timeout. If a
run ends while the first T3 tool listing is under way, Inspan still waits out
the 30-second retry delay before it lists the tools again, and until then
`t3.<name>` needs the full `t3_` name.
