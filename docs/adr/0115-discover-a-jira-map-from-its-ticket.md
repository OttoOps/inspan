---
status: accepted
date: 2026-12-23
---

# Discover a Jira map from its own ticket

This extends
[ADR 0068](0068-read-jira-through-an-approved-agent-connector.md),
[ADR 0073](0073-preview-a-jira-map-run-from-its-graph.md) and
[ADR 0078](0078-offer-a-jira-map-run-from-launch.md). Their decisions stand:
the preview, the start, Launch and the board still ask no agent.

## Context

On a site the service reaches only through an agent's Jira connector, a map
could not get its first run
([#1606](https://github.com/OttoOps/inspan/issues/1606)). A run needs a
preview, a preview reads only answers stored in the last 5 minutes, and only
the background refresh of an active run asked an agent for them. The map's
ticket could read every child through its own connector, but nothing let it
hand those reads to the service.

Two more gaps showed up on the way. A stored failure is served for 5 minutes
like a good answer, so fixing a permission and trying again changed nothing.
And a user's approval can take longer than 5 minutes, after which the start
finds nothing to read.

## Considered options

1. Add `wf.flow.discover({ epic })`, which reads the map's graph on behalf of
   the ticket that calls it and reports progress.
2. Let `wf.flow.preview` ask the calling thread for what it can't read.
3. Let the ticket push the issues it read, without a request.
4. Ask the ticket's thread in the background as soon as Launch opens it.

## Decision

Chosen option 1.

- **Who may call.** Only the open board ticket whose issue is the map, by site
  and key, the rule a run's refresh uses to pick the thread it asks. The reads
  carry that link's binding, so a thread that rejoins as other work is not
  asked. Any other caller gets an error before anything is asked.
- **Same reads, same requests.** Discovery builds the graph the preview and
  the refresh build. A read or search the service has no access for becomes
  the `jr-` or `js-` request of ADR 0068, with its checks, its one open
  request per ticket and its resend after a restart. Discovery stores nothing
  of its own, so calling it again is how a caller sees progress, and a restart
  loses none.
- **Rounds.** The graph is read in layers: the map, then its search and the
  children it lists, then children only the search found. Each call returns
  what was read, what is still asked and what failed, and `next` says what to
  call.
- **Retry is explicit.** A call without `retry` reports a stored failure. With
  `retry: true` it marks each stored answer on this map that is not complete
  as expired, and asks again. The last good answer stays and is served as
  `stale` meanwhile. Asking again on every call would let an agent loop on a
  refusal without the user hearing of it.
- **No approval.** Discovery starts no run, launches no child and raises no
  card. It returns `membershipConfirmed` but no `membership`, so an approval
  can come only from a preview the user saw.
- **Late approvals.** The ticket discovers again and starts with the approved
  `membership`. The start keeps its own checks and refuses a map that gained
  or lost a child.

Option 2 makes a call documented as read-only wake threads, and the board uses
the same planner with no thread to ask. Option 3 was rejected in ADR 0068:
with no request, nothing ties an answer to a ticket and site. Option 4 spends
an agent's turns on every plain Jira ticket, and Launch can't tell which are
maps. An MCP server the service calls itself is
[#1608](https://github.com/OttoOps/inspan/issues/1608).

## Consequences

- Good: a map on a connector-only site gets the preview and the run a CLI
  site gets, with no credential in Inspan and no `trackers.sites` entry.
- Good: the caller learns which read failed, why, and how to ask again.
- Bad: discovery takes up to three rounds of agent turns, and a large map can
  outlast the 5 minutes. A later round then asks again for what expired.
- Bad: when another thread was asked first for a child, its answer wakes only
  that thread. The result names it, and the caller has to call again.
- Neutral: Launch still opens a map on such a site as a plain ticket with no
  run card. The ticket makes the offer.
