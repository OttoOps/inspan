---
status: accepted
date: 2026-12-23
---

# Read Jira through a bound MCP upstream

This supersedes the rejection of an upstream MCP server in
[ADR 0067](0067-read-jira-through-the-users-jira-cli.md) (option 3) and
[ADR 0068](0068-read-jira-through-an-approved-agent-connector.md) (option 2),
for a site whose `trackers.sites` entry names an upstream. For such a site it
also supersedes ADR 0067's consequence that Inspan holds no Jira credential,
and its rule that every `trackers.sites` entry has a CLI login to compare. The
rest of both ADRs stands, and so does every site without that entry.

## Context

Some users already run a Jira MCP server as an Inspan upstream and have no
jira-cli. Their sites read only through an agent's connector, which takes an
agent turn and can't answer a preview or a start that has no thread yet
([#1608](https://github.com/OttoOps/inspan/issues/1608)).

ADR 0067 turned upstreams down for two reasons. Atlassian's remote server
covers Cloud only, and the community servers that reach Server and Data Center
need an API token in Inspan's upstream config. These users have already made
that second choice, and upstream config takes `${file:...}` and `${env:...}`
references, so the token stays out of the config file. ADR 0068 turned
upstreams down because a connector's sign-in lives in the agent's harness. An
upstream's sign-in lives in its own `upstreams` entry, where the service can
use it.

The open question was whether an answer can be trusted. An MCP tool rewrites
Jira's REST answer as text for a model, and a map run launches work based on
what a ticket doesn't list. We ran
[mcp-atlassian](https://github.com/sooperset/mcp-atlassian) against public
Server, Data Center and Cloud sites and read its source. It:

- leaves a field out of an answer when it is empty and also when it couldn't
  read it, so "no blockers" and "blockers unknown" look alike
- turns a description into Markdown in `jira_get_issue`, which can change
  code blocks and lists
- flattens a Cloud description to plain text in `jira_search`, losing headings,
  lists and code
- hides links to other projects when `JIRA_PROJECTS_FILTER` is set

## Considered options

1. Name an upstream and an adapter per site. The adapter knows one server's
   tools. A read it can't prove whole never counts as `complete`.
2. Accept any upstream that offers a tool that looks like a Jira read, with the
   field mapping in config.
3. Try the CLI first and fall back to the upstream, or the reverse.

## Decision

Chosen option 1.

- **One reader per site.** A `trackers.sites` entry has either `cli` and
  `config`, or `upstream` and `adapter`. An entry with keys from both, with
  only one of the second pair, or with an upstream that `upstreams` doesn't
  list is a config error. A bound site reads only through its upstream. It
  never runs a CLI and never asks an agent, whatever the upstream answers.
- **CLI sites are unaffected.** A bound entry has no CLI login, so the login
  check of ADR 0067 skips it.
- **The first adapter is `mcp-atlassian`**, for versions 0.24.8 to 0.24.11.
  It calls `jira_get_issue` and `jira_search` and nothing else, through the
  upstream's own `allow` and `deny` lists. It passes `update_history: false`,
  so a read never lands in the account's recent issues. The protocol doesn't
  carry the package's version, so the adapter checks each tool's input schema
  for the arguments it sends, and each answer for the shape it knows.
- **A read is two calls.** `jira_get_issue` gives the fields. A `jira_search`
  then checks them. It asks for the issue by id and, when the first answer
  showed none, for issues it links to, for its subtasks, and for an empty
  description. Only an answer that holds the issue alone proves the missing
  fields are empty. A missing parent goes unchecked, because mcp-atlassian
  passes Jira's `parent` on as it came. Both calls must show the same `updated` time. If they
  don't, the adapter reads once more, and a second mismatch leaves the read
  `partial`.
- **Descriptions.** On Server and Data Center the adapter takes the wiki markup
  `jira_search` returns, which is Jira's own. On Cloud it converts the HTML
  that Jira renders into the text form ADR 0067 makes from Atlassian Document
  Format. The description is a gap when the HTML has a tag, entity or nesting
  the adapter doesn't know, or when the converted text lacks an issue key or a
  dependency word that the plain text has.
- **Search.** The adapter asks for the backlinks and the map itself, 50 at a
  time in key order, and pages by asking for keys after the last one. The
  bounds of ADR 0069 stay. A search that doesn't return the map can't show it
  reached the project, so it is `partial`.
- **Site.** Each answer's REST URL must be on the site, context path included.
  An answer through Atlassian's API gateway counts only for the cloud id bound
  to the site under [ADR 0085](0085-bind-a-jira-cloud-site-to-its-cloud-id.md).
- **Verdicts.** The verdicts of ADR 0067 stay. A tool the filters or the
  upstream's OAuth sign-in leave out, an upstream that isn't running or needs a
  login, an unsupported schema and `JIRA_PROJECTS_FILTER` read as `noAccess`.
  HTTP 401 and 403 from Jira read as `denied`.
  An outage, a timeout or an answer in an unknown format reads as
  `unreachable`, or `stale` when memory holds an earlier read. The detail names
  the cause in fixed words and never quotes the upstream.

Option 2 asks each user to work out where their server drops a field, and a
wrong mapping reads as a ticket with no blockers. Option 3 makes a ticket's
answer depend on which reader was up, and can switch accounts between two reads
of one map.

We'd revisit this if mcp-atlassian returned Jira's REST answer unchanged, or if
Atlassian's own server covered Server and Data Center.

## Consequences

- Good: a site with an upstream reads with no jira-cli, no agent turn and no
  thread, on Cloud, Server and Data Center.
- Good: a field the upstream dropped makes the read `partial`, so a map run
  never launches a child whose blockers are unknown.
- Bad: each read costs two upstream calls, or four when the ticket changes
  between them.
- Bad: Inspan resolves the upstream's token at connect time and passes it to
  the upstream, as it does for every upstream.
- Bad: some Cloud descriptions never read in full. Of 3,339 public ones, 34 had
  HTML the adapter can't read and 6 lost a key or a dependency word. The rest
  gave the map references the CLI's text gives.
- Bad: Cloud renders a code block whose language it doesn't know like one with
  no language. A Flow block kept in such a block reads as a real one here,
  while the CLI treats it as code.
- Bad: versions 0.24.1 to 0.24.7 hide links under `JIRA_PROJECTS_FILTER` with
  no sign of it, and the adapter can't tell those versions apart. The docs name
  the versions and say to leave the filter unset.
- Bad: a new mcp-atlassian version that changes an answer's shape stops every
  read of the site until someone updates the adapter. The read's `detail` names
  the upstream and the tool.
- Neutral: a change of `upstreams` needs a restart, while `trackers` reloads.
  A site bound to an upstream added since the start reads as `noAccess` until
  the restart.
- Neutral: another server needs its own adapter in code.
