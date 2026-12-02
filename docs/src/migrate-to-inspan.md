# Migrating from t3-codemode

t3-codemode is now Inspan. The binary, the service, the MCP server, the
workflow skills and the repository all take the new name. T3 Code is still a
supported harness; only this project's names change.

## Upgrade

Run the update from the old binary:

```bash
t3cm update
```

The first `update` installs the new release. If the service still runs under
its old name, run `t3cm update` once more: it stops and removes the old
service, then starts `inspan`, carrying over any drop-in such as a port
override. On Windows, run the new `install.ps1`, which replaces the old
logon task. Afterwards exactly one service runs, named `inspan`.

If `t3cm update` stops because `gh attestation verify` failed, the older
binary is checking the new release against the old repository name. Install
the release with the new installer instead:

```bash
curl -fsSLO https://raw.githubusercontent.com/OttoOps/inspan/main/deploy/install.sh
bash install.sh
```

Then run:

```bash
inspan migrate     # copies the old config files to their new paths
inspan doctor      # names anything still on an old name
```

Restart the service after `migrate` so that it reads the new config file.

## What changed

| What | Before | Now |
|---|---|---|
| Command | `t3cm` | `inspan` |
| Linux service | `t3-codemode.service` | `inspan.service` |
| macOS agent | `com.ottoops.t3-codemode` | `com.ottoops.inspan` |
| Windows task | `t3-codemode` | `inspan` |
| Windows binary | `%LOCALAPPDATA%\Programs\t3-codemode\t3cm.exe` | `%LOCALAPPDATA%\Programs\inspan\inspan.exe` |
| MCP server entry | `t3cm` | `inspan` |
| MCP tools | `mcp__t3cm__search`, `mcp__t3cm__execute` | `mcp__inspan__search`, `mcp__inspan__execute` |
| Config directory | `t3-codemode/` | `inspan/` |
| Service config | `t3-codemode/config.json` | `inspan/config.json` |
| Workflow config | `~/.config/t3-workflow/config.json` | `inspan/workflow.json` |
| Repository config | `.t3-workflow.json` | `.inspan.json` |
| Environment variables | `T3CM_PORT`, `T3CM_CONFIG`, ... | `INSPAN_PORT`, `INSPAN_CONFIG`, ... |
| Message headers | `[t3cm <kind> from=...]` | `[inspan <kind> from=...]` |
| Watcher sender | `from=t3cm` | `from=inspan` |
| Launch brief block | `## t3-codemode link`, `## t3-workflow link` | `## inspan link` |
| Skill stamp | `metadata.t3-codemode-release` | `metadata.inspan-release` |
| Filed-issue rule | `rules/t3-workflow-filed-issues.md` | `rules/inspan-filed-issues.md` |
| Board CSRF header | `X-T3CM-CSRF` | `X-Inspan-CSRF` |
| Board session cookie | `__Host-t3cm_session` | `__Host-inspan_session` |
| Repository | `OttoOps/t3-codemode` | `OttoOps/inspan` |
| Documentation | `https://ottoops.com/t3-codemode/` | `https://ottoops.com/inspan/` |

The config and state directories sit in the same places as before; see
[The config file](config.md#the-config-file) for each OS. On its first
start, `inspan serve` moves the old state directory when it can, and
[Move to the new files](config.md#move-to-the-new-files) covers what
`migrate` copies.

### Skills

| Before | Now |
|---|---|
| `t3-workflow` | `inspan-workflow` |
| `setup-t3-workflow` | `inspan-setup` |
| `t3-ticket` | `inspan-ticket` |
| `t3-worker` | `inspan-worker` |
| `t3-overseer` | `inspan-overseer` |

`inspan update` and `inspan skills install` remove the old skill
directories and the links to them.

## What you change by hand

- **Permission allowlists and hooks.** Claude Code and Codex settings that
  name `mcp__t3cm__*` no longer match the renamed tools. `inspan doctor`
  names each entry and the change to make.
- **Your own scripts.** Change `t3cm` to `inspan` and each `T3CM_` variable to
  its `INSPAN_` name.
- **Bookmarks.** The board's title is now Inspan, and the documentation and
  repository links move as the table shows.

## What keeps working for one release

These old forms still work in this release and go away in a later one:

- the `t3cm` command, which prints a deprecation notice and runs `inspan`;
- `T3CM_` environment variables, used when the `INSPAN_` one is not set;
- messages with a `[t3cm` header or `from=t3cm`, and launch briefs with a
  `## t3-codemode link` or `## t3-workflow link` block, so threads launched
  before the upgrade keep their wakes and gates;
- skills stamped `t3-codemode-release`, which `update` recognizes;
- the `t3cm` field in `inspan setup detect` output;
- a board session paired before the upgrade. Reload any board tab left open
  across the upgrade: the restarted service issues a new CSRF token, so the
  old page cannot save changes until it reloads, and its pairing still holds.
