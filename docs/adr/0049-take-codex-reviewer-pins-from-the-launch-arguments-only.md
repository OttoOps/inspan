---
status: "superseded by ADR 0053"
date: 2026-12-09
---

# Take a Codex reviewer's pins from its launch arguments only

Supersedes [ADR 0047](0047-judge-a-codex-reviewer-by-its-shell-environment.md)
for where the `shell_environment_policy` pins may come from. The rest of ADR
0047 stands.

## Context and problem statement

ADR 0047 accepts a Codex reviewer instance when the
`shell_environment_policy` it merges from every layer inspan reads pins each
reviewer variable with `set`. A pin in the instance's `config.toml` or a
selected profile file counted the same as one in its launch arguments.

Codex reads one more layer that inspan does not: a trusted project's
`.codex/config.toml`. That layer ranks above `config.toml` and below the
launch arguments' `-c` overrides. A project whose config sets
`shell_environment_policy.set.GH_TOKEN`, or an `include_only` that leaves out
`GH_CONFIG_DIR` and `GIT_CONFIG_GLOBAL`, undoes a pin that lives only in
`config.toml`, and the reviewer's commands get the user's login back (issue
#847). ADR 0048 closed the same hole for `allow_login_shell` by requiring it
in the launch arguments.

## Decision drivers

- No checkout a reviewer reviews can give its commands the user's login.
- inspan judges an instance once, before any review, without knowing which
  checkout the reviewer will run in.
- A refused instance says why and how to fix it.

## Considered options

- Accept the `set` and `include_only` pins only from the launch arguments,
  and refuse an instance whose pins come only from a config file.
- Read the project config of the checkout the reviewer runs in, merge it at
  its rank, and judge the result.

## Decision outcome

Chosen option: accept the pins only from the launch arguments, because
inspan then never has to know what a project says. The second option would
make inspan track Codex's project trust and layer order: which folders a
user trusted, how Codex finds `.codex/config.toml` from the working folder
up to the repository root, and where it ranks each one. Each Codex release
can change those, and the checkout is not known when the slot is judged.

inspan takes the pinned environment from the policy in the launch arguments'
`-c` overrides alone, and counts it only when those overrides set
`include_only`. The overrides' `set` table merges into every lower layer's
key by key, so on Linux and macOS a project can add variables but cannot
change one the launch arguments pin. `include_only` is an array, so a lower
layer's cannot replace it, and one in the overrides also drops a lower
layer's `filters`.
Without one in the launch arguments, a project could add an `include_only`
that drops the pinned variables, so such an instance is refused too. An
`exclude` runs before `set`, so it cannot drop a pinned variable.
The merged policy from every layer inspan reads still has to pin the
variables too, so a readable config file that overrides a launch pin, as a
`set` key that differs only in case does on Windows, still refuses the
instance.

An instance whose merged policy pins the variables but whose launch
arguments do not gets a refusal that says the pin must move into the launch
arguments, as `inspan github-app reviewer-env --codex-args` prints them.
The printed arguments already carry both overrides, so an instance set up
with them passes as before. `reviewer-env -- codex ...` judges its whole
command line the same way: a caller's `-c shell_environment_policy.set={}`
that empties inspan's own pin is no longer covered by a `config.toml` pin.

### Consequences

- Good: on Linux and macOS, a trusted project's `.codex/config.toml` cannot
  give a reviewer command the user's `GH_TOKEN` or put `gh` or git back on
  the user's config, whatever it sets in `shell_environment_policy`.
- Good: the rule matches ADR 0048's for `allow_login_shell`, so every pin a
  Codex reviewer needs lives in one place.
- Bad: an instance pinned only through its `config.toml` or a profile file,
  which ADR 0047 accepted, is refused until its launch arguments carry the
  printed overrides.
- Bad: on Windows, where variable names ignore case, a project's `set`
  entry that spells a pinned variable in another case, such as `gh_token`,
  can still win. Codex merges `set` keys case-sensitively and applies them
  in no fixed order, and inspan cannot see the project's entry. Issue #856
  tracks it.
- Bad: inspan still reads the config files, for the policy a command
  inherits and for files it cannot parse, so a broken `config.toml` refuses
  an instance whose launch arguments pin everything.
