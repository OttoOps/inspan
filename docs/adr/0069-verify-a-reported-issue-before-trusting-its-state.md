---
status: "superseded by ADR 0075 for a launch dropped before its ticket joins; the rest stands"
date: 2026-12-16
---

# Verify a reported issue before trusting its state

## Context and problem statement

New issues lists every issue a thread reported with `wf.issue` until someone
launches or dismisses it, and the board never asks GitHub whether a reported
issue is still open. Issue #1225 found a board where GitHub had closed 36 of
83 undismissed reports, seven of them with no coverage badge. The issue is
split into two changes. This one records each report's GitHub state, identity
and history, and the second reads the state on the reconcile, which lets the
inbox retire a closed report and bring it back if it reopens.

A report stores its repository as `owner/repo` and its number, the way the
thread named them, and that pair can stop naming the issue that was reported:

- A repository renamed since the report answers under its new name, through a
  GitHub redirect.
- A slug can be reused, when the repository was renamed or deleted and a new
  repository took the old name, with its own issue under the same number.
- The same short name can exist under another owner, and a ticket label such
  as `widgets#41` already leaves the owner out.
- Reports filed before this change carry no identity beyond the slug.

A report the board wrongly treats as closed would leave the inbox while the
work is still open, which costs more than a closed report it keeps a while
longer.

## Decision drivers

- Only GitHub's answer about this issue can show that it is closed, so nothing
  a migration, a flow scan, a merged pull request or a failed read tells us
  may close a report.
- A report keeps its id, filing time, thread, dismissal and pull request
  association through restarts, re-reports and launches, and a read never
  deletes or dismisses it.
- Reads can fail, come back partial or finish out of order, and applying the
  same read twice must change nothing.

## Considered options

- Match a read to a report by the slug alone
- Match by slug, and record GitHub's node id on the first read that matches
- Match by slug and number, record the node id on the first read, and turn
  that first read down unless GitHub created the issue in the hour before the
  report

## Decision outcome

Chosen: the third option. Each report keeps a `github` record with its
`state`, which is `open`, `closed` or `unknown`, its `checkedAt` and `stale`,
the node ids of the issue and its repository, the `owner/repo` and number
GitHub last gave, `closedAt`, and the last 16 state changes.

- **Identity.** A report `wf.fileIssues` files takes its node id from GitHub's
  answer to the create. Once a report has a node id, a read verifies it only
  when it returns that node id. Until then, a read verifies it only when it
  names the report's own repository and number and describes an issue GitHub
  created in the hour before the report, with one minute allowed for a
  reporting machine's clock running behind GitHub's. A thread reports an issue
  right after filing it, so the hour is generous for a real report. An older
  repository renamed into the slug, or a new one that took it after the
  report, answers with an issue created outside that hour. Any other answer is
  an identity miss, so the report keeps its last known state, and a report no
  read has verified stays `unknown`.
- **State.** Only a verified read changes `state` and `checkedAt`. A failed
  read, an issue GitHub cannot find and an identity miss each keep the last
  known state and set `stale: {since, last, reason}`, where `since` is when
  the earliest of those reads inspan still knows of was sent, `last` when the
  newest was, and `reason` is the kind of the newest. Failed reads sent in the
  same second keep the greater reason, in the order `failed`, `notFound`,
  `identity`, so a replay changes nothing. A verified read clears `stale` only
  when no failed read was sent after it. inspan keeps only the first and the
  newest failure, so a verified read sent at or after `since` but before
  `last` moves `since` to `last`. A read sent no later than the last verified
  one changes nothing, because two reads sent in the same second can't be
  ordered, so reads that finish out of order can't move the state back.
- **Legacy reports.** Stored reports have no `github` record, so they read as
  `unknown`, and the migration infers nothing from coverage, pull requests or
  age.
- **Where it is written.** `Wf::apply_report_reads` takes the board lock that
  dismissing and restoring take, and the store changes only the report's
  `github` field, in the new issues and the launched reports alike, so a read
  can't undo a dismissal. A read names the `owner/repo` and number it asked,
  and applies only to a report filed in an earlier second than the read was
  sent, and only when GitHub last placed that report there, it was reported
  there before any read placed it, or the read returned its node id. A read
  that reaches several reports under one key changes only the ones it is
  about.
- **Launch and re-report.** A launched report now keeps its id. When a
  ticket's launch is dropped before the ticket joins, the issue is left with
  no ticket, and a new report of it puts back the first report with its id,
  filing time, thread, dismissal and `github` record, where before it started
  a new entry. An older release could leave a launched report and a newer
  report of the same issue side by side. Launching the newer one keeps both,
  with the first under the issue's key, and a read of the issue reaches both.
  Launching a verified report hands its node id to the launch, which then
  stops if the slug no longer names that issue.
- **Matching a new report.** A new report matches a stored one by its slug, or
  by the `owner/repo` and number GitHub moved it to. When the new report comes
  with a node id, from `wf.fileIssues`, a launched report comes back for it
  only when a read verified that report as the same node. Otherwise the new
  report gets its own entry.

### Consequences

- Good: a reused slug or the same name under another owner can't close a
  report, and a rename is followed.
- Good: the inbox can show how old the last check is and whether reads have
  been failing, with no network call while it renders.
- Bad: a report is verified only after a read succeeds, so an issue that was
  transferred, or whose repository was renamed and then reused, before that
  first read stays `unknown`.
- Bad: a report sent more than an hour after its issue was filed, or from a
  machine whose clock runs more than a minute behind GitHub's, can't be
  verified, so it stays `unknown`, which is the safe way to fail.
- Bad: a repository renamed into the slug, whose issue of that number GitHub
  created in the hour before the report, still verifies. That window is the
  risk left.
- Neutral: a `wf.issue` report comes with no node id, so at a reused slug it
  still matches the stored report, as before: the call reads as already
  reported, or brings the launched report back. That report keeps its own node
  id, so a read of the slug marks it `stale` with reason `identity` and never
  gives it the new issue's state.
- Neutral: no read runs yet, so every report reads `unknown` until the second
  change merges.

## Pros and cons of the options

### Match by the slug alone

- Good: nothing more to store.
- Bad: a reused slug or a transfer reports another issue's state, which can
  close the wrong report.

### Record the node id on the first read

- Good: once recorded, the node id identifies the issue across renames and
  transfers.
- Bad: every report filed before this change gets its node id from its first
  read, so a slug reused before that read ties the report to the wrong issue
  for good.

### Also check the creation time on the first read

- Good: an issue created after its report, or long before it, can't be the
  reported issue, so the first read catches a reused slug and a repository
  renamed into it.
- Bad: the read has to ask for the issue's `createdAt`, the check needs an
  allowance for clock skew, and a report sent long after its filing can't be
  verified.

## More information

Issue #1225, PR 1 of 2. ADR 0037 adds the issue-side read on the reconcile,
which the second change extends to read state.
