---
status: accepted
date: 2026-12-16
---

# Read Jira through an approved agent connector

## Context

[ADR 0067](0067-read-jira-through-the-users-jira-cli.md) reads a Jira
ticket through the user's own jira-cli, named per site in `trackers.sites`.
Some installations expose Jira only through a connector the agent's harness
has approved, such as Atlassian's remote MCP server, and give the service no
CLI or token of its own. For those sites a read ends `noAccess`, and a Jira map
run ([#1201](https://github.com/OttoOps/inspan/issues/1201)) can't see its
tickets. [#1202](https://github.com/OttoOps/inspan/issues/1202) asks for a
read through the agent's connector, with a bounded answer tied to the ticket
and site it asked about, kept across a service restart, and with no tracker
credential in config, prompts, logs or stored runs.

The service can't call the connector itself: its sign-in lives in the agent's
harness. An agent can, from a thread that has the connector. So the read has
to become a request the service makes and an agent answers later.

## Considered options

1. Store a read request, wake the ticket or watcher thread that needs the
   read, and take its answer through a new `wf` call, `wf.jira.answer`.
2. Have the service call the connector's MCP server as an upstream.
3. Have the agent push tickets into the service unasked, through a general
   `wf` call that stores any ticket it reads.

## Decision

Chosen option 1.

- **When it asks.** A read with no service access, for any reason ADR 0067
  reads as `noAccess` (no `trackers.sites` entry, a config file that can't be
  read, or a login that can't be told apart from another site's), and made on
  behalf of a thread, asks that thread. A config file that names another
  server stays `wrongSite` and asks no one, so the mistake stays visible. A
  read made on behalf of no thread, or of a thread with no open link, asks no
  one and stays `noAccess`.
- **The request.** The service stores the request in its database, in a
  `jira_requests` table: an id (`jr-<n>`, never reused), the site, the key,
  the browse URL, the thread it asked and when. It holds no credential. A
  ticket has at most one open request, whichever thread asked first, and the
  service holds at most 256. The thread gets an `[inspan reply from=inspan]`
  wake that names the request, the ticket and its site, the call to answer
  with and the bound. Until the answer comes, the read is `inaccessible` with
  the new reason `requested`, or `stale` with that reason when an earlier
  connector answer is kept, and carries the request's id. Neither counts as
  done.
- **The answer.** `wf.jira.answer({ request, ref, site, issue | httpStatus |
  error })`. The service accepts it only from the thread the request asked,
  only when `ref` names the request's ticket on its site and `site` is the
  request's site, and only when `issue` is at most 1 MiB as JSON, the bound
  `mem.set` already uses. It refuses anything else with a reason
  (`malformed`, `tooLarge`, `unknownRequest`, `notAsked`, `wrongSite`,
  `wrongRef`), applies nothing, and leaves the request open. An accepted
  answer closes the request and goes through the same judging as a CLI read:
  `issue` is Jira's REST answer, an answer for another key is `moved`, a
  `httpStatus` of 401 or 403 is `denied` and 404 `missing`, and `error` is
  `noConnector` (read as `noAccess`) or `failed` (read as `unreachable`).
- **Sites.** The service can't see where a connector read from. It checks the
  answer's `self` URL when there is one and reads a site other than the
  request's as `wrongSite`, except Atlassian's API gateway
  (`api.atlassian.com/ex/jira/<cloud id>`), through which Atlassian's own
  connector answers for every Cloud site. An answer with no `self` URL is
  taken as from the request's site, because connectors that reshape Jira's
  answer drop it. Past that it trusts the asked agent's word for the site,
  the same way it trusts the user's CLI config for it.
- **What it keeps.** The read an answer makes, in memory, for 5 minutes, and
  it serves that read to any caller in that time. After that the next read on
  behalf of a thread asks again, and serves the last good answer as `stale`
  meanwhile. A read through the CLI drops a kept connector answer, as ADR
  0067 drops a kept CLI answer when access changes. The answer itself is
  never logged or stored, and a failure's text is fixed, never the
  connector's.
- **Restarts.** On its first watcher pass after it starts, the service sends
  every open request again, with a line saying it restarted, and drops a
  request whose thread's link has closed. It tracks which requests it has
  sent in memory only, so a restart is exactly what makes it send again.

Option 2 needs the service to hold and renew the connector's sign-in, which
is what [ADR 0067](0067-read-jira-through-the-users-jira-cli.md) rejected for
Atlassian's MCP server, and the approval belongs to the agent's harness, not
to the service. Option 3 has no request to tie an answer to, so nothing stops
an answer for one ticket or site from being stored as another's, and nothing
bounds what the service is asked to keep.

## Consequences

- Good: a site the service can't reach still reads, through the access the
  user already approved for the agent, with no credential in Inspan.
- Good: an answer can only fill the request it names, from the thread it
  asked, for the ticket and site it asked about.
- Good: a request survives a restart, and a ticket waiting on one never
  counts as done.
- Bad: a connector read takes an agent turn, so a read is `requested` until
  the agent answers, and a caller reads again to see the answer.
- Bad: the service takes the agent's word for which site it read, beyond the
  `self` check.
- Bad: a kept answer is up to 5 minutes old while it reads as `complete`;
  `fetchedAt` says how old.
- Bad: a thread that never answers holds its ticket's request until its link
  closes, and no other thread is asked meanwhile.
- Neutral: `wf.jira.answer` is a new `wf` call, an addition to the `wf`
  protocol. Nothing calls the read yet; map discovery, planning and refresh
  ([#1203](https://github.com/OttoOps/inspan/issues/1203) to
  [#1206](https://github.com/OttoOps/inspan/issues/1206)) will.
