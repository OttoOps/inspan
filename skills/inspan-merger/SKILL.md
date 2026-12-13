---
name: inspan-merger
description: Verify whether a pull request meets autonomous merge criteria (trusted first-party origin, clear review-loop provenance notation, automated PR AI-reviewer pass with Critical/High findings fixed or ticketed unless credit-limited or throttled, and clean forge guards) before an inspan-ticket thread calls wf.merge. Use when a repository configures the builtin merge delivery stage with gate "never", or when asked to check whether a PR is ready for autonomous merge. Never used by a worker thread.
---

# inspan-merger

This skill is the merge-readiness gatekeeper for autonomous merges. An
`inspan-ticket` thread invokes it at "Ready to merge" when the repository's
resolved `delivery` slot configures the builtin `merge` stage with
`gate: "never"`. It runs a strict, fail-closed checklist against live forge
state and returns one of three verdicts: **PASS**, **RETURN TO WORKER**, or
**ESCALATE TO HUMAN**.

Only an `inspan-ticket` thread (or a maintainer running a standalone audit)
runs this skill. Workers never run it and never call `wf.merge`.

## Hard rules

- Never trust a worker's summary alone: read the pull request, checks,
  reviews, review threads, and comments fresh from the forge at the exact
  full 40-character head SHA.
- Fail closed. If any check is ambiguous, unreadable, or outside policy, do
  not merge: either return the PR to the worker (when actionable) or
  escalate to a human `gate: "merge"` board card.
- Never self-bypass a repository's required checks or ruleset. Never add
  `ai-review-skip`, post `/ai-review skip`, dismiss reviews, or approve a PR
  yourself to force a merge through.
- Never merge through `gh pr merge`, `glab mr merge`, or T3's merge button.
  A **PASS** verdict merges exclusively through `wf.merge` at the verified
  40-character head SHA.

## 1. Read the PR fresh from the forge

On GitHub (substitute the tracked GitLab reads from
[inspan-ticket](../inspan-ticket/SKILL.md#ready-to-merge) on a tracked GitLab
host):

```bash
gh pr view <number> -R <repo> --json \
  number,url,state,isDraft,headRefOid,baseRefName,isCrossRepository,author,authorAssociation,body,mergeStateStatus,reviewDecision,statusCheckRollup,files,labels,reviews,comments
gh pr checks <number> -R <repo> --required
gh api repos/<repo>/commits/<head>/check-runs --paginate
gh api repos/<repo>/commits/<head>/statuses --paginate
```

Also read every review thread (all pages):

```bash
gh api graphql --paginate -f owner=<owner> -f name=<name> -F number=<number> -f query='
  query($owner: String!, $name: String!, $number: Int!, $endCursor: String) {
    repository(owner: $owner, name: $name) {
      pullRequest(number: $number) {
        reviewThreads(first: 100, after: $endCursor) {
          pageInfo { hasNextPage endCursor }
          nodes {
            id isResolved isOutdated path
            comments(first: 100) {
              nodes {
                url body createdAt
                author { __typename login }
              }
            }
          }
        }
      }
    }
  }'
```

Verify baseline liveness before evaluating the gates:

- `state == "OPEN"` and `isDraft == false`.
- `headRefOid` equals the full head SHA the worker reported (a moved head
  stops here; wait for the worker's updated ready).
- Every required check (or every check when the base requires none) has
  finished with a passing conclusion on `headRefOid`. A pending check is
  waited out; a failing check returns to the worker.
- `mergeStateStatus` is not `DIRTY` or `BEHIND` (conflict or behind base
  returns to the worker to rebase).
- Zero unresolved review threads remain.

## 2. Gate 1: Origin and review-loop provenance

Autonomous merge applies only to first-party pull requests with clear
provenance showing they passed `review-loop`.

1. **First-party origin:**
   - `isCrossRepository` must be `false` (branch lives in the repository
     itself, never an external fork).
   - `author.login` must be a trusted first-party actor for this repository:
     the repository's configured agent GitHub App bot (such as an org agent
     app) or a repository `OWNER`, `MEMBER`, or `COLLABORATOR` whose ticket
     thread created this PR.
   - Any external or fork PR fails Gate 1 -> **ESCALATE TO HUMAN** (never
     auto-merge outside contributions).
2. **Explicit `review-loop` provenance notation:**
   - The PR body must contain the `review-loop` sign-off line stating how
     many rounds ran, for example:
     `Reviewed with review-loop: <N> rounds with <model> ...`
     with `<N>` an integer `>= 1`.
   - Confirm the description does **not** report that independent review was
     skipped, failed to run, ran 0 rounds, or left unresolved disputed
     findings without explicit user sign-off on the current head.
   - If the repository's PR template includes a provenance section (such as
     `## Contribution provenance`), confirm it is filled in (not an empty
     template comment) and states authorship and DCO authorization clearly.
   - If a first-party worker PR is missing the `review-loop` notation or has
     an incomplete provenance section -> **RETURN TO WORKER** (run
     `review-loop` if it did not run, or update the PR description through
     Publishing with the exact sign-off line and provenance).

## 3. Gate 2: PR AI reviewer pass and Critical/High findings

Check the repository's configured automated PR AI reviewer (such as HeyDeer,
CodeRabbit, or Codex, as documented in `.github/CONTRIBUTING.md` or
`.github/workflows/ai-review-gate.yml`).

1. **Check whether an AI reviewer pass completed on this PR:**
   - **HeyDeer:** a completed `HeyDeer Review` check run with
     `conclusion: "success"` (and its review/inline comments read).
   - **CodeRabbit:** a submitted `coderabbitai[bot]` review (`APPROVED`, or
     a completed review whose findings were addressed and threads resolved
     with the `ai-review` status passing).
   - **Codex or another configured PR reviewer:** a completed review status
     on the PR.
2. **If at least one AI reviewer pass ran, audit every Critical and High/Major finding:**
   - Read every review body and review thread opened by the AI reviewer
     across the PR (including resolved threads).
   - Identify every finding rated **Critical**, **High**, **Major**, **P0**,
     or **P1** (or any unrated finding that names data loss, security
     disclosure, wrong-target action, or a crash on a normal path).
   - Each Critical or High/Major finding must be addressed in one of two
     verified ways:
     - **Fixed in code:** a later commit on the PR addresses the finding, a
       reply on the thread cites the commit SHA, and the thread is resolved.
     - **Tracked in a filed ticket:** a follow-up issue was filed in the
       tracker (with the repo's issue metadata), a reply on the thread links
       that issue (`#<issue>` or full URL) with why it is deferred, and the
       thread is resolved.
   - Minor, Trivial, and nitpick findings may be replied to as advisory and
     resolved without code changes or filed issues.
   - If any Critical or High/Major finding is unresolved, or was dismissed
     without either a fix commit or a linked follow-up issue -> **RETURN TO
     WORKER** naming the specific thread URL(s) and asking the worker to fix
     each one or file a tracked follow-up issue and link it. If the worker
     already disputed the finding -> **ESCALATE TO HUMAN**.
3. **If no AI reviewer pass completed, check for credit restrictions or throttling:**
   - Inspect issue comments, review bodies, and check-run outputs from
     CodeRabbit (`coderabbitai[bot]`) and HeyDeer (`heydeer`) for explicit
     **credit exhaustion, quota limit, billing restriction, or rate-limit /
     throttling** notices, or confirm an explicit maintainer skip
     (`ai-review-skip` label or maintainer `/ai-review skip` comment).
   - **Verified credit restriction, throttling, or maintainer skip:** Gate 2
     does not reject the PR on missing AI review (Gate 1's `review-loop`
     still holds). Record the exact notice or skip evidence for the audit
     note, then proceed to Gate 3 (note: if the repository's required
     `ai-review` status check is still blocking `mergeStateStatus`, Gate 3
     will escalate to a human card rather than bypassing the ruleset).
   - **No credit restriction or throttling** (for example, the reviewer has
     not run yet, paused after N commits, or errored transiently): **RETURN
     TO WORKER** to trigger or wait out at least one AI reviewer pass (per
     the repo's `CONTRIBUTING.md`, only commenting `@coderabbitai review` or
     `@heydeer review` when paused or stalled), then call `wf.pr ready`
     again.

## 4. Gate 3: Safety and forge guards

Even when Gates 1 and 2 pass, **ESCALATE TO HUMAN** if any of these hold:

- `mergeStateStatus` is `BLOCKED` (for example, `CODEOWNERS` approval is
  required on `.github/`, `AGENTS.md`, `.coderabbit.yaml`, or other
  protected paths; or a required `ai-review` status check is held pending
  or failing while the reviewer is credit-limited/throttled).
- `reviewDecision` is `CHANGES_REQUESTED`, or any human review thread is
  unresolved.
- The PR description's `Merge Danger` section explicitly marks
  `Door: one-way` (irreversible change such as a destructive migration,
  published protocol break, or release cut).
- The PR is a recovery targeted-fix PR launched after a failed `ticket`- or
  `post-handoff`-scoped delivery stage.

## 5. Act on the verdict

### PASS

All baseline checks and Gates 1, 2, and 3 succeeded:

1. Record an audit note to the parent/board via `wf.send({ kind: "note", body })`
   using [board references](../inspan-workflow/SKILL.md#board-references):
   - PR reference and 7-char head SHA
   - Origin and `review-loop` summary (rounds and model)
   - PR AI reviewer result (reviewer name + pass status, or verified
     credit/throttle notice) and count of Critical/High findings fixed vs.
     tracked in filed issues
2. Merge via `wf.merge({ repo, pr, head: <full 40-char sha>, method })`,
   then continue `inspan-ticket`'s post-merge sequence ("On the user's word"
   items 2 to 4: handle `merged` / `queued` / `waiting` / `refused`, delete
   the remote branch once merged, advance any later `pr`-scoped delivery
   stages, and send the worker `"Merged #<number> at <merge commit sha>.
   Hand off."`).

### RETURN TO WORKER

An actionable gap blocks autonomous merge on a first-party PR (missing
`review-loop` notation, unaddressed Critical/High AI-review finding without
a fix or filed ticket, missing AI reviewer pass when not throttled, failing
check, conflict, or `BEHIND`):

1. Do not call `wf.merge` and do not open a human merge card.
2. Reply to the worker via `wf.reply({ to: "<worker>", body })` listing the
   exact failing check(s), thread URL(s), and what to do before calling
   `wf.pr ready` again.
3. End the turn.

### ESCALATE TO HUMAN

A human decision or forge approval is required (external/fork PR, `BLOCKED`
by `CODEOWNERS` or credit-blocked required `ai-review` check, human change
request, disputed finding, or `Door: one-way`):

1. Do not call `wf.merge`.
2. Fall back to `inspan-ticket`'s standard human `gate: "merge"` board card
   (`wf.send({ kind: "gate", gate: "merge", body, options })`), naming
   `head <sha>`, the PR URL, and a one-line explanation of why
   `inspan-merger` deferred to a human (for example: "HeyDeer is
   credit-limited while `ai-review` is required; add `ai-review-skip` or
   merge on GitHub" or "PR touches `.github/` and needs `CODEOWNERS`
   approval").
3. End the turn.
