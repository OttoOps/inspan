---
status: "superseded by ADR 0053"
date: 2026-12-09
---

# Check Git Bash and cmd.exe for Windows reviewers

## Context and problem statement

ADR 0048 checks a reviewer's shell by running it: inspan starts each `zsh`
and `bash` it finds as `<shell> -c` with the reviewer environment, and
refuses the instance when a startup file changes a reviewer variable. On
Windows it found no shell, so it checked none (issue #848).

What Claude Code 2.1 runs on Windows, where ADR 0050 already refuses every
Codex reviewer:

- Claude Code runs its Bash tool in Git Bash on Windows. It takes the
  `bash.exe` or `sh.exe` that `CLAUDE_CODE_GIT_BASH_PATH` names, else
  `C:\Program Files\Git\bin\bash.exe`, else
  `C:\Program Files (x86)\Git\bin\bash.exe`, else the `bin\bash.exe` two
  folders above the `git.exe` on its `PATH`. Git Bash is bash, so a
  `bash -c` reads `BASH_ENV`, as on Linux.
- On every platform, Claude Code runs each command as `<shell> -c -l` when
  its shell snapshot failed or its file is gone. A login bash reads
  `/etc/profile` and the first of `~/.bash_profile`, `~/.bash_login` and
  `~/.profile`, and no variable turns them off. ADR 0048 did not check
  this case.
- Claude Code's PowerShell tool runs
  `<pwsh> -NoProfile -NonInteractive -Command`.
- Any command can start `cmd.exe /c`, which first runs the `AutoRun`
  commands from `HKCU` or `HKLM\Software\Microsoft\Command Processor`.
- On Windows, Claude Code sets `SHELL` to the Git Bash it found, but runs
  the shell `CLAUDE_CODE_SHELL` names first when that is a bash or zsh. Git
  Bash reads a login shell's `~/.bash_profile` from `HOME`.
- inspan reads the T3 server's environment only on Linux, so on Windows it
  cannot see a `CLAUDE_CODE_GIT_BASH_PATH`, `CLAUDE_CODE_SHELL`, `HOME` or
  `PATH` that Claude Code inherits from the server.
- Windows passes no environment variable into WSL unless `WSLENV` lists it.

## Considered options

- Run the ADR 0048 check on the Git Bash Claude Code would find, and on
  `cmd.exe`.
- Refuse every Windows reviewer instance.
- Also start PowerShell without `-NoProfile`, and refuse an instance whose
  profile changes a reviewer variable.

## Decision outcome

Chosen option: run the check on Git Bash and `cmd.exe`. It finds what
ADR 0048 finds on Linux, refuses no one whose shells are clean, and needs
no new reviewer variable, since the empty `BASH_ENV` and `SHLVL=1` from
ADR 0048 already turn off the user's own non-login bash files.

- On Windows, inspan checks the Git Bash at each place Claude Code looks:
  `CLAUDE_CODE_GIT_BASH_PATH` from the instance's environment (else the T3
  server's), the two `Program Files` paths, and the `bin\bash.exe` above
  each `git.exe` on inspan's own `PATH` and the instance's (else the T3
  server's). It checks every one it finds, not only the one Claude Code
  would pick first. It runs the probe with the `env.exe` beside that bash,
  or in Git's `usr\bin`, and passes the Windows system variables
  (`SYSTEMROOT`, `USERPROFILE` and the like) from its own environment.
  Variable names match without regard to case, as Windows does.
- Since inspan cannot read the T3 server's environment on Windows, it
  refuses an instance that is not Codex unless the instance's environment
  sets `CLAUDE_CODE_GIT_BASH_PATH` to the absolute path of a `bash.exe` or
  `sh.exe` that exists, `CLAUDE_CODE_SHELL` to empty or the absolute path
  of a bash or zsh, and `HOME` to an absolute path. Claude Code then runs
  only shells inspan checks, with the home folder inspan checks.
- For an instance that is not Codex, on every platform, inspan runs each
  shell's probe a second time as `<shell> -l -c` and refuses the instance
  when the login shell changes a reviewer variable.
  On Windows it accepts one change there: Git for Windows'
  `/etc/profile.d/env.sh` sets an empty `SSH_ASKPASS` to its own
  `git-askpass.exe`, a dialog that asks the person at the desktop and stores
  no credential, and refusing that would refuse every Git Bash.
- On Windows, inspan runs `cmd.exe /c` with the reviewer environment and
  reads `set` back (as UTF-16, with `/u`), and refuses the instance when `AutoRun` changes a
  reviewer variable. An empty variable and a missing one count as the same
  there, since none of the variables inspan sets to empty leads to a
  credential when it is unset instead.

PowerShell is not checked: Claude Code starts it with `-NoProfile`, and a
PowerShell profile is the only startup file it reads.

### Consequences

- Good: a Windows reviewer whose Git Bash startup file, login profile or
  `cmd.exe` `AutoRun` puts back `GH_TOKEN` is refused, and the refusal
  names the shell and the variable.
- Good: a Claude Code reviewer on Linux or macOS whose `~/.bash_profile` or
  `~/.profile` exports a token is refused too, which ADR 0048 missed.
- Good: a `windows-latest` CI job runs the Git Bash and `cmd.exe` tests
  whenever a change touches the reviewer environment, although Windows
  release builds stay paused (#123).
- Bad: a reviewer that is not Codex now starts each shell twice, and a
  login bash runs the system profile scripts, which can be slow.
- Bad: a user whose login profile exports a token for their own use can no
  longer run a Claude Code reviewer until they move that export out of it.
- Bad: every Windows reviewer that is not Codex needs
  `CLAUDE_CODE_GIT_BASH_PATH`, `CLAUDE_CODE_SHELL` and `HOME` in its
  environment.
- Bad: WSL is not covered. `wsl gh` or `System32\bash.exe` runs with the
  gh login and git config inside WSL.
- Bad: a command that starts PowerShell without `-NoProfile`, or a bash
  with `-l`, still reads that shell's profile, as ADR 0048 says of
  `bash -l`.
