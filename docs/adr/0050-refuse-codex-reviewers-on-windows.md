---
status: "superseded by ADR 0053"
date: 2026-12-09
---

# Refuse Codex reviewers on Windows

Supersedes the Windows consequence of
[ADR 0049](0049-take-codex-reviewer-pins-from-the-launch-arguments-only.md),
which left a case-variant `set` key in a trusted project's config open. The
rest of ADR 0049 stands.

## Context and problem statement

ADR 0049 accepts a Codex reviewer instance only when its launch arguments'
`-c` overrides pin the reviewer environment with
`shell_environment_policy.set` and `include_only`. The launch arguments rank
above a trusted project's `.codex/config.toml`, and `set` merges key by key,
so on Linux and macOS a project cannot change a variable the launch
arguments pin.

On Windows, variable names ignore case, but Codex 0.174 does not treat them
that way everywhere (issue #856):

- `codex-rs/config/src/merge.rs` merges `set` keys case-sensitively. Only
  `filters` keys are lowercased. A project's `gh_token` and the launch
  arguments' `GH_TOKEN` both survive the merge.
- `codex-rs/protocol/src/shell_environment.rs` applies `set` from a
  `HashMap`. On Windows each entry first removes every variable whose name
  matches its own regardless of case, then inserts itself. Of two spellings,
  the one iterated last wins, and a `HashMap`'s order is seeded at random
  for each process.

A trusted project's `set` entry that spells a pinned variable in another
case, such as `gh_config_dir` pointed at the user's `gh` config, therefore
wins on some runs. inspan does not read project layers, so it cannot see the entry.

## Decision drivers

- No checkout a reviewer reviews can give its commands the user's login.
- inspan judges an instance before any review, without knowing which
  checkout it will run in (ADR 0049).
- A refused instance says why.

## Considered options

- Refuse every Codex reviewer instance on Windows until Codex applies `set`
  with a fixed precedence.
- Find a launch-argument form that wins over every case variant.
- Ask Codex upstream to merge `set` keys case-insensitively on Windows.

## Decision outcome

Chosen option: refuse Codex reviewer instances on Windows, because no
launch-argument form closes the hole and an upstream fix alone does not
close it in inspan.

No launch-argument form wins:

- `include_only` and `exclude` patterns match case-insensitively, so neither
  can keep `GH_TOKEN` and drop `gh_token`. `exclude` also runs before `set`.
- Pinning every case spelling of each variable in the launch arguments
  would make each project spelling merge under a launch key. But
  `GIT_CONFIG_GLOBAL` has 15 letters, so 2^15 spellings, far past the
  32,767-character Windows command line.
- Marking the checkout untrusted from the launch arguments needs its path,
  which inspan does not know when it judges the slot.
- Codex's project-config filter, which `features.credential_masking` or
  the credential broker, `features.network_proxy.credential_broker`, turns
  on, drops a trusted project's `set` keys for `ZDOTDIR`, `BASH_ENV` and
  the provider credential keys that trusted config registers,
  case-insensitively on Windows. It is built for provider credentials, and
  inspan has not shown that it covers every reviewer pin, such as
  `GH_CONFIG_DIR` and `GIT_CONFIG_GLOBAL`, so it does not rely on it.

An upstream fix would make Codex's own merge safe, but inspan would still
need to know which Codex release the instance runs before it could accept
one, so it does not replace this refusal.

When Codex runs on Windows, inspan refuses every Codex instance in the
review slot, and `inspan github-app reviewer-env -- codex ...` refuses to
run, with a message that names the case-variant merge. The check is a field
on the host inspan judges for, set from the platform inspan is built for, so
tests on Linux and macOS cover it. Claude Code instances on Windows are
judged as before. inspan still checks the merged policy from every layer it
reads for a `set` key that overrides a launch pin, so the check stays in
place if this refusal is lifted.

### Consequences

- Good: on Windows, no trusted project's `.codex/config.toml` can give a
  Codex reviewer's commands the user's login, since no Codex reviewer runs
  there.
- Good: the refusal says why, so a Windows user knows to use a Claude Code
  reviewer instance instead.
- Bad: Windows users lose Codex as a reviewer. A Codex release that merges
  `set` keys case-insensitively on Windows, or applies them in a fixed
  order with the launch arguments last, lifts this in a later ADR, which
  then also has to check the Codex version an instance runs.
