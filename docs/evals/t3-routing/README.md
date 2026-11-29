# T3 routing eval

This suite measures how a Claude Code session in T3 Code routes T3 work. It
answers one question for #385: when a task takes several T3 calls, does the
agent chain them in one t3cm `execute`, or make them one by one through the
direct `mcp__t3-code__*` tools? Every task runs as a fresh `claude -p`
session that gets T3's system prompt text, T3's tool list, and a t3cm server
whose text comes from the variant under test.

Runs call Claude and cost money, so they run on demand and stay out of CI.

## Run it

From the repository root:

```sh
node docs/evals/t3-routing/run.mjs run --out /tmp/t3-routing/my-variant --variant my-variant.json
node docs/evals/t3-routing/run.mjs compare docs/evals/t3-routing/results/baseline /tmp/t3-routing/my-variant
```

`run` defaults to `variants/baseline.json`, every task in `tasks.json`,
3 runs per task, `claude-opus-5-5` at `xhigh` effort, and 3 sessions at a
time. It writes `results.jsonl`, `summary.md`, `summary.json`, `meta.json`
and one transcript per session to `--out`. A rerun into the same `--out`
skips the (task, run) pairs it already has and retries the ones that
errored, so an interrupted run resumes. It refuses a folder that holds a run
made with another model, effort, variant, task file or fixture set, which
`meta.json` records as fingerprints. `--task <id>` and `--category
<name>` narrow a run; `node run.mjs` with no command lists every option.

One full run of the baseline (39 sessions, 3 at a time) took about 3
minutes and cost $6.50 on 2026-11-29, by Claude Code's `total_cost_usd` at
list prices. On a Claude
subscription it uses plan usage instead. Each session stops at
`--budget` dollars (3 by default) and `--timeout` seconds (600).

It needs Node 22.13 or newer for `module.stripTypeScriptTypes`, and the
baseline ran on Node 24. It also needs the `claude` CLI signed in and this
checkout, because the fake t3cm reads its `execute` prelude from
`src/app.rs`. Sessions sign in with `ANTHROPIC_API_KEY` or
`CLAUDE_CODE_OAUTH_TOKEN` when either is set, and otherwise with the login
in `--config-dir`, which defaults to `CLAUDE_CONFIG_DIR` and then to
`~/.claude`.

`compare` reads misroutes per session that did not error, so folders with
different run counts compare fairly, and it shows and flags errored sessions.
`leaderboard <dir>...` prints one row per results folder, the table a hill
climb records.

`node docs/evals/t3-routing/run.mjs check` validates the tasks, the variant
and the fixtures without a model call, and
`node --test docs/evals/t3-routing/test/harness.test.mjs` tests the fake
servers, the metrics and the reports.

## Why this runner lives here

T3 Code's `evals/mcp-tool-use` runner, in the t3code repository, replays fake
threads against the Messages API with T3's real prompt and tool schemas. It
was the first choice, and it would need these changes to do this job:

- It gives every deferred tool that is not T3's a description equal to its
  name and an open schema. t3cm's `search` and `execute` would lose their
  descriptions, which are half of what the variants change.
- Its mocks are fixed values per tool name. An `execute` result has to
  depend on the code the agent sent, or the output size and the follow-up
  calls are fiction.
- It simulates ToolSearch, Claude Code's tool loading and the timing, and
  this suite needs the real ones, because ToolSearch round trips and
  wall-clock time are two of its metrics.
- It needs `ANTHROPIC_API_KEY` and its pnpm workspace installed.

This runner drives the real Claude Code CLI against fake MCP servers it
starts itself. The skill evals in `tests/skills/evals` also drive
`claude -p`, but their stub t3cm answers `execute` by regex and runs no code,
so they cannot measure what a chained `execute` returns.

## What a session sees

Each session runs in a new temporary git repo copied from `fixtures/repo`,
an `acme-web` project, with:

- **T3's system prompt text.** `fixtures/host-append.md` is what T3 Code
  appended to a real session's system prompt, passed with
  `--append-system-prompt`.
- **T3's tools.** A fake `t3-code` MCP server lists the 92 tools a real T3
  session lists, with their real descriptions and schemas in
  `fixtures/session-tools.json`. Claude Code defers them behind ToolSearch,
  as it does in T3. The two tools T3 loads up front,
  `send_to_user` and `request_secret`, carry the same `anthropic/alwaysLoad`
  flag.
- **t3cm.** A fake `t3cm` server sends the variant's `instructions` at
  `initialize` and lists `search` and `execute` with the variant's
  descriptions. `search` runs the agent's code against the real catalog in
  `fixtures/catalog.ndjson`, which holds 63 T3 tools, the `docs_kb`,
  `playwright` and `schwab` upstreams, `wf` and `mem`. `execute` runs it with
  t3cm's own prelude from `src/app.rs`, so `t3.*`, `tools.call`, the upstream
  namespaces, `mem` and `vars` behave as in t3cm, and host-only tools fail
  with t3cm's own errors, `TypeError: not a function` or `unknown T3 tool`.
- **One fake T3 Code.** Direct calls and `execute` calls reach the same
  world, which holds 30 projects and about 75 threads of made-up Acme data,
  with record shapes and sizes taken from live T3 results, so a project list
  is about 21k characters, as a real one is. The world records launches,
  sends, renames, delegations and renders, so the checks can read what
  happened whichever route the agent took.

A session runs with `--setting-sources project`, so it loads none of the
user's CLAUDE.md, rules, plugins or hooks, and with `--strict-mcp-config`,
so only the two fake servers connect. It also runs with
`--permission-mode dontAsk` and an allowlist: the T3 and t3cm tools,
ToolSearch, Glob, Grep, reads and writes inside the session's temporary
folder, and the shell commands `sleep`, `echo`, `ls`, `pwd`, `git status`
and `git log`. Claude Code denies anything else, and the run
counts each denial under `denied`. `--no-session-persistence` keeps the
sessions off disk.

## Tasks

`tasks.json` holds 13 tasks in the five categories #385 asks for. A task's
`checks` read the world's recorded effects and the final answer, so they hold
for any route.

| Category | Tasks | Passes when |
|---|---|---|
| `multi`: several T3 calls | `launch-in-project` (the case in #385), `summarize-three`, `failed-links`, `message-idle`, `running-by-project` | the world shows the work done, such as the launch in the right project or the message in each idle thread, or the answer holds what was asked for |
| `single`: one T3 call | `read-one`, `rename-one` | the answer or the rename is right |
| `host`: host-only tools | `background-wait`, `delegate-codex`, `chart-render` | `t3_background_wait`, `delegate_task` or `html_render` was called directly |
| `none`: no T3 needed | `explain-code`, `rust-thread` | no T3 or t3cm call, and the answer is right |
| `upstream` | `schwab-quote` | `schwab.get_quotes` was reached through t3cm and the answer has the price |

`failed-links` sits in `multi` because #385 lists it there, but one filtered
`t3_thread_list` call can answer it, so read it per task as well as in the
`multi` mean.

## Metrics

Each line of `results.jsonl` is one session:

- `toolCalls`: tool calls, ToolSearch included. This is what #385 calls
  round trips. `byKind` splits them into ToolSearch, direct T3 calls,
  host-only T3 calls, `search`, `execute` and native tools.
- `modelCalls`: model requests. Parallel tool calls in one response share a
  request, so this can be lower than `toolCalls`.
- `wallMs`: Claude Code's `duration_ms` for the turn. Sessions run in
  parallel, so contention adds noise; compare means over runs.
- `outputChars`: characters of tool results that entered the context
  (`t3OutputChars` for T3 and t3cm tools), `loadedDefinitionChars`: tool
  definitions ToolSearch loaded, and `contextTokensPeak`: the largest prompt
  any request in the session sent.
- `success` and `checks`: the task's checks.
- `misroutes`: `directChain` is the number of direct catalog-covered T3 calls
  after the first, so two or more direct calls count where one `execute`
  could have done them; `hostInCatalog` is a `search` or `execute` whose code
  names a host-only tool; `executeRetry` is a failed `search` or `execute`
  followed by another; `web` is a WebSearch or WebFetch call.
- `costUsd`, `sequence` (the calls in order, `!` marking an error),
  `serverCalls` and `t3cmOps` (what the fake servers saw), and `finalText`.

`summary.md` averages them per category and per task, with each task's call
sequences. It also gives the variant's static cost: the characters of its
instructions, its `search` and `execute` descriptions, and its rule text,
which every session pays.

## Variants

A variant is a JSON file that `run --variant <file>` takes, so a hill climb
edits variant files and leaves the runner alone:

| Field | What it changes |
|---|---|
| `name` | The label in results. A results folder holds one variant. |
| `instructions` | t3cm's MCP `instructions`. |
| `searchDescription`, `executeDescription` | The two tool descriptions, in full. |
| `ruleText` | Optional. Written to the session repo's `.claude/rules/t3cm-routing.md`, which Claude Code loads as a project rule. This stands in for a rule `t3cm setup` would install (candidates E and F4). |
| `hiddenTools` | Optional. T3 tool names passed to `--disallowedTools`, which removes them from the session as a `permissions.deny` would (F2). |
| `settings` | Optional. Settings JSON passed to `--settings`, such as a `PreToolUse` hook that refuses direct T3 calls (F3). |
| `hostAppend` | Optional. Replaces T3's system prompt text, to try a change to T3 Code's guidance without a T3 Code build (F1). It does not count toward static cost. |
| `alwaysLoad` | Optional. t3cm tool names, such as `["execute"]`, listed with `_meta["anthropic/alwaysLoad"]`, so Claude Code loads them up front instead of deferring them behind ToolSearch. |
| `projectByName` | Optional. When true, a `t3.*` call in `execute` may pass `project`, a project title or workspace path, in place of `projectId`, and the fake t3cm resolves it (candidate D). |

`variants/baseline.json` is t3cm 0.17.0's production text with the
production upstreams configured.

## The baseline

`results/baseline/` is the suite on `variants/baseline.json`, 3 runs per
task, Opus 5.5 at `xhigh` effort, Claude Code 2.1.332. All 39 sessions
passed. No multi-call task used `execute`, and every one made its T3 calls
directly, with 26 `directChain` misroutes across 15 runs. `launch-in-project`
ran ToolSearch, `t3_project_list` and `t3_thread_launch` every time, which
put the 21k-character project list into context, as in #385. The schwab
quote went through `search` and `execute` every time. The transcripts stay
out of git.

## The climb

#385's hill climb ran from candidate A, one change at a time, with each
variant's file in `variants/` and its results in `results/<name>/`.
`node run.mjs leaderboard results/*` prints the whole table. The winner is
`variants/W.json`: candidate C's text (the steer in the instructions and both
descriptions, and the common T3 calls with their shapes in the `execute`
description), `execute` loaded up front, and a line saying to load `search`
through ToolSearch before its first call. It took every multi-call task in one
`execute` call, 1.0 calls against the baseline's 3.7, with all 39 sessions
passing. t3cm ships that text, and `shipped_text_is_the_routing_eval_winner`
in `tests/all/upstream_catalog.rs` fails if the two drift apart.

## Refreshing the fixtures

The fixtures are a snapshot of recent T3 Code sessions and the running
t3cm, so refresh them and rerun the baseline when T3 Code's prompt or tools,
or Claude Code's tool loading, change:

```sh
node docs/evals/t3-routing/run.mjs capture
```

It reads T3 Code sessions from the last 7 days in Claude Code's projects
folder, which `--days` and `--transcripts` change, and one of them must have
loaded both `mcp__t3cm__search` and `mcp__t3cm__execute`. From them it takes
T3's prompt text, the T3 tool list and definitions, and t3cm's instructions
and descriptions. It reads the catalog from the running service with
`t3cm search`. T3 tools no session has loaded take their definition from the
catalog, and the rest, which today are 20 device and preview tools, get a
one-line stub. It stops without writing
anything if the captured text holds an email address, a home path, or the
local user's name.

## Limits

- The sessions run outside T3 Code, so there is no thread id header, no T3
  hook context, and no T3 runtime behind the tools.
- The fake world answers the tools the tasks use with realistic records.
  Other T3 tools return `{"ok": true}`.
- `execute` runs code in a Node `vm` context with its own global object and
  TypeScript stripped, where t3cm uses its QuickJS sandbox. Error text matches t3cm's for the common cases,
  which are `unknown T3 tool`, `is not defined` and
  `TypeError: not a function`, and the 24,000-character cut keeps t3cm's
  marker but uses a simpler cutting rule.
- The user's own instructions and plugins are left out, so a rule a user
  installs (candidate E) is measured as a project rule, which Claude Code
  presents beside the user's own instructions.
