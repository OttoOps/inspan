# Upstreams

An upstream is another MCP server, over stdio or Streamable HTTP (the legacy
HTTP+SSE transport is not supported), listed under `upstreams` in the
[config file](config.md). Its tools join the
catalog under its namespace. The service holds its credentials and redacts
them from what reaches the sandbox, tool output, `/healthz` and logs, within
the limits under [Secret references](#secret-references): tracked values of 4
or more bytes, in raw or JSON-escaped form. T3 itself stays built in as
the namespace `t3`, with its own OAuth client.

An upstream can also read Jira for Inspan itself:
[bind a Jira site to it](config.md#reading-through-an-mcp-upstream).

A change under `upstreams` needs a
[restart](config.md#restart-only-keys), since a config reload keeps the
connections the service started with.

## Config

```json
{
  "upstreams": [
    {
      "name": "cbm",
      "transport": "stdio",
      "stdio": { "command": "codebase-memory-mcp" },
      "timeout_ms": 120000,
      "deny": ["delete_project", "index_repository"]
    },
    {
      "name": "linear",
      "transport": "http",
      "http": {
        "url": "https://mcp.linear.app/mcp",
        "headers": { "Authorization": "Bearer ${file:~/.config/inspan/linear.token}" }
      },
      "allow": ["list_*", "get_*", "search_*"]
    }
  ]
}
```

| Key | Default | Rule |
|---|---|---|
| `name` | required | the JS namespace: `^[a-z][a-z0-9_]{0,31}$`, unique, and none of `t3`, `mem`, `vars`, `wf`, `console`, `tools`, `catalog` or a JS reserved word, and not `typesafe` while [`typesafe.sandbox`](config.md#typesafe) is on |
| `transport` | required | `"stdio"` or `"http"`; exactly the matching section is present |
| `stdio.command` | required | a bare name (searched on `PATH`, then `$HOME/.local/bin`) or a path; a relative path (`./bin/srv`) is resolved against `stdio.cwd`; on Windows a name with no extension also tries each `PATHEXT` extension (`npx` finds `npx.cmd`) |
| `stdio.args`, `stdio.cwd` | `[]`, service cwd | no references |
| `stdio.env` | `{}` | values may hold references |
| `http.url` | required | `http://` or `https://`; references allowed in the userinfo, path and query; the host takes none |
| `http.allow_insecure` | `false` | `true` allows credentials (any reference in the URL or headers) over `http://` to a non-loopback host |
| `http.headers` | `{}` | values may hold references |
| `http.oauth` | none | an object, `{}` included, turns on [browser sign-in](#browser-sign-in); needs `https://`, or `http://` to a loopback host, whatever `http.allow_insecure` says, and an `http.url` with no references, user name, password or fragment. No `Authorization` header beside it |
| `http.oauth.client_id` | none | the id of a client you registered with the provider; without it, Inspan registers one at each sign-in |
| `http.oauth.client_secret` | none | that client's secret, as one `${env:..}` or `${file:..}` reference; needs `client_id` |
| `http.oauth.scopes` | `[]` | the scopes to ask for, one per entry; when empty, the ones the server asks for |
| `http.oauth.callback_port` | a free port | the port on `127.0.0.1` that receives the browser's answer |
| `enabled` | `true` | `false`: no global, no catalog entries, never connects |
| `timeout_ms` | `60000` | per request, 100 to 600000 |
| `allow`, `deny` | `["*"]`, `[]` | tool-name globs (`*`, `?`); deny wins. A denied tool is absent from the catalog and its calls throw |
| `about` | none | what the server is for, in one line of at most 120 characters with no control characters; Inspan adds it to its MCP [instructions](#instructions) and tool descriptions |

`inspan status` lists every configured upstream, disabled ones included, in config
order, with `name`, `transport`, `enabled`, `state` (`disabled`, `idle`,
`connecting`, `ready`, `backoff`, `needs_auth`), `tools`, `restarts`, `lastError` (redacted),
`retryAt` and `server` (the upstream's `serverInfo` `name`, `title` and
`version`, each cut to 100 characters).

Under `jiraSites` it lists each Jira site that `trackers.sites`
[binds to an upstream](config.md#reading-through-an-mcp-upstream), with `site`,
`upstream`, `adapter`, and the `problem` and `reason` that keep the adapter from
using it, both `null` when there is none. `inspan doctor` reports the same.

## Namespacing

Each upstream's `name` is its namespace: one frozen global
in `execute` (`cbm.search_graph(input)`, `cbm.call(name, input)`), the
`server` of its catalog entries, and the prefix of their names
(`cbm.search_graph`). `tools.call("cbm.search_graph", input)` reaches the same
tool by its qualified name. T3 tools keep their bare names (`t3_thread_send`)
and the built-ins are `mem.*`, `wf.*` and `vars`; the reserved names keep the
three sets disjoint. A tool name that is not an identifier is reached as
`cbm["get-thing"]`, with a sanitized alias (`cbm.get_thing`) when no other tool
claims it.

## Instructions

MCP clients put the `instructions` from Inspan's `initialize` response into the
model's system prompt, and Inspan names every enabled upstream there, so the
model knows which servers it can reach through Inspan before it loads either
tool. For example:

> T3 Code's tools (threads, projects, PRs, issues, schedules) and these MCP
> servers, reached through `search` then `execute`: `quotes` (Example
> brokerage API: quotes, price history), `kb` (internal documentation search),
> `browser`. When a task takes more than one T3 call, chain them in one
> `execute` and return only what you need, instead of separate
> `mcp__t3-code__*` calls; background waits, delegate_task and previews stay
> direct. Prefer these over the web or a browser for the same data.
> For one-time process approvals or a branch push the App cannot make,
> search for `wf.exception` to ask the owner on the board.

The second sentence steers T3 work into `execute`. T3 Code's own prompt points
at its direct `mcp__t3-code__*` tools, so without it a model makes each T3
call on its own and pays a round trip, and the result's full size in context,
for every one. The host's own tools, such as `t3_background_wait`,
`delegate_task`, `html_render` and the `preview_*` tools, are not in Inspan's
catalog, so they stay direct. The `execute` description carries the same steer
with the input and result shapes of the common T3 calls, so those need no
`search` first, and Inspan lists `execute` with `_meta["anthropic/alwaysLoad"]`,
so Claude Code loads it at session start instead of deferring it behind
ToolSearch. `search` stays deferred. The eval in `docs/evals/t3-routing/`
measured the routing instructions against the alternatives (#385). It observed
one `execute` per multi-call T3 task, against 3.7 calls on average before.
The final sentence was added later so a thread outside a workflow can
discover [owner decisions](board.md#one-time-exceptions).

Each upstream's description is its `about`. An upstream with no `about` gets
the `serverInfo.title` from its last successful connect, or else the first
line of the `instructions` it sent on that connect, cut to 120 characters and
redacted. One that has not connected since the service started gets its bare
name. The names come from config, so the list is complete before any upstream
connects, while a fallback description appears only after a connect. Set an
`about` on each upstream, because a bare name is easy to misread: a model that
sees only the name of a brokerage may go to the brokerage's website.

The list leaves out disabled upstreams. With no upstreams configured,
`instructions` keeps its general sentence about T3 Code and the configured MCP
servers. The list is capped at 2,000 characters. Past the cap, descriptions
drop from the end of the list first, and every name stays. The `search` and
`execute` tool descriptions end with the same list, as
`MCP server namespaces: quotes (Example brokerage API: ...), kb (...), browser.`,
so a client's tool search for a word in an `about` finds both tools. While
[agent access to TypeSafe](config.md#typesafe) is on, a line about `typesafe`
follows the list.

Clients read `instructions` only at `initialize` and tool descriptions at
`tools/list`. A change to `about` needs a service restart, like the rest of
`upstreams`, and then a new client session. A fallback description learned on
a later connect reaches only the client sessions that start after it.

## Secret references

A value in `stdio.env`, `http.headers` or `http.url` may mix literal text
with `${env:NAME}` (the service's environment; under systemd, the unit's) and
`${file:/abs/path}` or `${file:~/path}` (the file's content, trailing newlines
trimmed); `$${` is a literal `${`. Put each secret, whole, inside a reference.
An `Authorization`, `Proxy-Authorization` or `Cookie` header, or any header or
env name containing `TOKEN`, `SECRET`, `KEY`, `PASSWORD`, `PASSWD`, `AUTH`,
`COOKIE` or `CREDENTIAL`, whose value holds no reference is a config error. An
env value of `true` or `false` is a setting, so it needs no reference. A
literal under any other name is accepted. The service resolves references at
every connect, so it picks up a rotated file on the next reconnect.

For redaction the service tracks each resolved reference, the whole resolved
value of any env var or header that holds a reference, a URL's password, and
the values of query parameters whose name looks like a secret (`?api_key=`).
Literal text beside a reference is redacted only as part of that whole value,
so it can appear unredacted on its own. A value that is only `true` or `false`
is never tracked, wherever it comes from. Every tracked value of 4 or more bytes
is redacted (`[redacted]`) from tool results before they enter the sandbox, and
from errors and output, including its JSON-escaped form. Two fields are cut
before redaction runs: a tool error at 1,000 characters, and each `serverInfo`
field that `/healthz` reports at 100 characters. A secret that straddles either
cut keeps its leading part and no longer matches.

## Browser sign-in

Some hosted MCP servers take no fixed token and want you to sign in with a
browser. Add an empty `http.oauth` section, restart the service and sign in
once:

```json
{
  "name": "linear",
  "transport": "http",
  "http": { "url": "https://mcp.linear.app/mcp", "oauth": {} }
}
```

```sh
inspan upstream login linear
```

The command asks the running service to start the sign-in, opens your browser
and prints the same URL in case it doesn't open. You have 5 minutes to approve
it. The command then prints how many tools the upstream has, and they work in
`execute` right away. `--no-browser` prints the URL without opening it, and
`--port` names a service on another port. The browser has to run on the same
machine as the service, because the provider sends its answer to `127.0.0.1`.

Ctrl-C cancels the sign-in and closes its port. A sign-in that you cancel or
decline, or that fails, leaves the upstream in `needs_auth`, with the reason and
the login command in `lastError`. If the upstream already had a working
sign-in, it keeps using that one.

`inspan upstream logout linear` deletes that upstream's saved sign-in and drops
its connection. Other upstreams keep theirs. Inspan doesn't tell the provider,
so if a token may have leaked, revoke Inspan's access in the provider's settings
too. The command also deletes the saved sign-in of an upstream you have already
removed from the config.

A saved sign-in survives a restart. When the access token expires, or the server
answers 401, Inspan gets a new one with the refresh token from the sign-in. Calls
that are waiting share that one refresh, and the connection and its session stay
open. A provider can replace the refresh token each time, and Inspan saves the new
one before it uses the access.

You have to sign in again, and the upstream goes to `needs_auth`, when:

- the provider issued no refresh token, or refuses it because it expired or you
  revoked Inspan's access,
- the server answers 401 to the new access token too,
- the server answers 403 while Inspan connects,
- `http.url` changed since the sign-in,
- the access token has to be renewed and `http.oauth.client_id` changed since the
  sign-in.

If the provider can't be reached or answers with a server error, Inspan keeps the
sign-in, and the upstream is in `backoff` until a later try works.

A 403 to one tool call fails only that call, because the sign-in doesn't cover
that tool. To ask for more access, set `http.oauth.scopes`, restart the service
and sign in again.

While an upstream waits for a sign-in, calls to it fail at once with the login
command and send nothing. `search` shows the command too. Before the first
sign-in, the catalog has none of the upstream's tools. Inspan doesn't retry in
the background, and code in `execute` or `search` can't start a sign-in or open
a browser.

The server has to follow the
[MCP authorization spec](https://modelcontextprotocol.io/specification/2025-06-18/basic/authorization).
It publishes protected-resource metadata (RFC 9728) that covers `http.url` and
names an authorization server. That server publishes its own metadata (RFC 8414
or OpenID Connect discovery) and supports PKCE with `S256`. If it doesn't
register clients itself, register one with the provider. Pick a free port for
`http.oauth.callback_port`, give the provider the redirect URI
`http://127.0.0.1:<port>/callback` and set `http.oauth.client_id`. Set
`http.oauth.client_secret` too if the provider issued a secret.

[Security](#security) covers where Inspan keeps the sign-in and what it checks.

## Lifecycle

Nothing connects at start-up beyond a background warm-up; each
upstream connects on first use (`search`, `execute` or the 10-minute catalog
refresh). Connects run in the background: `search` and `execute` wait at most
2 s, and only for an upstream whose tools have never been listed; otherwise
they use the last tool list, and a call into a namespace waits for its own
connect. A connect (spawn or HTTP handshake plus the full `tools/list`) may
take `timeout_ms` or 15 s, whichever is longer. A failure puts only that
upstream in backoff: the first failure retries on next use, repeated failures
back off from 1 s doubling to 60 s. A stdio server that reports, before
`initialize`, that it needs a login (a JSON-RPC error with code 401 or 403, or
`data.token_expired`, `data.login_required` or `data.auth_required` set) goes to
`needs_auth` instead: Inspan logs its message once, background refreshes leave it
alone, and calls into it fail at once with that message. The catalog keeps
its last tool list and adds an entry of kind `status` that carries the message,
so `search` shows it even for a server that never listed a tool. The first call at
least 60 s after the last attempt starts it again, so logging in is enough to
bring it back. Its last tool list stays in the catalog. An upstream with
`http.oauth` goes to `needs_auth` when it has no usable
[sign-in](#browser-sign-in), and only a new sign-in brings it back: no later
call contacts the server or the provider. A token refresh that fails for a
temporary reason is a failure like any other, so it leads to backoff. The time a
refresh takes, at most 30 s, comes on top of the connect or call time above. A
second Inspan process that shares the state directory first waits up to 40 s for
the one that is renewing the sign-in. A
failed call is never retried, with two exceptions. When an HTTP upstream answers
404 to an established session, the client starts a new session and sends the
call once more, so a server that acted before answering 404 acts twice. When an
upstream with `http.oauth` answers 401 to the access token, Inspan refreshes it
and sends the call once more. The server refused the first one, so the call runs
once. A stdio server that exits between calls is
restarted on the next use without failing that call, and three timeouts in a
row restart a connection. A re-list is capped at 15 s, and the watcher
refreshes upstreams on their own task, so a hung upstream never delays the
workflow watcher. A server's `tools/list_changed` notification re-lists it,
and the next `search` or `execute` sees the new catalog. The service logs connects and
failures (`upstream connected`, `upstream unavailable: <redacted reason>`), and
logs an upstream's stderr at `debug` only, redacted.

## Security

- The service resolves `${env:..}` and `${file:..}` references in
  `stdio.env`, `http.headers` and `http.url` at connect time. It replaces each
  tracked value (see [Secret references](#secret-references)) of 4 or more
  bytes in results before they enter the sandbox, and filters errors, final
  output, `/healthz` `lastError` and log lines the same way. The filter matches
  exact values (raw and JSON-escaped), so a shorter secret, an untracked
  literal, or a secret an upstream returns in another encoding gets past it.
- A stdio upstream runs as a child of the service, in its own process group
  or, on Windows, its own Job Object, with only `PATH`, `HOME`, `USER`,
  `LOGNAME`, `SHELL`, `LANG`, `LANGUAGE`, `LC_*`, `TZ`, `TMPDIR`, `TERM` and
  the `XDG_*` base directories from the service's environment, plus its own
  `env`. It inherits another upstream's `${env:..}` credential only when that
  variable's name is on the allowlist, such as an `LC_*` name, so keep
  credentials in variables outside it. The filter controls inheritance only.
  The child runs as the service's user, so it can read that user's files,
  other upstreams' credential files included, and, where the OS allows it, the
  service's environment. Run only stdio upstreams you trust with that access.
  Pass anything else it needs through its `env`
  (`"NODE_OPTIONS": "${env:NODE_OPTIONS}"`). Stopping it kills the whole
  group, so a server behind a wrapper (`npx`, `uvx`, `sh`) stops too. `args`
  are visible in `ps`, which is why they cannot hold references. On Windows the
  allowlist also passes the system variables programs need to start
  (`SYSTEMROOT`, `COMSPEC`, `PATHEXT`, `TEMP`, `USERPROFILE`, `APPDATA`,
  `LOCALAPPDATA` and the rest of `client_stdio::INHERITED_ENV_WINDOWS`), and
  matches names in any case.
- An HTTP upstream never follows redirects (a 3xx is an error), so its headers
  never reach another host. A reference in the URL or headers over `http://` to
  a non-loopback host needs `http.allow_insecure: true`. The check looks for
  references only, so a credential written literally into `http.url` goes out
  over `http://` without it. Use `https://` and references. Transport errors
  leave out the URL, but an HTTP error status adds up to 300 characters of the
  response body, redacted of tracked values only, so an upstream that echoes
  its URL can put an untracked literal from it into the error.
- Inspan saves a [browser sign-in](#browser-sign-in) in
  `upstream-oauth/grant-<name>.json` in the
  [state directory](config.md#state), readable by its owner only, and never in
  the config. The file holds the access token, any refresh token, and a client
  secret if the provider issued one at registration. A secret you configured
  stays in its reference. The service sends the access token only to the exact
  `http.url` it was issued for, so a changed URL needs a new sign-in. It sends the
  refresh token only to the token endpoint that issued it, and asks for the same
  resource. It redacts every token, authorization code, `state` value, PKCE
  verifier and client secret of a sign-in like any other tracked value, and each
  token from a refresh before it uses it. It keeps the last 64 of these values for
  each upstream. From a provider's error it shows only `error` and
  `error_description`, cut to 300 characters after redaction. Two lock files,
  `grant-<name>.lock` and `changes.lock`, sit beside the grants and hold no data.
- Only the `inspan` command can start a sign-in or a logout. The service refuses
  the request when it carries a header that browsers add (`Origin` or any
  `Sec-Fetch-*`) or lacks Inspan's own header. The provider's answer goes to a
  listener on `127.0.0.1` that closes when the sign-in ends. The listener ignores
  any request without that sign-in's random `state`, so a web page can't finish
  or cancel it. Any program running as you can still ask for a sign-in, but it
  needs your approval in the browser.
- A sign-in or a refresh follows no redirect and reads at most 64 KiB per answer. It stops
  when the metadata or the browser's answer names a resource or issuer other than
  the expected one, or when an endpoint doesn't use `https://`. Only an upstream
  on loopback may name `http://` or loopback endpoints.
- One message from an upstream (a stdio line, an HTTP body or SSE event) is
  capped at 16 MiB; a larger one fails the connection.
- The host enforces `allow`/`deny`. A denied tool has no catalog entry and
  no global, and `tools.call` on it throws without contacting the upstream.
  Use `deny` for destructive tools you never want a script to reach.
- An upstream's tool descriptions and results are its own text. Treat them as
  data from that server, as you would its direct MCP tools.

The design and its acceptance tests are in the
[upstreams contract](upstreams-contract.md), a design record that has not kept
up with the code. Where the two differ, this page and the code govern.
