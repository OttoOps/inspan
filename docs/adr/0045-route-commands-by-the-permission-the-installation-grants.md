---
status: accepted
date: 2026-12-08
---

# Route commands by the permission the installation grants

## Context and problem statement

The `gh` link in agent sessions (ADR 0030, ADR 0033, ADR 0044) sends the
agent App's token with `gh api`, `cache`, `issue`, `label`, `pr`,
`release`, `run`, `workflow` and the `gh repo` commands that name an
existing repository. Each of those needs only permissions that every
installation of the App holds, so the link checks only that the
installation reaches the repository. Issue #626 asks it to route more
commands that name one repository or owner: `gh secret`, `variable`,
`ruleset`, `attestation`, and `gh repo create` and `fork` for an
organization.

These commands need permissions the App's manifest does not request, such
as Secrets, Variables, Attestations and Administration. An installation
that lacks one answers 403 or 404, which the user's login would not, so
reaching the repository is no longer enough. Some of them also act on a
whole owner (`--org`, `--owner`), on a personal account the App cannot
act for (`gh repo create` for a user), or on a second repository (a fork's
source, a template).

## Decision drivers

- The App's token goes only where it can do what the command asks.
- Any form the link cannot size keeps the user's login.
- No extra GitHub call for the commands routed before.

## Considered options

1. Route the new commands on reachability alone, and let a 403 or 404 tell
   the agent to retry with `INSPAN_GITHUB_APP=off`.
2. Check each command's permissions against the permissions GitHub
   returns with the minted token, and keep the user's login where any is
   missing.
3. Ask GitHub for the installation's permissions
   (`GET /app/installations/{id}`) before each such command.

## Decision outcome

Chosen option 2.

- **Permissions.** GitHub returns a token's permissions when it mints it.
  inspan keeps them with the cached token. Each newly routed command names
  the permission and level it needs, and the link uses the App's token only
  when the token holds them. `write` covers `read`, and `admin` covers both.
  A token cached before this change carries no permissions, so a command
  that needs one mints a fresh token.
- **Owner-wide commands.** A command that acts on an owner rather than a
  repository (`gh secret --org`, `gh variable --org`, `gh ruleset --org`,
  `gh attestation --owner`, `gh repo create`, `gh repo fork --org`) needs
  an installation set to all of the owner's repositories. With selected
  repositories, GitHub filters what the token sees, so a list could come
  back shorter than the user's.
- **Organizations.** `gh repo create` and `gh repo fork` need the owner to
  be an organization, since an installation token cannot create a
  repository for a person. inspan learns this from the installation lookup
  (`/orgs/OWNER/installation` before `/users/OWNER/installation`), or asks
  the first endpoint when the installation was configured, and keeps the
  answer in its cache.
- **Second repositories.** A template for `gh repo create` must have the
  new repository's owner and must be reachable. A fork's source must
  belong to the destination organization and be reachable, because the
  token is that installation's and cannot read another owner's private
  repository. inspan looks these repositories up on every such command,
  without its cache, even when the installation covers all of the owner's
  repositories, since GitHub redirects a moved repository's old name to its
  new owner.
- **Parsing.** The link reads these commands' options from per-command
  tables taken from `gh reference`, and keeps the user's login for any
  option the table does not hold and for an option missing its value.
  `gh secret` and `gh variable` ignore `gh repo set-default`, so without
  `-R` or `GH_REPO` they route only when every remote names one github.com
  repository. A form whose git commands would push or fetch with the token
  (`gh repo create --clone`, `--source`, `--push`, `gh repo fork --clone`,
  and `gh repo fork` where `gh` can prompt to clone) keeps the user's login.
- **Host.** An owner-wide command names no host, so `gh` sends it to its
  default host: `GH_HOST`, else the one host its config knows when it knows
  just one (`hosts.yml`, or the `hosts` key of `config.yml`). The link now
  reads both for every routed command, and keeps the user's login when
  either names one host that is not github.com, or cannot be read. It also
  keeps the user's login when either sets `api_host` for any host, or
  `config.yml` sets `http_unix_socket`, since `gh` then sends API requests
  and their token to that gateway or socket, and when a mapping repeats a
  key, where `gh` reads the first and a reader could take another. `config.yml`'s `prompt: disabled` counts, as in `gh`, when the
  link asks whether `gh` can prompt.

Option 1 turns a working command into a failing one whenever the
installation lacks a permission, which is the common case with the App's
own manifest. Option 3 adds a GitHub call per command, while the minted
token already carries the answer.

### Consequences

- Good: an installation granted Secrets, Variables, Attestations or
  Administration serves those commands, and one without them falls back
  with one line that names the missing permission.
- Good: the commands routed before keep their behaviour and their calls.
- Bad: the permission each command needs comes from GitHub's
  documentation and `gh`'s behaviour, not from a call GitHub makes for
  inspan. A wrong guess that asks for too much keeps the user's login; one
  that asks for too little would send the token where GitHub refuses it.
- Bad: the per-command option tables follow one `gh` release. An option a
  newer `gh` adds keeps the user's login until the table learns it.
- Neutral: `gh search`, `project`, `skill` and `agent-task` stay on the
  user's login (see the GitHub App guide for why).
