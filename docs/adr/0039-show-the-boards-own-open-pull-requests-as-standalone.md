---
status: accepted
date: 2026-12-04
---

# Show the board's own open pull requests as standalone

## Context and problem statement

PRs in progress shows a pull request from outside a worker only when
something ties it to an issue the board knows: a `wf.pr` report from a thread
that reported one, a T3 link to such a thread, or a closing reference
(ADR 0037). A pull request with no issue, opened from a session inspan did
not launch, never reaches the board. PR #638 had an unresolved review finding
and needed an approval, and the board showed neither the pull request nor a
card for it (issue #644).

## Decision drivers

- The read runs as the user's own `gh` login and shares the GraphQL budget
  that ADR 0002 sized for the reconcile.
- Only pull requests the board's user or its agents opened belong on the
  board, not every open pull request in a watched repository.
- Agent pull requests here are authored by the GitHub App's bot
  (`app/<slug>`), not by the user.
- Rows must go through the same caps, readiness, cards and retirement as the
  other loose pull requests, and give way to a thread that claims them.

## Considered options

- GitHub search, `is:pr is:open author:<user> author:app/<slug>` over the
  watched repositories
- Reuse flow's open pull request read (`FlowOpenPrs` in `src/flow.rs`)
- A batched per-repository read of open pull requests behind `CodeHost`, on
  the reconcile tick, filtered by author

## Decision outcome

Chosen: a batched per-repository read behind `CodeHost`, on the reconcile
tick, filtered by author.

`CodeHost::open_changes` takes `owner/name` repositories and returns each
open pull request with its URL, title and author. The GitHub host asks one
query with one alias per repository, reading
`pullRequests(states: OPEN, first: 100, orderBy: UPDATED_AT DESC)` with each
node's `number`, `url`, `title` and `author { __typename login }`. GitLab
returns none for now. The watched repositories are the flow's
(`watched_repos`, over `resolve_repos`): `flow.repos`, else the T3 projects'
GitHub repositories, with `includeRepos` and `excludeRepos` applied. A check
sends one owner's repositories, at most 50, taking the other owners and the
rest in turn on later checks, so `github::request_scope` keeps that owner's
GitHub App routing.

The board's authors are read once and kept: the viewer of a query with no
repository scope, which runs as the user's own `gh` login, and, with
`githubApp` set, the App's slug from `GET /app` under the App's JWT. GitHub
names an App's bot in GraphQL as a `Bot` whose `login` is the slug. A `User`
author must match the viewer and a `Bot` author the slug, so a user named
like the bot, or a bot named like the user, does not count. The slug is read
again when the App's settings change or an earlier read failed.

The read runs after the closing pull requests read and before the readiness
read, so a pull request it finds gets its readiness in the same check. It
skips every pull request a ticket, a worker or any open link shows, and every
pull request that already has a loose row. The same query also reads the
current name of each of that owner's repositories, up to 50, that a claim or
an open loose row holds a pull request under, so a pull request held under a
renamed repository's other name is not taken twice. These name reads do not
choose the query's credentials, which follow the watched repositories alone,
and a name the credentials cannot read is left unread. A found pull request
whose number such a name holds waits for a later check while that name stays
unread. Repositories moved to another owner are not matched this way. The
rest become rows with source
`standalone`, no thread and no issue, admitted through `loose_pr_admit` under
their own cap of 50, within the board's 200. A standalone row yields to a
thread: a `wf.pr` report, a T3 link to a thread that reported an issue, or a
closing reference replaces it, even one held under the repository's other
name, and a ticket, worker or link that comes to show its pull request drops
it and resolves its cards. The reconcile's
existing merged and closed path ends the rows, and the next read that finds
one open again reopens it. Its conflict and failing-check cards go on the
board with no ticket, since no ticket works it.

### What it costs on GitHub

Each repository alias holds one connection of up to 100 nodes, so 50
repositories need 50 requests, which GitHub prices at 1 point. A live
read-only query against this repository on 2026-12-04 returned a
`rateLimit.cost` of 1. So this read adds one query of 1 point to a check
that has a watched repository and none to one that has not: 30 points an
hour more at the 2-minute cadence and 6 at the 10-minute one, plus one for
each page-load check, as ADR 0002 already allows. The viewer read and the
App's `GET /app` run once, and `GET /app` spends the App's REST budget, not
the user's. Each pull request it finds then joins the readiness read like
any other tracked pull request.

### Consequences

- Good: an open pull request you or the agents opened shows within a few
  reconciles, with its readiness and cards, whatever opened it.
- Good: no extra call on a board with no watched repository.
- Bad: one more `gh` process per check while the board watches a repository.
- Bad: past 50 repositories, or with repositories under several owners, a
  pull request can wait several checks to be found.
- Bad: a repository with more than 100 open pull requests shows only the
  100 updated most recently, so an older one of yours can be missed.
- Bad: a pull request waits for as long as a repository of the same owner
  that the board cannot read holds a pull request with its number.
- Neutral: GitLab merge requests are not found this way yet.

## Pros and cons of the options

### GitHub search

- Good: the forge filters by author, so the answer holds only the board's
  pull requests.
- Bad: search results lag the repository by up to a minute or more, and the
  search API has its own, smaller rate limit.
- Bad: the `author:` qualifier for an App bot and the way several `author:`
  qualifiers combine are less well documented than a repository read.

### Reuse flow's open pull request read

- Good: no new query where flow already reads a repository.
- Bad: the reconcile reads flow only while the flow queue is on, so a board
  without it would never find these pull requests.
- Bad: it pages every open pull request with bodies and files, which costs
  more than a title and an author.

### A batched per-repository read on the reconcile tick

- Good: it is current, works with the flow off, and its cost follows the
  number of watched repositories.
- Bad: the author filter runs in inspan, so the read carries other people's
  pull requests too.

## More information

Issue #644. ADR 0002 sets the reconcile cadence, ADR 0018 the `CodeHost`
interface, ADR 0037 the closing pull requests read, and ADR 0029 the agents'
GitHub App.
