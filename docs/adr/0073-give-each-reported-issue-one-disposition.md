---
status: accepted
date: 2026-12-17
---

# Give each reported issue one disposition

## Context and problem statement

New issues lists every report a thread filed that has no ticket, and its count
was the length of that list. A report a worker already covers, one GitHub has
closed, or one the flow will launch on its own counted the same as one nobody
has looked at. Issue #1223 found 83 counted reports on one board, 36 of them
closed on GitHub. PRs #296 and #307 kept covered rows on the list to warn
against duplicate work, and ADRs 0069 and 0070 gave each report the state
GitHub last confirmed. Nothing yet used that evidence to count only the
reports that still need a decision.

## Decision drivers

- The service decides, once, so the API, the count, the filters and the
  inspector can't disagree.
- The raw report and its evidence, `coveredBy` and `github`, stay as they
  are, for history and for clients that read them now.
- Only GitHub's own answer closes a report, so a merged pull request does
  not close it, and neither does a failed, partial or ambiguous read.
- A dismissal is the person's decision and stands over everything else, with
  Restore as before.
- A report must not wait in New issues while a Needs you card already asks
  the same question.
- Rendering the page makes no network call, and a restart changes no count.

## Considered options

- Hide covered and closed reports from the list
- Label covered reports and keep counting the whole list
- Derive one disposition per report in the service and count only triage

## Decision outcome

Chosen: derive one disposition per report in the service and count only
triage.

Every report on New issues carries `disposition`, `reason`, `why` and
`route`, worked out each time the board reads the list, in this order:

1. **Dismissed** when a person dismissed it.
2. **Closed** when the last read GitHub verified says closed, even if work on
   the issue is still open. A later read that failed keeps it closed and says
   so in `why`.
3. **Routed** when something on the board already carries the work, best
   first: an open pull request from a worker or from a thread inspan did not
   launch, an open worker, an open Needs you card about the issue such as an
   open-issue card or a flow launch offer, an active or paused flow run that
   holds it, or the flow queue, ready or blocked. `route` names the one it
   shows.
4. **Triage** otherwise, with the first reason that applies:
   - `reopened` when GitHub reopened the issue after a verified close.
   - `coverageEnded` when a worker's or a loose pull request merged or
     closed, or a worker finished with none, and GitHub hasn't confirmed the
     issue closed.
   - `unverified` when GitHub could not find the issue, its repo#number now
     names another issue, or every read so far failed.
   - `open` when GitHub shows the issue open.
   - `unchecked` before any read.

`counts.newIssues` in the board state counts triage reports only. The list
keeps every report it listed before, so a routed or closed report stays
findable with its evidence.

Workers, pull requests, cards and runs come from the store and the watcher's
last thread reads, as `coveredBy` did. The flow queue is the one input that
came only from a GitHub scan, so each flow pass saves the issue keys it holds
in its queue, ready or blocked, under the `flow_queued` meta key, and the
board reads that copy. Runs and the queue count only while the config has a
flow queue whose `launch` is not `off`, since otherwise nothing will launch
them.

Reports whose issue has a board ticket, open, done or still launching, stay
off the list as before: the ticket is their route. A launch dropped after T3
made its thread leaves its report launched and puts a never-joined card in
Needs you, which is where that decision is made, and reporting the issue
again still brings the report back, as ADR 0069 decided.

### Consequences

- Good: the count drops covered, queued and confirmed-closed reports, and an
  open issue whose coverage ended comes back as `coverageEnded`.
- Good: a reopened issue returns to triage as the same report, unless it was
  dismissed or something now carries it.
- Good: a restart keeps every disposition, the flow queue included.
- Bad: the flow queue a report sees is the one from the last flow pass, so a
  label added on GitHub shows only after the next pass.
- Bad: the disposition is worked out on each read of the list, which reads
  the open cards, flow runs and loose pull requests each time.
- Neutral: `counts.newIssues` no longer equals the length of `newIssues`.
  The web board's tab still counts the list until the second PR of issue
  #1231 reads the disposition.

## Pros and cons of the options

### Hide covered and closed reports from the list

- Good: the list and its count agree.
- Bad: it loses the evidence that work exists, which #296 and #307 kept on
  purpose, and a merged pull request would hide an issue that is still open.

### Label covered reports and keep counting the whole list

- Good: no API change.
- Bad: the count still includes work that is done or carried, which is the
  backlog #1223 describes.

### Derive one disposition per report in the service

- Good: one answer that every client reads the same way, with the reason
  beside it.
- Bad: a new field set in the API, and the count changes meaning.

## More information

Issue #1231, PR 1 of 2, under epic #1223. ADR 0069 records each report's
GitHub state and ADR 0070 reads it. ADR 0037 covers the closing pull requests
the loose pull request rows come from.
