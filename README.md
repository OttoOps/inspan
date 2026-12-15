<img src="docs/assets/brand/avatar.svg" alt="" width="96" align="right">

# Inspan

Inspan is a Code Mode MCP service and workflow layer for coding-agent harnesses.
It supports T3 Code. It puts T3 Code's MCP tools, and the tools of any other
MCP servers you configure (upstreams), behind two tools,
`search` and `execute`, in the style of Cloudflare's Code Mode. Instead of 74
tool schemas (about 166k chars of JSON) in every session, a client sees two
tools (about 3.3k chars for the whole `tools/list`). The model finds what it
needs with code over a catalog, then runs code against it in a sandbox.

Beyond T3 Code's tools, the sandbox carries:

- any other MCP server as an upstream, under its own namespace,
- a persistent memory store (`mem`, `vars`),
- a thread-workflow layer (`wf`): parent and child links between threads, gates,
  wakes and a watcher that nudges stalled threads,
- a local web board that acts as the root overseer for ticket threads.

Status: prototype. It builds and passes its tests on Linux and macOS, and
installs as a per-user service on Linux, macOS and Windows. Windows CI and
Windows release binaries are paused until we have a code-signing certificate,
so v0.6.0 is the last release with a Windows archive
([#123](https://github.com/OttoOps/inspan/issues/123)).

Documentation: https://ottoops.com/inspan/

![Inspan Dispatch board showing Needs you decision cards, Initiatives rollup, Issues in progress, and PRs in progress](docs/src/screenshots/01-dispatch-board.png)

<details>
<summary>More board views: Dependency graph &amp; Inspector, Flow queue &amp; Launch routing, Workspace layout</summary>

![Dependency graph with critical-path trace and Inspector drawer](docs/src/screenshots/03-dependency-dag.png)

![Flow queue, active Flow runs, and Launch routing pool shares](docs/src/screenshots/02-flow-and-routing.png)

![Workspace layout with left navigation sidebar](docs/src/screenshots/04-workspace-layout.png)

</details>

## Install the service

With T3 Code running, on Linux or macOS:

```bash
curl -fsSLO https://raw.githubusercontent.com/OttoOps/inspan/main/deploy/install.sh
bash install.sh   # latest release: binary, user service, MCP entries, workflow skills
inspan status     # t3.connected should be true
```

The installer registers `inspan` over HTTP for Claude Code and over stdio for Codex.
It also adds an `inspan stdio` entry to every T3 Code Antigravity profile's `config/mcp_config.json`. A
non-empty `mcpServers` object in that file stops T3 Code from using Antigravity
as its system text-generation model. Antigravity agent threads continue to work;
see [Antigravity registration](https://ottoops.com/inspan/getting-started.html#antigravity).

The installer asks `Use the Inspan workflow? [Y/n]`. On yes, the default, it
installs the workflow skills below. Update it in place with `inspan update`,
which brings the skills along; `inspan --version` says when a newer release is
out. On Windows, use `deploy/install.ps1 -Version v0.6.0`. Linux and macOS can
also build from a clone with `deploy/install.sh --from-source`. See
[Getting started](https://ottoops.com/inspan/getting-started.html) for
every OS, the config, and the `inspan` commands.

## Install the workflow skills

The Inspan workflow runs on five agent skills in [`skills/`](skills). They need
T3 Code, whose `t3_thread_launch` tool starts the ticket and worker threads,
and the `inspan` service, which runs the link protocol and resolves the slots.
They load in T3 Code's Claude Code, Codex and Antigravity threads.

| Skill | Say | What it does |
|---|---|---|
| `inspan-workflow` | "how does the Inspan workflow work" | The link protocol under every workflow thread, and the router to the other skills. |
| `inspan-setup` | "set up the Inspan workflow" | Picks the reviewer, passes, credential renewal, delivery and models, writes the config, and sets up remote board access. |
| `inspan-overseer` | "work 41, 42 and 43 in parallel" | One root thread over several issues, with one list of the decisions you owe. |
| `inspan-ticket` | "work on issue 42" | Splits an issue into PRs, runs one worker thread per PR, merges and deploys on your word. |
| `inspan-worker` | nothing, `inspan-ticket` launches it | Builds one PR, has it reviewed, follows it to merged, hands off. |

### 1. Get the skills

Install the [service](#install-the-service) and answer yes to the workflow
question. The Inspan installer is the only way to get the skills. On a machine
that already has Inspan, run:

```bash
inspan skills install
```

Each Inspan binary carries the skills of its own release. `inspan skills install`
writes all seven to `~/.agents/skills`, where Codex reads them, and links each
into Claude Code's `~/.claude/skills` and Antigravity's
`~/.gemini/config/skills` when those agents are installed. It also applies
the setup steps that need no answers, such as the filed-issue rule. Rerunning
the installer or running `inspan update` brings them to the next release, and
keeps any file you edited. `inspan skills status` says whether they are current.
See [Getting
started](https://ottoops.com/inspan/getting-started.html#install-the-skills-with-inspan)
for the details.

When `npx skills` or a copy by hand installed the skills before, the installer
offers to replace them, and yes is the default. It runs
`inspan skills install --take-over`, which writes this release's files and drops
the skills from the `npx skills` lock file, so `npx skills update` no longer
overwrites them. Run that command yourself if you answered no.

### 2. Run the setup skill once

Ask your agent to "set up the Inspan workflow", or run `/inspan-setup`. It
finds what you have installed, asks about one slot at a time, and writes the
config. Run it again whenever you want to change a slot. A slot that no
config sets keeps its default: review by the bundled `review-loop` skill, no
passes, delivery by merge.

### Which skills need which

Some skills call others, and a few read their neighbors' files by relative
path, so Inspan installs all seven together in one folder:

- Every skill needs `inspan-workflow`, which documents the `wf.*` link protocol
  and slot lookups, and a running `inspan` service (via `mcp__inspan__execute`
  when listed, or `inspan exec -` on older T3 builds and in shell-only agents).
- `inspan-overseer` launches `inspan-ticket` threads.
- `inspan-ticket` launches `inspan-worker` threads, reads `inspan-worker`'s
  procedure, and invokes `inspan-merger` when a repository configures the
  builtin `merge` stage with `gate: "never"`. For tag-deploy delivery it runs
  the deploy skill you name in setup.
- `inspan-merger` verifies first-party origin, `review-loop` provenance, PR
  AI-reviewer findings, and forge guards before `inspan-ticket` calls
  `wf.merge` on `gate: "never"` repositories.
- `inspan-setup` runs `inspan setup` and uses `inspan-workflow`'s docs.
- `inspan-worker` uses the skills you put in its slots: a reviewer, which is
  the bundled `review-loop` unless you pick another such as `sol-loop` from
  [t3dotgg/tstack](https://github.com/t3dotgg/tstack), passes such as `pr`
  from [mattpocock/skills](https://github.com/mattpocock/skills), and a
  credential renewal skill. Each is optional, and the worker skips a slot with
  no skill.
- `review-loop` reviews a change with an independent reviewer model in a
  loop. It takes the reviewer from the worker's arguments or the
  `review` slot, else GPT-6.2 Sol at `high` effort, and runs on its own too
  when you ask for a "review loop".

## Open the board from another device

The board at `http://127.0.0.1:47731/` answers only on the host by default.
To open it from a phone or a laptop on your tailnet, serve it with Tailscale
Serve:

```bash
sudo tailscale set --operator=$USER   # once, for Tailscale on Linux or inside WSL
inspan board expose --tailscale         # Serve on HTTPS port 47732, write board.remote
systemctl --user restart inspan  # or the restart command expose prints
inspan status                           # remote.enabled is true, remote.origin is the URL
```

Tailscale tells Inspan each caller's login, so no browser needs pairing. Only
the host's own login gets in unless you pass `--allow-user <login>`, once per
login; add `--require-pairing` to also pair each browser.
`inspan board unexpose` turns remote access back off once you restart the
service. The `inspan-setup` skill runs these steps for you, including the
operator step, when you ask your agent to open the board from another device.

Behind Caddy, nginx or Cloudflare Tunnel, set `board.remote` to
`{"mode": "pairing", "origin": "https://board.example.com"}` in the config
and restart. Then pair each browser with `inspan board pair`, which prints a
single-use link and QR code that expire in 5 minutes. `inspan board sessions`
lists the paired browsers, `inspan board revoke <id>` cuts one off, and
`inspan board revoke --all` cuts off every one. See
[Remote access](https://ottoops.com/inspan/board.html#remote-access) for
the proxy rules and examples, and
[Remote board](https://ottoops.com/inspan/config.html#remote-board) for
every `board.remote` key.

## Contributing

Every commit carries a DCO signoff (`git commit -s`), and pull requests merge
with rebase. The [contribution guide](.github/CONTRIBUTING.md) has the rest. Report
vulnerabilities privately through the [security policy](.github/SECURITY.md).
Participation follows the [Code of Conduct](.github/CODE_OF_CONDUCT.md).

## License

Apache License 2.0, see `LICENSE` and `NOTICE`.
