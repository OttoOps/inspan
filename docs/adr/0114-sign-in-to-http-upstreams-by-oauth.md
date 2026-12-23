---
status: accepted
date: 2026-12-23
---

# Sign in to HTTP upstreams through the service, on a person's command

## Context

More hosted MCP servers accept only the browser sign-in in the MCP
authorization spec, and Inspan could send only a fixed header. The tokens from a
sign-in change over time, belong to one server and have to survive a restart, so
they don't fit the config file or the `${file:..}` references in it.

Code that a model wrote makes the upstream calls. A sign-in opens a browser and
grants lasting access, so that code must not be able to start one.

## Considered options

1. **The CLI signs in by itself and writes a token file.** The service learns
   about the file at its next connect. Until then its redactor doesn't know the
   tokens, and two processes own the upstream's state.
2. **The first call to an upstream opens the browser.** Most desktop clients do
   this. In Inspan it would let a script open windows on the user's desktop and
   ask for approvals.
3. **The CLI asks the running service, and the service does the whole sign-in.**
   One process owns the state, the tokens and their redaction. The CLI opens the
   URL and prints the result.

## Decision

The service does the sign-in, and only the `inspan` command can ask for one.

- `http.oauth` opts an upstream in. `inspan upstream login <name>` calls
  `POST /upstream/login`, which answers in JSON lines with the URL to open and
  then the result. Closing the connection cancels the sign-in.
- The `/upstream/*` routes are loopback-only like `/mcp`. They also require a
  header that only the CLI sends and refuse `Origin` and `Sec-Fetch-*`, so no web
  page can use them. That includes the board.
- Each sign-in registers its own client unless the config names one. The browser
  returns to a listener on `127.0.0.1` that closes when the sign-in ends. A
  request without that sign-in's `state` changes nothing.
- The server must publish protected-resource metadata that covers its URL. The
  issuer must match, the authorization server must offer `S256`, endpoints must
  use `https://`, and Inspan follows no redirect. An upstream on loopback may name
  `http://` loopback endpoints, which local development and the tests need.
- Inspan has no fallback to the older spec, which treated the MCP server's origin
  as the issuer. That flow has no metadata that ties a token to one server.
- Each grant is an owner-only file in the state directory, bound to the upstream's
  name and server URL. If either one changes, the upstream needs a new sign-in.
  With one file per upstream, a logout deletes a grant without rewriting the
  others. Inspan never copies a client secret from the config into the grant.
- An OAuth upstream without a usable grant is in `needs_auth` with no retry time,
  and calls to it fail without network traffic. A login clears that. So does a
  grant on disk that this process hasn't tried, because `inspan stdio` and the
  service can share a state directory.
- A 401 always leads to `needs_auth`, and so does a 403 during a connect. A 403 to
  one tool call fails that call only, because the grant may still cover the other
  tools.
- Inspan refuses issued tokens and client secrets under 16 bytes. Redaction
  replaces exact text, and a short value would garble unrelated output.

## Consequences

- When an access token expires, the user has to sign in again until Inspan can
  refresh it. The grant already keeps the refresh token, token endpoint, issuer,
  resource, client and expiry for that.
- The browser and the service have to run on the same machine.
- If a provider doesn't register clients itself, the user registers one by hand
  and fixes `http.oauth.callback_port`.
- Repeated sign-ins leave unused client registrations at the provider.
- A logout doesn't revoke tokens at the provider. A second Inspan process that is
  already connected keeps its connection until it exits.
- Any process of the same user can still ask for a sign-in. It gets nothing until
  the user approves it in the browser.
