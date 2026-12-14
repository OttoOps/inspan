---
status: accepted
date: 2026-12-14
---

# Declare a repository's roles in its `.inspan.json`

## Context and problem statement

`models` knows three roles: `ticket`, `worker` and `reviewer`. The top-level
keys of `.inspan.json` are a closed set, and an unknown key sets the whole
file aside. A repository whose pipeline runs more roles, such as a course
pipeline with design, scene grading, image generation and a three-seat blind
panel, has nowhere to declare them. One such repository works around this
with six work profiles that only set `"review": null`, plus a tier table in
its dispatch runbook. Nothing in inspan knows those roles exist, and a model
upgrade means a pull request to that repository.

Issue #1096 is the discussion CONTRIBUTING asks for before a config-format
change. It is the first part of epic #1095, which adds user bindings, tier
aliases, fallback lists, capability matching and multi-seat picks later.

## Decision drivers

- A repository declares what each role is for, never which model runs it:
  no model ids or skill names in git.
- A repository that declares roles still passes `inspan doctor` on a machine
  with nothing configured.
- Skills resolve a role with one call that returns what `wf.slot("models")`
  already returns for one role.
- Later parts of the epic, such as user bindings and tier defaults, fit in
  without changing the catalog's shape.

## Considered options

1. A top-level `roles` map in `.inspan.json`, each role resolving through
   the built-in model role its `side` names until a binding exists.
2. Open `models` to any role name.
3. Keep using work profiles as role stubs.

## Decision outcome

Chosen: option 1.

- `roles` maps a role name to `description` and `side` (`worker` or
  `reviewer`), with optional `tier`, `needs`, a list of capability tags, `seats` and
  `minFamilies`. Names and tags use letters, digits, `-`, `_` and `.`, and
  role names are unique ignoring case. The built-in names `ticket`, `worker`
  and `reviewer` are reserved. `minFamilies` cannot exceed `seats`.
  A catalog has at most 64 roles, a description at most 200 characters,
  and a role at most 16 `needs` tags, which bounds the size of the
  `wf.slots` list. `inspan slots` reads that list from the service in
  pages, because a full catalog runs past one `execute` answer.
- The catalog lives only in `.inspan.json`, or the legacy
  `.t3-workflow.json`. `workflow.json` refuses a `roles` key for now,
  because that is where user bindings will go, in another shape.
- `wf.slot("role", { role })` returns the role's `side` model entry, as
  `wf.slot("models")` resolves it for the same call and work profile, with
  the declared fields and `via: "models.<side>"`, `binding: null` and an
  `info` line. User bindings and tier defaults will come first, and change
  `via` and `binding` when they apply.
- `inspan doctor` validates the catalog with the rest of `.inspan.json`,
  reports each role's missing binding and tier default as `info`, never as
  a problem, and adds `info` to its `--json` output. `inspan slots` and
  `wf.slots` list the roles.

### Consequences

- Good: a repository can declare its roles today, and `doctor` checks them.
- Good: every role resolves to a runnable model on any machine where the
  worker or reviewer does.
- Bad: until bindings land, every role on one side runs on the same model,
  so a repository cannot yet split `design` from `image-gen`.
- Neutral: an older inspan sets aside an `.inspan.json` that declares
  `roles`, as it does any unknown key, so a repository that adopts the
  catalog needs this release or newer on every machine that works on it.

## Pros and cons of the options

### Option 1: a `roles` catalog that falls back to its side

- Good: keeps the repository's portable intent apart from the machine's
  models, as `profiles` and `routes` already do.
- Good: the fallback gives an answer on a bare machine.
- Bad: adds a top-level key and a `wf.slot` name.

### Option 2: open `models` to any role name

- Good: no new key.
- Bad: puts model ids back in the repository, and `models` has no place for
  a role's description, side or capability needs.

### Option 3: work profiles as role stubs

- Good: works today.
- Bad: a profile overlays slots for a kind of work; it does not declare a
  role. Nothing can validate the stubs or list them as roles.
