---
status: "superseded by ADR 0049 for where the shell_environment_policy pins may come from; the rest stands"
date: 2026-12-08
---

# Judge a Codex reviewer by its shell environment

## Context and problem statement

A review thread runs with no GitHub credentials: inspan gives its T3
provider instance an environment that points `gh` at an empty config
folder, points git at a config with no credential helper, and blanks the
token variables. inspan accepts an instance as a reviewer only when its T3
environment matches.

Codex does not hand that environment to the commands its model runs. It
builds each shell command's environment with its own
`shell_environment_policy`: `inherit = "core"` keeps only `PATH`, `HOME`
and a few others, `inherit = "none"` keeps nothing, `exclude` and
`include_only` filter by pattern, and `set` adds variables back. Codex
also replays a login shell's exports (a snapshot of `~/.bashrc` and the
like) over the inherited values before each command; only `set` entries
win over that replay. Under
`inherit = "core"`, `GH_CONFIG_DIR`, `GIT_CONFIG_GLOBAL` and
`INSPAN_REVIEWER` never reach the shell, so `gh` and `git` fall back to
the user's own login (issue #761). inspan judged the instance by an
environment its commands never see.

## Decision drivers

- A Codex instance that leaves a way to the user's login is never chosen
  as a reviewer.
- inspan does not start T3's Codex processes. T3 does, with the instance's
  CODEX_HOME and launch arguments.
- A refused instance says why and how to fix it.

## Considered options

- Refuse a Codex instance whose shell environment, after the policy, does
  not carry the reviewer variables.
- Have inspan put the variables into `shell_environment_policy.set` on the
  launch, where the policy cannot strip them.

## Decision outcome

Chosen option: refuse, because inspan cannot change how T3 launches Codex.
The second option needs a `-c shell_environment_policy.set=...` argument
on the Codex command line, and for a T3 provider instance only the user
can put it there, in the instance's launch arguments. So inspan judges, and
prints the argument that makes an instance pass:
`inspan github-app reviewer-env --codex-args`.

For a Codex instance, inspan reads the layers that set the policy, in
Codex's order: `/etc/codex/config.toml`, the instance's CODEX_HOME
`config.toml` (its home path, its shadow home, its own `CODEX_HOME`, the
T3 server's `CODEX_HOME`, or `HOME/.codex` for the `HOME` Codex gets), the
`<profile>.config.toml` a `--profile` launch argument selects, and the
launch arguments' `-c` overrides. It skips the home's files when
`--ignore-user-config` tells Codex to, and reads `CODEX_HOME` verbatim, as
Codex does: a relative `CODEX_HOME` or `HOME`, or neither, is refused, and
so is a Windows instance with no `CODEX_HOME`, whose fallback is the
profile folder rather than `HOME`. It takes the launch arguments as T3
does: `T3CODE_CODEX_LAUNCH_ARGS` in the instance's environment, else on
the T3 server, else the instance's own, after T3's managed policy, which
can pin or lock them and drops the server's override. It refuses the
instance unless the policy's `set` pins every reviewer variable to its
value, after `include_only`: an inherited value is not enough, because a
login shell's exports can replace it. It also refuses an instance whose
Codex home T3 manages, one on a machine whose `/etc/codex/requirements.toml`
or `managed_config.toml` sets the policy, and one whose launch inputs
depend on a value inspan cannot read: a secret, or the T3 server's
environment when inspan cannot read it.

The printed argument is two overrides:
`-c shell_environment_policy.set={...}` and
`-c shell_environment_policy.include_only=[]`, so no lower layer's
`include_only` or `filters` drops what `set` pins.

Where inspan does start Codex itself, in
`inspan github-app reviewer-env -- codex ...`, it takes the second option:
it passes the same two overrides ahead of the command's own arguments,
judges the whole command line, and starts nothing when the caller's own
arguments would still drop a variable.

### Consequences

- Good: a Codex reviewer that `inherit = "core"` would expose is refused,
  and the slot's `problem` names the argument that fixes it.
- Good: the printed argument wins over every config file layer, so an
  instance that carries it passes whatever the user's own Codex config
  says.
- Bad: every Codex reviewer instance needs the printed argument, including
  one whose policy would have inherited the variables.
- Bad: inspan does not read Codex's project layers (`.codex/config.toml`
  in a trusted review checkout), enterprise cloud config, or macOS managed
  preferences. These rank below the launch arguments' `-c` overrides, so
  an instance with the printed argument keeps the variables.
- Bad: inspan does not read shell startup files. Codex runs a command in
  the user's login shell, and a file such as zsh's `.zshenv` runs after
  Codex sets the environment, so one that exports `GH_TOKEN` or changes a
  reviewer variable overrides `set`. That reaches any reviewer whose shell
  reads the file, not only Codex, so it is a separate fix.
- Bad: the instance's launch arguments carry absolute paths into inspan's
  state directory, so moving that directory means printing them again.
