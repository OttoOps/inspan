---
status: accepted
date: 2026-12-18
---

# Suggest duplicate review findings per repository

## Context

[#1222](https://github.com/OttoOps/inspan/issues/1222) asks the review loop to
spot findings from two reviewers, or from two rounds, that report one failure,
using the TypeSafe client of
[ADR 0068](0068-keep-the-typesafe-key-in-a-reference-and-pin-its-hosts.md).
The worker calls it from `execute`, so it is agent-triggered paid inference,
which [ADR 0072](0072-give-execute-typesafe-only-behind-its-own-opt-in.md)
keeps behind its own opt-in. Review findings quote code from the repository
under review, which may be private, so the text must not leave the machine
for a repository the user hasn't chosen. A wrong grouping must never cost a
finding: the review verdict and `inspan-merger` read the full list.

## Considered options

1. A `wf.reviewDuplicates` call with fixed questions, on only for the
   repositories listed in `typesafe.reviewDuplicates`, which shortlists pairs
   locally and holds every doubtful pair.
2. Let the worker ask through `typesafe.ask` under `typesafe.sandbox`.
3. Turn it on for every repository whenever `typesafe.enabled` is on.

## Decision

Chosen option 1.

- **Opt-in by repository.** `typesafe.reviewDuplicates` lists `owner/name`
  repositories and is empty by default. The call sends nothing unless
  `typesafe.enabled` is on, the list names the repository, and the calling
  thread's T3 project is that GitHub repository, so a label the caller
  chooses can't bring another repository's findings into scope. The thread
  is the one T3 names; a thread passed in `execute`'s `thread` argument is
  a claim and doesn't count. It checks
  the opt-in again before each request and each retry, so a reload that
  turns it off stops the next send.
  It doesn't need `typesafe.sandbox`: the code passes findings, never a
  question, a model, a URL or a header.
- **Local shortlist.** Only a pair from a different reviewer or round, on the
  same path, within 30 lines, on the same line or sharing words is asked, at
  most 12 new pairs of the closest 512 a call. It never asks every pair of a
  review history. A finding with no path, line or content revision is
  counted and never compared.
- **Fixed, checked excerpts.** A request holds the repository-relative
  path, the two lines, and each claim and trigger. A pair is held when a
  path looks like a secrets file, the service's redaction would change any
  of those strings, an excerpt is clipped or too short to judge, or the two
  findings come from different content revisions of the path.
- **Two noul questions.** The same failure under the same conditions, and
  whether the reports contradict each other. A contradiction holds the pair
  whatever the first score; a suggestion needs 0.8 or more and no
  contradiction; anything else is held or counted distinct.
- **Cache by PR and revision.** Answers are cached in memory under a digest of
  the rubric, model, repository, pull request (or branch), path, both content
  revisions and both excerpts, and the lock is held for the whole call, so a
  reread or a concurrent reread asks nothing again, up to 4,096 answers. A
  request that may have reached TypeSafe without an answer isn't resent for
  10 minutes, since it may have been billed.
- **Suggestions only.** The result carries both findings' references,
  severities, evidence and disagreements, and the review loop keeps every
  finding. Nothing reads a suggestion to resolve a thread, change a severity
  or count a fix.

Option 2 gives every sandbox caller the whole question set and hands the
redaction and holds to each caller. Option 3 sends private code to a third
party for any repository once a board feature turns the client on.

## Consequences

- Good: off by default, and with it off, out of scope or failing, the review
  loop reconciles by hand exactly as before.
- Good: the request never carries a severity, reviewer or link, and the cache
  keeps no finding text.
- Bad: a duplicate in two different files, or a recurrence after an unrelated
  edit to the same file, is never suggested.
- Bad: the cache lives only for the service's life and its newest 4,096
  answers, so a restart, or a long busy run, asks again.
- Bad: pairs beyond the closest 512 of one ledger are never compared.
- Bad: on the 24-finding labeled set, agent workers given suggestions took
  longer to reconcile than workers without them, at the same accuracy. The
  feature has to earn its cost on larger ledgers.
- Neutral: each answered pair is billed and counted under the rubric
  `review-duplicates-1`.
