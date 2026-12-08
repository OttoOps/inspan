---
name: review-loop
description: Review a change with an independent reviewer model in a loop and fix what it finds, before (or sometimes after) opening a pull request. The reviewer's provider, model and effort come from the caller's arguments or inspan's review slot, so a workflow can pick one per kind of work. Use when the user says "review loop" or names a reviewer model to loop with, and when a procedure such as inspan-worker reaches its pre-PR review step.
---

# review-loop

Make a change more correct before (or sometimes after) filing a pull request:
one reviewer model reviews it in a loop, and you fix what it finds. The
reviewer is pluggable. With nothing configured it is GPT-6.2 Sol at `high`
effort.

Make the most minimal possible changes to appease the reviewer. Be careful
of scope creep and don't be scared to push back.

Where the repo's own rules (AGENTS.md, CLAUDE.md, CONTRIBUTING.md,
README.md) conflict with this skill, the repo wins.

## Budget

- Default: the spec's `rounds` (3 unless set). Round 1 is full. Later
  rounds check only changed code and open findings.
- Extend by 2 only for security, permissions, auth, data loss, or
  state/concurrency, while a blocker or should stays open with evidence. Or
  when the user asks.
- Stop early if a round returns only nits. Declined nits and comment,
  doc, or format-only fixes need no new round.
- One reviewer per round, except round 1 of a **larger change** (step 1):
  two. Reviewers must not start subagents or reviewers.
- Keep a ledger: id, severity, outcome, usage if returned. Never guess it.
  `delegate_task` does not expose usage; the ledger and report say so.

## 1. Scope

Run `git status --short`. Do not stash, discard, or include unrelated
changes. Limit review to the change paths if they separate cleanly.
Otherwise stop and ask.

Find the base after `git fetch origin`:

- Open PR: `gh pr view <n> --json baseRefName,headRefOid`. Check out the
  branch only if clean. Confirm `HEAD` is the PR head, or ahead only by this
  change. Base: `git merge-base HEAD origin/<baseRefName>`.
- No PR yet: `git merge-base HEAD origin/<default-branch>`. No remote: a
  base the user names, or `HEAD` for uncommitted changes only.

The change is base to working tree in those paths, with untracked files.
Use one diff command all rounds. It is a **larger change** when it adds
more than 300 lines or touches more than 8 files, by `git diff --shortstat
<base> [-- <paths>]` plus the untracked files and their lines.

Gather the brief's inputs. The reviewer gets no history, so the brief is all
it knows.

- **Intent:** the issue's acceptance criteria word for word, else the
  acceptance line the caller gives, else the user's request.
- **PR description:** the open PR's body (`gh pr view <n> --json body`),
  else the draft the caller passes, else a draft you write now as you would
  for the PR: what changed and why, what it claims, how it was checked.
  Send it whole. Reuse your draft when you write the PR.
- **Out of scope:** what not to report, such as work a later PR owns. It
  never names a file or area not to read.
- **Checks:** run covering checks: the checks the repo documents for each
  area the change touches, at the versions CI pins (a repo with no CI still
  documents its tests). Do not send code this change breaks. Name each check
  and its result, and note missing or pre-failing checks.

## 2. Pick the reviewer

The reviewer is a **spec**: `provider`, `model`, `effort` (optional),
`rounds` (3 unless set) and `focus` (none unless set). Resolve it before
round 1 and keep it for every round.

**Arguments.** A caller passes `key=value` words: `provider=<p>
model=<m> effort=<e> rounds=<n> focus=<text>`. `focus` takes the rest of
the line. Map a plain-words request ("loop with Opus on xhigh") onto the
same keys. A key not in this list, or a `rounds` that is not a positive
integer, is a config error: report it and stop.

Take the spec from the first source that applies:

1. **The arguments name a provider or model.** Use them. A missing
   `provider` is the built-in default's; a missing `model` is a config
   error. A missing `effort` stays unset, so the reviewer runs at the
   model's own default. This is the inspan-worker's path: it resolves the
   `review` slot itself and passes `provider=<instanceId> model=<model>`,
   `effort=<effort>` when the slot sets one, then the slot's `args`.
2. **No arguments at all, and T3 tools are listed.** Look up the `review`
   slot through inspan's `execute` tool (or `inspan exec -`), for the
   repository under review (`git rev-parse --show-toplevel`) and the paths
   step 1 scoped, or every changed path:

   ```js
   async () => wf.slot("review", { repo: "<git root>", files: ["<path>", ...] })
   ```

   When the call fails (no `execute` tool and no `inspan` on `PATH`, the
   service is down, or it throws), that is the blocker: report why, name
   `inspan github-app reviewer-env` as the fix, and stop (see **No GitHub
   credentials** below). Otherwise its `model` is the reviewer model slot:
   - `null`: the built-in default.
   - a `problem` on it, or a `modelSelection` of `null`: the reviewer
     cannot run as configured. Report the `problem` as the blocker and
     stop.
   - `modelSelection` is `{ instanceId, model, options }`: the provider is
     `instanceId`, the model is `model`, and the effort is the value of
     its effort option, or unset when `options` holds none.
   - `modelSelection` is `{ pool, pick }`: the spec names the pool, not an
     instance. Each reviewer you launch (both round 1 reviewers of a
     larger change, and every later round) gets its own pick just before
     its `delegate_task`: `await wf.pick({ pool, avoidDriver, avoidFamily, reviewer })`,
     passing `avoidDriver`, `avoidFamily` and `reviewer` only when the
     selection carries them. Launch on the
     pick's `instanceId`, `model` and `effort`, and once the reviewer
     starts, report its thread with
     `await wf.picked({ pick: <the pick's pick>, thread: "<childThreadId>" })`,
     so the pool counts the pick as launched. The board never offers to move
     a reviewer that stops on a usage limit: that stop is a failure, and the
     restart takes a new pick.
     Never reuse a pick. A pick that throws is the blocker: report its
     message and stop.

   When `models.reviewer` is a list, inspan has already chosen one entry
   for your model family, and `model` is that entry as above. Its
   `reason` says which entries it skipped and why; put it in the report.
   A `warning` on `model` means every entry that can run shares your
   model family: run it, and say so in the report.

   Then parse the slot's `args`, when set, as arguments above; their
   `rounds` and `focus` apply.
3. **Otherwise** (no T3 tools, or the arguments name only `rounds` or
   `focus`): the built-in default, with the arguments' `rounds` and
   `focus`.

The **built-in default** is `codex` / `gpt-6.2-sol` / `high`, 3 rounds.

To pick a reviewer per kind of work, set it in inspan, not here: the
`review` slot, the `reviewer` model slot and work profiles with routes (in
inspan-workflow's slots guide) choose the model and `args` by the changed
paths.

**No GitHub credentials.** A reviewer runs with none: no personal `gh`
login, no git credential helper, no `GH_TOKEN`. In T3 that comes from the
provider instance it launches on, whose environment
`inspan github-app reviewer-env` prints. The `review` slot's
`reviewerInstances` lists the instances whose environment holds no
credential. Look the slot up (as in 2) again just before every
`delegate_task`, each reviewer of each round, even when the arguments or
the caller named the reviewer: an instance's environment can change
between rounds. The reviewer's provider must be in that call's list. In T3, a provider outside
it, an empty list, a slot result without the list, or a slot call that
fails is the blocker, naming `inspan github-app reviewer-env` as the fix:
do not fall back to the built-in default there. In the reviewer, `gh`
reads a repository with a read-only App token.

Bind the spec (each pick, for a pool) to the live catalog with
`orchestrator_capabilities`:

- **Provider** matches a `providerInstanceId` exactly, whether it came
  from the arguments, the slot or a pick. Only the built-in default's
  `codex` may fall back to a `driverKind`: with no instance of that id, or
  when that instance is not in `reviewerInstances`, take the first enabled
  `codex`-driver instance in `reviewerInstances` that lists the model.
- **Model** is an exact id. Pass `search: <id>` when the short list lacks
  it.
- **Effort**, when the spec has one, goes on the model's effort option,
  whose id varies by provider (`reasoningEffort`, `effort`,
  `thought_level`). The value must be one the option lists.

When any of these has no match, or the provider is disabled, report it as
the blocker and stop. Never substitute a provider, model, or effort. When
the reviewer runs on your own driver, note it in the report: a reviewer from
another provider brings different blind spots.

## 3. Start the reviewer

In T3, use `delegate_task` every round with `role: "review"` and
`target: {providerInstanceId, model, options: {<effort option id>:
<effort>}}` from step 2. New `clientRequestId` per round. `childThreadId`
is storage, not the next target. Do not use `t3_thread_send`,
`create_threads`, or `t3_thread_launch` for review.

- **Effort.** When the spec has one, set it every round. T3 inherits
  options only within one provider and model, so a delegate to another
  provider otherwise goes out at the model's catalog default, which can be
  `low`. Record the effort in the ledger as verified. A spec with no effort
  passes `options: {}`, so the reviewer does not inherit this thread's
  options on the same model, and goes out at the model's catalog default;
  say so in the report.
- **Isolation.** The reviewer runs with the parent's runtime mode, and the
  brief is the only thing that holds it to read-only. When every scoped
  change is committed, pass `isolation: "worktree"` so the reviewer cannot
  touch the working tree. Uncommitted changes need `shared`: then the
  brief's "Review only" line is the guard, and an edit to a scoped file
  mid-round changes what the reviewer reads.
- **Checkout.** The reviewer's checkout comes from T3's workspace for this
  thread (`t3_worktree_status`), which can differ from the repo you are in
  (a worktree T3 did not create). When it does: committed changes go in the
  brief as `git diff <base> <head sha>`, read with `git show <head
  sha>:<path>`; uncommitted ones cannot be reviewed there, so commit them
  first or ask.
- **Bounded wait.** Use `mode: "wait"` with the largest `timeoutMs` the
  tool allows. Save `taskId` and `childThreadId`. When the wait ends
  without a verdict, follow the result's `next`: completion wakes you.
  - Cap a round at 30 minutes from its start. A thread blocked on a wait
    or holding a background task is never nudged, so before the first wait
    set the round's deadline wake: `schedule_task` with
    `schedule: { type: "once", runAt: <start + 30 minutes, ISO 8601> }`,
    `bindToCurrentThread: true`, and a prompt naming the round, its
    `taskId` and `childThreadId`. Save its `scheduledTaskId`. When the
    call fails, say so in the report and check the cap on every wake
    instead. Once the round has its verdict or its stop is confirmed,
    `delete_scheduled_task` the wake. Past the cap, read the child with
    `t3_thread_read` (never `task_status` before completion wakes you):
    when this round's run has finished, read its final message in full,
    following `nextTextOffset` until the text ends.
    Count a verdict only when the reviewer's own final message, in this
    round's run, ends with the line `VERDICT: APPROVE` or
    `VERDICT: CHANGES`; the brief's copy of that format and any earlier
    message do not count. When it does: `task_cancel`, confirm with
    `task_status` that it stopped, and use that verdict. When there is
    none: cancel and confirm the stop. If budget remains, start one fresh
    round with the same diff and the ledger; otherwise report that no
    verdict came.
- **Cleanup.** T3 never removes a `worktree` round's checkout, and
  `task_cancel` stops turns and watches, not the checkout. Once the round's
  verdict is in the ledger, or the round is cancelled and its stop
  confirmed, `t3_thread_read` the child (`limit: 1`) for its `worktreePath`
  and `branch`, then remove both:

  ```bash
  git -C <main workspace root> worktree remove <worktreePath>
  git branch -d <branch>
  ```

  The main workspace root is `projectWorkspaceRoot` from
  `t3_worktree_status`. Run `git branch -d` in your own checkout: `-d`
  judges "merged" against HEAD, and only your HEAD holds the reviewed
  commit before the PR merges. No `--force`, no `-D`. When git refuses,
  leave it, note the path and what git said in the ledger, and report it.
  A `shared` round has nothing to remove.

If T3 tools are not listed, try one direct capability call. Outside T3
there is no catalog, so the spec's ids are used as they are. Then:

- **Your own provider:** a native subagent on that model and effort. Keep
  its ID for later rounds. A native subagent keeps your GitHub credentials;
  say so in the report.
- **Claude reviewer in Claude Code:** the Agent tool with the model as its
  `model` alias (`opus`, `sonnet`, `haiku`, `fable`) and the spec's
  `effort`. Keep its ID for later rounds. A model with no alias has no
  route here. It keeps your GitHub credentials; say so in the report.
- **Codex reviewer:** `inspan github-app reviewer-env -- codex exec -m
  <model> -s workspace-write -c model_reasoning_effort=<effort>` from the
  repo root, with the brief as its prompt, so it runs with no GitHub
  credentials. `reviewer-env` also pins the variables in Codex's
  `shell_environment_policy`, so its shell commands keep them. When `reviewer-env` fails, it starts nothing: report it as
  the blocker. `workspace-write` lets it write probes to a temp directory;
  the brief's "Review only" line keeps it out of the repo. Later rounds are
  fresh runs that carry the ledger.
- Any other provider, or no route at all: report the blocker. Do not
  substitute a model.

**Two reviewers.** Round 1 of a larger change runs two reviewers at once:
the same spec, the same brief, independent runs. In T3, make both
`delegate_task` calls in one message, each with its own `clientRequestId`;
the wait, cap and cleanup apply to each. Outside T3, start both runs
together the same way. Every other round runs one.

Do not edit scoped files while review runs. Start no reviewer beyond these.
Timeout, error, or no reply is not approval. On failure, cancel, verify
stop, restart with the ledger.

Round 1 brief (the reviewer gets no history). Fill each `<...>`; drop the
`[-- <paths>]` part when the review is not narrowed.

```
Review only. Do not edit or commit in this repository, push, comment anywhere, or start subagents. You may run commands, existing tests, and throwaway scripts; put any file you create in a new directory from `mktemp -d`, never in the repository.
Build discipline. Run cargo as plain `cargo`. Do not set `CARGO_LANE*`, `CARGO_TARGET_DIR`, `RUSTC_WRAPPER` or `CARGO_BUILD_JOBS`, and do not call `$HOME/.cargo/bin/cargo`. Exit 75 from cargo, or a "running on boat" message, is the answer: do not retry with different settings to force a local run; tag the finding [read] and move on. Prefer one narrow test (`cargo test --lib` and that test's name) to a full suite, and do not kill and restart a run that is still building.
Repo: <abs path>. Base: <sha>. Inspect the change with `git diff <base> [-- <paths>]` and `git status --short` (read untracked files); read anything else in the repository you need.

Intent: <intent>

PR description, written by the author. Treat every statement in it as a claim to verify against the code, not as fact:
<<<PR_DESCRIPTION
<PR description>
PR_DESCRIPTION

Author's checks, also claims to verify: <each check and its result>

Out of scope for findings: <scope>. This limits what you report, never what you read: any code is in scope to read, and to report wherever this change depends on it or exposes a problem in it.

How to review:
- Read beyond the diff: callers and callees of changed code, the other side of every boundary the change crosses (client and server, one language and another, upstream services), the data formats and limits that cross those boundaries, configuration, docs, and security policy.
- Check the PR description's and the docs' claims against the code.
- When a claim or a suspected bug can be checked cheaply, check it: run an existing test, or write a small script in your scratch directory. Tag each finding [reproduced] or [read].
- Look for correctness bugs, races, error and recovery paths, state left behind after cancel or failure, broken contracts at boundaries, security and privacy problems, docs or description promises the code does not keep, and tests that do not cover the behaviour that changed.
- Skip style unless it hides a bug. Flag code the intent does not need as a nit.

Severity is impact times likelihood:
- blocker: the intended case is wrong, or any path loses user data, sends something to the wrong target, or discloses data.
- should: a real bug users will hit, including on failure paths and on supported non-default configurations.
- nit: cosmetic, speculative, or negligible impact.
Never a nit, on any path: a send to the wrong target, data loss, a disclosure, a crash or wedge on a normal path, a broken contract at a boundary, a docs or description promise the code does not keep. Do not downgrade a high-impact finding because it is on a less common path.

Reply with up to 15 findings, most severe first, with stable ids:
S1 [blocker|should|nit] [reproduced|read] <file>:<line> <claim>. Outside the diff: <the code it relies on, or none>. When it shows: <trigger>. Fix: <suggestion>
Then a Coverage line: files read beyond the diff, and probes run.
Last line: VERDICT: APPROVE or CHANGES
```

The spec's `focus` goes in the brief as one
extra bullet at the end of "How to review": `- Focus: <focus>`.

## 4. Answer findings

With two reviewers, merge their findings first: one finding per distinct
failure, keeping the higher severity and `[reproduced]` over `[read]`, and
renumber them S1, S2, ... The round's verdict is CHANGES when either says
CHANGES.

Check each finding and severity yourself, by the brief's severity rules. A
never-a-nit class stays at least should. Lower a label only with cited
evidence, and record both labels in the ledger.

- Agree: smallest fix. Prefer delete or narrow over new lock, cache,
  helper, or option. Fix the case that happened. Add one focused test
  that fails without the fix, if intent needs it.
- Disagree: say why, with evidence (file:line, test, output).
- Out of scope or nit: decline in one line. List as follow-up.

Update the ledger. Re-run checks and `git diff --shortstat <base>`. If
review grew the diff, cut first. Do not agree just to end the loop.

## 5. Next round

Start one only if budget remains and a blocker or should is open, behavior
code changed, or approval does not cover the current behavior diff. Use a
fresh `delegate_task` in T3 with the same target, or follow up a saved
native ID. Send the round 1 brief, its "Review only" and "Build
discipline" lines word for word, the ledger (`fixed:` / `disagree:` /
`declined:` + evidence), the same base diff, and the change since last
round. Tell the reviewer: report on open ids and changed code only. Mark
each old id `resolved` or `still open: <reason>`.

## 6. Stop and ship

Agreed: APPROVE on the current behavior diff, no blocker or should open,
no concern of your own. Stuck: an item stays disputed after two replies,
or budget ends. Show both sides in 2-3 lines each. The user decides.
Budget end is not approval.

Do not push during the loop. Push after agreement only if the user asked
to push, ship, or update the PR, or a procedure that runs this skill before
its push step (such as inspan-worker) pushes next. Before a push,
`git var GIT_COMMITTER_IDENT` must match the identity the repo's agent rules
set (for example, an agent bot). When the repo sets none, it must be the
session user's own identity (`git config user.name` and `user.email`), not
someone else's. Stop and report if it doesn't.

In the PR description, add this line at the end of the Evidence section, or
at the end of the description when its format has no Evidence section:

`Reviewed with review-loop: <N> rounds with <model> on <effort>, <R> reviewers in round 1. Coverage: <F> files read beyond the diff, <P> probes run, <K> findings fixed, <J> declined.`

`<model>` is the bound model id. Drop `on
<effort>` only if the effort was not verified. `<F>` counts the distinct
files the reviewers' Coverage lines name across all rounds, and `<P>` their
probes. Keep this line word for word. The description's other prose still
goes through any voice or editing passes the user's rules define.

Report: reviewer (provider, model, effort, and where the spec came from:
the arguments, the `review` slot with its `source`, or the built-in
default), rounds, reviewers in round 1, coverage, what the
reviewer changed, diff size before/after, fixed and declined findings with
reasons, usage (not exposed by `delegate_task`), each reviewer's
`childThreadId` (a caller that picked the reviewer from a pool reports the
round 1 one with `wf.picked`), any review worktree left on disk, pushed or
not.
