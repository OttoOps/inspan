# Contributing to Inspan

Bug reports, fixes, tests, documentation, ports to other platforms and new
upstream integrations are welcome. Inspan is a prototype with no tagged
release, so the `execute` globals, the `wf` API, the board routes and the
config format can still change.

Participation follows the [Code of Conduct](CODE_OF_CONDUCT.md). Report
suspected vulnerabilities through the private route in the
[security policy](SECURITY.md).

## Contributor signoff

Every human author, the maintainer included, must certify their contributions
under the [Developer Certificate of Origin 1.1](https://developercertificate.org/).
Read it before adding a `Signed-off-by` trailer to each commit you author:

```sh
git commit -s -m "fix: describe the change" --trailer "Github-Issue:#123"
```

Leave out the issue trailer when no issue applies.

**Your identity.** `-s` records your name and email from Git configuration, so
check that they identify you before committing. The signoff is a public, lasting
record, and a GitHub noreply email is acceptable when it matches your commit
identity. A DCO signoff is a rights attestation. It is separate from a
cryptographic commit signature and from GitHub's Verified badge.

**What you certify.** By signing off, you certify that you may submit the work
under the project's [Apache 2.0 license](../LICENSE). The Code of Conduct keeps its
CC BY-SA 4.0 license. Confirm any employer permission you need. Preserve
third-party licenses and attribution, and raise unclear rights with the
maintainer before you submit the material.

**AI-assisted contributions.** A human must review the result, its sources and
licenses, and their own authority to submit it, then authorize their own
signoff. A tool must not add someone else's certification without that
authorization.

**Co-authors.** Each human co-author must add their own signoff as well as any
`Co-authored-by` credit.

**Fixing a missing signoff.** If your latest commit lacks your signoff and you
can make the certification:

```sh
git commit --amend --no-edit --signoff
git push --force-with-lease
```

For several unsigned commits, use an interactive rebase to edit and sign only
the commits you can certify, then push with `--force-with-lease`. Coordinate
before rewriting a shared contribution branch. Keep the original authors and
their signoffs, and never sign for someone else. Published `main` history is
not rewritten.

**Before merge.** The DCO check must pass alongside CI. It checks that every
commit in the PR has a `Signed-off-by` matching its author's email; bot commits
are exempt. Commits made in
GitHub's web editor require a signoff too.

## How changes land

Pull requests merge with **Rebase and merge**: your commits are replayed onto
`main` one by one, with no merge commit, and history stays linear. So each
commit in your branch should stand on its own:
- a Conventional Commit subject,
- a signoff,
- a build that passes.

Squash fixup commits yourself before review ends.

## Releases

You do not bump the version or push tags. On every push to `main`,
[release-plz](https://release-plz.dev) opens or updates a
`chore: release vX.Y.Z` pull request that bumps `Cargo.toml` and adds the
release to `CHANGELOG.md`, from the Conventional Commit subjects since the
last tag. While the version is `0.x`, `feat` or a breaking change (`!` or a
`BREAKING CHANGE:` footer) bumps the minor version and anything else the
patch. From `1.0`, a breaking change bumps the major version. Merging
that pull request tags the release, and the tag starts the release
workflow, which signs, tests and publishes it (ADR 0017). `main` builds the
archives while the release pull request is open; the tag builds them itself
when they aren't there
([ADR 0100](../docs/adr/0100-build-a-release-on-main-before-its-tag.md)).

## What this project will and will not take

Inspan stays a local, single-user service in front of its harness, T3 Code. Changes that
expose it beyond loopback by default, weaken the sandbox limits, or let
`execute` code reach the filesystem, the network or the T3 token directly will
be closed.

Keep these out of code, fixtures, docs and issue text:
- secrets, tokens and pairing codes,
- machine-specific absolute paths,
- email addresses,
- personal data,
- private repository names.

Test fixtures use made-up names such as `acme/widgets`.

## Find or propose work

Search [existing issues](https://github.com/OttoOps/inspan/issues)
before opening one. Describe the problem you want to solve and how someone can
reproduce it. Discuss the approach in an issue before implementing a
substantial feature or a change to:
- the `execute` globals,
- the `wf` protocol,
- the board API,
- the config format.

Small fixes and documentation changes can go straight to a pull request.

Look for work in issues labeled
[good first issue](https://github.com/OttoOps/inspan/labels/good%20first%20issue)
or [help wanted](https://github.com/OttoOps/inspan/labels/help%20wanted).
Comment on an issue you plan to take so others can coordinate with you. New bug
reports and feature requests start with `needs-triage`, and maintainers handle
the triage labels.

## Development setup

**Requirements.** Use Linux, macOS or Windows, Git, and Rust 1.95 or newer. CI
runs the checks on Linux and macOS. Windows CI is paused until we have a
code-signing certificate
([#123](https://github.com/OttoOps/inspan/issues/123)), so run the checks
yourself when you change Windows code. To change the installers or
workflows, also install [ShellCheck](https://www.shellcheck.net/) and
[actionlint](https://github.com/rhysd/actionlint); `deploy/install.ps1` must
run on Windows PowerShell 5.1.

**Get the code.** Fork the repository, clone your fork, and create a branch:

```sh
git clone https://github.com/YOUR_USERNAME/inspan.git
cd inspan
git remote add upstream https://github.com/OttoOps/inspan.git
git switch -c fix/describe-the-change
```

**What needs T3.** The test suite runs against an in-process fake T3 and fake
MCP servers, so you do not need T3 Code to work on most of the project. Only a
live run of the service (`deploy/install.sh` or `cargo run -- serve`) needs a
running T3 Code server.

**Installer changes.** The release workflow's `install` job installs this run's
own archives on Linux and macOS, starts the service, checks
`inspan status`, and uninstalls. It runs on pull requests that touch what is
built into the binary, which is `src/`, `skills/`, `web/`, `build.rs` and the
Cargo files, and on pull requests that touch `deploy/`, the workflow or its fake
release host. Most pull requests build only the x86-64 musl archive; see
[ADR 0099](../docs/adr/0099-build-one-release-target-on-most-pull-requests.md)
for what adds the other targets. To try `install.sh` locally without replacing your own install,
run it in a clean environment with a scratch `HOME`, so it touches neither
your binary, your unit or agent, your running service, nor your Claude Code
config:

```sh
scratch=$(mktemp -d)
archive=~/Downloads/inspan-<version>-x86_64-unknown-linux-musl.tar.gz  # the archive you downloaded
env -i HOME="$scratch" PATH=/usr/bin:/bin bash deploy/install.sh --files-only \
  --archive "$archive" --sums "$(dirname "$archive")/SHA256SUMS"
```

`install.ps1` installs under `LOCALAPPDATA` and registers through `claude`, so
on Windows try it in a throwaway VM or user account rather than your own.

## Make and check your change

Keep a pull request focused on one change and match the surrounding style. For
a behavior change, add a regression test that exercises what a caller can
observe: an `execute` or `search` result, a board route, or a message a thread
receives. The files in `tests/` show the pattern.

Run the checks CI runs, from the repository root:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
python3 -m unittest discover -s tests/skills -v
python3 -m unittest discover -s tests/ci -v
shellcheck deploy/*.sh              # when you change an installer
actionlint                          # when you change a workflow
```

`cargo fmt` applies the formatting rather than just reporting it.

**Board API types.** The TypeScript types in `web/src/api/generated/` are
generated from the Rust structs behind the board's HTTP API with
[ts-rs](https://github.com/Aleph-Alpha/ts-rs), a test-only dependency (ADR
0030). `cargo test` fails when they no longer match the Rust types. After
changing a board API payload, regenerate them and commit the result:

```sh
INSPAN_WRITE_BINDINGS=1 cargo test --lib bindings
```

**The web board (`web/`).** The board at `/` is a Vite, TypeScript and
React app in `web/` (ADR 0030). `build.rs` embeds `web/dist/` into the binary,
so build the app before you build inspan, with Node 24 from `web/.nvmrc`:

```sh
npm --prefix web ci && npm --prefix web run build && cargo build --release
```

Without `web/dist/`, a debug `cargo build` and `cargo test` still pass, print
a `web/dist is missing` warning, and `/` answers 503 with a page that says how
to build it. A release-profile build (`--release`, `--profile dist`, or
`cargo install`) runs that npm build itself when `web/dist/` is missing, and
fails if it cannot, so a release binary always carries the board; set
`INSPAN_REQUIRE_WEB=0` to build one without it. CI builds `web/dist/` once and
shares it with every Rust job and release build, and sets
`INSPAN_REQUIRE_WEB=1` so a build without it fails. Set that variable yourself
to make a local build refuse to skip the app.

To work on the app, run a local inspan with the app built in, or use your
installed service, then start the Vite dev server. The dev server reads the
CSRF token from that inspan's board, which a build without `web/dist/` does
not serve, so build the app once before `cargo run -- serve`:

```sh
npm --prefix web ci && npm --prefix web run build
cargo run -- serve                             # in its own terminal
cd web
npm run dev                                    # http://localhost:5173/
INSPAN_URL=http://127.0.0.1:47800 npm run dev  # an inspan serving on --port 47800
```

The dev server proxies `/api` to the inspan at `INSPAN_URL`, which defaults
to `http://127.0.0.1:47731`, and fills the page's CSRF token from it, so live
data and card answers work while Vite reloads your edits. It refuses `/api`
requests from any other origin, and it does not proxy WebSockets. Check the
app with `npm run typecheck`, `npm test` and `npm run build`, and run
`npm run e2e` after `npx playwright install chromium-headless-shell`, or on
Linux `npx playwright install --with-deps chromium-headless-shell`.

The `changes` job runs the Python suites on every change. They check the
docs and changelog too. The Rust tests exercise `deploy/install.sh` and
compile the routing example in `docs/evals/t3-routing/variants/W.json`,
so changing either file selects the native checks.

CI builds `web/dist/` in the bundle job. Playwright serves that artifact
with `E2E_PREBUILT=1`, so the suite tests the same bundle the binary embeds.
The web job runs type checking, `npm run e2e:check-shards` and Vitest in
parallel with the bundle job. On pull requests limited to known native
inputs, CI still builds the bundle and runs the Rust checks, including
the API fixtures and bindings. A board input change runs the full suite.
If a browser test starts reading a file outside `web/`, check its treatment
in `.github/scripts/ci_scope.py` and add a case to `tests/ci/test_ci_scope.py`.
See [ADR 0092](../docs/adr/0092-check-the-board-when-its-inputs-change.md).

The board's text uses the system fonts, and their widths differ between
machines: CI's Ubuntu runner draws them in DejaVu Sans and DejaVu Sans Mono,
which are wider than most desktop fonts. A test that depends on whether text
fits a width calls `pinFonts(page)` from `web/e2e/board.ts`. It sets the
fonts to Arial and Courier New, or on Linux to Liberation Sans and
Liberation Mono, which have the same widths, so the test measures the same
widths on every machine. On Linux, `--with-deps` installs the Liberation
fonts.

For documentation-only changes, check the examples and links, and say that no
code tests were needed.

## Submit a pull request

1. Use a short, imperative Conventional Commit subject of 50 characters or
   less, such as `fix: reject an empty upstream name`. When a commit addresses
   an issue, add its trailer with
   `git commit -s --trailer "Github-Issue:#123"`.
2. Push your branch to your fork and open a PR against
   `OttoOps/inspan`'s `main` branch. Draft PRs are useful for work that
   needs early feedback.
3. Explain the change, link the issue, and list the checks you ran. Use
   `Closes #123` only when the PR fully addresses that issue.
4. Keep your branch current with `main` and respond to review comments. Before
   merge, the DCO check and CI must pass and review conversations must be
   resolved.

Discuss the code and its behavior respectfully. Be specific when reporting a
problem or suggesting a change, and allow time for maintainer review.

## AI review

Merging into `main` needs the `ai-review` status to pass. The gate reads
the current head commit on each run. A request for changes or a failed
review from any supported reviewer takes precedence over every pass.
Otherwise one pass from CodeRabbit, HeyDeer, Codex or Copilot is enough.
A push leaves the new head pending unless it already has a verdict.
Approvals of older commits and dismissed approvals do not count.

The repository variable `AI_REVIEWER` lists the reviewers to wait for in
order, for example `heydeer,coderabbit`. It defaults to `coderabbit`. The
list controls retry hints and which reviewers must be throttled for the
fallback. If it names only HeyDeer and HeyDeer runs out of credits, a
CodeRabbit approval of the same head still passes.

If every listed reviewer reports a credit or rate limit and there is no
verdict, the gate accepts a line in the pull request description of the form
`Reviewed with review-loop: <N> rounds with ...` (positive N, outside fenced
code blocks). This requires a same-repository branch and an author who is
either `ottoops-agents[bot]` or a human with write, maintain or admin access.
Otherwise the status stays pending. Forks never qualify. The `ai-review relay`
workflow handles pull request and review events from forks.

Release pull requests from `ottoops-release-bot[bot]` and pull requests opened
by `dependabot[bot]` pass automatically.
A human with write, maintain or admin permission can override the gate by
adding the `ai-review-skip` label or commenting `/ai-review skip`. The label
applies while present and the gate verifies who last added it. The command
applies to that run and must come from the comment author. The gate ignores
actions through GitHub Apps, bots and people without write access.

- `heydeer`: [HeyDeer](https://heydeer.ai/) reviews pull requests that are
  ready for review, and again after each push, up to five automatic reviews per
  pull request; `@heydeer review` reviews the latest commit and
  `@heydeer full review` the whole pull request. It skips pull requests from
  forks unless a maintainer asks it to review. It posts findings as a review
  with inline comments and reports on its `HeyDeer Review` check run. A
  successful check passes. A failed check blocks merge. A skipped or
  cancelled review supplies no verdict. It reads `AGENTS.md`
  and `CLAUDE.md` from the pull request and `REVIEW.md` from `main`; its other
  settings are in the HeyDeer app.
- `coderabbit`: [CodeRabbit](https://www.coderabbit.ai/) reviews pull requests
  that are ready for review, and again after each push until it has reviewed
  two commits, when it pauses; `@coderabbitai review` reviews the latest
  commit. CodeRabbit must approve the head commit for its review to count
  as a pass. A green `CodeRabbit` check alone is insufficient. Only
  Major and Critical findings block: it requests changes for those and
  approves once its threads are resolved. Minor and Trivial findings are
  advisory. To have it review again from scratch, a member of the OttoOps
  organization comments `@coderabbitai full review`. Its settings are in
  `.coderabbit.yaml`.
- `codex`: [Codex code review](https://learn.chatgpt.com/docs/third-party/github)
  comments with P0 and P1 findings and keeps a summary comment that records
  which commit it reviewed. A completed summary for the head
  commit passes. A failed review blocks merge. Comment `@codex review` to ask again.
- `copilot`: [GitHub Copilot code review](https://docs.github.com/en/copilot/using-github-copilot/code-review/using-copilot-code-review)
  posts its review as `copilot-pull-request-reviewer[bot]`. A completed comment
  review counts even when it discusses rate limits. A notice that Copilot
  could not review supplies no verdict and leaves an earlier pass or rejection
  on that head in place. Dismissal clears the earlier verdict. An explicit
  quota or rate limit can count toward fallback. Temporary errors and file
  count limits cannot.

Configure automatic reviews separately in `.coderabbit.yaml` or the review
provider's settings. Resolve every inline review conversation before merge.

The gate runs a pinned copy of `.github/scripts/ai_review.py`. When changing
the script, set `SCRIPT_BLOB` in `.github/workflows/ai-review-gate.yml` to
the output of `git hash-object .github/scripts/ai_review.py`. CI checks
that the workflow pins the tested version.

Changes to the CodeRabbit configuration, `.inspan.json`, `AGENTS.md`, and
`.github/`, which holds the CI workflows and `CODEOWNERS`, also need approval
from a code owner listed in `.github/CODEOWNERS`.

Repository admins are bypass actors on the `main` ruleset and can merge
without a passing `ai-review` status.
