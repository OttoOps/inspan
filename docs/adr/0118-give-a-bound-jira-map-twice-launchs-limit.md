---
status: accepted
date: 2026-12-23
---

# Give a bound Jira map twice Launch's limit

This changes the 6-second budget of
[ADR 0024](0024-epic-preview-before-the-board-row.md) for one case: a Jira map
on a site bound to an upstream under
[ADR 0116](0116-read-jira-through-a-bound-mcp-upstream.md). GitHub epics and
every other Jira map keep it.

## Context

Launch previews a map before the launch goes out, and a person waits on it. A
CLI read of a ticket is one call. A bound read is two, because the second
checks what the first left out. Children are read 8 at a time in both.

We timed mcp-atlassian 0.24.11 over stdio against three public Jira sites, on
different runs:

| Site | Children | Launch took |
|---|---|---|
| Data Center | 5 | 2.2 to 3.9 seconds |
| Cloud | 7 | 3.8 to 4.5 seconds |
| Data Center | 28 | 2.4 to 10.2 seconds |

The connection adds 0.6 to 4.3 seconds, but the service connects its upstreams
when it starts, so a launch rarely pays that. On its slower runs the 28-child
map can't be read in 6 seconds. It loses its last children, and Launch offers no
run.

## Considered options

1. Twice the limit for a bound map, and a message that names the upstream when
   that passes too.
2. The same 6 seconds, with the message only.
3. No limit for a bound map.
4. More reads at once.

## Decision

Chosen option 1. A bound map has 12 seconds, which matches its two calls per
read. That covered the 28-child map on its slowest run, with less than 2 seconds
to spare.

When the limit passes, Launch says it timed out waiting for the upstream by
name, or while the upstream was still connecting. Children already read stay
in the preview, and the ones that timed out hold the rest.

Option 2 fails ordinary maps on a healthy server. Option 3 lets a hung upstream
hold the launch for the length of its own timeout. Option 4 puts more load on a
Jira site the user may not own, and the server may queue the calls anyway.

We'd revisit this if an adapter could read a whole ticket in one call.

## Consequences

- Good: a bound map of 28 children previews in Launch.
- Good: a slow or hung upstream is named, so the user knows what to fix.
- Bad: a launch on a hung upstream waits up to 12 seconds before it goes out.
- Neutral: a larger map still opens as a ticket with a partial preview, and
  `wf.flow.preview` reads it without this limit.
