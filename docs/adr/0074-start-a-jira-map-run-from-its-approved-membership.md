---
status: "superseded by ADR 0077 for keeping map runs out of `wf.flow.runs()` and the board's run list, by ADR 0078 for the board API's run start refusing a Jira map, and by ADR 0079 for when a map run reads its maps, the agent reads its refresh makes, and when a blocker frees its children; the rest stands"
date: 2026-12-17
---

# Start a Jira map run from its approved membership

## Context

[ADR 0073](0073-preview-a-jira-map-run-from-its-graph.md) previews a Jira
map's children and returns a `membership` fingerprint.
[#1204](https://github.com/OttoOps/inspan/issues/1204) asks `wf.flow.start` to
run that plan: launch each eligible child once through the ticket path, keep
run limits and global capacity, let an independent branch move while another
waits, and make a join wait for every predecessor. A second start through
another spelling of the map must not duplicate the run, a material change to
the map's membership must send it back for review, and a map run must write
nothing to GitHub. ADR 0073 left open whether the start may ask an agent to
read a map the service reaches only through a Jira connector.

A GitHub run stores `RunIssue` members keyed by repository and number and is
planned from the GitHub flow graph on every flow pick. A map's children have
neither, and only the map's graph knows their dependencies.

## Considered options

1. Store the map's children in the run as Jira members, and plan a map run
   on every flow pick from a fresh read of its graph with ADR 0073's planner.
2. Plan once at the start and store the launch order, releasing children
   from ticket closes alone.
3. Translate each child into a GitHub-shaped run member.

## Decision

Chosen option 1.

- **Identity.** The run's target is `{ kind: "map", site, key }`, the map's
  canonical site and upper-case key from its read. A start finds an active or
  paused run on the same target and reuses it, so a bare key, a browse URL
  and a URL with a context path reach one run.
- **Approval.** `wf.flow.start` takes the preview's `membership` and throws
  when it is missing or when the map's membership now differs. The run
  stores the approved children in `jira` and their fingerprint in
  `membership`. A child that joins the map later is skipped as `unapproved`
  until a start with a newer preview's membership approves it on the same
  run. A start leaves out a child another open run holds, and keeps a child
  it launched or failed to launch after that child leaves the map, so no
  later start launches it twice. It refuses a map whose own read or backlink
  search was not complete, whose candidates were cut, or one of whose
  candidates it left out was not read in full, because the membership can't
  be confirmed then. The run counts its approvals in `approvals`, and a
  start that read the map before another start approved the run again
  starts nothing unless it brings the membership the run now holds. A status change is not a membership
  change.
- **Planning.** The start reads the map, then under `flow_lock` takes one
  board snapshot of open links and pending launches, plans with ADR 0073's
  planner and launches what it starts. An older active GitHub run plans its
  share of the capacity from the same snapshot's tickets. Every later flow pick reads each
  active map run's graph before it takes the board lock, and plans map runs
  after GitHub runs from what capacity they left. A child waits on the
  children that block it until each is done in Jira with a complete read, so
  B finishing releases its dependents while A's branch still runs, and a
  join waits for all its blockers.
- **Holds.** Beside ADR 0073's holds, a child held by another open run is
  `inRun`; a child the run launched whose ticket closed while Jira still has
  it open is `stalled` and never launches again; a child whose launch failed
  is `launchFailed` until Jira says it is done. A run's children with an open ticket count against its
  slots, and the map's own ticket is the run's watcher, which holds no
  ticket or execution slot.
- **Dispatch.** Before each launch the run reads the child from Jira again
  and checks that the run is still active, that the child still names the
  map as its only parent, that it names no blocker it can't resolve and no
  blocker outside the map, that every blocker it names is done in Jira with a
  complete read and still names the map as its only parent, that the run has not launched it before, that no ticket or
  launch holds the child, that a plan from the current board still starts it
  (holds and file conflicts included), that the run has a free slot, that
  `maxTicketsTotal` and `maxActiveWork` have room, and, last, that
  `flow.launch` is still on. The reservation checks the run's slots again
  under the board lock, so a ticket that joins meanwhile never takes the run
  past them. A launch the config change stopped waits for a later pick
  instead of failing the child.
  A launch T3 did not confirm counts as launched, so a lost reply never
  launches the child twice. The launch goes through the ticket path with the
  child's browse URL, the map's browse URL as `parentIssue` and the T3
  project the `trackers` mapping resolves.
- **No GitHub writes.** A map run opts nothing in and moves no GitHub Status.
- **No agent reads.** The start, like the preview, asks no agent to read
  through a Jira connector. It is called from code that cannot wait for an
  agent's answer, and the later picks run with no thread to ask. On a
  connector-only site the run uses only answers an agent stored in the last
  five minutes; without one, its children hold as `unread` and nothing
  launches.
- **End.** A run turns `done` once a read in full shows the map's membership
  matching the run's approval and every approved child still in the map is
  done in Jira with a complete read and has no open ticket; a run whose
  approval leaves the map empty turns `done` at the next pick. A map whose children changed keeps its run open
  until a start approves the new membership or the run is cancelled.

Option 2 would launch on a ticket close before Jira records the work as done
and could not see a blocker settle outside the run. Option 3 needs invented
repositories and numbers and would carry GitHub holds into a map.

## Consequences

- Good: one run per map, whatever spelling started it, and a start approves
  only the children its preview showed.
- Good: each child launches at most once from a run, and a map run makes no
  GitHub issue mutation.
- Bad: each flow pick reads every active map's graph, one Jira read per child
  plus the map and its backlink search. A pick reads up to four maps at once, each finished read freeing its place,
  under one 20-second deadline, so a slow map waits a pass instead of holding
  up GitHub picks or other maps. A map whose read alone takes longer than
  that never advances until Jira answers faster.
- Bad: a run on a connector-only site advances only while an agent keeps
  answering reads, until the map watcher refreshes tracker state
  ([#1206](https://github.com/OttoOps/inspan/issues/1206)).
- Bad: a stalled or failed child stays out of the run until a person resolves
  it; recovering those is left to #1206.
- Neutral: map runs stay out of `wf.flow.runs()`, the board's run list and
  the board API's start route until the board shows them
  ([#1205](https://github.com/OttoOps/inspan/issues/1205)).
