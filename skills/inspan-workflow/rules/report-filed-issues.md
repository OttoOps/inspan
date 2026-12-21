# Report the GitHub issues you file

The inspan-setup skill installs this rule and rewrites it on each run.
Put your own rules in another file.

Every GitHub issue you file carries its dependency metadata and is reported to
the inspan board as part of filing it. This holds in every thread, whatever
skills it runs and whether or not it has a T3 workflow link, across every
filing path (`gh issue create`, GitHub MCP, or any skill filing a follow-up).

## Canonical `## Flow` block

Include a `## Flow` section in the issue body whenever any dependency, parent,
track, priority, or touched-file path applies (omit lines that do not apply):

```markdown
## Flow
- Parent: #N
- Blocked by: #M, owner/repo#K
- Track: <slug>
- Priority: high|medium|low
- Touches: `path/a`, `path/b`
```

## Wiring and reporting through inspan

Call inspan's `execute` tool, or pipe the same async arrow function to
`inspan exec -` (`~/.local/bin/inspan` when `inspan` is not on `PATH`). When neither
is installed, still write the `## Flow` block and skip the inspan call.

- **Multiple related issues** (an epic with sub-issues, or a phased plan): file
  the whole plan in one `wf.fileIssues` call using symbolic local `id`s:

  ```js
  async () => wf.fileIssues({
    repo: "OWNER/REPO",
    track: "SLUG",
    priority: "high",
    issues: [
      { id: "E", title: "Epic title", body: "..." },
      { id: "P0", title: "Phase 0", parent: "E", touches: ["src/a.rs"], body: "..." },
      { id: "P1", title: "Phase 1", parent: "E", blockedBy: ["P0"], touches: ["src/b.rs"], body: "..." },
    ],
  })
  ```

  `wf.fileIssues` validates the DAG before creating anything, creates issues in
  topological order, writes `## Flow` with real `#N` references, wires native
  GitHub `addSubIssue` / `addBlockedBy` links and labels, and reports each
  issue to the board.

- **Single issue** (`gh issue create`, GitHub MCP, or a follow-up): include
  `## Flow` in the body, then report it and wire native links and labels in one
  `wf.issue` call (since `gh issue create` has no `--blocked-by` or `--parent`
  flags):

  ```js
  async () => wf.issue({
    url: "https://github.com/OWNER/REPO/issues/N",
    title: "TITLE",
    parent: "#EPIC",
    blockedBy: ["#M"],
    track: "SLUG",
    priority: "high",
  })
  ```

  Omit `parent`, `blockedBy`, `track`, `priority`, and `note` when they do not
  apply. Passing any of them wires GitHub's native links and labels
  idempotently (`sync: false` skips GitHub wiring).

- Report each issue once, by URL, as soon as GitHub returns it and before
  telling the user about it.
- `added: false` means the board already lists the issue or has a ticket for
  it; any `parent`, `blockedBy`, `track`, or `priority` you passed still wires
  idempotently.
- An error asking for the caller's thread id: pass `thread` to `execute`, set
  to `$T3CODE_THREAD_ID`.

## PR ownership

**File only.** Report the issue and stop. To report someone else's PR,
give the requester its URL directly. Don't link it, watch it or call
`wf.pr`. A loose report reserves the board entry for your thread.

**File and fix.** You own the PR you open or take over until it merges,
closes or you explicitly hand it off. Linking it, reading its checks
and reporting it on the board start no watch, even with `status: "loose"`.

1. Link the exact PR URL. On open and resume, check this thread's
   `list_thread_pull_requests` for that URL across all pages. Read the PR.
   On resume, after a push, or if T3 returns a different URL, a conversation
   cursor or incomplete data, read the forge by exact URL without caching
   and follow every page. Handle failed checks, comments, reviews and conflicts.
2. Without an inspan link, name the issue you filed on both reports.
   Otherwise the board can select a newer issue. On open, call
   `wf.pr({ event: "opened", repo: "OWNER/REPO", pr: N, head: "<sha>", issue: "<issue URL>" })`.
   After each push, use the new head and the same issue URL in
   `wf.pr({ event: "updated", repo: "OWNER/REPO", pr: N, head: "<sha>", issue: "<issue URL>" })`.
   Linked workers omit `issue` and follow their procedure.
   For a conflict, verify a clean checkout of the owned branch at the
   full PR head. Save that SHA, fetch and rebase onto the current base,
   resolve, rerun the repo checks, then push with
   `--force-with-lease=refs/heads/<branch>:<old sha>`. Stop on a mismatch
   or rejected lease. Keep review, approval and merge gates for the new head.
3. Follow **Confirm the PR watch** in `inspan-workflow`. Keep a live watch.
   If the open PR is unwatched, queue one turn in this thread to reread
   the PR for events missed during registration. Never requeue from that
   turn. Call `watch_pull_request` last with the URL and `until: "merged"`.
   Require `watching: true` for that PR, then end the turn. In the queued
   turn, flag that T3 may miss an initial conflict and arrange independent
   conflict checks until the first watch wake or closure. If either
   step is unavailable, refused or unconfirmed, tell the user or
   orchestrator the URL, head and reason now. Arrange manual checks and
   resume to restore a missing watch.
