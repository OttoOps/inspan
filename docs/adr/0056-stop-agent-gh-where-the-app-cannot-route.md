---
status: accepted
date: 2026-12-10
---

# Stop an agent's `gh` where the App cannot route it

## Context and problem statement

ADR 0030 sends an agent's `gh` call to the user's own login, after one line
on standard error, whenever the App cannot serve it: `githubApp` unset, an
owner with no installation, or a failed mint. ADR 0033 added a repository
outside a selected-repositories installation to that list. While a miss was
cached, the call went to the user's login with no line at all.

Git does not work this way. Since issue #880, the credential helper answers
`quit=true` in an agent session wherever no App token applies, so git stops
rather than reach `gh`'s helper and the user's token. ADR 0055 closed the
opt-out that let agents choose the user's login. The `gh` fallback was the
last way left: a worker whose mint failed opened its pull request as the
user, although its identity check had passed (issue #940).

## Decision drivers

- A `gh` command the link routes for an agent never runs on the user's
  login: no pull request, comment, issue or other write it sends goes out
  under the user's name.
- A stopped command says why in one line, cached misses included.
- No read or write classifier. ADR 0055 rejected one, because `gh api -X`,
  GraphQL mutations and aliases make it easy to get wrong.

## Considered options

1. Stop every routed `gh` call the App cannot serve, for every reason, as
   git does.
2. Stop where the App is wired but fails or does not reach the repository,
   and keep the fallback for an owner with no installation and for
   `githubApp` unset.
3. Option 2, and also stop writes, but not reads, for an owner with no
   installation and for `githubApp` unset.

## Decision outcome

Chosen: option 1. In an agent session, a `gh` call that the link routes to
an owner exits 1 without running, when:

- `githubApp` is not set, or the config cannot be read;
- the App's key cannot be read, or minting or a lookup fails;
- the owner has no installation of the App;
- the owner's installation is set to selected repositories and leaves out a
  repository the command names. The line says to add that repository to the
  installation;
- the installation does not grant a permission the command needs, does not
  cover all repositories where the command needs that, or the owner is not
  an organization where the command needs one;
- `gh` cannot start with the expanded command.

It writes one line to standard error that gives the reason, then `gh stops
here instead of using your own GitHub login`. When the agent set
`INSPAN_GITHUB_APP=off`, ADR 0055's notice comes on the line before it. A miss cached in the last 15
minutes gives its reason too, and says it comes from that lookup.
`Route::Known` carries a cached miss's reason. The gh link and the
credential helper print it, and the service and `inspan update` still stay
quiet on it.

The rest is unchanged. The link does not route a command it cannot place on
an owner, such as `gh search`, a gist, a checkout whose remotes name no one
owner, or an alias it cannot read. Nor does it route a command that names
another host, or one run with `GH_TOKEN` or `GITHUB_TOKEN` already set.
Those run as given, with whatever login `gh` holds. The service's own calls
and `inspan update` still fall back, as ADR 0030 says. Neither runs in an
agent session.

Option 2 would leave agents able to open pull requests and issues as the
user on any account without the App, and the reason a worker reached such
an account is often a mistake, such as a wrong `-R`. Option 3 brings back
the classifier ADR 0055 rejected. It is also not needed: reading a
repository the App does not reach is rare work for an agent, and the user
can run it from a terminal outside T3 Code.

This amends the fallback bullet of ADR 0030 and the first decision driver
of ADR 0033 for the gh link in agent sessions. The rest of both stands.

### Consequences

- Good: `gh` and git agree. Where the App cannot act on a command the link
  routes, the agent stops and says why, and the command does not go out
  under the user's name. The commands the link does not route still can.
- Good: a failed mint or an uncovered repository shows up on the first
  call, rather than in a pull request opened as the user.
- Bad: agents cannot use `gh` at all on a repository the App does not
  reach, reads included, such as an upstream project's issues. The user runs
  those from a terminal outside T3 Code, or adds the repository to the
  installation.
- Bad: a transient GitHub error while minting fails the command where it
  used to succeed on the user's login. The agent retries it.
- Neutral: a repository just added to a selected installation stays stopped
  for up to 15 minutes, unless `inspan github-app token --repo` is run, as
  ADR 0033 already said for the fallback.
