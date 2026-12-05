---
status: accepted
date: 2026-12-05
---

# Pin one GitHub identity across a paged read

## Context and problem statement

ADR 0030 has the service's `GhCli` choose credentials for each GraphQL query:
an installation token for the agent GitHub App when the App reaches the
repositories the query names, else the user's own `gh` login. It chooses
again for every query, and a failed token mint falls back to the user's
login. A read that pages a connection over several queries can therefore run
its pages as different identities. When page one runs as the user and page
two as the App, or the other way round, the cursor from one identity moves
the read on under the other, and an item only one of them can see, such as a
private cross-repository pull request, is skipped.

ADR 0041 pages the closing pull request read and accepted this exposure,
noting that every paged read through `gh` shares it. Flow's paged reads of
issues, open pull requests and pull request files do. Issue #718 asks to fix
it once, in the transport.

## Decision drivers

- One fix in the transport, not in each paged read.
- A failed mint must send the whole read down one route, whichever page it
  fails on.
- An installation token belongs to one account, so two owners never share
  one.
- Calls outside a paged read keep choosing for themselves, so a fixed mint
  failure stops costing the next call.

## Considered options

- Pin the identity in the transport for the length of a read the caller marks
- Have each paged read mint a token before page one and pass it to every page
- Restart a read from page one when its identity changes

## Decision outcome

Chosen: pin the identity in the transport for the length of a read the
caller marks.

`github::paged` runs one read with a task-local pin. Inside it,
`github::call_token` chooses the identity on the read's first call that names
a repository, and every later call reuses the choice: the same installation
token, or the user's login. A failed mint on page one keeps every page on the
user's login, and a mint that would fail on a later page is never asked for.
A read nested in another paged read shares the outer read's pin. A call
outside `paged` chooses for itself, as before. On the user's login, each `gh`
call still uses the credential `gh` picks for itself, a `GH_TOKEN` or
`GITHUB_TOKEN` in the service's environment, else its active account, so the
pin holds the choice between the App and the user's login, not between the
user's own credentials.

The closing pull request read marks each batch as one read. Flow marks each
repository's issue read, with its open pull request and pull request file
tails, its closed issue read, and its open pull request read. Each of those
reads names one repository, so one choice serves the whole read. The pin is
not keyed by the repositories a query names: flow reads a pull request's later
file pages under the name GitHub answered page one with, which after a rename
or a transfer differs from the name page one asked for, and those pages keep
page one's choice. Page one read that repository through the redirect with
the chosen credential, so a page one that succeeded on the App's token shows
the installation reaches it. The routing lookup does not show that on its own:
it skips the repository check for an installation on all repositories and can
reuse a cached result.

`GhCli` takes the identity source and the `gh` program as values, with
`GhCli::default()` for the service's own route, so a test can fail a real
mint partway through a read.

This supersedes ADR 0041's acceptance that a token mint failing between two
pages can run them as different identities. The rest of ADR 0041 stands, and
ADR 0030's per-query choice stands for every call outside a paged read.

### Consequences

- Good: every page of a marked read runs as the identity its first page used,
  so no item is skipped because a mint failed partway.
- Good: a paged read mints at most once for each owner, where it could mint
  once for each page.
- Bad: a read whose first page fell back to the user's login stays there even
  if minting recovers, until the next read. The next check reads again from
  page one.
- Bad: a new paged read must be wrapped in `github::paged`. One that is not
  chooses for each page, as before.
- Bad: a read that names repositories of two owners in its scoped calls
  would run them all on the first one's choice. No marked read does: the
  closing read's batches name one owner or carry no scope, and each flow read
  names one repository.
- Neutral: a pinned token is the cached one, which the cache reuses only
  with more than 5 minutes left, or a fresh one with the expiry GitHub gave
  it, an hour. A page past that expiry fails rather than switching identity:
  the closing read logs it and keeps what earlier pages found, as ADR 0041
  set, a flow read fails, and the next check reads again from page one.

## Pros and cons of the options

### Pin in the transport for a marked read

- Good: one mechanism, used by every paged read and by the test fake.
- Bad: the read's boundary is a call site the caller has to mark.

### Mint before page one and pass the token

- Good: the identity is explicit in each read.
- Bad: every paged read and every `GitHub` implementation grows a token
  parameter, and the reads would need to know the App's routing.

### Restart on an identity change

- Good: no read state in the transport.
- Bad: a mint that keeps flapping never finishes a read, and each restart
  spends another query.

## More information

Issue #718, filed from the review of #667. ADR 0030 sets the service's
routing, and ADR 0041 the closing read's paging.
