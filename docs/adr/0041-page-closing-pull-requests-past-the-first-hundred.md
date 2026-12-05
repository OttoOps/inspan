---
status: accepted
date: 2026-12-05
---

# Page closing pull requests past the first hundred

## Context and problem statement

ADR 0037 reads each known issue's `closedByPullRequestsReferences(first: 10,
includeClosedPrs: false)` and never pages it, and `learn_closing_prs` drops
the pull requests a ticket or worker already shows only after that read. On an
issue with more than 10 open closing pull requests, where the board already
shows the first 10, the rest never reach PRs in progress, even while the
thread's cap of 10 loose rows has room. Issue #667 reports it.

## Decision drivers

- The read runs as the user's own `gh` login and shares the GraphQL budget
  that ADR 0002 sized for the reconcile, as ADR 0037 accounts.
- The host does not know which pull requests the board shows, so it cannot
  size a page to the cap plus the pull requests the board shows.
- A connection that keeps reporting another page must not hold up a check.
- GitHub lists merged pull requests in the connection even with
  `includeClosedPrs: false`, so a page holds merged references beside the
  open ones, and only the open ones reach the board.
- The GitHub App routing of `github::request_scope` picks credentials from the
  repositories a query names, so a page that names fewer repositories than the
  first one can switch from the user's login to the App.

## Considered options

- Raise `first` to cover the per-thread cap plus the pull requests the board
  shows, with no paging
- Page with `first: 10`, following each full page
- Read 100 a page, and page only an issue whose page is full

## Decision outcome

Chosen: read 100 a page, and page only an issue whose page is full.

Each issue alias asks for `closedByPullRequestsReferences(first: 100,
includeClosedPrs: false)` with `pageInfo { hasNextPage endCursor }`. After a
batch reads, the host asks again for the issues whose connection has another
page, from their `endCursor`, in one query that holds only those issues. That
query still names every repository of the batch, so `request_scope` gives each
page the same scope as the first page. The service's `gh` still mints the App
token for each query, so a mint that fails on one page and succeeds on the
next runs those pages as different identities. A pull request skipped that way
waits for the next check, which reads every issue from its first page again.
The read stops when no issue has another page, or when an issue has had 5
pages, which is 500 closing references, open or merged. A later page that fails
is logged, and the pull requests the earlier pages found still count. This supersedes ADR 0037's `first: 10` with no paging, and the rest of
ADR 0037 stands.

### What it costs on GitHub

GitHub prices a query by the number of connections it asks for, and the page
size does not change that count. Each issue alias is still one connection, so
100 issues still need 100 requests, which GitHub prices at 1 point. A live
read-only query against this repository on 2026-12-05 asked 100 issue aliases
at `first: 100` with `pageInfo` and returned a `rateLimit.cost` of 1, the same
as at `first: 10`. The node limit is far off, since 100 issues of 100 nodes
each is 10,000 nodes against GitHub's limit of 500,000.

The first page costs what ADR 0037 accounts. Each later page is one more query
of 1 point, and it runs only for an issue with more than 100 closing
references, open or merged, so a batch spends at most 4 more queries a check.
A board with no such issue spends nothing more. The only other cost is a larger response for
an issue that has many closing references.

### Consequences

- Good: an issue's open closing pull requests reach the board up to the
  thread's cap of 10, however many of them the board already shows, while the
  issue has 500 closing references or fewer.
- Good: a board whose issues each have 100 closing references or fewer makes
  no extra query.
- Bad: a token mint that fails between two pages of one check can run them as
  different identities, so a pull request only one of them sees can wait one
  more check to reach the board. Every paged read through `gh` shares this.
- Bad: merged references count toward both limits, so an issue whose merged
  pull requests fill its pages costs extra queries for few open ones, and past
  500 references the read misses the rest.

## Pros and cons of the options

### Raise `first` with no paging

- Good: one query, as before.
- Bad: the host knows no bound on the pull requests the board shows, so any
  fixed `first` can still miss rows the cap has room for.

### Page with `first: 10`

- Good: the read is exact.
- Bad: an issue with 11 closing references costs a second query, where
  `first: 100` reads it in one query at the same price.

### Read 100 a page, page a full one

- Good: the read is exact up to 500 references an issue, at ADR 0037's cost
  for every issue with 100 or fewer.
- Bad: the read gains a loop, which stops at 5 pages.

## More information

Issue #667. ADR 0037 sets the closing read, and ADR 0002 the reconcile
cadence.
