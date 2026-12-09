---
status: accepted
date: 2026-12-09
---

# Run reviewers on the main provider instances

Supersedes
[ADR 0047](0047-judge-a-codex-reviewer-by-its-shell-environment.md),
[ADR 0048](0048-turn-off-shell-startup-files-for-reviewers.md),
[ADR 0049](0049-take-codex-reviewer-pins-from-the-launch-arguments-only.md),
[ADR 0050](0050-refuse-codex-reviewers-on-windows.md),
[ADR 0051](0051-check-git-bash-for-windows-reviewers.md) and
[ADR 0052](0052-refuse-a-claude-code-reviewer-that-can-run-a-hook.md).

## Context and problem statement

In issue #577, a reviewer ran `git credential fill` and printed the user's
personal `gh` token into its thread, because git fell through to `gh`'s
credential helper. The fix (PR #758 and ADRs 0047 to 0052) ran reviewers only on T3
provider instances of their own. Each such instance had an environment that
blanked the token variables and pointed `gh` and git at empty config.
inspan screened every instance before it chose a reviewer: its environment,
Codex's `shell_environment_policy`, shell startup files, Claude Code
settings, hooks and plugins, and the Windows shells.

That design has three problems (issue #880):

- It costs a second copy of every provider, with its own sign-in and its
  own Claude home. A user whose only Antigravity instance holds
  credentials cannot run an Antigravity reviewer at all.
- It is not a boundary. The reviewer still runs as the user, so it can
  read the system keyring, the App's private key and any credential file
  by its path.
- It guards one door of several. Workers read the same untrusted issues,
  comments and code as reviewers, and they hold write credentials. T3's
  own GitHub tools, such as `pull_request_merge` and `comment_on_issue`,
  act with the user's login for any thread, and inspan cannot scope them.

A real per-thread boundary needs T3 Code to sandbox the provider process of
a review thread. We are not changing T3 or forking it.

## Decision drivers

- A reviewer runs wherever the configured reviewer model runs, with no
  extra provider instances.
- inspan does not claim a boundary it cannot hold.
- The leak that #577 found, an agent's git falling back to the user's
  login, is closed for every agent thread, not only reviewers.

## Considered options

- Keep the reviewer instances and their screening.
- Wrap each provider instance's binary in a bubblewrap sandbox that masks
  credential paths. This covers Claude Code and Antigravity, but not
  Codex, whose app-server is shared by every thread on an instance, and it
  leaves T3's GitHub tools open.
- Drop the reviewer instances, run reviewers on the main instances, and
  keep every agent session off the user's personal login.

## Decision outcome

Chosen option: drop the reviewer instances.

inspan removes `inspan github-app reviewer-env`, the screening of provider
instances, the `reviewerInstances` field of `wf.slot("review")`,
`wf.pick({ reviewer: true })` and the `INSPAN_REVIEWER` paths. The `review`
slot resolves its reviewer model on the provider instances T3 offers, like
any other model slot. A reviewer's `gh` and git go through the App like
any agent's (ADR 0030).

Later changes under issue #880 keep agent sessions off the personal login:
the git credential helper answers with an App token or stops git there,
and the `gh` link refuses the commands that would print the user's own
token.

### Accepted risk

An agent that a prompt injection turns against the user can still reach
what the user's account reaches: the system keyring and the App's private
key, through the session bus or by path, and T3's GitHub tools. That was
already true of every worker. Until the later changes above land, an
agent's `gh` and git still fall back to the user's own login wherever the
App cannot route them, so this decision alone does not close a leak like
#577. With those changes, it closes such accidental leaks, and the tokens
agents see stay short-lived and limited to what the App's installation
grants.

### Consequences

- Good: a reviewer needs no instance, Claude home or sign-in of its own,
  and any provider can review, Antigravity included.
- Good: about 2,200 lines of screening code and its Windows CI job go.
- Good: the review loop starts its reviewer the same way on every
  platform.
- Bad: a reviewer gets the same App token as a worker, which can write,
  where it used to get a read-only one.
- Bad: `wf.pick` refuses a call that still passes `reviewer`, so an older
  copy of the review-loop skill stops until the skills are updated.
