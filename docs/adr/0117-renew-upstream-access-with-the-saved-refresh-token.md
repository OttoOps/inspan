---
status: accepted
date: 2026-12-23
---

# Renew upstream access with the saved refresh token

This extends [ADR 0114](0114-sign-in-to-http-upstreams-by-oauth.md), which
signs in to an HTTP upstream but needs a new sign-in whenever the access token
expires. Its rules on who may start a sign-in stand.

## Context

Access tokens often last an hour or less. The saved grant already holds the
refresh token, the token endpoint, the resource and the client.

Many providers rotate refresh tokens. Each refresh returns a new one and ends the
old one. Some treat a second use of an old one as theft and end the whole grant.
So a lost answer, a lost write or two refreshes at the same moment can cost the
user their sign-in. A tool call may also change something, so Inspan can't resend
one unless it knows the server didn't run it.

## Considered options

For a live connection:

1. **Reconnect with the new token.** It reuses the connect path. It also ends the
   MCP session every time a token expires, along with any state the server keeps
   in it.
2. **Swap the token on the live connection.** Calls in flight carry on, the session
   survives and nothing is listed again.

For when to refresh:

1. **Some time before expiry.** It avoids a rare 401 at the boundary. It needs
   a rule for a refresh that fails while the old token still works, and a margin
   that suits both a one-minute and a one-day token.
2. **At the recorded expiry, or when the server answers 401.**

For two Inspan processes that share a state directory:

1. **Let each refresh on its own.** With rotation, the second one can end the grant.
2. **Let only the service refresh.** `inspan stdio` can run without the service.
3. **Take turns with a file lock.**

## Decision

Swap the token on the live connection, refresh at expiry or on a 401, and take
turns with a file lock.

- **One refresh at a time.** Calls that need new access wait for the same refresh,
  which runs in its own task, so a caller that gives up doesn't cancel it. A process
  holds `grant-<name>.lock` while it asks. It then reads the grant again and uses a
  token that another process saved meanwhile.
- **At expiry, with no margin.** Inspan counts the lifetime from before it sent the
  token request, so its expiry comes slightly before the provider's. If a token still
  expires on the way, the server answers 401 and the next rule applies.
- **After a 401, once.** A 401 means the server didn't run the request. Inspan
  refreshes and sends that request once more. If the server refuses the new token too,
  the upstream goes to `needs_auth`. No other call gets another refresh until the
  server has accepted that new token, so a server that refuses every token causes no
  loop, however many calls are running.
- **Saved before used.** The new grant is on disk before any request carries its
  token. If the write fails, the upstream backs off and Inspan keeps the grant in
  memory to save it on the next try, or when the service stops. It doesn't spend the
  old refresh token again. A stopping service waits, within its shutdown deadline, for
  a refresh that is running.
- **A login or a logout wins.** The refresh replaces the file only if it still holds
  the grant the refresh started from. A short lock, `changes.lock`, covers that check
  and every other change to a grant. A login and a logout never wait for the token
  endpoint.
- **What ends a grant.** Only an OAuth error code from the token endpoint counts as an
  answer about the grant. `invalid_grant` leads to `needs_auth`, and Inspan deletes the
  refresh token so that no restart or other process sends it again. Any other code
  leads to `needs_auth` too, but Inspan keeps the refresh token, because a config fix can
  make it work. A network error, a 408, 429 or 5xx, an answer without a code,
  `server_error`, `temporarily_unavailable` or `slow_down` keeps the grant and uses the
  upstream's normal backoff.
- **Same place, same resource, same client.** The request goes to the recorded token
  endpoint, checked again with the rules of a sign-in because it comes from a file, and
  names the recorded resource. If `http.oauth.client_id` changed since the sign-in,
  Inspan asks for a new one and sends nothing.
- **The grant keeps its id.** A refresh is the same sign-in. `needs_auth` still ends
  only when a grant with another id appears.

## Consequences

- A sign-in lasts as long as the provider lets its refresh token live. The 10-minute
  catalog refresh renews access too, so an idle upstream keeps its grant alive.
- When the token endpoint is down, an upstream with expired access is in `backoff`,
  and a call to it can take up to 30 seconds to fail. A second process first waits up
  to 40 seconds for the one that holds the lock.
- If the connection breaks after the provider rotated the token and before Inspan read
  the answer, the new refresh token is lost. Inspan tries the old one again. Some
  providers accept it for a short time, and others end the grant.
- A server that answers 401 to one tool, whatever the token, takes the whole upstream
  to `needs_auth`. ADR 0114 already treats a 401 that way.
- The redactor keeps the last 64 values that one upstream was issued, at least 10
  refreshes' worth, so it doesn't slow down as a service runs for months.
- An older Inspan that shares the state directory ignores the locks. It never
  refreshes, so it can't spend a refresh token.
