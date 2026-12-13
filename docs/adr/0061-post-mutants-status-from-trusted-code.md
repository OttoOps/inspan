---
status: accepted
date: 2026-12-13
---

# Post the mutants status from trusted code only

## Context and problem statement

ADR 0060 took Workflows write from the agent App, so every workflow
definition on a branch an agent pushed came from `main` or from a person.
The App can still push `.github/scripts/`. The `mutants-nightly` report job
held Statuses write and ran those scripts from the ref it was dispatched on,
so a person who dispatched it on a branch an agent pushed ran agent-written
code that could post any commit status, `ai-review` included. ADR 0060 named
this path as open. Issue #1057.

## Decision drivers

- No job that runs code from a pull request or a dispatched branch holds
  Statuses write.
- A branch can still be graded, and a full run still posts `mutants/full`.
- No change to who may dispatch the workflow.
- The fix holds on every ref, not only on commits that contain it.

## Considered options

1. Post the status from a separate job that checks out nothing and runs only
   inline steps, taking the report job's counts as validated data.
2. Check out `.github/scripts/` from `main` in the report job and keep its
   Statuses write.
3. Refuse to post `mutants/full` on any ref but `main`.

## Decision outcome

Chosen option 1. The report job keeps only Contents read and passes its
counts as a job output. A new `post mutants/full` job holds Statuses write,
checks out no code, downloads no artifact, and posts `mutants/full` on the
run's commit only when the counts match
`caught N, missed N, timeout N, unviable N of N`, and only for a full run as
the dispatch input or the schedule names it, never as the branch's scripts
report it. Its context, state and target are fixed in the workflow, which
ADR 0060 keeps out of an agent's reach.

GitHub runs a dispatched workflow from the file on the dispatched ref, so a
fix to `mutants-nightly.yml` reaches only the commits that contain it. Every
older commit still carries the old report job, and an agent can push a new
branch from any of them, with changed scripts, without touching
`.github/workflows/`. So the workflow moves to `mutants-nightly-v2.yml`, and
the old `mutants-nightly.yml` workflow is disabled on GitHub. GitHub tracks a
workflow by its path, so a disabled path stays disabled on every ref, old
commits included, and only a person with Actions write can enable it again.

Option 2 keeps the token in a job beside the branch's checkout and its
shards' artifacts, where one step that runs a branch file hands it over, and
it runs `main`'s report scripts on a plan the branch's scripts wrote. Option
3 drops branch grades, which a dispatched diff run on that branch uses as
its base.

The `ai-review gate` and `ai-review relay` workflows already met the rule:
the gate checks out no code and runs only its inline step, and the relay
calls it from the default branch.

This amends the `.github/scripts/` consequence of ADR 0060. The rest of it
stands.

### Consequences

- Good: a branch's scripts can no longer set any status but its own
  commit's `mutants/full`, and only through counts in the expected form.
- Bad: a branch's scripts still decide that branch's counts, so they can
  claim a clean grade. A branch's `mutants/full` is only as trustworthy as
  the branch, and the contribution guide still says to dispatch only on a
  trusted branch.
- Bad: the new path starts without the old workflow's run history. Its
  first full run plans its shards round-robin, and its first scheduled run
  cannot compare ungraded mutants with an earlier one. The survivors job
  alone falls back to the old workflow's runs (id 440350885) for its
  baseline when no `mutants-nightly-v2.yml` run left one, and fails rather
  than start a new baseline when it cannot read them, so no survivor goes
  unreported across the move.
- Bad: a pull request branch from before the move still counts running
  nightly runs under the old path, so while it grades, it does not see a
  running `mutants-nightly-v2.yml` run's job slots.
- Bad: cargo-lane's hint for a refused local whole-crate run still names
  `mutants-nightly.yml`, which GitHub now refuses to dispatch.
- Neutral: the jobs that file issues (`file the failure` and
  `file new survivors`) still run branch scripts with Issues write. They run
  only on scheduled runs, on `main`, or on a drill.
