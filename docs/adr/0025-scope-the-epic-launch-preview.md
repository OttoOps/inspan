---
status: accepted
date: 2026-12-01
---

# An epic's launch preview reads only its own tree and reuses fresh repo reads

## Context and problem statement

ADR 0024 moved the preview of an epic's run off the board row and out of
`flow_lock`, with a budget of 6 seconds. The preview still read the whole flow
graph: every open issue, open pull request and pull request file list in every
repository in `flow.repos`, plus a local git scan of each. Issue #442 measured
that at about 30 seconds for two repositories, most of them in a repository
the epic never touched. A preview that slow runs past its budget, so the epic
launches as a plain ticket with no run card. Each later epic launch started
the same full read again.

## Decision drivers

- An epic launch's preview reads no repository in `flow.repos` that the
  epic's tree does not reach.
- A second epic launch soon after the first does not read the same
  repositories again.
- The preview stays as correct as ADR 0021 needs: its start, wait and skipped
  sets, the caps, file conflicts, and issues held by other runs.
- A run itself, which starts on the user's answer, plans from a full read.

## Considered options

1. Cache the whole flow view and reuse it for every preview.
2. Read only the repositories the epic's tree reaches, and reuse each
   repository's read for a short time.
3. Read only the epic's own repository.

## Decision outcome

Chosen: option 2.

- **Scope.** The launch preview starts from the epic's repository and the
  repositories of the members of other active runs, since those runs share
  the caps. After each round of reads it walks the epic's tree: sub-issues,
  whether GitHub links them or a body lists them, and issues whose own body
  names a read issue as their parent. For each issue it reaches, it adds the
  repositories of its blockers and parents, and it follows the blockers and
  parents of each of those in turn, so a dependency cycle through other
  repositories still shows as a cycle. It then
  reads any of those repositories that `flow.repos` holds and that it has not
  read yet, and walks again, until no new repository turns up. A blocker in a
  repository it reads stays a blocker and is not treated as external.
- **Fallback.** An epic whose repository is not in `flow.repos` gets the full
  read, as before.
- **Reuse.** t3cm keeps the last read of each repository from any full-graph
  read, such as the board's flow graph or an earlier preview, for 60 seconds.
  The launch preview uses a kept read only when it is under 60 seconds old.
  For the epic's own repository it also needs the epic in the kept read to
  match the epic as GitHub returns it now, which the launch reads anyway to
  count its open sub-issues. An epic that gained or lost a sub-issue, or
  changed its body, labels or blockers since then, is read again.
- **Runs and previews on request.** `wf.flow.preview`, the board's preview and
  starting a run keep the full, fresh read. Only a launch preview is scoped,
  because only it has a budget to meet.

Option 1 would reuse the caps, tickets and run state along with the GitHub
data, so a second launch would plan from a view that did not yet show the
first launch's ticket. Option 3 misses sub-issues and blockers in other
repositories, so the preview would show a blocked sub-issue as external, and a
sub-issue in another repository would not be in the run at all.

### Consequences

- Good: an epic in one repository previews from one repository read, and a
  second epic launch within a minute reads no repository again.
- Good: the read cost grows with the epic's tree, and adding a repository to
  `flow.repos` that the tree does not reach costs a launch nothing.
- Bad: an issue in another repository that names the epic as its parent only
  in its own body, and is not a GitHub sub-issue or listed in the epic's
  body, is missing from the preview. So is a pull request stack that t3cm
  infers from a pull request in a repository outside the scope, or that runs
  to an issue in one. The run plans from a full read, so the run sees both.
- Bad: a kept read can be up to 60 seconds old. A sub-issue's labels,
  blockers or state that changed on GitHub in that time shows in the preview
  only after the read is fresh again. Starting the run reads them fresh.
- Bad: the other reads of a launch preview, such as the running tickets'
  issues and the local git scan of each repository in scope, are not kept.
  Issue #445 tracks caching and coalescing for the full flow read.
