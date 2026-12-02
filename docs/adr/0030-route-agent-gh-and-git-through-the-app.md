---
status: accepted
date: 2026-12-02
---

# Route agent `gh` and git through the agent App

## Context and problem statement

ADR 0029 gave agents a GitHub App and `inspan github-app` to mint its
installation tokens. Nothing used them yet. Issue #560 asks for agent
sessions' `gh`, their git pushes over HTTPS, and the service's own `gh` calls
to use the tokens. Your interactive `gh` and git must not change. T3 Code
sets `T3CODE_THREAD_ID` in every agent it runs, and that variable is the
only thing that tells an agent's process from yours.

`gh` reads `GH_TOKEN` from its environment and has no hook that could mint a
token per call. Installation tokens live an hour and belong to one account,
so a token set once when the session starts would expire, and would be wrong
for a repository with another owner. Git asks its credential helpers in the
order the config lists them. `gh auth setup-git` writes an empty entry, which
clears the list, then its own helper.

## Decision drivers

- Harness-neutral: Claude Code, Codex and any other agent T3 Code runs get
  the same routing, with no change to the harness.
- Your own sessions keep exactly today's behavior.
- Every failure falls back to your own login with one line on standard
  error, and never fails the command.
- An owner without an installation costs no lookup on every call.

## Considered options

1. A shell function or alias for `gh` in your shell profile.
2. Hooks in each agent harness that set `GH_TOKEN` when the session starts.
3. A link named `gh` to `inspan`, ahead of the real `gh` on `PATH`. Called
   as `gh`, `inspan` sets `GH_TOKEN` in agent sessions, then runs the real
   `gh`.

## Decision outcome

Chosen option 3, with `inspan github-app setup` as the one command that
wires it, and that the installers run whenever `githubApp` is set.

- **`gh` link.** Called as `gh`, `inspan` finds the next `gh` on `PATH`
  that is not itself. In an agent session, with no `GH_TOKEN` or
  `GITHUB_TOKEN` already set and `GH_HOST` unset or github.com, it reads the
  owner from `-R`/`--repo`, then `GH_REPO`, then a pull request or issue URL
  argument, then a `repos/OWNER/` path given to `gh api`, then the current
  repository's remote. It sets `GH_TOKEN` and
  replaces itself with the real `gh`, so exit codes, signals and stdio pass
  straight through. Outside agent sessions it only runs the real `gh`.
  `setup` never replaces a `gh` it did not make.
- **git.** `setup` puts `inspan github-app credential` first in the
  `credential.https://github.com.helper` list, after the last empty entry.
  The helper answers only in agent sessions, so git outside them goes on to
  `gh`'s helper as before. Git runs a helper at the repository's top level,
  so the helper reads the owner from the request's path when there is one.
  Otherwise it reads the checkout's remote URLs, after `insteadOf` and
  `pushInsteadOf` rewrites, and answers only when their github.com URLs
  share one owner. After a successful push git sends the token it used to
  every helper's `store`, so `setup` wires git only when the list has an
  empty entry with nothing but `gh`'s helper, which stores nothing, after
  it. Otherwise it leaves git alone and says why. Each `credential get`
  checks the chain again, a repository's own config and path-scoped helpers
  included, and answers nothing when another helper is in it.
- **`useHttpPath`.** With the chain held to `gh`'s helper, `setup` also sets
  `credential.https://github.com.useHttpPath`, as ADR 0029 expected, so a
  push to any URL names its own owner. Set globally next to a storing
  helper, it would change the key that helper files your credentials under,
  which the wiring rule above rules out for the global chain.
  `inspan.setUseHttpPath` records that `setup` set it, so `setup --remove`
  unsets it only then, and takes the helper entry out.
- **Opt-out.** `INSPAN_GITHUB_APP=off` turns the routing off for one session.
- **Fallback.** No `githubApp`, an owner without an installation, or a
  failed mint leaves the command on your own login, after one line on
  standard error. The token cache now also records owners that have no
  installation, for 15 minutes, and only a fresh miss warns.
  `inspan github-app token` always looks again.
- **Service.** `GhCli` mints for the `owner` its GraphQL variables carry and
  passes it as `GH_TOKEN`, or for the batched reads, for the `o0`, `o1`, ...
  owners when they all match. Writes that carry only node IDs, such as
  labels, issue links and status moves, run under the owner their caller
  names through a task-local scope, and an issue link only when both issues
  share an owner. Merges and merge-queue entries stay on your login, which
  keeps your bypass rights on the repository's rules.
  It logs a fallback warning once for each owner and reason. `inspan update`
  verifies the build attestation with an OttoOps installation token, then
  with your login.

Option 1 changes your own shell, is not loaded by every harness's command
runner, and cannot tell an agent's shell from yours at definition time.
Option 2 needs a hook for each harness, and a token set at session start
expires after an hour.

### Consequences

- Good: no harness changes, and Windows still gets the git half.
- Bad: a machine whose github.com helpers are not exactly `gh auth
  setup-git`'s keeps agents' git on the user's login.
- Good: `gh` and git outside agent sessions run the same programs with the
  same arguments and environment as before.
- Bad: the link works only when `inspan`'s folder comes before the real
  `gh` on `PATH`. `setup` reports when it does not.
- Bad: every `gh` call and every git credential request pays for one extra
  process start, plus a token cache read in agent sessions.
- Bad: in an agent session, `gh api user` fails, because an installation
  token cannot read `/user`. The worker skill's identity check names the
  opt-out for reading your own login.
- Bad: a command that names one owner's repository, run from another owner's
  checkout, can pick the wrong installation when it names the owner in a way
  the link does not read. It then fails as the App rather than as you.
- Bad: a storing helper set in one repository's own config sees the global
  `useHttpPath`, so it files that repository's credentials by path from then
  on. In agent sessions the helper refuses to answer there.
- Neutral: Windows gets no `gh` link.
