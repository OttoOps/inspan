# Getting started

## Requirements

- Linux with systemd user services, macOS, or Windows (x86_64; Arm64 runs it
  under emulation). Windows release binaries are paused until we have a
  code-signing certificate, so v0.6.0 is the last release with a Windows archive.
- A running T3 Code server and its `t3` CLI.
- `curl` and `tar` for `deploy/install.sh`; Windows PowerShell 5.1 or newer for
  `deploy/install.ps1`.
- Claude Code, Codex or T3 Code Antigravity profiles, if you want the installer to
  register the MCP server for you.
- `gh`, signed in, if you want the installer to check build provenance.
- Rust 1.95 or newer and Node 24, only to build from source. `oxc` is pinned
  to `=0.146.0` because later releases need a newer compiler. The source build
  runs `npm ci` and `npm run build` in `web/` to embed the board.

## Install

The installers fetch the latest release from
[Releases](https://github.com/OttoOps/inspan/releases), check the archive
against the release's `SHA256SUMS`, and, when `gh` is signed in, check its
build provenance with `gh attestation verify`. Then they install the binary and
a per-user service, start it, and register the MCP server with Claude Code,
Codex and any T3 Antigravity profiles.
Last, they ask `Use the Inspan workflow? [Y/n]`, and on yes run
`inspan skills install`, described [below](#install-the-skills-with-inspan).
Nothing needs administrator rights. Release builds came in with
[#2](https://github.com/OttoOps/inspan/issues/2).

### Linux and macOS

```bash
curl -fsSLO https://raw.githubusercontent.com/OttoOps/inspan/main/deploy/install.sh
bash install.sh                     # latest release
bash install.sh --version v0.4.0    # a given release
```

On Linux the installer picks the static musl build, which runs on any distro.
`--target x86_64-unknown-linux-gnu` (or `aarch64-unknown-linux-gnu`) picks the
glibc build, which needs glibc 2.39 or newer. On a Mac it picks the Apple
silicon build, under Rosetta too. Releases have no Intel Mac build, so on an
Intel Mac clone the repository and run `bash deploy/install.sh --from-source`.

Releases sign the macOS binaries with a Developer ID and notarize them with
Apple, so Gatekeeper lets them run when a browser download quarantines the
archive. A bare binary can't carry a stapled ticket, so Gatekeeper fetches the
notarization ticket online the first time it checks one.
To check a binary yourself:

```bash
codesign --verify --strict --verbose=2 ~/.local/bin/inspan
spctl --assess --type open --context context:primary-signature --verbose=2 ~/.local/bin/inspan
```

The second command should print `source=Notarized Developer ID`.

On macOS, install from a GUI login: launchd loads the agent into your login
session. Over SSH alone, use `--files-only` and run the `launchctl bootstrap`
command it prints once you log in.

When no `v*` release is published yet, the default install stops and says so.
Build from a clone instead:

```bash
git clone https://github.com/OttoOps/inspan && cd inspan
deploy/install.sh --from-source
```

### Windows

Windows release binaries are paused until we have a code-signing certificate,
and CI no longer builds or tests on Windows
([#123](https://github.com/OttoOps/inspan/issues/123)). v0.6.0 is the
last release with a Windows archive, so install that version by name. Once a
newer release is out, a plain `install.ps1` or `inspan update` finds no Windows
archive to fetch.

In PowerShell:

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/OttoOps/inspan/main/deploy/install.ps1 -OutFile install.ps1 -UseBasicParsing
powershell -ExecutionPolicy Bypass -File install.ps1 -Version v0.6.0   # the last Windows release
```

The Windows installer does not add `inspan` to `PATH`, so run it by its full
path: `& "$env:LOCALAPPDATA\Programs\inspan\inspan.exe" status`. Windows has
no source install; it needs a published release.

### Other ways in

- `install.sh --archive inspan-<version>-<target>.tar.gz --sums SHA256SUMS`
  (`install.ps1 -Archive inspan-<version>-x86_64-pc-windows-msvc.zip -Sums SHA256SUMS`)
  installs an archive you already downloaded. It checks the checksum, not the
  provenance; run `gh attestation verify <archive> -R OttoOps/inspan` for
  that.
- `deploy/install.sh --from-source`, from a clone, builds with
  `cargo build --profile dist --locked --bin inspan` instead (Linux and macOS).
- `--files-only` (`-FilesOnly`) installs or removes the files without touching
  systemd, launchd or Task Scheduler, and prints the command that starts the
  service.
- `--workflow` and `--no-workflow` (`-Workflow`, `-NoWorkflow`) answer the
  workflow question for an unattended run. With no terminal to ask on, the
  answer is yes. When Inspan installed the skills before, the installer brings
  them to the new release without asking. When `npx skills` or a copy by hand
  installed them, it asks whether to replace them, yes by default, and on yes
  runs `inspan skills install --take-over`.

### What it installs

| OS | Binary | Service | Logs |
|---|---|---|---|
| Linux | `~/.local/bin/inspan` | systemd user unit `inspan` (`deploy/inspan.service`) | `journalctl --user -u inspan` |
| macOS | `~/.local/bin/inspan` | launchd agent `com.ottoops.inspan` in `~/Library/LaunchAgents/` | `~/Library/Logs/inspan/inspan.log` |
| Windows | `%LOCALAPPDATA%\Programs\inspan\inspan.exe` | scheduled task `inspan`, at logon | `%LOCALAPPDATA%\inspan\logs\inspan.log` |

Each runs `inspan serve` on `127.0.0.1:47731` and restarts it when it fails. The
systemd unit also sets `LimitNOFILE=1048576`, `MemoryHigh=1G` and
`MemoryMax=1536M`. The Windows task runs as you, not elevated, starts at logon
and then every five minutes, and does nothing while Inspan is still running, so a
dead server comes back within five minutes. To stop it for good, run
`Disable-ScheduledTask inspan` and then `Stop-ScheduledTask inspan`.
When `~/.local/bin` is not on your `PATH`, the Linux and macOS installer says
so.

To update, run the installer again, or run `inspan update`. Either one also
brings the skills Inspan installed to the new release. To uninstall, run
`bash install.sh --uninstall` or `install.ps1 -Uninstall`. It stops and removes
the service and the binary, and keeps the store and the skills.

Uninstalling also removes Claude Code's user-scope `inspan` MCP entry, even one
you added yourself before installing, and removes the `inspan` entry from each
T3 Antigravity profile's `mcp_config.json` while keeping other servers intact.

## Register the MCP server

### Claude Code

The installers run this for you. When `claude` is not on `PATH`, they print it
for you to run. When Claude Code already has a server named `inspan`, they leave
that entry alone.

```bash
claude mcp add --transport http --scope user inspan http://127.0.0.1:47731/mcp \
  --header 'X-T3-Thread: ${T3CODE_THREAD_ID}' --header 'X-T3-Config-Dir: ${CLAUDE_CONFIG_DIR:-}'
```

In PowerShell, run it on one line:

```powershell
claude mcp add --transport http --scope user inspan http://127.0.0.1:47731/mcp --header 'X-T3-Thread: ${T3CODE_THREAD_ID}' --header 'X-T3-Config-Dir: ${CLAUDE_CONFIG_DIR:-}'
```

Keep the headers in single quotes in either shell. Claude Code expands them
when it connects, so each T3 thread reaches the service as itself. The thread
header is how `mem`, `vars` and `wf` know which thread is calling. The config
folder header tells the service which Claude config folder the session runs
from (empty means `~/.claude`), so [slots](#slots) resolve to the skills that
session has installed and enabled. `inspan skills update` re-registers an
existing entry that lacks it (setup step `mcp:config-dir-header`); new sessions
send it.

### Codex

The installer and `inspan update` register `inspan stdio` in the existing
`$CODEX_HOME` directory (default `~/.codex`). They create `config.toml` if
needed, including when you skip the workflow skills. If you installed Codex
later, run `inspan mcp-update` and start a new thread. Check the entry with
`codex mcp get inspan`.

Inspan converts the default local HTTP entry and legacy `t3cm` registration.
It preserves settings such as `enabled = false` and tool timeouts. Custom
endpoints, wrappers and malformed files stay untouched. Uninstall removes
the managed entry when it still points at the installed binary.

T3 Code supplies `T3CODE_THREAD_ID` to each stdio server. The managed entry
sets `INSPAN_REQUIRE_T3_THREAD=1`. If an older T3 build supplies the id only
to shells, Inspan lists no MCP tools. The skills then pipe the same function
to `inspan exec -` or `inspan search -`. Both routes use the same store.

### Antigravity

The installers also register `inspan` for every Antigravity profile T3 Code
creates under `~/.t3/userdata/providers/antigravity/<hash>/config/mcp_config.json`,
or under `$T3CODE_HOME` when that variable is set. Existing installs receive
the same entry from `inspan update` or `inspan skills update` through setup step
`mcp:antigravity`. The edit merges into existing JSON, keeps other servers and
top-level keys, merges the `eager` tool flags into an existing `inspan stdio`
entry while keeping its custom path and settings, and leaves any incompatible
`inspan` entry alone.

```json
{
  "mcpServers": {
    "inspan": {
      "command": "/path/to/inspan",
      "args": ["stdio"],
      "tools": {
        "search": { "eager": true },
        "execute": { "eager": true }
      }
    }
  }
}
```

Antigravity registers `inspan stdio` because Antigravity sends environment
variable expressions verbatim inside HTTP `headers` and stdio `env` blocks. T3
Code launches one `antigravity acp` process per thread with its own
`T3CODE_THREAD_ID`, and `inspan stdio` inherits that variable directly while
sharing `store.db` in SQLite WAL mode with `inspan serve`. Setting `eager` to
`true` on `search` and `execute` loads both tools on turn one without an extra
schema read.

Edit `<profile>/config/mcp_config.json` directly as JSON. T3 Code starts
Antigravity with `--gemini-dir <profile>` and `GEMINI_HOME=<profile>`, so
Antigravity threads ignore `~/.gemini/config/mcp_config.json`, and
`antigravity mcp add` ignores `GEMINI_HOME` and always writes to
`~/.gemini/config/mcp_config.json`.

**T3 system text-generation caveat.** When `<profile>/config/mcp_config.json`
has a non-empty `mcpServers` object, T3 Code stops using that Antigravity
profile as its system text-generation model for helper tasks such as title
generation. Antigravity agent threads continue to run as normal. Pick another
provider as T3's system model if you used Antigravity there, or remove `inspan`
from `mcpServers` when no other servers remain in that object to restore
Antigravity text generation.

Each Antigravity thread spawns its own `inspan stdio` child against the shared
`store.db`. Writes commit immediately and appear on the board on its next
refresh or watcher pass, and any stdio upstreams configured in `inspan` start
once per Antigravity thread. See
[the Antigravity research notes](https://github.com/OttoOps/inspan/blob/main/docs/research/antigravity-mcp-registration.md)
for the full multi-process details.

## Check it

```bash
inspan status
```

`inspan status` prints the running service's `/healthz`. `t3.connected` is `true`
once the service holds a T3 session, and `tools` counts the T3 tools in the
catalog. Claude Code and Antigravity load MCP servers at session start, so
threads that were already open keep their old tool list until a new session
starts.

## Update

Use [Settings → Components & updates](components.md) to choose an exact
release and a restart window. Inspan also shows the matching Sidepull
worker and can manage Drawbar with separate host approval.

```bash
inspan update          # install the latest release and restart the service on it
inspan update --check  # only say whether a newer release is out
```

`inspan update` (or `inspan upgrade`) finds the latest release, downloads this
machine's archive, and checks it against the release's `SHA256SUMS` and, with
`gh` signed in, its build provenance, as the installers do. It replaces the
binary in place and keeps the old one next to it as `inspan.old`.
With an active Local model, verifying the release tag and workflow is
required. The target Inspan prepares its matching worker first. An
unsupported model or worker stops the update before the switch.

When the service is running, `inspan update` restarts it: on Linux with
`systemctl --user restart`, on macOS with `launchctl kickstart -k`, and on
Windows with the scheduled task's `/End` and `/Run`. Under systemd, runs in
flight get up to 40 seconds to finish first: the service keeps serving the
board while they finish, refuses new tool calls with a retry message, and
reports `"draining": true` under `runs` in `/healthz`. It then gives open
connections 20 seconds to close, MCP servers what is left of those 20 seconds
but at least 5, and its remaining tasks 5 seconds more, so a stop takes about
70 seconds at most, inside systemd's stop timeout. On macOS and Windows the
restart ends runs in flight. The board reconnects by itself. The update then
waits for `/healthz` to report the new version.
If the service stops or does not report it within 45 seconds, `inspan update`
puts the old binary back, restarts the service on it, and exits non-zero. Once
the new version serves and any required Local decision succeeds, it deletes
`inspan.old`. If Local was stopped, no decision is required. Its next requested
start checks the new worker, and a failure there
[changes only Local](components.md#why-sidepull-can-be-newer-than-the-required-version).

When Inspan installed the workflow skills, `inspan update` runs the new
binary's `inspan skills update` after it installs the binary and before it
restarts the service, so the skills and their setup steps move to the new
release with the binary and the restarted service finds them current. The
restart always waits until the new skill files are in place. If the rest of
the sync, such as a stuck `claude mcp` call, runs past a minute, the restart
goes ahead and that part finishes afterwards. The update then has the service
check its skills again. When the restart fails and the update rolls back, it
brings the old service back first, then runs the old binary's
`inspan skills update`, so the skills go back with it. Files that were there
before the update stay as they were: a file you had at a path the new release
added (in any letter case), and a file you had edited, even when the new
release shipped your edit word for word. A skill the new release added is
removed, unless you edited it, along with the agent links the update made for
it. An update that finds Inspan already current still runs the sync when
the skills or a setup step have drifted, after it restarts a service that
still ran an older Inspan, and has the service check its skills again. When a
sync fails, the new binary stays and the restart still goes ahead, `inspan
update` exits non-zero, and it names the command to run once you fix the
cause. It leaves skills that `npx skills` installed alone and
prints the `inspan skills install --take-over` command that replaces them.

`inspan update` never edits the systemd unit. When a release ships a changed
unit, it saves the new one as `inspan.service` in the state directory and
prints the command that installs it. Keep local settings in a drop-in
(`systemctl --user edit inspan`) so that you can copy a new unit over
without losing them.

When the service is stopped, or with `--no-restart`, `inspan update` replaces
the binary and leaves the service alone. On macOS and Windows it prints the
command that restarts the service on the new binary and the one that goes back
to `inspan.old`. Under systemd it prints the restart command when the service is
running, and a stopped service starts on the new binary. Rerun the installer
to pick up a changed launchd agent or task. While Windows release
binaries are paused, `inspan update` on Windows fails once a release newer than
v0.6.0 is out, because that release has no Windows archive.

Only one `inspan update` runs at a time, and it installs nothing while a service
answers with a version other than the binary on disk, for example after an
update with `--no-restart` that the service has not restarted onto yet. When
the binary is already current but the service still serves an older version,
and the service starts this binary, `inspan update` restarts the service and
waits for it to report the current one. A service that starts another binary
is left alone, and the update names that binary to run `update` from.
With `--no-restart`, or with no service it can restart, it prints the restart
command and exits non-zero instead of reporting Inspan up to date.

The board can start the same update; see [The board](board.md#updates). It
runs `inspan update --progress <id>` outside the service, which records each stage
in `update-progress.json` in the state directory so the restarted service can
report how the update ended.

`--version vX.Y.Z` installs that release instead, older ones included, and
`--no-restart` replaces the binary but leaves the running service alone, and
keeps `inspan.old`. Run
it as the installed binary (`~/.local/bin/inspan`, or
`%LOCALAPPDATA%\Programs\inspan\inspan.exe`). A build from a checkout
updates with `deploy/install.sh --from-source` instead.

The service checks GitHub at startup and listens for release announcements
over one outbound HTTPS connection to the Inspan relay on AWS. When it
connects, reconnects or receives an announcement, it asks GitHub for the
latest version. The board updates in place. Opening the update panel
also requests a fresh check. See [The board](board.md#updates).

The relay sees the service's public IP address. The service sends no board
data or credentials. Set `updatePush` to `false` to skip the relay and check
GitHub periodically. It checks about every 55 minutes even when connected.
Sidepull and Drawbar have their own periodic release checks.

`inspan --version`, `inspan --help` and a bare `inspan` show a notice on
stderr when it is a terminal and a newer release is available. The CLI
checks at most once a day and shares `update-check.json` in the state
directory with the service. Set `updateCheck` to `false` or
`INSPAN_NO_UPDATE_CHECK=1` to disable both checks and the relay connection.
Setting `CI` also disables them.

To install new releases without being asked, set `autoUpdate` to `true`, or
turn on **Install new releases automatically** in the board's Runtime
settings. A board that can update itself also
[offers this once](board.md#the-one-time-offer). The service then runs the same update by itself once no tool calls
are running, and restarts. It needs an install that `inspan update` can
restart, and `gh` with support for `attestation verify --source-ref` and
`--signer-workflow`, signed in with `gh auth login` or through the
[GitHub App](github-app.md), so it can check each release's build provenance.
Without them the board only shows the offer.
Going back with `--version` keeps the release you left from installing itself
again, but a later release still installs, so turn the setting off to stay on
an old one.
See [Automatic updates](board.md#automatic-updates).

## Commands

| Command | Does |
|---|---|
| `inspan serve [--port N] [--state-dir D] [--no-watcher] [--log-file F]` | MCP Streamable HTTP at `/mcp`, `/healthz`, `/reload`, `/update/ready`, `/capabilities`, `/slots`, `/upstream/*`, the board at `/` |
| `inspan stdio [--state-dir D] [--watcher]` | MCP over stdio; the caller is `$T3CODE_THREAD_ID` |
| `inspan status` | The running service's `/healthz` |
| `inspan exec <file\|->`, `inspan search <file\|->` | Call the running service's tools, for humans and scripts |
| `inspan auth` | Acquire a fresh T3 session now; prints only its expiry |
| `inspan update [--check] [--version vX.Y.Z] [--no-restart]` | Install the latest (or a given) release in place and restart the service on it; see [Update](#update) |
| `inspan types [--from tools.json]` | Print the generated TypeScript declarations and their size |
| `inspan skills install\|update\|status` | Install the workflow skills this binary carries, bring them to its release, or check them ([below](#install-the-skills-with-inspan)) |
| `inspan upstream login\|logout <name>` | Sign in to an upstream MCP server in your browser, or delete its saved sign-in ([Browser sign-in](upstreams.md#browser-sign-in)) |
| `inspan slots [--repo D] [--json] [--no-t3] [--profile NAME] [--files P,...]` | The Inspan workflow slots as the service resolves them for this shell's agent and repository, with a [work profile](config.md#work-profiles) overlaid when `--profile` names one or `--files` matches a route ([Slots](#slots)) |
| `inspan doctor [--repo D] [--json] [--no-t3] [--resolve NAME] [--repair]` | Check the whole workflow install; exits 1 on any problem ([Slots](#slots)). `--repair` drops stuck or orphaned launches and gives back pool picks that launched nothing |
| `inspan migrate [--repo D]` | Copy legacy config files to their `inspan` paths and move legacy `board.*` ticket keys into `models.ticket` ([Move to the new files](config.md#move-to-the-new-files)) |
| `inspan github-app token\|credential\|setup` | Mint a GitHub App installation token for agents, answer git's credential helper protocol with one, or route agent sessions' `gh` and git through the App ([GitHub App for agents](github-app.md)) |
| `inspan board expose\|unexpose\|pair\|sessions\|revoke` | Serve the board over Tailscale Serve or stop serving it, pair browsers behind any HTTPS proxy, and end their sessions ([Remote access](board.md#remote-access)) |

`--port` also reads `INSPAN_PORT` (default `47731`), and `--state-dir` reads
`INSPAN_STATE_DIR`. `--log-file` appends the log to a file instead of stderr and
rolls it to `<file>.1` at start once it passes 10 MB; the macOS and Windows
services use it. `inspan exec` takes `--session`, `--timeout-ms` and `--thread`
(default `$T3CODE_THREAD_ID`), and exits non-zero when the script fails. It
also sends its own `CLAUDE_CONFIG_DIR`, `CODEX_HOME` and `GEMINI_HOME`, so
`wf.slot` resolves for the agent whose shell runs it.

```bash
echo 'async () => (await t3.thread_list({ allProjects: true, limit: 5 })).threads.map(t => t.title)' | inspan exec -
```

## Slots

The workflow roles' review, passes, credential renewal, delivery and models
are slots. The service resolves them across four layers (defaults, the user's
`workflow.json` in the [config directory](config.md#the-workflow-config) or
`$T3WF_CONFIG`, the repository's `AGENTS.md` "Agent workflow" block, and the
repository's root `.inspan.json`), along with the skills the calling agent has
installed. It reads the calling thread's T3 instance and project, and takes
the agent's config folder from what the call reports: the `X-T3-Config-Dir`
header, or `inspan exec`'s environment. It records each instance's folder, so a
call that reports none falls back to that record, then to the default folder,
and says so in its warnings. Plugins that the folder's `settings.json` (or the
project's `.claude/settings.json` and `.claude/settings.local.json`) leave out
of `enabledPlugins` do not resolve. Resolutions are stored per project and
instance and rebuilt when one of their input files changes.

- `wf.slot(name, { repo?, files?, profile? })` gives one slot for the step
  that needs it, each skill with `how` to run it or why it is skipped. For
  `delivery`, `files` filters `paths`-scoped steps against changed
  repo-relative paths and lists unmatched steps under `skipped`. For
  `review`, `passes` and `models`, a [work profile](config.md#work-profiles)
  overlays the slot: the one `profile` names, the one on the thread's link,
  or the one a route matching `files` picks. See [wf](globals.md#wf).
- `wf.skill({ name, repo? })` looks up any skill by name through the same
  search, so a worker on a harness with no Skill tool gets the `invoke` and
  `path` for a repo-local skill that no slot names. See [wf](globals.md#wf).
- `wf.renewal({ output })` matches a failed command's output against the
  `credentials` patterns. The patterns use Python's regular-expression syntax,
  lookaround and backreferences included; `inspan doctor` names one Inspan cannot
  compile.
- `inspan slots` prints the same resolution for a person. `inspan doctor` checks
  the slot config's shape, that every configured skill resolves (for this
  agent and for each recorded instance), the models and pools, Inspan's own
  config, the service and its T3 connection, the skills and setup steps,
  stale copies of the workflow skills, and leftovers of the `t3wf` script.
  `inspan doctor --resolve NAME` lists every installed skill a name matches, in
  search order.
- `inspan doctor` checks each Jira site
  [bound to an upstream](config.md#reading-through-an-mcp-upstream) against the
  running service. A disabled or unavailable upstream, one that needs a login,
  and a tool that is left out, missing or unsupported are problems. An
  upstream that hasn't connected yet is a warning.
- `inspan doctor` prints each declared [role](config.md#role-catalog) that
  falls through to its side's model, with no binding and no tier default it
  can run, as an `info:` line, never as a problem, and `--json` returns
  those lines in `info`. A [binding or tier](config.md#role-bindings-and-tiers)
  you set whose model cannot run or lacks a tag the role
  [needs](config.md#role-needs) is a problem. A role whose needs its side's
  model cannot meet is a problem when that slot is configured, and a
  warning while it is the built-in default. A work profile whose model
  cannot meet a role's needs is a problem that names the profile.
- `inspan doctor` also reads Inspan's store for launches that never joined. It
  reports a launch past its `down` minutes, and a worker launch whose parent
  link is closed or whose parent is on no Inspan link. A board launch that T3
  has not confirmed yet is left to the service, which resends it; past its
  `down` minutes it shows as a warning that you can clear with the board's
  drop route. It also reports a pool pick with no thread after 15 minutes that
  no waiting launch or board question holds.
  `inspan doctor --repair` drops each of those launches as the board's
  [drop route](board.md#http-routes) does. It gives back each such pick's
  credit, then reports what it repaired as warnings.

## The workflow skills

Agent skills drive the thread-workflow layer. This repo carries six under
`skills/`: `inspan-workflow`, `inspan-setup`, `inspan-overseer`, `inspan-ticket`,
`inspan-worker` and `review-loop`. `inspan-workflow` holds the link protocol and
routes to the other five. `review-loop` is the default reviewer in the
[`review` slot](config.md#the-workflow-config): it reviews a change with an
independent reviewer model in a loop, on the model and arguments the slot
names, else GPT-6.2 Sol at `high` effort. The installers are the only way to get them. They put them in place
when you answer yes to the workflow question, and `inspan update` keeps them
current. On a machine where Inspan is already installed, `inspan skills install`
adds them.

### Install the skills with Inspan

Each Inspan binary carries the skills from the commit it was built from, so a
release build and a `--from-source` build both have them:

```bash
inspan skills install
inspan skills status
```

`install` writes them to `~/.agents/skills`. It stamps the release into each
`SKILL.md` under `metadata.inspan-release` (`metadata.t3-codemode-release` before
the rename, which it still recognizes), and records the release,
every file and its SHA-256 in `installed.json` in the inspan config folder,
beside `workflow.json`. An install made before the rename keeps that record in
`~/.config/t3-workflow/installed.json` (under `$XDG_CONFIG_HOME` when that is
set); Inspan reads it there until the next `install` or `update` writes the new
one. `inspan skills update` brings the skills
to the binary's release. It writes the files that changed, removes files the
release dropped, and keeps any file you edited since Inspan wrote it, with a
warning; `--force` overwrites those too. `status` lists each skill as current,
out of date, edited locally or missing, names the command that fixes it, and
exits 1 unless every skill is current. Both compare a `SKILL.md` without its
release stamp, so a release that leaves a skill's text unchanged leaves it
current; `update` then only rewrites the stamp. `--json` prints either result as JSON.

Codex reads `~/.agents/skills`. Claude Code reads `~/.claude/skills`, or
`$CLAUDE_CONFIG_DIR/skills` when that is set, so when that config folder
exists, `install` and `update` also link each skill there to its folder in
`~/.agents/skills`. They never replace a folder or a link already in a skill's
place, and `status` mentions one that is in an `info:` line, and in
`claudeLinks` with `--json`, without counting it against the skills being
current. Antigravity reads `~/.gemini/config/skills`, or
`$GEMINI_HOME/config/skills` when that is set, and Inspan links the skills there
the same way when Antigravity is installed (`config`, `antigravity` or
`antigravity-cli` in that folder), reporting them in `antigravityLinks`. T3
starts each Antigravity thread with its own `GEMINI_HOME`, whose
`config/skills` links back to `~/.gemini/config/skills`, so the threads see
these links too. Where links cannot be made, as on Windows without Developer
Mode or on a filesystem that refuses symlinks, they print a command that copies
each skill folder instead: `Copy-Item -Recurse` on Windows, and elsewhere
`cp -R`, which copies links inside a skill as links, so it never copies a file
from outside the skill. The bundled skills hold no links. Where symlinks are
refused, `cp` cannot copy a link you added inside a skill and reports it, and
some `cp` versions stop there, so copy the rest of that skill by hand. A copy
does not follow later updates; remove it and run `inspan skills update` to get
the command again.

When `npx skills` (or a copy by hand) installed the skills on an older
machine, Inspan has no manifest for them. `status` reports that install, the
commit in `~/.agents/.skill-lock.json`, and how many files differ from this
release. `install` and `update` leave those skills alone until you run
`inspan skills install --take-over`, which the installers offer, yes by default.
That replaces their files with this release's and removes them from the
`npx skills` lock file, so `npx skills update` no longer overwrites them. Inspan
never writes through a skill folder that is a link, such as one into a git
clone.

`install` and `update` also apply the setup steps that need no answers,
which this release lists in `inspan-setup/steps.json`, skipping any agent
that is absent:

- `rule:filed-issues` writes the filed-issue rule to
  `rules/inspan-filed-issues.md` in `$CLAUDE_CONFIG_DIR` or `~/.claude`,
  and as a marked block in Codex's global `AGENTS.md` under `$CODEX_HOME` or
  `~/.codex`. It removes the copy an earlier release wrote to
  `rules/t3-workflow-filed-issues.md` and replaces its `t3-workflow` block in
  `AGENTS.md`.
- `mcp:config-dir-header` adds the `X-T3-Config-Dir` header to an existing
  Claude Code `inspan` entry.
- `retire:t3wf` cleans up retired `t3wf` timers, shims and
  `scripts/__pycache__`, leaving old registry data alone until `inspan doctor`
  says it is safe to delete.
- `mcp:codex` registers `inspan stdio` in Codex’s `config.toml`.
- `mcp:antigravity` adds the `inspan stdio` entry to each T3 Antigravity
  profile's `config/mcp_config.json`.
When the user's [`workflow.json`](config.md#the-workflow-config) exists, Inspan
records each step it applied there under `steps`, with its release under `writtenBy`. A step that
needs answers, such as a slot a later release added, prints as
`run inspan-setup: new slot <slot>`; ask your agent to run that skill.
`status` lists the missing steps too, and exits 1 while a step Inspan can
apply is missing.

The running service checks the same things. `/healthz`, `wf.status()` and the
board's `/api/state` (under `service`) carry a `skills` object:

| Field | Meaning |
| --- | --- |
| `release` | The release this Inspan binary carries |
| `installed` | The release `installed.json` records, or `null` when Inspan did not install the skills |
| `present` | `false` when no skills are installed at all; the board then shows nothing |
| `current` | `true` when `inspan skills status` would exit 0 |
| `fix`, `foreign` | As in `inspan skills status --json` |
| `missingSteps` | The setup steps not applied or recorded, each with its `id`, `kind`, `since`, `slot` and `fix` |
| `configState`, `problem` | Whether `config.json` is absent, legacy (no `steps`), recorded, or ignored, and why |
| `fixes` | The commands to run, in order |
| `error` | Set when the check itself failed |

The service reads the files at startup and on each watcher pass and keeps
the result, so board updates and `/healthz` cost no file reads.
`wf.status()` reads them fresh.

### Set up the workflow

After installing the skills, ask your agent once to "set up the
Inspan workflow". Setup also installs the rule that has every thread report the
issues it files to the [board](board.md#new-issues). The
[README](https://github.com/OttoOps/inspan#install-the-workflow-skills)
covers which skills need which. Without the skills,
launched threads do not know the workflow, so the board and `wf` are the part
of this project that works standalone.
