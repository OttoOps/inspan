# Contributing

Bug reports, fixes, tests, documentation, ports to other platforms and new
upstream integrations are welcome. Start with the
[contribution guide](https://github.com/OttoOps/inspan/blob/main/.github/CONTRIBUTING.md).
It covers the DCO signoff every commit carries (`git commit -s`), how pull
requests merge, and what the project will not take.

Report vulnerabilities privately through the
[security policy](https://github.com/OttoOps/inspan/blob/main/.github/SECURITY.md).
Participation follows the
[Code of Conduct](https://github.com/OttoOps/inspan/blob/main/.github/CODE_OF_CONDUCT.md).
The code is under the
[Apache 2.0 license](https://github.com/OttoOps/inspan/blob/main/LICENSE).

## Checks

Run the checks CI runs, from the repository root:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
python3 -m unittest discover -s tests/skills -v
python3 -m unittest discover -s tests/ci -v
shellcheck deploy/*.sh              # when you change an installer
actionlint                          # when you change a workflow
```

CI compiles for macOS on Linux and runs those tests on a Mac when a change can
behave differently there
([ADR 0103](https://github.com/OttoOps/inspan/blob/main/docs/adr/0103-compile-for-macos-on-linux.md)).
On a Mac, the commands above need nothing extra.

The board at `/` is built from `web/` and embedded by `build.rs`. To embed
it, build the app first with Node 24, then build inspan:

```bash
npm --prefix web ci && npm --prefix web run build && cargo build --release
```

Without `web/dist/` a debug build and the Rust checks still pass, and `/`
answers 503 with the build command. A release-profile build runs the npm
build itself when `web/dist/` is missing. For live work on the app, run a
local inspan with the app built in, since the dev server reads its CSRF
token from that inspan's `/`, then `npm ci && npm run dev` in `web/`: Vite serves
`http://localhost:5173/` and proxies
`/api` to the inspan at `INSPAN_URL`, which defaults to
`http://127.0.0.1:47731`. The
[contribution guide](https://github.com/OttoOps/inspan/blob/main/.github/CONTRIBUTING.md)
has the details and the app's own checks.

To change the installers or workflows, also install
[ShellCheck](https://www.shellcheck.net/) and
[actionlint](https://github.com/rhysd/actionlint). `deploy/install.ps1` must run
on Windows PowerShell 5.1. The contribution
guide shows how to try `install.sh` against a scratch `HOME`.

The test suite runs against an in-process fake T3 and fake MCP servers, so most
work needs no T3 Code server. On Linux and macOS, the GitHub App tests also need
`openssl` on `PATH`, because they generate a throwaway RSA key on each run. `tests/fixtures/t3-tools.json` is a snapshot of
T3's 74 tools. At runtime the catalog comes live from `tools/list`, refreshed
every 10 minutes and cached in the store for when T3 is down.

### Sidepull pin check

Installs trust only the sizes and SHA-256 digests compiled into Inspan, and
fetch no checksum file. There are two sets:

- `src/sidepull_release.json` pins the linked server's workers. It moves with
  the `unridden` crate in `Cargo.toml`, `Cargo.lock` and `fuzz/Cargo.lock`.
- `src/sidepull_python.json` pins the source, `uv` and workers of the Python
  server, and stays at 0.6.1.

When you change either file, check both sets against their releases once:

```sh
cargo test --locked --lib -- --ignored every_pinned_worker_matches_the_release_checksums the_python_servers
```

The checksum tests download each release's `SHA256SUMS`. They compare that
file's own digest with `checksums_sha256`, then match every worker pin by file
name and digest. The third test downloads the Python server's source archive
and its `uv` archives, and checks their sizes and digests. For a new release,
put the new `SHA256SUMS` digest in `checksums_sha256` and confirm it against the
release's attestation or another copy you trust.

`.github/workflows/sidepull.yml` runs these tests and two wider checks:

- **The linked pin.** Twice an hour it looks for a newer stable Sidepull
  release. A candidate needs a `SHA256SUMS` file and four worker bundles that
  match it, each attested by Sidepull's release workflow for that tag and
  commit. It doesn't need Python files or a source archive. A candidate that
  passes becomes a pull request. A changed Glimmer prompt compiler holds it for
  review and fails the run, until a code owner accepts that exact release as
  [Compare a Sidepull release](unridden-checks.md#compare-a-sidepull-release)
  describes.
- **The Python pins.** The four 0.6.1 workers get the same check. Their
  attestations name `OttoOps/unridden`, which is what the Sidepull repository
  was called when it built them, so the check requires that name. The 0.6.1
  source archive can't get this check, because that release's `SHA256SUMS`
  doesn't list it and GitHub has no attestation for it. The job compares it
  with its pinned size and digest and with the digest GitHub reports for the
  asset, then looks for the files the Python server needs. This job also runs
  on a pull request that changes `src/sidepull_python.json`, a Sidepull script
  or the workflow.

A scheduled run remembers a held release and a passed Python check, and repeats
the work only when its inputs change. A held release therefore fails one run,
and later runs pass. Broken Python pins fail every run until they are fixed.
GitHub can start a scheduled run hours late. See
[ADR 0111](https://github.com/OttoOps/inspan/blob/main/docs/adr/0111-check-a-sidepull-candidate-against-the-linked-server.md).

### Text on the board

[Board text](board-text.md) says how each part of the board shows Markdown, and
which helper to use when you add one.

### Board browser checks

Playwright runs the built board in Chromium against fixture responses.
Use it for what a person can see or do, including focus, scrolling, layout
and the order of live updates. Rust tests check the API fixtures and the
generated TypeScript bindings. A passing browser case alone cannot verify a
change to a Rust handler.

Run these commands in `web/` after `npm ci` and installing Chromium as in
the contribution guide.

```sh
npm run e2e:check-shards
npm run e2e
npm run e2e -- --shard=1/6
```

The first command compares the full Playwright list with all six shards.
It checks names and projects, including cases that skip one viewport at
runtime. Each shard gets every sixth case so one runner does not get all
the slow desktop cases in a file. To collect an extra report, use
`--add-reporter=json`. `--reporter` replaces the configured reporters,
including the one that assigns cases to shards.

When a test changes a title, keep the original row's timestamp so sorting
does not change too. When a reply waits for Undo, wait for the board to
show the pending reply, advance the page clock and check when the request
leaves the browser. Layout, font metrics and CSS animations still need a
real rendering pass. The short undo windows exercise the real clock too.

### Fault rules

`FakeT3` and `FakeGitHub` fail or hold calls by rule. A rule names an op, an
optional target, and the matching call it fires on. The op is a T3 tool such
as `t3_thread_send`, or a GitHub operation such as `read` or
`mergePullRequest`, and `*` matches every call. The target is a thread id on
T3, or `owner/name#number` on GitHub:

```rust
h.github.fault(Rule::on("read").pr("acme/widgets", 7).call(1).fail(Failure::refused("try again")));
h.fake.fault(Rule::on("t3_thread_send").fail_after_effect(Failure::down("reply lost")));
```

A gate holds one call while the test runs another, on a harness with no other
`t3_thread_send` rule:

```rust
let gate = Gate::new();
h.fake.fault(Rule::on("t3_thread_send").call(1).gate(&gate));
let parked = h.fake.call("t3_thread_send", json!({"threadId": "mcp:a", "message": "first"}));
let race = async {
    gate.arrived().await;
    h.fake.call("t3_thread_send", json!({"threadId": "mcp:b", "message": "second"})).await.unwrap();
    gate.release();
};
let (parked, ()) = tokio::join!(parked, race);
```

- `fail` returns the error before the call takes effect.
- `fail_after_effect` applies the call, then returns the error.
- `gate` parks the call until `release()`, and `arrived()` waits for it to
  park. A call that matches two gates arrives at both before it waits on
  either.
- `gate_after_effect` applies the call, then parks it before the caller sees
  the result. A test uses it to hold a read whose answer goes stale.

The op `reconcile.pr` targets one pull request inside the batched reconcile
read, and a `Failure::typed` there keeps its type on that pull request's error.
After `alias_repo`, a pull request target matches the repository's old name and
its new one. `set_jitter(Some(seed))` adds seeded `yield_now()` calls to every fake
call, and the concurrent chaos tests pass their seed.

A hidden `bench` command measures latency and RSS against the in-process fake
T3:

```bash
inspan bench -n 1000 --tools tests/fixtures/t3-tools.json
```

### Thread lifecycle

`FakeT3` reads the test clock, `H::clock`, so a thread's run lasts in virtual
minutes:

- `start_run(id, Some(minutes))` sets the thread `running`. Once the clock
  passes that many minutes it reads `idle`, with `updatedAt` at the run's end.
  `None` runs until `finish_run`.
- `run_on_send(id, minutes)` starts a run on every `t3_thread_send` to the
  thread, or pushes out the end of the run already going.
- `finish_run(id, status)` ends the run as `idle`, `completed`, `failed`,
  `interrupted` or `cancelled`.
- `archive(id)` archives the thread, and `remove(id)` deletes it.

```rust
h.fake.run_on_send(WORKER, 20);
h.wf(TICKET, "reply", json!({"to": WORKER, "body": "rebase"})).await; // Sent. The worker runs for 20 minutes.
h.wf(TICKET, "reply", json!({"to": WORKER, "body": "lint"})).await; // Queued in the outbox.
h.tick(21).await; // The run has ended, so the watcher delivers the queued reply.
```

`tests/all/lifecycle.rs` drives each watcher branch this reaches and checks its
`Reach` counter: `OutboxHeld`, `StallReported`, `IdleEscalated`,
`BadEndNudged`, `WorkerArchived`, `WorkerThreadGone`, `TicketArchived` and
`TicketThreadGone`.

### GitHub pull request state

`FakeGitHub` keeps each pull request's state and changes it the way GitHub
does:

| Call | Effect |
| --- | --- |
| `push(repo, n, head)` | Moves the head, starts a pending `ci` check on it, and takes the pull request out of the merge queue. |
| `set_status(repo, n, merge_state, draft)` | Sets the merge state and the draft flag. |
| `set_checks(repo, n, checks)` | Replaces the check runs on the head. |
| `set_queue(repo, n, enabled, queued)` | Turns the merge queue on or off for the pull request, and adds it to the queue or takes it out. |
| `drop_from_queue(repo, n, reason, at)` | Takes it out of the queue with a timeline reason. |
| `advance_queue(repo, at)` | Merges the pull request at the front of the queue and moves the rest up. |
| `finish(repo, n, state, at, commit)` | Merges or closes it and takes it out of the queue. |
| `reopen(repo, n)` | Reopens a closed pull request. |
| `reassign_id(repo, n)` | Gives it a new node ID, so a merge by the old ID fails. |

`enqueuePullRequest` and `mergePullRequest` work on the same queue, and queue
positions follow queue order. The chaos tests change GitHub only through these
calls, and after each op `pr_chaos` checks that the fake matches the shadow
model.

### Chaos testing

`tests/all/pr_chaos.rs` runs seeded Swarm-weighted sequential chaos and
concurrent race tests against the shadow model, and it replays every committed
NDJSON op list in `tests/chaos_corpus/*.ops`. Among its ops, a ticket calls
`wf.merge`, the merge queue merges its front pull request, and a worker's run
ends completed, failed, interrupted or cancelled.

| Variable | Effect |
| --- | --- |
| `CHAOS_SEED=<n>` | Run one seed in `seeded_sequential_chaos` or `concurrent_chaos`. |
| `CHAOS_SEED_START=<n>`, `CHAOS_SEEDS=<k>` | Run `k` seeds starting at `n`. Defaults are 150 sequential seeds and 30 concurrent seeds. |
| `CHAOS_REACH=1` | Print `ReachSnapshot` and `OpStats` execution coverage after sequential chaos. |
| `CHAOS_SHRINK=1` | On a sequential failure, run 1-minimal `ddmin` and value simplification, write `tests/chaos_corpus/<hash>.ops` or `$CHAOS_CORPUS_DIR/<hash>.ops`, and print a ready-to-paste `#[tokio::test]`. |
| `CHAOS_OPS=<path>` | Replay one `.ops` file in `pr_chaos::seeded_sequential_chaos`. Combines with `CHAOS_SHRINK=1`. |
| `CHAOS_SENTINEL=<name>` | With `--features test-sentinels`, enable one planted sentinel during seeded or `CHAOS_OPS` runs. |

Examples:

```bash
# Shrink a failing seed into tests/chaos_corpus/<hash>.ops
CHAOS_SHRINK=1 CHAOS_SEED=42 cargo test --locked --test all pr_chaos::seeded_sequential_chaos -- --nocapture

# Replay one saved .ops file
CHAOS_OPS=tests/chaos_corpus/<hash>.ops cargo test --locked --test all pr_chaos::seeded_sequential_chaos -- --nocapture

# Run the planted-sentinel acceptance and shrink checks
cargo test --locked --features test-sentinels --test all sentinel_acceptance -- --nocapture
```

`pr_chaos::chaos_corpus_replays_cleanly` replays every `.ops` file committed
under `tests/chaos_corpus/` during plain `cargo test --locked`. The NDJSON
loader ignores blank lines and `#` comment lines, so a file can carry
`# source:` and `# failure:` headers above its ops.

### Race tables

`tests/all/pr_chaos/races.rs` runs each ranked race in every order. A table
has 2 to 4 steps, and each step runs in one of these ways:

- `At::Now` runs the step when its turn comes.
- `At::Start` runs it while the gated steps start, in table order.
- `At::Before(op, n)` parks the `n`-th GitHub `op` call before it takes
  effect. The count covers every step's matching calls, so in R3 the gate on
  `read` call 2 parks reconcile's first read, because the direct `ready` made
  read 1.
- `At::After(op, n)` parks that call after it takes effect.

The gated steps start in table order and park. The table then releases the
other steps one at a time, in every order, and each finishes before the next
starts. Four steps make at most 24 schedules.

After each schedule the table clears the faults and calls
`Wf::reconcile_ran` until the state stops changing. `reconcile_ran` returns
`None` when another pass held the reconcile lock, so a skipped pass never
counts as a quiet one. The table then checks the safety invariants. The step
statuses and the end state must match some serial order of the same steps.
A step that returns `superseded`, or a reconcile that returns `skipped`, may
drop out of that order. The late enqueue reply table skips the serial match,
because reconcile can see that queue entry on GitHub before `wf.merge` records
it. It checks instead that no merge is reported to both the board and a ticket,
and that `wf.merge` never leaves a wait behind once reconcile has seen the
pull request merge.
Approval tokens come from `SeqIds` through
`Wf::set_id_source`, so they are the same on every run.

| Table | Race |
| --- | --- |
| R1 | `wf.merge` against `reconcile::advance`, after a fresh read, after a stale one, and with a late enqueue reply |
| R2 | `advance` against `answer` and `dismiss_at` on the ready card |
| R3 | a worker's `ready` against reconcile's retry of it |
| R4 | reconcile's `tracked` snapshot against `adopt`, `ready` and `answer` |

`bounded_bursts_quiesce_safely_and_match_a_serial_order` runs 2 to 5 of these
ops at once under seeded jitter. Then it settles the state, checks the same
invariants, and compares the result with every serial order, at most 120.

### Nightly chaos

`.github/workflows/chaos-nightly.yml` runs every night on Linux, and on demand
from the Actions tab. It has two parts:

- **Swarm sweep.** 200,000 sequential seeds in a release build, split across
  the runner's cores with each shard's temporary files on `/dev/shm`. The first
  seed is the last eight digits of the run ID times the seed count, so runs
  sweep different ranges until those digits repeat. A
  failing shard's seed is shrunk with `CHAOS_SHRINK=1`, and the
  `chaos-failures` artifact holds one `<hash>/` folder per distinct
  shrunk `.ops` file. Each folder has the `.ops` file, the shrink log, a replay
  trace and the seeds that shrank to it. The job summary lists each hash and
  the `Reach` hit rates per 1,000 seeds.
- **Coverage and reach.** `cargo-llvm-cov` line and region coverage of `src/`
  by the `pr_chaos` tests, with the text summary and the `Reach` table in the
  job summary and an `lcov.info` in the `chaos-coverage` artifact.

A dispatch can set the seed count, the first seed, and a planted sentinel. A
sentinel builds with `test-sentinels`, so the sweep fails on purpose and shows
the shrink path working. To promote a failure, download its `.ops` file, check
that it replays, and commit it under `tests/chaos_corpus/` with the fix:

```bash
CHAOS_OPS=<hash>.ops cargo test --locked --test all pr_chaos::seeded_sequential_chaos_holds_all_invariants -- --exact --nocapture
```

The workflow does not file issues. A later job could read the hashes from the
`chaos-failures` artifact and open or comment on one tracking issue per hash,
with `issues: write` granted to that job alone.

### Diff mutation check

`.github/workflows/mutants-diff.yml` grades the mutants in the lines a change
adds, with the grading setup in `.cargo/mutants.toml`. It runs only when
dispatched, by hand or by the `mutants` label (see "Grading a pull request"
below). To grade a branch, run:

```bash
gh workflow run mutants-diff.yml --ref <branch> -f base=<commit> -f head=<commit>
```

`head` defaults to the tip of `<branch>` and `base` to the parent of `head`,
so a dispatch with no inputs grades the branch's last commit. The run grades
what `head` adds since its merge base with `base`, so `-f base=main` grades a
whole branch. Both commits must be in this repository. When `head` is not the
tip of `<branch>`, the job checks `head` out and copies `.cargo/mutants.toml`
and `.cargo/config.toml` from `<branch>` over it, so an older commit is graded
with the current grading setup. Add `-f pr=<number>` to post the results on
that pull request, as the label does. With `pr`, the run ignores `base` and
diffs from the pull request's base, so the comment covers the whole pull
request.

A plan job diffs the two commits and stops when none of the changed files is
in `.cargo/mutants.toml`'s `examine_globs`. It also stops, and its summary says
to try again later, when a scheduled `mutants-nightly-v2.yml` run is in
progress, as a dispatched nightly run does, or when other mutants runs hold
all 55 job slots they share (see "Sharing the runners" below). Otherwise it
lists the mutants in the changed lines and splits them into shards of 9,
from the same measured 205 seconds a mutant as the nightly sizing below, and
grades at most 20 shards at a time, fewer when other mutants runs hold
slots. Each shard runs `cargo mutants --in-diff` with the
`mutants` profile and the whole `--test all` suite under nextest, inside a
10 GiB memory cap, and is stopped after 80 minutes of its 90. Runs on one
branch queue behind each other and never cancel one another.

The report job runs even when shards fail, merges what they produced, and
writes the caught, missed, timeout and unviable counts per file to the job
summary, followed by each missed and timed-out mutant and the seconds per
mutant, split into build and test. When a shard did not finish, the summary
names it and marks the counts as partial. The `mutants-diff` artifact holds
the summary and each shard's `outcomes.json`.

The check is advisory. It is never a required check, and it passes when
mutants survive. A shard fails only when cargo-mutants itself fails, such as
when the unmutated tree does not build or its tests fail. A survivor means no
test in the suite notices that change: either a test should, or the line does
nothing a test can see.

### Grading a pull request

Add the `mutants` label to a pull request to grade it. Adding the label starts
a `mutants-diff.yml` run on the pull request's branch, and while the label
stays on, each push starts another. A pull request without the label starts no
mutants job and shows no mutants check. To grade the same commit again, remove
the label and add it back. The run uses the `mutants-diff.yml` on the pull
request's branch, so a branch cut before the label existed needs `main`
merged or rebased in first; until then the dispatch fails with a warning in
the `mutants label` job's log.

The `mutants label` workflow starts these runs. On a pull request without the
label its job is skipped. It dispatches only for a branch in this
repository. A pull request from a fork is not graded by the label,
because grading runs the pull request's code. To grade one, read its commits,
push them to a branch here named `mutants/pr-<number>`, and dispatch with
`-f pr=<number>`. The dispatch runs that branch's own workflow files, so
first check that the fork changes nothing under `.github/`:

```bash
git fetch origin pull/<number>/head
git diff --stat origin/main...FETCH_HEAD -- .github
git push origin FETCH_HEAD:refs/heads/mutants/pr-<number>
gh workflow run mutants-diff.yml --ref mutants/pr-<number> -f pr=<number>
```

When the report finishes, the run's `comment the survivors` job posts one
comment on the pull request, or updates the one it posted before. It is the
only job in the run that can write to the pull request. It checks out
`main`'s `.github/scripts`, reads only the run's results, and never builds or
runs the pull request's code. It posts only when the run graded the pull
request's own branch, or `mutants/pr-<number>` for a fork, and the graded
commit is the pull request's head or an earlier commit in its history. When
the pull request's range moved after the run graded it, by a retarget or by
merging its base in, the results are not posted, and the next push or a
relabel grades the new range. The comment
gives:

- the graded commits, a link to the run, and the caught, missed, timeout and
  unviable counts;
- each missed mutant in a line the pull request adds, with its file, line and
  mutation, linked to the line;
- how many other survivors sit on lines the pull request did not add. These
  are mostly a whole-function mutant, such as `replace f -> bool with true`,
  in a function whose body the pull request changed. The run summary lists
  them;
- whether shards did not finish, which makes the counts partial;
- whether the pull request has moved on to a newer head than the one graded.

A run for an older push never overwrites the results of a newer one, so the
comment only moves forward: results for the pull request's current head
replace anything else, and results for an earlier commit never replace
those for the current head or for a later commit. The comment counts timed-out mutants and leaves them out of the list. When a
run grades nothing, such as when no file in `examine_globs` changed, the
comment says why.

### Nightly mutation grading

`.github/workflows/mutants-nightly-v2.yml` grades the mutants in
`.cargo/mutants.toml`'s `examine_globs` with the same setup as the diff
check: the `mutants` profile, the whole `--test all` suite under nextest, and
a 10 GiB memory cap on each shard. For now it runs only when dispatched;
[#494](https://github.com/OttoOps/inspan/issues/494) puts a weekly full sweep
and a nightly diff run on a schedule. A run is one of two kinds:

- **Full** grades every mutant. When every planned mutant has an outcome, it
  posts a `mutants/full` commit status on the graded commit with the counts in its
  description, the same context and meaning as drawbar's `mutants-nightly.yml`.
- **Diff** grades only the mutants in lines changed since the last fully
  graded commit, the newest commit in the graded commit's first-parent
  history with a successful `mutants/full`. On a scheduled run that history
  is `main`'s. A branch dispatch also finds a branch commit that a dispatched
  full run graded. It diffs that commit against the graded one and runs
  `cargo mutants --in-diff`. When no file in `examine_globs` changed, it
  grades nothing and its summary says so. When no commit in that history has
  `mutants/full` yet, a diff run has no commit to diff from, so it grades
  nothing and its summary says to dispatch a full run.

To dispatch one:

```bash
gh workflow run mutants-nightly-v2.yml --ref <branch> -f mode=full
gh workflow run mutants-nightly-v2.yml --ref <branch> -f mode=diff
```

`mode` defaults to `full`, so the command the cargo-lane shim prints when it
refuses a local whole-crate run dispatches a full run once you change its
`mutants-nightly.yml` to `mutants-nightly-v2.yml`: the shim still names the
old path, which GitHub refuses to dispatch. The branch you dispatch on must
contain `mutants-nightly-v2.yml`, so rebase a branch from before ADR 0061 on
`main` first. `width` sets how many
shards a dispatched run grades at once, `20` (the default) or `55`. Add
`-f width=55` only for the staged runs of #494's re-enable, or when Paul
asks for it (ADR 0036): a 55-wide run holds every job slot mutants runs
share, so while it runs, labelled pull requests and scheduled runs grade
nothing.

Dispatch only on a branch you trust. A dispatch runs the workflow file and
`.github/scripts` from that branch, and a drill on a branch files the
survivors issue with an `issues: write` token, so a branch that changes
either can file issues. No job that runs the branch's code holds
`statuses: write` (ADR 0061): the `post mutants/full` job checks out nothing,
takes the report job's counts as data, and posts only when they match the
form `caught N, missed N, timeout N, unviable N of N`. A branch's scripts can
still make a run on that branch report counts it did not grade, so a
branch's `mutants/full` is only as trustworthy as the branch.

The workflow lived at `mutants-nightly.yml` until ADR 0061, and every older
commit still carries that file with the report job that held
`statuses: write`. That workflow is disabled on GitHub, which refuses to
dispatch it on any ref. Leave it disabled.

Either kind skips a commit that already has a successful `mutants/full`
status. With `-f force=true`, a full run grades that commit again and posts
the status again. A diff run on that commit diffs it against itself, so it
grades nothing, forced or not.

**Sizing.** A plan job lists the mutants with `cargo mutants --list` and
packs them into shards by how long each took in the newest earlier full run
on the same branch whose `mutants-nightly` artifact has not expired (ADR
0038). A mutant that run did not grade is planned at the mean of that run's
mutants with the same file and mutation, or else of all its mutants. The
most expensive mutants go first, each to the shard with the least planned
time, and the plan adds shards until the heaviest is planned at 45 minutes:
about 11 minutes of setup and the unmutated baseline, then its mutants'
times. GitHub caps a matrix at 256 jobs, so today's crate fills the matrix
and its heaviest shard is planned at about 54 minutes. The plan job's
summary names the run it read and the heaviest shard's planned time, against
round-robin shards of the same count. With no earlier run to read, it deals
the mutants round-robin at 245 seconds a mutant, into at most 254 shards
plus 0-2 by run number.

Each shard grades the mutants the plan gave it, passing cargo-mutants one
anchored, escaped `--re` per mutant name. Before it grades, it runs `cargo
mutants --list` with the same arguments and fails, naming them, if cargo-mutants
would grade any mutant outside its list. Each shard job has 90 minutes.
cargo-mutants runs in a scope that is stopped after 80 minutes, and
`.cargo/mutants.toml`'s timeout multipliers stop any one mutant at twice the
baseline's time. A shard stopped at 80 minutes still uploads the mutants it
graded, and its job passes with a warning.

The nightly runs cargo-mutants built from upstream commit
`b00aff0c6ca0670bccdf4eb2ece9e15c4c35c8b9`, which makes `--re` filter "delete
field" mutants; 27.1.0 grades every one of them in every shard (ADR 0041). The
`build cargo-mutants` job builds it once, caches it by that SHA, and hands
the same binary to the plan, matrix and finish jobs. `mutants-diff.yml` stays
on 27.1.0, since it passes no `--re`. Both go back to a release once one
carries the fix.

**Finishing the leftovers.** Once every shard has ended, the `find leftovers`
job lists the planned mutants that no shard graded, from stopped shards and
lost ones, and the `finish` job grades them in as few shards as fit 45
minutes, at most the run's width, under the same cap and 80-minute stop.
When mutants still have no outcome after that, the run is partial: its
summary names them and it posts no `mutants/full`. A shard stopped at 80
minutes is only a warning, so such a run still passes unless a shard or
finish job failed some other way.

**Sharing the runners.** OttoOps runs at most 60 jobs at once across its
repositories. A dispatched run grades at most 20 or 55 shards at a time, as
its `width` input says, the scheduled weekly full sweep 55, and the
scheduled nightly diff run 40. A full run takes about five waves of shards
at 55 wide, close to four hours, and about thirteen at 20 wide, about ten
hours. Scheduled runs share one concurrency group that queues and never
cancels, so the weekly and nightly runs never overlap. Dispatched runs share
a second group, so two never run at once. GitHub keeps one pending run per
group, so a third dispatch, made while one runs and one waits, replaces the
waiting one.

To keep five job slots free, all mutants runs together grade at most 55
shards at once. A dispatched run's name carries the width it asked for, such
as `mutants-nightly full, 55 wide`, and each run's gate counts the slots the
other runs in progress hold: a dispatched run its asked width, and each
`mutants-diff.yml` run 20. A run then grades at most what is left of the 55.
When that is less than it asked for, its summary says so and names the runs
holding the rest; when nothing is left, it grades nothing and its summary
says why. A dispatch made while a scheduled run is in progress also grades
nothing and says to dispatch again later.

**Kill switch.** Set the repository variable `MUTANTS_NIGHTLY` to `off` to
skip scheduled runs before any shard starts. The skipped run's summary says
the switch skipped it. Delete the variable to turn them back on. Dispatched
runs ignore the switch, since whoever dispatches one can cancel it.

```bash
gh variable set MUTANTS_NIGHTLY --body off
gh variable delete MUTANTS_NIGHTLY
```

**Failure issue.** After each scheduled run, the `file the failure` job opens
an issue titled "mutants-nightly: a scheduled run needs attention", or
comments on the open one, when a job failed, the run was cancelled, or
mutants were left ungraded, after the finish job, on this scheduled run and
the one before it. A run cancelled
before that job could start, while queued or by a force-cancel, is filed by
`.github/workflows/mutants-nightly-cancelled.yml` instead. Each entry has
the run's URL, its kind and commit, and what went wrong. Close the issue once
the cause is fixed; the next problem opens a new one. Dispatched runs never
file it.

**Survivors issue.** After each run on `main` whose report job finishes, the
`file new survivors` job compares the run's missed mutants with the
survivors that earlier runs reported. It names a survivor by its file and
mutation, without the line and column, so a survivor that only moved is not
new. The cost is that a second copy of a known mutation in the same function,
graded by a run that does not grade the first, is not reported as new. When some are new, it opens an issue titled "mutants-nightly: new
survivors", or comments on the open one, with the new survivors, the run and
the run it compared against. Close the issue once they are handled; the next
new survivor opens a new one. This issue is separate from the failure issue
above, and a dispatched run on `main` files it as a scheduled one does.

The list of known survivors travels from run to run as the
`mutants-nightly-survivors` artifact, which each run reads from the newest
earlier run on the same branch that left one. A full run that grades every
planned mutant replaces the list with its own survivors, so a survivor that a test
later catches and that comes back counts as new again. A diff run, or a full
run that left mutants ungraded, adds its survivors to the list. A run that finds no
earlier list files nothing: it records its survivors as the starting list,
because every survivor of a first full run would be new, and an issue listing
hundreds of them would not be read. Its summary says so.

To test the issue without touching `main`'s list, dispatch on a branch with
`-f drill=<regex>`. A drill grades only the mutants whose names match the
regex, posts no `mutants/full`, and files the survivors issue even though the
branch is not `main`. Its list of known survivors is the branch's own. A run
on any other branch without a drill files nothing. A drill plans from the
branch's earlier full runs, or else from `main`'s.

```bash
gh workflow run mutants-nightly-v2.yml --ref <branch> -f drill='in headings$'
```

To test the finish job, add `-f stop=<minutes>`, from 1 to 80, which stops
each matrix shard that much sooner. The baseline alone takes about 9 minutes,
so `-f stop=16` leaves most shards a few mutants short. The finish job still
gets 80 minutes.

**Reading the report.** The report job runs even when shards fail. It merges
every shard that left results, the finish shards included, taking one caught,
missed, timeout or unviable outcome per mutant from their `outcomes.json`
files, and writes the
caught, missed, timeout and unviable counts per file to the job summary. A diff run lists each missed
and timed-out mutant under the table, and a full run leaves them to
`missed.txt` and `timeout.txt` in the `mutants-nightly` artifact. The
summary says how many mutants stopped or lost shards left and how many of
them the finish job graded. When some still have no outcome, it lists them
(all of them in `ungraded.txt` in the artifact) and marks the counts as
partial, and a full run posts no `mutants/full`. When a shard's artifact
fails to download, the report job uploads what it has and then fails, so a
scheduled run files the issue. The seconds per mutant,
split into build and test, come last. The `mutants-nightly` artifact holds
the summary, the merged `outcomes.json`, and each shard's own. As with the
diff check, a survivor is a change no test in the suite notices.

### Fuzzing

`fuzz/` holds a [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) target,
`decode_ops`, that decodes libFuzzer's bytes into a chaos program with
`OpWeights::UNIFORM` and runs it through the `pr_chaos` sequential executor and
oracle on the in-memory store. It includes `tests/common/mod.rs` and
`tests/all/pr_chaos.rs` with `#[path]`, so it checks the same invariants as the
Swarm sweep. It has its own workspace, so `cargo test` never builds it.

The PR sentinel uses stable Rust to type-check the shared harness with
`cargo check --manifest-path fuzz/Cargo.toml --bin decode_ops`. Commit
dependency changes to `fuzz/Cargo.lock`. A release updates only the root
lockfile, so the sentinel allows Cargo to refresh the local `inspan`
version and rejects any other lockfile change.

The `fuzz-nightly` workflow builds and runs the instrumented binary with
the pinned nightly toolchain. To run it locally, install a nightly toolchain
and cargo-fuzz.

```bash
cargo install --locked cargo-fuzz@0.13.2
cd fuzz
cargo +nightly fuzz run decode_ops -- -max_total_time=300 -max_len=768
```

The default build uses AddressSanitizer, which also instruments the bundled
SQLite and QuickJS C code on `x86_64` Linux. `-s none` runs two to three times
faster, which suits a session that hunts oracle failures and can do without the
memory checks. `FUZZ_FILE_STORE=1` switches to the file-backed store, and
`FUZZ_DUMP_OPS=1` prints each input as an `.ops` file, which turns a crasher
into a `CHAOS_OPS` replay for the shrinker.

`.github/workflows/fuzz-nightly.yml` runs the target for 30 minutes every night
on Linux, from the cached corpus plus 16 random 768-byte inputs, keeps the
corpus in the Actions cache from one run to the next, and uploads crashers, with
their `.ops` files, as the `fuzz-crashers` artifact.
`docs/research/decode-ops-fuzzing-2026-11.md` has the exec/s measurements and
the sanitizer results.

## This site

`docs/build.sh` generates the [API reference](api.md) page from `inspan types`,
then builds the site into `docs/book/` with mdBook 0.5.4. CI builds it on every
pull request, checks its links with lychee, and deploys it to GitHub Pages from
`main`. The pages are Markdown under `docs/src/`, and `docs/src/SUMMARY.md`
lists them in order.
