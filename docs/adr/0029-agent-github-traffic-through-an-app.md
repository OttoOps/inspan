---
status: accepted
date: 2026-12-02
---

# Agent GitHub traffic through a GitHub App

## Context and problem statement

Every agent session calls the GitHub API as the user: `gh`, the service's own
`gh` calls, and git pushes over HTTPS. All of those requests share one
per-user bucket. GitHub's REST rate-limit page says requests made with a
personal access token "count towards your personal rate limit of 5,000
requests per hour", and requests a GitHub App or OAuth app makes on the user's
behalf "reduce the remaining budget available for lower-limit authentication
methods". More personal tokens therefore add nothing. The secondary limit on
content creation, about 80 writes a minute and 500 an hour, is per account or
token too. The organization's Team plan does not raise either limit, and the
Terms of Service allow one free machine account, which would be one more
shared bucket.

A GitHub App installation has a bucket of its own. The same page says
installation tokens "use the installation's minimum rate limit of 5,000
requests per hour". It adds 50 an hour for each repository past 20 and each
organization user past 20, and "the rate limit cannot increase beyond 12,500
requests per hour". GraphQL gives an installation 5,000 points an hour on the
same scaling. Issue #560 asks for agent traffic to move onto an App
installation. The research behind it is in the "GitHub alternatives for agent
scale" report.

## Decision drivers

- Agents get a bucket that the user's interactive work does not share.
- No long-lived secret beyond the App's private key, which stays on the
  machine with mode `0600`.
- A token never shows up in logs, board output or errors.
- Minting stays cheap enough to run before every `gh` call and every git
  push.
- The release App from ADR 0017 keeps its own bucket and its narrow
  permissions.

## Considered options

1. A second user account for agents, with its own personal access token.
2. A dedicated GitHub App for agents, with installation tokens minted locally
   by `inspan`.
3. Reuse the release-plz App from ADR 0017.

## Decision outcome

Chosen option 2.

- **App.** A private App on OttoOps, registered from
  `docs/src/github-app-manifest.json`. It has no webhook. Contents, Pull
  requests, Issues and Workflows are read and write. Checks, Statuses,
  Actions and Metadata are read only.
- **Config.** `githubApp` holds `appId`, which is the client ID or the App
  ID, `privateKeyPath`, and an optional `installations` map from account name
  to installation ID. For an account the map leaves out, `inspan` calls
  `GET /orgs/{owner}/installation`, then `GET /users/{owner}/installation`,
  and caches the answer. A 404 from the mint for a cached installation sends
  it back to the lookup once, which covers an App that was installed again.
- **Minting.** `inspan github-app token` signs an RS256 JWT with `iat` 60
  seconds in the past and `exp` 9 minutes ahead, then calls
  `POST /app/installations/{id}/access_tokens`. GitHub's tokens live an hour.
  The command writes the token to `github-app-tokens.json` in the state
  directory with mode `0600`, under a lock file so that concurrent commands
  keep each other's entries, and reuses it until 5 minutes before it expires.
  Signing uses `ring`, which rustls already brings in, so the change adds no
  JWT or RSA crate.
- **Output.** `token` prints the token for `GH_TOKEN`.
  `credential get` answers git's credential helper protocol for https URLs on
  github.com whose owner has an installation, with the user name
  `x-access-token`. Anything else gets no answer, so git falls through to its
  other helpers. Only these two outputs carry the token. Errors show GitHub's
  status and message, with anything shaped like a GitHub token redacted.
- **Scope.** This decision covers minting. Pointing agent sessions'
  `gh`, git and the service's own `gh` calls at the App is the second PR of
  #560.

Option 1 adds one bucket at the cost of the Terms of Service's single free
machine account, needs a long-lived token, and leaves the agents' identity a
user. Option 3 would put agents and releases in one bucket and give the
release App write access to issues and pull requests that it does not need.

### Consequences

- Good: agents' API calls stop counting against the user's 5,000 an hour, and
  the installation's limit grows with the organization.
- Good: pull requests an agent opens show the App's bot as their author, so
  the user can approve them.
- Good: a stolen cached token is good for an hour at most.
- Bad: the App's private key is a new secret on the machine. Whoever reads it
  can mint tokens for every repository the App's installations cover.
- Bad: the secondary content-creation limit still applies to the App, so a
  write throttle is still needed. It is a follow-up.
- Bad: git sends the repository path to a credential helper only with
  `credential.useHttpPath` set, so the wiring must set it for github.com.
