---
status: accepted
date: 2026-12-14
---

# Match a role's needs against capability tags

## Context and problem statement

ADR 0063 lets a repository declare roles with `needs`, a list of capability
tags such as `vision` or `imagegen`, but nothing read them: every role ran
on its side's model, so an image-generation role resolved to a model that
cannot draw, with no word of it. Neither inspan slots nor T3's provider list
says which models read or generate images, so repositories kept hardcoded
model lists for that routing.

Issue #1099, part of epic #1095, asks for capability tags on models and pool
members, with built-in defaults users can override, and for a role's `needs`
to filter what it binds to. A role whose binding lacks a needed tag must
resolve with a `problem`, and `inspan doctor` must flag it. User role
bindings (#1097) are not built yet, so a role still resolves through
`models.worker` or `models.reviewer`.

## Decision drivers

- A role never falls through, silently, to a model that lacks what it needs.
- Tags work with no config for the common models, and a user can correct
  them without waiting for a release.
- The filter reuses the list and pool choice that `models` already makes,
  so user bindings can pass through the same filter later.
- A repository with roles still passes `inspan doctor` on a machine with
  nothing configured (ADR 0063).

## Considered options

1. Tags in inspan's `config.json`, by model id and family, with built-in
   defaults and per-member overrides; a role's needs mark list entries
   and pools that lack them before the usual choice runs.
2. Read capabilities from T3's provider list.
3. Declare tags in the repository's `.inspan.json`.

## Decision outcome

Chosen: option 1.

- **Where tags come from.** A pool member's `capabilities`, else the full
  model id under `capabilities.models`, else the id without its provider
  prefix there, else built-in rules for known image generators (`gpt-image`,
  `chatgpt-image` and `gemini-*-image` models also read images, `dall-e`
  and `imagen-` only generate them) and known text-only models (`o1-mini`, `o1-preview`, `o3-mini`), else the
  model's family under `capabilities.families`, else the built-in family
  default (`claude`, `gpt` and `gemini` have `vision` and `local-files`).
  The first that applies replaces the rest, so an override can remove a
  tag as well as add one. The image rule names generators rather than any
  id with an `image` word, so captioners and encoders get no `imagegen`.
  Tags are open: `vision`, `imagegen` and `local-files` are the ones
  inspan ships defaults for, and a role may need any other.
- **Filtering a role.** Before the side's model entry is chosen, each list
  entry whose model lacks a needed tag gets a `problem` naming the tag and
  `lacks`, so the existing choice skips it with that reason. A pool entry
  passes when at least one member has every tag; its `modelSelection` then
  carries `needs`, and `wf.pick({ needs })` skips the members that lack one.
  Before the choice, each pool entry is also probed for a member with the
  tags that can run now, so a list moves past a pool whose only capable
  member is disabled or limited. For a reviewer-side role the probe that
  judges a pool's independence from the caller also applies the needs, so
  a pool whose only capable member shares the caller's family is passed
  over for a later entry. A pick reads the pool and the tags from one
  config snapshot. The side's own `models` slot is not filtered.
- **Moves keep tags.** A pick records the tags its member had, and a move
  off a limited member skips any member that lacks one of them. That keeps
  every need the first pick met, even after a reload changes or removes
  the stopped member. A pick recorded before this change falls back to the
  stopped member's tags in the current config.
- **No silent fallthrough.** A single model or pool that lacks the tags, a
  list with no entry left, and an unset `models.reviewer` behind a role with
  needs all resolve with `problem` and `needsProblem`, and a `null`
  `modelSelection`. An unset worker is judged by the model it defaults to.
- **Doctor.** A role with a `needsProblem` is a problem when its side's slot
  is configured, since the user chose a target that cannot serve the role,
  and a warning when the slot is the built-in default, so a bare machine
  still passes. Each work profile that sets the side's model is checked
  too, by tags alone. `wf.slots` reports those profile checks on each
  role as `profileProblems`, worked out with the service's config and
  paged with the roles, so
  doctor online and offline read the same answer. Once #1097 adds
  bindings, a binding counts as configured.
- **One seam for bindings.** `capabilities::mark_needs` and
  `settle_needs` take any model entry, so a role binding from #1097 runs
  through the same two calls.

### Consequences

- Good: an `imagegen` role binds only to a generator, and `inspan doctor`
  names a configured side that cannot serve a role.
- Good: built-in defaults cover the usual agent models with no config.
- Bad: the defaults are a guess from the model id. A model that reads images
  but has no known family has no tags until the user adds them.
- Bad: `wf.slots` re-chooses a list side once for each distinct pair of
  side and needs, which adds pool checks to that call. Each pool is probed
  once per needs set within a call, and T3 is asked for each model's
  capabilities once per call.
- Bad: a move may refuse a member that lacks a tag the stopped member had
  but the thread never needed.
- Neutral: `config.json` gains a `capabilities` key and pool members a
  `capabilities` field, so an older inspan refuses a config that sets them.

## Pros and cons of the options

### Option 1: tags in `config.json`, marked before the choice

- Good: the user who owns the accounts owns the tags, as with pools.
- Good: reuses the list and pool choice, with its reasons and skips.
- Bad: defaults can be wrong for a new model until a release or an override.

### Option 2: T3's provider list

- Good: no inspan config.
- Bad: T3 reports no image or file capabilities today, so there is nothing
  to read.

### Option 3: tags in `.inspan.json`

- Good: a repository can say what it knows about its models.
- Bad: puts model ids back in the repository, which ADR 0063 keeps out, and
  differs per machine.
