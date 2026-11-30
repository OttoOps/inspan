---
status: accepted
date: 2026-11-30
---

# Voice gets its own T3 session, held by t3cm

## Context and problem statement

Issue #415 adds dictation to the board through T3 Code's Voice API:
`/api/voice/status`, `/api/voice/transcribe`, `/api/voice/post-process`,
`/api/auth/websocket-ticket/media` and `/ws/voice`, which are Environment HTTP
routes that `/mcp` does not expose as tools. t3cm reaches T3 with an MCP OAuth
client token, and T3 Code rejects that token on every route outside `/mcp`, so
t3cm needs a second credential for the Voice API and has to decide who holds
it and what it may do.

## Decision drivers

- The browser never sees a T3 bearer token. A remote board over Tailscale
  Serve or a pairing cookie must not gain a credential that works on T3
  directly.
- Least privilege: speech needs none of settings, filesystem, terminal or
  source control.
- No new cost for users who never dictate: no session minted, nothing added
  to T3's session list.
- The MCP session keeps working as it does today, whatever happens to voice.

## Considered options

1. Widen the MCP OAuth client so its token works on the voice routes.
2. Hand the browser a T3 session and let it call T3 Code directly.
3. Mint a separate `orchestration:operate` bearer session for t3cm with the
   local `t3` CLI, keep it server-side, and proxy the voice routes.

## Decision outcome

Chosen: option 3.

- **Minting.** On the first voice request, t3cm runs
  `t3 auth session issue --scope orchestration:operate --label
  t3-codemode-voice@<hash> --ttl 30d --json` with the binary that
  `find_t3_binary()` finds. `<hash>` is the same store-path hash as the MCP
  label's, so two t3cm instances on one machine keep their sessions apart.
  `orchestration:operate` covers the voice and media-ticket routes.
- **Storage.** The token, its session id and its expiry live in the
  `voice_token` table in `store.db`, a separate row from the MCP `token`
  table. t3cm loads it at startup, so a restart reuses a valid session.
- **Refresh.** t3cm mints a new session when the stored one has 3 days or
  less left, and when T3 answers `401` to it. A caller that got the `401`
  names the rejected token, so concurrent callers that hit the same `401`
  share the one new session it causes. t3cm drops the rejected token from
  memory and from `store.db` before it mints, so a failed mint never hands
  that token out again.
- **Rotation.** After each mint, t3cm revokes every other session with its
  own voice label, and leaves the MCP label's sessions and other instances'
  sessions alone.
- **Redaction.** `HttpT3::redact`, which `App::redact` and every T3 error
  path use, replaces both the MCP and the voice token, longest first, so a
  token that contains the other is never half-redacted.
- **Access.** `T3Client::voice_session` returns T3's origin and a valid
  token, and `voice_session_rejected` forces a refresh after a `401`. The
  voice proxy routes that #415 adds next call them from behind
  `board_guard`, and no route returns the token to a browser.

Option 1 needs a change in T3 Code, which keeps MCP clients to `/mcp` on
purpose, and would put voice on the MCP token's broader scopes. Option 2
gives every board browser, remote ones included, a token that works against
T3 directly and bypasses `board_guard`.

### Consequences

- Good: a leaked board session or page never yields a T3 credential.
- Good: the voice session holds only `orchestration:operate`, and a user who
  never dictates never gets one.
- Bad: t3cm holds a second long-lived T3 credential in `store.db`, under the
  same file permissions as the MCP token.
- Bad: minting needs the local `t3` binary, so voice works only with a local
  T3 Code install, which #415 already assumes. Remote T3 environments are
  #416.
- Neutral: T3 Code's session list shows one extra `t3-codemode-voice@<hash>`
  session per t3cm instance that has used voice.
