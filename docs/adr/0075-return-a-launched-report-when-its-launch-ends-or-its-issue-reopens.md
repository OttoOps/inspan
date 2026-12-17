---
status: accepted
date: 2026-12-17
---

# Return a launched report when its launch ends or its issue reopens

## Context and problem statement

ADR 0069 keeps a launched report off New issues for good. When a ticket's
launch is dropped before the ticket joins, the issue is left with no ticket
and no entry, and only reporting the issue again brings the first report
back. ADR 0070 reads only the reports the list shows, so a launched report
never learns that its issue reopened. Issue #1231 asks for the triage count to
be worked out again on a join failure and on a reopen, and lets a reopened
issue return once unless someone dismissed it or something owns it. Review of
its first PR found both gaps. A launch dropped by hand, dropped by `inspan
doctor --repair`, or dropped because its thread was archived, deleted, settled
or failed before it joined left an open issue with no entry and no card. A
launched report whose issue GitHub closed after its ticket finished, and
reopened later, never came back.

## Decision drivers

- An open issue that no ticket, launch or card covers must show on New
  issues, so nobody has to remember to report it again.
- A report keeps its id, filing time, thread, dismissal and `github` record,
  as ADR 0069 decided.
- An open ticket or launch still owns its issue, and the open-issue card that
  ADR 0074 routes to stays the place to decide an issue its ticket left open.
- The reads stay inside the budget ADR 0070 sized.

## Considered options

- Keep ADR 0069's rule, so only a new report brings a launched one back
- Put back, on each reconcile, every launched report whose issue never had a
  ticket that joined
- Put the report back when its launch ends unjoined, and read launched reports
  whose ticket finished so a reopen brings them back

## Decision outcome

Chosen: put the report back when its launch ends unjoined, and read launched
reports whose ticket finished.

- **A launch that ends unjoined.** When a board launch ends before its thread
  joins, the report it took off the list goes back on New issues under its
  first id, with everything ADR 0069 keeps, unless another open ticket or
  launch names the same issue. That is the report launched last at the
  issue's address, unless a read showed it was another issue than the one
  the launch names. That covers a drop by hand, a drop by `inspan doctor
  --repair`, and a drop because the thread was archived, deleted, settled or
  ended badly. A retry puts its new launch in place first, so its report
  stays launched. The board
  note that records the drop says the report is back, and ADR 0074 places it
  from there. A report an older release left launched after such a drop
  still comes back when the issue is reported again.
- **A reopen after the ticket finished.** Each reconcile check also takes the
  launched reports that no one dismissed and whose issue has no open ticket
  or launch, and reads each one every 6 hours until GitHub has shown its
  issue closed for 30 days. The close time is GitHub's `closedAt`, or when
  inspan saw the close if GitHub gave none. A read that finds the issue open
  after the report last read closed puts the report back on New issues under
  its first id, in the same store transaction that records the read, so a
  crash can't record the reopen and leave the report launched. A board note
  says it came back, and it waits in triage as `reopened` unless something
  already covers it. An issue that was still open when its ticket finished
  stays launched, because the open-issue card asks about it.

### Consequences

- Good: no end of a launch leaves an open issue with neither an entry nor a
  card.
- Good: a reopened issue comes back once, as the report first filed.
- Bad: the reads grow with the launched reports whose ticket finished: one
  ask each every 6 hours, for 30 days after a close and for as long as an
  issue stays open. GitHub prices 100 asks at 1 point, and they share each
  owner's turn with the reports the list shows, oldest read first.
- Bad: a reopen more than 30 days after the close doesn't bring the report
  back, and neither does a close and a reopen that both fall between two
  reads. Reporting the issue again doesn't either, because the issue's
  finished ticket still answers a new report of it, so the way back is to
  launch the issue again, which only an open ticket or launch refuses.
- Bad: the first read after a ticket finishes can wait up to 6 hours after
  the report's last read.
- Neutral: `inspan doctor --repair` runs without the service, so it checks
  for another ticket by slug alone, without the repository renames the
  service knows. It can put back a report that a ticket holds under a renamed
  slug, and the list still hides that report while the ticket is open.

## Pros and cons of the options

### Keep ADR 0069's rule

- Good: nothing changes.
- Bad: an open issue can sit on no list until someone thinks to report it
  again, and a reopen after the ticket finished goes unseen.

### Put back launched reports whose issue never had a ticket that joined

- Good: one sweep covers every way a launch can end, crashes included.
- Bad: it has to match every ticket an older release saved, some with no
  issue recorded, and a miss puts back a report whose ticket finished long
  ago.
- Bad: it still misses a reopen after the ticket finished.

### Put the report back when its launch ends, and read finished launches

- Good: each end of a launch decides on the issue it launched, and the
  reopen is decided by GitHub's answer about that issue.
- Bad: more reads, and a hook on every path that ends a launch unjoined.

## More information

Issue #1231, PR 1 of 2. This supersedes ADR 0069's rule that only a new report
brings back a report whose launch was dropped before its ticket joined, and
ADR 0070's choice to read only the reports the list shows. ADR 0074 gives
each report its disposition.
