# inspan-workflow over code mode (inspan)

The `inspan` service runs the T3 workflow. Every thread reaches it through its
two MCP tools, `mcp__inspan__search` and `mcp__inspan__execute`, or, when those
tools are not listed (including Codex on older T3 builds or a session started
before inspan connected), by piping the same async arrow function to
`inspan exec -` (`~/.local/bin/inspan` when `inspan` is not on `PATH`). The
protocol state, message bodies, notes, slots, the waiting list and your own
scratch state live in the service, and only what your code returns enters
your context.

## The two tools

- **search** `{code}`: an async arrow function over `catalog` (every T3 tool
  plus the `wf`, `mem` and `vars` API, each with a TypeScript `signature`).
  Return only what you need: a few names, or one signature.
- **execute** `{code, session?}`: an async arrow function run in a sandbox
  with `t3`, `wf`, `mem`, `vars` and `console`. It returns the function's
  return value and nothing else. TypeScript annotations are fine.

Return the smallest answer that settles the question: counts, ids, one line
per item. Keep anything bigger in `vars` (yours, per session) or `mem.ns(...)`
(shared) and return a handle to it.

```js
async () => {
  const { threads } = await t3.thread_list({ allProjects: true, limit: 200 });
  vars.failed = threads.filter(t => t.status === "failed").map(t => t.threadId);
  return { failed: vars.failed.length };
}
```

### Peek a thread

Read a child or retiring thread in a few lines without pulling its whole
transcript into context:

```js
async () => {
  const { thread } = await t3.thread_read({ threadId: "<id>", limit: 1, maxCharsPerItem: 1 });
  const { items } = await t3.thread_read({
    threadId: "<id>",
    limit: 3,
    maxCharsPerItem: 300,
    beforePosition: Math.max(thread.itemCount ?? 0, 1) + 1,
  });
  const tail = (items ?? []).map(m => `${m.role ?? m.type ?? "item"}: ${(m.text ?? "").slice(0, 300)}`);
  return { title: thread.title, status: thread.status, link: thread.link, tail };
}
```

## The link protocol in code

Notes never wake, wakes carry a capped body and a handle, wakes to a busy
thread coalesce, and the service's watcher nudges idle children and
escalates.

| Moment | In `execute` (or `inspan exec -`) |
|---|---|
| Root thread starts | `await wf.init({ role: "overseer" })` |
| Ticket starts with no brief link | `await wf.init({ role: "ticket" })` joins the board under the thread's T3 title, or under `label` when you pass one. `root: true` keeps it off the board |
| Before launching a child | `const { brief } = await wf.openChild({ role: "ticket", label: "widgets#41" })`; paste `brief` at the end of the launch message |
| Child starts | the `wf.join(...)` line from its brief |
| Routine progress | `await wf.send({ kind: "note", body: "tests green at d4db97c" })` |
| The parent must act | `await wf.send({ kind: "event", body })`, or `report` |
| A stop only a person can clear | `await wf.send({ kind: "blocker", ask: "Sign in again, or stop here?", options: ["retry", "stop"], body })` |
| Waiting on a person | `await wf.send({ kind: "gate", gate: "merge", body: actionLine })`; later `await wf.gate({ clear: true })` |
| Merging a PR on the user's word | `await wf.merge({ repo: "acme/widgets", pr: 41, head: sha, method: "rebase" })` returns `queued`, `merged`, `waiting` or `refused` |
| Done | `await wf.send({ kind: "handoff", body })` |
| Message a child | `await wf.reply({ to: "widgets#41", body })` |
| Children at a glance | `return (await wf.board()).children.map(c => `${c.label} ${c.status} ${c.gate ?? ""}`)` |
| A capped body in full | `return (await wf.show("m42")).body` |
| Unread notes | `return (await wf.inbox()).map(n => `${n.label}: ${n.head}`)` |
| One slot at point of use | `await wf.slot("review")` (or `"passes"`, `"delivery"` with optional `{ files }`, `"models"`) |
| Match a failed command against renewals | `await wf.renewal({ output })` |
| Any skill by name, slot or not | `await wf.skill({ name, repo? })` returns `{ status, path, invoke, how }`, `inline` where the harness has no Skill tool |
| Propose a board color theme | `await wf.theme.read()` for the active theme, roles, bands and contrast rules, then `await wf.theme.propose({ theme, basedOn })`. A pass saves a draft the user applies on the board; `refused` lists each failing role, pair and ratio |

A wake arrives as a message whose first line is
`[inspan <kind> from=<label> msg=<handle>]`, or `[t3cm ...]` for a message
queued before the upgrade to inspan. Act on it as your role says.

## The board is the overseer

The service is the root. Its page, `http://127.0.0.1:47731/`, shows every
ticket with its live status and PR, one card per decision the user owes (a
gate, blocker, report or escalation, with reply buttons parsed from its
action line), an activity feed, and an ask box. No overseer thread runs, so
no ticket message lands in any model's context.

- **Starting tickets.** From any thread or the page's launch form:
  `await wf.launchTicket({ issue: "https://github.com/o/r/issues/41" })`
  (or a Jira key `PROJ-123`, a Jira browse URL, or a GitLab issue URL, with
  optional `project` by T3 project id or title). The service picks the T3
  project from the repository's `origin` remote (GitHub or GitLab) or the
  user config's `trackers` map (`trackers.jira` / `trackers.hosts`), launches
  an `inspan-ticket` thread, and writes the canonical `issue` slug into its
  `wf.join({ parent: "board", label, role: "ticket", issue })` call:
  `<owner>/<repo>#<n>` for GitHub, `KEY-N` for a bare Jira key,
  `<host>/KEY-N` for a standard `https://<host>/browse/KEY-N` URL,
  `<host>/<scope>#<n>` for a standard `https://<host>/<scope>/-/issues/<n>`
  GitLab URL, or the canonical URL for non-standard ports, `http://`, or
  Jira context paths. `wf.openChild`, `wf.join` and `wf.init` accept the
  same refs and slugs for `issue` and `parentIssue`. A ticket started in a
  thread instead runs `wf.init({ role: "ticket" })`, which joins it to the
  board the same way, labeled from the thread's T3 title.
- **Buttons.** A `gate`, `blocker` or `report` with
  `options: ["merge", "hold"]` gets exactly those buttons, each one line of
  1 to 60 characters, no two the same ignoring case, at most 8; a bad entry
  fails the send. Without `options`, the buttons are the quoted answers after
  the first `reply`, `answer` or `say` on each `**ACTION NEEDED:**` line,
  and a body with no action line gets one button per `reply "X"` anywhere
  in it. A send that opens a card returns its buttons as `options`, and a gate with
  none also returns a `warning`: send it again with `options`. Keep each
  answer to 1-3 words: a send with an answer over 24 characters still goes
  through, and returns a `warning` naming it. Move its explanation into the
  body's `- "<answer>": <consequence>` line
  ([gate bodies](gate-bodies.md#rules)). On merge and `delivery:<id>`
  gates, an answer shaped like a delivery answer never gets it: stage ids
  joined by commas and "and", such as `"merge, deploy and publish"`, or
  `"skip <id>"`. The check goes by that shape, not by the configured stages.
- **Blocker asks.** A `blocker` takes `ask`, the decision as one question of
  at most 300 characters with the choices named. inspan writes it as the
  message's opening `**ACTION NEEDED:**` line, so the card shows it as the
  ask; the evidence goes in `body`. A blocker with neither `ask` nor an
  action line fails.
- **Blocker causes.** A `blocker` from a failure other work shares, such as
  a red check or test on `main`, passes `cause`, a short stable name for it
  (1-120 characters, one line) that starts with the repository and branch,
  as causes group across repositories. The board keeps open blockers with the same
  cause, compared ignoring case and spacing, together and links each card
  to the others. Each card keeps its own answer, which reaches only its own
  thread; a card that resolves leaves the group, and a group of one is a
  plain card again.
- **Answers.** The user clicks a card's button or types an answer, or
  answers in a thread with `wf.answer("a3", "merge")`; the ticket gets one
  `[inspan reply]` and the card resolves. A ticket's own handoff, a cleared
  gate, or a newer gate resolves its older cards without the user.
- **Questions on a card.** A typed reply that is not a button, "hold" or a
  "merge" answer, and that ends with `?` or opens with a question word
  (what, why, how, can, should, explain and the like), or any text sent
  with the board's Discuss, does not resolve the card. The ticket gets an
  `[inspan reply]` that opens "The user asks about <id>", and the card stays
  open, marked asked. The ticket answers on the card with
  `wf.cardReply({ card: "<id>", ask: "<ask id>", body })`, never only in its
  own thread, and keeps the card's gate open. The card resolves when the user
  then picks an answer, the ticket sends the worker the card relays its
  answer with `wf.reply({ ask: "<ask id>", body })`, the gate is cleared or
  superseded, or the ticket hands off. A card holds at most 20 questions.
- **Reviving a card.** When a reply that inspan sent as an answer ("The
  user says <text> about <id>") is really a question, the card has closed.
  The ticket, or the worker the card relays, answers it with
  `wf.reviveCard("<id>", { answer })`, never only in its own thread. The
  card returns to the board with the same buttons, the user's text as an
  asked question with that answer under it, and the earlier resolution
  reads `revived: <text>`. Only a card answered within 24 hours, whose
  gate is still open, can be revived. Card ids are reused, so when two
  answered cards with that id qualify, `msg` (the reply's header handle)
  picks one.
- **Questions.** The ask box starts a throwaway thread that reads the board
  with `wf.board({ parent: "board", all: true })`, `wf.cards({ all: true })`
  and `wf.feed()`, writes the answer onto the page, and is archived.

### Jira map runs

A Jira map is an ordinary Jira Task whose description lists child Tasks that
confirm the map as their parent. Paste its key (`PROJ-1`) or browse URL
(`https://jira.acme.example/jira/browse/PROJ-1`) into Launch once to preview,
approve and run its children in dependency order while the map's own ticket
watches the run.

- **Routing and permissions.** Map the Jira project key in `trackers.jira` to
  `{ project, site, terminal? }` (including any context path such as
  `jira.acme.example/jira`). For Launch to offer the run itself, the site needs
  a `trackers.sites.<site>` entry with view and JQL search permission on the
  map's project, because Launch reads before a watcher thread exists. The entry
  names either a Jira CLI (`cli`, `config`, distinct `login` per site) or an
  MCP upstream (`upstream`, `adapter: "mcp-atlassian"`). Through an upstream,
  Launch, discovery, preview, start and refreshes ask no agent, every read is
  live, and a failure names the upstream. `inspan doctor` checks it. On a connector-only site (no
  `trackers.sites` entry), Launch, `wf.flow.preview` and `wf.flow.start` never
  issue connector requests themselves, so a cold paste opens a plain ticket
  with an unread reason unless connector answers from the last 5 minutes are
  already stored. That ticket then discovers the map (next item). An active
  run's background refresh asks its open watcher thread the same way. Both
  send `Jira read request` and `Jira search request` wakes, answered with
  `wf.jira.answer` under the same view and JQL search permissions. Inspan
  holds no Jira
  token and writes nothing to Jira without tracker approvals. List any GitLab
  host that delivers those tickets under `forges` and sign `glab` in there.
- **Discovery.** `wf.flow.discover({ epic })` reads the map on behalf of the
  calling thread, which must be the open board ticket whose issue is the map.
  What the service can't read becomes a request to that thread. It returns
  `status` (`waiting`, `incomplete` or `complete`), `asked`, `failed`, `read`,
  `membershipConfirmed` and `next`, the call to make now. Answer the requests
  and call it again until it is `complete`, then preview: the map comes first,
  then its backlink search and listed children, then children only the search
  found. When the map and all its children are on sites bound to an upstream,
  one call reads it all. `retry: true` asks a connector again for failed,
  refused and partial answers, which are otherwise served for 5 minutes.
  Discovery starts nothing, offers nothing and approves nothing. When an approval comes after the answers
  expired, discover again, then start with the approved `membership`.
- **Matching map and child.** Copyable map (`PROJ-1`, Task, summary
  `Map: Roll out widgets pipeline`) and matching child (`PROJ-8`, Task, summary
  `Task G: Verify end-to-end flow`):

```text
Coordinate the eight widgets rollout tasks.

h2. Children
* [PROJ-2|https://jira.acme.example/jira/browse/PROJ-2] - Task A: Prepare schema
* [PROJ-3|https://jira.acme.example/jira/browse/PROJ-3] - Task B: Add pipeline hook
* [PROJ-4|https://jira.acme.example/jira/browse/PROJ-4] - Task C: Migrate storage
* [PROJ-5|https://jira.acme.example/jira/browse/PROJ-5] - Task D: Wire ingest
* [PROJ-6|https://jira.acme.example/jira/browse/PROJ-6] - Task E: Wire transform
* [PROJ-7|https://jira.acme.example/jira/browse/PROJ-7] - Task F: Wire publish
* [PROJ-8|https://jira.acme.example/jira/browse/PROJ-8] - Task G: Verify end-to-end flow
* [PROJ-9|https://jira.acme.example/jira/browse/PROJ-9] - Task H: Cut over traffic
```

```text
Deliver Task G: Verify end-to-end flow in the mapped GitLab repository.

h2. Flow
* Parent: [PROJ-1|https://jira.acme.example/jira/browse/PROJ-1]
* Blocked by: [PROJ-5|https://jira.acme.example/jira/browse/PROJ-5], [PROJ-6|https://jira.acme.example/jira/browse/PROJ-6], [PROJ-7|https://jira.acme.example/jira/browse/PROJ-7]
* Track: widgets-rollout
* Priority: medium
```

  Use `* Blocked by: none` on root children (`PROJ-2` and `PROJ-3`).
- **Expected preview and start.** `wf.flow.preview({ epic: "PROJ-1" })` and the
  browse URL return the same canonical `target`, `membership` (`sha256:...`),
  `verdict: "complete"`, `membershipConfirmed: true`, `children: 8`, `slots`,
  `free`, `start`, `wait`, `skipped` and `problems`. For the eight Tasks above
  with `flow.maxTickets: 2` (`PROJ-4` on `PROJ-2`; `PROJ-5`, `PROJ-6` and
  `PROJ-7` on `PROJ-3`; `PROJ-8` on `PROJ-5`, `PROJ-6` and `PROJ-7`; `PROJ-9`
  on `PROJ-8`), preview reports `slots: 2`, `free: 2`, `start: [PROJ-2, PROJ-3]`,
  six `wait` entries holding all 8 exact dependency edges, `skipped: []` and
  `problems: []`. Approving `"start run"` on the Launch offer card or calling
  `wf.flow.start({ epic, membership })` starts the run and launches only
  `PROJ-2` and `PROJ-3` while the watcher takes no slot. Each child frees its
  dependents only once Jira reports a terminal delivered status and its board
  ticket has closed.
- **Recovery.** Active map runs persist their refresh graph and per-child
  launch intents across service restarts, so no child launches twice. A failed
  map root read (HTTP 401/403 or unreachable) drops the cached planning graph,
  holds all launches and never finishes the run prematurely; a partial refresh
  (such as denied backlink search while the map root still reads) prevents
  premature completion and skips unreadable children while still letting ready
  approved children whose own reads succeed launch. Once access returns, the
  run resumes normal dispatch and completion after a successful refresh (on a
  connector-only site, a stored `401`/`403` denial from `wf.jira.answer` has a
  5-minute freshness window before the watcher is asked for a fresh connector
  answer again, though a child's ticket closing, a post-close refresh or the
  watcher's `wf.flow.discover` with `retry: true` can expire it sooner). On
  partial reads or membership drift, run `wf.flow.preview` again and start with the fresh
  `membership`. Settle a `stalled` or `launchFailed` child with
  `wf.flow.retry({ run, child })` or `wf.flow.drop({ run, child })`, or
  transition it directly in Jira. Use `wf.flow.pause`, `wf.flow.resume` and
  `wf.flow.cancel` to control the run; when the last approved child delivers in
  Jira and its ticket closes, a post-close refresh completes the run and sends
  the watcher one final report linking every child's Jira URL and outcome (if a
  large report exceeds `replyCap`, its handle stays backed by the run's
  persisted outcomes even after older messages prune; because `execute` caps
  serialized outputs at 24,000 bytes and multi-byte characters or JSON escaping
  expand string lengths, read fixed Unicode code-point chunks such as
  `const chars = Array.from((await wf.show("<handle>")).body); return { total: chars.length, chunk: chars.slice(0, 3000).join("") }`
  advancing the offset by 3,000 until `total`, using the handle from the wake's
  `full: wf.show(...)` footer).

## Per role

**Ticket.** Join from the brief, or `wf.init({ role: "ticket" })` when the
brief has no link block, send gates, blockers and the handoff to the
board with `wf.send`, and progress as notes. Resume step: `wf.board()` for
this work's workers. Look up `wf.slot("delivery", { files? })` and `wf.slot("models")`
when each step needs them, and `wf.renewal({ output })` when a deploy-watch
command fails. Hand a worker its next PR's context through shared memory
instead of pasting it:

```js
async () => {
  await mem.ns("work:widgets#41").set("handoff:pr1", handoffText);
  return "stored";
}
```

and the next worker reads it with
`(await mem.ns("work:widgets#41").get("handoff:pr1"))`.

A ticket merges every PR on GitHub or a tracked GitLab host (below) with
`wf.merge`, never with `gh pr merge`, `glab mr merge`, or T3's own merge
button or PR action: on a repo with a
merge queue, T3 turns on auto-merge, and a PR whose checks have already
passed never joins the queue. `wf.merge` reads per PR whether the repo has a
queue (a merge train on GitLab), so no skill or config lists those repos.
Its merge gate names the approved head (`head <sha>`), and the board holds
the approval to that head. After a `queued` or `waiting` outcome the ticket
polls nothing: the board's reconcile wakes it when the PR merges, closes or
leaves the queue, as inspan-ticket's "The merge wait" says.

`wf.pr`, `wf.merge` and the reconcile cover GitHub and every GitLab host
listed under `forges` in inspan's config, where `repo` is
`<host>/<full path>` (or the merge request's URL) and `pr` is the merge
request's `iid`. `inspan config get forges` shows the list. To add a host, run
`inspan config set 'forges."gitlab.acme.example"' '{"kind": "gitlab", "cli": "glab"}'`
and sign `glab` in to it as the user the service runs as. On any other host
inspan follows nothing, so the ticket watches the merge itself and the worker
reports its merge request with `wf.send`, as their skills say.

**Worker.** Join from the brief, send routine progress as notes, report
its PR's opening, new heads and readiness with `wf.pr` (on a forge inspan
does not track, as an `event` naming `head <sha>`), and send the handoff at
the end. Look up `wf.slot("review")`
before opening the PR, `wf.slot("passes")` in Publishing, and
`wf.renewal({ output })` when a command fails. It never merges. On a
`[inspan nudge`, run the resume step, then send a note, open a gate, or hand
off.

**An overseer thread** (only when the user asks for one in chat) keeps its
waiting list in the service: on a `gate`, `wf.waiting.add({ text, from,
link })` and show the user the action line with its id; on the user's
answer, `wf.reply` to the ticket and `wf.waiting.resolve(id)`. Status
questions go through `wf.board()` and `wf.inbox()`, never `t3_thread_read`.

## When the service is down

When `execute` or `inspan exec -` cannot reach the service, stop and tell the
user once: **ACTION NEEDED:** start the code-mode service, here:
`systemctl --user start inspan` (macOS:
`launchctl kickstart gui/$(id -u)/com.ottoops.inspan`, or when the agent
is not loaded,
`launchctl enable gui/$(id -u)/com.ottoops.inspan && launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/com.ottoops.inspan.plist`;
Windows:
`Enable-ScheduledTask inspan; Start-ScheduledTask inspan`). An install that
`inspan update` has not moved yet still runs the service as `t3-codemode`
(`com.ottoops.t3-codemode` on macOS); start that name when `inspan` is not
found.

When `wf.slot` or `wf.renewal` fails with an unknown-method error, the
running binary is older than these skills. Stop and tell the user once:
**ACTION NEEDED:** update inspan so the service matches these skills, here:
`inspan update`.

## Installing inspan

`inspan` is required for the T3 workflow. Install only after the user says
yes: it adds a per-user service (a systemd user unit, a launchd agent, or a
Windows logon task) and registers the MCP server for Claude Code and any T3
Antigravity profiles. Adding `inspan` to an Antigravity profile's
`config/mcp_config.json` stops T3 Code from using Antigravity as its system
text-generation model, while Antigravity agent threads continue to work.

1. **Release first.** The installer downloads the latest release, checks it
   against `SHA256SUMS`, installs `inspan` and its service, and registers the
   MCP server:
   - Linux or macOS: fetch
     https://raw.githubusercontent.com/OttoOps/inspan/main/deploy/install.sh
     and run `bash install.sh`.
   - Windows: fetch `deploy/install.ps1` from the same place and run
     `powershell -ExecutionPolicy Bypass -File install.ps1`.
   - On macOS, run it from a GUI login. Over SSH alone, add `--files-only`
     and have the user run the `launchctl` command it prints after logging in.
   - With no terminal to ask on, it also installs the workflow skills with
     `inspan skills install`, and replaces an `npx skills` or copied install
     with `inspan skills install --take-over`. Pass `--no-workflow`
     (`-NoWorkflow`) only when the user says to leave the skills alone.
   - To update later, run `inspan update` or the installer again. Both bring
     the skills inspan installed to the new release.
2. **No release yet, or an unsupported machine** (the installer says so):
   build from source on Linux or macOS.
   - Check `rustc --version` reports 1.95 or newer. If Rust is missing or
     older, ask the user to install or update it through rustup, and stop
     until they have.
   - Clone https://github.com/OttoOps/inspan, or `git pull` in an
     existing checkout.
   - Run `deploy/install.sh --from-source` there. The build takes a few
     minutes, so run it in the background.
3. **Verify.** `curl -s http://127.0.0.1:47731/healthz` must show
   `"connected": true` under `t3` (Windows:
   `(Invoke-RestMethod http://127.0.0.1:47731/healthz).t3.connected` must be
   `True`). For Codex, check `codex mcp get inspan` shows stdio. On older T3
   builds without per-thread MCP identity use `inspan exec -`. For Claude
   Code, run `claude mcp get inspan` from the project directory where the
   next thread will run, because project-scope MCP entries override
   user-scope ones: it must show an HTTP entry for
   `http://127.0.0.1:47731/mcp` with the `X-T3-Thread` and
   `X-T3-Config-Dir` headers. When the installer printed the
   `claude mcp add` command instead, run it first. When an older `inspan` or `t3cm`
   entry points elsewhere, ask the user before replacing it.
4. **Tell the user** Claude Code loads MCP tools at session start, so new
   Claude sessions use `mcp__inspan__execute` directly, and sessions without that tool use
   `inspan exec -`. The board is at http://127.0.0.1:47731/.
