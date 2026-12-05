---
status: accepted
date: 2026-12-05
---

# Card review threads that hold a loose pull request's merge

## Context and problem statement

A loose pull request, one in PRs in progress that no worker tracks, gets a
report card when it conflicts with its base or fails a check that counts.
Nothing tells the user when an unresolved review thread holds its merge.
PR #638 sat with an unresolved review finding and no card for it (issue
#644). The reconcile stopped reading review detail per pull request in #688,
so the board does not know about review threads at all.

Not every unresolved thread holds a merge. Most repositories let a pull
request merge with open conversations, and a card for each of those would be
noise. The board needs a rule for when a thread blocks the merge.

## Decision drivers

- No GitHub call per pull request: the cards come from the reconcile's one
  batched read, inside the budget ADR 0002 set.
- No card for an advisory thread that holds nothing.
- The rule must read the same for every viewer, with no admin permission.
- The card follows the same per-head, resolve and cap rules as the conflict
  and failing-check cards.

## Considered options

- Unresolved threads while the merge state is `BLOCKED`
- Unresolved threads while the merge state is `BLOCKED` and nothing else the
  read shows (draft, failing or pending checks, a missing approval) explains
  the block
- Unresolved threads while the base branch requires conversation resolution

## Decision outcome

Chosen: unresolved threads while the base branch requires conversation
resolution.

The batched reconcile read gets a second alias of each pull request,
`threads: pullRequest(number: ...)`, so an error in the new fields cannot
null the main read. Under that alias it reads
`reviewThreads(first: 100) { pageInfo { hasNextPage } nodes { isResolved } }`
and two things from the base branch. The first is
`refUpdateRule { requiresConversationResolution }`, from classic branch
protection. The second is `rules(first: 20)` with each rule's `type` and
`PullRequestParameters.requiredReviewThreadResolution`, from rulesets. A rule
of type `REQUIRED_REVIEW_THREAD_RESOLUTION` counts as well. Both are readable
without admin rights, and a live read as the user and as the agents' App
returned them for this repository and for an outside public one.
`refUpdateRule` is `null` where only a ruleset protects the branch, so the
read needs the ruleset fields too.

`Change.blocking_threads` holds the count of unresolved threads when the base
requires them resolved, `0` when none hold the merge (none unresolved, or the
base does not require it), and nothing when the read cannot tell: the base
branch is gone, more than 20 rules leave the requirement unknown while
threads are open, more than 100 threads leave the count unknown while
resolution is required, a thread node comes back without its resolved state,
or GitHub returns an error under the `threads` alias. Such an error leaves
the rest of the pull request's read in use, so a field the viewer cannot
read never holds up a merge or close the read shows. GitLab reports nothing.

`loose_cards` treats it as a third cause, `threads`, beside `conflict` and
`checks`: a count above `0` raises one card per head, `0` resolves it, and a
read that cannot tell keeps it. The head moving, the pull request merging or
closing, and the row ending resolve it as for the other causes, and it counts
toward the same 8-card and 12-free-slot limits. The card names no count of
threads, since a count resolved down at the same head would go stale on a card
that stays open.

Reconcile reads the links when it handles a pull request. A loose pull
request that a ticket or worker tracks by then raises no loose card of any
cause, and its open loose cards resolve. The board also refuses a reply to
such a card that arrives before the next reconcile. Without both, a reply
could reach the ticket the loose row was grouped under while another ticket
works the pull request.

### What it costs on GitHub

The read adds two connections per pull request. A dry run of the full 100-alias
reconcile query on 2026-12-05 priced it at 6 points, against 4 before. That is
60 points an hour more at the 2-minute cadence and 12 at the 10-minute one, in
the one query the check already sends.

### Consequences

- Good: a loose pull request whose merge waits on a review thread shows a card
  that says so, and the card goes once the threads resolve.
- Good: an advisory thread raises nothing.
- Good: no extra GitHub call; the cost is two connections in the existing
  read.
- Bad: every tracked pull request pays for the two connections, not only the
  loose ones, because the batched query has one shape.
- Bad: a thread resolved and a new one opened at the same head raise no second
  card, as for the other causes.
- Bad: a viewer who can bypass the rule still sees the card.
- Bad: the board reads T3 links from the watcher cache, so a reply sent
  between linking the pull request to another ticket in T3 and the watcher's
  next tick still reaches the card's ticket.
- Bad: on a pull request with more than 100 review threads whose first 100
  are all resolved, the read cannot tell, so no card is raised and an open
  one stays until the head moves or the pull request ends. Each check reads
  the same first page, and reading later pages would cost a query per such
  pull request.
- Neutral: GitLab's "all threads must be resolved" setting is not read yet.

## Pros and cons of the options

### Unresolved threads while the merge state is `BLOCKED`

- Good: no extra field beyond the threads.
- Bad: `BLOCKED` also means a missing approval or a required check, so an
  advisory thread on a pull request waiting for review raises a card.

### `BLOCKED` with every other cause ruled out

- Good: no read of the base's rules.
- Bad: it infers the cause, so a blocker the read does not show, such as a
  required deployment or signed commits, makes an advisory thread look like
  the block.
- Bad: while a check fails, the thread card waits, though the threads also
  hold the merge.

### The base requires conversation resolution

- Good: it asks GitHub the rule itself, for classic protection and rulesets
  alike.
- Bad: two more connections per pull request in the batched read.
