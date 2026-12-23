# Execute globals

These are the only globals inside `execute`. There is no fs, require, process,
fetch, import or timers.

| Global | What it is |
|---|---|
| `t3` | Every T3 tool by exact name (`t3.t3_thread_list(input)`), an alias without the `t3_` prefix, and `t3.call(name, input)`. A failed call throws an `Error` with T3's message. |
| `<ns>` | One per enabled upstream, named by its `name`, present even before its tool list is known: each allowed tool by exact name (`cbm.search_graph(input)`, `cbm["get-thing"](input)`), a sanitized alias when it is free (`cbm.get_thing`), and `cbm.call(name, input)`. A tool named `call` is reached with `cbm.call("call", input)`. |
| `tools` | `tools.call("ns.tool", input)` for `t3` (which keeps the `t3_` alias and the deny list) and any upstream namespace. It doesn't reach the built-in `typesafe` namespace. The name splits at the first dot, so `tools.call("cbm.a.b")` calls tool `a.b`. |
| `mem` | `get(key)`, `set(key, value)`, `del(key)`, `list(prefix?)` on the session namespace; `mem.ns(name)` opens a shared one (for example `work:widgets#41`). JSON values, 1 MB each. |
| `vars` | A plain object restored before the run and saved after it (also after a thrown error; a CPU or wall kill loses that run's changes). REPL state across calls and restarts. |
| `wf` | The workflow layer, acting as the calling thread. |
| `typesafe` | `typesafe.ask(input)`, which asks TypeSafe's Jev model a question set. Present only while [`typesafe.enabled`](config.md#typesafe) and `typesafe.sandbox` are both on. |
| `console` | `log`/`info`/`debug`/`warn`/`error`, captured to `logs` (50 lines / 4,000 chars). |

The full signatures are on the [API reference](api.md) page.

## t3

```js
async () => {
  const { threads } = await t3.thread_list({ allProjects: true, limit: 20 });
  return threads.filter(t => t.status === "running").map(t => t.link);
}
```

`t3.thread_list` and `t3.t3_thread_list` are the same tool. A tool on the
config's `deny` list throws without reaching T3. Before Inspan has T3's tool
list, as on a first start with T3 unreachable, `t3.<name>` is resolved on the
first call, which fetches the list then. A run that makes no T3 call sends
nothing to T3. If the run ends while that fetch is under way, a call doesn't
fetch the list again until 30 seconds after that fetch started, and until then
it needs the tool's full `t3_` name.

## Upstream namespaces

Each enabled upstream adds one frozen global named after it. With the `cbm`
upstream from the [Upstreams](upstreams.md) example:

```js
async () => {
  try {
    return await cbm.list_projects({});
  } catch (e) {
    return `cbm failed: ${e.message}`;
  }
}
```

`tools.call("cbm.list_projects", {})` reaches the same tool by its qualified
name. Use `search` to find an upstream's tool names; `catalog` is not a global
inside `execute`.

## mem and vars

`mem` is a key-value store on the session namespace. The session defaults to
`thread:<caller>`, so each thread gets its own, and `mem.ns(name)` opens a
namespace any thread can share:

```js
async () => {
  await mem.ns("work:widgets#41").set("handoff:pr1", "PR 1 merged at d4db97c");
  return await mem.ns("work:widgets#41").get("handoff:pr1");
}
```

`vars` is a plain object. Whatever a run leaves in it is there at the start of
the next run in the same session, across service restarts:

```js
async () => {
  vars.runs = (vars.runs ?? 0) + 1;
  return vars.runs;
}
```

## wf

`wf` is the thread-workflow layer. Threads form a tree of links, each between a
parent and a child, and the service keeps every link and message in its store.

- `wf.init({role, label?, root?, issue?, parentIssue?, part?, profile?})` starts a thread with no parent link. A role
  that `roles.overseer.children` lists, which is only `ticket` by default, joins
  the board the way `wf.join({ parent: "board", label, role: "ticket" })` does,
  under the board launch's label, `label`, or its T3 title, in that order. The
  result names `parent: "board"` and the label. `root: true` keeps the thread
  off the board as a standalone root. Every other role starts as a root.
  `wf.init` is for a ticket started on its own, but a ticket launched from the
  board that calls it instead of its brief's `wf.join` still clears its launch
  from the board's pending list. The service matches the launch by the thread
  T3 created for it, never by label, so a ticket started by hand under the
  same title leaves another launch on the pending list.
- `wf.openChild({role, label})` returns a `brief` block the parent pastes into
  the child's launch brief; the child runs the
  `wf.join({parent, label, role, down, miss, stall, launchId})` call it contains. When
  the parent launches the child with `t3.t3_thread_launch` in `execute`, the
  service records the new thread on its launch in the pending list, and the
  watcher's never-joined report links to it. It never refuses a worker for
  lack of [execution slots](config.md#execution-slots): each worker takes
  one, and a ticket may fan out past `maxActiveWork`.
- `wf.openChild`, `wf.join`, `wf.init` and `wf.launchTicket` take an optional
  `issue`, `parentIssue` and `part`. `issue` is the GitHub issue the link
  works, `parentIssue` the epic it belongs to, each as `<owner>/<repo>#<n>` or
  the issue's URL, and `part` says which of the epic's PRs it is, as `n/N`
  with `1 <= n <= N`, such as `"1/4"`. The link stores them as
  `<owner>/<repo>#<n>` and `n/N`, and a malformed value fails the call.
  `wf.openChild` writes them into the `wf.join` call in its brief. A rejoin
  that leaves one out keeps the value the link already has. `wf.board()` and
  the board's `/api/state` return all three on each ticket and worker, `null`
  when unset. A worker link with no `issue` takes one from its pull request's
  closing references (`Closes #N`) at the next
  [GitHub reconcile](board.md#github-reconcile).
- `wf.launchTicket`, `wf.dispatch`, `wf.init`, `wf.join` and `wf.openChild`
  take an optional `profile`, the name of a
  [work profile](config.md#work-profiles). The link stores it, and
  `wf.slot` resolves `review`, `passes` and `models` through the caller's
  link profile, else its parent link's, so a ticket's profile reaches its
  workers unless `wf.openChild` names another for one of them.
  `wf.launchTicket` and `wf.dispatch` check the name against the project's
  resolved slots: an unknown or blank name throws, listing the profiles, and
  leaves an error card. They resolve `models.ticket` through the profile.
  A profile's `models.ticket` merges over the base ticket model, so the
  result's `modelSource` is `profile <name>` whenever the profile sets it,
  even to an effort alone, and `argument` when `wf.launchTicket`'s `model`
  or `effort` overrides it. A profile that sets `models.ticket` to `null`
  falls back as an unset slot does.
  `wf.openChild`, `wf.join` and `wf.init` check only the name's form
  (letters, digits, `-`, `_`, `.`, starting with a letter or digit); a name the config lacks warns at the
  child's next `wf.slot` and resolves the base slots. `wf.openChild` writes
  `profile` into the `wf.join` call in its brief, and a rejoin without it
  keeps the link's. `wf.init` with `profile` sets it on the link the thread
  joins or already holds, and throws for a thread with no link. `wf.board()`
  returns `profile` on its `parent` and on each child, `null` when unset, and
  the board's `/api/state` returns it on each ticket, worker and pending
  launch that has one.
- `wf.openChild` takes `plan`, a [`wf.split`](#wfsplit) id, for a worker
  that builds one of that plan's PRs, with `part` set to its `n/N`.
- `wf.openChild` also takes `pr: { format?, sections?, passes?, mergeOnly?, method? }`,
  the PR description format a worker's [`wf.pr`](#wfpr) `opened` event is
  checked against. It is stored on the child's link when the child joins.
  `method` is the repo's merge method, `merge`, `squash` or `rebase`, and a
  brief may give it with no `format`. With it,
  the service merges the PR on the board's answer to its merge card
  ([The board's merge answer](#the-boards-merge-answer)).
- `wf.send({kind, body, ask?, cause?, gate?, wake?, options?, readyAt?, readyWhen?, plan?})`, kinds `note | event | gate |
  blocker | report | handoff | closed`, to the caller's parent. Returns
  `{handle, delivery}`: `noted`, `sent`, `queued` (the parent is mid-turn, or
  delivery failed; the watcher retries), or `board` when the parent is the
  board. When the message opened a decision card, the result also carries the
  `card` id and the card's reply buttons as `options`, plus a `warning` when a
  gate's card has no buttons. A send whose answers include one over 24
  characters also returns a `warning` naming it, except a delivery-shaped
  answer (stage ids joined by commas and "and", or `skip <id>`) on a `merge`
  or `delivery:<id>` gate ([Reply buttons](board.md#reply-buttons)). `gate` also opens a gate, which stops nudges
  until the sender clears it. `handoff` and `closed` close the link. A
  worker's `blocker`, or any gate it opens other than `merge` and
  `delivery:<id>`, goes to the board past a board ticket, with `delivery: "board"`, as
  [`relay`](config.md#workflow-layer) describes.
- `options`, a list of answers on a `gate`, `blocker` or `report`, sets the
  board card's buttons in place of the ones parsed from the body. The limits
  and the parsing rules are in [Reply buttons](board.md#reply-buttons). A bad
  entry fails the send. A thread parent gets only the body.
- `plan`, on a `gate` only, is a plan id from [`wf.split`](#wfsplit) that
  this ticket made. It binds the plan to the gate: the board shows it in the
  card's Full message and in the ticket's drawer, and a thread parent gets
  it written out under the body. A later message from the thread does not
  change it. Any other kind, an unknown id, or another ticket's plan fails
  the send.
- `ask`, on a `blocker` only, is the decision as one question of 1 to 300
  characters on one line, with the choices named. inspan stores and sends
  the blocker with `**ACTION NEEDED:** <ask>` as its first line, then a
  blank line and `body`, so the board card and a thread parent show the ask
  ahead of the evidence. A parent's `bodyCap` never cuts the ask line. `body` may be left out when `ask` says it all. A
  blocker needs `ask` or an `**ACTION NEEDED:**` line in `body`: one with
  neither fails, as does an `ask` on any other kind, or one that is empty,
  runs onto a second line, is over 300 characters or carries the marker
  itself. See [Blocker asks](board.md#blocker-asks).
- `cause`, on a `blocker` only, is a short stable name for a failure other
  work shares, such as a red check or test on `main`: 1 to 120 characters
  on one line. The board groups open blockers with the same cause, compared
  ignoring case and spacing, and links their cards; each card is still
  answered on its own. Causes group across repositories, so start a
  repository's failure with the repository and branch. A thread parent
  gets it as the message's closing `Cause:` line. See
  [Blockers with the same cause](board.md#blockers-with-the-same-cause).
- `readyAt`, on a `gate` or `blocker` only, is an ISO 8601 time still ahead,
  for an ask that only makes sense later. The card the ask makes on the
  board starts [snoozed](board.md#snoozing-a-card) until then, and the
  result carries its `snoozedUntil`. A time with a fraction of a second
  rounds up to the next whole second, and a time already passed, or one
  that does not parse, fails the send before anything is stored. `readyWhen`
  needs `readyAt`. It is the condition the asking thread checks itself, up
  to 500 characters, shown on the snoozed card and returned as `readyWhen`.
  The board never runs it. Once it holds, the thread asks again with the
  fresh numbers: see [An ask that starts snoozed](board.md#an-ask-that-starts-snoozed).
  An ask that goes to a thread parent, not the board, makes no card and is
  not held until `readyAt`: it follows the link's usual wake policy. The
  stored message, and the wake when the send makes one, carry
  `Ready at: <time>` and `Ready when: <condition>` lines after its body and
  before any `Cause:` line; a send that only lands in the parent's digest
  keeps them in the message `wf.show` returns. The parent decides what to do
  with it.
- `wf.reply`, `wf.gate`, `wf.close`, `wf.inbox`, `wf.show`, `wf.board`,
  `wf.adopt` and `wf.sweep` cover the rest of a link's life.
- `wf.pause({ child?, paused? })` pauses a link that is parked on purpose:
  the caller's own parent link, or with `child` one of its child links.
  `paused: false` resumes it. The [board](board.md#pausing) shows it as
  paused in place of idle. A paused ticket holds no
  [execution slot](config.md#execution-slots), and a paused worker no slot of
  its own, so pausing one can let the flow pick again.
- `wf.launchTicket`, `wf.dispatch`, `wf.cards`, `wf.answer` and `wf.feed` work
  with the [board](board.md). `wf.launchTicket` and `wf.dispatch` throw, and
  leave an error card, when the board is at its
  [ticket cap](config.md#the-ticket-cap). They do not check `maxActiveWork`.
- `wf.exception` opens [one owner decision](board.md#one-time-exceptions)
  from a ticket, worker or unlinked thread. `wf.exception.cancel({request})`
  withdraws a pending request. `wf.exception.take({request})` claims an
  approved process action once or reads the result of a GitHub push.
  No `wf` call can approve the request or switch logins.
- `wf.issue({ url, title?, note?, blockedBy?, parent?, track?, priority?, sync? })`
  reports a GitHub issue the calling thread just filed. The board lists it under
  [new issues](board.md#new-issues) with the filing thread and the time. The call
  needs the caller's thread id but no parent link, so any thread can make it.
  The board asks GitHub for the issue's node id before it checks for an
  existing report. If the lookup fails, the board can still record the report
  and check its identity later. The lookup waits up to five seconds and
  reserves time to save the report before the call times out. The board
  can fill in a missing thread link and title on a later call. A retry keeps
  the first report's id and thread if GitHub confirms the original address
  and says it created the issue in the hour up to and including the report.
  Otherwise the new node gets its own entry. Set `sync: false` to skip all
  GitHub calls during reporting.
  If asked to file only, stop after reporting. If asked to file and fix,
  [follow the PR you open](#confirm-the-pr-watch) even without a worker link.
  The call returns `{ added, message, issue }`. When the issue is already on the list,
  dismissed or not, or already has a board ticket, the call adds nothing. Its
  result then has `added: false`, a `reason` of `reported` or `ticket`, the
  existing `issue` or `ticket`, and a `message` that says which. When a
  ticket's launch for the issue was dropped before the ticket joined, the call
  brings back the first entry with its id, thread and time, and returns
  `added: true` with `restored: true`, or `added: false` with
  `reason: "reported"` when that entry was dismissed. Passing any of
  `blockedBy`, `parent`, `track`, or `priority` enables GitHub wiring by default
  unless `sync` is `false`. Each entry in `blockedBy` or `parent` accepts `#N`,
  `owner/repo#N`, or a GitHub issue URL, `track` takes a flow track slug, and
  `priority` takes `"high"`, `"medium"`, or `"low"`. The service wires GitHub's
  native `addBlockedBy` and `addSubIssue` links and applies the `track: <track>`
  and `priority: <priority>` labels idempotently, creating missing labels when
  the repo lacks them. Existing links and labels succeed as `alreadyLinked` or
  `alreadyApplied`. GitHub and permission errors land in `wiring.errors` and in
  `message`. From the board's [dependency graph](board.md#the-queue--graph-view)
  you can also sync body-parsed links (`POST /api/flow/sync-links`), edit edges
  and tracks directly from the inspector (`POST /api/flow/edge`,
  `POST /api/flow/issue`), toggle an issue's flow opt-in label
  (`POST /api/flow/opt-in`), change the opt-in, track or priority of
  several issues at once or launch them (`POST /api/flow/bulk`), or run
  read-only **Triage DAG** proposals (`POST /api/flow/triage`) before
  confirming writes.
- `wf.issueStatus({ url, status })` sets a GitHub issue's native Status, such
  as `"In progress"` or `"Done"`, through `setIssueStatus`. The service matches
  `status` against the repository's planning statuses without regard to case,
  and needs no caller thread or link. It returns
  `{ set: true, changed, issue, status, previous }`, where `changed` is `false`
  when the issue already had that status and nothing was written. It never
  throws on GitHub's side, so a caller never blocks a ticket on it. When the
  repository has no planning statuses, lacks the named one, or the read or
  write fails, the result is `{ set: false, issue, reason, message }` with a
  `reason` of `noStatuses`, `unknownStatus` (with the `available` names), or
  `failed` (with `permission`). Only an issue ref that is not a GitHub issue,
  or an empty `status`, throws. The service also moves Status by itself at
  points of the ticket lifecycle, as [Issue Status](#issue-status) describes.
- `wf.fileIssues({ repo?, parent?, track?, priority?, labels?, queue?, report?, sync?, issues })`
  creates a batch of GitHub issues forming a dependency DAG in one call. See
  [wf.fileIssues](#wffileissues).
- `wf.pick({ pool, avoidDriver?, avoidFamily?, avoidDrivers?, avoidFamilies?, needs? })` picks a member of a configured [pool](config.md#pools)
  for one launch and returns `{ pool, pick, instanceId, driver, model, effort,
  options, reason, skipped, modelSelection }`. Pass `modelSelection` to
  `t3_thread_launch`. `reason` names the driver, model and effort chosen and
  says why that member, and `skipped` lists each member left out with
  its reason, such as `limited until 14:00 MST`. Under the `cheapest`
  strategy, `reason` names the cost, as in
  `claudeAgent claude-opus-5-5, effort high; cheapest: cost 0, weighted: weight 1 of 2`.
  The service records each pick, and `pick` is its id. When no member can
  run, it throws and names the pool. `avoidDriver` skips every member of
  that driver, such as `codex` or `claudeAgent`, each listed in `skipped`
  with the reason `same driver as caller`, so a reviewer picked from a
  mixed pool runs on another provider than the worker. `avoidFamily` skips
  every member whose model is of that model family, such as `claude`,
  `gpt` or `gemini`, whatever its driver, each with the reason
  `same family as caller`. A model id stands for its own family. With both,
  a member whose family its model id shows is judged by family alone, so
  `avoidDriver` then skips only members of that driver whose family is
  unknown. `avoidFamilies` and `avoidDrivers` take a set, such as every
  family the work under review was built on, and skip a member like any
  of them; each adds to its singular form. When avoiding families or
  drivers, runnable members known to be unlike the avoid set take
  precedence over unclassified members (skipped with `model family is
  unknown` or `driver is unknown` when a known-unlike member can run);
  when only an unclassified member can run, the pick still succeeds and
  returns a `warning` saying the review may not be independent.
  `needs` lists
  [capability tags](config.md#capability-tags), such as `imagegen`, that
  the member must have, and skips the others with the reason
  `lacks <tag>`; a pool with no such member throws. A role's
  `modelSelection` from `wf.slot("role")` carries its `needs` for this
  call.
- `wf.pickPanel({ role | spec, seats, minFamilies, avoidFamilies?, repo?, profile? })`
  picks a panel, such as a blind panel of judges: `seats` seats on distinct
  models across at least `minFamilies` model families, all or nothing.
  `spec` is a pool name, a model spec `{ model, effort?, provider? }` or
  `{ pool }`, or a list of them in order of preference, like a
  `models.reviewer` list. `role` (`ticket`, `worker` or `reviewer`) takes
  that [model slot](config.md#work-profiles) for the caller's project
  instead, whether it holds a pool, a list or one model; `repo` and
  `profile` choose the project and work profile as `wf.slot` does. The
  service plans every seat under the pool lock before it records any pick.
  A pool fills one seat per model its runnable members offer, each picked
  by the pool's strategy among that model's members, with the same skips
  `wf.pick` makes. Seats go first to the earliest entry of each family until
  `minFamilies` families are seated, then to the earliest remaining models.
  A model whose id names no family fills a seat but counts toward no family,
  and `avoidFamilies` leaves out every member and model of those families.
  It returns `{ seats, families, from, skipped, warnings }`. Each seat has
  `seat`, `source`, `pool`, `pick`, `instanceId`, `driver`, `model`,
  `family`, `effort`, `options`, `reason`, `skipped` and `modelSelection`.
  Every seat records its own pick: report each seat's launch with
  `wf.picked({ pick, thread })`. A model spec is picked like a `priority`
  pool of the instances that offer the model, so a limited or constrained
  instance is skipped, and its seat's `pool` is `null`. A model that only a
  member held at its reserve offers ranks after every other model, and a
  pool T3 can no longer run is skipped rather than failing the panel.
  When the panel cannot be filled it throws. The message names the seats and
  families found against those wanted, and each entry or member skipped with
  its reason. It records no pick and debits no pool credit
  ([ADR 0063](https://github.com/OttoOps/inspan/blob/main/docs/adr/0063-plan-a-whole-panel-before-recording-any-pick.md)).
- `wf.picked({ pick, thread })` records the thread a pick launched, so
  [`inspan doctor --repair`](getting-started.md#slots) does not give the pick
  back as one that launched nothing. The board offers to move a thread to
  another member when it stops on a usage limit, as
  [Moving a limited thread](config.md#moving-a-limited-thread) describes,
  and only for a thread with a recorded pick that is not a subagent. Board
  launches record theirs on their own. It throws when the pick is unknown or
  already launched another thread.
- `wf.pools()` lists each pool, with `mixed` and the pool's `driver`, `model`
  and `effort` (`null` in a mixed pool), and its members with their `driver`,
  `model`, `effort`, `weight`, `reserve` (the member's own, else its
  [instance's default](config.md#instance-reserves)), `reserveInherited`
  (`true` when the member sets none), `cost`, `state` (`ready`, `limited`,
  `disabled`, `constrained`, `missing-model`, `missing-effort`, or `unknown`
  when T3 did not answer), `reason`, `limitedUntil`, `limitedUntilLocal`,
  `limitReason`, `usageLeft`, `usageResetsAt`, `usageResetsAtLocal`,
  `running` threads, `picks` and `lastPick`.
  `limitReason` names the thread whose limit stop set the mark and where its
  reset time came from. `usageLeft` is the share of the member's tightest
  usage window left, 0-100, and `usageResetsAt` that window's reset, both
  `null` when the member reports no [usage](config.md#usage). The watcher sets and clears the marks, as
  [Limits](config.md#limits) describes. Each pool also has `warnings`, which
  flags a member that is the only one that can run the pool's model, or in a
  mixed pool the only one of its driver that can run its model, as
  [Sole members](config.md#sole-members) describes.
- `wf.usageStats({ window })` reports how board ticket launches are routed,
  the view the board header shows as
  [Launch routing](board.md#launch-routing). `window` is `"all"` or a count
  of `m`, `h` or `d`, such as `30m`, `24h` or `7d`, and defaults to `24h`.
  The result has `window`, `since`, `at`, `mode`, `source`, `pool`,
  `strategy`, `error`, `warnings` and `members`. `since` is `null` for
  `all`, and `source` names where the ticket model came from.
  - **`mode: "pool"`.** Each member carries what `wf.pools()` reports, plus
    `status`: `ready`, `reserve` when a usage reading is at or below its
    reserve, `unread` when it has a reserve but no usage reading, so the
    reserve keeps it for last-resort picks, `limited`, `disabled`
    when it cannot run, or `unknown` when T3 did not answer. A `reserve` or
    `unread` member's `reason` says why it is held. It
    also carries `picks` in the window, `share` and `weightShare`.
    `shareBasis` says what `share` counts: `picks`, the fraction of every
    pick in the window, former members' picks included, or `weight`, the
    configured weight when the window has no picks. A member's `reasons`
    counts its picks by kind, which is `weighted`, `priority`, `cheapest`,
    `last-resort` or `moved`. Its `skips` counts the window's picks that
    passed it over, by kind: `limited`, `reserve`, `unread`, `disabled`,
    `constrained`, `missing-model`, `missing-effort` or `other`. At the top
    level, `picks` and `reasons` cover every pick in the window, `series`
    splits the window into 24 buckets of picks per member, `recent` lists
    the latest 20 picks with their reasons, and `former` counts picks of
    instances no longer in the pool.
  - **`mode: "single"`.** `members` holds the one instance, model and effort
    that launches use, with `share` 1 and no pick history. It also carries
    `reserve`, the instance's [default reserve](config.md#instance-reserves),
    and `usageLeft`, `usageResetsAt` and `usageResetsAtLocal` as `wf.pools()`
    reports them, each `null` when unknown. When the instance is ready, its
    reserve is above 0 and `usageLeft` is at or below it, `status` is
    `reserve` and `reason` says so, such as `inside its 10% reserve with 6%
    left`. This is a warning only: launches still go to that instance.
  - **Tokens.** `tokens` totals the input and output tokens of the runs that
    ended in the window, as `{input, output, runs}`. It also holds
    `byInstance`, and `byProvider`, which groups the totals by driver. Each
    member carries its own `tokens`, and `tokenSeries` splits the window
    into the same 24 buckets as `series`, each with `input` and `output` per
    instance. These
    fields are `null` while no token source reports counts, and T3 sends
    none over MCP today, so they stay `null` against a real T3. The
    watcher reads each run's counts once, within a day of the run ending,
    counts them on the instance that ran it, and keeps them for 400 days.
    [ADR 0012](https://github.com/OttoOps/inspan/blob/main/docs/adr/0012-token-counts-per-run.md)
    has the reasoning.

  `running` lists the active threads of every provider instance, counted the
  way `wf.pools()` and the pool picker count them, so queued and starting
  threads count too. It is `null`, with `runningError`, when T3 did not
  answer. The pick history keeps the latest 2000 picks, and a bad window
  throws.
- `wf.status()` returns the service's state as the board header shows it:
  `version`, `t3`, `tokenExpiresAt` (in the server's zone) and
  `tokenExpiresIso`, `watcher`, `openLinks`, `update` and
  `skills`, the check of the installed Inspan workflow skills and setup steps
  described in [Install the skills with Inspan](getting-started.md#install-the-skills-with-inspan).
  It needs no caller and reads the skills fresh.
- `wf.slot(name, { repo?, instance?, skills?, files?, profile?, avoidFamilies?, avoidDrivers? })` returns one
  [slot](getting-started.md#slots), `review`, `passes`, `delivery`, `models` or
  `credentials`, resolved for the caller's T3 instance and project: its
  `source` layer, each skill with `how` to run it (`Skill tool`, or
  `inline: read <path> and apply it`, or why it is skipped), a one-line `line`,
  and `warnings`. For `delivery`, `files` filters steps with `paths` globs
  against changed repo-relative paths and returns unmatched steps in `skipped`.
  For an Antigravity thread, which has no Skill tool, every
  skill found on disk is `inline`. For `models`, each role, `ticket`,
  `worker` and `reviewer`, carries a `modelSelection` for
  `t3_thread_launch`, or the pool to pass to `wf.pick`. `repo` overrides the
  project's workspace root, for example with a worktree.
- `review`, `passes` and `models` resolve through a
  [work profile](config.md#work-profiles): the `profile` argument (an
  unknown name throws, listing the profiles), else the profile on the
  caller's link, else on its parent's link, else the first route whose
  `paths` globs match one of `files`, else none. The result's `profile` is
  `{ name, source }`, with `source` one of `argument`, `link`, `parent` or
  `route` (adding `matchedPaths`), or `null`. `files` works on `delivery`,
  `review`, `passes` and `models`, and `profile` on `review`, `passes` and
  `models`; elsewhere either throws.
- `wf.slot("review")` also returns `args`, the review skill's own
  arguments (`null` when unset), and `model`, the `models.reviewer` slot
  with its `modelSelection`, or `null` when unset so the review skill uses
  its own default. When that is a pool with a member unlike the caller,
  its `modelSelection` adds the caller's `avoidFamily` and `avoidDriver`
  to pass to `wf.pick`, as a pool in a list does. When every member is
  like the caller, `model.warning` says so, and a mixed pool with a
  runnable member of another driver than the caller's gets
  `{ pool, avoidDriver, pick }`, with the caller's driver to pass to
  `wf.pick`. A call that names an `instance` gets neither hint for a lone
  pool, from `review` or `models`, unless it passes `avoidFamilies` or
  `avoidDrivers`, and warns when that unhinted pool can pick a member
  like the caller. When `model` is a pool that `wf.pick` could
  not pick from (it is not configured, or no member can run), the
  selection is `null` with a `problem` saying why. The reviewer runs on
  the same T3 provider instances as any other thread; see
  [Review threads](github-app.md#review-threads).
- When `models.reviewer` is a list, `model` also carries `chain` (each
  entry's `spec` with its `problem` or `note`), `chosen` (the index taken,
  or `null` when none can run), `skipped` (`{ index, spec, reason }` for
  each entry passed over), `reason`, and `caller` (`{ from, family,
  driver }`, the caller thread's model family and driver, or
  `models.worker`'s when the call has no caller). `spec`, `problem` and
  `modelSelection` are the chosen entry's, and `modelSelection` is `null`
  when no entry can run. A pool entry with no member that can run (as
  `wf.pick` judges it) is skipped. A chosen pool's `modelSelection` adds
  `avoidFamily` and `avoidDriver`, the caller's. When every entry that can
  run shares the caller's family, `model.warning` says so and `warnings`
  repeats it. A lone reviewer, not a list, whose family (or, where no
  family shows, driver) is the caller's is still taken, and `model.warning`
  says the review is not independent. A lone model told apart only by
  driver adds `avoidDriver`, so it binds off the caller's driver.
- `wf.slot("review")` and `wf.slot("models")` take `avoidFamilies` and
  `avoidDrivers`, a set of model families and drivers that replaces the
  caller's own family and driver, for a review of work other threads built,
  such as `avoidFamilies: ["claude", "gpt"]` for work built on both. Each
  replaces only its own half: `avoidFamilies` alone keeps the caller's
  driver. The reviewer is judged against the whole set, `caller` reads
  `{ from: "the avoid set", family, families, driver, drivers }` (`family`
  and `driver` are `null` when the set holds more than one, which
  `families` and `drivers` then list), and a pool's `modelSelection`, a
  lone pool's included, carries the set to pass to `wf.pick`: `avoidFamily`
  and `avoidDriver` for one value, `avoidFamilies` and `avoidDrivers` for
  more. A lone pool whose every member that can run is like the set is
  still taken, without the set, and warns. With a set, a list entry whose
  family and driver cannot be told apart from it (a model, or a pool with
  no member known to be unlike it) is skipped for one known to be unlike
  it, and taken with a warning only when none can run; a lone model or
  pool like that is taken with a warning. A
  lone reviewer reports `caller` too. With no reviewer model set,
  `warnings` says the review skill's own default goes unchecked against
  the set. An explicit empty set avoids nothing, with no fall back to
  `models.worker`. Any other slot throws on either.
  `wf.slot("models")` and `wf.slots` choose the `reviewer` the same way.
- When `models.ticket` or `models.worker` is a list, `wf.slot("models")`
  and `wf.slots` return that role with the same `chain`, `chosen`,
  `skipped` and `reason`, choosing the first entry that can run with no
  family comparison, so `caller` is `null` and there is no `warning`.
  `spec` is the chosen entry's, and `wf.slot("models")` adds its
  `modelSelection`: a pool entry's is its `{ pool, pick }` hint. When none
  can run, `spec` and `modelSelection` are `null` and `problem` names each
  entry's reason.
  `wf.slots` also repeats each work profile's reviewer warning in `warnings`,
  as `profile <name>: model reviewer: <warning>`.
- `wf.slot("role", { role, repo?, instance?, files?, profile? })` resolves
  one role from the [role catalog](config.md#role-catalog) in the
  repository's `.inspan.json`, named ignoring case. An unknown name throws,
  listing the declared roles, and `role` on any other slot throws. The
  result has the shape of one role in `wf.slot("models")`: `source`,
  `spec`, `problem` or `note`, `chain` and `modelSelection`. It also has
  the declared `role`, `description`, `side`, `tier`, which is `null` when unset,
  `needs`, `seats`, `minFamilies` and `catalog`, the file that declares it.
  A role resolves through your binding in `workflow.json`, then its tier
  through your `tiers`, then Inspan's built-in tier defaults, then its
  side's model, as [role bindings and tiers](config.md#role-bindings-and-tiers)
  describes. `source` and `via` name the step that applied: `role binding`
  with `roles.<role>`, `user tier` or `built-in tier` with `tiers.<tier>`,
  or the side's own `source` with `models.worker` or `models.reviewer`.
  `binding` is your binding, or `null`, and `info` says why a role fell
  through to its side, or is empty. A bound list resolves to its first
  entry that can run, with `chain`, `chosen` and `skipped` as in
  `wf.slot("models")`. `profile` and `files` pick the work profile as they
  do for `models`; it changes only the side fallback.
  A role with `needs`, bound or not, skips each list entry that lacks one, with
  `lacks` on the entry, and a pool's `modelSelection` carries `needs` for
  `wf.pick`. When nothing it resolves to has them, the role has a
  `problem`, a `needsProblem` that names what is missing, `lacks` when a
  single model or pool lacks them, and a `null` `modelSelection`; see
  [Role needs](config.md#role-needs).
- `wf.renewal({ output, repo? })` matches a failed command's output against
  the `credentials` patterns and returns `{ match, skill, how, skipped }`, or
  `null` when none matches.
- `wf.skill({ name, repo?, skills? })` looks up any skill by name,
  configured in a slot or not, through the same search the slots use: the
  session-listed `skills` you pass, then `~/.claude/skills`,
  `~/.agents/skills`, the project's `.claude/skills`, `~/.codex/skills`, the
  Gemini config skills, the Claude plugins its settings enable and the Codex
  plugin cache, reading a bounded prefix of each `SKILL.md` and leaving out
  any whose prefix cannot be read. It returns
  `{ ref, status, name, path, where, invoke, how, others?, warnings }`, the
  shape of a slot's skill entry. `status` is `ok`, `ambiguous` (the first
  match, with `others`) or `missing` (with `others` naming same-named skills
  under another plugin), and a `plugin:skill` name matches only that plugin.
  `invoke` is `inline`, with a readable `path`, when the caller's harness has
  no Skill tool (Antigravity), so a leaf worker there can read a repo-local
  domain skill as `how` says. A session-listed skill with no `SKILL.md` on
  disk has a `null` path and stays `skill`, so for such a caller its `how` is
  a skip. It throws, to retry, when T3 cannot say which provider instance
  and driver the caller's thread runs on, and records no config folder
  then; a call with no caller thread resolves as a Skill-tool harness. `repo` overrides the project's workspace root, as with
  `wf.slot`.
- `wf.slots({ repo?, instance?, skills?, files?, profile? })` returns every
  slot at once, as `inspan slots --json` prints it, with the caller `context`
  and `warnings`. `profile`, or a route matching `files`, overlays a work
  profile as `wf.slot` does, and `profile` names the one that applied.
  `profiles` lists every configured profile with its `source`, the slots it
  `sets`, a `summary`, and the `review`, `passes` and `models` it resolves
  to; `routes` lists the routes in match order, `.inspan.json` first.
  `roles` lists every declared role in the catalog's order, in a compact
  form: the declared fields, `via`, `binding`, `source` and `spec`, a
  `problem` that points to the side's model slot when that slot cannot run,
  or a bound role's own `problem`, and any `note` or `warning`, each cut to
  200 characters. A bound list also keeps `chosen` and a `chain` of each
  entry's `spec` and any `problem`. A role whose needs nothing meets lists
  its `needsProblem` as both `problem` and `needsProblem`, filtered as
  `wf.slot("role")` filters it. A role that resolves through its side also
  lists `profileProblems`, one `{ profile, problem }` for each work profile
  whose models cannot meet the role's needs, each `problem` cut to 200
  characters. `wf.slot("role")` returns
  one role in full, with `chain` and `modelSelection`.
- `wf.waiting.add`, `wf.waiting.resolve` and `wf.waiting.list` keep an overseer
  thread's waiting list.
- `wf.flow()` returns the [flow](config.md#flow)'s ready queue, the flow
  tickets running, and the free slots. `wf.flow.next()` runs one pick by hand.
  `wf.flow.preview`, `wf.flow.start`, `wf.flow.runs`, `wf.flow.pause`,
  `wf.flow.resume`, `wf.flow.cancel`, `wf.flow.retry` and `wf.flow.drop` run a
  whole lane or an epic's
  sub-issues in dependency order. See [wf.flow](#wfflow) and
  [Flow runs](#flow-runs).
- `wf.flow.discover({ epic, retry? })` lets a Jira map's own board ticket read
  the map through its approved Jira connector before the first run. See
  [Discovering a Jira map](#discovering-a-jira-map).
- `wf.pr({event, repo, pr, head, publishing?, checks?, body?})` is how a
  worker reports its pull request: `opened`, `updated` or `ready`. Under a
  board ticket the service checks the description, records the head, or
  opens the merge card itself, with no ticket turn. See [wf.pr](#wfpr).
- `wf.merge({repo, pr, head, method?})` merges a GitHub pull request or a
  GitLab merge request at the approved head commit. `repo` takes the same
  forms as `wf.pr`, `head` the full 40-character SHA the user approved, and
  `method` one of `merge`, `squash` or `rebase`. See [wf.merge](#wfmerge).
- `wf.theme.read()` and `wf.theme.propose({ theme, basedOn? })` let a thread
  read the board's color theme and propose a new one, which the user applies
  on the board. See [wf.theme](#wftheme).
- `wf.jira.answer({ request, ref, site, issue? | issues? | httpStatus? | error? })`
  answers a Jira read or search request the service sent this thread, because
  it had no access of its own to the ticket's site. See
  [wf.jira.answer](#wfjiraanswer).

```js
async () => wf.send({ kind: "note", body: "tests green at d4db97c" })
```

The service stores a note without waking anyone, and the note reaches the
parent as a digest line on its next wake. Each message the service relayed
past the parent, and each answer it routed back, reaches it the same way, as a
"handled for you" line. The kinds in the config's `wake` list
wake the receiver. `wake: true` on a send forces a wake for any kind, notes
included, and `wake: false` suppresses one, except that `handoff` and `closed`
always wake a thread parent. A send to the board ignores `wake`, since the board
turns messages into cards and feed entries. A wake is one compact
`t3_thread_send` (mode `queue`) of the form
`[inspan <kind> from=<label> msg=<handle>]`, with the body capped at `bodyCap`.
`wf.show(handle)` returns the rest.

Wakes to a busy thread wait in an outbox and go out as one combined message
when it is idle, held at most `maxHoldMinutes` (30). When a thread rejoins
for another task (a new parent, role or issue, or a launch ID that differs
from its link's), the wakes still waiting for it are dropped, not sent. A
rejoin that carries on with the same task keeps them, even when it takes up
its parent's new launch for the same label and issue. A wake addressed to a
link that a thread move has since replaced is dropped the same way, and a
Discuss question whose wake is dropped comes off its card. A watcher task runs every
`watcherIntervalSecs` (60 s): it nudges idle children, reports stalls and
pending requests once, escalates after repeated misses, closes links whose
thread was deleted or archived, and marks [pool](config.md#limits) members
limited when one of their threads stops on a usage limit.

A thread whose last run stopped on a usage limit, or whose instance is
limited, gets no nudge and no escalation until the reset passes, and those
runs do not count toward `miss`. Its pool's
[move card](config.md#moving-a-limited-thread), when the pool offers one, is
the signal instead. Each pass marks limited members before it checks links,
so a thread that sits idle on a member that has just hit its limit is left
alone too. Once the reset passes, a thread whose last run stopped on the
limit gets one nudge saying its limit has reset, which does not count toward
`miss` either. A thread that sat idle on a limited instance picks up where it
left off: if it had already used its nudges, it escalates. The watcher also
holds a child's escalation, and any queued nudge, while the thread it goes to
is limited, and delivers it after the reset. A launched thread that has not
joined yet gets its join nudge only once its instance's limit has reset. A link whose open board card is
[snoozed](board.md#snoozing-a-card) gets no nudge, escalation or report
until the card wakes, and a nudge or escalation already queued for it waits. An escalation after nudged runs
that each failed says how many runs failed in a row, in place of how long
the thread sat idle.

An escalation retires once its child recovers. When the child sends
anything up or opens or clears a gate, or the watcher sees it start a new
run that did not end `failed`, `interrupted` or `cancelled`, its nudge count
restarts. A ticket's open `escalate` card then resolves with "the ticket
reported again" or "the thread ran again". A worker's escalation still held
for its ticket is dropped, and so is one held when the worker joins again or
moves to another instance. One the ticket already received is followed by a
note in its digest that the worker ran again. Each pass also resolves any
open `escalate` card whose ticket is no longer escalated.

The watcher also checks each launched thread that has not joined yet:
- **Deleted, archived or settled thread:** it drops the launch on the next
  pass.
- **Run ended `failed`, `cancelled`, `interrupted` or `rolled_back`:** it
  drops the launch 5 minutes after the run ended. A board ticket gets a report
  card and a worker's parent gets a report.
- **Run stopped `idle` or `completed`:** after 5 minutes it sends the thread
  one nudge with its join call.
- **Parent link closed, or root parent thread deleted or archived:** it drops
  the worker's launch. A parent that closed its link and called
  `wf.init({root: true})` keeps the launches it opened or adopted after the
  close, until its thread is deleted or archived.

A dropped launch frees its [ticket cap](config.md#the-ticket-cap) slot, so its
issue can launch again, and its never-joined card closes. A launch that is
still running gets the never-joined report once it has waited `down` minutes.

To clear a board launch by hand, use the board's
[pending routes](board.md#http-routes) or `inspan doctor --repair`. Dropping
a launch frees its slot and closes its never-joined card. It also gives back
the pool pick of a launch that never got a thread. Retrying a launch launches
its issue again. The stuck launch stays on the board until the new launch takes
its label, and the two swap in one write, so a retry that stops before then,
a crash or restart included, leaves the stuck launch and its Retry in place.
While it waits, the stuck launch holds its ticket slot for every other launch
but neither blocks nor counts twice against its own retry, and the watcher
does not resend it. Once the swap is written, the new launch is like any
other: a crash before its launch request is saved drops it on restart, and
after that the watcher sends the saved request again.

Each launch on the pending list, from the board or from `wf.openChild`, has a
`launchId`, and the `wf.join` call in its brief carries it. When the thread
has no link to that parent yet, the join fails if no pending launch has that
`launchId` any more, or if the row under its parent and label has a different
one. A join with no `launchId`, from a brief sent before Inspan gave launches
ids, fails when that row names a different thread. It also fails on a board
launch that has no thread yet, unless that launch is itself from before the
upgrade. A thread whose launch was dropped can't join late, and can't take
over the launch that replaced it.

```js
async () => {
  const p = await wf.pick({ pool: "opus" });
  const r = await t3.thread_launch({ projectId, title, message, modelSelection: p.modelSelection });
  return wf.picked({ pick: p.pick, thread: r.threadId });
}
```

### wf.split

`wf.split({ prs, settings, approval, repo? })` resolves a ticket's PR split
for its approval gate and stores it as a plan. Every model and setting comes
from the workflow data, the same that `wf.slot` resolves, and no pool
member is picked.

- `prs` lists 1 to 20 PRs in merge order, each `{ title, branch, scope,
  acceptance, subIssue?, dependsOn?, profile?, files?, passes? }`. `profile`
  names the PR's [work profile](config.md#work-profiles), else the ticket's
  link profile or a route that `files` matches applies. An unknown profile
  is dropped: the PR takes the ticket's link profile, a route that `files`
  matches, or the base slots, as if it named none, and a warning names which
  it took. `profiles` returns that same profile, so the launch resolves as
  the plan did. `files` also filters the
  delivery stages. `passes` is the PR's own `Passes:` line.
- `settings` takes `tracker`, `mergeMethod`, `checks` and `commits`, and
  optionally `prFormat`, `identity` and `inProgressLabel`. Each is a string,
  or `{ value, inferred: true }` for one the ticket inferred.
- `approval` lists what approval writes or starts. The plan adds the first
  launch, `starts PR 1 of N: <title>`.

It returns `{ id, markdown, profiles }`. Pass `id` as `plan` on the
approval gate's `wf.send`, show `markdown` in the thread, and launch PR n
with `profiles[n - 1]`, its resolved work profile or `null`. A plan whose
result would pass 16,000 bytes of JSON fails: shorten the scopes and
acceptance checks. The stored plan, read at `GET /api/plans/<id>`, holds:

- `prs`, numbered in merge order, each with its planned `worker` and
  `reviewer`, `review` skill, `passes`, publishing passes, and `differs`,
  which names what is not the same for every PR.
- `lead`, the ticket's own running model, effort and instance, read from T3.
  Its `source` is what the board launched it with (`board setting`, a repo
  or user setting, or the one-off request), recorded under the launch's id
  so a launch the board recovers keeps it, or says that inspan has no
  launch record for the ticket. When the ticket's model is a list, `detail`
  names the entries the launch skipped and why. `fallback` names a
  difference between that launch and what the thread runs now.
- `worker` and `reviewer`, set when every PR shares them, else `null`.
- Each model's `state` (`running`, `planned`, `deferred`, `unavailable` or
  `none`), `model`, `effort`, `instance`, exact `pool`, and `source`: what
  selected it, such as `one-off request (this launch only)`,
  `profile docs (named for this PR)`, `repo setting (.inspan.json)`,
  `user setting` or `default`. `fallback` says why a choice was not
  applied, `warning` flags a reviewer that may share the worker's model
  family, and `detail` says who picks a deferred choice and when: the
  review skill's own default, or a reviewer list that waits for the
  worker's model family.
- `settings`, labeled lines in a fixed order: Tracker, Merge method,
  Delivery and gates, Checks, Passes, Review, Commits, then PR format,
  Identity and In-progress label when given. `how` is `explicit`,
  `inferred`, `default`, or the workflow config layer it came from. Passes
  and Review come from each PR's work profile and say `differs by PR` when
  the PRs do not share them. Delivery and gates names each stage's scope,
  gate and watch, a stage skill that is not installed, and for a stage with
  a `paths` filter, the PRs whose `files` match it.
- A worker with no model set is planned on the ticket's own configured
  model and instance, which the ticket passes at launch, and the plan says
  so. So is a worker whose
  model inspan cannot match to one T3 offers, such as when T3's
  capabilities cannot be read; its `fallback` says why. The reviewer is
  resolved as the worker will resolve it: against the worker's model family
  and instance. When the worker's instance is not known before launch, as
  in a pool, the reviewer's account is left to the review, unless the
  reviewer names its own: a `provider` that is an instance ID, or a driver
  with one account that offers the model. When a mixed
  pool hides the worker's model family, the reviewer's `detail` says the
  worker resolves its review again on the account inspan picks. Publishing
  passes resolve on the worker's account too, and a skill not installed on
  the ticket's account is named as such when the worker's account is not
  known yet. The default review skill missing from the ticket's account
  is deferred to that worker the same way, also under a work profile that
  sets only review arguments. A reviewer whose model inspan
  cannot match to one T3 offers is `unavailable`, with the reason. With no
  reviewer model and `review-loop` as the review skill, review arguments
  that name `model=` (and `provider=`, `effort=`) plan the reviewer from
  them, with `review arguments (...)` as
  its source, and a `provider=` there keeps its account for a pooled
  worker. As in the review skill, `focus=` takes the rest of its line, and
  `provider=` with no `model=` is `unavailable` as a config error. Other
  arguments, and any arguments of another review skill, are named on the
  deferred default.
- The running lead names the instance its current run ran on when T3
  reports one other than the thread's configured instance, and its
  `fallback` names both.
- `approval`, `warnings`, and `launches`. `warnings` names each config file the slots ignored (`config problem (ignored): ...`), so a fallback it caused is not read as a clean default, and each work profile that was dropped, with the profile or base slots the PR took in its place.

Launch PR n's worker with `wf.openChild({ ..., part: "n/N", plan: id })`.
`plan` ties the launch to PR n of that plan, so a later plan, or another
PR of this one, cannot claim it. It also records the worker list's choice
and skipped entries from this thread's last `wf.slot("models")` lookup for
PR n's profile (with none, it resolves them then, with the plan's `repo`),
and the run `t3_thread_launch` returns when the launch runs inside
`execute`, even when the worker joins first. `wf.openChild` fails for a plan of
another ticket, a role other than `worker`, or a `part` that is not
`n/N` for that plan.

`wf.split.launched({ plan, pr, thread, pick? })` checks a launched worker
against the plan. It reads the thread's model, effort, instance and branch
from T3, the model and instance of its launch run (the run
`t3_thread_launch` returned; for a launch with none recorded, the thread's
`activeRunId`, else `latestRunId`), and the pool pick (`pick`, else the one recorded for the thread)
with its reason and every member it skipped, such as one held at its
reserve. It stores the launch on the plan, where the board shows it under
its PR, and returns `{ differences, asPlanned, verified, line }`. `differences` names
each way the launch differs from the plan or from its pick (instance,
model, effort, branch, and a launch run that executed another model or
ran on another instance than the thread is configured for), and an effort
or instance the plan or pick sets but T3 did not report. The pick's effort
is the one recorded when inspan picked it, provider default included, so
a thread that sets an effort on a provider-default pick differs.
`verified` is false until T3 reports the model the launch run executed,
or when that run is no longer among the thread's five most recent,
and a note then marks the reading unverified; once it is verified, a note
says the effort is the configured one, as T3 reports no run's effort.
Notes also repeat the planned worker's `fallback`, and name the worker
list's choice and skipped entries recorded at launch when it differs from
the plan's. A date-stamped snapshot of the planned model (`-YYYYMMDD` or
`-YYYY-MM-DD`, a real calendar date) counts as the same model. `line` is a one-line report for
the thread and the board.
Both name accounts and instances: keep them out of issue and PR comments.

It fails, and stores nothing, for a plan of another ticket, a PR number
outside the plan, a thread this ticket did not launch, a thread not opened
with this `plan` for this PR, a pick not bound to the thread (report it
with `wf.picked` first), and a thread T3 reports no model for yet. A
thread is known once `t3_thread_launch` with its brief runs inside
`execute`, or once it joins. A second report for the same PR and thread
replaces the first. It keeps the time of the first identical reading, and
the first reading as a note when a later one differs.

The board serves the plan at `GET /api/plans/<id>`, redacted as its
state is. `GET /api/msg/<handle>` adds `planText`, the plan text appended to
that message, only for a gate sent with `plan` to a thread parent. The
board's answer to a card that shows a plan names it, as in `(its card shows
**Split plan p3**)`.

### wf.pr

A worker calls `wf.pr` for each step of its pull request. `repo` is
`owner/name` for GitHub, `<host>/<group>[/<subgroup>...]/<project>` for a
GitLab merge request on a host listed under [`forges`](config.md#forges), or
the merge request's URL, in which case `pr` can be left out. `pr` is the
pull request number or the merge request's `iid`, and `head` the head commit
SHA, 7 to 40 characters. When the worker's ticket is on the board and the link's
[`relay`](config.md#workflow-layer) is on, the service handles the event
itself. Each step lands in the ticket's digest as a "handled for you" line.

| `event` | What the service does | `status` |
|---|---|---|
| `opened`, with `publishing` | Checks that the Publishing line names the format and each pass, and that the description on the forge has every heading, element and `Refs #<n>` line the format sets. On a GitHub repository routed through [`githubApp`](config.md#github-app), first verifies that the PR's forge author is the configured App bot and refuses mismatches before recording the PR or moving the issue to In review. An `opened` that inspan checks itself and that repeats an earlier one from the same worker word for word, since it joined its ticket, checks again but records no second event. An `opened` that inspan hands to the ticket, with no CI, no PR format, or a failed read and no earlier `open` answer, goes as a new event each time, as before. If that repeat follows an `open` answer and inspan cannot read the pull request, the App routing/slug, or the passes slot, the earlier check stands: it answers `open` with the earlier handle and does not go to the ticket | `open`, `rewrite` with the rewrite request in `message` and the gaps in `missing`, or `refused` with `reason`, `expectedAuthor` and `actualAuthor` on an App-bot author mismatch |
| `updated` | Records the new head and drops any merge card for an older head | `recorded`, with the `dropped` card ids |
| `ready` | Reads the PR on its forge, verifies the PR author against the configured App bot on routed GitHub repositories, resolves the [delivery slot](config.md#workflow-layer) for its changed files, and opens the ticket's merge card with the answers the slot calls for | `gated` with the `card` and its `options` |
| `ready`, a check that counts still running | Marks the PR; PR reconcile opens the card once every check that counts finishes | `waiting` |
| `ready`, a check that counts failed | Nothing on the board; a failure reconcile finds later comes back as a reply | `failing` with the `checks` |
| `ready`, draft, moved head, merge conflict, unresolved review threads the base requires resolved, or an App-bot author mismatch (or unverified App check) | Nothing | `refused` with a `reason` (plus `expectedAuthor` and `actualAuthor` on a mismatch) |

A check counts when the PR's base branch requires it, through a ruleset or
branch protection. When the base requires no checks, every check on the head
counts, CodeRabbit's included. A check that does not count, such as a
`mutants` job, holds nothing. The merge card names it while it runs or after
it fails, and the `gated` result lists it in `advisory`. GitHub's
`isRequired` field tells the two apart in the same query that reads the
checks. GitLab merge requests judge every status on their pipeline, as before.
[ADR 0031](https://github.com/OttoOps/inspan/blob/main/docs/adr/0031-gate-merges-on-required-checks.md)
has the reasoning.

The format comes from the ticket's `wf.openChild({..., pr})`. `format: "pr"`
requires the `pr` skill's Summary, Evidence and Merge Danger sections with
their elements, and `sections` maps more headings to the text each must
hold. A PR whose merge state is `BLOCKED` or `BEHIND` with every check that
counts passed still gets its card, and the card names the block. For each reviewer whose
latest review requests changes, it names the reviewer and the commit that
review is on, as the current head or an earlier head.

On GitHub, `ready` also reads the PR's review threads and its base branch's
rules. When the base requires every review thread resolved, through a
ruleset's `required_review_thread_resolution` or branch protection's
conversation resolution, and a thread is still open, `ready` is refused.
Its `reason` names each open thread, up to 10, by path, line, author and
URL, and tells the worker to resolve the bot threads its fixes answered and
to name the threads a person opened to the user. A refusal that PR reconcile
reaches after a `waiting` ready comes to the worker as a reply. A ready the
worker sends again at the waiting head that is refused ends the wait too, so
reconcile does not retry it. Open threads
on a base that does not require them resolved hold nothing. When the read
cannot tell, because the base has more than 20 rules and none of the first
20 requires resolution, the PR has more than 100 threads and none of the
first 100 is open, or GitHub refused the threads read, `ready` goes on as if
no thread held it: the card still names a `BLOCKED` merge state. GitLab
merge requests skip this check.

For a GitLab merge request, the service reads the merge request, its changed
files and its pipelines over REST with `glab api`. It judges the checks on
the newest pipeline at the head whose ref is not a merge train's. A merge
request with no such pipeline goes to the ticket. A `Refs #<n>` line in its
description names issue `<n>` of the merge request's own project. Past 100
changed files, the event goes to the ticket, as it does on GitHub. It also
goes to the ticket when the diff list holds fewer files than the merge
request's `changes_count`, or when the head moves while the service reads it. An
answer to its merge card merges it through [wf.merge](#wfmerge), as on GitHub.

On a GitHub repository routed through [`githubApp`](config.md#github-app),
`opened` and `ready` (including reconcile rechecks and fallback routes such
as `gate: "never"`, `no_ci`, `mergeOnly`, follow-up PRs, and `relay: false`)
verify that the PR's forge author is the configured App's bot (`Bot` whose
login matches the App's slug, case-insensitively). When the author does not
match - for example, a personal account because T3's `pull_request_create`
bypassed Inspan's `gh` shim - `wf.pr` returns `status: "refused"` with
`expectedAuthor`, `actualAuthor`, `reason` and `detail`, telling the worker
and operator to close and reopen the PR via App-routed `gh pr create` or
review and merge it manually. A refused `opened` does not record the
misattributed PR on the worker link or move the issue to In review, and a
refusal on `opened` or `ready` also releases any matching primary PR slot
(preserving recorded follow-up PRs), retires open merge gate and retry
report cards and pending merge approvals for that PR, clears that PR's
worker merge gate without disturbing another PR's gate, refuses later
`updated` reports for that refused PR until authorship passes, and
remembers the refused worker PR provenance so a reopened replacement PR is
tracked as the worker's primary PR rather than a follow-up and stale
approvals or standalone `wf.merge` retries cannot land the refused PR. A
refused `ready` opens no merge card and does not hand off to the ticket's
`gate: "never"` autonomous merge path. `wf.merge` and reconcile's merge
advancement also recheck authorship (verifying the approved PR node ID and
head) and revalidate approval and App policy for tracked worker PRs and
board merge answers before submitting a merge or recording a queue wait.
When `githubApp` is configured and Inspan cannot verify routing, read the
App's slug, or read the PR's author on a routed repository, `opened` stays
provisional (recording worker provenance without claiming the primary PR
slot) and falls back to `ticket` (unless an earlier identical `opened` was
already checked), while `ready` fails closed with `status: "refused"`.
If the worker or ticket link binding changes while an App or forge read is
in flight, `wf.pr` returns `status: "superseded"` before writing state,
notifying the new ticket, or moving issue status; the worker should stop
acting on the stale report and follow its current assignment. Repositories
without `githubApp`, GitHub repositories outside the App's installation,
GitLab merge requests, and unlinked loose PR reports keep their existing
behavior.
See [Pull request authorship](github-app.md#pull-request-authorship).

Where the service cannot decide, it sends the ticket the message a worker
sent before `wf.pr`, with a line saying why, and returns `status: "ticket"`
and `why`. That covers a ticket under an overseer thread, `relay` off, a
worker's second PR, a `mergeOnly` brief, `checks: "none"`, no stored format, a
delivery slot without a builtin `merge` stage, a builtin `merge` stage with
`gate: "never"` (which hands ready PRs to the ticket to run `inspan-merger`
checks before merging;
[ADR 0062](https://github.com/OttoOps/inspan/blob/main/docs/adr/0062-autonomous-merge-through-inspan-merger.md)),
and a PR it cannot read or verify.
[ADR 0015](https://github.com/OttoOps/inspan/blob/main/docs/adr/0015-structured-pr-events-from-the-worker.md)
lists every earlier case.

```js
async () => wf.pr({ event: "ready", repo: "acme/widgets", pr: 7, head: "d4db97c" })
```

A thread with no inspan link, which reported an issue with
[`wf.issue`](#wf), can report a pull request it opens for that issue
with `opened` or `updated`, and needs no `publishing`. The service records it
against a reported issue: the one `issue` names, else the one it was
recorded against while you have not dismissed it, else the thread's newest
open report in the pull request's repository, else its newest open report.
Once the board's next reconcile reads it open, the board shows it in PRs in
progress with its readiness, or at once and with no readiness when
`reconcileIdleMinutes` is `0`. The call returns `status: "loose"` with the
`pr` URL, the `issue` and [`watchGuidance`](#confirm-the-pr-watch).
A new head hides the old head's readiness until a
reconcile reads that head on the forge, or 30 minutes after the report, when
the forge's head wins. A pull request another thread's report or T3 link put
on the board is refused until it merges or closes; one the board found from
GitHub's closing references moves to the thread that reports it. It opens no card and merges nothing; `ready`
from such a thread is refused, and so is `issue` from a thread with a link.
An issue you launched as a ticket still counts as reported. A new pull
request past 10 on the board for that thread, or 200 in all, is refused.
A thread with no link and no reported issue gets an error telling it to tell
the user about the pull request directly.

#### Confirm the PR watch

`wf.pr` returns instructions in `watchGuidance` unless it refuses the
report or a newer report or assignment supersedes it. To report someone
else's PR, give the requester its URL directly. Don't link or watch it
or call `wf.pr`. A loose report reserves the board entry for your thread
and can block the owner's updates.
If you open a PR to fix an issue or take it over, you own it until it
merges, closes or you explicitly hand it off. This applies to workers and
to threads reporting a loose PR.

T3 can link a PR with `watching: false`. Reading its checks or reporting
the head to Inspan won't start a watch. The board can show a conflict
without waking the thread that needs to fix it.

1. On open and resume, check this thread's `list_thread_pull_requests` for
   the exact URL, following `nextCursor`. Use the list for the watch flag.
   Even with a live watch, read the current PR. Discard T3's response
   if the URL differs, data is incomplete or `conversation.nextCursor`
   isn't `null`. A deletion can shift comments between pages.
   In those cases, on resume and after a push, read the forge by exact
   URL without caching. Paginate checks, comments, reviews, threads and replies.
   Handle failed checks, comments, reviews and conflicts you missed.
2. For a conflict, verify the remote, branch and clean worktree at the
   full PR head. Save that SHA, fetch and rebase onto the current base,
   resolve conflicts and rerun the repo's checks. Once they pass, push
   with `--force-with-lease=refs/heads/<branch>:<old sha>`. Stop on a
   mismatch or rejected lease and reconcile the other changes.
3. Report the current forge head with `wf.pr` using `opened` for the first
   report and `updated` after each subsequent push. Without an inspan
   link, pass the same reported issue URL as `issue` on both calls so
   a newer issue can't take its place. Linked workers omit `issue`.
   Keep all review and merge gates. Approval for an earlier head doesn't
   cover the new one.
4. A live watch persists across pushes. If the PR is open and unwatched,
   queue one turn in this thread with `t3_thread_send` in `queue` mode.
   Call `watch_pull_request` last with its URL and `until: "merged"`.
   Confirm `watching: true` for that PR and end the turn. In the queued
   turn repeat step 1 once with fresh forge data. Never requeue from it.
   T3 confirms registration before its first snapshot can be verified.
   A conflict in that snapshot can go without a wake. Tell the requester
   or orchestrator and arrange independent conflict checks until the
   first watch wake or closure. Recheck before readiness and merge.
5. If either call is unavailable, refused or unconfirmed, report which
   step failed, the URL, head and reason to the user or orchestrator now.
   Arrange a manual check and resume at step 1 to restore a missing watch.

### wf.reviewDuplicates

```js
async () => wf.reviewDuplicates({
  repo: "acme/widgets",
  pr: 81,
  findings: [
    { id: "S1", reviewer: "r1", round: 1, severity: "blocker", evidence: "reproduced",
      path: "src/github_host.rs", line: 204, blob: "<git hash-object --no-filters src/github_host.rs>",
      claim: "The thread read stops after 100 threads.", trigger: "A PR with over 100 threads.",
      ref: "<link to the finding>" },
    // ...every finding from every reviewer and round
  ],
})
```

Suggests pairs of review findings that may report one failure, across
reviewers and rounds, for the caller to confirm. It is off unless
[`typesafe.enabled`](config.md#typesafe) is on, `typesafe.reviewDuplicates`
lists `repo`, and the calling thread's T3 project is that GitHub repository
(a thread named in `execute`'s `thread` argument doesn't count);
otherwise it returns `{ status: "off", reason }` and sends nothing. Pass `pr`,
or `branch` before the pull request opens. A finding is compared only when it
has a repository-relative `path`, a `line` and a `blob`, the content revision
of the file the reviewer read (`git hash-object --no-filters <path>`); one without them is
counted in `unlocated`. At most 500 findings; ids are unique within a
reviewer and round. `id`, `reviewer`, `severity`, `evidence` and `blob` hold
at most 128 bytes written as JSON strings, `path` 512 and `ref` 1,024, so a
single suggestion always fits a page. `timeoutMs` shortens the call's deadline, which is
otherwise `typesafe.timeoutSecs` and the run's own `timeout_ms`.

It returns `{ status, reason?, findings, unlocated, shortlisted, capped, asked, cached, distinct, suggestionsTotal, heldTotal, suggestions, held, next, note }`:

- `status` is `ok`, `partial` or `unavailable` (nothing answered), with
  `reason` the [error code](config.md#typesafe) or why. `partial` means some
  pairs were answered and then TypeSafe failed, the 12-pair cap was reached
  (call again without `offset` and `cursor` for the rest), a pair whose earlier request
  may have reached TypeSafe without an answer waits 10 minutes before it is
  sent again, or more than 512 pairs were shortlisted: `capped` counts the
  rest, which are never compared.
- The pairs come in pages of up to 30, and of about 12,000 bytes, suggestions
  first, then held pairs. `next` is the `offset` to pass for the next page,
  or `null`, and `cursor` names the list. A call with `offset`, even 0, asks
  nothing new and must pass the first page's `cursor`; a call without
`offset` ignores `cursor`. Whether to call again for more is the first
page's `status` and `reason`; cached answers show even after TypeSafe
fails partway. If the list has
  changed since, because another call answered more pairs, it returns no
  pairs and a `reason` to read again from the first page.
- `suggestions` lists each likely pair as `ids` (`reviewer:round:id`), `same`
  (the noul answer), both `findings` as passed with their severity, evidence,
  line, blob and `ref` but without their text, and `disagreements`, one line
  for each of severity, evidence, line, reviewer and round that differ.
- `held` lists each shortlisted pair that is neither suggested nor distinct,
  with `why`: `revision`, `clipped`, `insufficient`, `sensitive`,
  `conflicting`, `uncertain`, `unavailable` or `cap`. Only `conflicting`,
  `uncertain` and `unavailable` pairs reached TypeSafe or the cache. A
  contradiction holds a pair as `conflicting` whatever its `same` score.
- `distinct` counts pairs TypeSafe answered as different failures.

It never changes the findings: `findings` is the count passed, every finding
stays the caller's to report, and `note` says so. See
[Duplicate review findings](config.md#duplicate-review-findings) for what is
sent and when.

### wf.merge

`wf.merge` reads the pull request in one GraphQL query, then does one of these.
GitHub computes the merge state lazily, so while an open pull request reports
`UNKNOWN`, the query runs again, at most three times, one second apart.

| The pull request | What `wf.merge` does | Returns |
|---|---|---|
| Is at a head other than `head` | Nothing | `refused` |
| Is a draft or closed | Nothing | `refused` |
| Is already merged | Nothing | `merged` with its merge commit |
| Is already in the merge queue | Nothing | `queued` with its position and `approval` id |
| Has a merge queue and is mergeable | `enqueuePullRequest` with `expectedHeadOid = head` | `queued` with its position and `approval` id. The id is `null` when reconcile retired the wait while the enqueue was in flight |
| Has a merge queue and is not mergeable yet | Records it as waiting to be queued | `waiting` with its `mergeState` and `approval` id |
| Is `CLEAN` or `HAS_HOOKS` with a check that counts still running on its head | Records it as waiting | `waiting` with its `mergeState` and `approval` id |
| Has no merge queue and is mergeable | `mergePullRequest` with `method`, else the repo's default, and `expectedHeadOid = head` | `merged` with the commit |
| Has no merge queue, and is `BLOCKED`, `UNKNOWN`, or `UNSTABLE` with a check that counts still running | Records it as waiting to be merged | `waiting` with its `mergeState` and `approval` id |
| Has no merge queue and is `BEHIND`, `DIRTY` or otherwise not mergeable | Nothing | `refused` |
| Has a check that counts on its head that failed | Nothing | `refused`, naming the check |

Mergeable means a `mergeStateStatus` of `CLEAN` or `HAS_HOOKS` with no check
that counts running or failed on the head, or `UNSTABLE` when every check that counts and did not pass ended `CANCELLED`, `SKIPPED` or
`NEUTRAL`. Checks count as [`wf.pr`](#wfpr) says, and a check that does not
count shows up in the result's `advisory` while it runs or after it fails. GitHub's own merge button accepts any `UNSTABLE` pull request, but
`UNSTABLE` also covers a failed optional check, so `wf.merge` reads the
checks. A check that ended `FAILURE`, `ERROR`, `TIMED_OUT`, `ACTION_REQUIRED`,
`STALE` or any other outcome makes it refuse, and a check still running makes
the pull request not mergeable yet, so `wf.merge` records it as waiting.
[ADR 0016](https://github.com/OttoOps/inspan/blob/main/docs/adr/0016-merge-on-the-boards-answer.md)
moved that case from `refused` to `waiting` on a repo with no merge queue. [ADR 0003](https://github.com/OttoOps/inspan/blob/main/docs/adr/0003-unstable-merge-state.md)
has the reasoning. On GitHub repos with a merge queue, `wf.merge` submits
the pull request to the queue because turning on auto-merge for a mergeable
pull request would leave it out of the queue. Every result carries `status`, `repo`, `pr` and
`head`; `refused` adds a `reason`. When `gh` cannot reach GitHub at all, the
call throws.

A waiting record holds the repo, the pull request, the approved head, who
asked (`thread` and `label`), and the merge state it saw. A `queued` result
keeps the record too, marked as sent, so the board follows the pull request
until it merges or leaves the queue. The board's
[GitHub reconcile](board.md#github-reconcile) queues a waiting pull request
once GitHub shows it mergeable at the approved head, or merges it on a repo
with no merge queue, and opens a new merge gate if the head moves first. It
never merges over a review that requests changes: GitHub reports such a pull
request `BLOCKED`, and the record waits until the block clears or an admin
merges the pull request on GitHub. A merge, here or on GitHub, drops the record. A
repeat call replaces a previous `wf.merge` request. While the board holds
a merge answer, it refuses a separate `wf.merge` request for that pull request.

The service runs `gh api graphql` with the `gh` login of the user it runs as,
so `gh` must be on the service's `PATH` and signed in. `execute` code never
reaches `gh` or the network itself; see [Security](security.md#github).

```js
async () => wf.merge({ repo: "acme/widgets", pr: 81, head: "d4db97c0e1f2a3b4c5d6e7f8091a2b3c4d5e6f70" })
```

#### GitLab merge requests

`repo` takes `<host>/<group>[/<subgroup>...]/<project>` for a host listed
under [`forges`](config.md#forges), or the merge request's URL, in which case
`pr` can be left out. `wf.merge` reads the merge request over REST with
`glab api`, the same read `wf.pr` makes, plus the project's
`merge_trains_enabled` and, on a merge train project, the train car's
position from GraphQL. The table above holds with a merge train in place of
the merge queue:

- On a merge train project, a mergeable merge request joins the train with
  `POST /projects/:id/merge_trains/merge_requests/:iid`, with `sha = head`
  and `auto_merge: true`, and returns `queued`.
- Elsewhere it merges with `PUT /projects/:id/merge_requests/:iid/merge`,
  with `sha = head`, `should_remove_source_branch` and `auto_merge: true`,
  and returns `merged`.
- `method: "squash"` sends `squash: true`, and `merge` or `rebase` sends
  `squash: false`. GitLab takes no other method per merge, so the project's
  merge method applies. With no `method`, the merge request's own squash
  setting applies.

GitLab's HTTP answers map onto the same results:

| GitLab answers | Meaning | Returns |
|---|---|---|
| 405 | It cannot merge the merge request yet | `waiting` with a `reason` |
| 409 | `sha` is no longer the head | `refused` with "head moved" |
| 422 | The merge failed | `refused` with the reason |
| 401 or 403 | The `glab` login has no permission to merge | `refused` with the reason |
| 400 | The request was refused, as on an instance that requires the `sha` | `refused` with the reason |

GitLab can also take the merge over. It sets its own auto-merge when its
pipeline state lags the service's read, and it answers 202 when it schedules
the merge request to join the train once its pipeline passes. When
the service cannot confirm a train entry or a completed merge, it returns
`waiting` with `unconfirmed: true` and a reason. It watches for completion
without resubmitting or cancelling the schedule. Cancellation by merge
request number could undo a newer decision at a different head. Check
GitLab for a scheduled merge before approving another attempt.

When GitLab keeps answering 405, the service keeps the approval and
records the last error. GitLab gives no reason when a car leaves a train.

### The board's merge answer

When the user answers a merge card that [`wf.pr`](#wfpr) `ready` opened
with one of its buttons, such as `merge` or `merge and deploy`, the service
runs the merge itself, with no ticket turn:

1. It calls `wf.merge` for the ticket at the card's head, with the `method`
   from the worker's `wf.openChild` brief. A `queued` or `waiting` result
   holds the approval in the merge wait, and PR reconcile follows it.
2. Once the forge shows the pull request merged, it deletes the head branch
   through the API, unless the forge already did, the branch is on a fork, or
   the branch's tip is no longer the merged head. On GitLab that is the merge
   request's source branch, deleted with
   `DELETE /projects/:id/repository/branches/:branch`.
3. It resolves the ticket's merge cards for the pull request.
4. When no `pr`-scoped delivery stage remains after `merge`, it sends the
   worker `Merged #<n> at <merge commit>. Hand off.`
5. It wakes the ticket only when stages remain to run: a `pr`-scoped stage,
   or on the ticket's last PR a `ticket`-scoped one. The wake names the
   remaining stages and the ones the answer approved. Otherwise the ticket
   reads the merge in its digest.

The board saves the answer, closes the card and clears the ticket's
`gate_pr` in one SQLite transaction. If the service stops before it records
the merge wait, reconcile checks the pull request ID and approved head
before resuming. A new head requires a new decision, including approval
for later stages. If the board cannot verify the original pull request,
it asks the ticket for a fresh approval.

A pull request merged on GitHub while its merge card is still open counts as
`merge` alone. On a card GitHub reconcile opened after the approval, `requeue`
and `merge` run `wf.merge` again at the card's head, and `ok` accepts the
queued head and keeps waiting. Any other answer goes to the ticket, and
drops the service's approval and its merge wait.

The ticket gets the answer as before when the service cannot decide: the
brief gave no `method`, the reconcile is off, no open worker link holds the
pull request, or the card predates this behavior. A `refused` result, or a
`wf.merge` call that throws, also goes to the ticket, with the outcome.
[ADR 0016](https://github.com/OttoOps/inspan/blob/main/docs/adr/0016-merge-on-the-boards-answer.md)
records the rules.

### wf.flow

`wf.flow()` reads each covered repo's open issues through `gh api graphql`,
then applies the [ready rules](config.md#flow) when `flow.maxTickets` is
configured. Covered repos come from `flow.repos`, or from active T3 projects'
GitHub remotes when `flow.repos` is omitted, with `flow.includeRepos` and
`flow.excludeRepos` applied. It needs no caller and changes nothing. It returns:

| Field | Holds |
|---|---|
| `enabled` | `false` when `flow.maxTickets` is unset, whether the config has no `flow` block or sets repo overrides only. Without `{ graph: true }`, every list is empty and `wf.flow()` reads nothing from GitHub. |
| `launch`, `maxTickets` | The config's values, or `null` and `0` when the launch queue is off. |
| `maxTicketsTotal` | The config's [ticket cap](config.md#the-ticket-cap) on open board tickets, set even when the launch queue is off. |
| `active` | The [flow slots](config.md#flow-slots) in use: the tickets in `running` with no `uncounted`, plus open tickets, neither paused nor [idle](config.md#idle-tickets), that the flow can't tie to a repository but can't rule out either, such as one in a T3 project it can't read. An epic's watcher, or a ticket recorded against an issue outside GitHub, is never one of those. `0` when the launch queue is off. |
| `free` | `maxTickets` minus `active`, never below zero and never more than `maxTicketsTotal` minus the open board tickets the [ticket cap](config.md#the-ticket-cap) counts, which leave out epic watchers, nor more than the free [execution slots](config.md#execution-slots) under `maxActiveWork`. |
| `running` | The open board tickets for covered issues: `label`, `repo`, `number`, `url`, and the ticket's `thread` and `link`, plus `node`, the issue's GitHub node ID, when the ticket recorded one, and `uncounted` when the ticket takes no flow slot. `thread` is `null` for a launch that hasn't joined yet. A ticket whose issue has closed isn't listed. |
| `queue` | The ready issues in launch order. |
| `blocked` | The matching issues held back by an open native or body-parsed blocker, an open `prStack` dependency, an unowned open pull request closing or referencing the issue (`openPrs`), a `fileConflict` with a running ticket when `flow.serializeFileConflicts` is enabled, an unresolved blocker reference, a plain `blocked` label, or `blocked: external`, in the same order. |
| `skipped` | Ready issues kept out of the picks, in the same order: skipped on a launch card, or still open after their own ticket finished. Each comes back once its labels or blockers change. |

`uncounted` says why a ticket in `running` takes no
[flow slot](config.md#flow-slots). When more than one reason applies, it gives
the first of these. Later releases can add reasons, so treat one you don't know
as "takes no slot".

| `uncounted` | The ticket |
|---|---|
| `pullRequest` | has no recorded issue, and its label names a pull request. |
| `watchesRun` | is an epic's watcher, which [the ticket cap](config.md#the-ticket-cap) leaves out too. |
| `notInFlow` | is for an issue that doesn't match `flow.optIn` and isn't a member of an active or paused flow run. |
| `paused` | is paused. |
| `idle` | has been [idle](config.md#idle-tickets), workers included, for `flow.idleReleaseMinutes`. It takes a slot again when it runs. |

Each issue in `queue`, `blocked` and `skipped` has `repo`, `number`, `label`, `url`,
`title`, `priority`, `milestone`, `createdAt`, `parent` and `unblockedBy`.
`priority` is `high`, `medium`, `low` or `null`, `milestone` has `title` and
`dueOn` or is `null`, and `unblockedBy` lists the closed issues that used to
block it. A `blocked` issue adds `blockers`, the open issues that block it,
and `external`, which is `true` when it carries `blocked: external`. It also
adds `blockedLabel: true` when held by a plain `blocked` label, `unresolved`
for unresolved blocker references from its body, `prStack` for stacked PR or
sequential `part: n/N` holds (each with `repo`, `number`, `label`, `url`,
and optional `branch`, `baseBranch`, `pr`, `basePr`, `part`), `openPrs` when
an open pull request (draft or ready, same-repo or fork, closing, referencing
or cross-referencing the issue) is not owned by an active board ticket for that
issue (each with `repo`, `number`, `url`, `draft`, `author` and optional
`title`), and `fileConflicts` when `flow.serializeFileConflicts` holds it
behind a running ticket touching overlapping files (each with `repo`, `number`,
`label`, `url`, `files`). An issue with more blockers than GitHub returned in one read
stays in `blocked` with `moreBlockers: true`. When `gh` can't read an
explicitly configured repo, or cannot read any discovered repo, the call throws
and names the repo.

Every issue in `queue`, `blocked` and `skipped` also carries `wait`, the one
reason it is not running yet, worked out from the same plan the next flow
pass runs. It names no start time: the planner launches when a slot opens,
not at a time it can promise.

| Field | Holds |
|---|---|
| `kind` | What holds it. Ready issues: `starts` (the next pass launches it, `launch: "auto"`), `offerNext` (the next pass raises its launch card), `offered` (a launch card holds a slot for it), `launching` (its launch is under way), `parentHeld` (its parent has a ticket or a launch under way, and the flow holds sub-issues until that ticket closes), `manual` (`launch: "off"`; `capFull` instead while `maxTicketsTotal` would refuse a manual launch), `flowFull` (`flow.maxTickets` is full), `capFull` (`maxTicketsTotal` or `maxActiveWork` is full), `queued` (the issues picked ahead of it, run starts included, the Jira map children the next pass starts, or the launch cards that hold the free slots, take them), `conflict` (`flow.serializeFileConflicts` keeps it from launching beside an issue picked or offered this pass), `runStarts`, `runSlot` (its run's `slots` are full, counting the members the next pass launches into it), `runPaused`, `runHeld` (an active run holds a nested epic until the run ends, or a cancelled run could not take off its flow opt-in) and `runStalled`. Blocked issues: `blocker`, `prStack`, `openPr`, `fileConflict`, `moreBlockers`, `unresolved`, `blockedLabel`, `external` and `cycle`. Skipped issues: `skipped`. A member of an active or paused run whose ticket closed while its issue is still open shows `runStalled` in any list. |
| `actor` | Who acts next: `person`, `planner` (the flow acts on its own), `work` (other tickets, workers or issues have to finish) or `nobody` (the launch is already under way). Only `person` needs anyone to act. |
| `hold` | `enforced` when the planner will not launch it until the hold lifts, `none` when nothing holds it. |
| `next` | The event that moves it on, in a sentence. A `starts` or `offerNext` holds only while the slot stays free when the next pass runs. An issue the next pass would launch, but that may match an open ticket through a repository rename GitHub cannot confirm, keeps its `kind` with `hold: "enforced"`, and `next` says it waits on GitHub. |
| `targets` | What to open to act on it or watch it, each with `kind`: `card` (`id`), `issue` (`repo`, `number`, `label`, `url`, always with the full `repo`), `pr` (`repo`, `number`, `url`, `draft`, `author`, optional `title`), `run` (`id`, `state`) or `setting` (`key`: `flow.launch`, `flow.maxTickets`, `maxTicketsTotal` or `maxActiveWork`). |
| `advisory` | Issues it shares an advisory `codeDep` edge with, or a `fileConflict` edge while `flow.serializeFileConflicts` is off. They hold nothing. Only with `{ graph: true }`, and left out when empty. |

`capacity` splits the room the flow has, with each count apart:

| Field | Holds |
|---|---|
| `flow` | `used`, `cap` and `free` for `flow.maxTickets`: the ordinary flow room, `active` and the flow launches under way against `maxTickets`. |
| `tickets` | The [ticket cap](config.md#the-ticket-cap): open tickets, with pending launches and leaving out epic watchers, against `maxTicketsTotal`. |
| `execution` | The [execution slots](config.md#execution-slots) in use against `maxActiveWork`. |
| `room` | The smaller of `tickets.free` and `execution.free`: what the global caps leave for flow runs and picks. |
| `free` | What the ordinary flow can start now: `flow.free` limited by `room`. It can sit below the top-level `free`, which leaves out launches under way. |
| `heldBy` | `flow`, `tickets` or `execution` when that limit is what leaves `free` below the flow's own room, else `null`. |
| `runningWorkers` | Workers running now, as the telemetry line counts them. |
| `pendingLaunches` | Ticket launches not yet joined, which `tickets` and `execution` already count. A worker not yet joined counts in `execution` only. |
| `watchers` | Epic watcher tickets, which neither cap counts. |
| `offers` | Open launch cards, with `launch: "ask"`. |
| `eligible` | Ready issues the ordinary flow may launch: the queue less the issues a flow run holds and the launches under way, and `0` with `launch: "off"`. A full cap and `eligible: 0` can both hold. |
| `runs` | Each active or paused [flow run](#flow-runs): `id`, `state`, its `slots`, the `busy` members with a ticket, and `free`. Empty while the flow is off. |
| `idleReleaseMinutes` | [`flow.idleReleaseMinutes`](config.md#idle-tickets) as the flow uses it, `120` when unset: how long a ticket stays idle before it frees its slots. `0` never frees them. |

`capacity` is there even while the flow is off, with `flow` at `0`. A
`stale` view keeps the `wait` and `capacity` it had at `syncedAt`.

`wf.flow({ graph: true })` also returns `graph`, the dependency graph the
board reads from `GET /api/flow`, even when `config.json` has no `flow` block.
It reads every open issue, its body and open pull requests across covered
repos, inspects local worktree branch ancestry, modified files and static
module or workspace dependencies when a local checkout is attached, keeps
transitive blocker chains intact through unlabelled issues, and uses the
batched tickets query for any active ticket or body-referenced issue not
already in that read. Each edge carries `kind` as `blockedBy`, `parent`,
`prStack`, `fileConflict` or `codeDep` and `source` as `github`, `body`, `git`
or `code`. `prStack` edges include optional `branch`, `baseBranch`, `pr`,
`basePr` and `part` fields; `fileConflict` edges carry `files` listing the
overlapping repo-relative paths; advisory `codeDep` edges carry `modules` or
`symbols` naming static Cargo, Rust, JavaScript, TypeScript or Python module
and symbol dependencies without holding readiness, launches or cycle warnings.
Queue-only reads skip `codeDep` analysis. Inferred `body` edges and advisory
`fileConflict` or `codeDep` edges dismissed from the board's inspector are
stored in `store.db` (`flow_dismissed_edges`), omitted from `graph.edges`,
excluded from readiness and `flow.serializeFileConflicts` checks, and returned
in `graph.dismissedEdges` (`{ from, to, kind, at }`) so they can be restored
(native `source: "github"` edges are never suppressed). `graph.warnings` and each
affected node's `warnings` report cycles, unresolved references, and plain
`blocked` labels with no linked open blocker. `wf.flow()` leaves `graph` out by
default because it can be large.
[The dependency graph](board.md#the-dependency-graph) describes its nodes,
edges, diagnostics and smart lane rules.

```js
async () => {
  const f = await wf.flow();
  return { free: f.free, next: f.queue.slice(0, 3).map(i => `${i.label} ${i.priority ?? "-"}`) };
}
```

`wf.flow.next()` runs one pick by hand, under the rules the board applies when
a slot opens ([The flow](board.md#the-flow)). It takes the first ready issue
that has no launch card yet. With `launch: "ask"` it raises that issue's
launch card, with `"auto"` it launches the ticket, and with `"off"` it reads
nothing and launches nothing. It returns:

| Field | Holds |
|---|---|
| `launch`, `free` | The config's mode and the free slots the pick saw. |
| `picked` | Each pick includes `label`, `url`, `title`, `priority` and `why`. It carries `card` for a launch card, `launched` for the `wf.launchTicket` result, `error` when the launch threw, or `reason` when the flow held the issue before launch. |
| `offered` | The launch cards still open, each `{ label, card }`. Each holds a slot. |
| `retired` | The launch cards this pick resolved, because their issue is no longer ready or no slot is free. |
| `reason` | Why `picked` is empty: `no free ticket slot` (followed by the count when the board is at `maxTicketsTotal` or `maxActiveWork`), `no ready issue to launch`, or the flow being off. |

If the live file conflict check fails, the pick carries `retryable: true`
and a `reason`. The flow posts an event and leaves the issue eligible for
the next pick without waiting for its labels or blockers to change.

```js
async () => (await wf.flow.next()).picked
```

### Flow runs

A flow run launches a whole lane of the dependency graph, or an epic's open
sub-issues, in dependency order. Its ready issues start at once, and each of
the rest starts when its blockers close and a slot frees, with no further
clicks. The service stores each run in `store.db`, so a run carries on after a
Inspan restart.

`wf.flow.preview({ lane?, epic?, slots? })` shows what a run would do before
anything changes. It takes exactly one of `lane`, a lane name as the graph's
node `track` gives it, or `epic`, as `owner/name#N` or a GitHub issue URL.
`slots` is the run's own slot count, defaults to `flow.maxTickets`, and must
not be above [`maxActiveWork`](config.md#execution-slots). A lane
run leaves an epic to its sub-issues. An epic run takes the open sub-issues of
each nested epic in that epic's place, at any depth, and lists the nested epic
under `skipped` with reason `epic`. An epic with more sub-issues than one
GitHub read returns, which is 100, is refused, and so is an epic with such a
nested epic, so a run never starts on part of an epic. It returns:

| Field | Holds |
|---|---|
| `target` | `{ kind: "lane", lane }` or `{ kind: "epic", epic }`. |
| `slots`, `free` | The run's slots, at most `maxActiveWork`, and how many issues it can start now: `slots`, never more than `maxTicketsTotal` minus the open board tickets the [ticket cap](config.md#the-ticket-cap) counts, which leave out epic watchers, nor more than the free [execution slots](config.md#execution-slots). |
| `optIn` | The issues the run would label with `flow.optIn.label`, through the same per-issue opt-in as the board's toggle. Empty when `flow.optIn` sets no label. |
| `start` | The issues it launches at once, in queue order. |
| `wait` | The rest of the run, each with `why` and `on`, the open blockers it waits on. An issue waiting only for a slot has no `on`. |
| `skipped` | The issues the run leaves out, each with `reason` and `why`. `reason` is `closed`, `external`, `running` (it has a ticket), `cycle`, `skipped` (on a launch card), `inRun` (another open run holds it), `parentTicket`, `uncovered`, `unread`, `outside` (it fails the `flow.optIn.milestone` filter) or `epic`. |

Each entry has `id`, `repo`, `number`, `label`, `url`, `title` and `status`,
plus `node`, the issue's GitHub node ID, when the flow read one.
The preview and the launches use the same planning code, so `start` names
what launches. Advisory `codeDep` edges never hold a run's issue, and a
`fileConflict` edge holds one only when `flow.serializeFileConflicts` is on.

`wf.flow.start` takes the same input. It opts in the `optIn` issues, records
`start` and `wait` as the run's members, and runs a flow pick at once. It
returns `{ run, preview, optIn, pick }`, where `run` has the run's `id`, such as
`run-1`, its `members`, `optedIn` (the issues the run labelled itself),
`slots` and `state`. An epic run's `run` also has `nested`, the nested epics it
runs through, which stay out of the other picks while the run is open, and
`epicNode`, the epic's GitHub node ID. It
throws when `flow.launch` is `off` or when nothing in the lane or epic can run.

While a run is `active`, every flow pick launches its ready members first,
within the run's slots, even when `flow.launch` is `ask`, and raises no launch
card for them. Each such pick carries `run` and posts "Flow run run-1
launched widgets#2 (priority: none)" to the feed. Every launch counts against
`maxTicketsTotal` with every other ticket, so a run never takes the board
past the cap, and a run launches only into a free
[execution slot](config.md#execution-slots) under `maxActiveWork`. The epic's
own ticket and a nested epic's ticket, the run's watchers, hold no slot of
either kind while the run is active or paused. Issues outside every run keep `flow.launch`.

- `wf.flow.pause({ run })` stops a run's launches until
  `wf.flow.resume({ run })`, which runs a pick at once. A paused run's members
  raise no launch cards either.
- `wf.flow.cancel({ run })` stops the run for good. It removes
  `flow.optIn.label` from the issues the run opted in itself, except those
  with a running ticket, and returns each outcome in `optOut`. An issue whose
  label the cancel cannot remove, because GitHub failed or the issue closed or
  turned external, stays out of the picks, and cancelling the run again retries it. `wf.flow.runs()` lists those issues in the run's `held`. The run's other members go back to `flow.launch`. Running
  tickets carry on in every case.
- `wf.flow.runs()` lists every active or paused run, the 10 most recent
  finished GitHub runs, the 10 most recent finished
  [map runs](#a-jira-map-run-in-wfflowruns) and any cancelled run that still
  holds issues, with
  `progress` counts and each member's `status`:
  `running`, `ready` (queued for a run slot), `waiting`, `stalled`, `skipped`
  or `done`. An epic run also carries `epicNode`, the epic's GitHub node ID,
  when the run recorded one.
  `progress` counts a `running` member under `blocked` in place of `running`
  while its ticket has an open blocker, gate or exception, so `done`, `running`,
  `blocked`, `stalled`, `ready`, `waiting` and `skipped` add up to `total`.
  A member is `stalled` when it has no open ticket, its latest ticket closed
  with a `handoff` or `closed` message, and its issue is still open in the
  flow, for example because no merged pull request carried `Closes #N`. Its
  `why` says so. A ticket closed from the board, archived in T3 or gone from
  T3 does not stall a member. While it is stalled, the run neither launches it nor finishes. The
  status comes from the closed ticket and the open issue alone, so it shows
  whether or not the board holds an
  [open-issue card](board.md#open-issue-cards) for it. A member with a new
  ticket, for example after **launch again** on that card, is `running`
  instead.
  A member is `done` once it has no ticket and is no longer open in the flow,
  so closing a stalled member's issue makes it `done`.
  A waiting member turns `skipped` once it sits in a dependency cycle among
  the flow's issues, even one that formed after the run started. A cycle
  that runs through an issue the flow leaves out, such as one outside the
  `flow.optIn` filters or one with its own ticket, is not caught mid-run.
  A run turns `done` once every member is `done` or `skipped`. `wf.flow()` returns the same list
  in `runs`, and leaves `runs` out when there are none.

#### Previewing a Jira map run

`epic` also takes a Jira map: a Jira key such as `PROJ-1`, or the map's
browse URL, with or without a context path. The preview plans the map's
children from its [graph](config.md#a-maps-children-and-dependencies)
([ADR 0073](https://github.com/OttoOps/inspan/blob/main/docs/adr/0073-preview-a-jira-map-run-from-its-graph.md)).
It writes nothing to Jira or GitHub, opts nothing in and launches nothing.
Its Jira reads keep inspan's local Jira caches as any Jira read does, and
the GitHub flow read for an older run can record a missing issue node ID on
a board ticket, as every flow scan does. It also asks no agent to read for
it. On a site the service reaches only through an agent's Jira connector, it
uses only an answer an agent stored in the last five minutes, so without one
the map reads as inaccessible and the preview throws. The map's ticket can
[discover the map](#discovering-a-jira-map) first to store those answers.

```js
async () => wf.flow.preview({ epic: "PROJ-1" })
```

It returns:

| Field | Holds |
|---|---|
| `target` | `{ kind: "jiraMap", site, key, url }`, the map's canonical identity. A bare key, a browse URL and a URL with a context path give the same `site` and `key`. |
| `membership` | `sha256:` and a fingerprint of the map and its confirmed children. It changes when a child joins or leaves the map. |
| `verdict`, `read`, `search`, `detail` | How complete the graph's reads were. `partial` means a child or a link may be missing. |
| `slots`, `free` | As for an epic. |
| `start` | The children it would launch at once. |
| `wait` | The rest of the run: a child `waiting` on the children that block it and are not yet delivered in Jira with their tickets closed, named in `on`, or `ready` for a free slot or for a child that touches the same files to finish. |
| `skipped` | The children it leaves out, each with `reason` and `why`. |
| `problems` | The graph's diagnostics: `contradictoryParents`, `unconfirmed`, `unreadable`, `ambiguous`, `selfLink` and `cycle`. |

Each entry has `site`, `key`, `url`, `title` (the summary, left out for a
candidate the map excludes and for a child with no summary), `status`
(`start`, `ready`, `waiting`, `stalled` or `skipped`) and `why`, which says
what to do next. A skipped child's `reason` is one of:

| `reason` | The child |
|---|---|
| `closed` | Is delivered in Jira: its status is one `trackers.jira.<KEY>.terminal.delivered` names, or without `terminal`, one in Jira's done category ([terminal statuses](config.md#terminal-statuses)). |
| `dropped` | Is dropped in Jira: its status is one `trackers.jira.<KEY>.terminal.dropped` names. |
| `running` | Has a board ticket or a pending launch, matched by site and key. |
| `inRun` | Is a child of another open map run. |
| `unapproved` | Not among the children the map's run approved: it joined the map later, or another run held it when the run started. A later start from a fresh preview takes it in. |
| `launchFailed` | Failed to launch from the map's run, so the run leaves it out until Jira says it is done. |
| `unread` | Has a read that is not `complete`, such as a cut description or an older answer Jira could not refresh, so its status and blockers can't be trusted; or is a candidate the preview could not read, so it can't tell whether it belongs to the map. |
| `parents` | Names another parent as well as the map, or is claimed by the map but names another parent. |
| `unresolved` | Holds a reference that names no single Jira issue. |
| `cycle` | Is in a dependency cycle with other children. |
| `external` | Is blocked by an issue outside the map. A run never settles that blocker, so it holds the child until the link is dropped or the blocker joins the map. |
| `blockerUnread` | Is blocked by an issue the preview could not read. |
| `blockerDropped` | Is blocked by a child that is dropped in Jira, so the run never starts it until a person [settles it](#resolving-a-map-runs-children). |
| `unconfirmed` | Is claimed by the map (listed, a subtask, or linked as its child) but names no parent. |

The plan counts slots, `maxTicketsTotal`, `maxActiveWork` and older active
runs as an epic preview does. With `flow.serializeFileConflicts`, a child
whose Flow `Touches` overlap a child with a ticket, or a child it starts, waits
as `ready`. A blocking child frees the children it blocks only when its read
is `complete`, its status means delivered, and it has no open board ticket or
pending launch; until then they wait on it, and `why` marks a blocker whose
ticket is all that is left.
A child depends on the blockers its own read names and on the children whose
reads say they block it, so a held child holds the children that wait on it.
Jira leaves a link out of a read when the reader can't browse the other
issue, so a link only the blocker's read shows is lost when that read is
incomplete. While any candidate's read has its links left out or cut, or
has no issue at all (Jira answered 401, 403 or 404, cut its answer, or the
read timed out), or the map or its backlink search has more candidates than
the preview reads, or Jira refused or could not answer the backlink search,
no child of the map starts
([ADR 0085](https://github.com/OttoOps/inspan/blob/main/docs/adr/0085-hold-a-jira-map-while-a-read-could-hide-a-blocker.md)):
each child that would start, or wait for a slot, waits as `waiting`, its
`on` naming the issues whose reads are incomplete. That holds siblings with
no link to those issues too, so one unreadable issue holds its whole map
until Jira reads it in full or a person takes it off the map. Children with
tickets keep running and other maps keep planning. A child's cut description
or stale answer hides no link, so it holds only the children it blocks, and
an outside issue missing only a field such as its status holds nothing. Once
a complete read reveals a link, its child waits on the blocker as above. While the map has an open run, the
preview plans as that run: with its slots, its approved children and the
children it launched. It also reads again each approved child the map's read
no longer found, and holds the map while that read is not complete, since
Jira leaves an issue the reader can no longer browse out of its search and
its links out of other reads. When that read is complete, each child it says
it blocks waits on it as a blocker outside the map. A child the run launched whose ticket closed while Jira
still has it open is `stalled`, and the run never launches it again.

#### Discovering a Jira map

`wf.flow.discover({ epic, retry? })` reads a Jira map on behalf of the thread
that calls it, so a map on a site the service reaches only through an agent's
Jira connector can be previewed before it has a run
([ADR 0115](https://github.com/OttoOps/inspan/blob/main/docs/adr/0115-discover-a-jira-map-from-its-ticket.md)).
`epic` is the map's key or browse URL. Only the open board ticket whose issue
is that map, on that site, may call it. Any other thread gets an error and
nothing is asked.

```js
async () => wf.flow.discover({ epic: "https://jira.acme.example/jira/browse/PROJ-1" })
```

The service reads what it can itself. When the map and every issue it lists
are on sites
[bound to an upstream](config.md#reading-through-an-mcp-upstream), that is the
whole map: `asked` stays empty, one call is enough, and each call reads Jira
again, so `retry` changes nothing. Each read or search it has no access for,
such as a bound map's child on a connector-only site,
becomes a [`wf.jira.answer`](#wfjiraanswer) request to the calling thread,
or the open request that already covers it. Discovery starts no run, launches
no child, puts no card on the board and writes nothing to Jira. It returns:

| Field | Holds |
|---|---|
| `status` | `waiting` while a request is open, `incomplete` when nothing is open and something failed or the map can't be read in full, or `complete`. |
| `membershipConfirmed` | As in the preview. While it is `false`, `wf.flow.start` refuses the map. |
| `next` | What to do now, with the call to make. |
| `target` | `{ kind: "jiraMap", site, key, url }`. |
| `asked` | The open requests, each with `request` and the `handle` of the message that carries it. `waitsOn` names another thread that was asked first. Its answer serves this map too, but sends this thread no message. |
| `failed` | What was refused, failed, cut short or is only an older answer, each with `verdict`, `reason` and `why`. |
| `read` | What was read in full. |

Each entry in `asked`, `failed` and `read` has `key`, `url` and `part`: `map`,
`backlinks` (the search for issues that name the map) or `candidate` (an issue
that may be a child).

Through a connector, discovery takes several calls. The first asks for the map. The next asks for
the backlink search and the children the map lists, and a third for any child
only the search found. Answer the requests, then call again until `status` is
`complete`, and call `wf.flow.preview`. For the same data the preview is the
one a Jira CLI read gives.

A failed, refused or partial connector answer is served for 5 minutes like any
other, so calling again only reports it. `retry: true` asks again for those answers and
for nothing that was read in full.

An approval can take longer than the 5 minutes an answer is served for, and
`wf.flow.start` asks no agent, so it throws then. Discover the map again and
start with the `membership` the user approved. Discovery returns no
`membership`, because only a preview shows the user what a new one would run.
If the map gained or lost a child, the start throws and needs a new preview
and approval.

#### Starting a Jira map run

`wf.flow.start` takes a Jira map with the `membership` its preview returned
([ADR 0074](https://github.com/OttoOps/inspan/blob/main/docs/adr/0074-start-a-jira-map-run-from-its-approved-membership.md)):

```js
async () => {
  const p = await wf.flow.preview({ epic: "PROJ-1" });
  return wf.flow.start({ epic: "PROJ-1", membership: p.membership });
}
```

It reads the map again and throws, starting nothing, when `membership` is
missing, when a child has joined or left the map since the preview, or when
the map's own read or its backlink search was not complete, its candidates
were cut or one it left out was not read in full, or a child the map's open
run approved is one the read no longer finds and Jira does not read in full,
since its membership can't be confirmed then. A start that read the map before another start approved
the run again throws too, unless it brings the membership the run now holds. A status change is
not a membership change. The run's `target` is
`{ kind: "map", site, key }`, and `jira` lists the approved children, each
with `launched: true` once the run launched it and `failed` once its launch
failed, and `approvals` counts the starts that changed its approval. A map
has at most one open run: a start through any spelling of the
map, a bare key, a browse URL or one with a context path, returns that run
with `reused: true`. With a newer preview's `membership`, it also approves
the children that joined the map since. A start leaves out a child another
open run holds, and keeps a child it launched, or failed to launch, after
that child leaves the map, so no later start launches it twice. It returns
`{ run, preview, optIn, pick }`, where `preview` is the map preview the start
planned with, `optIn` is empty and `pick.picked` lists each launch it tried.

The start plans under the flow's lock from one read of the board's open
tickets and pending launches, which older active GitHub runs plan from too,
and launches each child in `start` through
`wf.launchTicket` with the child's browse URL, the map's browse URL as
`parentIssue` and the T3 project `trackers.jira` maps the key to. Before each
launch it reads the child from Jira again, and it skips the child when the
read is not `complete` or Jira says it is delivered or dropped, when the child no longer
names the map as its only parent, when it names a blocker it can't resolve, a
blocker outside the map, or
one that is not delivered in Jira or no longer names the map as its only parent,
when a blocker the map's graph found for it from that blocker's own links is
not delivered in Jira or no longer names the map as its only parent, when the run launched it already, when another ticket or launch holds
it, when a plan from the current board would hold it (a file conflict
included), when the run's children with tickets fill its slots, when
`maxTicketsTotal` or `maxActiveWork` has no room, or when `flow.launch` has
turned `off`. When Jira does not read the child or a blocker in full there,
the pick launches nothing more from that map, and the map holds on that
issue, across a restart and in the preview too, until a refresh reads that
issue in full. Each refresh reads it again, even when the map's search no
longer finds it, and only a refresh that began after the latest denial lifts
the hold.
The launch's reservation checks the run's slots again, and refuses a map
that holds. A launch
T3 did not confirm counts as launched.

The service refreshes each active map run's map in the background
([ADR 0079](https://github.com/OttoOps/inspan/blob/main/docs/adr/0079-refresh-jira-map-runs-in-the-background-and-release-on-delivery.md)).
On each watcher pass it starts a read of every active run's map that has no
read under way and was last read at least a minute ago, up to four maps at
once, each with up to 10 minutes to finish. The run keeps the graph the read
returns, and drops it when the read fails, so a run whose map Jira won't
answer for launches nothing. When a refresh changes what the run's plan reads,
or which of its children had an open ticket when the read began, the service
picks at once. Each flow pick plans every active map run from the graph its
last refresh kept, if that is at most 30 minutes old, and reads no run's map,
so a map that takes minutes to read still advances and GitHub picks don't
wait for it. A pick reads Jira only for a child it is about to launch, the
blockers that child names or the graph found for it, and, within 20 seconds, the map of each open run
card that offers a map run. It launches the children a run frees after
the GitHub runs, with the room they leave. A start keeps the graph it read.
A pause or a cancel drops the run's graph, a read under way while it is
paused never lands, and a resume reads the map again at once, even while an
earlier read is still under way, so picks plan nothing for the run until that
read lands. The service also reads each paused run's map on the same schedule,
only for the [run list](#a-jira-map-run-in-wfflowruns) and without asking an
agent. After a restart, an active run reuses its persisted refresh graph and
`closed` coverage from `store.db` when that graph is at most 30 minutes old,
so picks and `wf.flow.runs()` do not wait for a first refresh; a failed
refresh clears the persisted graph, and a pause, resume or cancel clears it
and bumps a stored counter on the run so even a change from another process
(such as `inspan stdio`) resets the service's graph, in-flight reads and
coverage. An inspan process that runs no watcher still leaves background
refreshes to the service. Before each child launch, the run records a launch
intent (`launchId` and `clientRequestId`) on the run in `store.db`; after a
restart, recovery matches any pending intent against board links, pending
launches and T3 threads so a crash at any point of a launch never launches a
child twice. A map run also adopts an open board ticket launched for an
approved child outside the run, and closing a child's board ticket drops its
stored connector answer and bumps the run's ticket counter so an answer or
in-flight read from while that ticket was open never finishes the run. A child
waits until every child that blocks it is delivered in Jira and has no open
ticket, so one branch of the map moves while another waits. A map run turns
`done` once a read in full, begun after every approved child's ticket closed,
shows the map's membership matching the run's approval and every approved
child still in the map delivered or dropped in Jira (or dropped from the run
by hand). The first refresh that finds no approved child with an open ticket
drops the answers agents stored for those children and the read requests
still open for them, and drops them again once a child that drop left out
joins, a child a read in full left off the map comes back, or a child's ticket
opens or closes, so the run turns `done` only on reads made after the last
ticket closed. A read that finds an approved child's ticket open never
finishes the run, and a pause, resume or cancel starts the rule over.

A map run writes nothing to GitHub: it opts nothing in and moves no Status.
Its children each launch once: a child whose ticket closed while Jira still
has it open stays `stalled`, and one whose launch failed stays
`launchFailed`. The map's own board ticket is the run's watcher and holds no
slot. The start asks no agent to read through a Jira connector, so
[discover the map](#discovering-a-jira-map) again when its answers have
expired. A refresh
reads on behalf of the map's open board ticket, so on a site the service
reaches only through a connector, that ticket's agent gets a
[read request](#wfjiraanswer) for each ticket whose stored answer is over five
minutes old, and the run advances as it answers. A refresh asks no
thread that has rejoined as other work since it found the ticket, and the
service refuses an answer from a thread that has rejoined since it was asked,
and drops a request still queued for it. A map with no open board
ticket asks no one, so its run advances only from answers an agent stored in
the last five minutes. `wf.flow.pause`, `wf.flow.resume` and
`wf.flow.cancel` take its `id`, and a cancel adds or removes no label and
writes nothing to Jira. The board API's `POST /api/flow/runs/preview` and
`POST /api/flow/runs` accept a Jira map in `epic` too
([ADR 0078](https://github.com/OttoOps/inspan/blob/main/docs/adr/0078-offer-a-jira-map-run-from-launch.md)).

#### A Jira map run in `wf.flow.runs()`

`wf.flow.runs()`, `wf.flow()` and the board list a map run beside the GitHub
runs ([ADR 0077](https://github.com/OttoOps/inspan/blob/main/docs/adr/0077-show-a-jira-map-run-from-its-last-read.md)).
Its `members` is empty, and `map` carries the run's Jira side:

| Field | What it holds |
| --- | --- |
| `url`, `title` | The map's browse URL and summary. |
| `watchers` | The open board tickets on the map itself, each `{ label, thread?, link?, status, blocked? }`. `status` is `running`, `waiting`, `idle`, `failed`, `gone` or `unknown` from its T3 thread, `paused` for a paused ticket, or `launching` before its thread exists, and `blocked` is `true` while the ticket has an open blocker, gate or exception. |
| `children` | The run's approved children in their approved order, then any other child of the map. Each has `site`, `key`, `url`, `title`, `status`, `reason`, `on`, which lists the keys it waits on, `why` and `ticket`, its board ticket in the `watchers` shape. |

A child's `status` is one a GitHub member has. `reason` names why a `skipped`
child is out of the run. A hold from the [map's plan](#previewing-a-jira-map-run)
gives `external`, `blockerUnread`, `cycle`, `inRun`, `launchFailed`,
`parents`, `unapproved`, `unconfirmed`, `unread` or `unresolved`, and a read
in full that no longer finds the child in the map gives `left`. An approved
child with an open ticket is `running`, whatever the map's last read says of
its status, and shows the title from that read. A child with a ticket that
the run has not approved is `skipped` as `unapproved`, or `inRun` when
another run holds it, keeps its `ticket`, and takes none of the run's slots.

A child the next pick launches shows `start`. Any other child the plan would
start shows `ready`, with a `why` that names what stops it: the run is paused
or cancelled, `flow.launch` is off, Jira answered the map from its cache so the
run waits for a fresh read, no ticket slot is free, or the free slots
go to GitHub runs, older map runs or this run's earlier children first. The
Flow queue counts the `start` children against the room it shows for issues
outside every run, as the pick does, and an issue left `queued` behind them
names their runs. While a launch is under way, the map rows and the Flow
queue both come from the plan that counts that launch. A `ready` child that
changes the same files as a running child or one the next pick launches has
`reason: "fileConflict"`. `progress` counts the children, and it counts a
`running` child under `blocked` while its ticket has an open blocker, gate
or exception.

The run list plans each child from the map's last read, by a refresh or a
start, against the board as it is now. A child's ticket closing or a new gate
card on it shows at once, while its Jira state is as old as that read. An
approved child missing from a read that was not complete is `skipped` as
`unread`, since the run can't tell whether it is still in the map. The
refresh reads paused runs' maps for the run list too, and the cache drops a
read that started before the one it already keeps. The cache keeps reads in memory for the open map runs and the finished ones
the run list shows, and active runs also persist their latest refresh graph in
`store.db`. After a restart, an active run shows its children from that
persisted graph right away, while a paused or cancelled run (whose persisted
refresh was cleared) shows a child with an open ticket as `running`, one
dropped by hand as `dropped`, one whose launch failed as `launchFailed`, a
done run's children as `done`, and every other child as `skipped` with
`reason: "unread"` until a refresh reads its map.

#### Resolving a map run's children

A run finishes only when every approved child has an outcome, so a child it
holds keeps the run open until someone settles it. What to do depends on why
it is held:

- **Skipped for something in Jira** (`unread`, `parents`, `unresolved`,
  `cycle`, `external`, `blockerUnread`, `unconfirmed`): fix what `why` names
  in Jira. The next refresh plans the child again.
- **Not approved** (`unapproved`): preview the map again and start it with
  the new `membership`.
- **Cancelled work:** move the child to a status `terminal.dropped` names. It
  then counts as finished without freeing the children it blocks, which hold
  as `blockerDropped`. Drop the link to start them without that work, or
  move them to a dropped status too. Without `terminal`, Jira's done category
  is the only end, so a cancelled ticket in that category counts as
  delivered and frees the children it blocks; name your dropped statuses to
  stop that.
- **Done in Jira, ticket still open:** the children it blocks wait for the
  ticket. Hand off or settle the ticket once its work is in.
- **Ticket closed, Jira still open** (`stalled`), or a failed launch
  (`launchFailed`): the run never launches it again on its own. Call
  `wf.flow.retry({ run, child })` (or `POST /api/flow/runs/{id}/retry`) to
  clear that state and let the run launch it again, or
  `wf.flow.drop({ run, child })` (or `POST /api/flow/runs/{id}/drop`) to drop
  it from the run without changing Jira (holding children it blocks as
  `blockerDropped`, and letting the run finish if no open work remains). You
  can also retry a child you dropped by hand, launch a ticket for it outside
  the run (which the run adopts), or finish or drop it in Jira by hand.
- **Reopened work:** a child that leaves a terminal status is open again at
  the next refresh. A reopened blocker holds the children it blocks that have
  not launched, and leaves a launched one running. A reopened child the run
  never launched starts once it is ready; one it launched before is
  `stalled`. A run that is already `done` stays done: start the map again
  from a fresh preview to run what reopened.

#### An epic's own ticket

A ticket on an epic or a Jira map does not take its children itself. When
`wf.launchTicket` launches a GitHub issue with open sub-issues, or a Jira key
or browse URL whose T3 project resolves unambiguously to one project, while
the flow is on and `flow.launch` is not `off`, it previews a run first. A flow
pick and a launch card take the same path, because both launch through
`wf.launchTicket`.

- When Launch offers a run, the result carries
  `epicRun: { card, preview }`, where `preview` is what
  `wf.flow.preview({ epic })` returns. The brief tells the ticket that the
  epic or map runs as a flow run in place of a serial split. When the
  ticket joins with an outstanding offer, the board raises a gate card
  with `run: { epic }` and the ticket's link holds the `epic_run` gate.
  A Jira map adds `site`, `key` and `project`. Cards that offer "start run"
  for a map also carry `membership`. A partial read or a destination too
  long for the card leaves only "split serially" and **Preview run…**.
- A string in `card` gives the card ID. A `null` value means Launch
  returned no card ID. The ticket may still be joining, or a Jira map
  run may have started while Launch was registering the offer. In that
  case the ticket gets a start notice. Check `wf.flow.runs()` for the map
  and `wf.cards()` for an offer before waiting.
- Answering "start run" through `wf.answer` starts the run as
  `wf.flow.start({ epic, membership?, project? })` does, with the default slots.
  On the board, **start run** for a Jira map with a selected project opens
  the same dialog as **Preview run…**. Check the destination before starting.
  The dialog passes the card identity so a start cannot proceed after someone
  declines the card elsewhere. You can adjust slots and retry a partial
  Jira read there. "split serially" declines the run, starts
  no children, and goes to the ticket like any other answer.
- When a complete Jira map has unrouted children and none can start or
  wait, Launch returns `epicRun: { preview }`. The missing `card` field
  means no card will follow. Check `preview.skipped` for the children and
  their routing problems.
- If Launch cannot read Jira, the ticket brief and `epicRun.unread`
  explain why. A standalone Jira ticket keeps its usual brief and has no
  `epicRun`.
- A preview alone leaves the card open. For a Jira map with every child
  finished or already covered, the board offers **Close empty offer**.
  It rechecks the map and notifies the watcher when the offer closes.
- For a GitHub epic with nothing to start or wait on (every open sub-issue
  has its own ticket or has closed), the card is closed: by the next flow
  pick, or by "start run", which then throws `nothing to run: ...` with the
  reason per sub-issue. The ticket gets `No flow run for epic ...`. The
  preview counts every sub-issue in the flow graph, native and body-defined.
  An epic or sub-issue that failed to read keeps the card open.
- With a run already open over the epic, `epicRun` is `{ run }`, and the
  brief tells the ticket to take the watcher role. A run that starts after
  the launch and before the ticket joins spends the offer: its start message
  goes to the launched ticket, and the join raises no card.
- An epic whose preview has nothing to start or wait on launches as a plain
  ticket.
- The preview at launch reads only the repositories in `flow.repos` that the
  epic's sub-issues and their blockers reach, plus those of other active
  runs, and reuses a read of a repository that is under a minute old. When
  a whole-flow read is running, or finished under 20 seconds ago with no flow
  write since, and it read the epic as it is now, the preview uses that read
  instead. A
  preview that takes more than 6 seconds or fails launches the epic as a
  plain ticket. A Jira map has the same 6 seconds, or 12 on a site
  [bound to an upstream](config.md#reading-through-an-mcp-upstream), where
  each read takes two calls
  ([ADR 0118](https://github.com/OttoOps/inspan/blob/main/docs/adr/0118-give-a-bound-jira-map-twice-launchs-limit.md)).
  A map that runs over keeps the children it read, and the brief or the
  preview's `missing` says what timed out. `wf.flow.preview` and starting a run read the whole flow.
  `wf.flow.preview` reuses a whole-flow read under 20 seconds old when no
  flow write came after it. Starting a run always reads the flow again.

While an epic run is active or paused, its members stay in the queue when the
epic or a nested epic has a ticket of its own. A lane run still leaves out the
sub-issues of an epic with a ticket, as `parentTicket`.

An epic run finishes once every member is done or skipped and every sub-issue
that already had a ticket when it started is closed on GitHub, so the finish
message never reaches the watcher while one of them is still open. Each pick
reads the state of those sub-issues, and of the skipped ones a nested epic
waits on, in one GraphQL read.

A run keeps the GitHub node ID of its epic, of each member and of each
sub-issue it tracks, and finds them by that ID before their slug. A run
whose repository was renamed keeps its epic, watchers and notices after
another repository takes the old name, even when Inspan never saw the
rename, and never launches or counts the issue that took a member's old
slug. The flow's reads record where each node ID lives, the board looks up
the ones they miss and checks them all again every 10 minutes, and every
notice, cancel and finish looks the run's IDs up again first. Inspan does
those lookups while it holds neither the board lock nor the flow's pick lock,
so a slow GitHub answer holds up no join or pick. When the run, its
repositories, or where GitHub places its issues changed while they ran, a
finish or notice waits for the next pick, and a start or cancel looks again,
the third time while it holds the lock. A cancel that removes opt-in labels
looks once more after that cleanup, so its notice skips a ticket that took
the epic's old slug in the meantime. A launch reads
the launched issue's own node ID and joins the run whose epic has it at the
same issue number.
Each ticket a run tells, each ticket launched on its epic while it is open,
and each ticket that joins on an issue with the epic's node ID stays its
watcher whatever its slug becomes. When GitHub cannot place the epic, only those known watchers hear;
a cancel leaves the label on any member it cannot place, or whose slug now
names another issue, and reports it as an `error` outcome to retry; and the run does not finish while a member or
tracked sub-issue waits to be placed, or in a pick whose lookup moved one. `wf.flow.runs()` names the epic and
members where they live now. A run started before Inspan kept node IDs
matches by slug only.

A board ticket keeps its own issue's node ID as well. While a run with node
IDs is open, a ticket reads it when it joins, and the board tick reads it
again while it is missing, up to 8 tickets a tick; the flow's reads fill it
in for the other tickets. A ticket with a node ID is a run's watcher, shown
with the watcher badge and left out of the ticket caps, only when that ID is
the epic's or a nested epic's at the same issue number, so a ticket on the
issue that took the epic's old slug counts as an ordinary ticket. The flow
matches a ticket to its issue by node ID before its slug, so a member whose
repository was renamed gets no second ticket, even after a restart. A ticket
that joined before Inspan kept node IDs, or whose read keeps failing,
matches by slug. A run's stored watcher keeps no node ID read at one of the
run's own slugs when another issue now holds that slug, so it stays the run's
watcher.

The flow launches the issue that took an open ticket's old slug once their
node IDs differ, and that launch behaves as any other. It holds its ticket
slot while it previews. When both its short label, such as `widgets#11`, and
its slug are already ticket labels, it takes a numbered label such as
`acme/widgets#11 (2)`, as any flow launch with a node ID does once no ticket
holds its issue. A retry of it from the board reads the slug's node ID again
and keeps the saved one only while the slug still points at that issue;
otherwise the retry carries no node ID and matches by slug. When that read
fails while another ticket or launch holds the slug, the retry is refused and
the stuck launch stays on the board to retry again.

While a run is active or paused, a launch can match an open ticket, or
another launch, only because Inspan remembers one repository as another's new
name. When that name leads to a repository of the run's epic, Inspan asks
GitHub about it again before the launch, for up to 6 seconds. The launch goes
through when the old name now belongs to another repository, and is refused
as a duplicate when GitHub still redirects it. When GitHub cannot answer, or
finds no repository under that name, the launch is refused with a message to
try again later. A ticket that joins by label alone, such as
`acme/widgets#10` or `widgets#10`, gets the names it can stand for checked
the same way before it can be flagged the run's watcher. With `flow.launch`
off, neither check runs.

A launch that carries a node ID reads its slug's node ID again after its run
preview, just before it takes a label and briefs T3. When the slug now points
at another issue, or that read fails, nothing launches: the flow tries the
issue again on a later pass, and a retry from the board is refused and keeps
its stuck launch.

When an epic run starts, finishes or is cancelled, Inspan sends a `[inspan reply]`
to each open board ticket on the epic, its watcher, and the start resolves the
epic's run card. A Jira map run reports to each open board ticket whose current issue identity
matches the map (binding each queued wake to that link binding and a stable
`clientRequestId` so a thread that rejoins on another issue never receives it
and retries do not duplicate): on start, when any child newly needs a decision
(`stalled`, `launchFailed`, `blockerDropped`, `unapproved`, `unresolved`,
`unconfirmed`, `parents`, `cycle`, `external`, `unread`, `blockerUnread`,
`unrouted`, `inRun`, `left`, or an `ambiguous reference` on the map itself), on
finish with every approved child's outcome (`delivered in Jira`, `dropped in
Jira`, `dropped from the run by hand`, or `left the map`, including children
removed on re-approval and any outside candidates), and on cancel with each
child's outcome at cancel time (marking Jira status as unverified or unknown
when no fresh post-close read is available, and naming outside candidates or an
incomplete-inventory notice). Each unresolved decision is claimed and enqueued
atomically per watcher binding (validated against the run's refresh generation
and epochs, not on every refresh), replaying once to a replacement watcher and
clearing when the child moves back to running, ready, waiting, delivered or
dropped (or when `wf.flow.retry` / `wf.flow.drop` acts on it); `stalled` waits
for a complete Jira read fetched after the child's ticket closed, and `unread`
/ `blockerUnread` wait while a connector read request is still open. Terminal
finish and cancel reports stay `unheard` until T3 accepts delivery (replaying
to a replacement watcher if the sole watcher closes while its wake is held, and
recovering across restarts on `board_tick`), and still deliver with a note
naming whether a later run is open or already ended. A ticket with no issue identity counts when its label is the
epic's, such as `widgets#10`, and its repository is the epic's or no other
known repository shares its name. The finish message names each member the
run skipped, as `owner/name#N`, which is still open, so the watcher brings it
to the user to rule on; the board's feed event names them too. Members of a
finished epic run stay clear of the tickets on that epic and its nested epics,
so a skipped one launches once the user clears what held it. Once every run member under a
nested epic is done, and every other sub-issue it had open at the start is
closed, such as one that already had a ticket or one the run skipped as
external, the watcher hears once that the nested epic can close. When some of
those members are skipped and still open instead, the watcher hears it once
with each skipped member named, and again once they close, even after the
run finishes. With no
watcher yet, the notice waits for the first pick after one joins. Nested epics
that come due together arrive in one message, deepest first, so an issue
blocked by one can launch once it closes. `wf.flow.start` lists those tickets in `watchers`, and `wf.flow.runs()`
lists an epic run's nested epics in `nested`. The
watcher posts the split, picks up rulings and closes the epic once its last
sub-issue closes, as the `inspan-ticket` skill's "Epic runs" section says
(and for a Jira map, its "Jira map runs" section, following the tracker's
approvals for any Jira write and never substituting a GitHub close for a Jira
transition).

```js
async () => {
  const p = await wf.flow.preview({ lane: "board-ux" });
  return { start: p.start.map(i => i.label), wait: p.wait.map(i => `${i.label}: ${i.why}`) };
}
```

### Issue Status

When a GitHub repository has planning statuses, the service moves each
issue's native Status at the points of the ticket lifecycle it already acts
on:

| Event | Status |
|---|---|
| `wf.issue` reports a newly filed issue | Backlog |
| `wf.fileIssues` creates an issue | Backlog, or Todo when `queue` is `true` |
| `wf.launchTicket`, a board launch, or a flow auto-launch starts the ticket | In progress |
| A worker's `wf.pr` reports `opened` | In review, on the worker link's `issue` |
| A worker's PR merges while parts of its split remain (`part` n/N with n < N) | In progress |
| A ticket's `handoff` or `closed` message closes its link while its issue is closed | Done, or Not planned when GitHub's `stateReason` is `NOT_PLANNED` |

The ticket's issue is its link's `issue`, else the `parentIssue` or `issue` of
a worker it launched. An issue the ticket left open keeps its Status, and
the service never closes it. Instead, in any GitHub repository, with or
without planning statuses, it opens a `report` card on the board for the
ticket, naming the issue and linking it, and returns
`openIssue: {issue, card}` on the `handoff` or `closed` send. The card's
answers are **closed it**, which checks that the issue is now closed, then
resolves the card and moves the Status as above, and **launch again**, which
launches a new ticket for the issue to finish what remains. Any other reply
launches the new ticket with that reply in its brief as what remains
([Open-issue cards](board.md#open-issue-cards)). A later ticket that closes on
the same issue replaces its card, or resolves it once the issue is closed.
When the ticket recorded the issue's GitHub node and its `owner/repo#N` now
answers with another node, as after a repository moved and another took its
name, the closing move writes nothing and opens no card, with
`reason: "otherIssue"`.
Filing never moves an issue back: Backlog and Todo apply only to an issue with
no Status yet, or one at Backlog. No move except the closing one touches a
closed issue, so a late In review or In progress never overwrites Done; the
result then carries `reason: "closed"`. Each move is best effort and never fails or
holds up its caller. The caller's result carries it as `issueStatus`, in the
shape [`wf.issueStatus`](#wf) returns, with `reason: "kept"` when filing left
a further-along Status alone. A flow auto-launch whose move fails also posts a
feed event, and a merge's move reaches the ticket as a "handled for you" line.
A repository with no planning statuses gets no `issueStatus` field and no
write. `sync: false` on `wf.issue` or `wf.fileIssues` skips the move. So does
a `wf.issue` lookup that fails to identify the issue.

### wf.fileIssues

`wf.fileIssues` creates a multi-issue dependency plan on GitHub in topological
order. Each entry in `issues` requires `title` and accepts optional fields:
`id` for a symbolic local id such as `"E"`, `"P0"`, or `"P1"`, `repo`, `body`,
`blockedBy`, `parent`, `track`, `priority` as `"high"`, `"medium"`, or `"low"`,
`touches` for repo-relative paths, `labels`, `queue`, and `note`. Top-level
`repo`, `parent`, `track`, `priority`, `labels`, and `queue` act as defaults
for items that omit them, except that a top-level `parent` matching an item's
own local `id` does not attach that item to itself. When `queue` is `true` and
`flow.optIn.label` is configured, the service adds that opt-in label unless
`sync` is `false`. Entries
in `blockedBy` and `parent` can name another item's local `id` or an external
GitHub issue as `#N`, `owner/repo#N`, or a URL.

Before writing anything to GitHub, `wf.fileIssues` validates every item and
reference, checks that every target repository is reachable, and topologically
sorts the batch across both `parent` and `blockedBy` edges. Any cycle,
including a self-reference or a mixed `parent` and `blockedBy` cycle, or any
unknown local id throws with zero partial writes.

For each item in topological order, `wf.fileIssues`:

1. Substitutes real `#N` references within the same repository, or
   `owner/repo#N` across repositories, for every resolved `parent` and
   `blockedBy` target, and writes the canonical `## Flow` block with `Parent:`,
   `Blocked by:`, `Track:`, `Priority:`, and `Touches:` into the issue body. If
   the body already has a `## Flow` section outside fenced code, the service
   replaces that section; otherwise it appends the block.
2. Creates the issue on GitHub through `createIssue`.
3. Unless `sync` is `false`, wires native GitHub `addSubIssue` and
   `addBlockedBy` relationships, creates any missing labels, and applies
   `track: <track>`, `priority: <priority>`, `flow.optIn.label` when `queue` is
   `true`, and any custom labels. The service records permission and wiring
   errors in each item's `wiring` object and in top-level `errors`.
4. When called from a thread with `report` omitted or `true`, records each
   created issue on the board's new-issues list.
5. Unless `sync` is `false`, sets the issue's Status to Backlog, or to Todo
   when `queue` is `true`, as [Issue Status](#issue-status) describes.

The result holds `{ ok, order, issues, byId, errors }`. The `issues` array
follows creation order and gives each issue's `id`, `inputIndex`, `repo`,
`number`, `label`, `url`, `title`, `body`, resolved `parent` and `blockedBy`,
applied `labels`, `reported`, and `wiring`, plus `issueStatus` when the
repository has planning statuses. The `byId` map indexes each symbolic local
`id` to `{ repo, number, label, url }`.

```js
async () => wf.fileIssues({
  repo: "acme/widgets",
  track: "auth",
  priority: "high",
  issues: [
    { id: "E", title: "Epic: auth refresh", queue: false },
    { id: "P0", title: "Phase 0: token store", parent: "E", touches: ["src/tokens.rs"], queue: true },
    { id: "P1", title: "Phase 1: refresh flow", parent: "E", blockedBy: ["P0"], touches: ["src/auth.rs"], queue: true },
  ],
})
```

### wf.theme

An agent can help with the board's color theme, but it never sets it. It
reads the theme, writes a theme file, and proposes it. The service saves a
passing proposal as a draft in the board's theme library, and the board
changes only when the user picks the draft there
([ADR 0049](https://github.com/OttoOps/inspan/blob/main/docs/adr/0049-adopt-a-role-based-theme-model.md)).
The board's [Describe a change](board.md#what-the-page-shows) box launches
an agent with a brief to do exactly this, and shows the draft it proposes
with Apply and Discard.

`wf.theme.read()` returns what a model needs to write a theme file:

- `active.light` and `active.dark`: the theme each mode paints, as `{ id,
  name, picked, file, palette }`. `picked: false` means nothing is picked, so
  each skin keeps its own colors, and the entry describes the theme of the
  skin that `board.layout` in [the config](config.md) names. A browser can
  pick the other skin for itself, so it may show that skin's colors instead.
  `file` is the theme file, or `null`
  for Dispatch and Workspace, which keep hand-made colors and have no file.
  `palette` is every role's resolved color in that mode.
- `pick`, `builtins` and `themes`: the stored pick and the library, as
  [`GET /api/board/themes`](board.md#http-routes) returns them. A theme with
  `proposal` is a draft.
- `roles`: the role names `colors` and `variants.<mode>.colors` may set.
  `derived` lists the roles the service computes, which a file cannot set,
  and `opaque` the roles that cannot be translucent.
- `bands`: each signal family, `interrupt`, `done`, `active`, `blocker` and
  `paused`, with its hue band in OKLCH degrees (`from`, `to`), its `roles`,
  and the roles that must be `saturated`. `chromaFloor` is the chroma at
  which a color counts as saturated, and `interruptHolders` the roles that
  may take a saturated color in the interrupt band.
- `contrast`: every pair the check measures, as `{ pair, fg, bg, min,
  under }`, where `min` is 4.5 for text and 3 for lines. A translucent `bg`
  is measured over each role in `under`, and `header-veiled` is `header`
  with its 16% veil over it, as `rules` says.
- `rules`: the checks a proposal must pass, one sentence each.

`wf.theme.propose({ theme, basedOn? })` takes a whole theme file, `{ version:
1, name, appearance, canvas, accent, colors?, variants?, source? }`, where
`source` is `{ kind, label?, pack? }` and `pack`, on an `openvsx` source
only, is `{ extension, version, palette }`, and
`basedOn`, the id of the theme it changes. The service checks the file as
it checks a theme the board saves through
[`PUT /api/board/themes/{id}`](board.md#http-routes), in both modes.

- **Passing.** The file is saved as a new theme, under an id made from its
  name, such as `harbor-night-warmer` for "Harbor Night, warmer!". A taken
  or reserved id takes the next free `-2`, `-3` suffix, so a proposal never
  replaces a theme. The one exception is a
  theme session's thread (see [the session routes](board.md#http-routes)): its proposal is the session's
  next revision, and it revises the session's last draft in place while
  that draft is still unapplied. A file with no `source` gets `{ kind: "ai" }`. The
  result is `{ status: "proposed", theme, active, rev }`, where `theme`
  carries `proposal: { thread, basedOn, at }`. `thread` is the calling
  thread, or `null` when there is none or its id is over 200 characters. It
  is recorded for the board to show, and nothing depends on it. `active` and `rev` are unchanged: a proposal never changes
  the board's theme.
- **Failing.** Nothing is saved. The result is `{ status: "refused", error,
  problems, refusals }`. Each problem names its `path` in the file, such as
  `colors.text` or `appearance`, and each refusal its `mode`, `role` and,
  for contrast, the `pair`, the `ratio` it reached and the `min` it needed,
  so the model can fix the file and propose again.

The call throws when `basedOn` names no theme, when the library already
holds 50 themes, or when its arguments are malformed.

A draft stays a draft until the user picks it, edits it or deletes it. Any
of the three ends the mark, so a draft never carries an agent's name onto
colors the user chose.

Both results can be long: the library with its theme files, and a refusal
of a file that misses in many places. `execute` cuts a result over 24,000
characters, so return only the fields you need, as the example does.

```js
async () => {
  const { active } = await wf.theme.read();
  const dark = active.dark;
  const theme = { version: 1, name: `${dark.name}, warmer`, appearance: "dark",
    canvas: dark.palette.canvas, accent: dark.palette["active-fill"], colors: { surface: "#1b1714" } };
  const r = await wf.theme.propose({ theme, basedOn: dark.id });
  return r.status === "proposed" ? r.theme.id : r.refusals.map(f => f.message);
}
```

### wf.jira.answer

When the service has no access to a Jira site, it can ask an agent to read a
ticket through the agent's approved Jira connector
([config](config.md#trackers),
[ADR 0068](https://github.com/OttoOps/inspan/blob/main/docs/adr/0068-read-jira-through-an-approved-agent-connector.md)).
A read made for a ticket or watcher thread, by a run's refresh or by
[`wf.flow.discover`](#discovering-a-jira-map), stores a request, such as `jr-3`,
and wakes that thread with an `[inspan reply from=inspan]` message that
opens with `Jira read request jr-3`, names the ticket's browse URL and its
site, and gives the call to answer with:

```js
async () => wf.jira.answer({
  request: "jr-3",
  ref: "https://jira.acme.example/jira/browse/PROJ-7",
  site: "jira.acme.example/jira",
  issue: { id: "10001", key: "PROJ-7", self: "https://jira.acme.example/jira/rest/api/2/issue/10001", fields: { /* ... */ } },
})
```

`ref` is the request's browse URL or its key, and `site` is the request's
site. The answer carries exactly one of these:

- `issue`: Jira's REST answer for the ticket, with its `id` and `key`, its
  `self` URL when the connector gives one, and the fields `summary`, `description`,
  `status`, `parent`, `subtasks` and `issuelinks`. It must be at most 1 MiB as
  JSON. With it, `truncated` may list those fields (by these names, at most
  six) that the connector cut short or paged; each becomes a `truncated` gap
  and the read is `partial`.
- `httpStatus`: the HTTP status Jira refused the read with. 401 and 403 read
  as `denied`, 404 as `missing`, and any other status as `unreachable`.
- `error`: `"noConnector"` when the thread has no approved Jira connector for
  that site, which reads as `noAccess`, or `"failed"` when the connector
  failed, which reads as `unreachable`.

For a Jira Cloud site, `<name>.atlassian.net`, the answer may also carry
`cloudId`: the value the connector call took for the site, its Atlassian
cloud id or its URL. The wake for a Cloud site asks for it. Every cloud id an
answer names, through `cloudId` or through a `self` URL on Atlassian's API
gateway (`https://api.atlassian.com/ex/jira/<cloud id>/...`) on the issue or
on its parent, subtasks or linked issues, must be the site's own, and a
`cloudId` given as a URL must be the site's. The service learns a site's cloud
id from `https://<site>/_edge/tenant_info` the first time an answer names one,
binds the site to it once in its database, and never looks it up again
([ADR 0085](https://github.com/OttoOps/inspan/blob/main/docs/adr/0085-bind-a-jira-cloud-site-to-its-cloud-id.md)).

An accepted answer returns `{ status: "accepted", request, read }`, where
`read` is the service's read of the ticket, judged as it judges a jira-cli
read: an answer for another key is `moved`. An answer with no `self` URL is
taken as from the request's site. The request closes, and reads of that ticket
serve the answer for 5 minutes to any caller, in any inspan process. That
includes an answer that says the read failed, until
`wf.flow.discover` with `retry: true` asks for it again.

A refused answer returns `{ status: "refused", request, reason, detail }`. It
applies nothing, and the request stays open for a corrected answer, unless
the thread has rejoined since it was asked:

| `reason` | Why |
|---|---|
| `malformed` | Not exactly one of `issue`, `httpStatus` and `error`, an `issue` with no `key`, a `httpStatus` outside 100 to 599, a `truncated` without `issue` or naming another field, a `cloudId` that is neither a cloud id (at most 64 letters, digits and dashes) nor a site URL, or `issues` or `isLast`, which answer a [search request](#answering-a-search-request). |
| `tooLarge` | `issue` is over 1 MiB as JSON. |
| `unknownRequest` | No open request has that id: it was answered or dropped, or never made. |
| `notAsked` | The request asked another thread, and only that thread can answer it; or the thread's link closed or it rejoined since it was asked, which drops the request. |
| `wrongSite` | `site` isn't the request's site, or the issue's `self` URL is on another site or names no Jira REST issue. Atlassian's API gateway (`https://api.atlassian.com/ex/jira/<cloud id>/...`) counts as the site only for a Jira Cloud site, `<name>.atlassian.net`, and only when its cloud id is the site's, on the issue and on its parent, subtasks and linked issues. A related issue's `self` URL on another site, a `cloudId` that isn't the site's cloud id or URL, and any `cloudId` for a site that is not Jira Cloud are refused too. |
| `unverifiedSite` | The answer names a cloud id, and the service couldn't learn the Cloud site's cloud id from its `tenant_info`, so it can't tell whether the answer came from that site. Answer again later, or with `self` URLs on the site itself and without a cloud id as `cloudId` (leave it out, or pass the site's URL if the connector call used it). |
| `wrongRef` | `ref` doesn't name the request's ticket on its site, or the issue's `self` URL names another issue than its `key` or `id`. A `self` URL that names the issue by number needs the answer's `id`. |

An argument the call doesn't know throws, so an answer can't carry anything
past these fields. The service stores no part of the answer except the read it
returns, which it keeps in its database for up to 256 tickets.

#### Answering a search request

To find the issues that belong to a Jira map, the service searches the map's
project for issues whose description names the map, by key, wiki link or
browse URL
([ADR 0069](https://github.com/OttoOps/inspan/blob/main/docs/adr/0069-search-jira-for-a-maps-backlinks.md)).
When it has no access to the map's site, it asks a thread's agent to run the
search through its approved Jira connector, as it does for a read. The wake
opens with `Jira search request js-2`, names the map's browse URL, its site
and the JQL to run, and gives the same call to answer with:

```js
async () => wf.jira.answer({
  request: "js-2",
  ref: "https://jira.acme.example/jira/browse/PROJ-1",
  site: "jira.acme.example/jira",
  issues: [{ id: "10002", key: "PROJ-2", self: "https://jira.acme.example/jira/rest/api/2/issue/10002", fields: { summary: "Cart API", status: { name: "To Do" } } }],
  isLast: true,
})
```

`ref` is the map's browse URL or key, and `site` the request's site. The
answer carries one of these:

- `issues` with `isLast`: every issue the search found, each with its `id`,
  `key`, its `self` URL when the connector gives one, and the fields `summary`
  and `status`, at most 1 MiB as JSON. `isLast` is `true` only when Jira's
  last page said no more issues remain, and `false` when the connector stopped
  at a limit (5 pages, 200 issues), left an issue out, or doesn't say whether
  more remain, which makes the search `partial`.
- `httpStatus`: the HTTP status Jira refused the search with. 401 and 403 read
  as `denied`, 400 and 404 as `missing` (no such project, or one the
  connector's account can't browse), and any other status as `unreachable`.
- `error`: `"noConnector"` or `"failed"`, read as for a read request.
- `issues` with `isLast: false`, plus `httpStatus` or `error: "failed"`: a page
  failed after earlier pages came back. The search is `partial` with the
  failure's reason and the issues it got, except that a 401 or 403 makes it
  `denied` and `inaccessible` and drops them. With no issues, the answer reads
  as the failure alone.

On a Jira Cloud site the answer may carry `cloudId`, checked as for a read
request, and every gateway `self` URL among the issues must name the site's
cloud id. A search that keeps no candidate shows nothing else about which
Cloud tenant ran it, even when Jira found only the map: on a Cloud site, such
an answer with `isLast: true` is `complete` only with site evidence, a
`cloudId` that matches the site or any issue with a `self` URL, and `partial`
with a `candidates` gap without it. On other sites it is `complete`.

An accepted answer returns `{ status: "accepted", request, search }`.
`search` is the service's result: the map's `site`, `key`, `url`, `project`
and `jql`, a `verdict` with its `reason`, `detail` and `gaps` as a read has
them, and `candidates`, each issue once by key (`key`, `url`, `summary`,
`status`), without the map itself. A search is `complete` only when the
answer says `isLast` and the service kept every candidate it
found, and, for a Cloud search with no candidates, carries site evidence; it keeps at most 200, and past that the search is `partial` with a
`candidates` gap. A candidate only names the map somewhere in its
description: whoever reads the search reads each candidate to confirm its
parent. The request closes, and searches for that map serve the answer for 5
minutes to any caller, in any inspan process; after that the next search asks
again and serves this answer as `stale` meanwhile.

A refused answer returns `{ status: "refused", request, reason, detail }`,
applies nothing, and leaves the request open, with the reasons a read answer
is refused for, read for a search as follows:

| `reason` | Why |
|---|---|
| `malformed` | None of `issues`, `httpStatus` and `error`, or both `httpStatus` and `error`; `isLast` missing with `issues` or given without them; `isLast: true` or `error: "noConnector"` beside `issues` with a failure; an issue with no `key`; a `cloudId` that is neither a cloud id nor a site URL; or `issue` or `truncated`, which answer a read request. |
| `tooLarge` | `issues` is over 1 MiB as JSON. |
| `wrongSite` | An issue's `self` URL is on another site or names no Jira REST issue, or a cloud id the answer names isn't the Cloud site's. |
| `unverifiedSite` | The answer names a cloud id, and the service couldn't learn the Cloud site's own. |
| `wrongRef` | `ref` doesn't name the map, or an issue's `self` URL names another issue than its `key` or `id`. |
| `wrongProject` | An issue's key is not in the map's project, the only one the search covers. |
| `unknownRequest` | No open search request has that id. |

The service keeps no part of the answer but the search it returns, in its
database, for up to 256 maps.

## typesafe

`typesafe` exists only while the user has turned on both
[`typesafe.enabled`](config.md#typesafe) and `typesafe.sandbox`. While either
is off, the global is missing and `search` doesn't list it. A config change
applies to the next run.

```js
async () => {
  try {
    const { answers } = await typesafe.ask({
      state: "Customer: my card was charged twice this month.",
      questions: { billing: { type: "noul", instructions: "Is this about billing?" } },
      timeoutMs: 1000,
    });
    return answers.billing.noul > 0.9;
  } catch (e) {
    return `fallback (${e.code})`;
  }
}
```

`typesafe.ask({ state, questions, model?, assets?, images?, longContext?, timeoutMs? })`
sends one request to TypeSafe's
[System One API](https://docs.typesafe.ai/api/system-one) and returns
`{ model, answers, usage }`, with one answer per question name. The questions
and answers have the shapes TypeSafe documents. The service makes the request
with the key and host from the config, so the input carries content only. It
refuses any field not listed above, such as a URL, a header or a key
reference, and sends nothing. `images` allows `assets` and box questions, and
`longContext` allows a long-context request. Both are off unless you set them.

The call ends within the shortest of `timeoutMs`, `typesafe.timeoutSecs` and
the time left in the run's `timeout_ms`, less a margin of a quarter of that
time, at most 250 ms. That deadline counts from the `typesafe.ask` call, so it
covers every wait for a slot, the retries and the usage record. The margin
leaves the code time to catch the error and take its fallback. A run hands
Inspan at most 8 calls, and at most 32 Mi characters of input JSON, at once;
the rest wait in the run until a call ahead of them ends. A call whose
deadline passes while it waits there throws `timeout` once a call ahead of it
ends, which can be after the run's own timeout. At most 8 calls are in flight
at once across all runs. A call that can't get a slot before its deadline
throws `timeout` and sends nothing, and one still waiting when the run ends is
dropped unsent. A call checks both switches again when it gets its slot: if
agent access was turned off by then, it throws `disabled` and sends nothing. A
call that has its slot runs in its own task, so one the code doesn't wait for
still runs to its deadline after the run ends, and it is counted. A failure
throws an `Error` named `TypesafeError` with a `code`. The codes are the
client's [error codes](config.md#typesafe): `disabled`, `no_key`,
`unauthorized`, `insufficient_credits`, `rate_limited`, `overloaded`,
`invalid`, `too_large`, `timeout`, `transport`, `status` and `bad_response`. A
`rate_limited` error also carries `retryAfterMs` when TypeSafe sent a wait.
The state and the questions leave the machine, and each call that reaches
TypeSafe is billed and counted in the usage record. See [Security
model](security.md#typesafe).

## console

```js
async () => {
  console.log("starting");
  console.warn("this goes to logs too");
  return "done";
}
```

returns `{"result": "done", "logs": [...]}` with both lines.
