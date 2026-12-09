---
status: "superseded by ADR 0053"
date: 2026-12-08
---

# Turn off shell startup files for reviewers, and refuse what stays on

## Context and problem statement

A review thread runs with no GitHub credentials. inspan gives its T3
provider instance an environment that blanks the token variables and points
`gh` and git at empty config, and ADR 0047 pins that environment for Codex.
The agent runs each command in the user's shell. zsh reads `/etc/zshenv`
and `$ZDOTDIR/.zshenv`, which is `~/.zshenv` by default, for every
`zsh -c`, after the agent sets the environment. A login shell also reads
`~/.zprofile`, `~/.profile` or `~/.bash_profile`. A startup file that
exports `GH_TOKEN` or sets `GH_CONFIG_DIR` puts the user's login back, as
issue #799 reports.

What the agents do, observed with strace and a home folder whose startup
files export `GH_TOKEN`:

- Codex 0.174 runs the user's login shell, `zsh -lc` or `bash -lc`, once
  per session to snapshot it. It runs each command through a `<shell> -c`
  wrapper that loads the snapshot, puts the `set` variables back, and
  starts the command in a fresh `<shell> -c`. That inner zsh read
  `~/.zshenv`, so the token reached the command. The zsh snapshot sources
  `$ZDOTDIR/.zshrc`, and the bash snapshot sources `~/.bashrc`. With the
  `shell_snapshot` feature off, Codex runs each command as `<shell> -lc`
  unless `allow_login_shell = false`.
- Claude Code 2.1 runs the user's login shell once to snapshot it. The
  snapshot sources `~/.zshrc` or `~/.bashrc` from `HOME` whatever `ZDOTDIR`
  says, and keeps functions, aliases and `PATH` only. Claude Code runs each
  command as `<shell> -c`. Under zsh, the token reached the command through
  `~/.zshenv`.

With `ZDOTDIR` set to an empty folder, the token reached no command under
either agent.

## Considered options

- Turn the files off: set `ZDOTDIR` to an empty folder inspan owns, set
  `BASH_ENV` and `ENV` to empty, and keep Codex off a login shell.
- Refuse a reviewer instance whose shell would read a startup file inspan
  cannot vouch for, when that file changes a reviewer variable.
- Both.

## Decision outcome

Chosen option: both. Turning the files off covers the user's own files,
which are the common case, and refuses no one. It cannot cover the system
file zsh reads for every command, `/etc/zshenv` or `/etc/zsh/zshenv` on
Debian, so inspan checks that file by running it.

- The reviewer environment gains `ZDOTDIR`, set to `reviewer/zdotdir` in
  the state directory, which inspan creates empty and keeps empty, with no
  `.zwc` file either. It also gains `BASH_ENV`, `ENV` and
  `CLAUDE_ENV_FILE`, set to empty, and `SHLVL=1`, which keeps bash from
  reading `~/.bashrc` when it sees `SSH_CLIENT` at the first shell level.
- `--codex-args` gains `-c allow_login_shell=false`, and inspan refuses a
  Codex instance whose launch arguments do not set it. A config file does
  not count, since a trusted project's config ranks above it.
- For every instance, inspan starts each `zsh` and `bash` it finds on its
  own `PATH`, in the usual system folders, as the account's login shell,
  or on the `PATH` or named by `SHELL` or `CLAUDE_CODE_SHELL` in the
  instance's environment (else the T3 server's), as
  `<shell> -c` with the instance's command environment, and reads the
  environment back with `env -0`. It refuses the instance when a reviewer
  variable comes back changed, or when the shell fails or takes more than
  10 seconds. The shell prints a marker before the environment, so a
  startup file's own output is not read as a variable. `reviewer-env --
  <command>` runs the same check and starts nothing when it fails.

inspan runs the startup files and reads the environment they leave,
because a file can source others or compute a value, and only running it
shows what a command would get.

### Consequences

- Good: a reviewer whose `~/.zshenv` exports `GH_TOKEN` cannot print it
  from a shell command, under Codex or Claude Code.
- Good: inspan refuses an instance whose system startup file changes a
  reviewer variable, and the refusal names the shell and the variable.
- Bad: every existing reviewer instance needs the environment and the Codex
  launch arguments printed again, since both gained entries.
- Bad: functions and aliases from `~/.bashrc`, and for Claude Code
  `~/.zshrc`, still reach commands through the agent's snapshot. They
  cannot change an exported variable, but one that runs `gh` with a token
  inline still works.
- Bad: inspan checks only the `zsh` and `bash` it finds, so it does not
  check a login shell such as fish, and on Windows it checks no shell.
- Bad: judging a reviewer now starts a shell per instance, and each start
  runs the system startup files. inspan runs the check off the async
  runtime, so a slow start does not hold up other requests.
- Bad: the check runs each shell with the reviewer environment, `PATH`
  and `HOME` only, so a system file that changes a reviewer variable only
  when another variable is set gets past it. Claude Code's own settings
  and hooks are not read, and a command that sources a startup file on
  purpose, such as `bash -l`, still reads it.
