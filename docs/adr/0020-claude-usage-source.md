---
status: accepted
date: 2026-11-28
---

# Pools read Claude usage through each instance's own login

## Context and problem statement

ADR 0001 has pools learn of usage limits only from threads that fail on them.
It left a `UsageSource` seam for T3 to fill once it exposed its usage report
over MCP. T3 still has no such tool, and #105 decision 5 says no work waits
on a T3 change.

With no source, a reserve can only make a member a last resort. The live
`claude` pool shows the cost: `claudeAgent` has a 40% reserve, so it gets no
picks at all, and the second account takes every launch whatever either account has
left. `headroom` is refused at config load for the same reason.

I checked what T3 already shows against its source and a live install on
2026-11-28:

- T3 keeps each provider instance in `<T3 home>/userdata/settings.json` under
  `providerInstances.<id>`, with its `driver` and `config`. A Claude
  instance's `config.homePath` names its Claude home. Without one, T3 uses
  `CLAUDE_CONFIG_DIR` from its own environment, and then `~/.claude`, as its
  `resolveClaudeHomePath` does. A driver's default instance has the driver's
  name as its id, and the file can leave it out.
- Each Claude home holds `.credentials.json`, with the account's OAuth access
  token and its expiry. Claude Code keeps that token fresh.
- `GET https://api.anthropic.com/api/oauth/usage` with that token and the
  header `anthropic-beta: oauth-2025-04-20` returns a `five_hour` and a
  `seven_day` window. Each is `{utilization, resets_at}`, with utilization
  from 0 to 100, or `null` when the window holds no use. The claude-dashboard
  plugin reads the same endpoint for its status line.

## Decision drivers

- No change to T3.
- t3cm holds no credential of its own and never changes one. A token t3cm
  refreshed would race Claude Code's own refresh and could sign the account
  out.
- A wrong "no usage left" reading benches an account for nothing. A missing
  reading only puts the pool back where it is today.
- One request per account every few minutes, however many picks run.

## Considered options

1. Read each Claude instance's token and ask the OAuth usage endpoint.
2. Keep waiting for a T3 tool.
3. Estimate usage from the token counts t3cm keeps per run, as ADR 0012 records them.
4. Run Claude Code's `/usage` command against each home.

## Decision outcome

Chosen: option 1.

- `T3Usage` is the production `UsageSource`, set at service start. Each call
  reads T3's settings file under `T3CODE_HOME` (default `~/.t3`), finds each
  member's driver, and asks that driver's source. Only `claudeAgent` has one
  today. Members of other drivers report nothing, so their pools behave as
  before, and a source for another driver plugs in beside it.
- `ClaudeUsage` finds the home the way T3 does: `homePath` with `~`
  expanded, else `CLAUDE_CONFIG_DIR` from T3's process environment, else
  `~/.claude`. t3cm can read T3's environment only on Linux while T3 runs.
  Where it cannot, an instance without a `homePath` reports no usage, since
  guessing `~/.claude` could apply another account's usage to its reserve. t3cm's own environment does not
  count. A t3cm started from inside a Claude session inherits that session's
  home, and would read the wrong account for the default instance.
- It reads the access token, skips one past its `expiresAt`, and never
  refreshes, writes or logs a token.
- Usage left is `100 - utilization` of the tighter window, with that
  window's reset time. That answers issue #74 question 4: the tightest window
  drives the pick. A weighted mix would average a nearly spent 5-hour window
  with a fresh week, and keep picking an account that is minutes from its
  limit.
- A window whose reset has already passed is dropped before the comparison.
  Each home's reading is cached for 5 minutes, or until its reset when that
  comes sooner. A 429 waits out its `Retry-After`, from 5 to 60 minutes. Any
  other failure, such as a missing file, an expired or refused token, or a
  reply t3cm cannot read, reports no usage for that member for 5 minutes and
  logs one warning.
- Config load accepts `strategy: "headroom"`.
- `wf.pools()` and the routing panel add `usageResetsAt` and
  `usageResetsAtLocal` beside `usageLeft`, and the board shows the reset.

This supersedes ADR 0001's driver that t3cm must not read provider
credentials or call provider usage endpoints. The rest of ADR 0001 stands:
limit stops still mark members, and a member the source reports at 0% left
is marked limited until its reset by the same pass.

### Consequences

- Good: a reserve is a real floor. `claudeAgent` takes its weighted share
  while it has more than 40% left, and is held at or below it.
- Good: a member at 0% is benched before a thread fails on it.
- Bad: t3cm now reads OAuth tokens. Each one stays in memory for one request,
  goes only to `api.anthropic.com` over TLS, and redirects are refused.
- Bad: the endpoint is not documented. If its shape changes, the source
  reports no usage and logs why, and pools fall back to reserves as last
  resorts.
- Bad: Claude Code on macOS keeps its credentials in the Keychain, so there
  the source finds no `.credentials.json` and reports nothing unless one
  exists.
- Neutral: t3cm does not read a weekly cap scoped to one model, which the
  reply lists in `limits[]` with kind `weekly_scoped`, so a pool pinned to
  that model can still run into it.

## Pros and cons of the other options

- **Option 2, wait for T3.** Bad: it blocks on upstream work that #105 says
  nothing waits on.
- **Option 3, token counts.** Bad: t3cm knows what a run used, but not the
  plan's limit or where the window started, so it cannot say what is left.
- **Option 4, `/usage`.** Bad: it spawns a Claude Code process per poll,
  and its output is written for people, so a wording change breaks the parse
  without an error.
