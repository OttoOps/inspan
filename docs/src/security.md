# Security model

Inspan is a local, single-user service. It holds a T3 session with
`full-access` rights and runs code that a model wrote. The model below keeps
that code inside a sandbox and keeps the service off the network.

## Trust boundary

Any local process that can reach the loopback port directly acts with the
service's T3 session. That is the same trust boundary as the `t3` CLI for the
same user. [One-time approvals](#one-time-approvals) have a separate
browser check even on loopback.

The HTTP server splits `/mcp`, `/healthz`, `/reload`, `/update/ready`, `/capabilities`, `/slots` and `/upstream/*` from the web board (`/`,
`/api/*`) into separate middleware boundaries:

- `/mcp`, `/healthz`, `/reload`, `/update/ready`, `/capabilities`, `/slots` and `/upstream/*` are strictly loopback-only. When fronted by a proxy
  that adds trusted forwarding headers and rejects or overwrites non-public
  `Host` values, they refuse remote hosts, remote origins, and proxied requests
  even when remote board access is enabled.
- The board stays loopback-only by default (`board.remote` is off). When
  explicitly enabled behind an HTTPS reverse proxy such as Tailscale Serve,
  Caddy, nginx, or `cloudflared`, only the board routes accept requests for the
  configured `https://` origin, and every remote read and write route requires
  remote authentication.

`/upstream/login` and `/upstream/logout`, which start and end an upstream's
[browser sign-in](upstreams.md#browser-sign-in), also refuse any request a
browser sent, a loopback page's included.

See [ADR 0008](https://github.com/OttoOps/inspan/blob/main/docs/adr/0008-remote-board-trust-boundary.md)
for the split trust boundary and reverse-proxy trust assumptions.

## One-time approvals

An exception request contains public review details, so omit credentials
and private data. Ordinary board readers can see it. Answering a card,
posting a message, using voice or claiming a decision from a thread
cannot approve it. The decision route requires the board's settings
access, CSRF header, current card version and exact request id.

Approving also requires a separate `__Host-inspan_approvals` cookie.
The [owner pairs a browser](board.md#pair-for-approvals) from a terminal.
Approval and ordinary pairing tokens have separate namespaces. The
approval hashes include the board origin. The service stores hashes and
checks session expiry and revocation when recording a decision, claiming
a process exception and before initiating a push. The terminal refuses
to mint approval links in agent sessions. Anyone with control of the
host account can modify the service or its state. Browser pairing does
not isolate processes running under that account.

An approved GitHub push runs from the service's owner-only HTTP handler.
It checks the T3 project and GitHub origin and uses a temporary bare
repository with the project's objects. It uses a fixed HTTPS GitHub URL,
no redirects, no project hooks or credential helpers, and GitHub CLI's
credential helper for the named account. Inspan checks ancestry and an
explicit lease on one ref. It refuses the default branch advertised
before the push. A lease protects the branch tip only. To enforce this
restriction even when an administrator changes the default between the
check and the write, require pull requests on the default branch in the
repository, including for the approving account. Neither a credential
nor a Git command is returned to the requesting thread.

## Board settings

A config write can loosen `deny` immediately. It can also add a stdio upstream,
which is a command the service runs after a restart, or change who may reach
the remote board after a restart. The board's
[settings routes](board.md#settings-api), `/api/settings`,
`/api/settings/pools`, `/api/settings/workflow` and `/api/settings/unridden`,
therefore answer only two
kinds of request, for reads and writes alike. `POST /api/update`, which
installs a new release and restarts the service, and
`POST /api/update/offer/dismiss`, which ends the board's offer of automatic
updates for every browser, answer the same two:

- a direct loopback request;
- a remote request in `board.remote.mode: "tailscale"` that passed the
  board's remote checks, carries `X-Forwarded-Proto: https`, and whose
  `Tailscale-User-Login` is in `board.remote.settingsUsers` or, when that list
  is empty, is the host's own Tailscale login.

Every other remote request gets 403, including a pairing-mode session and an
allowed Tailscale user who is not a settings user. When
`board.remote.settingsUsers` is empty and a Tailscale request over HTTPS has
passed the board's remote checks, the service compares the login with the
host's own. If it cannot read the host's login, it answers 503, which refuses
nothing, so the caller can try again. With `board.remote.allowUsers` also
empty, the board's own check needs that login first and answers 401. The
workflow routes sit behind the same limit because a workflow slot names the
skills that every worker runs. A remote page shows the full Settings dialog
only after its own `GET /api/settings` answers 200. Until then, and on a
refusal, it shows the model pickers, This browser and Themes. Model and
theme choices are shared across the board. Changes under This browser
apply only in that browser. The routes enforce the limit. A save also
needs the CSRF token, and the service logs each remote save at info level with
the login and the dotted paths of the keys it changed, never their values.

Whoever holds a device signed in to a settings login can therefore rewrite
the config directly, including the commands the host runs and who may reach
the board. Keep `settingsUsers` to accounts you would trust with a shell on
the host.

An authenticated remote board can use `/api/models` to read and change the
Ticket, Worker and Ask defaults. Ticket and Worker write the user workflow
config. An Ask save applies no other change that waits in `config.json`.
The repository and project overrides at `/api/models/repos/<role>` and
`/api/models/projects/<role>` follow the full Settings access rules.

`GET /api/settings` returns the file as written, so an `${env:..}` or
`${file:..}` reference stays unresolved and a credential written literally
into the file comes back literally. A remote read is not redacted either: a
settings user can already make the host run any command, and a save sends the
whole file back, so placeholders would overwrite the real values. Use a
reference to keep a credential off remote devices.

`execute` has no config global, so sandboxed code cannot clear its own `deny`
list through `wf`. Code that acts outside the sandbox can still change the
config as any local process can. That includes an agent thread that a script
launches, and an upstream tool that can write files or send HTTP to loopback.
A remote board user can likewise launch a ticket or answer a card, and the
agent that receives it could edit the file. Both restrictions block direct
edits only, as
[ADR 0010](https://github.com/OttoOps/inspan/blob/main/docs/adr/0010-keep-config-edits-local.md)
records.
[ADR 0011](https://github.com/OttoOps/inspan/blob/main/docs/adr/0011-settings-for-the-tailscale-owner.md)
opens the settings routes to the Tailscale owner.

## Config reload

`POST /reload` makes the service read its own config file again. It takes no
config from the request, refuses a caller that names another file, and
changes neither `board.remote` nor `upstreams` until a restart. It does apply
`deny`, so whoever can write the config file can loosen that list without a
restart. The sandbox has no network access and no reload global, so `execute`
code cannot call the route directly.

## Restart check

`POST /update/ready` answers the updater that the service itself started
under [`autoUpdate`](config.md#updates): go ahead, wait, or cancel. It takes
only the id of that running update and refuses any other. On "go ahead" the
service refuses new tool calls until the restart, or until the update ends
without one. The route can't start an update or choose a release. The updater
installs a release this way only when `gh` verifies its build provenance.

## Capabilities

`GET /capabilities` returns the providers, models and options the service's
harness reports. The `inspan` CLI reads it to check pool members and to resolve
slots, so it never sends T3 tool calls through `execute` itself. It takes no
input and changes nothing.

## Slots

`POST /slots` resolves the workflow slots for a repository without the
`execute` output cap. The `inspan` CLI (`inspan slots` and `inspan doctor`)
reads it directly so large role or model fallback lists are never truncated.
It accepts only the slot lookup parameters (`repo`, `instance`, `skills`,
`files`, `profile`, `timeout_ms`) and caller context headers, and enforces the
same loopback boundary, shutdown drain, concurrency/timeout limits, and
scratch-thread read-only guard as `/mcp`.

## Network

- The service binds `127.0.0.1` only.
- `/mcp`, `/healthz`, `/reload`, `/update/ready`, `/capabilities`, `/slots` and `/upstream/*` require a single `Host` naming `127.0.0.1`, `localhost`,
  or `[::1]` (any valid port), refuse any non-loopback `Origin` (including a
  configured remote board origin), and refuse any request carrying proxy
  headers (`Tailscale-User-Login`, `X-Forwarded-Host`, `X-Forwarded-For`,
  `X-Forwarded-Proto`, `X-Forwarded-Port`, `Forwarded`) with 403.
- Board routes (`/`, `/api/*`) classify each request before running any handler:
  - A request is **local** only when it carries none of the proxy headers above
    and has a single `Host` naming `127.0.0.1:<port>`, `localhost:<port>`, or
    `[::1]:<port>` on the service's own port. Local requests require any
    `Origin` header to match the service's own `http://` loopback origin and
    require `X-Inspan-CSRF` on every mutating method (`POST`, `PUT`, `DELETE`)
    except single-use pairing token redemption.
  - Any other request (non-loopback `Host`, wrong port, missing or duplicate
    `Host`, or any proxy header) is **remote**. Because reverse proxies connect
    over `127.0.0.1`, proxy headers prevent a proxied request from falling into
    local zero-auth access.
- With `board.remote` off (the default), every remote request to every board
  read and write route is refused with 403.
- With `board.remote` enabled (`mode` and an `https://` `origin`), a remote
  board request must satisfy all of the following on both read routes (`/`,
  `/manifest.webmanifest`, `/icon.svg`, `/icon-192.png`, `/icon-512.png`,
  `/pcm-worklet.js`, `/api/state`, `/api/events`, `/api/msg/*`, `/api/contexts`,
  `/api/board/layouts`, `/api/board/themes`, `/api/board/theme.css`, `/api/board/themes/openvsx/search`, `/api/new-issues`, `/api/flow`, `/api/usage-stats`, `/api/voice/status`,
  `/api/voice/stream`) and mutating routes:
  - `X-Forwarded-Proto`, when present, must be `https`.
  - `Host` must match the configured `origin`, or `Host` must be the service's
    own loopback host while `X-Forwarded-Host` matches the configured `origin`.
    If `X-Forwarded-Host` is present alongside a non-loopback `Host`, both must
    match the configured `origin`.
  - `Origin`, when present, must match the configured `https://` `origin`.
  - Remote authentication must succeed:
    - In `pairing` mode, the request must carry a valid `__Host-inspan_session`
      cookie (`HttpOnly; Secure; SameSite=Strict; Path=/`) backed by a
      SHA-256-hashed 30-day session in `store.db`, minted from a single-use
      5-minute `/pair#<token>` token via `inspan board pair` and `POST /api/pair`
      (`GET /pair` and `POST /api/pair` enforce the same remote `Host`,
      `X-Forwarded-Proto`, and `Origin` checks before session auth; `/pair`
      never embeds the board CSRF token, and `POST /api/pair` requires
      `Content-Type: application/json`). Revoking or expiring a session cuts
      off API calls with 401 and closes open `/api/events` streams.
    - In `tailscale` mode, the request must carry a single
      `Tailscale-User-Login` header matching `board.remote.allowUsers` (or,
      when `allowUsers` is empty, the host's own login from
      `tailscale status --json`). Any other login is refused with 403, and a
      missing header or unavailable host login is refused with 401. When
      `requirePairing: true` is also set, the request must also carry a
      valid `__Host-inspan_session` cookie (and `/pair` and `POST /api/pair`
      require an allowed `Tailscale-User-Login` before redeeming a token).
      `Tailscale-User-Login` grants no access when `board.remote.mode` is
      `"off"` or `"pairing"`.
  - Mutating methods (`POST`, `PUT`, `DELETE`) on authenticated board
    routes require the per-process `X-Inspan-CSRF` header except single-use
    pairing token redemption. Approval pairing also checks settings access.
  - `GET` and `PUT /api/settings` and `GET /api/settings/pools` answer a
    remote request only from the Tailscale owner over
    `X-Forwarded-Proto: https`, as [Board settings](#board-settings)
    describes. Any other authenticated remote request receives 403, or 503
    when the host's Tailscale login cannot be read, as that section explains.
  - `POST /api/update` answers a remote request only from the Tailscale
    owner, as the settings routes do, so a remote viewer cannot update or
    restart the service. `POST /api/update/offer/dismiss` follows the same
    rule, so a remote viewer cannot answer the automatic updates offer for
    the owner.
  - `POST /api/open` is strictly loopback-only: authenticated remote requests
    receive 403, while unauthenticated or disallowed remote requests receive
    the usual 401/403 guard refusal, so remote clients cannot trigger desktop
    app launches on the host.
  - Unauthenticated remote `GET /` requests that send `Accept: text/html`
    receive a 401/403 HTML sign-in or access-denied screen with no CSRF token,
    no board data, and no scripts; API and non-HTML requests receive JSON.
  - The board's Content-Security-Policy keeps `default-src 'none'` with zero
    external requests (`manifest-src 'self'`, `img-src 'self' data:`), and the
    page fetches `/manifest.webmanifest` with `crossorigin="use-credentials"` so
    authenticated remote browsers stay behind the same guard. `script-src`
    and `style-src` are `'self'` with no `'unsafe-inline'`, so the board runs
    only the scripts and styles the binary embeds under `/assets/` and the
    dictation AudioWorklet at `/pcm-worklet.js`, with no `blob:` URL and no
    other origin. The pairing pages `/pair` and `/pair-approvals` carry
    no board data or CSRF token and run an inline script. Their JSON
    token redemption routes use the single-use pairing token in place
    of the board CSRF header.
- **Reverse-proxy trust assumption.** Because `inspan` listens on `127.0.0.1`,
  any forwarder that sends a loopback `Host` with no forwarding headers looks
  identical on the wire to a direct loopback client. Any proxy fronting the
  board must terminate TLS, forward only board routes (never `/mcp`,
  `/healthz`, `/reload`, `/update/ready`, `/capabilities`, `/slots` or `/upstream/*`), strip client-supplied forwarding and identity headers
  (`X-Forwarded-*`, `Forwarded`, `Tailscale-User-Login`), always add a trusted
  forwarding header (`X-Forwarded-For`, `X-Forwarded-Host`,
  `X-Forwarded-Proto`, or `Forwarded`; Tailscale Serve adds its own), and
  reject or overwrite any client `Host` that does not match the configured
  public name. nginx's default `proxy_pass` rewrites `Host` to the upstream and
  adds no `X-Forwarded-*` header, so nginx requires explicit `proxy_set_header`
  lines (`Host $http_host` or an explicit public `host:port` when non-443,
  `X-Forwarded-For $remote_addr` at the edge so client-supplied headers are
  overwritten rather than appended, and `X-Forwarded-Proto https`). Raw TCP
  forwarders such as `ssh -L`, `socat`, and `tailscale serve --tcp` are
  indistinguishable from direct loopback and hand out zero-auth board access,
  so they must never front the board. Through one, a remote client could also
  use the settings routes to add a command that the host runs. See
  [Remote access](board.md#remote-access).

## The sandbox

Each run gets a fresh QuickJS runtime:

- 64 MB memory and a 512 KB stack,
- a JavaScript CPU budget, `cpuBudgetMs`, 2 s by default (time awaiting host
  calls does not count),
- a wall timeout, `timeout_ms`, 60 s by default and capped at `maxTimeoutMs`
  (600 s by default),
- no fs, network, timers, modules, `SharedArrayBuffer` or `Atomics`.

The only way out of the sandbox is the host functions behind `t3`, the upstream
namespaces, `tools`, `mem`, `vars`, `wf` and, when the user turns it on,
`typesafe`. The host functions enforce the
`deny` list themselves, so a denied T3 tool throws however the script reaches
it, whatever the prompt says. At most `maxConcurrentRuns` (16) runs execute at once.

## GitHub

`wf.merge` is the one host function that reaches GitHub. The service runs
`gh api graphql` itself, as the user it runs under, with that user's existing
`gh` login. Sandboxed code cannot run `gh` or send GraphQL of its own: it passes
a repo, a pull request number, a head SHA and a merge method, the service
checks their shape, and the service sends one of three fixed operations (read
the pull request, `enqueuePullRequest`, `mergePullRequest`). The service never
reads the `gh` token.

The board's [GitHub reconcile](board.md#github-reconcile) uses the same `gh`
login. It sends one fixed read query, with each tracked pull request's owner,
name and number as GraphQL variables, and the same two fixed mutations, only
for a pull request someone approved through `wf.merge` and only at the head
they approved.

## Jira

`trackers.sites` gives each Jira site one reader: a Jira CLI or an MCP
upstream. For a CLI site, the service reads a ticket only by running the
[Jira CLI](config.md#trackers) named for it, as the
user it runs under, with that CLI's own sign-in. It passes the issue key, the
`--raw` flag and a private copy of the site's config file, and never sends,
logs or keeps the Jira token. It reads the CLI's config file only for its
`server`, its `login` and a fingerprint of the file. The copy holds the file
it checked, in a new directory only the user can open, and the service
removes it when the CLI exits, so a file replaced after the check can't send
the request elsewhere.
It refuses a site whose config file signs in with the same login as another CLI
site in `trackers.sites`, because jira-cli could send either site's token to
the other. It also refuses one whose login it can't compare because another
site's config file can't be read.
It clears every `JIRA_*` variable from the CLI's environment, so
`JIRA_SERVER` or `JIRA_API_TOKEN` set for another tool can't send the request
or a token to another site. It runs the CLI only when the config file's
`server` is the site being read, and checks that the answer names the key it
asked for and comes from that site. It keeps a ticket's last good answer in
memory only, for the CLI, config path and file contents that took it, and
drops it for good when a read of that ticket on that site finds them changed,
is refused, or sees the config reload during its call. The CLI's error text never
reaches a read: a failure names a fixed cause or says to run the CLI by
hand.

For a site bound to an [MCP upstream](config.md#reading-through-an-mcp-upstream),
the service reads only through that upstream, with the credential in its
`upstreams` entry. Write that credential as a
[secret reference](upstreams.md#secret-references). The service calls only
`jira_get_issue` and `jira_search`, and the upstream's `allow` and `deny` lists
apply to it as they do to a script. It passes `update_history: false`, so a
read never changes the account's recent issues. It sends the ticket's key, or
a JQL query built from a checked key, project or numeric id. It accepts an
answer only when the issue's REST URL is on the site, context path included,
and an answer through Atlassian's API gateway only for the site's own cloud id.
It never falls back to a CLI or an agent. The upstream's error text never
reaches a read, which names a fixed cause. A ticket's last good answer is kept
in memory only, for that upstream and adapter. The service trusts the
upstream's program with the account it holds: `allow` limits what Inspan calls,
not what that program can do, so give it an account that can only read.

For a site with no entry, or a CLI entry that gives no access, it can instead ask an agent to read
the ticket through the agent's approved Jira connector
([config](config.md#reading-through-an-agents-jira-connector)). The
connector's sign-in stays with the agent's harness. The service stores the
request (its id, the site, the key, the browse URL, the thread it asked and
that thread's link binding) and, in its database, the read it makes of an
answer, the same shaped ticket a CLI read returns, for up to 256 tickets. It
never logs or stores the raw answer, and the read's text for a failure is a
fixed cause, never the connector's own error text. It accepts an answer only
from the thread it asked, under the link binding it asked, only for that
request's ticket and site, and only up to 1 MiB, and refuses anything else
without applying it. It trusts that thread's agent to say which site its
connector read: it checks the answer's key and, when the answer has one,
refuses a `self` URL on another site. A connector that drops `self` can't be
traced to a site, and one that answers through Atlassian's API gateway can be
traced only to Jira Cloud, so the gateway counts only for a
`<name>.atlassian.net` site.

A search for a Jira map's children runs under the same rules. Through the CLI
it passes only the map's project key, a JQL text match on the map's key and,
past the first page, a lower bound on keys in that project, each checked as a
Jira key, under the same site binding and login check, and
reads at most 5 pages of at most 16 MiB each. It keeps nothing in memory.
jira-cli's issue list prints no `self` URL, so the read that confirms each
candidate is what checks the site that answered; an answer that does carry a
`self` URL on another site ends the search as `wrongSite`.
Through a connector the request names the same JQL, and the service refuses
an answer that holds an issue from another project, or a `self` URL on another
site or for another issue, and keeps only the search it makes of an accepted
answer, for up to 256 maps.
Through an upstream it reads at most 5 pages of 50 issues, checks the REST URL
of each, and keeps nothing.

`wf.flow.discover` makes these requests for a Jira map before it has a run.
Only the open board ticket whose own issue is that map on that site can call
it, and only that thread is asked, under its current link binding. A worker, a
ticket for another issue or for the same key on another site, and a thread
with no open board link are refused before anything is asked. Discovery
launches nothing, and a start still needs the `membership` of a preview.

## Open VSX

The board imports color themes from [Open VSX](https://open-vsx.org) through
two routes, `GET /api/board/themes/openvsx/search` and
`POST /api/board/themes/openvsx/install`, because the page's CSP keeps it to its
own origin. They sit behind the same board guard as every other board route:
remote requests need `board.remote` and a session, and the install needs
`X-Inspan-CSRF`. The search needs `X-Inspan-CSRF` too, though it is a GET, so a
page elsewhere cannot make the service search: a search without the token is
refused with 403 before any request leaves. The service connects to Open VSX only while someone searches or
installs, and
[ADR 0049](https://github.com/OttoOps/inspan/blob/main/docs/adr/0049-adopt-a-role-based-theme-model.md)
records the design.

- **Fixed hosts.** Every URL starts at `https://open-vsx.org` and is built from
  a namespace, name and version the service checked, so the page never supplies
  a URL. The service follows redirects itself, at most 5, and only to
  `https://openvsx.eclipsecontent.org` on the default port, with no user name.
  It checks every hop before connecting, so a redirect anywhere else ends the
  request with no connection to that host. The client ignores proxy settings
  such as `HTTPS_PROXY`, so it connects only to `open-vsx.org` and
  `openvsx.eclipsecontent.org`.
- **Deadlines.** Each request has 10 seconds, the VSIX download 60, a whole
  search 25 and a whole install 120.
- **Searches.** A search that finds nothing tries shorter prefixes of its
  text, one search request each, at most 14 for the longest text, and looks up
  the close hits as any search does, all inside its 25 seconds. The service keeps each answer from Open VSX's search, and what it
  learned about each extension version, in memory for 5 minutes, at most 64
  searches and 128 extension versions, so editing a search does not fetch the
  same extensions again. A failed request, a search answer with no
  `extensions` list, and a lookup whose icon download failed or ran over
  its cap are not kept. An icon that is not a PNG, JPEG or WebP image is kept as
  no icon.
  Nothing of it is written to disk, and installs always fetch afresh.
- **Size caps.** Each body is counted while it streams and dropped once it
  passes its cap: 512 KiB for search results, 256 KiB for an extension's detail
  or manifest, 256 bytes for a checksum, 128 KiB for an icon and 20 MiB for a
  VSIX.
- **Licenses.** An extension's license must be exactly one of `0BSD`,
  `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `CC0-1.0`, `ISC`, `MIT`,
  `MPL-2.0` or `Unlicense`. An install fetches the detail again rather than
  trusting the search, and the detail's license, the fetched manifest's and the
  one packaged in the VSIX must all match.
- **Integrity.** The VSIX must match the SHA-256 that Open VSX lists for it, and
  its packaged `package.json` must name the same publisher, name and version.
  The checksum comes from the same host, so it shows the file arrived whole,
  not who made it.
- **The VSIX reader.** The service reads the ZIP in memory with the `zip` crate
  and a pure-Rust inflate, and never writes it to disk. It refuses an archive
  of more than 5,000 entries, more than 100 MiB unpacked, or with an entry that
  unpacks to more than 200 times its packed size. It reads only the manifest,
  `package.nls.json` and the theme files, each at most 256 KiB declared and
  actually unpacked, and at most 320 files in all. Theme paths and `include`
  paths must stay inside `extension/`, and includes nest at most 8 deep with no
  cycle. An extension may contribute at most 40 themes, and one bad theme
  refuses the whole extension. TextMate (`.tmTheme`) themes are refused.
- **What the page gets.** Each theme reaches the page as its label, its
  `uiTheme` and its hex colors under the keys the page's importer reads, with
  no token colors or other fields. Icons are `data:` URLs, and only PNG, JPEG
  or WebP by their leading bytes; an SVG icon is dropped.
  An install also refuses an extension when a theme has no opaque
  `editor.background` or `editorPane.background`, which the page needs for the
  canvas.

At most 2 installs run at once, each from its first request to its answer, ZIP
reading included. Nothing an install returns is stored until the
page saves a theme through `PUT /api/board/themes/{id}`, which checks it again.

## TypeSafe

With [`typesafe`](config.md#typesafe) on, the service sends the content of a
question set to TypeSafe: the state, each question's instructions and
criteria, and any image a caller attaches. That content leaves the machine.
`https://api.typesafe.ai` may process it in any region, and
`https://api.us.typesafe.ai` keeps processing in the United States for 1.1
times the model rate. TypeSafe
[does not train on inputs or outputs](https://help.typesafe.ai/articles/5974925716)
and publishes no fixed standard retention period.
[Zero data retention](https://help.typesafe.ai/articles/9520184411) has to be
turned on for the organization, so check its settings before you rely on it.
With `typesafe` off, the default, nothing is sent, and only Settings reads the
key, to show whether it can be read.

[`decisions.provider`](config.md#board-decisions) picks which model answers
the board's own questions. Only `typesafe` sends their content to TypeSafe.
With `unridden`, a board question never reads or sends the TypeSafe key and is
never sent to TypeSafe, even when the local model fails, and with `off` the
board asks no model.

- **The key.** `typesafe.apiKey` holds only a `${file:..}` or `${env:..}`
  reference, and the service refuses the key itself on load, on
  `inspan config set` and on a Settings save, with an error that names the
  field without showing its value. The service reads the reference on each
  call and keeps no copy, so a replaced key is used on the next call and a
  removed one fails it with `no_key`. The key goes out only in the `Authorization` header,
  marked sensitive. It never appears in logs, errors, `inspan doctor`, the
  board, the usage record or `Debug` output, and an error keeps none of the
  text TypeSafe sends back, only fixed messages, schema paths and error codes.
  The board's Settings view shows `[redacted]` for any `typesafe` value that
  would fail validation, such as a key typed into `typesafe.apiKey`, and hides
  the name and value of a misspelled field. A type error in the section names
  the field without quoting its value, and a file that repeats `typesafe` or
  one of its fields is refused, so a typed-in key can't hide behind a later
  reference.
- **The key in Settings.** [Settings](board.md#the-typesafe-key) sends a key
  only in the body of `PUT /api/settings/typesafe-key`, which has the CSRF,
  origin and owner checks of every settings write, and no route sends it
  back. The service writes it to its own file, `secrets/typesafe-api-key`
  beside `config.json`, in a folder of mode 0700, as a new file of mode 0600
  that it syncs and renames over the old one, so a reader never sees half a
  key. On Windows it sets no ACL, so protect a custom config folder yourself.
  A link at that path is replaced, never followed, and a `secrets` folder that
  is a link is refused. Settings changes or
  deletes only that file: a reference to an environment variable or to
  another file is shown by its kind and left alone. A save of the whole
  config that repeats a `typesafe` key is refused, and Settings' saved-edits
  store keeps no key.
- **Fixed hosts.** The service connects only to the `baseUrl` it validated,
  one of the two hosts above, over https. It follows no redirect, which fails
  the call with `status`, and it ignores proxy settings such as `HTTPS_PROXY`,
  so the key reaches no other host.
- **Logs.** Each call logs one line with the model, the question kinds, the
  body size, the HTTP status, the attempts, the latency and the outcome. It
  never logs the state, the questions, the answers or the question names.
  Errors name a question by its number, and a 422 error drops the `input`
  preview TypeSafe echoes.
- **Answers.** The service reads at most 8 MiB of an answer and refuses one
  with a missing or unasked answer name, an answer of the wrong kind or out of
  range, a model other than the pinned one, or the API key anywhere in it.
- **Images and long context.** The service sends neither danger-zone header
  unless the caller sets its flag, and refuses a request with an image or a
  box question when the images flag is off.
- **Who can call it.** Service code calls the client in process, and the
  board refresh, reconcile and flow polling paths never do. `execute` code
  reaches it only through [`typesafe.ask`](globals.md#typesafe), and only
  while `typesafe.sandbox` is on as well as `typesafe.enabled`, or through
  `wf.reviewDuplicates` for a repository `typesafe.reviewDuplicates` lists
  (below). Turning on the client alone gives agents no paid API access. The host function reads the
  key and builds the request itself. The code passes only the state, the
  questions, a model ID, images, the two flags and a shorter timeout, and any
  other field is refused before anything is sent, so it cannot choose a URL, a header or a
  key reference. The code never sees the key or gets a general network call.
  A call ends inside the run's `timeout_ms`, and its result goes through the
  same output cap as any other result.
- **Duplicate review findings.** [`wf.reviewDuplicates`](globals.md#wfreviewduplicates)
  is the one `wf` call that sends `execute` content to TypeSafe, and only for
  a repository listed in `typesafe.reviewDuplicates`, a separate opt-in that
  is empty by default, from a thread whose T3 project is that repository, as
  T3 names the thread, not `execute`'s `thread` argument. It
  checks the opt-in again before each request and retry. It asks fixed questions about a pair of findings: the
  code passes findings, never a question, a URL, a header or a model. Inspan
  sends only each finding's repository-relative path, line, claim and
  trigger, and holds a pair unsent when a path looks like a secrets file or
  redaction would change any of those strings. Its cache keys hold digests, never the text, and its log
  lines and usage records hold no finding text.

## Sidepull install

[Installing Sidepull](config.md#installing-sidepull) downloads code and
weights that inspan later runs on this machine, so every download is pinned.

- **Pinned digests.** Each file inspan fetches has a URL, size and sha256
  compiled into the binary. On the default `linked` path inspan downloads only
  the native worker bundle and the model weights; on the legacy `python` path
  it also downloads Sidepull's source archive and `uv`. Each path has its own
  pins, and inspan checks a worker against the pins of the server that starts
  it. A download is hashed as
  it arrives, discarded once it passes its pinned size, and deleted when its
  digest doesn't match. Nothing is unpacked or recorded until every file the
  install needs has passed. A redirect from `https` to `http` is refused.
- **Dependencies by hash (legacy Python path).** The `linked` path installs no
  source archive, runs no `uv` and downloads no Python packages. On the legacy
  `python` path (builds without the linked provider, or
  `decisions.unridden.server: "python"`), Python and the API's packages are
  installed by the pinned `uv` from the hashes in Sidepull's `uv.lock` and
  `uv`'s own Python pins, with `--frozen` and `--no-build`, so nothing unpinned
  is installed or compiled. `uv` runs with a cleared environment that keeps
  only `PATH`, the temporary folder and the proxy and certificate variables, a
  `HOME` of its own inside the install's staging folder, and `UV_NO_CONFIG=1`,
  so no uv config, `.netrc`, index or token on the machine changes what it
  installs, and no inspan or TypeSafe variable reaches it. `tar` gets only
  `PATH`, so `TAR_OPTIONS` can't change how an archive unpacks.
- **No run, no key.** The install never runs the worker or loads a model, and
  never reads the TypeSafe key. A platform with no published worker bundle,
  such as an Intel Mac, is refused before anything is downloaded, and nothing
  hosted is used in its place. So is a Linux machine where inspan can't
  confirm the glibc version or `libgomp.so.1`, a Mac where it can't read the
  macOS version or the memory size, and any machine where it can't read the
  free space. An Apple Silicon Mac gets the `metal` worker (and, on the legacy
  `python` path, the `aarch64-apple-darwin` `uv`), each pinned like the Linux
  files, and the install runs no `nvidia-smi` there.
- **Settings checks.** The routes under `/api/settings/unridden` have the
  CSRF, origin and owner checks of every [settings route](#board-settings).
  A remote change is logged with the Tailscale login.
  [Settings](board.md#local-model-sidepull) uses only these routes for the
  local model: picking Local, installing, testing or removing it never calls
  the TypeSafe key routes or sends a hosted request. It shows each download's
  URL as text, not a link, and asks before it switches or removes a model.
- **Only its own files.** The install writes only to the `unridden` folder of
  the state directory, and one install runs at a time across every inspan
  process that shares it. It overwrites a file at a model's name only when
  that file is the one inspan recorded writing (same device and inode) or its
  bytes match the model's pinned sha256, and moves one only when its bytes
  match. Any other file there, a link included, fails the install, before the
  weights download, with a message to move it. Removal deletes a recorded
  model file only while it is unchanged since inspan wrote it (same device,
  inode and times) or its bytes still match its recorded sha256, an unrecorded
  file at a model's name only when its bytes match the pin, runtime and
  staging folders named by inspan's install ids, and downloads named by a
  sha256 digest, with or without `.part`. A recorded model file name holding a
  path separator is ignored, so an edited record can't reach outside the
  folder, a managed folder that is a link to somewhere else isn't walked, and
  an install refuses a `downloads`, `runtime` or `staging` folder that is a
  link, so nothing inspan writes sits where removal can't reach it, and a file
  or folder inspan didn't name stays. A removal that can't read or delete
  something of inspan's fails with the record unchanged, so repeating it
  finishes the job. An `install.json` that is damaged, lacks a field, repeats
  a field or a model, or names a runtime folder inspan didn't name stops
  installs, switching and removing a model with an error in place of being
  read as empty. Removing Sidepull still works, and deletes only the files
  above.

## Sidepull worker

[Running Sidepull](config.md#running-sidepull) starts a local process that
reads board questions, so inspan limits who can reach it and what it can see.

- **Private transport.** The worker listens on a Unix socket in a new folder
  of mode 0700, under `unridden/run` in the state directory or, when that
  path is too long for a socket, under the temporary folder or `/tmp`, used
  only when it and every folder above it belong to root or your user and no
  other user can rename entries in them. On a Mac an ACL can grant access the
  mode bits don't show, so `unridden/run` and the temporary folders are used
  only when no ACL on them or above them grants anything, and the new folder
  drops any ACL it inherited. `/tmp` is the sticky
  `/private/tmp`. It opens no port. The socket goes when the
  worker stops; the folder and its `worker.log` stay until the next start or
  until Sidepull is removed.
- **Only its own process.** Inspan starts the worker in a process group of
  its own and stops only that group, and only while the process it started
  has not been reaped, so the group can't be anyone else's. It learns the
  process exited from a pidfd on Linux and a kqueue on macOS, neither of
  which reaps it, and on both it reaps that process only after the rest of
  the group has exited. macOS has no cgroups, so the process group, the
  unreaped leader and the folder lock are what bound a stop there. It never looks
  for a worker by name, port or pid file, and leaves any other process alone.
  A running worker holds a lock on the `unridden` folder, and the worker
  process holds it too, so another inspan service sharing the folder neither
  starts a second worker nor deletes files the worker uses, even after the
  inspan that started it dies. On Linux the worker is also sent SIGTERM when
  inspan dies. macOS has no such signal, so there a worker outlives an
  inspan that was killed, still holding the lock, until you stop it as
  [Running Sidepull](config.md#running-sidepull) says.
- **No key, no fallback.** The worker gets a cleared environment with no
  inspan or TypeSafe variable, and the local provider holds no TypeSafe
  config. A question the worker can't answer, or answers late, fails back to
  the board feature and is never sent to TypeSafe.
- **Pinned weights.** The worker starts with the installed model's pinned
  sha256, which Sidepull checks before it loads the file, and inspan checks
  the digest the worker reports on its first answer and on every answer after
  it. A mismatch stops the worker.
- **What runs.** On the default `linked` path, inspan spawns its own
  `inspan sidepull-worker` subcommand in the runtime's `worker` folder with no
  `PYTHON*` environment variables. That child verifies the worker manifest,
  executable and shared libraries against their SHA-256 digests before starting
  the native `sidepull-worker` binary. For older bundles, inspan verifies the
  original files first. It creates a private hard link named `sidepull-worker`
  and a temporary copy of the manifest that points to that link. Both go away
  on a normal shutdown. On the legacy `python` path, inspan runs
  `venv/bin/python -m unridden.api.cli serve` in `source` at log level
  `warning`.
- **No content in diagnostics.** The worker's state, inspan's logs, the
  errors a decision returns and the usage record hold no state, question or
  answer text and no credential. Errors name counts and limits, such as how
  many options a choice had, and never repeat the worker's own error text.
  On the legacy `python` path the worker runs at log level `warning`. Worker
  output goes to `worker.log`, mode 0600, created new in that launch's private
  folder under `unridden/run/`. Inspan clears only a real folder, not a link,
  that this user owns with mode 0700. It keeps its own launch folder open and
  removes files through it, so a path swapped for a link can't redirect a
  removal, and never writes to or removes a file it did not create there.
- **Settings checks.** The worker routes have the CSRF, origin and owner
  checks of every [settings route](#board-settings), and a remote change is
  logged with the Tailscale login. The test route sends only a fixed made-up
  question.

## The T3 token

The token lives only in the store and in memory. It never enters the sandbox,
tool output or logs, and the service redacts any error text that contains it.

## The voice session

Board dictation uses a second T3 bearer session with only the
`orchestration:operate` scope, which Inspan mints with the `t3` CLI the first
time a voice route is used. Inspan keeps and redacts it the same way as the MCP
token, and
[ADR 0022](https://github.com/OttoOps/inspan/blob/main/docs/adr/0022-voice-gets-its-own-t3-session.md)
records why. The board's
`/api/voice/*` routes proxy T3 Code's Voice API behind the same board guard as
every other board route, so the browser never holds a T3 credential:

- T3 Code's replies, errors and stream frames pass through the redaction
  filter before they reach the browser. When T3 Code refuses the session
  with 401, Inspan mints a new one and retries once. A transcription or cleanup
  that T3 Code still refuses with 401 or 403 reaches the browser as a 502.
- A WebSocket request cannot carry the `X-Inspan-CSRF` header, so the stream
  takes a ticket from `POST /api/voice/stream-ticket`, which does need it.
  The ticket keeps the permanent CSRF token out of the stream URL. It is
  random, held only in memory, single-use, and good for 30 seconds, and only
  for the loopback client or remote session that minted it.
- For each stream, Inspan mints its own T3 media ticket and connects
  to `/ws/voice` at the T3 origin it already uses for MCP, and only over
  loopback `http://`. Like every T3 request, voice goes only to a loopback
  `http://` or an `https://` T3 origin (see [T3 sign-in](#t3-sign-in)), and
  the voice proxy checks the origin again before each request. While the stream is
  open, Inspan re-checks a remote session every second, as `/api/events` does,
  and closes the stream when the session is revoked or expires. A write to
  either side that stalls for 10 seconds also ends the stream.

## T3 sign-in

On start, and when the stored token has under 3 days left or T3 answers 401,
the service runs T3's MCP OAuth flow against the local server:

1. It registers a client.
2. It mints a 5-minute pairing code with the `t3` CLI.
3. It approves the code as `full-access`.
4. It exchanges the code with PKCE for a 30-day bearer token.

The T3 origin comes from `~/.t3/userdata/server-runtime.json` (`T3CODE_HOME`
moves `~/.t3`, and `INSPAN_T3_ORIGIN` overrides the origin). The `t3` binary is
`$INSPAN_T3_BIN`, else the running server's executable when it is named `t3`
(`t3.exe` on Windows), else the newest `~/.t3/wsl-runtime/sha256-*/t3`, else the
newest `~/.t3/runtime/versions/*/t3` that T3's installer unpacks.

Inspan accepts the T3 origin, from either source, only when its host is loopback
(`localhost`, `*.localhost`, `127.0.0.0/8` or `::1`) or its scheme is
`https://`. This is the rule upstreams follow, without their
`allow_insecure` opt-out. A plain `http://` origin on any other host would carry
the MCP bearer, the voice bearer and voice audio across the network in
cleartext, so Inspan sends no request, mints no pairing code, and reads no
server pid for it. Inspan follows no redirect from T3, so an accepted origin
cannot send the bearer on to a cleartext one. `inspan status` and `inspan doctor` then report why, naming the
origin without any user name or password and naming where it came from
(`INSPAN_T3_ORIGIN` or the `server-runtime.json` path). Inspan signs in with a
pairing code from the local `t3` CLI, so it serves a T3 Code on the same
machine. To reach one through another address, put it behind `https://` or
forward it to a loopback port.

`inspan auth` runs the flow on demand and prints only the new token's expiry.

## Upstream credentials

- Put every credential, whole, in an `${env:..}` or `${file:..}` reference in
  `stdio.env`, `http.headers` or `http.url`. The service resolves references at
  connect time and tracks each resolved reference, the whole value of any env
  var or header that holds a reference, a URL's password, and the values of
  secret-named query parameters. It rejects a literal value only under a
  secret-looking name. A literal under another name is accepted and not
  tracked, and literal text beside a reference is redacted only as part of the
  whole value, never on its own.
- The service replaces each tracked value of 4 or more bytes with
  `[redacted]` in upstream results before they enter the sandbox, and filters
  errors, final output, `/healthz` `lastError` and log lines the same way. The
  filter matches exact values in raw and JSON-escaped forms, so a credential
  shorter than 4 bytes, or one an upstream returns in another encoding, gets
  past it. Tool errors (1,000 characters) and `serverInfo` fields (100
  characters) are cut before redaction, so a secret that straddles the cut can
  leak its leading part.
- Each stdio upstream inherits only an allowlisted environment plus its own
  `env`, so it does not inherit another upstream's credential unless the
  variable holding it has an allowlisted name, such as an `LC_*` name. That
  filter is not an isolation boundary. A stdio upstream runs as the service's
  user and can read whatever that user can, including other upstreams'
  credential files and, where the OS allows it, the service's own environment.
  Run only stdio upstreams you trust with that access.
- An HTTP upstream never follows redirects, so its headers never reach another
  host. A credential written literally into `http.url` goes out over `http://`
  without `http.allow_insecure`, so use `https://` and references.
- A [browser sign-in](upstreams.md#browser-sign-in) keeps its tokens out of the
  config, in an owner-only file for each upstream in the state directory. The
  service sends an access token only to the server URL it was issued for, and a
  refresh token only to the token endpoint that issued it. It redacts every
  secret of a sign-in. `execute` and `search` can't start one.
- The host enforces `allow` and `deny` on every call.

[Upstreams](upstreams.md#security) has the details.

## On disk

The store is `0700` and `0600` on Linux and macOS. On Windows it relies on the
per-user ACL of `%LOCALAPPDATA%`, and Inspan sets no ACL of its own, so a
`--state-dir` elsewhere gets whatever its parent grants. Protect a custom state
directory yourself, because it holds the T3 token and the tokens of upstreams
you signed in to. See
[Configuration](config.md#state).

## Reporting a vulnerability

Report suspected vulnerabilities privately through the
[security policy](https://github.com/OttoOps/inspan/blob/main/.github/SECURITY.md),
not in a public issue or pull request.
