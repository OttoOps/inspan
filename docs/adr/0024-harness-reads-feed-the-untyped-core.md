---
status: accepted
date: 2026-11-30
---

# Harness reads feed the untyped core as serialized types

## Context and problem statement

ADR 0023 put T3 Code behind the `Harness` trait, and #435's second pull
request moves the read callers onto it: capabilities, the project list, the
thread list and thread reads. Most callers read a few fields and can read
them off the typed result. Three layers cannot, because they take a JSON
document and the existing suites call them with one:

- the pool core (`pools::choose`, `pools::check_members`,
  `config_edit::check_members`), which integration tests call with a
  capability document they build,
- the slot resolver (`slots::merge_caps`, `slots::model_offers` and the
  `Caps` it resolves against),
- the board's live-thread cache, its project views and its model views,
  which merge, cache and show thread and project JSON.

ADR 0023 also made a missing required field fail the whole call. The suites
and real T3 send some records without ids that no caller reads: a background
task with no `taskId`, a run with no `runId`, a pull request with no `url`,
an item with no `type`, a provider with no `driverKind`.

## Decision drivers

- The existing suites pass unchanged.
- No caller outside `src/harness/` names a T3 tool.
- A wrong or missing field in one record should not hide the rest of a
  thread or a capability list, where the old raw reads only lost that field.

## Considered options

1. Type the pool core, the slot resolver and the board views as well.
2. Keep those layers on JSON, and feed them the typed result serialized
   with T3's field names.

## Decision outcome

Chosen: option 2.

- **Serialized results.** `harness::to_json` serializes a typed result.
  Callers that only read fields use the typed result. The pool core, the
  slot resolver and the board views get `to_json` of it. The types serialize
  with T3's field names, as ADR 0023 set, and leave out absent optional
  fields, so the document has the shape the raw reads saw. `Project`
  serializes its repository as T3's `repositoryIdentity`, with
  `locator.remoteUrl`, and gains `webUrl`, which the board reads.
- **Required fields.** A missing field fails a result as `Malformed` only
  when it is the id of the thing the result describes: a thread's
  `threadId`, a project's `id`, a provider's `providerInstanceId`, a
  model's or option's `id`, a launch's `threadId`, or the capability list's
  `providers`. A field of the wrong type still fails the result, as ADR 0023
  set. A provider's `driverKind`, a background task's `taskId`, a run's
  `runId`, a pull request's `url` and an item's `type` default to empty when
  missing or null. All but the item's `type` serialize absent when empty,
  and the `type` serializes as `""`. A null list of items or runs reads as
  empty. Callers that need one of these fields skip a record without it, as
  the raw reads did.

Option 1 would change the signatures the suites call, which the drivers
rule out, and would move logic that is not about T3 in the same pull
request.

### Consequences

- Good: no read-side T3 tool name remains outside `src/harness/`, and every
  existing test passes unchanged.
- Good: a thread or capability list with an odd record still reads.
- Bad: the pool core, the slot resolver and the board views still index
  JSON by T3's field names. A second harness reaches them only through the
  typed results, so the names are this codebase's, not T3's, but typing
  those layers stays open work.
- Bad: fields T3 sends that the types do not carry no longer reach those
  layers. No caller reads them today.
