---
status: accepted
date: 2026-12-03
---

# Route through the App only where its installation reaches the repository

## Context and problem statement

ADR 0030 routes agents' `gh`, their git pushes and the service's own `gh`
calls through the agent App by the repository's owner. An account can install
the App on all of its repositories or on selected ones. With a selected-repo
installation, a call to a repository outside the selection got a token for the
owner's installation, which cannot see that repository, and GitHub answered
404. The call failed instead of falling back to the user's login, which the
GitHub App guide promised for every case the App cannot serve. Issue #560 saw
`gh api repos/OWNER/NAME` and `gh pr list -R OWNER/NAME` fail this way in an
agent session.

## Decision drivers

- A repository outside the selection works on the user's login after one
  warning line, as an owner with no installation does.
- An installation set to all repositories costs no lookup beyond minting.
- A selected-repo installation costs no lookup on every call.

## Considered options

1. List the installation's repositories with its token through
   `GET /installation/repositories`, and cache the list with the token.
2. Ask GitHub about each repository through
   `GET /repos/OWNER/NAME/installation` with the App JWT, and cache each
   answer.
3. Retry a failed command on the user's login.

## Decision outcome

Chosen option 2.

- **Selection.** GitHub's answer to minting a token carries
  `repository_selection`. The token cache keeps it with the token. A token
  whose installation covers `all` repositories routes every repository of
  its owner with no further lookup. A token with `selected`, or a cached
  token from before this change that has no selection, checks the
  repository.
- **Reach.** For a selected installation, `GET /repos/OWNER/NAME/installation`
  answers with the installation that holds the repository, or 404, and
  redirects a renamed repository, which inspan follows on the same API
  host. The cache
  keeps each answer for 15 minutes, keyed by repository and installation, so
  a reinstalled App asks again. A miss warns on its fresh lookup only, like
  an owner with no installation, and while it is cached it skips minting,
  unless a live cached token says the installation now covers all
  repositories.
  `inspan github-app token --repo` always asks again.
- **Callers.** The `gh` link reads the repository as well as the owner from
  the places ADR 0030 lists, and adds any pull request or issue URL argument
  for another repository of the same owner. It also reads the repository
  argument of `gh repo view`, `clone` and the other `gh repo` commands that
  take one, and a `gh api` endpoint ahead of `-R` and `GH_REPO`, as `gh`
  does, filling its `{owner}` and `{repo}` placeholders from the rest of the
  list, inside a segment too, and falling back when it cannot. Every other
  `repos/OWNER/NAME` argument to `gh api` must be reachable as well. For
  `gh repo` commands every `OWNER/NAME`-shaped argument counts, except the
  value of an option that never names a repository, so an argument it
  cannot place falls back to the user's login rather than routing to the
  wrong repository. The rule throughout: an argument the link cannot place
  costs the App, never sends its token where it cannot reach. A `--hostname` argument naming another host,
  anywhere in the command, keeps it on the user's login, as do the `gh auth`
  and `gh config` commands and a `gh api` URL on any host but
  `api.github.com`. It follows `gh repo set-default`, including a default that names a
  repository with no remote, then ranks the checkout's remotes as `gh` does,
  in the order `upstream`, `github`, `origin`. It skips URLs given as the value of a
  text option such as `--body`, adds a `gh issue transfer` destination, and
  leaves `gh auth git-credential` on the user's login, because git runs it
  only after the credential helper below has decided. The service runs its
  own `gh` with the routing turned off, so the link never overrides the
  service's choice. The credential helper reads the repository from the
  request's path. Without a path it answers only for an installation set to
  all repositories, since git may push to a URL that names none of the
  checkout's remotes. The service reads `name` beside `owner`, or `r0`, `r1`, ...
  beside the batched `o0`, `o1`, ... owners, and node-ID writes run under
  the repositories their caller names. The App is used only when its
  installation reaches every named repository. A call that names an owner
  and no repository routes by owner, as before.

Option 1 pages through every selected repository on each new token and grows
with the selection, where a call needs one answer. Option 3 would run each
failing command twice, and a failure partway through a write cannot be
retried safely.

### Consequences

- Good: a selected-repo installation no longer breaks agents' work on the
  owner's other repositories.
- Good: an all-repositories installation makes no extra request.
- Bad: a repository just added to the selection stays on the user's login
  for up to 15 minutes, unless `inspan github-app token --repo` is run.
- Bad: switching an installation between all and selected repositories
  takes effect when the cached token is next minted, within the hour.
- Bad: a command that names an owner but no repository still uses the App
  and can fail as the App when the repository it reaches is outside the
  selection.
- Neutral: this supersedes ADR 0030's choice to route by owner alone.
