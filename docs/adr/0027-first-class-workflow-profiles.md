---
status: accepted
date: 2026-12-01
---

# Model work profiles as workflow slot overlays

## Context and problem statement

The `review` slot held only a bare skill name, and the worker ran it with no
arguments. Review skills such as `cbrip:review-loop` take a reviewer
provider, model, effort, round budget and focus per run, and the right
values depend on the kind of work: a security change wants a stronger
reviewer and more rounds, and a docs change wants a cheaper worker and
reviewer and different publishing passes.

The kind of work does not always follow the changed paths. The slots that
vary with it are `models.worker`, the reviewer's model, the review skill's
arguments and `passes`, and they have to vary together, because a review is
independent only when the worker and the reviewer run on different
providers.

Leaving profiles to each review skill would put a second two-layer config
hierarchy and a second glob engine next to t3cm's own. It would also skip
t3cm's pools, usage-limit benching and `t3cm doctor` validation for reviewer
models. Issue #292 records the requirements and the settled design.

## Decision drivers

- Existing configs, including bare-name `review` and the `AGENTS.md` Agent
  workflow block, resolve exactly as before.
- t3cm stays skill-agnostic: it never parses a review skill's own argument
  grammar.
- Reviewer models go through the same model specs, pools and validation as
  ticket and worker models.
- Profile selection is deterministic and runs in Rust, with the glob engine
  `delivery.steps` already uses.
- A committed repo config can declare a profile's portable intent, while
  each user binds the machine-specific models and pools for it.
- The SQLite slot cache stays keyed on the config files alone, so a cached
  resolution never depends on who called.

## Considered options

- Pass profile names to the review skill as opaque `review.args`
- Keep profiles in each review skill's own config files
- Make named profiles typed overlays over the `models`, `review` and
  `passes` slots, selected per call by t3cm

## Decision outcome

Chosen: typed profile overlays, resolved by t3cm.

- **Schema.** `review` takes `null`, a skill name, or
  `{ "skill", "args"? }`, where `args` is an opaque non-empty string passed
  to the skill. `models.reviewer` joins `ticket` and `worker` with the same
  spec shape, `model` with optional `effort` and `provider` or `pool` alone,
  and defaults to `null`, which leaves the reviewer to the review skill's own
  default.
  `profiles` maps a name to a non-empty overlay of `models`, `review` and
  `passes`. A name uses letters, digits, `-`, `_` and `.`, and is unique
  ignoring case. In a
  profile, `review: null` turns review off, a skill name switches skill and
  clears inherited `args`, and an object sets `skill`, `args` or both,
  where `args: null` clears inherited arguments. `routes` is an ordered list of
  `{ "paths": [globs], "profile": "<name>" }`. All of it lives in the JSON
  config files; `AGENTS.md` bullets are unchanged, and `CONFIG_VERSION`
  stays 1.
- **Merging.** Profiles merge across the user `workflow.json` and the
  repo's `.inspan.json`, or its legacy `.t3-workflow.json`, by name,
  ignoring case, and slot by slot within a profile: `models` per role,
  `review` per field, `passes` whole. Routes from the repo file come before
  the user's, and the first match
  wins. A route's profile must exist after the merge, so a repo route can
  name a user-defined profile. A route that names no profile is reported as
  a problem and ignored on its own, without dropping its config file.
- **Post-cache overlay.** The cached resolution holds the base slots plus
  each profile with its skills already resolved. `wf.slot` and `wf.slots`
  apply the active profile in memory after the cache, as delivery path
  filtering does, so the cache key and the `slots-schema:3` fingerprint
  marker do not depend on the caller.
- **Selection.** A `profile` argument wins, and an unknown name throws with
  the list of profiles. Then comes the caller's link chain, which PR 2 of #292 adds
  through the `linked_profile` seam in `src/wf_slots.rs`; a stored profile
  that no longer exists warns and falls back to the base slots. Then the
  first route whose globs match one of the call's `files`. Then the base
  slots. `files` is accepted on `review`, `models`, `passes`, `delivery` and
  `wf.slots`.
- **Results.** `wf.slot("review")` adds `args`, `profile` and `model`, the
  reviewer slot with its `modelSelection` or `null`; `models` adds
  `reviewer`; `passes` adds `profile`. `wf.slots` adds `profile`, `routes`
  and `profiles`, where each profile lists what it sets and the slots it
  resolves to. `t3cm slots --profile --files` prints the overlay.
- **Validation.** `t3cm doctor` checks profile schemas, route globs and
  targets, the skills, models, efforts and pools each profile sets, and
  warns when the worker and reviewer resolve to the same driver, in the base
  slots or in a profile that sets either of them. `t3cm setup write` merges
  `profiles` by name, where `null` deletes one, and unsets `models.reviewer`,
  `profiles.<name>`, `profiles` and `routes`.

### Consequences

- Good: one profile name moves the worker model, reviewer model, review
  arguments and passes together, through t3cm's pools and validation.
- Good: review skills get t3cm-resolved `provider=`, `model=` and `effort=`
  values plus their own opaque arguments, and keep working standalone.
- Good: existing configs, `AGENTS.md` blocks and cached resolutions keep
  resolving with no edits; the schema marker bump rebuilds the cache once.
- Bad: every cached resolution carries each profile's resolved skills, and
  `wf.slots` resolves every profile on each call.
- Bad: until PR 2 stores profiles on links, a worker gets a profile only
  from an explicit argument or a route.
- Neutral: reversing this would mean removing `profiles`, `routes`,
  `models.reviewer` and object `review` from `src/slots.rs`,
  `src/wf_slots.rs`, `src/setup.rs` and `src/doctor.rs`; bare-name configs
  never depended on them.

## Pros and cons of the options

### Opaque `review.args` carrying a profile name

- Good: no schema change beyond `args`.
- Bad: t3cm would have to know a review skill's argument grammar to map an
  issue label to it, and two opaque strings from different layers cannot be
  merged.
- Bad: worker models and passes cannot follow the same profile.

### Profiles in each review skill's own config

- Good: no t3cm change.
- Bad: a second config hierarchy and glob engine, reviewer models outside
  t3cm's pools and limit benching, and typos that only surface mid-run.

### Typed overlays resolved by t3cm

- Good: one schema, one glob engine, one validator, and selection that
  follows the work through t3cm.
- Bad: a larger config schema for `setup-t3-workflow` and the docs to
  cover.

## More information

Issue #292 defines the requirements. This ADR lands with the resolver in
`src/slots.rs`, `src/wf_slots.rs`, `src/doctor.rs`, `src/setup.rs`,
`src/main.rs` and `src/catalog.rs`. Link propagation, launches, flow labels,
`wf.pr` pass checks and reviewer pool driver avoidance follow in the second
PR, and the role skills, setup interview and docs in the third. ADR 0007
set the precedent of structured slots in `.t3-workflow.json` and
deterministic glob filtering in Rust.
