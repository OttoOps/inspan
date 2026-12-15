---
status: accepted
date: 2026-12-14
---

# Bind roles and tiers in the user config

## Context and problem statement

[ADR 0063](0063-declare-repository-roles-in-the-repo-config.md) lets a
repository declare roles in its `.inspan.json`, each with an optional
`tier` such as `senior`. Until now every role resolved through the model
slot of its side, so two worker-side roles always ran on the same model,
and the declared tier did nothing. A repository that wants a senior model
for design and a fast one for triage still has to name model ids in its
own prose, and every model release means a pull request there.

Issue #1097, the second part of epic #1095, asks where a user says which
model a tier or a role runs on, and what an unconfigured machine gets.

## Decision drivers

- A model upgrade is a one-line edit in `workflow.json`, never a
  repository change.
- A machine with nothing configured gets current models from the inspan
  release, not from repository prose.
- A role still resolves to something runnable wherever the worker or
  reviewer does.
- Each answer says which step supplied it, so a wrong model is easy to
  trace.
- Bindings reuse the model, pool and fallback-list shapes `models` already
  takes.

## Considered options

1. User `tiers` at the top of `workflow.json`, role bindings under
   `repos["owner/name"].roles`, and built-in tier defaults in the binary.
2. Top-level `roles` bindings in `workflow.json`, shared by every
   repository.
3. Let `.inspan.json` map tiers to models.

## Decision outcome

Chosen: option 1.

- `tiers` maps a tier name to a model, pool or list, validated as
  `models.worker` is. It is valid only at the top of `workflow.json`;
  `.inspan.json` refuses it.
- `repos["owner/name"].roles.<role>` binds a role to a model, pool, list,
  or `{ "tier": "<name>" }` alone, which must name a user or built-in tier.
  A binding for a role the catalog does not declare is a warning.
- Resolution order: the binding; the role's declared tier through the
  user's `tiers`; the built-in tier defaults (`senior`, `mid`, `fast`);
  the side's model slot. `source` is `role binding`, `user tier`,
  `built-in tier` or the side's source, and `via` is `roles.<role>`,
  `tiers.<tier>` or `models.<side>`. `binding` carries the user's binding.
- When T3 does not offer a built-in default's model, a role that reached it
  through its declared tier falls through to its side with an `info` line.
  A model the user chose is never skipped; its problem is a doctor problem.
- A role's `needs`
  ([ADR 0064](0064-match-role-needs-by-capability-tags.md)) filter a
  binding or tier through the same `mark_needs` and `settle_needs` calls
  that filter a side's list. A built-in default that lacks a needed tag
  falls through to the side, as one T3 does not offer does, and a binding
  or user tier that lacks one is a doctor problem, since the user chose it.
- Bindings and tiers apply whatever the work profile. A profile changes
  only the side fallback.
- `workflow.json` still refuses a top-level `roles` key.

### Consequences

- Good: the acceptance case holds: with no user config, a `senior` role
  resolves to the built-in default, and a one-line `tiers` or `roles` edit
  changes it.
- Good: a built-in default the machine cannot run never breaks a role that
  would work through its side.
- Bad: the built-in defaults name Claude models, so a machine without
  Claude runs tiered roles on its side until the user sets `tiers`.
- Neutral: an older inspan refuses a `workflow.json` that has `tiers` or
  `repos[...].roles`, as it refuses any unknown key, so the whole user
  config is set aside there.

## Pros and cons of the options

### Option 1: user tiers, per-repository bindings, built-in defaults

- Good: tiers are machine-wide, so one edit upgrades every repository.
- Good: bindings sit beside the other per-repository overrides from
  [ADR 0054](0054-keep-per-repository-overrides-in-the-user-config.md),
  where role names have a catalog to check against.
- Bad: two new keys in the user config.

### Option 2: top-level role bindings

- Good: one place for every binding.
- Bad: role names are per repository, so two repositories with a `design`
  role would share a binding they may not want.

### Option 3: tier models in `.inspan.json`

- Good: the repository ships working defaults.
- Bad: puts model ids back in git, which ADR 0063 rules out, and every
  model release needs a pull request again.
