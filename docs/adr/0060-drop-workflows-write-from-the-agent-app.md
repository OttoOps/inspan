---
status: accepted
date: 2026-12-13
---

# Drop Workflows write from the agent App

## Context and problem statement

ADR 0029 gave the agent GitHub App Workflows read and write. The required
`ai-review` status comes from the `ai-review gate` workflow, which runs from
the pull request's own branch with Statuses write. An agent holding an
installation token could push a changed workflow to a branch, and that
workflow's run could post a passing `ai-review` status on another pull
request's head commit. Code owner review stops the pull request that changes
`.github/` from merging, but not the run on its branch. Issue #933.

## Decision drivers

- No workflow on a branch the App pushed can set `ai-review` on a commit.
- Keep the ruleset and the gate as they are.
- Agents lose as little ordinary work as possible.

## Considered options

1. Drop Workflows write from the App.
2. Make `ai-review` a ruleset-required workflow that runs from `main`.
3. Pin the `ai-review` check to GitHub Actions only.

## Decision outcome

Chosen option 1. The App has no Workflows permission, in
`docs/src/github-app-manifest.json` and on the live installation. GitHub
refuses a push through the App that creates or changes a file under
`.github/workflows/`, so every workflow definition on a branch an agent
pushed came from `main` or from a person's push. A change to a workflow is pushed by the user
from a terminal outside T3 Code with their own login, and code owner review
already asks for their approval of `.github/`.

Option 3 is already in place and does not help: every workflow in the
repository posts its statuses as GitHub Actions, so the pin cannot tell the
gate from a branch's own workflow. Option 2 was declined. The
`ai-review-skip` label path is separate, issue #932.

This amends the App bullet of ADR 0029. The rest of it stands.

### Consequences

- Good: a workflow definition on a branch can no longer forge `ai-review`,
  because no branch an agent pushed carries a workflow a person did not
  push.
- Bad: an agent cannot push a branch that changes `.github/workflows/`. The
  user pushes it.
- Bad: the App can still push changes to `.github/scripts/`, which
  `mutants-nightly` runs with Statuses write when someone dispatches it on a
  branch. Only a person can dispatch it, since the App's Actions permission
  is read only, and the contribution guide says to dispatch only on a
  trusted branch. Issue #1057 moves the status out of the job that runs
  branch code.
- Neutral: a branch pushed before the change can still carry a workflow the
  App pushed. When this was written, no branch on `origin`
  changed `.github/workflows/` from `main`.
- Neutral: the live App's permissions change in the organization's settings.
  GitHub applies a removed permission to every installation at once, with no
  approval, and merging the manifest changes no live installation.
