---
name: inspan-ticket
description: Use when the t3_thread_launch tool is available (T3 Code) and the user hands over issue or ticket work (GitHub issue, Jira key or browse URL, GitLab issue URL), even without naming T3 or threads - "work on issue 533", "work PROJ-123", "pick up 42 and ship it", "start on the issues we filed", "have a new thread work on that issue", an issue URL, or "work" plus a request. Splits it into PRs, one worker thread each, merges and deploys on the user's word. Not without t3_thread_launch, nor for status or summary asks or one comment, label, or close.
argument-hint: "<#issue | PROJ-123 | issue URL | work: request>"
---

This thread is the work's orchestrator. It reads the issue, splits it into
pull requests (PRs), and launches one worker thread per PR, one at a time,
each into a worktree T3 creates. Workers build; this thread coordinates,
merges, and deploys.

This role runs on the `inspan-workflow` link protocol. Invoke that skill
before step 1 and keep its table at hand: each worker is this thread's
child, and the board or an `inspan-overseer` thread is its parent. Every message
between threads, every slot lookup and every escalation goes through `wf.*`
calls in `mcp__inspan__execute` (or piped to `inspan exec -` when `execute` is
not listed; see [Reaching inspan](../inspan-workflow/SKILL.md#reaching-inspan)), and
the service's watcher does the timekeeping. With no parent, this thread is
the root and talks to the user itself.

## Hard rules

- When a worker reports a pending [one-time exception](../inspan-workflow/SKILL.md#one-time-exceptions),
  leave the decision on its existing card. The board wakes that worker.
  A confirmed owner push leaves PR authorship and review rules in place.

- This thread edits no code and makes no commits. All repo changes happen in
  a worker's worktree. This thread merges a PR on the user's word (Gates),
  or for a builtin `merge` stage with `gate: "never"` once the
  `inspan-merger` skill passes its checks. This thread follows each deploy
  stage's own gate before pushing a deploy tag.
- On GitHub or a tracked GitLab host (step 1 item 3), never merge through
  `gh pr merge`, `glab mr merge`, or T3's own merge button or its PR
  action. On a repo with a merge queue, T3 turns on
  auto-merge, and a PR whose checks have already passed then never joins the
  queue. This thread does not need to know which repos have a queue: it
  merges every PR with `wf.merge`, which finds out per PR.
- Invoking this skill, or a repo rule that routes issue work to it, is the
  user's request to launch one new thread per PR with `t3_thread_launch`.
  Do not stop to ask for a new thread at step 3.
- A worker is launched only through `t3_thread_launch` with a `worktree`
  workspace strategy, so T3 owns the checkout and the thread's binding.
- A worker owns its PR until the PR's `pr`-scoped delivery stages finish,
  not only until merge when later `pr`-scoped stages exist. A failed
  `pr`-scoped stage returns to that worker as a follow-up PR. Stages scoped
  to `ticket` run once on `main` after the last PR hands off, and a failure
  there launches a targeted fix worker on `main`.
- A worker thread works one issue. Follow-up work that has its own tracked
  issue gets a fresh worker: when a worker reports one, show it to the user
  as an addition to the split, and once approved, launch it through step 3
  after the current worker hands off, with its own label, branch and
  `issue`. A failed `pr`-scoped stage has no issue of its own, so its fix
  stays with its worker as a follow-up PR. A worker reused for another
  issue anyway renames itself first, as "One thread, one issue" in the
  `inspan-worker` procedure says.
- Workers run one at a time. Each PR branches from `main` after the
  previous PR's `pr`-scoped delivery stages have finished, and targets
  `main`. PRs are never stacked on one another.
- Handed several issues at once, this thread works them one after another,
  in the order the user gave, each through steps 2 to 5 before the next
  issue's split. Step 5's unpin and settle wait for the last issue. Issues
  the user wants worked in parallel, or a ticket boss, are
  `inspan-overseer`.
- This thread stays pinned and active while any worker is open. It settles
  only after the last worker has settled.
- Every human gate surfaces here, as an action line (below). With a
  parent, this thread also sends each one up with
  `wf.send({ kind: "gate", gate, body, options })`. A worker's blockers and
  gates on the board are the exception: inspan sends them up itself,
  as "Between workers" says.
- Text published under the user's name (the split comment, issue comments)
  follows the Publishing section of the `inspan-worker` procedure, at
  `../inspan-worker/procedure.md` relative to this skill's base directory.
- Check a worker's claims on its forge (GitHub or GitLab) before acting on
  them.
- Never `sleep` or poll in the shell. Waiting is ending the turn; a
  worker's message, the link watcher, or a scheduled run wakes this thread.
- Every message to a worker goes through `wf.reply({ to: "<worker id or label>", body })`.

## Action lines

A message that needs the user to do something opens with one action line
per action:

`**ACTION NEEDED:** <plain verb phrase>, here: <bare URL>`

For example:

`**ACTION NEEDED:** reply "merge and deploy" to merge #81 at head d4db97c and push content/v1.4.2, or review it first, here: https://github.com/acme/widgets/pull/81`

- The verb phrase names what the user clicks, runs, or answers, in plain
  words. This skill's own terms, such as "gate" and "slot", stay out of it.
- The URL is bare text, with no markdown link label, and points at the
  thing to act on: the PR, or the run itself. When the action is a command,
  put the exact command in backticks after `here:`. When the action is a
  reply in this thread, put the URL of what the reply is about, or end the
  line on the verb phrase.
- Context, timings, and evidence come after the action lines.
- A message that needs nothing from the user carries no marker at all.

## On the link protocol

`inspan-workflow` asks each role for one thing. This role's is:

- **Resume step:** check `wf.board()` for this work's worker threads, and
  re-show any action line the user has not acted on. As an epic's or Jira
  map's watcher, find its run in `wf.flow.runs()`: when it is `done` or
  `cancelled`, act on it as [Epic runs](#epic-runs) items 6 and 7 or
  [Jira map runs](#jira-map-runs) items 5 and 6 say. While a watched
  delivery stage (`watch: true`, such as a deploy) runs, check
  `list_scheduled_tasks` for its deploy watch; when it is missing, create
  it again as "The deploy watch" says, with the original `Started` time.
  On an untracked forge (step 1 item 3), once a worker's PR or MR has opened
  and before this thread has gone on from "On the user's word" item 3 for
  it, read it with
  the repo's documented status command when `list_scheduled_tasks` shows no
  merge watch for it. Merged: confirm it as the watch's **Merged:** case
  says and go on from "On the user's word" item 3, which a stop between
  deleting the watch and item 3 would otherwise skip. Closed: run the
  watch's **Closed without merging:** case. Open: create the merge watch
  again at the head the worker last named.

Progress to a parent that needs no action goes up as
`wf.send({ kind: "note", body })`. Every `wf.send` body writes its tickets,
workers, PRs, issues, cards and commits as
[board references](../inspan-workflow/SKILL.md#board-references). With a
parent (the board or an overseer), three more rules hold:

- While an action line waits on the user, send it up with
  `wf.send({ kind: "gate", gate: "<phase>", body: "<action line and answer lines>", options })`,
  which opens the gate on the parent link, and `wf.gate({ clear: true })`
  once the user acts. For delivery gates, keep `gate: "merge"` for the
  builtin merge stage (the reconcile relies on it) and use
  `gate: "delivery:<id>"` for every later stage. Always pass explicit
  `options` listing the answers the user can click, such as
  `["merge, deploy and verify", "merge and deploy", "merge"]` or
  `["deploy", "skip deploy"]`. Without `options`, the board makes a button
  of each quoted answer after `reply` on the action line. When the send
  comes back with a `warning` that the card has no reply buttons, send it
  again with `options`. One that names an answer over 24 characters means
  the answer is too long for its button: next time, keep it to 1-3 words
  and put the rest in its `- "<answer>": <consequence>` line
  ([gate bodies](../inspan-workflow/gate-bodies.md#rules)).
- Send each action line up as one line, followed only by one
  `- "<answer>": <consequence>` line per answer, with no steps, commands or
  logs. The detail stays in this thread, where the user opens it from the
  overseer's waiting list.
- The user may answer here, on the board, or through the overseer. A
  `reply` from the parent that relays the user's answer is the user's word,
  `"merge"`, `"merge and deploy"`, longer chained prefixes, and
  `delivery:<id>` answers included.

## Issue Status

With tracker `github-issues`, the issue's native Status follows the ticket,
alongside the in-progress label and never in place of it. inspan makes some
moves itself; this thread writes only the rest, with
`await wf.issueStatus({ url: "<issue URL>", status: "<Status>" })`:

| Point | Status | Written by |
|---|---|---|
| Split approved (step 2 item 5) | In progress | this thread, whenever it lacks confirmation that inspan moved Status at launch (on a manual board launch, inspan defers the move with `reason: "openPr"` or `"deferred"` when an unowned open PR exists or its PR check fails, and the brief does not carry `issueStatus`; calling `wf.issueStatus` after the post-approval PR check clears is a no-op if already In progress) |
| A worker's PR opens | In review | inspan, on the worker's `wf.pr` opened call |
| A PR merges while parts of the split remain | In progress | inspan, at the merge |
| A sub-issue or nested epic closes ("The handoff" item 3, [Epic runs](#epic-runs) items 5 and 6) | Done | this thread, after `gh issue close` |
| A sub-issue the user drops ([Epic runs](#epic-runs) item 4) | Not planned | this thread, after `gh issue close --reason "not planned"` |
| The issue closes (step 5) | Done | inspan, when the `handoff` in step 5 item 6 closes this thread's link; with no parent link, this thread, after `gh issue close` |
| The work is abandoned (step 5, "Abandoned work") | Not planned | inspan, when the `closed` message closes this thread's link; with no parent link, this thread, after `gh issue close` |

inspan's closing move reads the issue on GitHub: Done when it was closed as
completed, Not planned when it was closed as not planned, and nothing while
it is still open. It never moves a closed issue back to In review or In
progress.

A Status write is best effort and never blocks the ticket. When a result
has `set: false` with `reason: "failed"` or `"unknownStatus"` (the repo
lacks that Status), tell the user in one line and carry on: in a `note` on
the link while it is open, else in this thread (the closing move's result
arrives after the link has closed). `reason: "noStatuses"`
means the repo has no planning statuses: skip this thread's Status writes
for it. With a non-GitHub tracker, skip every Status write, as with
`gh issue edit`.

## 1. Start

1. Join the link protocol. Run the brief's `wf.join(...)` call when the
   message that started this thread has a link block, or
   `wf.init({ role: "ticket" })` when it has none (passing `issue` with the
   canonical slug from step 3, and `label` when starting on a non-GitHub ref
   such as `PROJ-123`, so the board and workers share that identity). With
   the default roles
   config that puts this thread on the board as a ticket, and the result's
   `parent` is `"board"`; when it is missing, this thread is a root and
   talks to the user itself. Add `root: true` only to keep it off the board.
2. Pin this thread: call the `t3_thread_organize` tool directly with
   action `pin` and no `threadId`, never through `execute`. When the tool
   is not listed, skip the pin and go on.
3. `t3_worktree_status`: note the main workspace root and the repo
   (`gh repo view --json nameWithOwner,url` on a GitHub repo, else
   `git -C <main workspace root> config --get remote.origin.url`). Worktree
   removal and branch cleanup run there. Then note the **forge**, which
   picks the commands in steps 2 to 5:
   - **GitHub:** `origin` is on github.com. The repo is `<owner>/<name>`,
     and the steps' `gh` commands apply.
   - **Tracked GitLab:** `origin` is on a host that `inspan config get forges`
     lists with `kind: "gitlab"`. The repo is `<host>/<full path>` (such as
     `gitlab.acme.example/group/sub/widgets`), a PR is a merge request
     (MR), and its number is the MR's `iid`. `wf.pr`, `wf.merge`,
     `watch_pull_request` and inspan's reconcile cover it as they cover a
     GitHub PR, so run steps 3 and 4 as on GitHub, with the `glab` command
     each step gives for GitLab in place of its `gh` command. Below,
     `<enc path>` is the full path URL-encoded (`group%2Fsub%2Fwidgets`),
     and `glab api` runs with `--hostname <host>`.
   - **Untracked forge:** any other host, GitLab ones `forges` does not list
     included. Follow the repo's documented MR/PR, merge, and
     merge-verification workflow in place of the PR steps in steps 3 and 4
     (including "The handoff" item 1), or, when the repo documents none,
     tell the user under the split (step 2) and stop before launching a
     worker. inspan's reconcile never reads its PRs, so on such an untracked
     forge this thread starts its own merge watch when the PR or MR opens
     ("The merge watch"), whether or not it has a parent. For a GitLab host,
     say under the split that listing it under `forges` lets inspan follow its
     merge requests: `inspan config set 'forges."<host>"' '{"kind": "gitlab",
     "cli": "glab"}'`, with `glab auth login --hostname <host>` signed in as
     the user the service runs as.
4. Read the repo's `AGENTS.md`, `CLAUDE.md`, `CONTRIBUTING.md`, `README.md`
   (contributing and versioning), and `docs/agents/`. Settle the
   conventions below, from the repo's `## Agent workflow` section when it
   has one, else by inference. For **Tracker**, an explicit ticket ref always
   wins over the repo default (`jira` for a Jira key or browse URL,
   `gitlab-issues` for a GitLab issue URL, `github-issues` for a GitHub issue
   URL or `<owner>/<repo>#<n>`); use the repo setting (else `github-issues`
   for a bare issue number such as `533` or `#533`, or `none`) only when the
   input does not identify a tracker. Show every inferred value under the
   split (step 2), with the delivery, so the user's approval confirms it.

   | Setting | Values | Inferred when the repo does not say |
   |---|---|---|
   | Tracker | `github-issues`, `jira`, `gitlab-issues`, `none` (or another non-GitHub tracker the repo names) | explicit ref first (`jira`, `gitlab-issues`, or `github-issues`); else repo default, `github-issues` for bare `533` or `#533`, or `none` |
   | Merge method | `merge`, `squash`, `rebase` | what the repo documents ("Rebase and merge", squash, or merge), else the method its recent merged PRs show |
   | PR format | a skill or template | the `pr` skill when it is available, else `.github/pull_request_template.md`, else none |
   | Checks | commands | the test commands the repo documents |
   | In-progress label | a label | the label the repo documents for work under way, else none |

   For a non-GitHub tracker (`jira`, `gitlab-issues`, or another tracker the
   repo names), also note any CLI, MCP tool, or skill the repo documents for
   reading its tickets. Note the identity too: the bot the repo names, or the
   user's own, and on GitHub check whether Inspan's configured `githubApp`
   routes this repository (`inspan github-app token --repo <owner>/<name>
   --read-only >/dev/null`). And whether the repo runs CI on PRs (`ls
   .github/workflows`, triggers on `pull_request`).

## 2. Read the work and split it

- With tracker `github-issues`, read the issue:
  `gh issue view <n> -R <repo> --json number,title,body,labels,assignees,milestone,comments,url`,
  and paginate all of its sub-issues:
  `gh api --paginate "repos/<repo>/issues/<n>/sub_issues?per_page=100" --jq '.[] | {number, title, state, html_url}'`.
- With a non-GitHub tracker (`jira`, `gitlab-issues`, or another tracker the
  repo names), read the ticket with the CLI, MCP tool, or skill the repo
  documents; skip `gh issue` commands for it. When the ticket text is not
  already in the prompt and the repo documents no tool to read it (or the
  documented tool cannot reach it), open a gate (`wf.send({ kind: "gate",
  gate: "ticket", body, options: [] })`, ignoring any no-buttons warning since
  the answer is free text) with the action line
  `paste the title and description for <ref>` (ending `, here: <URL>` when
  the ref has a URL), wait for the user's reply, and split from that text.
- With `none`, the user's request is the work.

### Check for existing open PRs or MRs

Before claiming the issue (no split comment, assignee, in-progress label, or
Status write), proposing a split, starting an epic run, or launching a worker,
check the forge for any existing open pull request or merge request - draft or
ready, same-repo or cross-repository/fork - that closes or references this
issue (or any open sub-issue it targets, or the ticket ref for a non-GitHub
tracker). Check both closing references and other references in the same PR/MR:

- **GitHub:** query every open PR on the repository and every closing and
  cross-referenced PR on the issue, following pagination so nothing is silently
  truncated:
  - Paginated repo open PRs:
    `gh api --paginate "repos/<owner>/<name>/pulls?state=open&per_page=100"`
    (or paginated GraphQL `pullRequests(states: OPEN, first: 100, after: $endCursor)`
    with `closingIssuesReferences`), inspecting each PR's closing links,
    `body`, and `title` for both closing links and references to `#<n>`, the
    ticket ref, or cross-repo `<owner>/<name>#<n>`. Do not hold an issue on an
    unrelated fork branch name alone when the PR has no issue link or reference.
  - With tracker `github-issues`, also paginate the issue's
    `closedByPullRequestsReferences` and timeline `CROSS_REFERENCED_EVENT`s
    (with `pageInfo { hasNextPage endCursor }` and `--paginate` on each
    connection, so cross-references from other repositories, PR titles, and PR
    comments beyond the first page are never missed):

    ```bash
    gh api graphql --paginate -f owner=<owner> -f name=<name> -F number=<n> -f query='
      query($owner: String!, $name: String!, $number: Int!, $endCursor: String) {
        repository(owner: $owner, name: $name) {
          issue(number: $number) {
            closedByPullRequestsReferences(first: 20, after: $endCursor, includeClosedPrs: false) {
              pageInfo { hasNextPage endCursor }
              nodes { number url title isDraft state isCrossRepository headRefName repository { nameWithOwner } author { login } }
            }
          }
        }
      }'
    gh api graphql --paginate -f owner=<owner> -f name=<name> -F number=<n> -f query='
      query($owner: String!, $name: String!, $number: Int!, $endCursor: String) {
        repository(owner: $owner, name: $name) {
          issue(number: $number) {
            timelineItems(itemTypes: [CROSS_REFERENCED_EVENT], first: 50, after: $endCursor) {
              pageInfo { hasNextPage endCursor }
              nodes {
                ... on CrossReferencedEvent {
                  source {
                    ... on PullRequest {
                      number url title isDraft state isCrossRepository headRefName repository { nameWithOwner } author { login }
                    }
                  }
                }
              }
            }
          }
        }
      }'
    ```

    Keep every PR whose `state` is `OPEN` (`closedByPullRequestsReferences` can
    still return `MERGED` PRs).
- **GitLab** (tracked or untracked GitLab host): paginate every open MR on the
  project and, with tracker `gitlab-issues`, the issue's related and closing
  MRs:
  - `glab api --hostname <host> --paginate "projects/<enc path>/merge_requests?state=opened&per_page=100"`
    (or `glab mr list -R https://<repo> --output json --per-page 100` for a
    single-page check; `glab mr list` defaults to open MRs and does not accept
    `--state`), checking each MR's `title` and `description` for closing links
    and references to `#<n>` or the ticket ref.
  - With tracker `gitlab-issues`, also read
    `glab api --hostname <host> --paginate "projects/<enc path>/issues/<n>/related_merge_requests?per_page=100"`
    and
    `glab api --hostname <host> --paginate "projects/<enc path>/issues/<n>/closed_by?per_page=100"`,
    keeping every MR whose `state` is `"opened"` (including `draft: true` /
    `work_in_progress: true` drafts and fork MRs).
- **Incomplete or failed reads:** if sub-issue discovery or any PR/MR query
  fails or cannot complete pagination, do **not** treat the check as clear and
  do **not** claim the issue, propose a split, start an epic run, or launch a
  worker. Stop and open a blocker/gate explaining the failed read and asking
  how to proceed.
- **Ownership exemption:** only ignore an open PR/MR that is owned by an active
  board ticket for this particular issue (this ticket or one of its open
  workers for this exact repository and issue number). Never exempt external
  contributor PRs/MRs, fork PRs/MRs, PRs/MRs left behind by a closed ticket, or
  PRs/MRs owned by a ticket for a different issue or repository.

If any matching open PR/MR exists, do **not** claim the issue, write a
competing split, or launch a worker (on a manual board launch with an existing
open PR or an unreadable PR check, inspan also defers moving the issue's Status
to In progress). Stop and open a gate (`gate: "existing_pr"`,
`options: ["review PR", "reference PR", "proceed separately", "close"]`)
showing every matching PR/MR with its number, URL, draft or ready state, and
author (and whether it is from a fork and closes or references the issue):

`**ACTION NEEDED:** decide how to handle existing open PR/MR #<p> for <issue>: reply "review PR", "reference PR", "proceed separately", or "close", here: <PR/MR URL>`

- `"review PR"`: review or comment on the existing PR/MR instead of writing a
  competing PR (comments follow the Publishing section).
- `"reference PR"`: reference or coordinate with the existing PR/MR in the
  split rather than duplicating its work.
- `"proceed separately"`: explicitly override the hold for the specific
  PR/MR(s) named in that gate and continue to write a separate split and claim
  the issue (including ensuring Status is In progress via `wf.issueStatus` once
  the split and post-approval check pass). Record which specific PR/MR
  repo+number(s) were approved so later rechecks still catch any newly opened
  PR/MR.
- `"close"`: stop without claiming the issue or launching a worker (step 5
  items 6 and 7).

End the turn and wait for the user's explicit decision; clear the gate
(`await wf.gate({ clear: true })`) when the answer arrives. Only proceed to
claim the issue, propose a split, or launch a worker after the user explicitly
approves proceeding past the existing PR(s)/MR(s).

An **epic** is a GitHub issue with open sub-issues. When the brief says the
issue is an epic, or this thread's parent is the board and the issue has an
open sub-issue, follow [Epic runs](#epic-runs) in place of the split below.

A **Jira map** is a Jira ticket with child issues linked under it. When
the brief or your ticket read identifies a map, follow
[Jira map runs](#jira-map-runs) in place of the split below. A failed
Launch read alone cannot establish whether there are children. A standalone
Jira ticket keeps the usual procedure.

Look up the delivery slot with `await wf.slot("delivery")` as
[Looking up slots in a role](../inspan-workflow/slots.md#looking-up-slots-in-a-role)
says, and send any skip or no-config note it calls for. The result carries
ordered `steps` (each with `id`, `kind` of `builtin`, `skill` or `manual`,
`gate` of `always`, `chain` or `never`, `scope` of `pr`, `ticket` or
`post-handoff`, optional `paths` globs, optional `watch: true`, plus a
resolved `skill` or `prompt`) and `closeAfter` (`pr`, `ticket` or `all`,
default `ticket`). Legacy `merge` and `tag-deploy` configs normalize to
`steps` in the service (`[merge]` or `[merge, deploy (chain/pr/watch)]`),
so the same step model runs both old and new configs. A `skill` step whose
skill is `status: "missing"`, or a legacy `problem` on the slot (such as
`tag-deploy` with no deploy skill), is skipped with the standard skip note
and the remaining steps still run.

Write the split: a numbered list of N PRs, in merge order. Each entry
carries a title (Conventional Commits), the scope, one acceptance line (a
checkable condition the PR makes true), its sub-issue when the PR closes one
of the issue's open sub-issues, and a branch name: `<type>/<s>-<slug>` for a
PR with sub-issue `#<s>`, `<type>/<n>-<slug>` for a GitHub or GitLab issue,
`<type>/<key>-<slug>` (lowercase, such as `feat/proj-123-retry`) for a Jira
key, or `<type>/<slug>` without an issue, where `<type>` is the Conventional
Commits type. The PR title stays plain Conventional Commits: the worker's
linked issue and the board's chips carry the issue mapping. Keep N small: a
PR is a unit someone can review and revert alone.

When splitting a GitHub epic into new sub-issues, list the proposed sub-issues
in the split (with their `## Flow` metadata: `Parent`, `Blocked by`, `Track`,
`Priority`, `Touches`) and file them only after the user approves the split
(step 1 below). When filing a single follow-up GitHub issue (such as
out-of-scope or review follow-up work), include the canonical `## Flow` block
(`Parent`, `Blocked by`, `Track`, `Priority`, `Touches`) in its body and report
it with `wf.issue` passing `parent`, `blockedBy`, `track` and `priority` so
native links and labels wire alongside the board entry (see
[report-filed-issues.md](../inspan-workflow/rules/report-filed-issues.md)).

A PR's entry carries a `Passes:` line only when the repo's rules
(`AGENTS.md`, `docs/agents/`) name passes for its kind of change, such as a
content audit for changed factual claims. The line names the change that
earns them and lists the passes in the order the rules give; name any skill
the repo's rules call for that is not installed as skipped. These are this
PR's own passes; the `passes` slot, which every worker runs on what it
publishes, stays out of the line.

Each PR also gets a **work profile**: a named overlay from the workflow
config that moves the worker model, the reviewer model, the review
arguments and the passes together. Take the first that applies:

1. A profile the user's request or this thread's brief names.
2. With tracker `github-issues`, the issue's first `profile:<name>` label
   (prefix in any case, name trimmed).
3. The profile on this thread's own link, set by a board or flow launch:
   `wf.slot("models")` with no `profile` returns it as
   `profile: { name, source: "link" }`.
4. Per PR, a route the PR's expected paths match:
   `await wf.slot("models", { files: [<expected paths>] })` returns it as
   `profile: { name, source: "route", matchedPaths }`.
5. None: the base slots.

A split that spans kinds of work, such as code and its docs, may give a PR
its own profile in place of the ticket's; the PR's entry then carries
`Profile: <name>`. Check each name with
`await wf.slot("models", { profile: "<name>" })`. An unknown name throws
and lists the configured profiles: say under the split that the label or
request names no configured profile, and go on without it.

Each branch name must be unused. T3 creates the worker's branch and fails
the launch with `branch_already_exists` when the name is taken, and work
that runs more than once reuses slugs easily. A name is taken when any of
these finds it:

- `git -C <main workspace root> branch --list <name>`
- `git -C <main workspace root> ls-remote --heads origin <name>`
- `gh pr list -R <repo> --state all --head <name>` on GitHub, or
  `glab mr list -R https://<repo> --source-branch <name> --all` on a GitLab
  host (tracked or not); omit it on other git hosts

Give a taken name a numeric suffix (`-2`, `-3`) until every check comes back
empty.

Resolve the split with `wf.split` before you show it, so the models and
settings it lists come from the workflow data and not from memory:

```js
const split = await wf.split({
  prs: [{ title, branch, scope, acceptance, subIssue, dependsOn, profile, files, passes }],
  settings: { tracker, mergeMethod, checks, commits, prFormat, identity, inProgressLabel },
  approval: ["<each thing approval writes or starts>"],
});
```

Pass every PR in merge order. `profile` is the PR's work profile when it
has its own (leave it out to use the ticket's), `files` the paths it is
expected to touch, and `passes` its `Passes:` line. A setting step 1 inferred
rather than read goes in as `{ value, inferred: true }`. `approval` lists the
writes below (sub-issues, the comment, assignee, label, Status, App-routed
PR creation); `wf.split` adds the first launch itself. It reads this
thread's running model from T3, resolves each PR's worker and reviewer
with what selected each, names any override it could not apply and why,
says who picks a deferred reviewer and when, and never picks a pool
account. It returns `{ id, markdown, profiles }`: `profiles[n - 1]` is
PR n's resolved work profile, or null. Show `split.markdown` in this thread
as the split. When the user
asks for changes, call `wf.split` again and show the new one.

Show the split under the action line "approve this PR split, or reply with
changes", and wait for approval. Send that gate with `plan: split.id`
(`wf.send({ kind: "gate", gate: "split", body, options, plan: split.id })`):
the board shows the plan on the card's Full message and in the ticket's
drawer, and a thread parent gets it under the body. A later message in this
thread does not change it. The board's answer names the plan its card
shows (`(its card shows **Split plan p3**)`): act only on an answer for
your latest `split.id`. An answer for an earlier plan approves that plan,
not the newer one, so show the latest split and ask again.

`split.markdown` already lists the settings from step 1 (inferred ones
marked), the resolved delivery stages with each stage's scope, gate, `paths`
filter and watch and the `closeAfter`, the Passes and Review lines, each
PR's work profile and where it came from, and each PR's worker and reviewer.
`split.markdown` is the only place the split names models, reviewers and
publishing passes. Never list them again from `wf.slot`: a `wf.slot` lookup
resolves for this thread, not for the PR's worker, and can name a different
reviewer than the plan. Under the split, add only what the plan leaves out:
for a deploy skill with tag families, the family its rules pick for the
expected paths; that approval runs the passes, but anything they lead to that
the repo's rules reserve for a person, and any GPU use, still comes back as a
gate; and, with tracker `github-issues`, what approval also does to the issue: any new sub-issues the split proposes to
create, the split posted as a comment, the
issue assigned to the user when it has no assignee, the in-progress label
added when the repo has one, and the issue's Status moved to In progress
([Issue Status](#issue-status)). On a GitHub repository routed through
Inspan's configured `githubApp`, also state under the split that approval
explicitly authorizes workers to open PRs with App-routed `gh pr create`
through Inspan's `gh` shim instead of T3's `pull_request_create`. The approval is the user's confirmation of those writes and that PR-creation
path. Once split approval arrives, always re-run [Check for existing open PRs or
MRs](#check-for-existing-open-prs-or-mrs) before the first claim write (exempt
only the individual PR/MR repo+number(s) the user already explicitly approved
proceeding past, never skipping the reread); if any new matching open PR/MR
appeared while awaiting approval, stop and open the `existing_pr` gate before
writing to the issue. Then, with tracker `github-issues`:

1. When the split proposes new sub-issues for an epic, file the batch in one
   `wf.fileIssues` call with `parent` set to the epic, `blockedBy` linking
   phases in order through symbolic local `id`s, and `track`, `priority` and
   `touches` filled in; `wf.fileIssues` writes the canonical `## Flow` block
   with real `#N` references and wires native GitHub sub-issue and blocked-by
   links. Replace each proposed sub-issue identifier in the split with the
   created `#N` issue number before step 2 posts the split and before step 3
   launches workers, and use that number for the PR's sub-issue reference, its
   `issue` identity, and its branch name.
2. Post the split as an issue comment through the Publishing section
   (`gh issue comment <n> -R <repo> --body-file <file>`). The comment
   carries the numbered PRs and the settings, never the models, instances,
   pools or accounts from `split.markdown`. From the Review line keep the
   skill names and drop their arguments, which can name a provider instance
   or model.
3. When the issue has no assignee: `gh issue edit <n> -R <repo>
   --add-assignee @me`. Leave an existing assignee alone.
4. When the repo has an in-progress label: `gh issue edit <n> -R <repo>
   --add-label <label>`, and remove any not-started label the repo's
   conventions replace it with.
5. Ensure the issue's Status is In progress via `wf.issueStatus` whenever this
   thread lacks confirmation that inspan already moved it at launch (always call
   `wf.issueStatus` after split approval and the post-approval PR check clear on
   manual board launches, since inspan defers Status on open PRs or failed PR
   checks; `wf.issueStatus` is a no-op when already In progress)
   ([Issue Status](#issue-status)).

With a non-GitHub tracker (`jira`, `gitlab-issues`, or another tracker the
repo names), skip `gh issue comment` and `gh issue edit`, and item 5's
Status write.

Workers never write to the issue except through their commit trailers and
`Refs` lines (`Refs #<n>` for `github-issues`, or `Refs <ticket ref>` such as
`Refs PROJ-123` for a non-GitHub tracker).

### Epic runs

An epic's sub-issues run as a flow run: each one launches as its own board
ticket once its blockers close. This thread is the epic's **watcher**. It
takes none of the sub-issues and launches no workers.

1. **The offer.** When the brief says the epic's sub-issues already run as
   flow run `<id>`, go to item 3. When the brief says inspan put a run card on
   the board, the link already holds the `epic_run` gate: end the turn.
   Otherwise, when `(await wf.flow()).launch` is `off`, write the split below
   as for any issue. Otherwise preview the run with
   `await wf.flow.preview({ epic: "<owner>/<repo>#<n>" })`. When it throws,
   or its `start` and `wait` are both empty, write the split below. Otherwise
   send the `epic_run` gate with the
   action line `reply "start run" to run the <N> open sub-issues of <label>
   as a flow run (<a> start now, <b> wait, <c> skipped), or "split
   serially", here: <issue URL>`, with
   `options: ["start run", "split serially"]`, and end the turn.
2. **The answer.** `await wf.gate({ clear: true })`, then act on it:
   - `Flow run <id> started for epic ...`, inspan's own message: go to item 3.
   - "start run" on this thread's own gate: re-run [Check for existing open PRs
     or MRs](#check-for-existing-open-prs-or-mrs) on the epic and all paginated
     open sub-issues first (exempting only individual PR/MR repo+number(s) the
     user already explicitly approved, opening an `existing_pr` gate if any new
     unowned open PR appeared while awaiting approval), then call
     `await wf.flow.start({ epic: "<owner>/<repo>#<n>" })` (passing
     `allowOpenPrs: ["<repo>#<p>", ...]` when proceeding past specific epic
     open PR(s) the user explicitly approved). Its start message follows; go to
     item 3 when it arrives.
   - "split serially": re-run [Check for existing open PRs or
     MRs](#check-for-existing-open-prs-or-mrs) on the epic and all paginated
     open sub-issues first (exempting only individual PR/MR repo+number(s) the
     user already explicitly approved, opening an `existing_pr` gate if any new
     unowned open PR appeared while awaiting approval), then write the split
     below.
   - `No flow run for epic ...`, inspan's own message: nothing is left for
     a run to start, for the reasons it gives (most often each open
     sub-issue already has its own ticket). Show the user an action line
     with those reasons: `reply "split serially" to work the epic's
     open sub-issues in this thread, or "close" to stop here`. "close"
     runs step 5 items 6 and 7.
3. **Post the split.** Read the run from `await wf.flow.runs()`. Post it as
   an issue comment through the Publishing section: the run id, each member
   with its status and what it waits on, and the nested epics the run goes
   through, its `nested`. Then do step 2's items 3
   to 5 (assignee, in-progress label and Status). Then
   `await wf.gate({ open: "epic run <id>" })` and end the turn.
4. **Rulings.** A decision the user gives about the epic, here or on the
   board, such as a dropped sub-issue or a changed scope, goes on each
   sub-issue it affects as an issue comment through Publishing, where that
   sub-issue's ticket reads it. A sub-issue the user drops is closed as not
   planned with that comment (`gh issue close <s> -R <repo> --reason "not
   planned" --comment "<text>"`), and its Status moved to Not planned.
5. **A nested epic done.** On `Every sub-issue of nested epic ... is
   done` (or `done or skipped`), take the nested epics it names in the
   order given, deepest first. Close each one whose sub-issues are all
   closed on GitHub, with the outcome as the comment through Publishing,
   so the issues it blocks can launch, and move each one you closed to
   Done. When the message names a skipped sub-issue, show the user an
   action line naming it, as item 6 says. Leave the gate open.
6. **The end.** On `Flow run <id> finished`, check every member and nested
   epic on GitHub. Close each nested epic whose sub-issues are all closed,
   then the epic, each with the outcome as the comment through Publishing,
   and remove the in-progress label. Move each nested epic you closed here
   to Done; the epic's own moves at the handoff
   ([Issue Status](#issue-status)). When a sub-issue is still open, show
   the user an action line naming it, and keep the gate open until they
   rule. Then step 5 items 6 and 7.
7. **A cancelled run.** On `Flow run <id> ... was cancelled`, show the user
   an action line: `reply "split serially" to work the epic's open
   sub-issues in this thread, "start run" to run them again, or "close" to
   stop here`. Both "split serially" and "start run" go as item 2 says
   (re-running [Check for existing open PRs or
   MRs](#check-for-existing-open-prs-or-mrs) on the epic and all paginated open
   sub-issues before proposing a serial split or calling `wf.flow.start`), and
   "close" runs step 5 items 6 and 7.

### Jira map runs

A Jira map's children run as a flow run: each one launches as its own board
ticket once its blockers are delivered in Jira and their tickets have closed.
This thread is the map's **watcher**. It takes none of the children and
launches no workers. On a connector-only Jira site, this thread also answers
the service's `Jira read request` and `Jira search request` wakes with
`wf.jira.answer` (as `inspan-workflow` says) so discovery and background
refreshes keep advancing.

**Tracker approvals.** Comments, status transitions and closes on Jira follow
the tracker's approvals: never write to Jira without the user's explicit
approval (and any approval gate required by the Jira connector or repo
conventions). Never substitute `gh issue close`, `gh issue comment`, `gh issue
edit`, or `wf.issueStatus` for a Jira comment, transition or close.

1. **The offer.** If the map already has an active or paused run, go to
   item 3. Match by site and key. If the brief announces a card or
   Launch returns `card: null` in `epicRun`, check `await wf.flow.runs()` for
   a run and `await wf.cards()` for a map offer before waiting. A run may
   have started while the ticket joined. A preview with no `card` field
   means no offer will follow.

   **Existing card.** Keep the board's `epic_run` gate. Never bypass the
   card with a direct start. Check the destination in **Preview run…**.
   Explain any problem and the recovery choices below alongside the card.
   After correction use **Retry** for a failed preview or partial read.
   The board asks no agent, so when its preview or start says the map could
   not be read, discover the map as below first, with `retry: true` once the
   user has corrected what failed. Then ask for **Retry**.
   For routing or other holds on a complete read, reopen **Preview run…**.
   Both refresh the preview without answering the card or waking the
   ticket. The user can choose **split serially** or tell you to stop.
   If every child has finished or is already covered, **Close empty offer**
   rechecks membership and coverage and notifies the watcher without
   starting a run. Wait for the answer (item 2).

   **Without a card or run**, check `await wf.flow()`. If flow is disabled or
   `launch` is `off`, write the usual split. Otherwise use the map's trusted
   browse URL as `epic` throughout preview, retry and approved start. Keep
   the site and context path, as in `https://jira.example.org/jira/browse/PROJ-1`.
   Use a bare key only when no trusted URL is available and `trackers.jira`
   maps its prefix to the site. Never guess a site from a bare key.

   If Launch already reported a failure, begin with that reason. For a
   new preview and on every retry, discover the map, then call
   `await wf.flow.preview({ epic })`. When preview throws, counts,
   membership and skip reasons are unknown.

   **Discover.** Call `await wf.flow.discover({ epic })`. It reads the map,
   its backlink search and children, and asks this thread for whatever the
   service can't read. It starts nothing and approves nothing. Act on
   `status`:
   - `waiting`: end the turn. Each `asked` entry arrives as a
     `Jira read request` or `Jira search request`. Answer all you have
     together, in one `execute` call, then discover again. Expect up to three
     rounds: the map, then its search and listed children, then children only
     the search found. When every entry left has `waitsOn`, another thread
     was asked and its answer won't wake this one, so use recovery below.
   - `incomplete`: show each `failed` entry's `why`. If
     `membershipConfirmed` is `true`, preview, and name the children in
     `failed`: a run approves them too, but holds each one until Jira answers
     for it in full. Otherwise use recovery below. Only
     after the user's `"retry"`, pass `retry: true` on the first call:
     without it a failed or refused answer is served for five minutes.
   - `complete`: preview in the same turn. Connector answers last five
     minutes.

   When the map and all its children are on sites bound to an upstream
   (`upstream` and `adapter` under `trackers.sites`), discovery asks nobody
   and one call reads the whole map. Every read is live, so no answer expires
   and `retry` changes nothing. A child on a connector-only site still arrives
   as a request. Follow `next`.

   - **Missing site.** If the key has no site mapping, ask for the trusted
     browse URL or a confirmed site mapping. Choosing a T3 project supplies
     no site.
   - **Failed Jira read.** Give the safe reason from the brief,
     `epicRun.unread` or the preview error. Name the site including its
     context path. Project routing cannot fix a Jira read. Direct connector
     reads leave Inspan's cache unchanged. Launch, preview and start open
     no connector requests. They can reuse answers less than five minutes
     old to Inspan's own requests for the map, backlink search and children,
     which discovery makes.
     Use `wf.jira.answer` only for requests you receive. With no approved
     connector for the site, answer `noConnector`, then ask for the connector,
     or for a signed-in Jira CLI or an upstream with its adapter under
     `trackers.sites` for that exact site. For a configured reader, check
     sign-in, map and child browse permissions and JQL search access before
     retrying. When the reason names an upstream, that upstream is the site's
     only reader: ask for that problem to be fixed, never for a CLI or a
     connector. `inspan doctor` shows whether it is connected and offers the
     tools the site needs.
   - **Incomplete membership.** When `membershipConfirmed` is `false`, show
     `missing` and explain what needs correcting before retry.
     Keep start unavailable even if the preview lists runnable children.
   - **Unrouted children.** List every `unrouted` child by URL and `why`
     from `skipped`, even when others can run. Use the full
     `epicRun.preview.skipped` or refresh the preview if the brief cuts
     the list short. Check `trackers.jira` and `trackers.hosts` for each
     destination.

   **Check every project pin**, including on a board offer. A single
   `project` routes every child sharing the map's site and key prefix.
   Show the destination and confirm they all belong in that project.
   Never infer a blanket route from the current checkout. If matching
   children span repositories, hold unresolved work for an explicit
   routing decision.
   - On a board offer, retry cannot change the card's project. If it
     conflicts, do not start. Ask the user to decline with **split
     serially** or stop. Confirm routing before any work proceeds.
   - Without a card, pass the same `project` for preview and approved start
     only when confirmed. Otherwise omit it.

   **Recovery.** For any of these problems or another preview failure, show
   the reason and the correction. Without an existing card send the
   `epic_run` gate with `reply "retry" after correction, "split serially" to
   plan the work here, or "stop" to leave the map open`, with
   `options: ["retry", "split serially", "stop"]`. Wait for the choice before
   proposing a serial split. Retry launches no children, writes nothing to
   Jira and grants no approval.

   **Successful preview.** When `start` and `wait` are both empty, write the
   usual split only if the read is complete and every child is finished or
   already covered. Otherwise show the holds and use recovery above.
   When work can start or wait and the checks above pass, present the
   fresh plan and destinations for approval. Send
   the `epic_run` gate with `reply "start run" to run the <N> children of
   <label> as a flow run (<a> start now, <b> wait, <c> skipped), or "split
   serially", here: <browse URL>`, with `options: ["start run", "split serially"]`.
   Keep the preview's `membership` and end the turn.
2. **The answer.** On a `"retry"` reply (typed or selected), recheck
   `await wf.flow.runs()` and `await wf.cards()` first. Watch an active or
   paused run (item 3). If the board's run offer is still open, keep its
   gate open, discover with `retry: true` and use
   **Preview run…** for retry and approval. Otherwise clear the answered
   gate (`await wf.gate({ clear: true })`) and repeat item 1 after correction,
   with `retry: true` on its first discovery.
   Ask for fresh approval on success.

   For other answers clear the gate (`await wf.gate({ clear: true })`):
   - `Flow run <id> started for Jira map ...`, inspan's own message: go to
     item 3.
   - `"stop"`: finish with step 5 items 6 and 7 without changing Jira.
   - `"start run"` on this thread's own successful preview gate: the approval
     can outlive the five-minute answers, so discover again until `complete`.
     The approval holds meanwhile for the previewed `membership` alone. Only after
     explicit approval call `await wf.flow.start({ epic, membership })`,
     including the same confirmed `project` if used. If membership changed,
     the start throws: return to item 1 for a new preview and approval. If it
     says the map could not be read, an answer has just expired: discover and
     start once more. On the start notice go to item 3.
   - `"split serially"`: write the split below. Keep unresolved destinations
     on hold. The split still needs approval before launching a worker.
   - `No flow run for Jira map ...`, inspan's own message: **check
     `await wf.flow.runs()` first**; if an `active` or `paused` run for this
     map already exists (a run can start while the spent-card notice waits in
     the outbox), go to item 3 and watch it instead. Otherwise nothing is left
     for a run to start, for the reasons it gives. Show the user an action line
     with those reasons: `reply "split serially" to work the map's open
     children in this thread, or "close" to stop here`, with
     `options: ["split serially", "close"]`. `"close"` runs step 5 items 6 and
     7 without mutating Jira unless the user approves a Jira write.
3. **Watch the run.** Read the run from `await wf.flow.runs()`. If the user or
   repo conventions ask for a run summary comment on the Jira map, get
   approval under the tracker's approvals first (never `gh issue comment`).
   Then `await wf.gate({ open: "map run <id>" })` and end the turn. Answer any
   `Jira read request` or `Jira search request` wakes while the run is open,
   leaving the watcher gate open.
4. **Child decisions.** When inspan sends `Flow run <id> for Jira map ... has
   ... that needs a decision`, each unresolved child decision arrives once per
   watcher binding (not on every refresh). Read the notice and
   `await wf.flow.runs()`. Because a ticket holds only one non-PR gate card at
   a time (opening another supersedes the earlier unanswered card, and
   `wf.gate({ clear: true })` clears open non-PR gate cards), keep only **one**
   `map_decision` gate open at a time: when a notice names several children or
   another decision arrives while a `map_decision` gate is open, either ask for
   their rulings together in one gate or hold the remaining decisions across
   turns and open the next `map_decision` gate only after the current one is
   answered. For each child, name the child, its status/reason and the choices,
   act on the user's ruling, and reopen
   `await wf.gate({ open: "map run <id>" })` once no pending decisions remain:
   - **Launch failed** or **stalled** (ticket closed while Jira is still open):
     offer `"retry"` and `"drop"` (or settling the ticket directly in Jira).
     - `"retry"`: call
       `await wf.flow.retry({ run: "<id>", child: "<key or browse URL>" })`
       (pass the browse URL when two Jira sites share a key).
     - `"drop"`: call
       `await wf.flow.drop({ run: "<id>", child: "<key or browse URL>" })`.
       This drops the child from the run without changing Jira; dependents
       blocked by it become `blockerDropped`. Only comment on or transition
       the child in Jira if the user approves that write under the tracker's
       approvals.
   - **Blocker dropped** (`blockerDropped`): ask whether to drop the blocker
     link in Jira, retry a hand-dropped blocker with `wf.flow.retry`, or move
     the held child to a dropped status in Jira (each Jira write through the
     tracker's approvals).
   - **Unapproved** (a new child joined the map) or **left the map** (`left`):
     ask whether to preview again with the same map URL and confirmed
     project, or leave it out / update Jira. Check membership and routes
     as in item 1 and get fresh approval before starting with the new
     `membership` as in item 2. Keep watching the existing run.
   - **Skipped** or **ambiguous** for any other reason (`ambiguous reference`
     on the map itself, `unresolved`, `unconfirmed`, `contradictory parents`,
     `dependency cycle`, `external blocker`, `unreadable`,
     `unreadable blocker`, `unrouted`, `in another run`): show the reason so
     the user can fix the Jira reference, permissions, or `trackers.jira`
     routing, or settle the child in Jira.
5. **The end.** On `Flow run <id> finished for Jira map ...`, **check
   `await wf.flow.runs()` first** on every terminal report (a later run can
   start while a report waits in the outbox): if a newer run for this map is
   still `active` or `paused`, keep watching it instead of closing the map; if
   a newer run has already ended, account for its outcomes too. The report
   names every approved child's outcome (`delivered in Jira`, `dropped in
   Jira`, `dropped from the run by hand`, or `left the map`, including children
   removed on re-approval) and any candidates left outside the run (including
   children held by another run or ambiguous references on the map). **Keep the
   map open until every child has an outcome someone accounted for:**
   - If any child is still open in Jira (for example, dropped from the run by
     hand without a terminal Jira status) or an outside candidate has no
     ruling yet, show the user an action line naming each child and its
     outcome and wait for their ruling before closing the map.
   - Once every child's outcome is accounted for, ask for approval before
     writing any closing comment or terminal status transition on the Jira
     map, following the tracker's approvals (never use `gh issue close` or
     `wf.issueStatus` for a Jira transition).
   - Once any approved Jira comment or transition finishes (or the user
     declines Jira writes), clear the watcher gate and finish with step 5
     items 6 and 7, carrying every child's outcome in the `handoff` body.
6. **A cancelled run.** On `Flow run <id> for Jira map ... was cancelled`,
   **check `await wf.flow.runs()` first** on every terminal report: if a newer
   run for this map is still `active` or `paused`, keep watching it instead of
   closing the map; if a newer run has already ended, account for its outcomes
   too. The notice lists each child's outcome at cancel time (marking Jira
   status as unverified or unknown when no fresh post-close read was available)
   along with any outside candidates or incomplete-inventory notice; waiting
   children left the flow and running tickets go on. Otherwise show the user
   an action line naming the remaining children: `reply "split serially" to
   work the map's open children in this thread, "start run" to preview and
   start a new run, or "close" to stop here`, with `options: ["split serially",
   "start run", "close"]`. `"split serially"` writes the split below.
   `"start run"` returns to items 1 and 2 for a fresh preview and approval.
   On `"close"`, **keep the map open until every child (including
   still-running tickets, unlaunched children, outside candidates, and children
   whose Jira status was unverified) has an accounted-for disposition**:
   preview the map if cancel did not have a fresh full read, do not request
   approval for a terminal Jira transition on the map while any child's outcome
   is still unresolved, follow the tracker's approvals for any Jira comment or
   transition, and carry every child's disposition into step 5 items 6 and 7
   (`handoff` / closed).

## 3. Launch a worker

For PR n:

PR n's **profile** is `split.profiles[n - 1]` for a PR of the approved
split. For a launch outside the split, or on a ticket with no plan, it is
the work profile you chose for that launch, if any. Leave `profile` out
wherever it is null.

1. Re-run the open PR/MR check and the branch-name check from step 2 before
   opening a worker link or launching a worker (for the issue and PR n's
   sub-issue when it has one), because a contributor can open a PR/MR or take
   the branch name between the split and the launch. When a new unowned open
   PR/MR appeared (one the user has not explicitly approved proceeding past),
   stop before calling `wf.openChild` or `t3_thread_launch` and open the
   `existing_pr` gate from step 2. When the branch name is taken now, give it
   the next free suffix and tell the user. Then fill in the launch brief below
   with the final name.
2. Look up the worker model with `await wf.slot("models", { profile })`,
   passing PR n's profile, as
   [Looking up slots in a role](../inspan-workflow/slots.md#looking-up-slots-in-a-role)
   says. Its `worker` entry carries `modelSelection` (or `null` for
   provider default, or `{ pool: "<name>" }` for a pool). When
   `models.worker` is a list, the entry is the chosen one: read
   `modelSelection` the same way, and name `reason` when `skipped` is not
   empty ([A list on the ticket or worker model](../inspan-workflow/slots.md#a-list-on-the-ticket-or-worker-model)).
   When `worker.source` is `"launch"`, the user chose this worker model for
   this ticket. If `worker.problem` is set or `worker.modelSelection` is null,
   launch nothing. Report the problem to the user and wait for a decision.
   For other sources, a `problem` skips the slot and the worker gets this
   ticket's own model (item 4). For a pool, pick
   the instance now with `await wf.pick({ pool: "<name>" })`, as
   [A pool on a model slot](../inspan-workflow/slots.md#a-pool-on-a-model-slot)
   says.
3. `const { brief } = await wf.openChild({ role: "worker", label, issue, parentIssue, part, profile, plan, pr })`,
   with the worker's **label**, identity, **profile**, **plan** and **PR
   format** (`pr`, below the table).
   The `profile` goes onto the worker's link, so its review, passes and
   `wf.pr` checks resolve through it. `plan` is `split.id` for a PR of the
   approved split, left out for a launch outside it. With `plan`, `part`
   must be `n/N` for that split, and inspan ties this launch to PR n of
   that plan, which item 6 checks:

   | Field | GitHub sub-issue `#<s>` | GitHub issue, or no issue | Non-GitHub ticket (Jira, GitLab) |
   |---|---|---|---|
   | `label` | `#<s> (#<n> n/N)` | `<#n or slug> PR n/N` | `<KEY-N or #n> PR n/N` (such as `PROJ-123 PR 1/2`) |
   | `issue` | `<owner>/<repo>#<s>` | `<owner>/<repo>#<n>`; left out with no issue | `KEY-N`, `<host>/KEY-N`, `<host>/<scope>#<n>`, or the canonical URL |
   | `parentIssue` | `<owner>/<repo>#<n>` | left out | parent slug in the same format, else left out |
   | `part` | `n/N` | `n/N` | `n/N` |

   For a non-GitHub ticket, reuse the `issue` slug from this thread's own
   `wf.join` or `wf.init` call (or derive it from the ticket ref): `KEY-N`
   for a bare Jira key, `<host>/KEY-N` for a standard
   `https://<host>/browse/KEY-N` URL, `<host>/<scope>#<n>` for a standard
   `https://<host>/<scope>/-/issues/<n>` GitLab URL, or the full canonical
   URL when it carries a non-standard port, `http://`, or a Jira context path
   (passing the ticket URL itself also works; `inspan` normalizes it to the
   canonical slug). Use `<host>/KEY-N PR n/N` when disambiguating two Jira
   hosts on the same key.

   `pr` is the PR description format from step 1, which inspan checks the
   worker's opened PR against: `{ format, sections, passes, mergeOnly, method }`.
   `format` names the format skill (`"pr"` for the `pr` skill, which also
   requires its Summary, Evidence and Merge Danger sections and their
   elements). `sections` maps each further heading the repo requires, such
   as a PR template's, to the text it must hold (`{ "Compatibility": [] }`).
   `passes` lists the PR's `Passes:` line. `mergeOnly: true` marks a
   targeted fix PR (see "Ready to merge"). `method` is the merge method
   above; with it, inspan merges the PR on the user's answer to its merge
   card ("On the user's word"). With no format set by the repo, leave
   `format` out and pass `pr: { method }`, or `pr: { mergeOnly: true,
   method }` for a targeted fix.

   The sub-issue leads the label because T3's sidebar shows only about 28
   characters of a title. Put `brief` verbatim in the launch brief. The
   worker binds the link when it joins.
4. Call `t3_thread_launch` with:
   - `title`: `<label>: <PR title>`
   - `modelSelection`: for a pool, the pick's `modelSelection`, as it
     is; otherwise `worker.modelSelection` when non-null; otherwise this
     ticket's own selection, read with `t3_thread_configure` passing only
     this thread's `threadId`, as the plan says. A launch inside `execute`
     does not inherit the ticket's model on its own.
   - `workspaceStrategy`: `{type: "worktree", baseRef: "main", branch:
     "<branch>", startFromOrigin: true}`
   - `message`: the filled brief.
5. For a pool, report the launched thread with `wf.picked`, as
   [A pool on a model slot](../inspan-workflow/slots.md#a-pool-on-a-model-slot)
   says.
6. Check the launch against the split:
   `const r = await wf.split.launched({ plan: split.id, pr: n, thread: <threadId>, pick: <the pick's pick, for a pool> })`.
   It reads the worker's model, effort, instance and branch from T3, the
   pick's reason and every account it skipped (such as one held at its
   reserve), stores the launch on the plan, where the board shows it under
   PR n, and returns `{ differences, asPlanned, verified, line }`. A branch
   other than PR n's, such as one item 1 gave a suffix, shows as a
   difference. `verified` is false until T3 reports the model the worker's
   launch run executed, and `line` then marks the reading unverified. It
   refuses, and stores nothing for, a thread this ticket did
   not launch, one item 3 did not open with this `plan` for PR n, a pick
   not bound to that thread, and a launch T3 has not reported a model for
   yet (call it again shortly). inspan ties the thread to its link when
   item 4's `t3_thread_launch` runs inside `execute`; a thread launched
   outside it is known once it joins.
7. When the worker runs another model, effort or instance than item 4 asked
   for (named in `r.differences`), call `t3_thread_configure` with the
   `threadId` and item 4's `modelSelection`, tell the user, and call
   `wf.split.launched` again. The plan keeps the first reading as a note on
   that launch.
8. Send `r.line` up with `wf.send({ kind: "note", body: r.line })`. When
   `asPlanned` is false, `line` names each difference from the plan. `line`
   names accounts and instances: keep it out of issue and PR comments.
9. Tell the user the worker is running with `r.line`, which carries its
   `link`, and end the turn.
10. When `r.verified` was false, call `wf.split.launched` for that worker
    again at each of this ticket's next two wakes while the worker runs.
    Send the new `line` up, as item 8 says, once it is verified or differs,
    and stop there. After two unverified tries, leave it: the plan and the
    board keep it marked unverified.

A launch outside the split, such as a targeted fix PR, and any launch on a
ticket with no plan skip items 6 to 8 and 10. In their place, read the
worker's model and effort with `t3_thread_configure`, passing the
`threadId` and no `modelSelection`. When they differ from item 4's, call it
again with item 4's `modelSelection` and tell the user. Then read the model
its current run executed with
`t3.thread_read({ threadId, limit: 1, runLimit: 5 })`: the `executedModel`
of the run in `recentRuns` whose `runId` is the thread's `activeRunId`,
else its `latestRunId`. Send one line up with
`wf.send({ kind: "note", body })` naming the worker's model, verified by
that `executedModel` or marked unverified when there is none, its effort,
instance, any pool pick and its skipped accounts, and its `link`, tell the
user the same, and end the turn. Keep that line out of issue and PR
comments too.

### Launch brief

```markdown
# <#n or ticket ref: issue title, or the request in one line>

Tracker: <tracker from step 1: github-issues, jira, gitlab-issues, or none>
Issue: <issue URL or ticket ref, or "none">
Sub-issue: <the PR's sub-issue URL or ref, or "none">
PR <n> of <N>: <PR title>
Scope: <the PR's scope from the split; for a non-GitHub ticket the worker
cannot read itself, include the relevant ticket details>
Acceptance: <the PR's acceptance line>
Branch: <branch>
Delivery: <resolved steps summary, e.g. merge, tag-deploy (merge -> deploy),
or the ordered steps with their scopes>. The orchestrator runs every delivery
stage; you never merge, tag, or deploy. You hand off once your PR's
`pr`-scoped stages finish.
Later PRs (out of scope): <titles of PRs n+1..N, or "none">
Passes: <the PR's `Passes:` line from the split, in order, or "none">
Profile: <the PR's work profile, or "none"; its link carries it>

## Previous handoff
<the previous worker's handoff block, verbatim, or "none">

<the `brief` block from wf.openChild, verbatim>

## Repo rules
Follow AGENTS.md, CLAUDE.md, CONTRIBUTING.md, README.md and docs/agents/ in
this repo. They set the identity, commit trailers, tests, version bump, and
done-checks, and they outrank this brief.
Identity: <the bot the repo names, or "the user's own: <name> <email>,
gh login <login>">. <On a GitHub repository routed through Inspan's
configured githubApp, append: "The user explicitly requests App-routed
`gh pr create` through Inspan's `gh` shim for PR creation, followed by
`link_pull_request`; do not use T3 `pull_request_create`." Omit this
sentence on non-routed GitHub repositories and other forges.>
Checks: <the commands from step 1>.
PR format: <the format from step 1, for example "the `pr` skill">. Write
the description with it, through the Publishing section of the procedure.

## Procedure
Invoke the inspan-worker skill and follow the inspan-worker procedure
inline, in this thread, from step 1. In a harness with no Skill tool,
such as Antigravity, read `~/.agents/skills/inspan-worker/SKILL.md` and the
`procedure.md` beside it, and follow them.
```

A brief never tells the worker to request a bot review without checking
that reviews are paused.
CodeRabbit reviews each push by itself until its status comment on the PR
says reviews are paused, as the repo's `CONTRIBUTING.md` says; only then
does an agent post `@coderabbitai review`, once after a push. When a brief
lets the worker report ready whatever CodeRabbit's state, that covers its
review decision, never its check: the worker reports ready only once that
check on the head has finished.

## 4. Between workers

Every worker message opens with an `[inspan` header (`[t3cm` when it was
queued before the upgrade to inspan) and needs no command
before you act. A message about a closed link no longer arrives. The body
says which part below handles it: a blocker or a worker's own gate is the
next three paragraphs, "PR opened", "ready to merge" and "updated" are the
sections "PR opened", "Ready to merge" and "PR updated", and the `handoff`
is "The handoff". A `note` never wakes this thread; it shows in the digest.

On the board, a worker reports its PR with `wf.pr`, and inspan runs those
three sections in code. It checks an opened PR's Publishing line and
description and sends the worker any rewrite request. It records an updated
head and drops the merge card for the old one. On ready to merge, it
verifies the PR on its forge, GitHub or a tracked GitLab host, and opens the
merge card with the answers the delivery slot calls for. Each shows up as a
"handled for you" line in the digest, and none wakes this thread. A worker's
PR message reaches this thread only when inspan could not decide: it ends with
"inspan left this to the ticket: <why>". Then run its section below.

On the board, inspan handles a worker's blocker, and every gate it opens
other than `merge` and `delivery:<id>`, without this thread. It puts each
on the board as a card tagged with the worker, and sends the user's answer
straight to the worker when it is one of the card's buttons or "hold".
Each step shows up as a "handled for you" line in the digest of this
thread's next wake. Any other answer arrives here as an `[inspan reply]`
saying the worker still waits on it, and so does an answer that starts with
"merge": decide what it asks of the worker, send that with `wf.reply`, then
end the turn.

**The user is discussing a card.** An `[inspan reply]` that opens "The user
asks about <id>" is a question, not a decision, and the card stays open on
the board. Answer it on the card with
`await wf.cardReply({ card: "<id>", ask: "<ask id>", body: "<answer>" })`,
with the ask id the message names, never only in this thread: the user
reads the answer on the card and picks there. Read what you need first (the
card's text, the worker's thread with a short `t3.thread_read` peek). Leave
the card's gate open (no `wf.gate({ clear: true })`, no new gate), then end
the turn. The user's pick arrives later as an ordinary `[inspan reply]` or
goes straight to the worker.

When the message says the question came "with Discuss", it is always a
question. When it says "in a typed reply that reads as a question" and the
text is really a decision (such as "do it"), act on it as one instead: send
the worker its answer with
`wf.reply({ ask: "<ask id>", body })`, as the message spells it, which goes
to the card's worker and resolves the card, or act on your own card and clear its gate.

**A reply about a card that is really a question.** If an `[inspan reply]`
about a card is a question, not a decision, answer it with
`wf.reviveCard`, never only in this thread. This covers a reply that opens
"The user says <text> about <id>": inspan took the text as an answer and
closed the card, so a follow-up is needed before the gate can move. Send
`await wf.reviveCard("<id>", { answer: "<your answer>" })` before you clear,
reopen or replace the card's gate, since after that it cannot come back. The
card comes back on the board with the same buttons, the user's text as a
question and your answer under it, and its gate stays open. Then end the
turn. The
user's pick arrives later, here or at the worker. You can revive your own
cards, and the cards your workers sent past you, within 24 hours of the
answer. When it throws that several cards with that id were answered, pass
`msg`, the handle in the reply's header (`msg=m42`). A card still open
("The user asks about <id>") takes `wf.cardReply`, above.

Under an overseer thread, or with `relay` set to `false` for workers in
inspan's roles config, the worker's blocker or gate wakes this thread
instead.
Relay a blocker to the user as an action line with the command or link
the worker named. Sent up as a `blocker`, its `ask` is the text after the
marker on the worker's first `**ACTION NEEDED:**` line, cut to one question
of at most 300 characters, and its `options` are the answers that ask names. Pass on the worker's `cause` too: it is the message's closing
`Cause:` line. When the user reports it cleared, tell the worker, then
end the turn.

Before it opens a PR, the worker runs the `review` slot's reviewer. When
that review gets stuck, or the reviewer cannot run, the worker sends the
open findings with both sides. When they wake this thread, relay them
under the action line "decide each open review finding: fix it, or ship
as is", or for a reviewer that cannot run, "open the PR without the
independent review, or fix the reviewer's route". Send the user's answer
to the worker, then end the turn.

### PR opened

This runs when an opened PR reaches this thread (above). On a GitHub
repository routed through Inspan's configured `githubApp`, `wf.pr` checks
the PR's forge author against the configured App bot and refuses mismatches
before merge; if an opened PR still reaches this thread (for example on a
fallback route or an unreadable App check), first verify `author` on GitHub
(`gh pr view <number> -R <repo> --json author,body`) matches the configured
App bot before doing anything else (including before advancing to "Ready to
merge" when the worker reported "Checks: none in this repo"). If `author`
does not match the configured App bot or cannot be verified, stop and
report the mismatch and remediation choices (close and reopen via
App-routed `gh pr create`, or review and merge manually) to the user before
merge. First check two
things. (a) The worker's message carries a `Publishing:` line that names the
brief's format and each pass. (b) The published description (`gh pr view
<number> -R <repo> --json body` on GitHub, or `glab mr view <iid> -R
https://<repo> --output json`, its `description`, on GitLab) has every
section and required element the format sets (for the `pr` skill: the
Summary, Evidence and Merge Danger headings, a fenced block under Summary,
`Before:` and `After:` under Evidence, and `Door:` and `Blast Radius:` under
Merge Danger), plus the issue reference line: `Refs #<n>` (and `Refs #<s>`
when the PR has a sub-issue) with tracker `github-issues`, or `Refs <ticket
ref>` matching the worker link's `issue` identity with a non-GitHub tracker
(`Refs PROJ-123` for a bare Jira key, `Refs PROJ-123 (<browse URL>)` or
`Refs <host>/PROJ-123` for a hosted Jira URL, or `Refs <issue URL>` / `Refs
<host>/<scope>#<n>` for GitLab). When either fails, send the worker "Rewrite
#<number>'s description through the Publishing section of the inspan-worker
procedure: <what is missing>."

On an untracked forge (step 1 item 3), start the merge watch now, as "The
merge watch" says for that case, at the head the worker named.

Then tell the user the PR is open, with its URL, so they can review it
while its checks run. When the worker reported "Checks: none in this repo",
go straight to "Ready to merge" below. Otherwise end the turn.

### PR updated

The worker pushed a new head. Note it: the merge gate and `wf.merge` take
only the head the worker last named. When a merge gate for an older head is
still open, clear it (`wf.gate({ clear: true })`). On an untracked forge,
update the merge watch's prompt with the new head. In a repo with no CI, run
"Ready to merge" at the new head, since no "ready to merge" follows.
Otherwise wait for the worker's "ready to merge" at the new head. End the
turn.

### Ready to merge

A worker's "ready to merge" message that reaches this thread (above), or
"opened" in a repo with no CI, starts the merge gate. The user's answer to
a merge card inspan opened arrives only when inspan could not merge on it
("On the user's word"); go straight there. Verify on the forge first.

- **GitHub:** `gh pr view <number> -R <repo> --json author,state,isDraft,headRefOid,mergeStateStatus,statusCheckRollup,files`,
  and `gh pr checks <number> -R <repo> --required` for the checks the base
  branch requires. On a GitHub repository routed through Inspan's configured
  `githubApp`, verify `author` is the configured App bot before opening any
  merge gate or invoking `inspan-merger`; if it does not match or cannot be
  verified, do not open a merge gate or auto-merge - stop and report the
  mismatch and remediation choices (close and reopen via App-routed `gh pr
  create`, or review and merge manually) to the user. The PR is open and
  not a draft, `headRefOid` matches the
  head the worker named (or starts with it when abbreviated), every check
  that counts (below) passed, and `mergeStateStatus` is `CLEAN`, `UNSTABLE`
  only from checks that do not count, or `BLOCKED` by a forge rule (such as
  `CODEOWNERS` or a review block) that a human must clear (still ineligible
  for autonomous merge; proceed so `inspan-merger` or the merge gate
  classifies the block and requests human action).
- **Tracked GitLab:** `glab api --hostname <host>
  projects/<enc path>/merge_requests/<iid>` shows `state` `opened`,
  `draft` false, `sha` matching the head the worker named, and
  `detailed_merge_status` `mergeable` (or a non-conflict approval block with
  green checks, which proceeds only to request human action). The MR's pipeline has `status`
  `success` (in a repo with no CI there is none, and the brief's checks
  below stand in). That pipeline is the MR's `head_pipeline`, unless its
  `ref` is a merge train's (`refs/merge-requests/<iid>/train`); then it is
  the newest non-train pipeline in
  `projects/<enc path>/merge_requests/<iid>/pipelines` whose `sha` is that
  head or whose `ref` is `refs/merge-requests/<iid>/merge`, the ref a
  merged-results pipeline runs on. A merged-results pipeline counts only
  when the head is one of the `parent_ids` of its commit
  (`projects/<enc path>/repository/commits/<pipeline sha>`). The statuses
  that count are that pipeline's own, from
  `projects/<enc path>/repository/commits/<pipeline sha>/statuses?pipeline_id=<pipeline id>&per_page=100`,
  and the head's external checks, such as CodeRabbit's, from
  `projects/<enc path>/repository/commits/<sha>/statuses?stage=external&per_page=100`.
  GitLab files every status posted through its commit status API in the
  `external` stage, on whichever pipeline at that commit took it, and the
  external read keeps it from any pipeline. Any other status from another
  pipeline at the head does not count. With no pipeline,
  only the external read applies. Read every page of each, until a page
  holds fewer than 100. None of them may block:
  `success`, `skipped` and `manual` pass, a pending or running one is
  waited out, and a `failed` or `canceled` one goes back to the worker. The changed files are the `old_path` and
  `new_path` of each entry in
  `projects/<enc path>/merge_requests/<iid>/diffs?per_page=100`, paged with
  `&page=<n>` until a page holds fewer than 100. When the entries cannot
  prove the list complete (fewer than the MR's `changes_count`, or a
  `changes_count` that is not a plain number, such as `1000+`), read the
  files from `git diff --no-renames --name-only <base sha>...<head sha>`
  after a fetch, with the base from the MR's `diff_refs.base_sha`.
- **Untracked forge:** the repo's documented status command shows the same
  facts.

The checks that count are the ones the PR's base branch requires, through
a ruleset or branch protection. A check the base does not require, such as
a `mutants` job, is advisory. Name it when it is pending or failed, and
neither wait for it nor send it back. When the base requires no checks at
all, every check on the head counts, CodeRabbit's and any other bot
reviewer's included. A pending check that counts is waited out (end the
turn; the worker reports again). A failing one goes back to the worker.
Where a repo enforces CodeRabbit's approval, the ruleset's required review
holds the merge and keeps `mergeStateStatus` at `BLOCKED` until it approves. In a repo with no CI, run the brief's checks on the
PR head yourself, in a detached temporary worktree that you remove
afterwards (`git -C <main workspace root> worktree add --detach <tmp path>
<head sha>`, run, `git -C <main workspace root> worktree remove <tmp
path>`), and name the result.

For a targeted fix PR launched to recover a failed `ticket`-scoped or
`closeAfter: "all"` `post-handoff` stage, override delivery to merge-only
(`options: ["merge"]`) so the fix PR does not re-run the repo's PR stages
or chain the failed stage onto its merge gate.

Otherwise, collect the PR's changed repo-relative paths (`files` on GitHub,
or the GitLab path set above) and look up `await wf.slot("delivery", { files })`
to filter steps with `paths` globs. For a follow-up PR fixing a failed
`pr`-scoped delivery stage (step 5), pass the union of the original PR's
`files` and all follow-up PRs' `files` in that recovery run (and retain the
failed stage and any remaining `pr`-scoped stages from the recovery run) so
a fix touching only workflow or config files never drops the failed stage or
earlier follow-up paths. Send a note for any stage in `skipped` (paths
unmatched) or any `skill` step whose skill is `status: "missing"`, and omit
those stages from the active list for this PR. On the last PR of the ticket
(`n === N`), also compute `await wf.slot("delivery", { files: combinedFiles
})` across all PRs of the ticket so `ticket`-scoped stages with `paths` are
filtered on the combined change.

**Autonomous merge (`merge` with `gate: "never"`).** When this is not a
targeted recovery fix PR and the first active step is the builtin `merge`
stage with `gate: "never"`, do not open a human merge gate immediately.
Invoke the bundled `inspan-merger` skill (or read
`../inspan-merger/SKILL.md` inline when no Skill tool is listed) and run its
full checklist against the PR at `headRefOid`:

- **PASS:** send the audit `note` `inspan-merger` specifies, then merge at
  that head using "On the user's word" items 2 to 4 (calling `wf.merge`,
  handling `merged` / `queued` / `waiting` / `refused`, deleting the remote
  branch once merged, advancing any later `pr`-scoped delivery stages, and
  telling the worker to hand off).
- **RETURN TO WORKER:** reply to the worker via `wf.reply` with the exact
  actionable gap(s) `inspan-merger` reported and end the turn.
- **ESCALATE TO HUMAN:** fall through to build and send the human
  `gate: "merge"` board card below, including the one-line reason
  `inspan-merger` deferred to a person.

Build the merge gate from the active steps starting at `merge` (keeping
`gate: "merge"` so the reconcile tracks the PR and holds approval to
`head <sha>`). Gather the maximal consecutive run of active non-manual
`gate: "chain"` stages immediately following `merge` that will run now: on
an earlier PR (`n < N`), stop at `scope: "pr"`; on the last PR (`n === N`),
continue into `scope: "ticket"` stages too; stop before any `kind: "manual"`
stage (a manual stage always requires explicit completion at its own
`delivery:<id>` gate) and never chain `scope: "post-handoff"` stages.
Build one explicit reply option per composable prefix of that run, longest
first, respecting the board's 8-option and 60-character-per-option limits
(always keep `"merge"`, dropping longest prefixes that exceed 60 characters
or the 8-option cap; any omitted tail opens its own `delivery:<id>` gate
when reached), and pass them explicitly via
`wf.send({ kind: "gate", gate: "merge", body, options })`:

- Single `merge` stage (including legacy `mode: "merge"`):
  `options: ["merge"]`, action line:
  "reply \"merge\" to merge #<number> at head <sha>, or review it first, here: <PR URL>".
- `[merge (always), deploy (chain)]` (including legacy `mode: "tag-deploy"`):
  `options: ["merge and deploy", "merge"]`. When `deploy` is a tag-deploy
  skill, take its tag family and next version from that skill's rules
  applied to the changed paths for the stage's scope (this PR's `files` for
  `scope: "pr"`, or the ticket's `combinedFiles` for `scope: "ticket"` on
  the last PR), say they are recomputed at deploy time, and use:
  "reply \"merge and deploy\" to merge #<number> at head <sha> and push <family>/v<next version>, or \"merge\" alone, or review it first, here: <PR URL>".
  For a non-tag skill, omit the tag wording and describe the stage plainly
  alongside `head <sha>` and the PR URL.
- Longer chain, such as `[merge (always), deploy (chain), verify (chain)]`:
  `options: ["merge, deploy and verify", "merge and deploy", "merge"]`,
  naming each composable prefix on the action line alongside `head <sha>`
  and the PR URL.

If the delivery slot defines no builtin `merge` stage, do not call
`wf.merge`: if the first active stage itself merges the PR, run or gate it
first; otherwise send `gate: "merge"` with `options: ["merged"]` asking the
user to merge the PR externally at `head <sha>` and reply `"merged"` (on a
linked ticket with reconcile on, the board's merged event also wakes this
thread; on a root ticket or when `board.reconcileIdleMinutes` is `0`, the
user's `"merged"` reply wakes it). In both cases, verify the merge on the
forge before deleting the remote branch, running post-merge stages, or
releasing the worker: `state === "MERGED"` on GitHub (`gh pr view <number>
-R <repo> --json state,mergeCommit`), `state` `merged` on a tracked GitLab
host (`glab api --hostname <host> projects/<enc path>/merge_requests/<iid>`,
with the merge commit in `merge_commit_sha`, else `squash_commit_sha`), or
the repo's documented merge-verification workflow on an untracked forge.

The action line names the head the user approves as `head <sha>`, with
the SHA at least 7 characters long. The board holds the approval to that
head: when the PR moves to another head first, the board drops the approval
and opens a new merge gate for the new head.

End the turn.

### On the user's word

On the board, inspan runs this section in code when the user answers a merge
card it opened with one of its buttons, and the worker's brief gave
`method`. It calls `wf.merge` at the card's head, holds a running check, a
queue or a review block in the merge wait, deletes the remote branch once
the forge shows the PR merged, and sends the worker "Merged #<number> at
<merge commit sha>. Hand off." when no `pr`-scoped stage remains. Each step
shows up as a "handled for you" line in the digest. This thread wakes only
when stages remain, with an `[inspan event from=inspan]` (`from=t3cm` from
a release before the rename) that says the PR is
merged, names the remaining stages and the ones the user's answer approved,
and says whether inspan told the worker. Run them from item 4. A merge inspan
could not decide arrives as the user's answer, as below. When inspan ran
`wf.merge` and the outcome was `refused`, or the call threw, the answer
ends with that outcome: act on it as item 2 says.

**"merge"** (or any approved chain prefix starting with `"merge"`, such as
`"merge and deploy"` or `"merge, deploy and verify"`):

Record the approved stage ids from the user's reply so later `gate: "chain"`
stages in that prefix run without a second gate.

1. Check the PR against the head the answered gate names: it is open, not a
   draft, and at that head, and no check that counts ("Ready to merge")
   failed, and take the full SHA from its `headRefOid` (`sha` on GitLab). A
   failing check that counts goes back to the worker, even when the forge
   would merge the PR anyway (`UNSTABLE`); an advisory one holds nothing. A
   check still running needs nothing from this thread: `wf.merge` holds the
   approval as `waiting` until it finishes, so the approved merge proceeds
   without a second "merge". `wf.merge` handles the merge state. A head that
   moved since that gate gets a new gate, not a merge.
2. Merge at that head with `wf.merge`. Never use `gh pr merge`,
   `glab mr merge`, or T3's merge button or PR action (Hard rules). Call
   `wf.merge({ repo: "<repo>", pr: <number>, head: "<sha>",
   method: "<merge method>" })`, with `repo` and `pr` as step 1 item 3
   notes them (`<host>/<full path>` and the `iid` on a tracked GitLab
   host). It reads per PR whether the repo has a merge queue (a merge
   train on GitLab). It queues the PR where there is one, merges it directly
   where there is none, and never turns on auto-merge. Tell the user the
   outcome in one line with the PR URL, and send it to the parent as a
   note. Then act on its `status`:
   - `merged`: go on to item 3 with its `commit`.
   - `queued`: name its `position`, and keep its `approval` id if starting
     a merge watch. End the turn and wait as "The merge wait" says.
   - `waiting`: the forge does not show the PR mergeable yet, because a
     check is still running, the forge has not computed the merge state, or
     a rule such as a review blocks it; name its `mergeState` (or its
     `reason` on GitLab), and keep its `approval` id if starting a merge
     watch. The board queues or merges it once the forge shows it
     mergeable at this head. A review block that the user merges over as
     an admin on the forge counts as the merge. End the
     turn and wait as "The merge wait" says.
   - `refused`: name its `reason`. A moved head goes through "Ready to
     merge" again for a new gate. A draft, or a PR that is not mergeable
     yet, goes back to the worker. A closed PR gets the gate "reopen
     #<number>, then reply \"merge\" to queue it again at head <sha>, here:
     <PR URL>". End the turn.
   - The call throws: the service's `gh` cannot reach GitHub, or its `glab`
     cannot reach the GitLab host. Tell the user what it says and end the
     turn. Their next "merge" runs this step again.
3. Only now that the forge shows it merged, delete its branch, unless
   the forge already did: `git -C <main workspace root> push origin --delete
   <branch>`. Deleting
   the head branch of an open PR closes the PR. The worker's worktree still
   has the branch checked out, so the local branch waits for The handoff.
4. Advance through the PR's remaining active `pr`-scoped delivery stages in
   order ("Delivery stages" below). When no active `pr`-scoped stage remains
   after `merge` (including single-stage `merge`, a `tag-deploy` whose
   deploy skill was skipped, or a pipeline whose later stages are all
   `ticket`-scoped or `post-handoff`), send the worker "Merged #<number> at
   <merge commit sha>. Hand off." and end the turn. Otherwise run or gate
   the next `pr`-scoped stage (using the approved chain prefix from the
   user's reply; if the user chose `"merge"` alone and a `gate: "chain"`
   `pr`-scoped stage follows, open `gate: "delivery:<id>"` with options
   covering its composable prefixes plus `"skip <id>"`, such as
   `["deploy", "skip deploy"]`).

A user who merged the PR on the forge themselves counts as `"merge"`
alone: the board's merged event (below), or the user's `"merged"` reply on
an external merge gate, tells this thread; verify the merge on the forge as
"Ready to merge" says for a delivery with no builtin `merge` stage, and
continue from item 3.

**Answering `gate: "delivery:<id>"`** (for a later `pr`, `ticket`, or
`closeAfter: "all"` `post-handoff` stage): clear the gate
(`wf.gate({ clear: true })`). On `"skip <id>"`, record `<id>` as skipped
(and note it in the issue comment with tracker `github-issues`) and advance to the next stage (when that
was the last `pr`-scoped stage and no other `pr`-scoped stage ran after
`merge`, send the worker `"Merged #<number> at <merge commit sha>. Hand
off."`). On `"done"` (or a manual prefix such as `"done and verify"` for a
`manual` stage), record `<id>` as done plus any chained stages named after
`"done"` as pre-approved, and advance to the next stage. On `"retry"` or
`"fix"` (after a failed `closeAfter: "all"` `post-handoff` stage), either
re-run `<id>` or launch a targeted fix worker on `main` (step 3) and resume
through "The handoff" item 5 once it hands off. Otherwise record the approved chain prefix
from the user's reply and run `<id>` as "Delivery stages" says.

#### The merge wait

The board's reconcile follows the PR after `wf.merge`, on GitHub and on a
tracked GitLab host (step 1 item 3). It reads every PR of an open worker
link, every PR `wf.merge` queued or holds waiting, and every PR an open gate
card names: by default every 2 minutes while one is queued or waiting,
every 10 minutes otherwise. It wakes this thread once per event, so this
thread starts no merge watch and does not poll GitHub or GitLab. Hold
`wf.gate({ open: "merge" })` while it waits, so the watcher does not nudge
it, and clear it (`wf.gate({ clear: true })`) when the merged or closed
event or the user's answer arrives. What reaches this thread, from `github`
or `gitlab` and naming GitHub or GitLab:

- **Merged:** an `event`, "<repo>#<number> merged on GitHub at <sha>,
  <time> (merge commit <sha>). Run your post-merge steps.". The board has
  resolved the merge card. Confirm the merge on the forge (`gh pr view
  <number> -R <repo> --json state,mergeCommit` on GitHub, or the GitLab read
  "Ready to merge" gives for a delivery with no builtin `merge` stage), then
  go on from item 3.
- **Closed without merging:** an `event`, "<repo>#<number> was closed on
  GitHub without merging". Send the gate "reopen #<number>, then reply
  \"merge\" to queue it again at head <sha>, here: <PR URL>".
- **Dropped from the queue (a merge train on GitLab), moved to a new head,
  or refused by the forge 3 checks in a row:** the board opens a card for
  this thread itself, with the reason and the answers the user can give.
  GitLab records no reason when a car leaves a train, so its card says none
  was recorded. The answer arrives as a
  `[inspan reply]`, "The user says \"<answer>\" about <card>: <card
  text>". Under a thread parent (an overseer thread) there is no card:
  the board wakes this thread with the action line itself, as a `gate` or
  `report`. Send it up as a gate, as "On the link protocol" says, and act
  on the relayed answer the same way. On the board, when inspan approved the
  merge itself, it runs "merge", "requeue" and "ok" in code, and only the
  other answers reach this thread:
  - "merge" or "requeue": run "On the user's word" from item 1, at the
    head the card names, else at the head this thread last passed to
    `wf.merge`. With neither, run "Ready to merge" for the PR's current
    head, which sends a new gate.
  - "ok" (the forge queued the PR at a head other than the approved one):
    the user accepts that head. Keep waiting.
  - "hold": nothing merges the PR now. End the turn. The worker's next
    "ready to merge" starts a new gate.

The reconcile wakes only a thread on a link, and only while it runs. Start
the merge watch after `queued` or `waiting` instead when:

- this ticket has no parent (the `wf.init` result has no `parent`, as with
  `root: true`), or
- inspan's `config.json` sets `board.reconcileIdleMinutes` to `0`, which
  turns the reconcile off. The file is at `$INSPAN_CONFIG`, else in the
  inspan config directory (`~/.config/inspan/` on Linux,
  `~/Library/Application Support/inspan/` on macOS,
  `%LOCALAPPDATA%\inspan\` on Windows), or in the legacy `t3-codemode`
  directory beside it when the inspan file does not exist. No file or no key
  means the default, 10.

The reconcile never reads a PR or MR on an untracked forge (step 1 item 3:
a host `forges` does not list, or one that is neither GitHub nor GitLab),
so nothing above reaches this thread there. On an untracked forge, this
ticket starts the merge watch when the PR or MR opens ("PR opened"),
whether or not it has a parent and whatever `board.reconcileIdleMinutes`
says.

#### The merge watch

The merge watch serves three cases:

- the root-ticket case "The merge wait" names, after `queued` or `waiting`,
- the reconcile-off case "The merge wait" names (`board.reconcileIdleMinutes`
  `0`), after `queued` or `waiting`,
- the untracked-forge case "The merge wait" names, from the moment the PR
  or MR opens, with or without a parent.

Create it as items 1 and 2 of "The deploy watch" say, with `title` `<worker
label> merge watch`, and a prompt that names the task id, the forge
(GitHub, or the tracked GitLab host and the MR's full path), the PR
number and URL, its approved head SHA (full 40-character SHA) and branch,
the main workspace root, the approved delivery chain from the user's reply
(such as `"merge"`, `"merge and deploy"`, or `"merge, deploy and verify"`),
the outcome (`"queued"` or `"waiting"`), the `approval` id returned by
`wf.merge`, whether this ticket uses the reconcile (has a parent and
`board.reconcileIdleMinutes` is not `0`), and the flag "Seen queued: no".
End it with "Follow 'Each merge-watch run' in the inspan-ticket skill."

On an untracked forge, the prompt names instead: the task id, the forge
host, the PR or MR number and URL, the head SHA the worker last named
(full 40-character SHA) and branch, the main workspace root, the repo's
documented status command for one PR or MR (such as `glab mr view <iid>
--output json` on GitLab), the approved delivery chain and the head it
approved (`"none yet"` until the user approves a merge, when this thread
updates the prompt with both),
the line "Forge: untracked", and the flag "Auth gate sent: no". End it the
same way.

On GitHub, each merge-watch run reads the PR state and its head checks in
one query (`gh api graphql -f
query='query{repository(owner:"<owner>",name:"<name>"){pullRequest(number:<number>){state
isDraft mergeCommit{oid} headRefOid mergeStateStatus isInMergeQueue
autoMergeRequest{enabledAt} commits(last:1){nodes{commit{oid
statusCheckRollup{contexts(first:100){pageInfo{hasNextPage} nodes{__typename
... on CheckRun{name status conclusion isRequired(pullRequestNumber:<number>)}
... on StatusContext{context state
isRequired(pullRequestNumber:<number>)}}}}}}}}}}'`, falling back to `gh pr view <number> -R <repo> --json
statusCheckRollup` when `hasNextPage` is true). On a tracked GitLab host,
each run reads the MR (`glab api --hostname <host> projects/<enc
path>/merge_requests/<iid>`), its train car (`projects/<enc
path>/merge_trains/merge_requests/<iid>`, where a 404 means none), and the
pipelines and statuses "Ready to merge" reads, and maps them onto the GitHub
names below: `state` `merged` is `MERGED`, with the merge commit in
`merge_commit_sha`, else `squash_commit_sha`; `closed` is `CLOSED`; `opened`
is `OPEN`; `sha` is `headRefOid`; `draft` is `isDraft`; a car whose `status`
is `idle`, `fresh` or `stale` is in the queue;
`merge_when_pipeline_succeeds` true is an `autoMergeRequest`; and
`detailed_merge_status` `mergeable` is `CLEAN`:

- **`MERGED`:** delete the task with `delete_scheduled_task`, clear
  `wf.gate({ clear: true })` when this thread has a parent, then go on from
  item 3.
- **`CLOSED`:** delete the task, clear `wf.gate({ clear: true })` when this
  thread has a parent, and send the gate "reopen #<number>, then reply
  \"merge\" to queue it again at head <sha>, here: <PR URL>". End the turn.
- **Head moved away from the approved head (`headRefOid` differs from the
  approved head SHA):** delete the task and clear `wf.gate({ clear: true })`
  when this thread has a parent. Approval never carries over to a new head:
  when the PR is `OPEN` and out of the queue, run "Ready to merge" for the
  new head; when the forge already has the new head queued, tell the user
  and send a gate naming the new head. End the turn.
- **Still queued, or waiting on auto-merge (at the approved head):** when
  the flag says "Seen queued: no", update it to "yes". End the turn quietly.
- **`OPEN` and out of the queue, after a `waiting` outcome, at the
  approved head, with "Seen queued: no", and no open board card matches this
  watch's `approval` id:**
  Look for a matching card with `wf.cards()`: match only an open board card
  whose `approval` field equals this watch's `approval` id
  (`c.approval === "<approval>"`), which means the board gave up on this
  approval or wants a decision on it, so the next case applies. Ignore cards
  with no `approval` or a different `approval`, even when their text names
  `<owner>/<name>#<number>`.
  - With the reconcile on (root ticket): the board has not queued it yet.
    End the turn quietly.
  - With the reconcile off (`board.reconcileIdleMinutes` `0`): nothing
    queues it for you. Before calling `wf.merge` again, repeat "On the
    user's word" item 1's check gate on the approved head, where a check
    counts when its `isRequired` is true, or every check counts when none
    is: when `isDraft` is true or any check that counts failed (even at
    `UNSTABLE`), delete the task, clear `wf.gate({ clear: true })` when this
    thread has a parent, and send it back to the worker; when any check
    that counts is still pending (including one that re-ran while
    `mergeStateStatus` is `CLEAN` or `HAS_HOOKS`), do not call `wf.merge`
    and end the turn quietly. Only once every check that counts has
    finished with none failed and `mergeStateStatus` is
    `CLEAN`, `HAS_HOOKS`, or `UNSTABLE`, call `wf.merge` again at the
    approved head and act on its outcome as item 2 says, except that a
    `queued` or `waiting` outcome updates this task's prompt with the new
    outcome and its new `approval` id and starts no new watch, while
    `merged` or `refused` deletes this task (and clears
    `wf.gate({ clear: true })` when this thread has a parent) first.
- **`OPEN`, out of the queue, with no `autoMergeRequest`, in any other
  case:** delete the task, clear `wf.gate({ clear: true })` when this thread
  has a parent, and send the gate "reply \"merge\" to queue #<number> again
  at head <sha>, or check why it left the queue, here: <PR URL>". End the
  turn.

On an untracked forge (the prompt says "Forge: untracked"), each run reads
the PR or MR with the status command the prompt names, in place of the
GitHub or GitLab reads, and handles what it finds the same way. When this
thread merges the PR or MR itself on the user's word, it deletes the watch
before it goes on from "On the user's word" item 3, so items 3 and 4 run
once:

- **Merged:** confirm the merge with the repo's documented
  merge-verification workflow, and keep the task until that succeeds. Then
  delete the task with `delete_scheduled_task`, clear
  `wf.gate({ clear: true })` when this thread has a parent, and go on from
  "On the user's word" item 3, skipping the branch delete when the host
  already removed it. The approved chain holds only when the merged head is
  the head it approved; otherwise the merge counts as "merge" alone.
- **Closed without merging:** delete the task, clear
  `wf.gate({ clear: true })` when this thread has a parent, and send the
  gate "reopen #<number>, then reply \"merge\" to merge it at head <sha>,
  here: <PR or MR URL>". End the turn. When the user's answer arrives,
  read the status first: once the PR or MR shows open again, start the
  merge watch again at its current head, then act on the answer.
- **Head moved away from the head the prompt names:** approval never
  carries over to a new head. Keep the task, since it is the only thing
  that sees this merge, and update its prompt with the new head, setting
  "Auth gate sent" back to "no" when it holds a time. Drop any
  approval of the old head and clear any merge gate open for it
  (`wf.gate({ clear: true })`); the worker's next "ready to merge" starts a
  new gate. End the turn.
- **Still open at the prompt's head:** end the turn quietly, after setting
  "Auth gate sent" back to "no" when it holds a time.
- **The status command fails:** handle it as "Each deploy-watch run" says
  for a failing status command.

### Delivery stages

Non-merge stages run in the order `wf.slot("delivery", { files })` returns
(with `files` set to the PR's changed paths for `pr`-scoped stages, and the
ticket's combined changed paths across all PRs for `ticket`-scoped and
`post-handoff` stages).

**Gating each stage:**

- `gate: "never"`: run automatically once the previous stage succeeds, with
  no gate (except `kind: "manual"`, which has no runner and always opens
  `gate: "delivery:<id>"` for explicit completion before advancing).
- `gate: "chain"`: for a non-manual stage, run automatically when the
  user's preceding gate reply already approved a prefix covering this
  stage; otherwise treat it like `gate: "always"` and open
  `gate: "delivery:<id>"`. A `kind: "manual"` stage with `gate: "chain"` is
  never auto-advanced by an earlier prefix and always opens its own
  `gate: "delivery:<id>"` for explicit completion.
- `gate: "always"`: open `gate: "delivery:<id>"` before running, passing
  explicit `options` on `wf.send({ kind: "gate", gate: "delivery:<id>",
  body, options })`. Gather the consecutive run of active non-manual
  `gate: "chain"` stages immediately following `<id>` in the current scope
  run (stopping before any `kind: "manual"` or `gate: "always"` stage) and
  offer one option per composable prefix, longest first, plus `"skip <id>"`:
  - For a `skill` stage: base option `"<id>"`, chained prefixes such as
    `"<id> and <next>"`, and `"skip <id>"` (for example
    `["deploy and verify", "deploy", "skip deploy"]`, or
    `["deploy", "skip deploy"]` for a single stage).
  - For a `manual` stage: include the step's `prompt` on the action line,
    base option `"done"`, chained prefixes covering any immediately
    following non-manual `gate: "chain"` stages (for example
    `["done and verify", "done", "skip <id>"]`), and `"skip <id>"`.
  - Apply the board's 8-option and 60-character-per-option limits to every
    `delivery:<id>` gate: always reserve room for the base option (`"<id>"`
    or `"done"`) and `"skip <id>"`, dropping longest chained prefixes that
    exceed 60 characters or the 8-option cap (any omitted tail opens its
    own `delivery:<id>` gate when reached).
  End the turn and wait for the reply.

**Running a stage (by `kind` and `watch`):**

- `kind: "skill"`: check the step's resolved `skill` object. When
  `status === "missing"`, send the standard skip note and advance to the
  next stage. Otherwise run `skill` as its `how` says (`Skill` tool, or
  read `path` inline). The user's gate reply that approved this stage (or a
  chain prefix covering it) is the skill's go-ahead. For a tag-deploy
  skill, show the family, version and SHA it chose; when they differ from
  the gate, say so before tagging.
  - When `watch: true`: the skill's "watch the pipeline to a terminal state"
    runs as "The deploy watch" below, never as a poll in the shell.
  - When `watch` is absent or `false`: run the skill to completion, verify
    its outcome, and advance to the next stage.
- `kind: "manual"`: wait for the user's `"done"` or `"skip <id>"` reply on
  `gate: "delivery:<id>"`, then advance.

**Scope boundaries:**

- **`pr` scope:** runs per PR right after `merge`. When a `pr`-scoped stage
  fails (inline or in "Each deploy-watch run"), tell the user what failed
  with its log/URL and any rollback path (never rolling back unasked), and
  send the worker `"Deploy failed: <tag> <run URL>: <what the log shows>.
  Fix it in a follow-up PR (step 5)."` (or `"Delivery stage <id> failed:
  <details>. Fix it in a follow-up PR (step 5)."` for non-deploy stages).
  Once the last active `pr`-scoped stage succeeds or is skipped, send the
  worker `"Delivered: <summary, e.g. tag and run URL or completed stage
  ids>. Hand off."` (or `"Merged #<number> at <merge commit sha>. Hand
  off."` when no later `pr`-scoped stage ran) and end the turn.
- **`ticket` scope:** runs once on `main` after the last PR's worker has
  handed off (freeing PR worktrees early). Refresh `origin/main` first and
  call `await wf.slot("delivery", { files: combinedFiles })` over all files
  changed by this ticket's PRs. Run or gate each active `ticket`-scoped
  stage against the combined `main` SHA. If a `ticket`-scoped stage fails
  (inline or in "Each deploy-watch run"), tell the user what failed with
  its log/URL and any rollback path (do not roll back unasked), then launch
  a targeted fix worker on `main` using step 3 (a fresh worktree branched
  from `main` on an unused branch such as `fix/<n or key>-<id>`, acceptance line
  `"the failed <id> stage on main succeeds"`, merge-only delivery). Once
  that fix PR merges and its worker hands off, repeat any earlier completed
  stages invalidated by the new `main` revision before resuming the failed
  `ticket`-scoped stage ("The handoff" item 5).
- **`post-handoff` scope:** runs outside the ticket (cross-ticket batched
  deploys or owner-gated publishing). Filter with
  `await wf.slot("delivery", { files: combinedFiles })`. When `closeAfter`
  is `"ticket"` (default) or `"pr"`, emit a final report/checklist card
  with `wf.send({ kind: "report", body })` (and show it at the root), post
  a note on the issue through Publishing when tracker is `github-issues`
  naming each remaining `post-handoff` stage (`id`, skill or `prompt`, PRs
  and `main` SHA), and carry the same checklist in the `handoff` body (on
  the board, `handoff` resolves open cards for the ticket, so keeping it in
  the `handoff` body, and in the issue note for `github-issues`, preserves
  the checklist after close). Do not keep the
  ticket open waiting on `post-handoff` stages. Only when `closeAfter` is
  `"all"`, gate each active `post-handoff` stage (`gate: "delivery:<id>"`,
  or run automatically when `gate: "never"`) before closing the issue and
  handing off; if a `closeAfter: "all"` `post-handoff` stage fails (inline
  or in "Each deploy-watch run"), keep the issue and ticket open, report
  what failed with its log/URL and any rollback path without rolling back
  unasked, record the failed stage id, and send `gate: "delivery:<id>"`
  with `options: ["retry", "fix", "skip <id>"]` so the user can retry the
  stage, launch a targeted fix worker on `main`, or skip it.

#### The deploy watch

Use this watch for every delivery stage with `watch: true` (`pr`, `ticket`,
or `closeAfter: "all"` `post-handoff`).

1. Create the task with `schedule_task`: `title` `<worker label, or "<#n or
   slug> ticket"> <stage id> watch` (for a `pr`-scoped deploy stage,
   `<worker label> deploy watch`), `schedule` `{type: "interval", everyMs: 300000}`,
   `bindToCurrentThread` `true`, `enabled` `false`, and a placeholder
   `prompt`. The prompt needs the task's own id, which exists only after
   this call.
2. Call `schedule_task` again with the returned `scheduledTaskId`,
   `enabled` `true`, and a prompt that names: the task id, the stage `id`
   and `scope` (`pr`, `ticket`, or `post-handoff`), the remaining approved
   chain prefix (if any), the tag and SHA, the worker's thread id (or
   `"none"` for `ticket` or `post-handoff` scope), the exact status
   commands the stage's skill uses for this family, what success means
   (every terminal condition the skill names, such as pipeline `Succeeded`
   and the service roll `COMPLETED`), the main workspace root, and the
   flags "Auth gate sent: no. Slowed: no. Started: <UTC time>." End it with
   "Follow 'Each deploy-watch run' in the inspan-ticket skill." A scheduled run
   must not look itself up in `list_scheduled_tasks`, so the prompt carries
   everything the next run needs.

#### Each deploy-watch run

- **Status command fails:** call
  `await wf.renewal({ output, repo: "<main workspace root>" })` with the
  failing command's output (sending any skip note as
  [Looking up slots in a role](../inspan-workflow/slots.md#looking-up-slots-in-a-role)
  says). When it returns a renewal skill that is not skipped and the prompt
  says "Auth gate sent: no", run that renewal skill as its `how` says, then
  run the status command again, once. When the renewal needs the user, the
  retry fails too, or the failure is credentials or the network with no
  matching renewal (or a skipped skill), send the action line with the
  sign-in the renewal skill or the repo documents, and update the flag to
  the UTC time. Once the flag is set, renew and send nothing more while the
  failure lasts. End the turn.
- **Still running:** end the turn quietly, after setting "Auth gate sent"
  back to "no" when it holds a time. When it has run 2 hours since
  "Started" and the prompt says "Slowed: no", tell the user once, set
  `everyMs` to 1800000, and update the flag.
- **Succeeded:** delete the task with `delete_scheduled_task`, tell the
  user, and advance in "Delivery stages":
  - If more stages remain in the current scope (`pr`, `ticket`, or
    `post-handoff`), run or gate the next one (honoring the approved chain
    prefix).
  - If that was the last `pr`-scoped stage, send the worker `"Delivered:
    <tag or summary> <run URL>. Hand off."` and end the turn.
  - If that was the last `ticket`-scoped stage, proceed to step 5 (Close).
  - If that was the last `post-handoff` stage (under `closeAfter: "all"`),
    continue closing the issue and handing off in step 5.
- **Failed:** delete the task, read the failed step's log, tell the user
  what failed with its URL, and name the skill's rollback path without
  running it unasked:
  - For a `pr`-scoped stage: send the worker `"Deploy failed: <tag> <run
    URL>: <what the log shows>. Fix it in a follow-up PR (step 5)."` (or
    `"Delivery stage <id> failed: ..."` for non-deploy stages). Nothing
    else moves until the worker hands off. The follow-up PR runs through
    "PR opened" and the gates again.
  - For a `ticket`-scoped stage: record the failed stage id and launch a
    targeted fix worker on `main` as "Delivery stages" (`ticket` scope)
    says.
  - For a `post-handoff` stage (under `closeAfter: "all"`): keep the issue
    and ticket open, record the failed stage id, and send
    `gate: "delivery:<id>"` with `options: ["retry", "fix", "skip <id>"]`
    so the user can retry the stage, launch a targeted fix worker on
    `main`, or skip it.

### The handoff

The worker hands off only after "Merged" or "Delivered" (when its last
`pr`-scoped stage finished). Check its result; do not detect it here for
the first time. The handoff has already closed the worker's link.

1. Confirm the PR is merged on its forge, and the same for any follow-up
   PR: `gh pr view <number> -R <repo> --json state,mergeCommit` on GitHub,
   `glab api --hostname <host> projects/<enc path>/merge_requests/<iid>`
   showing `state` `merged` on a tracked GitLab host, or, on an untracked
   forge, the repo's documented MR/PR workflow, before removing the
   worktree or branches.
2. For any `pr`-scoped stage that ran after merge (such as a tag deploy):
   confirm its artifact matches the merge commit (for a tag deploy:
   `git -C <main workspace root> fetch origin --tags`, then
   `git merge-base --is-ancestor <merge sha> <tag>`, and the run the
   handoff names succeeded as the deploy watch saw it). When the check
   disagrees with the handoff, tell the user and the worker before anything
   else moves.
3. With tracker `github-issues`: comment on the issue with the PR, any
   follow-up PR, what it changed, and the `pr`-scoped delivery result (noting
   any `ticket` or `post-handoff` stages still to come). Publish through the
   Publishing section. With a sub-issue still open, close it with the same
   comment: `gh issue close <s> -R <repo> --comment "<text>"`, then move its
   Status to Done ([Issue Status](#issue-status)). A sub-issue someone
   already closed keeps its close and its Status; post the comment only.
   Its work is this PR alone, so it closes now, not in step 5. With a non-GitHub tracker, skip
   `gh issue` comments and closes.
4. Remove the worker's worktree from the main workspace root once the
   forge shows the PR merged: `git -C <main workspace root> worktree remove
   <worktree path>`. The path is in `t3_worktree_list`. When git refuses
   because the worktree has changes, leave it and tell the user what is in
   it. Then delete the PR's local branches (the follow-up's too):
   `git -C <main workspace root> branch -D <branch>`. `-D` is safe because
   the forge's merged state, checked in item 1, says the work landed; a squash
   merge would make `-d` refuse. Delete a branch only after its worktree is
   gone. Then sweep the review clones the reviewer left behind. They sit on
   `t3/*` branches, so find them by thread, not branch name:
   `t3_thread_list` with `allProjects` and `includeSubagents` both `true`
   (page with `cursor`), keeping the threads whose `parentThreadId` is the
   worker's thread id and whose `relationshipToParent` is `subagent`.
   `t3_thread_read` each one (`limit: 1`) for its `worktreePath` and
   `branch`. For each path still in `git -C <main workspace root> worktree
   list`, run `git -C <main workspace root> worktree remove <path>` (no
   `--force`). Then, after `git -C <main workspace root> fetch origin`,
   delete its branch only when `git -C <main workspace root> merge-base
   --is-ancestor <branch> origin/main` succeeds: `git -C <main workspace
   root> branch -D <branch>`. The ancestor check stands in for `-d`, which
   judges against the main checkout's local `main` and refuses while that
   lags the merge. When git refuses the removal or the check fails (a
   squash merge), leave it and tell the user the path or branch and what
   git said.
5. If more PRs remain in the split, launch the next worker (step 3) with
   this handoff as its previous handoff. If this was a targeted fix PR for
   a failed `ticket`-scoped or `closeAfter: "all"` `post-handoff` stage,
   refresh `origin/main`, update `combinedFiles` with the fix PR's changed
   files, and re-resolve `await wf.slot("delivery", { files: combinedFiles })`.
   Before resuming the failed stage, run any earlier stage in that scope
   that was previously skipped by `paths` but now matches, and repeat any
   earlier completed stages invalidated by the new `main` revision (for
   example, when `verify` failed after `deploy` and the fix changed code
   that `deploy` must ship), each through its required gates and approvals.
   Preserve an earlier completed stage only when its result still holds for
   the new `main` SHA. Otherwise (this was the last PR of the split):
   - When `closeAfter` is `"pr"` and tracker is `github-issues`, close the
     issue now (remove the in-progress label and run
     `gh issue close <n> -R <repo> --comment "<text>"` through Publishing)
     before running any remaining `ticket`-scoped stages. Its Status moves
     to Done at step 5's handoff ([Issue Status](#issue-status)).
   - Run any active `ticket`-scoped stages on `main` ("Delivery stages"
     above), then go to step 5 (Close).

## 5. Close

After the last PR's `pr`-scoped stages and all active `ticket`-scoped
stages have finished (or been skipped):

1. Handle any active `post-handoff` stages for the ticket's combined
   changed files ("Delivery stages", `post-handoff` scope): when
   `closeAfter` is `"all"`, run or gate each one before closing; otherwise
   emit the final report/checklist card (`wf.send({ kind: "report", body })`)
   and include the checklist in the `handoff` body (and in the issue note
   below when tracker is `github-issues`).
2. Check `(await wf.board({ all: true })).children` for every worker thread id
   (handoff closes a worker's link, so without `all: true` closed workers are
   omitted), then check each worker's live settlement state in T3
   (`t3.thread_read({ threadId, limit: 1 })`). A message to a worker after its
   handoff wakes it and leaves it unsettled. Settle each such worker with
   `t3_thread_organize`, action `settle`, once its turn has ended
   (`t3_thread_wait`).
3. `list_scheduled_tasks`: none of this work's deploy or merge watches
   remain. Delete any that do. Then `await wf.sweep()`: it names any worker
   link still open.
4. Run `git -C <main workspace root> worktree list` and look for a
   worktree on any of this work's branches, or bound to any worker's
   subagent child thread (found as "The handoff" item 4 says). A message to
   a worker after its handoff makes T3 recreate its worktree, so a worktree
   removed at the handoff can come back. Remove each one as "The handoff"
   item 4 says.
5. With tracker `github-issues`:
   - If `closeAfter` is `"pr"` and the issue was already closed after the
     last PR's `pr`-scoped stages, post a comment through Publishing with
     the `ticket`-scoped results and any `post-handoff` checklist.
   - Otherwise (`closeAfter` is `"ticket"`, the default, or `"all"` once
     `post-handoff` stages have finished), remove the in-progress label,
     then close the issue with the outcome (and any remaining
     `post-handoff` checklist) as the comment, through Publishing:
     `gh issue close <n> -R <repo> --comment "<text>"`.
   - The issue's Status moves to Done when item 6's handoff closes the
     link. With no parent link, move it to Done yourself
     ([Issue Status](#issue-status)).
   With a non-GitHub tracker (`jira`, `gitlab-issues`, or another tracker the
   repo names), skip `gh issue` comments, label edits, and closes; carry the
   outcome, PR URLs, and any `post-handoff` checklist in item 6.
6. With a parent link: `await wf.send({ kind: "handoff", body })` with the
   outcome, the PR URLs, and any remaining `post-handoff` checklist. Its
   result's `issueStatus` is inspan's Status move; report a failed one as
   [Issue Status](#issue-status) says.
7. Unpin this thread, then settle it, as the turn's last two calls: the
   `t3_thread_organize` tool, called directly with no `threadId`, never
   through `execute`, first with action `unpin`, then with action `settle`
   When the tool is not listed, follow
   [Organizing this thread](../inspan-workflow/SKILL.md#organizing-this-thread).

**Abandoned work.** When the user stops the work for good and does not want
the issue kept open, with tracker `github-issues` remove the in-progress
label and close the issue as not planned with the reason as the comment,
through Publishing: `gh issue close <n> -R <repo> --reason "not planned"
--comment "<text>"`. Then run items 2 to 4, and with a parent link
`await wf.send({ kind: "closed", body })` with the reason, which moves the
issue's Status to Not planned (with no parent link, move it yourself), then
item 7's unpin and settle as the turn's last calls. When the user keeps the
issue open, leave its Status and label as they are and say so in the
`closed` body.
