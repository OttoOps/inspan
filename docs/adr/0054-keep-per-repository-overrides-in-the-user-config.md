---
status: accepted
date: 2026-12-09
---

# Keep per-repository overrides in the user config

## Context and problem statement

Workflow slots resolve in layers: defaults, the user's `workflow.json`, a
repository's `AGENTS.md` "Agent workflow" block, then its `.inspan.json`.
The repository layers win. A user who wants a different reviewer, pass list
or worker model for one repository has to edit a file that repository
commits, which changes the setting for every contributor, or change the
user default, which changes it for every repository. Issue #914 asks for a
setting the board can edit per repository, for this machine only.

## Decision drivers

- An override changes one repository on one machine, and nothing the
  repository commits.
- It beats the repository's own settings, or it cannot fix a repository
  whose `.inspan.json` picks a model this machine cannot run.
- It uses the slot schema and checks the user already knows, so `inspan
  doctor`, `inspan slots` and the board read it with the code they have.
- The key names a repository the same way on every machine and in every
  worktree.

## Considered options

- A `repos` map in `workflow.json`, keyed by the repository's `origin` path.
- A map keyed by the workspace root path.
- A separate file per repository under inspan's config directory.

## Decision outcome

Chosen: a `repos` map in `workflow.json`. Each key names the repository's
`origin` remote as `parse_remote` reads it: `owner/name` on GitHub, and
`<host>/<path>` on any other host, so two hosts that share a path never
share an override. Keys match ignoring case. Each entry
takes the slot keys `review`, `passes`, `credentials`, `delivery`,
`models`, `profiles` and `routes`, checked by the same `validate_slots`,
profile and route checks as `.inspan.json`; `version`, `writtenBy` and
`steps` stay at the top of the file.

Precedence, lowest to highest: defaults, user default, `AGENTS.md` block,
`.inspan.json`, the user's entry for the repository. The entry is the top
layer for every resolver: `wf.slot`, `wf.slots`, `inspan slots`,
`inspan doctor`, the board's model pickers and its workflow view. Its
routes come before every other layer's. A value it sets reports
`source: "user repo override"`, `wf.slots` names the matched key as
`userRepo`, and a problem names the entry's path, such as
`workflow.json.repos["acme/widgets"].passes`.

The board's workflow view lists, in `repoOverrides`, each slot it shows
(review, review arguments, reviewer model, passes, credentials and
delivery) that an entry decides, with `layer: "user"`, its `key` and its
raw `value`, beside the repository
layers' `layer: "repo"` entries. A repository value that a user entry
hides goes in `shadowedOverrides`, in the same shape with
`shadowed: true`, so the board's current list shows only what applies.
`userRepos` lists every
saved entry as it is in the file, including entries for repositories with
no T3 project, so the board can edit them.

A root path key breaks across worktrees and machines, and the same
repository checked out twice would need two entries. A file per repository
adds a lookup and a second file for `doctor` and the board to watch, for
no gain over one map.

### Consequences

- Resolving a workspace now runs `git remote get-url origin`, but only
  when the user config has a non-empty `repos` map. The resolver's cache
  stamp includes the origin, so a changed remote drops a cached override.
- A repository with no `origin` remote gets no override.
- A bad entry is a problem in `workflow.json`, so it sets aside the whole
  user config until it is fixed, like any other problem in that file.
- `repos` in a repository's own `.inspan.json` is a problem: an override
  that a repository commits is the repository layer.
