---
status: accepted
date: 2026-12-18
---

# Hold a Jira map's launches while a read could hide a blocker

## Context

A Jira map's graph takes a blocker edge from either side of a link: a child
whose read names a blocker, or a child whose read says it blocks another
child. Jira leaves a link out of an issue's read when the reader can't
browse the other issue. So when only A's read says A blocks B, and Jira
denies the read of A (401, 403 or 404), leaves A's links out, or the read
times out, neither read shows the edge. The planner then treats B as free,
and the check before B's launch reads only B again, so it can't recover the
link either.
[#1309](https://github.com/OttoOps/inspan/issues/1309) found this during the
review of the background refresh
([ADR 0079](0079-refresh-jira-map-runs-in-the-background-and-release-on-delivery.md)).

## Considered options

1. Hold every child of the map that would start while any read that could
   hide a link is incomplete.
2. Hold only the children a denied or partial read is linked to.
3. Keep planning from the reads that came back.

## Decision

Chosen option 1.

- **What holds the map.** A candidate whose read has its links left out or
  cut, or has no issue at all (Jira would not answer for it, cut its
  answer, or the read timed out); a map or backlink search with more
  candidates than the preview reads; and a backlink search Jira refused or
  could not answer, since an issue only that search finds could block a
  child. A candidate the map does not count as a child, because it names no
  parent or another one, still blocks each child its read says it blocks,
  as a blocker outside the map. A child's cut description or stale
  answer holds only the children it blocks, as before, and an outside
  issue missing only a field such as its status holds nothing, since none
  of them hides a link.
- **Children the search loses.** While the map has an open run, each
  refresh, preview and start reads again every approved child, not dropped
  by hand, that the map's read no longer found; a refresh counts a read
  still running at its time limit as one that is not complete. Jira search leaves out issues
  the reader can no longer browse. The map holds while that read is not
  complete. A complete read lets it go, and each map child that read says
  it blocks waits on it as a blocker outside the map, since another cached
  read may not show the link yet.
- **The hold.** The shared planner puts every child that would start or wait
  for a slot in `wait` as `waiting`, with `on` naming the issues whose reads
  are incomplete. A preview, a start, each pick of an active run and the
  check before each launch plan from it. Children with a ticket keep
  running, and other maps keep planning.
- **Recovery.** The first complete read plans as before, so an edge it
  reveals holds its child until the blocker is delivered in Jira and its
  ticket has closed. The check before a launch reads again each blocker the
  graph found for the child, from either side, not just the blockers the
  child's own read names. When Jira does not read the child or such a
  blocker in full there, the pick launches nothing more from that map, and
  that issue joins the kept refresh's incomplete reads, saved with it, so
  the map holds across a restart. A launch's reservation refuses a map that
  holds, so a pick planned before the hold launches nothing either. The
  preview and the board show the hold. Each refresh reads that issue again,
  even when the map's search no longer finds it, and the hold lifts only at
  a refresh that began after the hold and reads it in full; that refresh
  wakes a pick. A refresh that did not read it keeps the hold when it saves,
  and so does one that began before Jira denied the issue again. A saved
  hold that a newer refresh already lifted does not come back from the
  store. After a failed refresh and a restart, the board names the held
  issue on each unread child. A process that loads a newer saved refresh
  from another process drops the holds that refresh lifted and keeps the
  ones placed after it began.
  A refresh saved before this change counts every read it was unsure of as
  one that could hide a link.

Option 2 can't work: the read that would name the linked children is the
one that failed. Option 3 starts work that a hidden link blocks.

## Consequences

- Good: no child starts ahead of a blocker that only a denied, partial or
  timed-out read would show.
- Bad: one unreadable issue holds every child of its map that would start,
  even children with no link to it, until Jira reads it in full or a person
  takes it off the map.
- Bad: each refresh reads Jira once more for each approved child the map's
  read no longer finds, for as long as the run keeps that child, and a run
  keeps every child it launched.
- Neutral: a run still finishes only from a read in full, as ADR 0079 has it.
