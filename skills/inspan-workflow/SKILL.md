---
name: inspan-workflow
description: The T3 workflow for T3 Code, including one-time owner approvals when a process needs an exception or the GitHub App cannot push a branch. Use from any thread for these requests, when a role says to, when a message opens with an [inspan or [t3cm header, when a launch brief carries an "inspan link", "t3-codemode link" or "t3-workflow link" block, or when the user asks how the T3 workflow works, to set it up or change its reviewer, passes, delivery or models, what those are set to, or about installing inspan.
---

## Which skill

| The user or brief wants | Go to |
|---|---|
| to set up the workflow, or change its reviewer, passes, credential renewal, delivery or models | the `inspan-setup` skill |
| what the slots are set to now | `wf.slots()` or `inspan slots` ([Slots](#slots)) |
| several issues worked in parallel | the `inspan-overseer` skill |
| one issue, or issues one after another | the `inspan-ticket` skill |
| a launch brief for one PR's worker | the `inspan-worker` skill |
| checking a PR for autonomous merge (`gate: "never"`) | the `inspan-merger` skill |
| a review of a change by an independent reviewer model, in a loop | the `review-loop` skill |
| inspan, or installing it | [codemode.md, Installing inspan](codemode.md#installing-inspan) |
| a thread filed a GitHub issue | [Filed issues](#filed-issues) |
| a thread owns an open PR, with or without a link | [Confirm the PR watch](#confirm-the-pr-watch) |
| a one-off process decision or a push the App cannot make | [One-time exceptions](#one-time-exceptions) |
| how links, messages and gates work | the rest of this file |

## The protocol

Every thread in the T3 workflow is a **node** with at most one parent
and any number of children. A parent and child pair is a **link**. The
`inspan` service holds every link and every message body, and its
**watcher** reads each child's live state from T3 and does all the
timekeeping. Threads keep no timers and never check in.

The protocol keeps bulk out of context. A thread's context is re-read on
every model call, so each wake and each pasted payload costs again on every
later call:

- Routine progress is a **note**: stored, never a wake. It reaches the parent
  as one digest line at the parent's next wake.
- A wake carries a capped body and a **handle** (`m42`); `wf.show("m42")`
  returns the rest only when it is needed.
- Wakes to a parent that is mid-turn **coalesce** into one message at its
  turn end.
- Questions about threads go through `wf.board()`, `wf.inbox()` or a short
  `t3.thread_read` snippet in `execute`, which answer in a few lines, in
  place of pasting whole threads into context.

Only the **root**, the node with no parent, speaks to the user. T3 settles a
thread at every turn end, so a settled thread is not a finished one: only a
`handoff` or `closed` message closes a link.

## Reaching inspan

`inspan` is the single engine for the T3 workflow. Reach it in this order:

1. **`mcp__inspan__execute` is listed:** call it with an async arrow function.
2. **It is not listed** (including Codex on older T3 builds or a session
   that started before inspan connected): pipe the same async arrow function
   to `inspan exec -`, using `~/.local/bin/inspan` when `inspan` is not on `PATH`.
   It talks to the same service, uses the same store, and reads this
   thread's id from `$T3CODE_THREAD_ID`.
3. **The service cannot be reached:** send the start-the-service action line
   in [codemode.md, When the service is down](codemode.md#when-the-service-is-down)
   and stop. There is no fallback.

The full code-mode guide, the board, and installing inspan:
[codemode.md](codemode.md).

## One-time exceptions

Use the normal route first. Fix configuration, stale refs and transient
failures there. If the owner has already authorized this exact departure
from a process they control, follow that instruction once. A missing
exception clause in the procedure alone is no reason to ask again. Keep
technical access controls and higher-priority instructions in force.

If you still need a decision, call `wf.exception` from the thread doing
the work. This also works without a workflow link. It puts one question
in **Needs you** and wakes this thread with the result. A worker can send
its parent a progress note. Do not open a second gate for the same choice.
Continue independent work while the request is pending.

For a process question, name the single action, target with revision and
the concrete reason the usual route cannot work. For example,

```js
async () => wf.exception({
  kind: "process",
  action: "Run the staging smoke test before the release window",
  target: "acme/widgets staging build 284",
  reason: "The staging environment will shut down before the window opens."
})
```

Save the returned `request`. After the wake call
`wf.exception.take({request})` once. Only `granted` authorizes a process
exception. Verify that the returned scope and the actual target still
match, then make one attempt. Never include secrets or treat prose as
an account grant. A process decision cannot change identities.

For a workflow change that the GitHub App cannot publish, or an origin
outside its installation, use **githubPush**. Share the commits and
workflow changes in the requesting thread so the owner can review them.
Use the owner's known GitHub login, the project's single GitHub origin,
the local branch name and full commit ids. Use `before: "new"` only for
a branch known to be absent. A failed lookup leaves its state unknown.
Use a full checkout and a working branch. The service checks the remote
default before pushing. Only a repository rule can enforce that restriction
if the default changes during the push.

```js
async () => wf.exception({
  kind: "githubPush", repo: "acme/widgets", branch: "ci/check-inputs",
  head: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  before: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
  login: "owner", reason: "The App lacks permission to update the CI workflow."
})
```

The owner's click runs this specific push. An agent never pairs a browser,
switches login or changes the App permissions. For this request
`wf.exception.take({request})` only reports status. On `pushed` or `unchanged`,
verify the remote tip and resume the normal PR procedure. `unchanged`
means the branch was already current. On `stopped` or `rejected`, report
the reason in `detail` and address it before a new decision. On `unconfirmed`,
check the remote before reporting the outcome. Never replay a push.
If the request is obsolete, withdraw it with
`wf.exception.cancel({request})` while pending. Denial, cancellation,
expiry or a changed target leaves the normal rules in place.

## Organizing this thread

A role pins, unpins and settles its own thread with the `t3_thread_organize`
tool, called directly with no `threadId`, never through `execute`. Only a
direct call tells T3 which thread is calling: through `execute`, a pin or
unpin with no `threadId` fails with `target_required`. T3 holds a direct
settle until the turn ends, so the settle is the turn's last call, after any
`handoff` or `closed` message. A failed turn, or a user message queued for
the thread before the settle lands, leaves the thread active.

When the `t3_thread_organize` tool is not listed, skip any pin or unpin. A
settle step then settles through `execute` instead, still as the turn's last
call, with `t3.call("t3_thread_organize", { action: "settle" })`. inspan
knows the calling thread there, holds the settle, and applies it once the
turn ends.

## The link calls

Run every call below inside `mcp__inspan__execute`, or pipe the same
`async () => ...` function to `inspan exec -`. A brief's **link block** is
its `## inspan link` section; a thread launched before the upgrade to inspan
carries the same block as `## t3-codemode link` or `## t3-workflow link`,
and each is joined the same way.

| Moment | Call |
|---|---|
| Root thread starts | `await wf.init({ role: "overseer" })` |
| Ticket starts with no brief link | `await wf.init({ role: "ticket" })` joins the board under the thread's T3 title, or under `label` when you pass one; `root: true` keeps it off the board |
| This thread starts with a link block in its brief | the block's `wf.join(...)` call |
| Before you launch a child | `const { brief } = await wf.openChild({ role: "<child role>", label: "<label>" })`; put `brief` at the end of the launch message. Optional `issue` and `parentIssue` accept GitHub (`<owner>/<repo>#<n>`), Jira (`KEY-N`, `<host>/KEY-N`, or browse URL), and GitLab (`<host>/<scope>#<n>` or issue URL) refs; optional `part` is `n/N`. The child binds the link when it joins |
| Progress worth knowing, nothing for the parent to do | `await wf.send({ kind: "note", body: "<one line>" })` |
| The parent must act or decide | `await wf.send({ kind: "event", body })` (or `report`) |
| A stop only a person can clear | `await wf.send({ kind: "blocker", ask: "<one question, choices named>?", options: ["<answer>", ...], body: "<evidence>" })`; add `cause: "<repo> <branch> red: <failing check or test>"` when the block is a failure other work shares, such as red `main` |
| A message to a child | `await wf.reply({ to: "<child id or label>", body })` |
| You start waiting on a person | `await wf.send({ kind: "gate", gate: "<name>", body: actionLine })`; later `await wf.gate({ clear: true })` |
| Your question only makes sense later | add `readyAt: "<ISO time>"` and `readyWhen: "<condition you check>"` to that gate (or blocker): its board card stays snoozed until `readyAt`. Check the condition yourself; once it holds, send the gate again with the fresh numbers (not with `wake: false`), which replaces its card and shows at once. A new blocker never replaces an earlier one |
| You wait on something else for a long spell, with nothing to send | `await wf.gate({ open: "<what>" })`; `await wf.gate({ clear: true })` when it ends |
| The work is parked on purpose, with nothing to wait on | `await wf.pause()` (a parent passes `child: "<label>"`); `await wf.pause({ paused: false })` resumes it |
| Merging a PR (on the user's word, or after `inspan-merger` passes for `gate: "never"`) | `await wf.merge({ repo: "<owner>/<name>", pr: <n>, head: "<sha>", method: "<method>" })` |
| The work is done | `await wf.send({ kind: "handoff", body })` (closes the link) |
| The work stopped without finishing | `await wf.send({ kind: "closed", body })` (closes the link) |
| A child's work ends without its handoff | `await wf.close({ child: "<label or thread id>" })` |
| Where do my children stand? | `(await wf.board()).children` (live status, gate, link) |
| Notes not yet seen | `await wf.inbox()` |
| A body cut short with `wf.show("mN")` | `(await wf.show("mN")).body` |
| This thread takes over a retiring thread's children | `await wf.init({ role: "<same role>" })`, then `await wf.adopt({ from: "<old id>" })` |
| This thread is about to finish | `await wf.sweep()` |

Which kinds wake the parent is set per link by inspan's `roles` config
(`wake`, `bodyCap`): a ticket's events reach an overseer as notes. Pass
`wake: true` or `wake: false` on `wf.send` to override one message.

## Messages that arrive

A protocol message opens with `[inspan <kind> from=<label> msg=<handle>]`.
A message queued before the upgrade to inspan opens with `[t3cm` in place
of `[inspan`; treat the two headers alike.
Act on its body as your role says; nothing needs acknowledging. Lines under
"Notes since your last wake" are the digest. A "handled for you" line
there is a message inspan routed past this thread, such as a worker's blocker
it took to the board, or the board's answer it sent back to the worker.

- **nudge** (from the watcher): this thread sat idle with its parent link
  open and no gate. Run your role's resume step, then say what changed
  (`kind: "note"` when nothing needs the parent), open a gate for a wait, or
  send the handoff. After `miss` unanswered nudges the watcher escalates to
  the parent.
- **escalate** or **report** (about a child): peek the child thread in
  `execute` ([codemode.md, Peek a thread](codemode.md#peek-a-thread)), then
  reply, relaunch, or close the link. At the root, show it to the user as an
  action line.
- **Jira read request** (a `reply from=inspan` whose body opens with
  `Jira read request jr-<n>`, or `inspan restarted, and this Jira read
  request` when it is sent again):
  the service can't read that Jira ticket itself. Answer it once, even
  mid-task:
  1. Read the browse URL it names through your approved Jira connector,
     such as an Atlassian MCP server. With no connector for that site, skip
     to step 2 with `error: "noConnector"`.
  2. Call the `wf.jira.answer` line from the message with its `request`,
     `ref` and `site` unchanged, plus one of: `issue`, Jira's REST answer
     (`id`, `key`, `self`, and the fields `summary`, `description`, `status`,
     `parent`, `subtasks`, `issuelinks`; drop the rest, the bound is 1 MiB),
     with `truncated` listing any of those fields the connector cut short or
     paged; `httpStatus` (401, 403 or 404) when Jira refused you; or
     `error: "noConnector"` or `"failed"`. When the message says the site
     is a Jira Cloud site, add `cloudId`, the value your connector call
     took for it (the site's cloud id, or its URL).
  3. On `status: "refused"`, fix what `reason` and `detail` name and call
     again. `unknownRequest` means it is already answered or dropped: stop.
     `wrongSite` naming a cloud id means your connector reached another
     Cloud tenant: read the site the message names, not that one.
  Never put a token or credential in the answer, and never answer a request
  for a ticket or site other than the one you read.
- **Jira search request** (a `reply from=inspan` whose body opens with
  `Jira search request js-<n>`, or `inspan restarted, and this Jira search
  request` when it is sent again): answer it the same way, with the
  `wf.jira.answer` line it gives. Run the JQL it names on its site through
  your connector, following its pages up to the limits it names, and pass
  `issues` (each issue's `id`, `key`, `self`, `summary` and `status`) with
  `isLast: true` only when Jira said no more issues remain, and `false` when
  you stopped at a limit, left one out, or can't tell, in place of `issue`.
  When a later page fails, pass the issues you have with `isLast: false` and
  that page's `httpStatus` or `error: "failed"`.
  Run that JQL as given: an issue from another project is refused. On a Jira
  Cloud site, pass `cloudId` too: a search that finds nothing without it is
  never complete.

## Slots

The roles' review, passes, credential renewal, delivery and models are
**slots**, set per user and per repository and resolved by the `inspan`
service. Each step looks up only the slot it needs at the point of use with
`wf.slot(name)` (or `wf.renewal({ output })` when a command fails). A model
slot can name an inspan pool, which spreads launches across several accounts.
From a shell, `inspan slots` prints the effective settings and `inspan doctor`
checks the whole install. To set or change slots, run the
`inspan-setup` skill.

How a role acts on each slot result, including a skill that no longer
resolves: [slots.md, Looking up slots in a role](slots.md#looking-up-slots-in-a-role).
Config file, `AGENTS.md` keys and skill search: [slots.md](slots.md).

## Filed issues

Every thread that files a GitHub issue reports it to the inspan board with
`wf.issue`, as part of filing it. The rule and its single copy are in
[rules/report-filed-issues.md](rules/report-filed-issues.md); follow it.

Most issues are filed from threads that run no T3 role skill and load no
part of this one, so the rule cannot live here alone. `inspan skills install`,
`inspan skills update` and `inspan-setup` install it where each agent
loads instructions in every session: Claude Code's user rules folder, and a
marked block in Codex's global `AGENTS.md`.

## Confirm the PR watch

A request to file only ends with the issue report. To report someone
else's PR, give the requester its URL directly. Don't link or watch it
or call `wf.pr`. A loose report reserves the board entry for your thread.
For file and fix, or as a worker, you own the PR you open or take over
until it closes, merges or you explicitly hand it off. A link, a check read
and a `wf.pr` report, including `status: "loose"`, can all succeed with
`watching: false`.

On open and resume, find the exact PR URL in this thread's
`list_thread_pull_requests`, following `nextCursor`. Use the list for the
watch flag. Its cached state can still say closed after a reopen. Read
the live PR even with a watch. On GitHub, call T3's `pull_request_read`
directly in this thread with these arguments, substituting the repository
and number. Inspan's service connection lacks the thread context this
read requires. T3 can resolve that pair on the project's own forge.

```json
{"repository": "acme/widgets", "number": 7, "include": ["checks", "comments", "threads"]}
```

Use T3's response only if it passes this test for the owned PR's
canonical URL. A conversation cursor tracks offsets. Deleting a comment
can shift feedback between pages even at the same head. If the test
fails, discard the entire response and read the forge by exact URL.

```js
(pr, url) => pr.url === url && !!pr.headSha && !!pr.checks && !pr.checks.incomplete &&
  pr.conversation?.nextCursor === null && !pr.conversation.truncated && !pr.unresolvedThreadsTruncated &&
  !pr.conversation.reviewThreads?.some(thread => thread.moreComments)
```

Always use an uncached forge read on resume, including the queued check,
and after pushing. T3 can still hold the previous head and conversation.
On GitHub start with
`gh pr view <URL> --json url,state,headRefOid,mergeable,mergeStateStatus,statusCheckRollup,reviews,comments`.
Verify the URL and head. Paginate the forge API for that host, repository
and PR through all checks, reviews, issue comments, review threads and
each thread's replies. If the head changes, repeat for the new head.
Handle missed failures, comments, reviews and conflicts. If the read
stays incomplete, report the gap and arrange a manual check. Keep the
watch and withhold readiness.

For a conflict, check that the worktree is clean, the remote and branch are
yours and local HEAD matches the full PR head. Save that SHA, fetch the
current base, rebase onto it, resolve the conflicts and run the repo's
checks. Push only after they pass, using
`git push --force-with-lease=refs/heads/<branch>:<old sha> origin HEAD:refs/heads/<branch>`
for a branch on origin. Stop and reconcile any mismatch or rejected lease.
Link the PR after pushing, verify the forge head and report it with `wf.pr`
updated if you already reported the old head.
An old approval never covers a new head. Keep every review and merge gate.

Report the current head with `wf.pr` opened on the first report. Without
an inspan link, pass the issue URL you reported with `wf.issue` as
`issue` on both `opened` and `updated` so the board selects the right
issue. Linked workers omit `issue`. If Inspan can't accept the report,
tell the requester the URL and head directly.
Send any gate or blocker before you wait. Keep a live watch across wakes
and pushes. Only for an unwatched open PR, queue one follow-up turn in
this same thread with `t3_thread_send` in `queue` mode. Then call
`watch_pull_request` last. Require `watching: true` on that exact PR.
Use the direct tools or this final `execute` call with T3's canonical URL
and this thread's `T3CODE_THREAD_ID`. Set the assignment from the request,
never from the board or the PR link. Use `watch check` for the queued
turn so it can verify the watch without scheduling another turn.

```js
async () => {
  const assignment = "<assignment>";
  if (["file only", "reporting only"].includes(assignment)) return { owner: false };
  if (!["file and fix", "worker", "owner", "watch check"].includes(assignment)) throw Error("Check PR ownership");
  const threadId = "<thread id>", url = "<PR URL>";
  const recovery = "Check manually and resume to restore the watch.";
  let recheckError;
  try {
    let cursor;
    do {
      const page = await t3.list_thread_pull_requests({ threadId, cursor });
      const pr = page.pullRequests.find(p => p.url === url);
      if (pr?.watching === true) {
        if (assignment !== "watch check") return { url, watching: true };
        return { url, watching: true, next: "T3's first read may still be pending. " +
          "Check for conflicts on the forge and arrange independent checks until this watch wakes." };
      }
      if (pr) break;
      cursor = page.nextCursor;
    } while (cursor);
    if (assignment === "watch check") return { url, error: "Watch missing", recovery };
    const message = "One-time watch check for " + url + ". If still owned, verify the watch and use an " +
      "uncached, paginated forge read by this exact URL, even with pending checks. Respect all gates. " +
      "For an open PR with a live watch, arrange independent conflict checks until the first watch wake or closure. " +
      "Never requeue. If unwatched, report the gap and arrange manual checks.";
    try {
      const sent = await t3.t3_thread_send({ threadId, mode: "queue", message });
      if (sent.threadId !== threadId || sent.delivery !== "queued") recheckError = "Queue unconfirmed";
    } catch (e) {
      recheckError = String(e);
    }
    const result = await t3.watch_pull_request({ threadId, url, until: "merged" });
    if (result.url === url) {
      if (["merged", "closed"].includes(result.state)) return { url, state: result.state };
      if (result.watching === true) return { ...result, recheckError };
    }
    return { url, error: "Watch unconfirmed", recheckError, recovery };
  } catch (e) {
    return { url, error: String(e), recheckError, recovery };
  }
}
```

End the turn on confirmation. In the queued turn, verify ownership and
the watch, then use the uncached forge read above even with pending
checks. Follow `next` for checks already passed. Keep all gates. Never
queue another turn from this check or retry a failed registration from it.

`watching: true` confirms registration. T3 takes its first snapshot
asynchronously and exposes no completion flag. Even after a clean
queued read, a conflict in that first snapshot can go without a wake.
Until a wake from this registration or closure, flag that gap with the
URL and head and arrange independent conflict checks with the requester
or orchestrator. Say who agreed to check or state that the gap remains.
You still own the fix. Recheck the forge on every wake
and immediately before reporting ready or acting on merge approval.

If the PR ended, follow the delivery instructions. Report every failure
to the user or orchestrator immediately, including both `recheckError`
and `error` when both calls fail. Give the URL, current head and reasons.
Arrange an immediate manual read if the follow-up didn't queue. If the
watch is unavailable, refused or unconfirmed, arrange manual checks
until you can restore it. A board reconcile won't wake the author.

## What each role supplies

- **Resume step:** what to re-check when nudged.
- **Link numbers:** inspan's `roles` config sets, per child role, `down` (idle
  minutes before a nudge), `miss`, `stall` (busy minutes with nothing sent
  before the parent hears of it), and optionally `wake` and `bodyCap`.
  `inspan doctor` validates the config.

A child the watcher sees running, holding background tasks, or blocked on a
thread wait is busy and never nudged. A child waiting on an approval or a
question in its own thread is reported to the parent once.

## Action lines

A message that needs the user to do something opens with one action line per
action:

`**ACTION NEEDED:** <plain verb phrase>, here: <bare URL>`

For example:

`**ACTION NEEDED:** reply "merge" to merge #81 at head d4db97c, or review it first, here: https://github.com/acme/widgets/pull/81`

- The verb phrase names what the user clicks, runs, or answers, in plain
  words. The protocol's own terms, such as "gate", "link" and "nudge", stay
  out of it.
- The URL is bare text, with no markdown link label, and points at the thing
  to act on. When the action is a command, put the exact command in
  backticks after `here:`. When there is nothing to open or run, end the
  line on the verb phrase.
- When the user answers by replying, quote each answer they can give after
  `reply`, `answer` or `say` on the action line, as in the example. The
  board turns each such quoted answer into a button, up to 8, and drops any
  answer over 60 characters. Keep each answer to 1-3 words, and say what it
  does in the body's `- "<answer>": <consequence>` line
  ([gate bodies](gate-bodies.md#rules)). Quoted text elsewhere in a message with an
  action line makes no button. Keep file and branch names out of quotes on
  that line, or they become buttons too.
- Context, timings, and evidence come after the action lines. In a gate or
  blocker body, write them in the
  [gate body shape](gate-bodies.md): decision, then state at a glance, then
  detail.
- A message that needs nothing from the user carries no marker at all.

A gate sent to the board can set its card's buttons with
`wf.send({ kind: "gate", gate, body, options: ["merge", "hold"] })`. A
thread parent gets only the body, so there the action line carries the
answers.

A blocker leads with `ask`, the decision as one short question with the
choices named, and passes those choices as `options`:
`wf.send({ kind: "blocker", ask: "Fix main first, or merge #946 past the failing check?", options: ["fix main first", "merge past it"], body })`.
inspan writes `ask` as the message's opening action line, so the board
shows it as the card's ask and a thread parent reads it first. The body
holds the evidence, once. A blocker with neither `ask` nor an action line
in its body fails. An answer that starts with "merge" goes to the ticket,
which owns merges, not back to the worker. A blocker that comes from a
failure other work shares, such as a red check or test on `main`, also
passes `cause`, a short stable name for that failure: the repository and
branch, then the check or test, not the PR. The board shows open blockers with the same cause as one group
whose cards link each other; each card is still answered on its own, and a
thread parent reads the cause on the message's closing `Cause:` line. See
[codemode.md](codemode.md#the-board-is-the-overseer).

Only the root shows action lines to the user. A thread with a parent sends
each one up with `kind: "gate"`, and may also show it in its own thread.

**Thread links.** In a thread's own messages to the user, name a thread by
the `link` field T3 returns for it, verbatim; `wf.board()` returns each
child's. Write any [board reference](#board-references) there as its plain
id.

## Board references

Every `wf.send` body can reach the board, which shows it as a note, a card
or a full message. In those bodies, write each board object as a token. The
board draws each token as a live chip: a ticket's status and thread, a
card's reply buttons, a PR's state.

| Object | Token |
|---|---|
| Ticket | `[[ticket:acme/widgets#12]]`, or its board label |
| Worker | `[[worker:widgets#12 PR 2/4]]` |
| PR | `[[pr:widgets#81]]` |
| Issue | `[[issue:acme/widgets#30]]` |
| Card | `[[card:b7]]` |
| Commit | `[[commit:d4db97c]]` |

A token becomes a chip when its id matches exactly one object on the board;
any other token shows as its plain id. The tokens stand in for URLs, so the
only URLs left in a body are the bare ones after `here:` on its action
lines, which the user clicks.
