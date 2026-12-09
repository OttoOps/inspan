---
status: "superseded by ADR 0053"
date: 2026-12-09
---

# Refuse a Claude Code reviewer that loads project settings or can run a hook

## Context and problem statement

A review thread runs with no GitHub credentials. inspan gives its T3
provider instance an environment that blanks the token variables and points
`gh` and git at empty config (ADR 0047, ADR 0048), and refuses an instance
whose environment, Codex policy, or shell startup files would undo that.

Claude Code has two more ways to undo it, which the screen did not read
(issue #846):

- Each settings file Claude Code loads can carry an `env` block, which it
  applies to its own process over the environment T3 starts it with. A
  `GH_TOKEN` or `GH_CONFIG_DIR` there reaches every command the reviewer
  runs.
- A hook runs any command. A `SessionStart` hook can write the file Claude
  Code sources before each command, and a `PreToolUse` hook can rewrite a
  command. Hooks come from settings files, from plugins, and from the
  frontmatter of skills and agents.

Claude Code loads managed settings, server-managed settings
(`remote-settings.json` in its home), the user's `settings.json`, and the
project's `.claude/settings.json` and `.claude/settings.local.json`. T3
starts Claude Code with all of these. The project files come from the
review checkout, which is the branch under review, and inspan screens an
instance when the review slot is looked up, before that checkout exists.

## Decision drivers

- A reviewer instance that leaves a way to the user's login is never chosen.
- A refusal names what to change.
- inspan does not run the user's hooks to find out what they do.

## Considered options

- Hooks: run each hook in a sandboxed probe and read the environment it
  leaves, as ADR 0048 does for shell startup files.
- Hooks: refuse an instance where any hook can run.
- Project settings: read the checkout's settings when the review starts.
- Project settings: require the instance to load none, with
  `--setting-sources user` in its launch arguments.

## Decision outcome

Chosen options: refuse any hook, and require `--setting-sources user`.

A hook's effect depends on its input, the event, the time and the files it
reads, so running it once proves nothing about the next run, and running
the user's hooks from the screen has side effects of its own. A startup
file is different: it runs the same way for every command, so ADR 0048 can
probe it.

The review checkout does not exist when the slot is looked up, and a
check when the review starts would need a hook in T3's launch, which
inspan does not own. `--setting-sources user` keeps every project file out
of the session, so there is nothing left to read.

For a `claudeAgent` instance, inspan resolves the Claude home as T3 does
(its home path, else its `CLAUDE_CONFIG_DIR`, else the T3 server's, else
`.claude` under the home folder) and reads `managed-settings.json` and
`managed-settings.d/*.json` in Claude Code's managed folder, and
`remote-settings.json` and `settings.json` in the home. It refuses the
instance when:

- a file's `env` sets a reviewer variable or `CLAUDE_CODE_PLUGIN_DIRS`;
- a file defines a hook or enables a plugin. `disableAllHooks` does not
  count, since Claude Code applies it after merging layers inspan cannot
  all see, such as server-managed settings fetched at startup;
- a managed file names a `policyHelper`;
- a skill, agent or command file in the home, or under `.claude` in the
  managed folder, declares `hooks` in its YAML frontmatter, or has
  frontmatter that does not parse or a top-level `<<` merge key;
- a file cannot be read, is not a regular file, or is not a JSON object;
- the `CLAUDE_CODE_PLUGIN_DIRS` the instance gets, its own or else the T3
  server's, is not empty, or comes from a server environment inspan
  cannot read;
- the launch arguments, read as T3 parses them, do not set
  `--setting-sources user`, or pass a flag outside a short allowlist. A
  list of refused flags would miss the next one Claude Code adds, such as
  `--plugin-url`, `--agents` and `--managed-settings` today;
- a macOS configuration profile or Windows registry key holds Claude
  Code's managed settings, or, on WSL, a Windows managed settings file or
  registry key Claude Code can inherit.

`reviewer-env -- claude` passes `--setting-sources user` ahead of the
command's own arguments, refuses a command whose arguments name
`--setting-sources` with another value or any flag that loads settings,
plugins or agents, and runs the same check on the files.

### Consequences

- Good: a Claude Code reviewer whose settings `env` sets `GH_TOKEN` is
  refused, and so is one with a `SessionStart` hook that could write it
  back.
- Good: a pull request that adds `.claude/settings.json` cannot change its
  reviewer's environment.
- Bad: a Claude Code reviewer needs a Claude home of its own, with no
  hooks or plugins and its own sign-in, since most users' `~/.claude` has
  both.
- Bad: every enabled plugin refuses the instance, including one with no
  hooks, since inspan does not read the plugin's files.
- Bad: the reviewer skips the checkout's `CLAUDE.md` and project skills.
- Bad: what Claude Code fetches or syncs when it starts is out of reach:
  server-managed settings newer than the cached `remote-settings.json`,
  and plugins and skills synced from a claude.ai account. So are skills in
  a directory T3 adds with `--add-dir`, and the settings T3 passes Claude
  Code itself.
- Bad: the screen reads the Claude home and the skill folders in the
  process that judges the reviewer. A folder on a mount that stops
  answering holds that check until the read returns, as the Codex config
  reads already do; a stop request takes effect between entries only.
