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
  reviews, review threads, commits, and comments fresh from the forge and
  bind every check and `wf.merge` call to the live full 40-character head SHA.
- Fail closed. If any check is ambiguous, unreadable, or outside policy, do
  not merge: either return the PR to the worker (when actionable) or
  escalate to a human merge decision.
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
  number,url,state,isDraft,headRefOid,baseRefName,isCrossRepository,author,body,commits,mergeStateStatus,reviewDecision,statusCheckRollup,files,labels,reviews,comments
gh api repos/<repo>/pulls/<number> --jq \
  '{author: .user.login, author_association, head_sha: .head.sha, head_repo: .head.repo.full_name, base_repo: .base.repo.full_name}'
gh pr checks <number> -R <repo> --required
gh api repos/<repo>/commits/<head>/check-runs --paginate
gh api repos/<repo>/commits/<head>/statuses --paginate
```

Also read every review thread (all pages of threads, and check
`comments.pageInfo.hasNextPage` on each thread):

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
              pageInfo { hasNextPage endCursor }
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

When any thread returns `comments.pageInfo.hasNextPage: true`, paginate that
thread's remaining comments by its `id` (`node(id: $id) { ... on
PullRequestReviewThread { comments(first: 100, after: $after) { pageInfo {
hasNextPage endCursor } nodes { url body createdAt author { __typename login } } } } }`)
until `hasNextPage` is `false` before judging finding dispositions.

Verify baseline liveness before evaluating the gates:

- `state == "OPEN"` and `isDraft == false`.
- `headRefOid` matches the head the worker reported (accepting an abbreviated
  7-to-40-character hex prefix when `headRefOid` starts with it, ignoring
  case; bind every subsequent read, the audit note, and `wf.merge` to the
  full 40-character `headRefOid`). A moved head stops here; wait for the
  worker's updated ready.
- Every required check (or every check when the base requires none) has
  finished with a passing conclusion on `headRefOid`. A pending check is
  waited out; a failing check returns to the worker (note: when the worker
  encounters a credit-limited or throttled required `ai-review` check, the
  worker escalates directly via its `review` gate rather than looping in
  `wf.pr ready`).
- `mergeStateStatus` is not `DIRTY` or `BEHIND` (conflict or behind base
  returns to the worker to rebase). A `BLOCKED` state with passing checks
  proceeds to Gate 3 so `inspan-merger` classifies the block and escalates
  cleanly to a human decision.
- Zero unresolved review threads remain.

## 2. Gate 1: Origin, DCO co-author signoff, and review-loop provenance

Autonomous merge applies only to first-party pull requests with clear
provenance showing they passed `review-loop`.

1. **First-party origin:**
   - `isCrossRepository` must be `false` and `head_repo` must equal
     `base_repo` (branch lives in the repository itself, never an external
     fork).
   - `author` (from `gh api repos/<repo>/pulls/<number>`) must be a trusted
     first-party actor for this repository:
     - When Inspan's `githubApp` is configured and routes this GitHub
       repository, the worker PR must be authored by that configured GitHub
       App's bot (not a human `OWNER`, `MEMBER`, or `COLLABORATOR` account,
       and not a different bot). If the author does not match the configured
       App bot (or cannot be verified), do not auto-merge -> **ESCALATE TO
       HUMAN** naming the actual author and expected App bot and noting that
       the operator can either have the worker close and reopen the PR via
       App-routed `gh pr create` (not `pull_request_create`) or review and
       merge it manually.
     - On non-routed GitHub repositories (no `githubApp` configured or the
       installation does not cover the repository) and other forges, a
       repository `OWNER`, `MEMBER`, or `COLLABORATOR` (`author_association`)
       whose ticket thread created this PR is accepted.
   - Any external or fork PR fails Gate 1 -> **ESCALATE TO HUMAN** (never
     auto-merge outside contributions).
2. **Co-author DCO signoff check:**
   - Inspect every commit message returned in `commits`. Automated DCO checks
     typically verify only the primary commit author's `Signed-off-by`
     trailer.
   - If any commit carries a human `Co-authored-by: Name <email>` trailer
     (ignoring bot accounts) without a matching `Signed-off-by:` trailer for
     that same email in the commit message:
     - **RETURN TO WORKER** if the worker can obtain or fix a missing
       authorized signoff, or **ESCALATE TO HUMAN** when another human
       co-author must certify their own signoff.
3. **Explicit `review-loop` provenance notation:**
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

Identify the repository's configured automated PR AI reviewer from
`.github/CONTRIBUTING.md` or `.github/workflows/ai-review-gate.yml` (such as
HeyDeer, CodeRabbit, or Codex).

1. **Check whether any configured AI reviewer completed a pass on this PR:**
   - **HeyDeer:** a completed check run on `headRefOid` named `HeyDeer Review`
     whose publisher `app.slug` matches `heydeer` (case-insensitively) and
     whose `conclusion` is `"success"` (and its review/inline comments read).
     Do not accept a check run named `HeyDeer Review` published by any other
     app.
   - **CodeRabbit:** a submitted `coderabbitai[bot]` review on `headRefOid`
     (`APPROVED`, or a completed review whose findings were addressed and
     threads resolved with the `ai-review` status passing).
   - **Codex or Copilot (or another configured PR reviewer in the repo's
     `AI_REVIEWER` chain):** a completed review from that reviewer's official
     bot/app on `headRefOid` (such as `chatgpt-codex-connector[bot]` or
     `copilot-pull-request-reviewer[bot]`).
2. **If at least one AI reviewer pass ran (on this head or an earlier commit of this PR), audit every Critical and High/Major finding:**
   - Read every review body and review thread opened by the AI reviewer
     across the PR (including resolved threads, with all comment pages read).
   - Identify every finding rated **Critical**, **High**, **Major**, **P0**,
     or **P1** (or any unrated finding that names data loss, security
     disclosure, wrong-target action, or a crash on a normal path).
   - Each Critical or High/Major finding must be addressed in one of two
     verified ways:
     - **Fixed in code:** a later commit on the PR addresses the finding, a
       reply on the thread cites the commit SHA, and the thread is resolved.
     - **Tracked in a filed ticket (non-security findings only):** a
       follow-up issue was filed in the tracker (with the repo's issue
       metadata), a reply on the thread links that issue (`#<issue>` or full
       URL) with why it is deferred, and the thread is resolved.
   - **Security-sensitive deferrals:** if a Critical or High/Major finding
     describes a vulnerability covered by `.github/SECURITY.md` and was not
     fixed in code on this PR, do **not** require or accept a public tracker
     issue disclosing exploit details - **ESCALATE TO HUMAN** so the
     maintainer handles private disclosure under `.github/SECURITY.md`.
   - Minor, Trivial, and nitpick findings may be replied to as advisory and
     resolved without code changes or filed issues.
   - If any Critical or High/Major finding is unresolved, or was dismissed
     without either a fix commit or a linked follow-up issue -> **RETURN TO
     WORKER** naming the specific thread URL(s) and asking the worker to fix
     each one or file a tracked follow-up issue (or escalate privately for
     security vulnerabilities). If the worker already disputed the finding ->
     **ESCALATE TO HUMAN**.
3. **If no AI reviewer pass completed, check for maintainer skip or configured-reviewer throttling:**
   - **Maintainer skip:** an `ai-review-skip` label on the PR or a
     `/ai-review skip` comment from a repository `OWNER`, `MEMBER`, or
     `COLLABORATOR` satisfies Gate 2.
   - **Configured reviewer credit restriction or throttling:** inspect issue
     comments, review bodies, and check-run outputs from **the configured PR
     reviewer itself** (not a different provider) for explicit credit
     exhaustion, quota limit, billing restriction, or rate-limit / throttling
     notices.
   - **Verified credit restriction or throttling from the configured
     reviewer:** Gate 2 does not reject the PR on missing AI review (Gate 1's
     `review-loop` still holds). Record the exact notice for the audit note,
     then proceed to Gate 3 (if the repository's required `ai-review` check
     blocks `mergeStateStatus`, Gate 3 escalates to a human decision rather
     than bypassing the ruleset).
   - **No maintainer skip and no verified throttling from the configured
     reviewer** (for example, the reviewer has not run yet, paused after N
     commits, or errored transiently): **RETURN TO WORKER** to trigger or
     wait out at least one pass from the configured AI reviewer (per the
     repo's `CONTRIBUTING.md`), then call `wf.pr ready` again.

## 4. Gate 3: Safety and forge guards

Even when Gates 1 and 2 pass, **ESCALATE TO HUMAN** if any of these hold:

- `mergeStateStatus` is `BLOCKED` (for example, `CODEOWNERS` approval is
  required on `.github/`, `AGENTS.md`, `.coderabbit.yaml`, or `.inspan.json`;
  or a required `ai-review` status check is held pending or failing while
  the reviewer is credit-limited/throttled).
- Any changed file in `files` is `.inspan.json` or `.t3-workflow.json` (changes
  to the autonomous merge or workflow policy always require human review, even
  on repositories without a `CODEOWNERS` ruleset).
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

1. Record a concise audit summary covering:
   - PR reference and 7-char head SHA (bound to full 40-char `headRefOid`)
   - Origin, DCO co-author check, and `review-loop` summary (rounds and model)
   - Configured PR AI reviewer result (reviewer name + pass status, or
     verified throttle/skip) and count of Critical/High findings fixed vs.
     tracked in filed issues
   - **With a parent link** (the board or an overseer): send the summary via
     `wf.send({ kind: "note", body })` using
     [board references](../inspan-workflow/SKILL.md#board-references).
   - **Root ticket (no parent link):** write the audit summary directly in
     this thread (do not call `wf.send`).
2. Merge via `wf.merge({ repo, pr, head: <full 40-char headRefOid>, method })`,
   then continue `inspan-ticket`'s post-merge sequence ("On the user's word"
   items 2 to 4: handle `merged` / `queued` / `waiting` / `refused`, delete
   the remote branch once merged, advance any later `pr`-scoped delivery
   stages honoring each stage's own gate, and send the worker `"Merged
   #<number> at <merge commit sha>. Hand off."`).

### RETURN TO WORKER

An actionable gap blocks autonomous merge on a first-party PR (missing
`review-loop` notation, missing co-author signoff the worker can fix,
unaddressed Critical/High AI-review finding without a fix or filed ticket,
missing AI reviewer pass when not throttled, failing check, conflict, or
`BEHIND`):

1. Do not call `wf.merge` and do not open a human merge gate.
2. Reply to the worker via `wf.reply({ to: "<worker>", body })` listing the
   exact failing check(s), thread URL(s), and what to do before calling
   `wf.pr ready` again.
3. End the turn.

### ESCALATE TO HUMAN

A human decision or forge approval is required (external/fork PR, author
mismatch on a GitHub App-routed repository, `BLOCKED`
by `CODEOWNERS` or credit-blocked required `ai-review` check, `.inspan.json`
policy change, human change request, uncertified human co-author, security
deferral, disputed finding, or `Door: one-way`):

1. Do not call `wf.merge`.
2. Fall back to `inspan-ticket`'s standard human merge gate:
   - **With a parent link:** send `wf.send({ kind: "gate", gate: "merge",
     body, options })` naming `head <sha>` and the PR URL.
   - **Root ticket (no parent link):** show the same `**ACTION NEEDED:**`
     line directly to the user in this thread naming `head <sha>` and the PR
     URL (do not call `wf.send`).
   In both cases include a one-line explanation of why `inspan-merger`
   deferred to a human (for example: "PR modifies `.inspan.json` and needs
   human review" or "HeyDeer is credit-limited while `ai-review` is required;
   add `ai-review-skip` or merge on GitHub").
3. End the turn.
