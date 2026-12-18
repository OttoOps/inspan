---
status: "superseded by ADR 0078 for the board API's run preview refusing a Jira map; the rest stands"
date: 2026-12-17
---

# Preview a Jira map run from its graph

## Context

[#1204](https://github.com/OttoOps/inspan/issues/1204) asks
`wf.flow.preview` to take a Jira map, as it takes a GitHub epic, and to plan
the map's children with the same dependency, capacity, conflict,
duplicate-ticket and active-run checks. The epic preview plans over the
GitHub flow graph: `RunIssue` entries keyed by repository and number,
readiness from the flow's queue, and holds from GitHub labels and links. A
map's children are Jira issues, which have no repository or number, and the
graph of [ADR 0072](0072-build-a-jira-maps-graph-from-confirmed-evidence.md)
already holds their dependencies, their blockers outside the map and the
doubts the read left. The start that follows the preview has to know the
preview it approves still describes the map.

## Considered options

1. Plan a map in its own planner over the map's graph, reusing the epic
   preview's capacity code, and return a preview shaped for Jira entries.
2. Translate the map's graph into flow graph nodes and run the epic
   planner unchanged.
3. Plan only dependencies and leave capacity and holds to the start.

## Decision

Chosen option 1.

- **Input.** `epic` takes a Jira key or browse URL; a GitHub ref keeps the
  epic path. A map the preview can't read throws, with the read's reason.
  The board API's run preview refuses a map until the board shows one
  ([#1205](https://github.com/OttoOps/inspan/issues/1205)), so its typed
  client keeps one reply shape.
- **Identity.** The target is `{ kind: "jiraMap", site, key, url }` from the
  map's read, so a bare key, a browse URL and one with a context path agree.
  `membership` is a SHA-256 over the map's site and key and its confirmed
  children's, sorted, which the start will check its approval against.
- **Holds.** A child is left out, in this order, when it has an open board
  ticket or pending launch on the same site and key, has a read that is not
  `complete` (cut, partial, or an older answer Jira could not refresh), is
  done in Jira, names another parent, holds an ambiguous reference, sits in a
  cycle, or has a blocker outside the map. A blocker outside the map holds
  its child whether or not it is done, because the graph does not read it
  and a run would never see it settle; one that could not be read gets its
  own reason. A child whose blockers are all children waits on those not done
  in Jira, and a blocking child counts as done only when its read is
  `complete`, so a stale `Done` releases nothing. A candidate the map claims but that names no parent, names
  another, or could not be read is listed as skipped too, so every child the
  user sees on the map appears once with a reason.
- **Capacity and conflicts.** Slots, `maxTicketsTotal`, `maxActiveWork` and
  older active runs count as for an epic; the GitHub flow is read only when
  an active run needs planning. With `flow.serializeFileConflicts`, children
  whose Flow `Touches` overlap don't start together, and a child that overlaps
  a child with a ticket waits for it until the ticket closes, even when Jira
  already says that child is done. Touches name no
  repository, so they are not compared with GitHub tickets' files.
- **Read-only.** The preview reads Jira, and GitHub only for older runs.
  It writes nothing to Jira or GitHub, opts nothing in and launches nothing.
  Its Jira reads keep inspan's local Jira caches the way every Jira read
  does, which can drop a stale cached answer, and the GitHub flow read for
  an older run can record a missing issue node ID on a board ticket, as
  every flow scan does. It asks no agent to read
  through a Jira connector, since that stores a request and wakes a thread.

Option 2 needs invented repositories and numbers for Jira issues and would
carry GitHub-only holds (labels, milestones, opt-in) into a map. Option 3
shows a plan the start would then change.

## Consequences

- Good: the preview shows every child of the map with what to do about it,
  and the graph's problems beside the plan.
- Good: the start can refuse an approval whose membership has changed.
- Bad: a child blocked by a finished issue outside the map stays held until
  the link is dropped or the blocker joins the map.
- Bad: a map on a site the service reaches only through an agent's Jira
  connector can be previewed only from an answer an agent stored in the
  last five minutes, which only the start or another explicit read asks
  for.
- Bad: no GitHub run holds a Jira issue yet, so `inRun` can't occur until map
  runs are stored.
- Neutral: the preview's entries carry `site` and `key` instead of `repo` and
  `number`, so the result is a second shape of `wf.flow.preview`.
