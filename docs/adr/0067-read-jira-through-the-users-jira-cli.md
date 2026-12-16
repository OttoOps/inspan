---
status: accepted
date: 2026-12-16
---

# Read Jira through the user's own Jira CLI

## Context

A Jira map run ([#1201](https://github.com/OttoOps/inspan/issues/1201))
needs each ticket's summary, description, status and relationships. Launch
only parses a Jira key or browse URL ([ADR 0014](0014-user-level-tracker-config.md)),
so the service can't read the ticket today. [#1202](https://github.com/OttoOps/inspan/issues/1202)
asks for a read path that keeps tracker credentials out of config, prompts,
logs and persisted runs.

Jira comes in two shapes. Jira Cloud sites sit at the root of their host, such
as `acme.atlassian.net`. Server and Data Center sites often sit under a context
path, such as `https://jira.acme.example/jira`. One host can serve more than
one site. GitLab already reads through the user's signed-in `glab`, named per
host in `forges`.

## Considered options

1. Run the user's own [jira-cli](https://github.com/ankitpokhrel/jira-cli)
   (`jira issue view <KEY> --raw`), named per site, with an optional jira-cli
   config file for each site.
2. Run Atlassian's own CLI, `acli`.
3. Have the service call an upstream Atlassian MCP server.
4. Call the Jira REST API with an API token kept in Inspan's config.

## Decision

Chosen option 1.

- **Sites.** A site is `http://` when it is served over plain HTTP, its host,
  its port when that isn't the scheme's default, and its context path, such as
  `jira.acme.example/jira` or `http://jira.acme.example:8080/jira`. Host case
  and trailing slashes don't matter; context path case does. A URL's port is
  its scheme's default when it names none, so `https://jira.acme.example:80/jira`
  is `jira.acme.example:80/jira`, and HTTP and HTTPS on one host and port are
  two sites. A configured site starts with `http://` for a Jira served over
  plain HTTP, so a bare key's browse URL keeps that scheme. `trackers.sites` names each site the service
  may read, with the command to run (`jira` by default) and the jira-cli config
  file to pass as `--config`. A browse URL carries its own site. A bare key
  gets its site only from `trackers.jira.<KEY>.site`. An unmapped key, or a
  key mapped to a project with no site, reads as `inaccessible` with reason
  `unmapped`. It never falls back to `trackers.hosts` or to another site. A
  `trackers.jira` entry with a `site` routes launches only for bare keys and
  for browse URLs on that site, so the same key on another site goes to
  `trackers.hosts` or to an explicit project. A Jira launch that sees the
  config change between choosing its project and dispatching its thread stops
  and asks to be launched again.
- **What a read returns.** `--raw` prints Jira's own REST answer: API v2 on
  Server and Data Center, where the description is wiki markup, and API v3 on
  Cloud, where the service flattens the description from Atlassian Document
  Format to text, keeping link targets and dates. The read keeps the summary,
  description, status and status category, parent, subtasks and issue links,
  with a browse URL on the same site for each related ticket. The parent is
  Jira's `parent` field. A Data Center Epic Link is a custom field, which this
  read leaves to the hierarchy work in
  [#1203](https://github.com/OttoOps/inspan/issues/1203).
- **Verdicts.**
  - `complete`: Jira answered in full.
  - `partial`: the answer was cut short, a field was missing from it, or a
    field ran past the read's bounds (64 KiB of description, 200 subtasks,
    200 links). Each gap is named.
  - `inaccessible`: the read can't be used. Its reason says why: `unmapped`,
    `noAccess` (no CLI for the site, its config file can't be read, it
    signs in with the same login as another configured site's, or another
    site's config file can't be read to compare logins),
    `denied` (HTTP 401 or 403), `missing` (HTTP 404), `moved` (Jira answered
    with another key), `wrongSite` (the config file names another server, so
    nothing was sent, or the answer's `self` URL is on another site), or
    `unreachable` (the CLI failed and the service has no earlier read).
  - `stale`: the CLI failed, so the read is the last good answer, with
    `fetchedAt` and `ageSecs`.
  Only a `complete` read whose status category is `done` counts as done.
- **Credentials stay in the CLI.** The service passes only the issue key, the
  `--raw` flag and a config file: the site's `config`, or jira-cli's default
  file when the site names none. It clears every `JIRA_*` variable from the
  CLI's environment, because jira-cli lets `JIRA_SERVER` and `JIRA_API_TOKEN`
  override its config file. The server and login then come from that file,
  so a variable set for another tool can't send a request or a token to
  another site. With `JIRA_API_TOKEN` cleared, jira-cli 1.7.0 refuses to start
  unless `.netrc` or the system keychain holds a token for that login, and it
  then sends the file's `api_token` when the file sets one, else that token.
  Before each read the service reads that file, a regular YAML file of at most
  256 KiB with no merge key at its root, one `server` key and at most one
  `login` key (both matched ignoring case, as jira-cli does). It runs the CLI
  only when that `server` is the site being read, and then passes the CLI a
  private copy of the file it checked rather than the file itself, so a file
  replaced after the check can't send that request elsewhere. The copy sits in
  a new directory under `$XDG_RUNTIME_DIR`, or the system temp directory,
  that only the user can open, and the service removes it when the CLI
  exits. jira-cli
  finds a `.netrc` token by host and login and a keychain token by login
  alone, so the service also refuses a site whose file signs in with the same
  login as another site in `trackers.sites`, or whose login it can't compare
  because another site's file can't be read, before anything is sent. It keeps
  the server, the login and a fingerprint of the file, and the copy only for
  the length of the call. The CLI's error text never reaches a read: a
  failure names one of a few fixed causes (no config file, server unreachable,
  untrusted certificate) or says to run the CLI by hand. The last good read of
  each ticket is kept in memory only, for the CLI, config path and config file
  contents that took it. After the call the service keeps the read, or
  answers from memory, only when the config wasn't reloaded during the call
  and the config file still has the contents that took it. A read of that
  ticket on that site with other access, a refused read of it there, or a
  reload during that read's call drops the kept read for good, so changing
  the config back doesn't restore it. A bare key that loses its site reads
  nothing there, so it leaves the kept read alone.

Option 2 reads Jira Cloud only, so it can't reach the Server and Data Center
sites that context paths exist for. Option 3 has the same gap: Atlassian's
remote MCP server serves Cloud only, and the service would have to hold and
renew its sign-in. The community servers that reach Server and
Data Center take an API token in their own environment, which would put a
credential in Inspan's upstream config. Option 4 puts the token in Inspan's
config file, where the issue rules it out.

## Consequences

- Good: one read path covers Cloud, Server and Data Center, and same-key
  tickets on different sites can't mix.
- Good: Inspan holds no Jira credential. Signing in, token renewal and proxy
  settings stay with jira-cli, as they do with `glab` for GitLab.
- Bad: reading Jira needs jira-cli installed and signed in for each site, with
  its token in `.netrc` or the keychain rather than `JIRA_API_TOKEN`. The read
  depends on jira-cli's `--raw` output and on its
  `Received unexpected response 'NNN ...'` error line.
- Bad: jira-cli finds a token by host and login in `.netrc` and by login alone
  in the keychain, never by context path. Inspan refuses two sites in
  `trackers.sites` that share a login, so each site needs its own, and a site
  whose config file it can't read stops reads on every other site until that
  file is fixed or the site removed. It can't
  see a jira-cli config it doesn't name, so a login shared with one of those
  can still pick up that config's token.
- Bad: each read writes a copy of the site's config file, which can hold an
  `api_token`, to a directory only the user can open, for the length of the
  call. A crash during the call can leave it there until that directory is
  cleared.
- Bad: jira-cli holds Jira's whole answer in memory before it prints it.
  Inspan bounds what it reads from the CLI, and the CLI's own memory stays
  unbounded.
- Bad: Jira answers 404 both for a missing ticket and for one the account
  can't see, so `missing` can mean either.
- Neutral: a single-ticket read isn't paginated. A list read, such as finding
  a map's children ([#1203](https://github.com/OttoOps/inspan/issues/1203)),
  reports a short page as `partial` with the same verdicts.
- Neutral: a site with no CLI reads as `noAccess`. A later change reads such
  sites through the agent's approved Jira connector.
