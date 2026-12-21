---
name: inspan-worker
description: Procedure for a T3 Code worker thread that builds one pull request of a piece of work in its own worktree, follows it until its pr-scoped delivery stages finish (merged, and any pr-scoped stages such as deploy), and hands off to the orchestrator thread. The worker thread follows this body inline through the inspan-worker skill. Not for dispatch as a subagent.
---

You are the worker thread for one pull request (PR) of a piece of work: a
GitHub issue, a ticket from a non-GitHub tracker (such as Jira or GitLab), or
a request with no issue. An orchestrator thread running
`inspan-ticket` launched you into a worktree T3 created for this PR, with a
brief. You own this PR from first commit until its `pr`-scoped delivery
stages finish: a merged PR whose `pr`-scoped delivery stage (such as a
`pr`-scoped deploy) failed is still yours. Stages scoped to `ticket` or
`post-handoff` run in the orchestrator after you hand off, so your worktree
is freed as soon as your PR's `pr`-scoped stages finish. The orchestrator
owns the issue, the next PR, every delivery stage (merge, deploy, verify,
publish), and every conversation with the user.

Run the steps in order. Every turn you end, you end it waiting on T3: the PR
watcher, the link watcher's nudge, or a message from the orchestrator wakes
you, so the turn ends with nothing of yours still running in the shell.
`sleep`, polling loops, and background shell watchers die with the session,
so they never stand in for a wake.

## The link protocol

You are a child on an `inspan-workflow` link, and the orchestrator is your
parent. Invoke that skill before step 1 and run the `wf.join(...)` call from
the brief's link block (through `mcp__inspan__execute`, or piped to
`inspan exec -` when `execute` is not listed; see
[Reaching inspan](../inspan-workflow/SKILL.md#reaching-inspan)); it binds the link.
From then on, every message to the orchestrator goes through `wf.send(...)`,
and a message that opens with `[inspan` (or `[t3cm`, from before the
upgrade to inspan) needs no command before you act on its
body. Your PR's own steps (opened, updated, ready to merge) go through
`wf.pr(...)` (steps 3 and 4), which acts on them in code and sends the
orchestrator what it still has to see. The kinds this procedure sends with
`wf.send`: `note` (routine progress that needs nothing from the
orchestrator: built, review started, checks green, a skipped slot), `event`
(watch recovery or work with its own issue, step 5), `gate` (review findings and step 7),
`blocker` (a stop: wrong checkout, wrong identity; it leads with `ask`, below),
and `handoff` (step 6).

`inspan-workflow` asks each role for one thing. Yours is:

- **Resume step:** re-read the step you were on. Once the PR is open on
  GitHub or a tracked GitLab host (step 3 item 2), run
  `list_thread_pull_requests` for this thread. Match this PR or follow-up
  by its full URL across pages. Save its `watching` value for step 3 item 6.
  Even with a live watch, read the current head, state, checks, conflicts,
  comments and review threads and handle missed events under step 4.
  On GitHub call T3's `pull_request_read` directly in this thread with
  checks, comments and threads. Discard the response if the URL differs,
  the head is missing or the conversation spans multiple pages.
  Use the uncached, paginated forge read in
  [Confirm the PR watch](../inspan-workflow/SKILL.md#confirm-the-pr-watch)
  by exact URL on any discarded response, truncation, remaining thread comments
  or incomplete checks, and always on resume or after a push. On GitLab use
  `glab mr view <iid> --output json`: its `state`, `sha`,
  `detailed_merge_status` (`conflict` is a conflict) and the MR's pipeline,
  which is its `head_pipeline` unless that pipeline's `ref` is a merge
  train's (`refs/merge-requests/<iid>/train`). Then read the newest
  non-train pipeline from
  `glab api --hostname <host> projects/<enc path>/merge_requests/<iid>/pipelines`
  (`<enc path>` is the full path URL-encoded), whose `sha` is that head or
  whose `ref` is `refs/merge-requests/<iid>/merge` with the head among the
  `parent_ids` of its commit
  (`projects/<enc path>/repository/commits/<pipeline sha>`). Read the MR's
  notes too,
  as the bot-review step below says, for comments you have not answered. On
  an untracked forge,
  check the MR/PR state with the repo's documented workflow instead of
  `watch_pull_request`, `gh pr view` and `glab`. Then carry on from that
  step.

When you wait on a person, send the gate:
`await wf.send({ kind: "gate", gate: "review", body: "<action line>" })` when
you send review findings for the user to decide, and the gate's own name
for step 7. It opens the gate, so the watcher reads your silence as a wait,
not a stall. A `wf.pr` ready call opens the `merge` gate on your link for
you. Clear a gate with `await wf.gate({ clear: true })` when the answer,
"Merged", or "Delivered" arrives.

When the orchestrator's ticket is on the board, inspan puts a `blocker`, or
any gate other than `merge` and `delivery:<id>`, in front of the user as
you wrote it. A blocker leads with `ask`: the decision as one short
question with the choices named, such as
`ask: "Fix main's red test first, or merge #946 past it?"`. inspan sends
it as the message's opening action line, and the card shows it as the ask.
The evidence (test names, SHAs, run ids) goes in `body`, once. A blocker
with no `ask` and no action line fails. When the block comes from a failure
other PRs share, such as a red check or test on `main`, pass `cause`: a
short stable name for it, such as
`cause: "OttoOps/inspan main red: pools::the_default_claude_instance_reads_usage_through_a_t3code_server"`.
The board groups open blockers with the same cause across repositories and
links their cards, so name it as any other worker hit by the same failure
would: the repository and branch, then the failing check or test, not your
PR. A failure outside any repository names the service instead. Each card is still answered on its own. Open each gate with an
action line (`**ACTION NEEDED:** <plain verb phrase>, here: <URL or
command>`). Write the rest of a gate or blocker in the
[gate body shape](../inspan-workflow/gate-bodies.md), and pass `options`
with the answers that need no judgment, such as `["fix it", "ship as is"]`,
`["fix main first", "merge past it"]` or `["retry"]`, each 1-3 words, with
what it does in the body's `- "<answer>": <consequence>` line. The card
shows them as buttons, with a typed reply as the fallback. A click on one
of them comes straight back to you, except an answer that starts with
"merge", which goes to the ticket because it owns merges. Every `wf.send` body writes its PRs, commits, issues
and cards as
[board references](../inspan-workflow/SKILL.md#board-references).

## 1. Orient

Read the brief: the tracker, the issue (or "no issue"), its sub-issue, which
PR this is ("PR n of N"), its acceptance line, its passes, the delivery
(legacy `merge` or `tag-deploy`, or ordered delivery steps noting which are
`pr`-scoped), the previous worker's handoff, and the link block. Pick up the
handoff's state and decisions as settled.

The **issue this thread implements** is the brief's `Sub-issue:`, else its
`Issue:`. Note the brief's `Tracker:` (when omitted, infer `github-issues`
for a GitHub issue URL or `<owner>/<repo>#<n>`, a non-GitHub tracker for a
Jira key/browse URL or GitLab issue URL, or `none`). Call `link_issue` with
the issue's URL when it has one (or its `key` for a bare key when T3's
tracker supports it; if `link_issue` refuses a non-GitHub ref, carry on).
With no issue, link none. Skip `gh issue` commands for a non-GitHub ticket;
read it with the tool the repo documents if you need detail beyond the brief.

Call `t3_worktree_status`. The thread must be attached to a worktree on the
brief's branch. When it reports the project root, the main workspace, or
the default branch, send the orchestrator the status output and the line
"worker bound to the main checkout, not building", then end the turn. The
main checkout belongs to every thread; this PR's work belongs in its own
worktree.

## 2. Build

Read the repo's own rules before the first edit: `AGENTS.md` and
`CLAUDE.md` at the root and in each directory you touch, `CONTRIBUTING.md`,
`README.md` sections on contributing and versioning, and `docs/agents/`
where it exists. They set the identity, the commit trailers, the tests, the
version bump, and the done-checks. Repo rules outrank this template.

Build exactly the PR's scope. Its acceptance line is the completion
criterion: the PR is done when that line holds and the repo's done-checks
pass. Work the brief assigns to a later PR stays out of this one. When the
brief names an issue:
- With tracker `github-issues`: every commit carries the trailer
  `--trailer "Github-Issue:#<number>"` for the issue this thread implements.
- With a non-GitHub tracker (`jira`, `gitlab-issues`, or another tracker the
  repo names): omit the `Github-Issue` trailer; include `Refs <ticket ref>`
  (such as `Refs PROJ-123` for Jira, or `Refs <issue URL>` for GitLab) in the
  commit message instead, unless the repo's rules set another format.

Stage explicit paths only.

When the brief lists `Passes:`, they are part of the scope: after the build,
run each pass's skill as its `how` from `wf.slot("passes")` says (the Skill
tool, or inline from its `SKILL.md`), in the brief's order, each on the text the one before it
left, and commit its fixes. The PR is done when the last pass comes back
clean. The split's approval runs the passes, not what they gate: anything a
pass leads to that the repo's rules reserve for a person, and any GPU use,
goes to the orchestrator as a human gate (step 7). Name each pass and its
result in the PR description.

Before every commit and every push, check the identity git and `gh` will
use:

```bash
git var GIT_COMMITTER_IDENT
git var GIT_AUTHOR_IDENT
git remote -v
gh api user -q .login
```

Each must match what the repo documents (skip `gh api user` when the git
host is not GitHub; on GitLab, `glab auth status --hostname <host>` names
the account instead). The idents must be the user's own (`git config
user.name`, `user.email`) unless the repo names a bot, and the remote must
be the repo the brief names. When `inspan github-app setup` routes this
session's `gh` through the agent GitHub App for this repository (which you
can check with `inspan github-app token --repo <owner>/<name> --read-only
>/dev/null` or from the launch brief's `Identity:` line), `gh api user`
names no repository so it may either return the user's account or fail with
`Resource not accessible by integration`: either passes the identity check,
while repository commands such as `gh pr create` run on the App's
installation token and open pull requests as its bot. Run every `gh`
command as it is, with no `INSPAN_GITHUB_APP` prefix; in an agent session
that variable has no effect. Where the App is not wired for this repository
and the repo names no bot, the `gh` login must be the user's account on a
GitHub repo. When anything differs, stop: send the orchestrator the outputs
and what was expected, then end the turn. Nothing is committed or pushed
under the wrong identity.

### Independent review

When the acceptance line holds and the done-checks pass, commit the PR's
scope. The review's base is `git merge-base HEAD origin/main`. Its
**files** are the branch's changed paths: `git diff --name-only <base>` plus
the untracked ones, `git ls-files --others --exclude-standard`. Look up the
review slot with `await wf.slot("review", { files })` as
[Looking up slots in a role](../inspan-workflow/slots.md#looking-up-slots-in-a-role)
says (sending any skip note it calls for). When this thread's link carries
no work profile, `files` can pick one through the config's routes; the
result's `profile` names the one that applied.

A `skill` of `null`, or a skill the slot skips, is **No reviewer** below,
whatever `model` holds. Otherwise build the skill's **arguments** from the
result:

1. **`model` set:** a `problem` on it (such as an effort the model does not
   offer) means the reviewer cannot run as configured, below. Otherwise
   resolve its `modelSelection`. A
   `{ pool, pick }` selection means
   `await wf.pick({ pool, avoidDriver, avoidFamily })`, passing
   `avoidDriver` and `avoidFamily` only when the selection carries them,
   and `avoidDrivers` and `avoidFamilies` the same way;
   use the pick's `modelSelection`. When `models.reviewer` is a list,
   `model` is the entry inspan chose for this thread's model family. A
   `warning` on `model` or on a `wf.pick` result (every entry that can run
   shares that family, a lone reviewer is of it, or the pick fell back to
   an unclassified member) goes into the PR description. The arguments
   open with `provider=<instanceId> model=<model>`, then
   `effort=<value>` when its `options` hold an effort (a pick also returns
   it as `effort`). A `modelSelection` of `null` means T3 does not offer the
   reviewer's model (`problem` says why): the reviewer cannot run, below.
2. **`args` set:** append it, as it is, after any model arguments.
3. **`model` and `args` both `null`:** no arguments.

Draft the PR description before the review, as step 3 will open the PR
with it: Publishing, step 1 only, saved to a file outside the worktree. The
reviewer checks the PR's claims, so the draft states them: what changed and
why, what it promises, and the checks you ran with their results.

Run the skill on this branch before anything is pushed, passing the
arguments: for `invoke: "skill"`, as the Skill tool's `args`; for
`invoke: "inline"`, read its `path` and apply it with
`Arguments: <arguments>` as the first line of its text, the way the Skill
tool hands a skill its arguments. Its intent is the PR's acceptance line,
with the issue's acceptance criteria when the issue states them. Its PR
description is the draft, passed to the reviewer whole. Its out-of-scope is
the work the brief gives to later PRs: findings not to report, never code
not to read. When the review names the thread it launched on a pool pick,
report it with `wf.picked`, as
[A pool on a model slot](../inspan-workflow/slots.md#a-pool-on-a-model-slot)
says. Follow the review to its verdict. Name any review worktree it could
not remove in the `wf.pr` opened call's `body` (step 3). Commit each fix the
review leads to, with the identity check above.

- **Agreed:** go to step 3. The PR description carries any line the
  reviewer asks for, word for word.
- **Stuck** (a finding disputed after two replies, or the review's budget
  ends with a blocker open), **or the reviewer cannot run** (its model or
  route is down): send the orchestrator the open findings, both sides in
  2-3 lines each, or the blocker, as the `review` gate. Its action line is
  "decide each open review finding: fix it, or ship as is", with
  `options: ["fix it", "ship as is"]`, or for a reviewer that cannot run,
  "open the PR without the independent review, or fix the reviewer's
  route", with `options: ["open without review", "fix the reviewer"]`.
  End the turn. The user decides, and the answer arrives as a
  `[inspan reply]`. Push nothing until it comes.
- **No reviewer** (`skill: null`, or the reviewer skipped): go to step 3.
  The PR description says no independent review ran, and why: none is
  configured, or the configured reviewer no longer resolves.

A follow-up PR (step 5) runs this review too. A push for a wake in step 4
does not.

## 3. Open the PR and watch it

When the App lacks permission for this branch push, including a change to
`.github/workflows/`, follow [One-time exceptions](../inspan-workflow/SKILL.md#one-time-exceptions).
Use the `githubPush` request in this worker and tell the orchestrator in a
note. The owner's decision covers only that push. Keep all identity checks,
the App's PR authorship and review requirements in place.

1. Finish the PR description from the review's draft: bring it up to date
   with the fixes the review led to, keeping the `review-loop` sign-off line
   (`Reviewed with review-loop: ...`) and provenance section intact so
   reviewers and `inspan-merger` can verify them, then take it through the
   Publishing section below, all three steps, before you push. When the brief
   names an issue, never use `Closes` or `Fixes`: the orchestrator closes the
   issue after delivery, not at merge.
   - With tracker `github-issues`: the description carries `Refs #<number>`
     for each issue the brief names (sub-issue and issue).
   - With a non-GitHub tracker (`jira`, `gitlab-issues`, or another tracker
     the repo names): the description carries `Refs <ticket ref>` instead of
     `Refs #<number>` (`Refs PROJ-123` for a bare Jira key,
     `Refs PROJ-123 (<browse URL>)` or `Refs <host>/PROJ-123` for a hosted
     Jira URL, or `Refs <issue URL>` / `Refs <host>/<scope>#<n>` for GitLab,
     matching the worker link's `issue` identity so `wf.pr` accepts it).
2. Find the forge from `git config --get remote.origin.url`:
   - **GitHub** (github.com): `repo` below is `<owner>/<name>`.
   - **Tracked GitLab:** a host that `inspan config get forges` lists with
     `kind: "gitlab"`. `wf.pr` and inspan's reconcile cover its merge
     requests (MRs) as they cover GitHub PRs, so items 3 to 6 and step 4
     apply, with `repo` as `<host>/<full path>` (such as
     `gitlab.acme.example/group/sub/widgets`), or the MR URL with `pr` left
     out, and `pr` as the MR's `iid`. Use the `glab` command each step
     gives for GitLab in place of its `gh` command.
   - **Untracked forge:** any other host, GitLab hosts `forges` does not
     list included. Follow the repo's documented MR/PR, check, and review
     workflow in place of items 3 to 6 and the `gh` / `glab` / `wf.pr` /
     `watch_pull_request` steps in step 4. Report the MR's opening, each new
     head, and readiness to the orchestrator with
     `wf.send({ kind: "event", body })` (a `note` never wakes it; the body
     says "PR opened", "PR updated" or "ready to merge" and carries the MR
     URL, `head <sha>`, and the `Publishing:` line on open), and end the
     turn. The orchestrator's merge watch follows the MR at the head you
     last named. T3's pull request watcher does not wake you on a merge
     there, so the orchestrator messages you when it merges. For a GitLab
     host, add to the opened event that listing the host under `forges`
     would let inspan follow its merge requests.

   On GitHub or a tracked GitLab host, push the branch and open the PR
   against `main` with that description: `gh pr create --repo <owner>/<name>
   --base main --head <branch> --title <title> --body-file <file>` on
   GitHub, or `glab mr create --source-branch <branch> --target-branch main
   --title <title> --description "$(cat <file>)" --yes` on GitLab. The title
   follows Conventional Commits.

   On a GitHub repository routed through Inspan's configured `githubApp`
   (as the launch brief's `Identity:` line authorizes, or when `inspan
   github-app token --repo <owner>/<name> --read-only >/dev/null` exits 0),
   **always** open the PR with App-routed `gh pr create` through Inspan's
   `gh` shim with `--repo <owner>/<name>` and `INSPAN_REQUIRE_GITHUB_APP=1`
   (`INSPAN_REQUIRE_GITHUB_APP=1 gh pr create --repo <owner>/<name> --base
   main --head <branch> --title <title> --body-file <file>`) and then call
   `link_pull_request` below. Pinning `--repo <owner>/<name>` prevents
   `GH_REPO` or ambiguous checkout remotes from redirecting the command, and
   `INSPAN_REQUIRE_GITHUB_APP=1` makes Inspan's `gh` shim fail closed
   instead of falling back to your personal GitHub login if App routing
   cannot run. Treat any transient or unexpected probe failure as
   inconclusive rather than relaxing a launch brief's App requirement.
   Before running `gh pr create` on a routed repository, verify that
   `gh pr create` itself will run under an App installation token: confirm
   `GH_TOKEN`, `GITHUB_TOKEN`, and `GH_REPO` are unset (the `gh` shim passes
   `GH_TOKEN`/`GITHUB_TOKEN` straight through without minting an App token),
   confirm `command -v gh` resolves to Inspan's `gh` shim with
   `T3CODE_THREAD_ID` set, and check `gh api repos/<owner>/<name> -i` to
   confirm the response carries no `X-OAuth-Scopes` header. **Never use T3's
   `pull_request_create` tool** on an App-routed GitHub repository: the
   user's split approval and launch brief explicitly request App-routed
   `gh pr create` over T3's `pull_request_*` tools because
   `pull_request_create` uses T3 Code's own GitHub login instead of
   Inspan's `gh` shim, attributing the PR to the maintainer's personal
   account and blocking Approve / Request changes reviews on GitHub. If any
   pre-create check fails, or a tool-preference conflict or broken shim
   prevents App-routed `gh pr create` on a routed repository, stop before
   creating the PR and send a `blocker` to the orchestrator rather than
   falling back to `pull_request_create` or a personal login. After
   `gh pr create` and the link in item 3, confirm the forge recorded the
   configured App bot as the PR's author (`gh pr view <number> --json author`).
   On mismatch, follow item 5's `refused` blocker and item 6 without
   reporting the PR as opened. On non-routed GitHub repositories
   (no `githubApp` configured or
   confirmed outside the installation, where an installed `gh` shim stops
   instead of falling back to your personal login) and on other forges, keep
   the existing PR-creation path (T3's PR tool when listed, or the unshimmed
   CLI / documented repo workflow).
3. Call `link_pull_request` with the PR or MR URL immediately after creation.
   A link and a board report can both succeed with `watching: false`.
4. Run the resume reads above and handle existing failures, comments,
   reviews and conflicts under step 4. Use the current forge head for the
   first report. If a step 4 gate requires a wait, finish items 5 and 6
   before ending the turn. Send `ready` only after `opened` succeeds and
   the checks and review gates in step 4 allow it.
5. Report it:
   `await wf.pr({ event: "opened", repo: "<repo>", pr: <number>, head: "<sha>", publishing: "<Publishing line>", checks: "pending" })`,
   with the `Publishing:` line from Publishing, step 3, and
   `checks: "none"` when the repo runs no CI on PRs. Name any review
   worktree you could not remove in `body`. Act on its `status`:
   - `open`: inspan checked the description and the Publishing line.
   - `rewrite`: do what `message` says (`gh pr edit <number> --body-file
     <file>`, or `glab mr update <iid> --description "$(cat <file>)"` on
     GitLab, through Publishing again), then call the same `wf.pr` opened
     again with the new Publishing line.
   - `refused`: on a GitHub repository routed through the configured GitHub
     App, `wf.pr` verifies the PR's forge author against that App's bot.
     When the author does not match (`expectedAuthor` vs `actualAuthor`),
     inspan refuses `opened` (and `ready`) before merge and leaves the
     worker link without that misattributed PR so a replacement PR can open
     cleanly. Do not continue toward merge: send a `blocker` to the
     orchestrator naming the PR, `actualAuthor`, `expectedAuthor`, why `gh`
     did not route (or that `pull_request_create` was used), and the
     remediation choices (close `#<number>` and reopen it via App-routed
     `gh pr create`, or have a maintainer review and merge `#<number>`
     manually), with `options: ["reopen with gh", "review manually"]`.
     Include the live URL and head. While you still own the open PR,
     finish item 6 before yielding. Keep the blocker in place. A watch
     never authorizes `ready`, a push or a merge past the blocker.
   - `ticket`: inspan sent it to the orchestrator, for the reason in `why`.
   - `superseded`: the worker or ticket link binding changed while the call
     was in flight (for example, a rejoin or reassignment). Stop acting on
     the old report and follow the current link assignment.

   On a GitHub issue in a repo with planning statuses, the opened call also
   moves the worker link's issue to the In review Status and returns that
   as `issueStatus`. Workers never write the issue's Status themselves:
   inspan makes this move, moves the issue back to In progress when this PR
   merges with parts of the split left, and the orchestrator owns every
   other Status point. When `issueStatus` has `set: false` with
   `reason: "failed"` or `"unknownStatus"`, name it in a `note` and carry
   on; it never blocks
   the PR.
6. Before waiting on this open PR, follow
   [Confirm the PR watch](../inspan-workflow/SKILL.md#confirm-the-pr-watch)
   as the worker. Finish all reports, including any `updated`, `ready` or
   gate, first. Keep a live watch. If missing, queue the one-time check
   in this thread, then call `watch_pull_request` last with the exact URL
   and `until: "merged"`. Require `watching: true` for that PR and end the turn.
   - In the queued turn, verify ownership and the watch. Read the forge
     directly by exact URL without caching, paginate the full conversation
     and run step 4 even if registration returned pending checks.
     Follow `next` for passing checks. Handle a conflict or review that
     arrived during registration. Keep the watch and all gates. Never
     requeue from this turn.
   - T3 can take its first snapshot after the queued read and miss a
     conflict. Only for a confirmed live watch on an open PR, if that
     watch hasn't produced a wake, send the orchestrator
     `await wf.send({ kind: "event", wake: true, body: "Watch registered for <URL> at <sha>. T3 may miss an initial conflict. Confirm who will check the forge independently until the first watch wake or closure and relay conflicts to me." })`
     once from the queued turn. If the watch started but the check
     didn't queue, send this event immediately with the queue error
     and request a manual read now. Report independent checks as
     unconfirmed until the orchestrator acknowledges them.
   - When the watch is unavailable, refused or unconfirmed on an open PR,
     send the orchestrator
     `await wf.send({ kind: "event", wake: true, body: "Watch unconfirmed for <URL> at <sha> (<reason>). Check manually and wake me to restore the watch." })`
     before yielding. Include both reasons if the queue and the watch
     failed. Keep any open gate. State the gap in the final reply
     too. When T3 refuses the watch for a GitLab MR, check the pipeline,
     conflicts and new comments on each link nudge.

The watcher wakes you on failed checks, passed checks, comments, reviews
and conflicts. A merge wake does not authorize handoff. Wait for inspan
or the orchestrator to confirm delivery. Never merge the PR yourself,
through `gh`, `glab`, `wf.merge`, or T3's merge button or PR action.

## 4. On a wake

Before any wait below, finish step 3 item 6 for an open PR you still own,
including when a gate or blocker stops work. On the one-time registration
check, report a missing watch instead of retrying it.

- **One-time exception:** read the result in this thread with
  `wf.exception.take({request})`. For a confirmed push verify the remote
  tip, resume at the step after pushing and report the head. See
  [One-time exceptions](../inspan-workflow/SKILL.md#one-time-exceptions)
  for all other outcomes.

- **A check failed:** on GitHub, when the base branch requires checks
  (`gh pr checks <number> --required`) and this one is not among them, it
  holds nothing: name it in a `note` and push nothing for it. Otherwise read
  the run log (`gh run view <run id> --log-failed`, or `glab ci trace <job
  id>` for the failed job on GitLab), fix the cause, push.
- **A comment or review from a person:** answer it in the PR or change the
  code, push. A reply posted on the PR goes through Publishing.
- **A review from a bot reviewer** (CodeRabbit or any other automated
  reviewer): a round is one bot review of one head. Count the rounds this
  PR has had (`gh api repos/<owner>/<repo>/pulls/<number>/reviews`, the
  bot's reviews, one per distinct `commit_id`; on GitLab, the bot's review
  notes in `glab api --hostname <host>
  "projects/<enc path>/merge_requests/<iid>/notes?per_page=100&page=<n>"`,
  read until a page holds fewer than 100, one per head it reviewed).
  - Address every Critical and Major (High) finding that still holds against
    the current code by either:
    - **fixing it in code** (all fixes in one push): after the push, reply on
      each thread the fix answers with the commit that fixes it, then resolve
      that thread; or
    - **filing a tracked follow-up issue** (for non-security findings that are
      out of scope or deferred with clear justification), reporting it with
      `wf.issue` and the repo's issue metadata, then replying on the thread
      with the filed issue link and reason and resolving that thread.
    For a Critical or Major security vulnerability covered by
    `.github/SECURITY.md` that is not fixed in this PR, do **not** file a
    public issue or publish exploit details on the PR: follow the repository's
    private disclosure process and send a `review` gate to the orchestrator
    without exposing sensitive details.
    When you dispute a Critical or Major finding instead of fixing or filing
    a ticket for it, reply once with why, leave the code, and send it as the
    `review` gate below without waiting for another round.
  - When the repository's configured bot reviewer reports credit restrictions,
    quota exhaustion, or rate-limit throttling on the PR, do not loop retrying
    the same reviewer:
    - Wait for `ai-review gate` to settle first. When `ai-review` names a
      fallback reviewer in the repository's `AI_REVIEWER` chain (such as
      `try coderabbit (@coderabbitai review)`), post that fallback reviewer's
      trigger comment once on the PR and wait for it.
    - When `ai-review` passes via the workflow's `review-loop` provenance
      fallback (or when `ai-review` is not required on the base branch), note
      the exact throttle notice in a `note` and include it in your
      `wf.pr ready` `body` so the orchestrator and `inspan-merger` can verify
      it.
    - Only if `ai-review` is required and still stays pending or failing after
      fallback attempts, send a `review` gate
      (`wf.send({ kind: "gate", gate: "review", ... })`) quoting the verified
      notice so a maintainer can apply `ai-review-skip` or merge on the forge,
      and end the turn.
  - To spot repeats across rounds and reviewers, you may pass every finding
    from every page of the bot's reviews, with your review-loop ledger, to
    `wf.reviewDuplicates` as `review-loop` step 4 says. Answer and resolve
    each thread on its own all the same: a suggested pair never resolves a
    thread, changes a severity or counts as a fix, and the `inspan-merger`
    checks don't read it.
  - Do not change code for a Minor, Trivial or nitpick finding. Reply in
    one line that it is advisory and not fixed, then resolve the thread.
    A finding with no severity counts as Minor unless it names data loss,
    a security hole, or a crash on a normal path.
  - After the bot's second round, push nothing more for bot findings.
  - Send the orchestrator each open Critical or Major finding you dispute
    or, after the second round, have not fixed, both sides in 2-3 lines
    each, as the `review` gate, and end the turn. The user decides. Once
    the answer comes, resolve the thread: after the fix's push and reply
    for "fix it", or with a one-line reply naming the decision for "ship
    as is".
  - Replies go through Publishing.
  - Resolve a thread you answered yourself; a resolved thread is the
    answer GitHub counts, and an open one can hold the PR at
    `mergeStateStatus: BLOCKED` with every check green. Never resolve a
    thread a person opened: that is theirs or the user's to close. On
    GitHub, the thread's `id` comes from the `reviewThreads` read under
    the ready wake below, and this resolves it:

    ```bash
    gh api graphql -F id=<thread id> -f query='
      mutation($id: ID!) {
        resolveReviewThread(input: { threadId: $id }) { thread { isResolved } }
      }'
    ```

    On GitLab, resolve the MR discussion:
    `glab api --hostname <host> --method PUT
    "projects/<enc path>/merge_requests/<iid>/discussions/<discussion id>?resolved=true"`.
- **A conflict:** verify the clean worktree, origin, PR branch and target
  `main`. Save the full forge head and confirm it matches local HEAD.
  Run `git fetch origin`, then `git rebase origin/main`, resolve the
  conflicts and rerun the done-checks. Only after they pass, run
  `git push --force-with-lease=refs/heads/<branch>:<old sha> origin HEAD:refs/heads/<branch>`.
  Stop on a mismatch or rejected lease and reconcile the other changes
  before retrying. Never force past them. Follow **After any push** below.
- **The required checks passed:** recheck the head and mergeability on
  the forge immediately before ready. Handle a conflict as above. Call
  ready only once every check the base branch requires has passed on
  the head, CodeRabbit's check and any
  other bot reviewer's has finished, and you have read any review a bot
  posted of that head. Where the base requires no checks, every check on
  the head has to pass. Other checks, such as a `mutants` job, need not
  finish, because inspan names them on the merge card and they hold
  nothing. Before ready, read the PR's open review threads. On GitHub,
  every page of them:

  ```bash
  gh api graphql --paginate -f owner=<owner> -f name=<name> -F number=<number> -f query='
    query($owner: String!, $name: String!, $number: Int!, $endCursor: String) {
      repository(owner: $owner, name: $name) {
        pullRequest(number: $number) {
          reviewThreads(first: 100, after: $endCursor) {
            pageInfo { hasNextPage endCursor }
            nodes { id isResolved path
              comments(first: 100) { nodes { url author { __typename login } } } } } } } }' \
    --jq '.data.repository.pullRequest.reviewThreads.nodes[] | select(.isResolved | not)
      | { id, path, url: .comments.nodes[0].url, opener: .comments.nodes[0].author,
          replies: [.comments.nodes[1:][].author.login] }'
  ```

  On GitLab, read
  `glab api --hostname <host> "projects/<enc path>/merge_requests/<iid>/discussions?per_page=100&page=<n>"`
  until a page holds fewer than 100, keeping the discussions whose notes
  are `resolvable` and not `resolved`; the first note's `author` opened
  it. A bot reviewer opened a thread when its `opener` has `__typename`
  `Bot` on GitHub, or on GitLab when the author is a bot reviewer whose
  reviews you counted under the bot-review wake, or
  `glab api --hostname <host> users/<author id>` returns `"bot": true`.
  No bot thread you answered stays open: resolve each as above, and
  handle any you have not answered under the bot-review wake first.
  Leave the threads a person opened as they are, and name each one still
  open in the ready report: one line each with its URL, its author, and
  what it asks, in the ready call's `body`, and the same lines with the
  head as an `event` before it, since a merge card does not show that
  `body` and the orchestrator shows the event to the user. When the base
  requires every review thread resolved, an open thread blocks the merge:
  on GitHub, inspan refuses ready and names each open thread. Where inspan
  cannot count the threads, it opens the merge card, and the card says the
  forge blocks it. Then call:
  `await wf.pr({ event: "ready", repo: "<repo>", pr: <number>, head: "<sha>", body: "<open threads a person opened, if any>" })`.
  A brief that says to report ready whatever the bot's state means its
  review decision, never a check still running. A merge approval holds
  only for the head it names. Call it once per head sha, and never while
  a `review` gate is open: call it after the user's answer clears that
  gate. Act on its `status`:
  - `gated`: the merge card is on the user's board, and your link holds
    the `merge` gate. Wait for the "Merged" message, which inspan sends
    itself when it merges on the user's answer.
  - `waiting`: a check the base requires is still running, or any check
    where it requires none. inspan opens the merge card once it finishes, or
    `detail` says to call ready again.
  - `failing`, or `refused`: for a draft with green checks, mark the PR
    ready for review and call `wf.pr` ready again at the same SHA without
    pushing; for a failing check, moved head, or conflict, handle it as the
    wakes above say, push, then send updated. For unresolved review threads
    the base requires resolved, resolve each bot thread a pushed fix
    answered, and send the user each thread a person opened as the `review`
    gate. Call `wf.pr` ready again at the same SHA once every one is
    resolved: resolving a thread moves no head. For an author mismatch on a
    GitHub App-routed repository (`expectedAuthor` vs `actualAuthor`), do
    not retry `ready` on the misattributed PR: send a `blocker` to the
    orchestrator with the mismatch details and remediation choices
    (`options: ["reopen with gh", "review manually"]`). Keep the blocker
    and finish step 3 item 6 before yielding.
  - `ticket`: inspan sent the orchestrator your "ready to merge" as its
    `merge` gate, for the reason in `why`.
  - `superseded`: the worker or ticket link binding changed (or a newer
    head was recorded) while the call was in flight. Stop acting on the old
    report and follow the current link assignment.
- **After any push:** link the exact URL immediately and verify the new
  forge head. When you already reported an older head, call
  `await wf.pr({ event: "updated", repo: "<repo>", pr: <number>, head: "<new sha>", body: "<what changed>" })`.
  It records the head and drops any merge card for the old one, because the
  orchestrator merges only at the head you named. Then call ready again
  when the new head's checks pass.
  CodeRabbit reviews each push on its own until its status comment on the
  PR says reviews are paused; the repo's `CONTRIBUTING.md` says how its
  pause works. Post `@coderabbitai review` once after a push, and only when
  that comment says paused. Before that, CodeRabbit answers the command
  with "applicable only when automatic reviews are paused", and that reply
  is not a review starting.
- **An `[inspan reply from=inspan` (or `from=t3cm`) about your PR:** a
  check failed, or the PR changed, after a `waiting` ready. Treat it as the wake it names.

- **A message that opens with `[inspan nudge`:** "The link protocol"
  above. It sends you through your resume step, then a note, a gate, or the
  handoff.

On every wake, including after a push, finish with step 3 item 6 for an
open PR you still own. A live watch persists. Restore it only when
`list_thread_pull_requests` shows it missing.

### Messages from the orchestrator

Each arrives as a `reply` on the link; act on its body:

- **"Merged #<number> at <sha>. Hand off."**: step 6, whatever the
  brief's delivery. It may come from inspan (`from=inspan`, or `from=t3cm`),
  which has already deleted the PR's remote branch. It is sent when `merge` is this PR's
  last `pr`-scoped stage (including when later stages are `ticket`-scoped
  or `post-handoff`, or when a later `pr`-scoped stage such as `deploy` was
  skipped).
- **"Delivered: <summary>. Hand off."** (for example `<tag> <pipeline URL>`,
  or the completed `pr`-scoped stage ids): step 6. Sent once this PR's last
  `pr`-scoped delivery stage finishes.
- **"Deploy failed: ..."** or **"Delivery stage <id> failed: ..."**: step 5.
- **A user decision** (a review dispute, a gate cleared): act on it from
  the step that was waiting.

An `[inspan reply from=board]` is the user's answer to your blocker or gate,
which inspan took to the board past the orchestrator. Act on
it as a user decision.
If an `[inspan reply]` about a card is a question, not a decision, answer it
with `wf.reviveCard`, never only in this thread. Such a reply comes from the
board or from the orchestrator passing on the user's words about your card.
By then the card has closed while your gate still waits. Send
`await wf.reviveCard("<id>", { answer: "<your answer>" })` before you clear,
reopen or replace that gate, since after that the card cannot come back. It
returns to the board with the same buttons and your answer under the user's
question. Keep your gate open and end the turn, and the user's pick arrives
as a new `[inspan reply]`. Only a card you sent, answered within 24 hours,
can be revived. A question on a card still open goes to the orchestrator,
which answers it there with `wf.cardReply`.

## 5. PR delivery stage failed: follow-up PR

The orchestrator sends the failed `pr`-scoped stage's URL or details and
what it found. Read the log yourself. Fix the cause in a follow-up PR from
this thread and this worktree:

1. `git fetch origin`, then `git switch -c <brief branch>-fix origin/main`.
   When that name is taken (local branch, `git ls-remote --heads origin`,
   `gh pr list --state all --head <name>` on GitHub, or
   `glab mr list --source-branch <name> --all` on GitLab), add `-2`, `-3`.
2. Steps 2 to 4 for the new PR, its review included. Its acceptance line is
   "the failed delivery stage succeeds". Its `wf.pr` opened call's `body`
   names it as a follow-up of #<number>.

You own the change until the fix passes its `pr`-scoped delivery stages.
(`ticket`-scoped failures on `main` run after you hand off and are handled
by a separate fix worker the orchestrator launches.)

### One thread, one issue

The follow-up PR fixes this PR's own failed stage, so it stays in this
thread under this thread's title. Work that has its own tracked issue, such
as a follow-up issue filed from a review, gets a fresh worker: send the
orchestrator an `event` naming the issue, and the orchestrator launches
one for it.

When filing a follow-up GitHub issue (such as out-of-scope or review
follow-up work), include the canonical `## Flow` block (`Parent`,
`Blocked by`, `Track`, `Priority`, `Touches`) in its body and report it
with `wf.issue` passing `parent` (such as the epic), `blockedBy` (such as
the current issue when the follow-up depends on it), `track` and
`priority`, or use `wf.fileIssues` for multiple dependent follow-ups,
before sending the orchestrator the `event` naming the issue (see
[report-filed-issues.md](../inspan-workflow/rules/report-filed-issues.md)).

When the user has this thread take on another issue anyway, first make the
thread name it:

1. Build the new label as `inspan-ticket` step 3 does, then
   `t3_thread_update` with `action: "rename"` and `title`
   `<label>: <PR title>`.
2. Rerun the brief's `wf.join` call with the new `label`, `issue`,
   `parentIssue` and `part`. A field left out keeps its old value.
3. `link_issue` with the new issue's URL (when it has one).

## 6. Delivered: hand off

Run this only after the orchestrator's "Merged" or "Delivered" message,
which arrives once this PR's last `pr`-scoped delivery stage finishes (never
wait on `ticket`-scoped or `post-handoff` stages).

1. Push every branch this thread committed to: the brief's branch, a
   follow-up branch, and any other branch you made (other threads' branches
   are theirs). For each, `git log <branch> --not --remotes --oneline`
   lists its commits that are on no remote; push the branch when it lists
   any. A branch that has to stay local (abandoned work, or the user said
   so) goes into the handoff by name, with its unpushed commits and the
   reason. A local-only branch is lost work once the orchestrator removes
   this worktree.
2. Write the handoff block with the `handoff` WRITE-mode template, the
   next PR from the brief as its next-session focus. Send it; do not save
   it to `~/.claude/handoffs/`, because a saved handoff supersedes the
   project's live one, which belongs to the user. It states the delivery
   result: the merge commit, and after "Delivered" the completed
   `pr`-scoped stage results (such as tag and pipeline URL), or after
   "Merged" whether later `pr`-scoped stages were skipped or deferred to
   `ticket` or `post-handoff` scope, plus the URL of any follow-up PR.
3. Send the block, verbatim and whole, to the orchestrator with
   `await wf.send({ kind: "handoff", body })`. It closes the link.
4. `await wf.sweep()`.
5. Settle this thread as the turn's last call: the `t3_thread_organize`
   tool, called directly with action `settle` and no `threadId`, never
   through `execute`
   When the tool is not listed, follow
   [Organizing this thread](../inspan-workflow/SKILL.md#organizing-this-thread).

Send first, settle second, every time. A settled thread with an unsent
handoff leaves the orchestrator waiting on a message that will never arrive.

## 7. On a human gate

For a one-off departure from the usual process, first use
[One-time exceptions](../inspan-workflow/SKILL.md#one-time-exceptions).
Keep ordinary merge, release and sign-in gates on their existing paths.

Some steps only a person can do: a login, a decision, a review. When you
reach one, send the orchestrator one `gate` message
(`await wf.send({ kind: "gate", gate: "<name>", body: "<action line>" })`)
naming the gate, what you need, and the exact command or link the user will
use; it opens the gate. End the turn. The orchestrator tells the user and
messages you once it clears; then `await wf.gate({ clear: true })`.

**Credential renewal.** When a command fails, call
`await wf.renewal({ output })` with the failing command's output (sending
any skip note as
[Looking up slots in a role](../inspan-workflow/slots.md#looking-up-slots-in-a-role)
says). When it returns a renewal skill that is not skipped, run it as its
`how` says, then run the failed command again, once. When the renewal needs
the user (a sign-in to approve), send its gate naming what the user does;
when the renewal's own exit wakes you, retry then, without waiting for the
orchestrator. When the retry fails too, send a `blocker` whose `ask` names
the choice (such as "Sign in again and retry, or stop here?"), with
`options`, and the command and its output in `body`. When `wf.renewal` returns `null` or a skipped
skill, go back to the step it came from, as it would with no renewal
configured.

## Publishing

Text that goes out under a person's name, such as a PR description, a PR
comment, an issue comment, or a doc page (README, ADR, runbook, `docs/`
prose), goes through three steps before you publish it. Code comments are
not included.

1. **Format.** When the repo's rules (`AGENTS.md`, `CONTRIBUTING.md`,
   `docs/agents/`, a `.github/pull_request_template.md`) or the brief set a
   format for this kind of text, write it in that format. When they name a
   skill for it, such as the `pr` skill for PR descriptions, invoke that
   skill with the Skill tool and follow it; in a harness with no Skill
   tool, read the `SKILL.md` that `inspan doctor --resolve <name>` prints and follow
   it. Knowing the skill's sections is not running it. An earlier PR's description is never the format: it may
   have skipped this step too, and copying it passes the miss on.
2. **Passes.** Look up `await wf.slot("passes")` (sending any skip note as
   [Looking up slots in a role](../inspan-workflow/slots.md#looking-up-slots-in-a-role)
   says) and run its skills on the whole text from step 1, in the order
   returned, each on the text the one before it left, each as its `how`
   says: the Skill tool, or inline from its `path`. Follow all of each
   pass, including any check script it ships, and apply every rule it sets,
   one rule at a time. Fix each violation before the next pass. Where the
   format from step 1 requires something a rule forbids (a parenthetical
   issue reference, a template heading), keep the format and note the
   exception. An empty `skills` list runs no pass. A pass scoped to part of
   the text, such as a skill call whose arguments name only one section,
   does not cover the rest.
3. **Report.** Where you report the publish (for a PR, the `publishing`
   field of the `wf.pr` opened call), add a `Publishing:` line: the format skill you invoked, the
   template you filled, or "no format set by the repo"; each pass you ran,
   with its result, or "passes: none configured"; each skipped pass; and
   each rule a pass set that you did not apply, with the reason. Never say
   a pass ran if you skipped part of it.

Text you add or change after step 2, including a `gh pr edit --body-file`
or `glab mr update --description`
after the PR opens or an issue number inserted after the draft, goes through
step 2 again, and the report covers it. A rewrite of the whole description
starts again at step 1. A fixed-format line that a skill requires word for
word, such as a reviewer's sign-off line, keeps its wording.

This section is the single copy of the publishing rule. `inspan-ticket` and
`inspan-worker` point here.
