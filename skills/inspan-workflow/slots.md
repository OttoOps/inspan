# Slots

The role skills name capabilities, not skills. Each **slot** holds one, and
the `inspan` service resolves it to whatever the calling agent has installed
and enabled.

| Slot | Holds | Default |
|---|---|---|
| `review` | the independent review a worker runs before it opens a PR: a skill, or `{ skill, args }` | the bundled `review-loop` (installed under that bare name), else none |
| `passes` | cleanup and templating skills a worker runs, in order | none |
| `credentials` | renewals: a failure pattern and the skill that renews it | none |
| `delivery` | ordered delivery stages (`steps` and `closeAfter`; legacy `merge` and `tag-deploy` normalize to `steps`) | `[merge]` |
| `models` | `ticket` and `worker` thread models, set separately, each a model or an inspan pool; `reviewer`, the model the review skill runs its reviewer on | `claude-opus-5-5`, effort `high`, when T3 confirms it offers Claude; else the provider's default. `reviewer`: none, so the review skill picks its own |

A slot with no setting uses its default, so a machine with no config at all
works. A [work profile](#work-profiles) overlays `review`, `passes` and
`models` for one kind of work.

## Looking up slots in a role

Roles do not bulk-read all slots at start or on resume. Each step looks up
only the slot it needs, right before it uses it, through `execute` (or
`inspan exec -` when `mcp__inspan__execute` is not listed):

| Step | Call |
|---|---|
| ticket, choosing delivery stages and gates | `await wf.slot("delivery", { files? })` |
| ticket or overseer, launching a thread | `await wf.slot("models", { repo?, profile? })` |
| ticket, showing a profile under the split | `await wf.slot("passes", { profile })` |
| ticket, showing the split for approval | `await wf.split({ prs, settings, approval })` |
| ticket, after each worker launch | `await wf.split.launched({ plan, pr, thread, pick? })` |
| worker, before opening the PR | `await wf.slot("review", { files })` |
| worker, publishing | `await wf.slot("passes")` |
| any role, a command fails | `await wf.renewal({ output, repo? })` |

Pass `{ repo: "<workspace root>" }` when the repository differs from this
thread's project root (for example, an overseer checking another repo, or a
worker reading its worktree's `AGENTS.md` or `.inspan.json`). For
`delivery`, pass `{ files: ["path/a", ...] }` with the changed repo-relative
file paths: the service drops any step whose `paths` globs match none of
those files and lists it under `skipped` (`[{ id, reason, paths }]`). For
`review`, `passes` and `models`, `files` picks a work profile through the
routes, and `profile` names one ([Work profiles](#work-profiles)). Passing
`files` to `credentials`, or `profile` to `delivery` or `credentials`,
fails.

`wf.slot(name)` returns the slot's resolved fields, its `source` layer, a
one-line `line`, and `warnings`. Each skill object (including each `skill`
step inside `delivery.steps`) carries `status` (`"ok"`, `"ambiguous"`, or
`"missing"`), `name`, `path`, `invoke` (`"skill"` or `"inline"`), `others`
(when `"ambiguous"`), and `how`. `"ambiguous"` still returns a usable first
match; act on each skill object by its fields:

| Fields | Do |
|---|---|
| `status: "ok"` or `"ambiguous"`, `invoke: "skill"` (`how: "Skill tool"`) | invoke `name` with the Skill tool |
| `status: "ok"` or `"ambiguous"`, `invoke: "inline"` (`how: "inline: read <path> and apply it"`) | read `path` and apply it step by step, as if invoked; the Skill tool refuses it |
| `status: "missing"` | **skip** it (below) |
| `skill: null` (or `skills: []`) | the slot is off |

A `problem` field on a slot (a tag-deploy with no deploy skill, a model T3
does not offer) normally skips the slot and uses its default. For a model
with `source: "launch"`, stop before launching that role and report the
problem to the user. Never substitute a default for that choice. Any
item in `warnings` (such as an ignored config problem or a missing
`X-T3-Config-Dir` header) goes in one note to the parent (at the root, to
the user).

**Skip** means carry on without that skill, and say so once per skill per
run, in one note to the parent:
`await wf.send({ kind: "note", body: "slot <slot>: <name> skipped, <reason>" })`.
At the root, tell the user that line. A skipped slot never opens a gate,
raises a blocker, or stops the ticket; `inspan doctor` is where the user
repairs it.

**No config.** When a slot's `source` is `"default"` and `inspan` reports no
user config (for example in `wf.slots().config`), every slot runs on its
default. Tell the user once per run at the root: "No T3 workflow config yet,
so every slot uses its default. Run the `inspan-setup` skill to pick a
reviewer, passes, delivery and models." A ticket with a parent sends that
line up as a note.

### The split plan

`wf.split` resolves the slots for a whole split at once, for the approval
the user gives: each PR's worker, reviewer, review and passes through its
work profile, the delivery stages for its files, and the ticket's running
model read from T3. Each model carries what selected it (`one-off request
(this launch only)`, `profile <name> (...)`, `repo setting (...)`, `user
setting`, `default`), `fallback` when a choice could not apply and why, and
`detail` naming who picks a deferred choice and when, such as the review
skill's own default or a reviewer chain that waits for the worker's model
family. A pool stays a pool in the plan: the account is picked at launch,
never earlier. A worker with no model set is planned on the ticket's own
model, which the ticket passes at launch. `wf.openChild` with `plan` ties
each worker launch to its PR, and `wf.split.launched` then compares each
launched worker with the plan, including the pool's pick, the accounts it
skipped and their reserve, and lists each difference. The plan and its launches show on the
board and in the ticket's thread; issue and PR comments never carry them.

### A pool on a model slot

When `wf.slot("models")` returns a role whose `spec.pool` is set (and whose
`modelSelection` is `{ pool: "<name>", pick: ... }`), inspan picks the T3
provider instance for each launch from the pool `<name>` in the inspan config,
so threads spread across several accounts. The pool sets the model and
effort; in a mixed pool, each member sets its own. `inspan doctor` checks that
every configured pool exists in inspan's config.

- Just before the launch, call `await wf.pick({ pool: "<name>" })`. Pass its
  `modelSelection` to `t3_thread_launch` as it is, and compare the launched
  thread's model against it. Pick once per launch, and never reuse an
  earlier pick: each pick moves the pool's balance. Tell the parent (at the
  root, the user) the picked `instanceId` and its `reason` in the line that
  reports the launch.
- **After the launch**, report the thread it made:
  `async () => wf.picked({ pick: <the pick's pick>, thread: "<threadId>" })`.
  The report keeps the pick counted as launched in the pool's balance. When
  that thread later stops on a usage limit, the board offers to move it to
  another member of the pool. A thread launched without this report gets no
  offer, and neither does a subagent, such as a delegated reviewer.
- **The pick throws** (no member can run; the message names the pool and
  why each member is out): launch nothing. Send the message as a gate with
  the action line `reply "retry" once a member is back, or "default" to
  launch on the provider default`. On "default", launch without
  `modelSelection`.

### The review slot's model and arguments

`wf.slot("review")` also returns `args`, the review skill's own arguments
as one opaque string (`null` when unset), and `model`, the `reviewer` model
slot with its `modelSelection` (`null` when unset, so the review skill runs
its reviewer on its own default). When `model` is a pool with a member
unlike the caller, its `modelSelection` carries `avoidFamily` and
`avoidDriver`, the caller's; pass them to `wf.pick` so the reviewer runs
on another model family than the worker. When every member is like the
caller, `model.warning` says so, and a mixed pool's `modelSelection`
carries only `avoidDriver`, the caller's driver; pass it to
`wf.pick({ pool, avoidDriver })` so the reviewer at least runs on another
provider. The reviewer runs on the same provider instances as any other
thread.

`models.reviewer` can also be an ordered list of models and pools, a
fallback chain. inspan reads the calling thread's model family (`claude`,
`gpt`, `gemini` and so on) and returns the first entry that can run and is
of another family, comparing drivers where a family cannot be read. `model`
is then that entry, with `chain`, `chosen`, `skipped` (each entry passed
over, with its reason) and `reason`. A chosen pool's `modelSelection`
carries `avoidFamily` and `avoidDriver`; pass what it carries to
`wf.pick`. When every entry that can run shares the caller's family,
`model` is the first of them and `model.warning` says the review is not
independent: note it in the review report. A lone reviewer, not a list,
of the caller's family warns the same way. When none can run, `model` has
a `problem` naming each entry's. The worker turns `model` and `args` into the review
skill's arguments, `provider=<instanceId> model=<model> effort=<effort>`
then `args`, as the inspan-worker procedure's Independent review says. inspan
never reads `args`; its grammar is the review skill's.

A review of work other threads built, such as a pipeline stage reviewing
two builders on `claude` and `gpt`, measures independence against those
builders, not the caller: pass the set as
`wf.slot("review", { avoidFamilies: ["claude", "gpt"] })`, and
`avoidDrivers` for their drivers. The set replaces the caller's family and
driver, `model.caller.from` reads `the avoid set`, and a pool's
`modelSelection` carries `avoidFamilies` and `avoidDrivers` (or
`avoidFamily` and `avoidDriver` for one value): pass every one of them to
`wf.pick`. With a set, a list entry whose family and driver cannot be told
apart from it (a model, or a pool with no member known to be unlike it)
is passed over for one known to be unlike it, and taken with a warning
only when no such entry can run. A lone model or pool like that is
taken with a warning. With no reviewer model
set, `warnings` says the review skill's own default goes unchecked
against the set.

### A list on the ticket or worker model

`models.ticket` and `models.worker` take the same ordered list. inspan
returns the role as the first entry that can run (T3 offers its model and
effort, or its pool has a member `wf.pick` would take), with `chain`,
`chosen`, `skipped` and `reason`. Its `spec` and `modelSelection` are the
chosen entry's, so launch on `modelSelection` as for a single model, or
pick from its pool as [A pool on a model slot](#a-pool-on-a-model-slot)
says. When `skipped` is not empty, name the chosen entry and the `reason`
in the line that reports the launch. When none can run, `chosen` and
`modelSelection` are `null` and `problem` names each entry's reason: a
skip, as any `problem` on a model slot is.

## Work profiles

A **work profile** is a named overlay on the `models`, `review` and
`passes` slots for one kind of work, such as `security` or `docs`. One name
moves the worker model, the reviewer model, the review arguments and the
passes together, so a worker and its reviewer stay on different providers.

```json
{
  "version": 1,
  "review": {"skill": "review-loop", "args": "rounds=3"},
  "models": {"worker": {"pool": "opus"}, "reviewer": {"pool": "codex-high"}},
  "profiles": {
    "security": {
      "models": {"reviewer": {"pool": "codex-xhigh"}},
      "review": {"args": "rounds=5 focus=auth"}
    },
    "docs": {
      "models": {"worker": {"model": "claude-sonnet-5-5", "effort": "medium"}},
      "review": {"args": "rounds=2"},
      "passes": ["pr", "unslop"]
    }
  },
  "routes": [
    {"paths": ["**/auth/**"], "profile": "security"},
    {"paths": ["docs/**", "*.md"], "profile": "docs"}
  ]
}
```

- **Names** use letters, digits, `-`, `_` and `.`, start with a letter or
  digit, and are unique ignoring case.
- **An overlay** sets one or more of `models`, `review` and `passes`.
  `models` overlays per role, and `null` clears an inherited role (a
  `null` reviewer leaves the review skill's own default). `review: null`
  turns review off; a skill name switches skill and drops inherited
  `args`; `{ skill?, args? }` sets either, and `args: null` drops inherited
  `args`. `passes` replaces the list whole.
- **Routes** are an ordered list of `{ paths, profile }`, with globs as in
  `delivery` steps. The first route whose globs match one of the call's
  `files` picks its profile.
- **Layers.** `profiles` and `routes` live in the JSON files only, never in
  the `AGENTS.md` block. Profiles merge across the user `workflow.json`,
  the repo's `.inspan.json` and the user's override for the repo by name,
  ignoring case, then slot by slot. Routes from the user's override for the
  repo come first, then those from `.inspan.json`, then the user's, and a
  route can name a profile another layer defines. Put the portable intent, such
  as `review.args`, `passes` and `routes`, in `.inspan.json`, and the
  machine-specific models and pools in the user `workflow.json`.

**Which profile applies**, for `wf.slot("review" | "passes" | "models")` and
`wf.slots`, first match wins:

1. the call's `profile` argument (an unknown name throws, listing the
   profiles);
2. the profile on this thread's link, else on its parent's link, set by
   `wf.launchTicket`, `wf.dispatch`, `wf.openChild` or `wf.init` (a name
   the config no longer has warns and falls back to the base slots);
3. the first route matching the call's `files`;
4. none: the base slots.

The result's `profile` says which applied: `{ name, source }`, with
`source` one of `"argument"`, `"link"`, `"parent"` or `"route"` (adding
`matchedPaths`), or `null`. A `profile:<name>` label on a GitHub issue
carries the profile onto a flow launch, and the ticket role reads it too.
`inspan slots --profile <name>` or `--files <path,...>` prints the overlay,
and `inspan doctor` checks every profile and route, and warns when a worker
and its reviewer resolve to the same driver, or when no entry of a reviewer
list differs from the worker in model family or driver.

## Where settings live

Settings layer slot by slot, highest precedence wins:

1. The defaults above (`delivery` defaults to `[merge]`, `closeAfter: "ticket"`).
2. The user config file: `$T3WF_CONFIG`, else `workflow.json` in inspan's
   config directory (`$XDG_CONFIG_HOME/inspan/workflow.json`, by default
   `~/.config/inspan/workflow.json`, on Linux; `~/Library/Application
   Support/inspan/` on macOS; `%LOCALAPPDATA%\inspan\` on Windows).
3. The repository's `AGENTS.md` "Agent workflow" block (legacy bullets keep
   working).
4. The repository's root `.inspan.json` (same JSON schema as the user
   config, without per-machine `steps` or `writtenBy`; written with
   `inspan setup write --repo-config`).
5. A per-repository override in the user config: an entry under `repos` in
   `workflow.json`, keyed by the repository's `origin` remote: `owner/name`
   on GitHub, and the host and path on any other host (such as
   `gitlab.example.com/group/widgets`), matched ignoring case. An entry takes the slot keys `review`, `passes`,
   `credentials`, `delivery`, `models`, `profiles` and `routes`, with the
   same schema and checks as `.inspan.json`. It lets you change a slot for
   one repository without editing a file that repository commits.

```json
{
  "version": 1,
  "review": "review-loop",
  "repos": {
    "acme/widgets": {
      "review": {"skill": "sol-loop", "args": "rounds=2"},
      "models": {"worker": {"pool": "opus"}}
    }
  }
}
```

A repository with no `origin` remote, or one no entry names, gets no
override. `wf.slots` names the matched entry as `userRepo`, a value it sets
reports `source: "user repo override"`, and `inspan doctor` reports a bad
entry by its path, such as `workflow.json.repos["acme/widgets"].passes`,
and a review, pass or credential skill the entry sets that does not resolve
as, for example, `passes[0] in repos["acme/widgets"]`. `inspan setup write` merges `repos`
entry by entry; `null` for an entry, or `--unset repos.<key>`, removes it.
Like any other problem in `workflow.json`, a bad entry sets aside the whole
user config until it is fixed. `repos` in a repository's own `.inspan.json`
is a problem.

6. A per-project model override in the user config: an entry under
   `projects` in `workflow.json`, keyed by the T3 project id. It takes only
   `models.ticket` and `models.worker`, each on its own, and applies when the
   slots resolve for that project: a ticket launch into it, or `wf.slot` and
   `wf.slots` from a thread in it, with no `repo` or with `repo` naming the
   thread's own checkout. A value it sets reports
   `source: "user project override"`, and `wf.slots` names the id as
   `userProject`. A work profile still overlays it.

Older installs keep the user config at `~/.config/t3-workflow/config.json`
and a repository's settings in `.t3-workflow.json`. Each is read while its
new file does not exist; once the new file exists, the old one is ignored,
never merged. Every write goes to the new file.

`models` merges per role across layers. For `delivery`, a layer that sets
`steps` replaces the earlier `steps`; legacy `mode`/`skill` fields merge
field by field before normalizing into `steps`.

### The delivery slot

A repository with more than a plain merge defines `delivery.steps` (and
optional `closeAfter`) in `.inspan.json`:

```json
{
  "version": 1,
  "delivery": {
    "steps": [
      {"id": "merge", "kind": "builtin", "gate": "always", "scope": "pr"},
      {"id": "deploy", "skill": "deploy", "gate": "chain", "scope": "ticket", "watch": true},
      {"id": "publish", "skill": "widgets-publish", "gate": "always", "scope": "post-handoff", "paths": ["content/**"]}
    ],
    "closeAfter": "ticket"
  }
}
```

Each step carries:

- `id`: unique identifier (letters, digits, `-`, `_`, `.`).
- Runner (one of three):
  - `kind: "builtin"` for `id: "merge"` (runs `wf.merge` and GitHub
    reconcile; may appear at most once, must be first, and must have
    `scope: "pr"`).
  - `skill: "<name>"` (with `kind: "skill"` optional), resolved like any
    other slot skill; a missing skill skips that step with a note rather
    than blocking the remaining steps.
  - `kind: "manual"` with a non-empty `prompt` for human-only stages that
    have no skill.
- `gate`:
  - `"always"`: opens a gate before running (`gate: "merge"` for the
    builtin merge stage, `gate: "delivery:<id>"` for every later stage).
  - `"chain"`: requires a preceding `"always"` step and can be pre-approved
    with it; consecutive `"chain"` steps compose into one explicit reply
    option per prefix. Picking a shorter prefix opens `gate: "delivery:<id>"`
    when the next stage is reached.
  - `"never"`: runs automatically once the previous stage succeeds. On the
    builtin `merge` stage, `wf.pr` `ready` does not open a human merge card
    on the board; instead it routes the ready PR to the ticket thread, which
    runs the bundled `inspan-merger` verification skill (checking first-party
    origin, `review-loop` provenance notation, PR AI-reviewer pass and
    Critical/High finding dispositions unless credit-limited or throttled,
    and forge guards) before calling `wf.merge` or falling back to a human
    `gate: "merge"` card.
- `scope` (default `"pr"`, must be non-decreasing across `steps`):
  - `"pr"`: runs per PR before the worker hands off; a failure returns to
    that worker as a follow-up PR.
  - `"ticket"`: runs once on `main` after the last PR hands off; a failure
    launches a targeted fix worker on `main`.
  - `"post-handoff"`: runs outside the ticket; emits a final report card
    and issue note without keeping the ticket open (unless `closeAfter` is
    `"all"`).
- `paths` (optional non-empty list of repo-relative globs supporting `*`,
  `**`, `?`, `[...]` and `{a,b}`): `wf.slot("delivery", { files })` drops
  unmatched steps and reports them in `skipped`.
- `watch` (optional boolean): `true` runs the stage's pipeline wait through
  the ticket's scheduled deploy watch.
- `closeAfter`: `"pr"`, `"ticket"` (default), or `"all"`. Workers always
  hand off after the last `pr`-scoped stage; `closeAfter` sets when the
  ticket closes its GitHub issue.

Legacy configs still resolve identically without migration:
`{"mode": "merge"}` normalizes to `[merge]`, and
`{"mode": "tag-deploy", "skill": "<s>"}` (plus `AGENTS.md` `Delivery:
tag-deploy` and `Deploy skill: <s>`) normalizes to
`[merge, {id: "deploy", skill: "<s>", gate: "chain", scope: "pr", watch:
true}]` with `closeAfter: "ticket"`. Legacy-equivalent resolved outputs keep
`mode` and `skill` alongside `steps`.

The user config file:

```json
{
  "version": 1,
  "review": "cbrip:sol-loop",
  "passes": ["unslop", "pr"],
  "credentials": [{"match": "ExpiredToken|Token has expired", "skill": "aws-sso-login"}],
  "delivery": {"mode": "merge"},
  "models": {
    "ticket": {"provider": "claudeAgent", "model": "claude-opus-5-5", "effort": "high"},
    "worker": {"model": "claude-opus-5-5", "effort": "high"}
  },
  "writtenBy": "0.7.0",
  "steps": ["slot:review", "slot:passes", "slot:credentials", "slot:delivery", "slot:models", "rule:filed-issues"]
}
```

A role set to a pool holds `pool` alone, such as
`"worker": {"pool": "opus"}`. The pool's model and effort come from the inspan
config.

`"review": null` turns review off; leaving `review` out keeps the default.
`match` is a regular expression (with lookaround and backreferences, matching
Python's syntax) tried against the failing command's output by `wf.renewal`;
`inspan doctor` flags any pattern inspan cannot compile.

Setup and inspan write the last two keys themselves. `writtenBy` is the release
that last wrote the file. `steps` lists the setup steps done on this machine,
by the ids in `inspan-setup/steps.json`. That file lists each release's
steps: an `interview` step is a slot setup asks about, and an `auto` step
needs no answers, so `inspan skills install` and `update` apply it. A file with
no `steps` was written before setup recorded them, so every step marked
`legacy` counts as done.

The `AGENTS.md` block reads these bullets and ignores the rest:

```markdown
## Agent workflow

- Review: `cbrip:sol-loop` (or none)
- Passes: `unslop`, `pr` (or none)
- Credential renewal: `ExpiredToken` -> `aws-sso-login`; `HTTP 401` -> `gh-login`
- Delivery: tag-deploy
- Deploy skill: `deploy`
- Ticket model: claude-opus-5-5, high effort
- Worker model: pool `opus`
```

## Finding skills

A slot names a skill by its bare name (`sol-loop`) or its full name
(`cbrip:sol-loop`). A bare name matches in any namespace. The service reads
each agent's reported config folder (`X-T3-Config-Dir`, or `inspan exec`'s
environment) and applies its `settings.json` `enabledPlugins`, so disabled
plugins never resolve. The search order:

1. `~/.claude/skills` (or `$CLAUDE_CONFIG_DIR/skills`);
2. `~/.agents/skills`;
3. the project's `.claude/skills`;
4. `~/.codex/skills` (or `$CODEX_HOME/skills`);
5. `~/.gemini/config/skills` (or `$GEMINI_HOME/config/skills`), where
   Antigravity reads skills; the Skill tool cannot load from there, so a
   skill found only there resolves as **inline**;
6. the Claude plugin cache (enabled plugins only), then the Codex plugin
   cache, as `plugin:name`.

A full name matches only itself, so a recorded full name always wins. A skill
installed with no namespace has its bare name as its full name: `sol-loop`
picks tstack's bare `sol-loop` even when `cbrip:sol-loop` is installed too.
A bare name that matches only namespaced skills uses the first and lists the
others. A skill whose frontmatter sets `disable-model-invocation` resolves
as **inline**: read its `SKILL.md` at the returned `path` and apply it step
by step, because the Skill tool refuses it.

Antigravity has no Skill tool. For an Antigravity thread, the service
resolves every skill found on disk as **inline** (`invoke: "inline"`, with
its `path`), plugin skills included; `inspan slots --no-t3` does the same in a
shell where `ANTIGRAVITY_AGENT` is set. Only a skill the session lists that
no install folder holds keeps `invoke: "skill"`; use it the way the session
offers its skills.

## Commands

| Command | Use |
|---|---|
| `inspan slots [--repo <dir>] [--json] [--no-t3] [--profile <name>] [--files <path,...>]` | print the service's slot resolution for this shell's agent and repository, with a work profile overlaid when `--profile` names one or `--files` matches a route |
| `inspan doctor [--repo <dir>] [--json] [--no-t3]` | check the whole workflow install (user config and `.inspan.json` shape, delivery step invariants, skills, models, pools, service, T3 connection, skills drift, setup steps); exits 1 on a problem |
| `inspan setup write --repo-config [--repo <dir>]` | validate and write repo-level slot settings (such as `delivery.steps`) to `.inspan.json` |
| `inspan doctor --resolve <name>` | list every installed skill a name matches, in search order |
