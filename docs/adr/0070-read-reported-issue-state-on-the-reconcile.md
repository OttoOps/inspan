---
status: "superseded by ADR 0074 for which reports a check reads; the rest stands"
date: 2026-12-16
---

# Read reported issue state on the reconcile

## Context and problem statement

ADR 0069 gave each report on New issues a `github` record and a way to apply
a read of it, `Wf::apply_report_reads`, but nothing read GitHub, so every
report stayed `unknown`. Issue #1225 found a board where GitHub had closed 36
of 83 undismissed reports. The board needs to ask GitHub about each report,
keep asking about a closed one so a reopen shows, and never let a failed or
partial read close a report.

## Decision drivers

- The page renders from what inspan stored. Loading it must not start a read
  for each row.
- The read shares the GraphQL budget ADR 0002 sized for the reconcile, and
  each query runs as one owner, so `github::request_scope` can route it
  through the GitHub App as ADR 0037 set up.
- Owners with many reports must not hold back the others, and within an owner
  the reports that have waited longest go first, so new reports can't starve
  an old one.
- The read must not hold back the reconcile's pull request reads for long.
- A read that fails, comes back partial, or can't find the issue keeps the
  last known state. Only GitHub's answer about the issue moves it, as ADR 0069
  decided.

## Considered options

- Ask each issue's state in the closing pull request read of ADR 0037
- A read of its own behind `CodeHost`, on the reconcile, with a due time per
  report

## Decision outcome

Chosen: a read of its own behind `CodeHost`, on the reconcile, with a due time
per report.

Each reconcile check takes the reports New issues lists as open: not
dismissed, and with no ticket for the issue. A report is due when no read has
reached it yet, 30 minutes after the last one, or 6 hours after the last one
while it reads `closed`. The last read is the newer of `checkedAt` and
`stale.last`, so a failed read counts too, and a report whose reads keep
failing waits its turn like the others. A check groups the due reports by the
owner each is asked under and reads one owner, the next one in name order on
each check, so every owner gets a turn. It sends that owner's due reports,
the one that has waited longest first, from its last read or, before any
read, from its filing time, as at most 100 asks in at most 20 repositories in
one GraphQL query, run in the scope of the repositories it names. A read that
has no answer after 60 seconds, choosing its credentials included, fails
every ask in it. With a selected-repository installation, the App checks
each repository it hasn't checked in the last 15 minutes, one at a time, and
a renamed repository takes two requests. At 700 ms a request, 20
repositories take 28 seconds, so the GraphQL query still has room inside the
60.

`CodeHost::issue_states` reads an issue by its node id once a read has
verified one, and otherwise by the `owner/repo` and number from
`ReportGithub::ask`. Reports that share a verified node, or the place they
are asked at, share one ask, and its answer goes to each of them. Each ask is
its own alias, and the alias's answer decides its outcome: the issue when
GitHub answered it whole, not found when GitHub said only that it could not
find the repository, the issue or the node, and failed otherwise. The read
leaves out an ask whose number GraphQL's `Int` can't hold. A query that returns no data fails
every ask in it. Every outcome goes through `apply_report_reads`, which keeps
the last known state for all but a verified read, and the reconcile logs a
query that failed.

The read runs only inside the reconcile, so with `reconcileIdleMinutes` at
`0` no report is read, and a page load's reconcile reads only reports that
are due.

### What it costs on GitHub

Each alias is a node or a repository and issue lookup, with no connection, so
GitHub prices a query of 100 asks at 1 point, like the closing read. A check
with no report due makes no call. Each report costs about two reads an hour
while open and four a day while closed, in queries of up to 100.

### Consequences

- Good: a report closed or reopened outside inspan reads `closed` or `open`
  within its due time plus the checks other owners take.
- Good: loading the page never reads a report that is not due.
- Bad: one more query on a check that has reports due.
- Bad: with reports under many owners, a due report can wait one check per
  other owner with reports due.
- Bad: with a selected-repository installation, a read of 20 repositories the
  App hasn't checked in 15 minutes spends much of its 60 seconds on those
  checks, so a GitHub slower than 700 ms a request can time it out and leave
  its reports `stale` until a later read finishes.
- Neutral: dismissed reports and reports launched as tickets are not read, so
  their `github` record keeps the state of the last read before that.

## Pros and cons of the options

### Ask each issue's state in the closing pull request read

- Good: no query of its own.
- Bad: that read asks by repository and number, so it can't ask a verified
  report by its node, and it runs on every check whatever each report's due
  time, so a closed report can't be read less often.
- Bad: it covers tickets' issues too, and a failure in either read would fail
  both.

### A read of its own with a due time per report

- Good: each report is read when it is due, by its node once verified, and a
  failure touches only this read.
- Bad: a second issue-side query on a check that has reports due.

## More information

Issue #1225, PR 2 of 2. ADR 0069 records each report's identity and state and
how a read applies. Its More information expected this read to extend the
closing read of ADR 0037, which the first option above weighs. ADR 0002 sets
the reconcile cadence.
