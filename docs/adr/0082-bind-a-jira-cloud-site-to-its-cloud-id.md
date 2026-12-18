---
status: accepted
date: 2026-12-18
---

# Bind a Jira Cloud site to its cloud id

This supersedes the Sites bullet of
[ADR 0068](0068-read-jira-through-an-approved-agent-connector.md) for answers
that name an Atlassian cloud id. The rest of ADR 0068 stands, and so does the
rest of that bullet.

## Context

ADR 0068 lets an agent answer a Jira read (`jr-`) or search (`js-`) request
through its approved connector. Atlassian's own connector answers through the
API gateway, so an issue's `self` URL reads
`https://api.atlassian.com/ex/jira/<cloud id>/rest/api/...`, not the site's
own host. The service had no map from cloud id to site, so it took any cloud
id for any `*.atlassian.net` site.

[#1253](https://github.com/OttoOps/inspan/issues/1253) shows what that costs.
An agent whose connector reaches two Cloud tenants that share a project key
can read or search the wrong one. The service keeps that answer under the
requested site and builds its browse URLs there. A search that comes back
empty from the wrong tenant reads as `complete` with no candidates, so a map
run sees a map with no children.

Every Jira Cloud site publishes its cloud id at
`https://<site>/_edge/tenant_info`, with no sign-in. The answer comes from
the site's own host over TLS, so it is the site's word, not the agent's.

## Considered options

1. Look the cloud id up from the site's `tenant_info` the first time an answer
   names one, keep it in the database, and check every cloud id an answer names
   against it.
2. Have the user name each Cloud site's cloud id in config.
3. Take the first cloud id an agent answers with for a site, and hold later
   answers to it.

## Decision

Chosen option 1.

- **The binding.** The service keeps one cloud id per Cloud site in a
  `jira_cloud_ids` table, shared by every process on the database and kept
  across a restart. It learns the cloud id from
  `https://<site>/_edge/tenant_info` (https only, no redirects, a 5-second
  deadline, at most 4 KiB) the first time an answer for that site names a
  cloud id. A Cloud site is one ADR 0068 already names: an `*.atlassian.net`
  host with no port and no path.
- **What an answer names.** An answer names a cloud id through a gateway
  `self` URL on its issue, or on any issue of a search, or through a new
  `cloudId` argument to `wf.jira.answer`. The service accepts the answer only
  when every cloud id it names is the site's bound cloud id. A cloud id that
  differs from the binding makes the service look the site up once more, so a
  site that Atlassian moved to a new cloud id rebinds. The answer is then
  checked against the binding the site gave.
- **Refusals.** A cloud id that isn't the site's is refused as `wrongSite`. A
  cloud id on a site that is not a Cloud site is refused as `wrongSite`, as a
  gateway `self` URL already was. When the service can't learn the site's
  cloud id at all, the answer is refused as the new reason `unverifiedSite`.
  A refusal applies nothing and leaves the request open, so the ticket stays
  `requested` and never counts as done. The agent can answer again later, or
  with `self` URLs on the site itself.
- **An empty search.** An empty search names no issue, so nothing in it shows
  which tenant ran it. On a Cloud site, an empty search with `isLast: true`
  is `complete` only when its answer carries a `cloudId` that matches the
  binding. Without one, the service takes the answer as `partial` with a
  `candidates` gap. A search with issues needs no `cloudId`: each candidate
  is read again before it counts as a child (ADR 0072), and that read is
  checked here too.
- **Unchanged.** An answer whose `self` URLs are on the site itself, or that
  carries no `self` URL and no `cloudId`, is checked as ADR 0068 says, with no
  lookup. Sites that are not Jira Cloud never look anything up, and an empty
  search there stays `complete`.
- **The wake.** A request for a Cloud site asks the agent to add `cloudId`,
  the cloud id its connector used. Atlassian's connector takes the cloud id
  as an argument to its Jira calls, so the agent already has it.
- **Kept answers.** Answers kept for a Cloud site before this check ran are
  dropped on the next read or search, which asks again. The kept answer's
  shape rises to 2, and a Cloud site needs that shape; other sites keep the
  shapes they had, so their kept answers stand.

Option 2 adds a setting most users would never fill in, and a connector-only
site has no `trackers.sites` entry to put it on. Option 3 is trust on first
use: if the first answer comes from the wrong tenant, the binding holds every
later answer to that wrong tenant, which is the failure this ADR closes.

## Consequences

- Good: an answer from another Cloud tenant can't be stored as the requested
  site's, even when both tenants share a project key.
- Good: an empty search from an unknown tenant can't mark a map as having no
  children.
- Good: the binding comes from the site's own host, not from the agent, and
  one lookup per site serves every process and survives a restart.
- Bad: the service now makes one unauthenticated https request to each Cloud
  site whose answers name a cloud id, and once more whenever an answer names a
  different one. That reveals to Atlassian that this machine looked the site
  up.
- Bad: where the service can't reach `*.atlassian.net`, gateway answers and
  answers with a `cloudId` are refused until it can, and an empty Cloud search
  can't be `complete` unless the agent answers with `self` URLs on the site.
- Bad: answers kept for Cloud sites before this change are asked again once.
- Neutral: `cloudId` and `unverifiedSite` are additions to the `wf.jira.answer`
  protocol. An answer without `cloudId` still works as before, except for an
  empty Cloud search.
