---
status: accepted
date: 2026-12-04
---

# Read closing pull requests on the reconcile

## Context and problem statement

PRs in progress shows a pull request from a thread inspan did not launch only
when that thread reports it with `wf.pr` or T3 links it to the thread (issue
#607, PR #614). A pull request whose body says `Closes #N` for an issue the
board already knows, opened from a session that T3 links to no known thread,
never reached the board. GitHub knows the link from the other side: each
issue's `closedByPullRequestsReferences` lists the pull requests that close it.

## Decision drivers

- The read runs as the user's own `gh` login and shares the GraphQL budget
  that ADR 0002 sized for the reconcile.
- A board that knows no issue must make no extra call.
- Rows must go through the same caps and owner check as the other loose pull
  requests, and end the same way.

## Considered options

- Reuse flow's open pull request read (`OpenPr.closing_issues` in
  `src/flow_git.rs`)
- A batched issue-side read behind `CodeHost`, on the reconcile tick

## Decision outcome

Chosen: a batched issue-side read behind `CodeHost`, on the reconcile tick.

`CodeHost::closing_prs` takes the issues the board knows: the GitHub issue
of each open ticket and of each board launch still joining, and each issue
New issues shows. A report that an open ticket with no `issue` covers by
label belongs to that ticket. A check sends one owner's
issues, at most 100 of them, taking the other owners and the rest in turn on
later checks. One owner a query keeps the GitHub App routing of
`github::request_scope`, which drops to the user's own login for a batch that
mixes owners. The GitHub host asks, for
every 100 issues, one query that groups them by repository under aliases and
reads each issue's `closedByPullRequestsReferences(first: 10,
includeClosedPrs: false)`. A batch that fails is logged and the others
still count. The reconcile runs it before its pull request read,
so a pull request it finds gets its readiness in the same check. It skips
pull requests the board shows under an open link or an open ticket's
finished worker, which are the thread's live T3 pull requests, and admits the rest with source `closes` through `loose_pr_admit`,
owned by the ticket's thread or the reporter's thread. It reads the board
again after the GitHub call, so an issue dismissed meanwhile adds nothing. A
thread that reports the pull request itself with `wf.pr` takes a `closes`
row over, since GitHub's guess at the owner is weaker than a report. The
reconcile's existing merged and closed path ends the rows, and a reopened
row comes back only while both caps have room. GitLab returns no
closing pull requests for now.

### What it costs on GitHub

Each issue alias holds one connection of up to 10 nodes, so 100 issues need
100 requests, which GitHub prices at 1 point. A live read-only query against
this repository on 2026-12-04 returned a `rateLimit.cost` of 1, and an issue
number GitHub cannot resolve came back as its own `NOT_FOUND` error next to
the other aliases' data. So this read adds at most one query of 1 point to a
check that knows issues, and none to one that does not: 30 points an hour
more at the 2-minute cadence and 6 at the 10-minute one, plus one for each
page-load check, at most one every 30 seconds, as ADR 0002 already allows.
That bound is for this read alone. Each pull request it finds is then
tracked like any other: it joins the reconcile's batched readiness read, one
query for every 100 tracked pull requests, and while a reviewer requests
changes on it, one more query of its own each check for the review threads.
`docs/src/board.md` describes both reads.

The readiness read still batches tracked pull requests across owners, so a
pull request only the GitHub App can read is read with the user's own login
when another owner shares its batch. That is how the reconcile read every
tracked pull request before this change, and changing it is left to its own
issue.

### Consequences

- Good: a pull request that closes a known issue shows within one reconcile,
  whatever thread opened it.
- Good: no extra call on a board that knows no issue.
- Bad: one more `gh` process per check while the board knows issues.
- Bad: a pull request that names its issue only in prose, or uses a closing
  keyword while targeting a branch other than the default, is still not
  found unless someone links it to the issue by hand.
- Bad: past 100 known issues, or with issues under several owners, a pull
  request can wait several checks to be found.
- Neutral: GitLab merge requests that close a GitLab issue are not found yet.

## Pros and cons of the options

### Reuse flow's open pull request read

- Good: no new query where flow already reads a repository.
- Bad: flow reads only the repositories its config and candidates name, so a
  ticket's or a reported issue's repository outside flow is never read.
- Bad: it pages every open pull request in a repository, with bodies and
  files, which costs more than asking the known issues directly.

### A batched issue-side read on the reconcile tick

- Good: it covers every known issue's repository, and its cost follows the
  number of known issues, not the number of open pull requests.
- Bad: a second query per check.

## More information

Issue #607, PR 3 of 4. ADR 0002 sets the reconcile cadence, and ADR 0018 the
`CodeHost` interface.
