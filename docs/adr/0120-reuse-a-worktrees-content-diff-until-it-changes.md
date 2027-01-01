---
status: accepted
date: 2027-01-01
---

# Reuse a worktree's content diff until the worktree changes

## Context

Each flow scan, and each live conflict check before a launch, runs
`git diff --name-only HEAD` in every linked worktree. Git runs the clean
filter of each modified file it has to compare, and the Git LFS clean filter
writes a temporary copy of the whole file.
[#1649](https://github.com/OttoOps/inspan/issues/1649) measured 91 MB of
temporary writes per pass across three worktrees where nothing had changed.

The other two reads behind a worktree's changed files, the diff from its base
commit and the list of untracked files, run no filter.

## Considered options

1. Scan less often.
2. Turn the filters off for the scan with `-c filter.<name>.clean=`.
3. Keep the last result and ask Git whether the worktree changed.
4. Keep the last result and compare the worktree's state ourselves.

## Decision

Choose option 4. The service keeps the output of `git diff --name-only HEAD`
for each worktree, and both callers share it. It reruns the other two reads
on every scan, so a new base or untracked file needs no check.

A kept result is reused only when all of these match what they were:

- the HEAD commit and its tree, the Git configuration and the index entries
  with their flags,
- the type, size, inode, mode, and modified and changed times of every tracked
  file (on Windows, the type, size, and modified and created times),
- the `.gitattributes` files beside tracked files, and the repository, user
  and system attribute files,
- the same state inside each checked-out submodule, with its untracked files.

An edit can leave a file's size and timestamps alone when it lands within one
tick of the file system's clock. So a file that changed in the 3 seconds
before a check also has its content hashed, and the next check hashes it
again. Hashing reads the file and writes nothing.

The state is read before and after the diff, and the result is kept only when
the two match. A diff that fails, times out or prints an error is never kept.
Two scans of one worktree at the same time share one read. A worktree that no
scan has read for an hour is dropped.

When the configuration names no clean filter, the service runs the diff each
time as before, because there is nothing to save. `git lfs install` adds its
filter to the user's own configuration, so on such a machine every worktree is
checked, even one with no LFS files.

Option 1 only lowers the rate. Option 2 compares a file's raw content with the
stored pointer, so every checked-out LFS file whose timestamp moved would
count as modified. Option 3 has no safe command: `git ls-files -m` and
`git diff` run the filter, and `git diff-files` runs it for a file as new as
the index.

## Consequences

An unchanged worktree runs no clean filter after its first scan.

Any change to a tracked file compares the whole worktree again, so each
modified LFS file is filtered once more per change.

A diff that takes longer than the 5-second limit is never kept, so its
filters run on every scan as they did before. The same holds for a filter
configured only inside a submodule.

Git reports success when an optional filter process, one without
`filter.<name>.required`, answers that it failed. That result is kept until
the next change. Git LFS sets `required`.

The state holds each filter's command and leaves out the program it runs. If
a script outside the repository starts giving different output, the kept
result stays until the next change in that worktree, or until the service
restarts. A file the new script would find clean still counts as modified
until then.

On Windows, a same-size edit that also restores the modified time is missed
until the next change, as it is by Git itself.

Each check reads the status of every tracked file. On a worktree with 100,000
of them it took about 170 ms, and the diff it replaces took about 40 ms when
no filter had to run.
