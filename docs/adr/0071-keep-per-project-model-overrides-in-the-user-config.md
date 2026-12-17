---
status: accepted
date: 2026-12-16
---

# Keep per-project model overrides in the user config

## Context and problem statement

ADR 0054 keys personal overrides by a repository's `origin` remote. Issue
#1242 asks for a ticket and worker model per T3 project as well. A project's
`origin` does not name it: two projects can check out the same repository,
and a project can have no `origin` at all. Neither case can hold its own
choice under a `repos` key.

## Decision drivers

- A choice made for one project changes no other project, even one that
  shares its `origin`.
- A project with no `origin` can still hold a choice.
- Each role resolves on its own, so a project can change its worker and
  keep the repository's ticket model.
- The override changes nothing a repository commits, and checked-in
  settings stay read-only.

## Considered options

- A `projects` map in `workflow.json`, keyed by T3 project id.
- A `repos` entry keyed by the workspace root path.
- A `projects` map keyed by project title.

## Decision outcome

Chosen: a `projects` map in `workflow.json`, keyed by the T3 project id,
matched exactly. An entry takes only `models`, and only its `ticket` and
`worker` roles, checked by the same model checks as any other layer.

Precedence for `models.ticket` and `models.worker`, lowest to highest:
defaults, user default, `AGENTS.md` block, `.inspan.json`, the user's
`repos` entry, the user's `projects` entry. A role the project entry leaves
out keeps the value from the layers below. A value it sets reports
`source: "user project override"`, and `wf.slots` names the matched id as
`userProject`. A work profile still overlays the result, and a model or
effort passed to one launch still wins for that launch.

The layer applies when slots resolve for a project: a board or
`wf.launchTicket` ticket launch into that project, and `wf.slot` or
`wf.slots` called from a thread in that project, which is how a ticket picks
its workers' model. A call from such a thread that names `repo` takes the
project's entry only when that repository is the thread's own checkout (its
worktree, or else the project's workspace root); any other repository
resolves with its `repos` entry alone, so an overseer asking about another
project's repository never gets its own project's choice. The match holds the
checkout directory's identity, and the call fails rather than read a directory
that replaced it.

A workspace root path breaks across worktrees and machines, as ADR 0054
found for repositories. A title is not unique and changes when the user
renames the project.

### Consequences

- The resolver's cache stamp includes the project id, but only when the user
  config has a non-empty `projects` map, so configs without one keep their
  cached resolutions.
- An entry for a deleted project is never matched. It stays in the file
  until the user removes it.
- A bad entry is a problem in `workflow.json`, so it sets aside the whole
  user config until it is fixed, as for `repos`.
- `projects` in a repository's own `.inspan.json` is a problem.
- The identity check narrows but does not close the window between the
  match and the read: a directory swapped out and back during one read
  passes, and on Windows the identity is the canonical path. Every layer on
  main reads checkouts by path the same way;
  [#1255](https://github.com/OttoOps/inspan/issues/1255) tracks reading
  through a held directory handle.
