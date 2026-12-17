---
status: accepted
date: 2026-12-17
---

# Build a Jira map's graph from confirmed evidence

## Context

A Jira map run ([#1201](https://github.com/OttoOps/inspan/issues/1201))
plans a map's children the way a GitHub epic run plans its sub-issues.
[#1203](https://github.com/OttoOps/inspan/issues/1203) asks for the graph it
plans from: the map's children, the dependencies between them, the blockers
outside the map, and what preview must warn about. A map is an ordinary Jira
Task. It can list children under a Children heading, hold native subtasks or
parent links, and mention related issues that are not its children. A child
can name its map only in its own description, which the backlink search of
[ADR 0069](0069-search-jira-for-a-maps-backlinks.md) finds. Each of these is
evidence of a different strength, and a text search matches every issue that
mentions the map.

On Jira Cloud the read gets the description as Atlassian Document Format
(ADF), which [ADR 0067](0067-read-jira-through-the-users-jira-cli.md)
flattened to text without heading markers or code fences. A Flow heading then
read as a bare `Flow` line, and keys inside a code block read as prose.

## Considered options

1. Gather candidates from every source, re-read each one, and keep only those
   whose own read names the map as their parent.
2. Trust the map's side: every listed child, subtask and parent link is a
   child, and only search results need confirming.
3. Trust every source as found.

## Decision

Chosen option 1, through `Wf::jira_map_graph(ref, asker)`.

- **Candidates.** The map's read, from a bare key or a browse URL that keeps
  its site and context path, gives the issues its Children section lists, its
  native subtasks and the issues its links call its children ("is parent
  of", "has child"). The backlink search adds every issue in the map's project
  whose description names the map. A candidate found more than once is one
  candidate that keeps every source. Related work, other links and keys in
  code give no candidate. At most 200 candidates are read, in that order; more
  make the graph `partial`.
- **Confirmation.** Each candidate is read again by its browse URL, so the
  read's `self` check confirms the site, which search results don't carry. It
  is a child only when that read names the map, the same site and key: a
  `Part of` line or Flow `Parent:` in its description, a native parent field
  that is the map, or a link that calls it the map's child. A native parent
  that is another issue, such as an epic, is Jira's hierarchy and contradicts
  nothing, unless the map holds the candidate as a subtask. A description the
  read cut short mid-line is read without that line, which may end inside a
  key, and without any closing fence or `{noformat}` line after it.
- **Edges.** A child depends on each issue its description lists as a
  blocker, in a Flow block or a plain `Blocked by:` line, and on each issue a
  link says blocks it ("is blocked by", "depends on", or the `Blocks` type).
  The same dependency from several places is one edge that names each source.
  A blocker that is not a child is an external blocker, listed with each
  child it blocks and the sources that say so, and never joins the map.
- **Diagnostics.** The graph names what preview must show: a child that names
  two parents, or a claimed child that names another parent
  (`contradictoryParents`); a claimed child that names no parent
  (`unconfirmed`); a candidate whose read is `inaccessible` or `partial`
  (`unreadable`); a reference the parser can't resolve to one issue
  (`ambiguous`); an issue that names itself as child, parent or blocker
  (`selfLink`); and each dependency cycle among the children (`cycle`). A
  search candidate that only mentions the map is dropped without one, unless
  its parent reference is ambiguous.
- **Verdict.** The graph carries the map read's and the search's own
  verdicts, and each child its read's. It is `complete` only when all of them
  are and nothing was capped. A map it can't read is `inaccessible` and is not
  searched. Anything else it could not read in full, a search that broke off
  included, makes it `partial`, so it is never read as "no more children".
- **ADF.** The flattening now writes headings as `#` lines, list items with
  their markers and nesting, task items as checkboxes, and inline code in
  backticks, and puts a block card on its own line. A code block becomes a
  fenced block, which the parser skips, except one with no language whose
  first line is a Flow heading and whose text holds no `{noformat}`. That is
  what Jira makes of a wiki Flow block kept in `{noformat}`, which can't hold
  that word, because the first `{noformat}` in it closes the block. Such a
  code block becomes a `{noformat}` block again, which the parser reads as it
  reads one in wiki markup. An answer a Jira connector gave
  an earlier build holds the old flattening, so the next read drops it and
  asks the connector again, and serves it neither fresh nor stale.

Option 2 lets a stale list or a mistyped key into the run, and option 3 also
lets in every issue that merely mentions the map.

## Consequences

- Good: a child joins the plan only when its own read names the map, and
  preview shows each doubt as a diagnostic.
- Good: an ADF description reads like a wiki one, so keys in code stay out of
  the graph on Jira Cloud too.
- Bad: every candidate costs a read, up to 200 per graph, eight at a time.
- Bad: a map that lists children which don't name it back gets an
  `unconfirmed` diagnostic for each of them until each child says `Part of`.
- Bad: a Flow block in a language-less code block counts only when its own
  heading is the block's first line. One under a heading outside the block is
  skipped as code, as an example would be. An example that opens with its own
  Flow heading counts, as it does in a wiki `{noformat}` block, since Jira
  gives both the same node. When the issue names a parent of its own, an
  example that names another reaches preview as `contradictoryParents`.
- Neutral: the read's flattened ADF description now shows these markers to
  every caller of the read.
- Neutral: a Data Center Epic Link is no evidence, since it names an Epic and
  a map is a Task.
