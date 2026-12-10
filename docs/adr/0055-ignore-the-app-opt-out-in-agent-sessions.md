---
status: accepted
date: 2026-12-10
---

# Ignore the App opt-out in agent sessions

## Context and problem statement

ADR 0030 gave each session an opt-out: `INSPAN_GITHUB_APP=off` turned the
`gh` link and the credential helper off, so the session ran with the user's
own login. The worker procedure then told workers to check their identity
with `INSPAN_GITHUB_APP=off gh api user`, because an installation token
cannot read `/user`. Workers carried the prefix on to `gh pr create` and
other calls, and opened pull requests as the user instead of as the App's
bot (issue #931). Changes under issue #880 refuse the `gh` commands that
print or change the user's login in agent sessions, but the opt-out lifted
those refusals too.

The only processes that need the opt-out are inspan's own: the service's
`gh` calls and `inspan update`'s provenance check choose their own
credential and must not be re-routed by the `gh` link.

## Decision drivers

- `INSPAN_GITHUB_APP` cannot move an agent session's `gh` or git on to the
  user's GitHub login.
- inspan's own `gh` calls keep the credential they chose.
- An agent that still sets the opt-out learns why it did nothing.

## Considered options

1. Ignore the opt-out in agent sessions.
2. Honour it in agent sessions for read-only commands, such as `gh api
   user`, only.
3. Keep the opt-out, and fix only the worker procedure.

## Decision outcome

Chosen: option 1. A process with `T3CODE_THREAD_ID` set is an agent
session, and `INSPAN_GITHUB_APP` no longer changes that. When the variable
is `off` in an agent session, the `gh` link and the credential helper write
one line to standard error saying it has no effect, and route as usual.

inspan's own `gh` calls, in the service and in `inspan update`, run `gh`
with `T3CODE_THREAD_ID` removed from its environment, so the link sees a
process that is not an agent session and passes the call through with the
`GH_TOKEN` inspan set, or none. The installed systemd unit and launchd agent
set only `RUST_LOG` and `PATH`, and a board update passes a fixed list of
variables that leaves `T3CODE_THREAD_ID` out. Those launchers do not set
the variable, but a service manager whose own environment carries it, or a
service started from an agent's shell, would pass it on. Removing it at
each `gh` call holds whatever the service inherited, and covers `inspan
update` run from an agent's shell too.

Option 2 would keep a path from an agent's shell to the user's login, and
deciding which `gh` commands are read-only is a classifier that `gh api -X`,
GraphQL mutations and aliases make easy to get wrong. An agent does not need
to read the user's login: with the App wired, `Resource not accessible by
integration` from `gh api user` is the identity check passing. Option 3
leaves the binary honouring a prefix any agent can still pick up from old
context.

This replaces ADR 0030's opt-out bullet. The rest of ADR 0030 stands.

### Consequences

- Good: an agent that copies `INSPAN_GITHUB_APP=off` from old context still
  opens its pull requests as the App's bot.
- Neutral: this does not change the fallback of ADR 0030 and ADR 0033. When
  the App cannot serve a `gh` call, such as a failed mint, the call still
  runs on the user's login. It warns once; an owner without an
  installation, or a repository outside it, warns only on a fresh lookup,
  not while the miss is cached.
- Bad: a person running `gh` in a shell that carries `T3CODE_THREAD_ID` has
  no per-session way back to their own login. They run it from a terminal
  outside T3 Code, or remove the wiring with `inspan github-app setup
  --remove`.
