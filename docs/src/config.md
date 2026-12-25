# Configuration

## The config file

The config is optional JSON at `config.json` in the config directory.
`INSPAN_CONFIG` points at a different file. Whatever it holds is deep-merged over
the built-in defaults, so a file only needs the keys you change:

| OS | Config and state directory |
|---|---|
| Linux | `$XDG_CONFIG_HOME/inspan/` (default `~/.config/inspan/`) for config, `$XDG_STATE_HOME/inspan/` (default `~/.local/state/inspan/`) for state |
| macOS | `~/Library/Application Support/inspan/` for both |
| Windows | `%LOCALAPPDATA%\inspan\` for both |

Earlier releases used a `t3-codemode` directory in the same places. When
`inspan/config.json` does not exist, Inspan reads and edits
`t3-codemode/config.json` instead. When both exist, `inspan/config.json` wins,
and Inspan ignores the other file; it never merges the two. On its first start,
`inspan serve` moves the `t3-codemode` state directory to `inspan` when the
`inspan` one is empty or absent, and neither the config file it reads nor a
`${file:}` reference in it points inside the `t3-codemode` directory. While `inspan` holds no `store.db` and
`t3-codemode` does, the service keeps using the old store ([ADR 0024](https://github.com/OttoOps/inspan/blob/main/docs/adr/0024-service-and-workflow-config-files.md)).

The service reads the file at start, and again when
[`inspan config`](#change-the-config) or the board's
[Settings](board.md#settings) saves a change. It does not watch the file, so
restart it after you edit the file another way or change a
[restart-only key](#restart-only-keys):

| OS | Restart |
|---|---|
| Linux | `systemctl --user restart inspan` |
| macOS | `launchctl kickstart -k gui/$(id -u)/com.ottoops.inspan` |
| Windows | `Stop-ScheduledTask inspan; Start-ScheduledTask inspan` |

```json
{
  "deny": ["t3_project_delete", "t3_environment_unlink", "t3_thread_interrupt"],
  "defaultTimeoutMs": 120000,
  "board": { "settleAfterHours": 48 }
}
```

A deep merge replaces arrays whole, so this `deny` replaces the default list,
and it has to repeat the two default entries to keep them.

## The workflow config

The workflow slots (review, passes, credentials, delivery and models), and
the [work profiles](#work-profiles) that overlay them, live in two other
files, checked by the same rules:

- `workflow.json` in the same config directory, for the user. `$T3WF_CONFIG`
  points at a different file. `inspan setup write` and the board's
  [Workflow and model pickers](board.md#settings) write it.
- `.inspan.json` at a repository's root, for that repository.
  `inspan setup write --repo-config` writes it.

A slot set in `.inspan.json` beats the same slot in `workflow.json`, and
the repository's `AGENTS.md` "Agent workflow" block sits between the two.
To change a slot for one repository on your machine only, without editing
a file that repository commits, add an entry under `repos` in
`workflow.json`. Its key names the repository's `origin` remote, `owner/name`
on GitHub and `host/path` on any other host, matched ignoring case, and it
takes the slot keys
`review`, `passes`, `credentials`, `delivery`, `models`, `profiles` and
`routes`, and the [role bindings](#role-bindings-and-tiers) under `roles`.
Such an entry beats every other layer for that repository:

```json
{
  "version": 1,
  "review": "review-loop",
  "repos": {
    "acme/widgets": { "review": { "skill": "sol-loop", "args": "rounds=2" } }
  }
}
```

`inspan slots` marks each value it sets `[user repo override]`, and
`inspan doctor` checks each entry and reports problems by path, such as
`workflow.json.repos["acme/widgets"].passes`. The board's Settings >
Workflow adds, edits and removes the `review`, `passes`, `credentials`,
`delivery`, `models.reviewer` and `review.args` keys of an entry under each
section's [Per-repo overrides](board.md#settings). [ADR 0054](https://github.com/OttoOps/inspan/blob/main/docs/adr/0054-keep-per-repository-overrides-in-the-user-config.md)
records the design.

### Per-project model overrides

To pick the ticket or worker model for one T3 project, add an entry under
`projects` in `workflow.json`. Its key is the project's T3 id, matched
exactly, so the entry stays with that project when it has no `origin`
remote or shares one with another project. An entry takes only `models`,
with its `ticket` and `worker` roles:

```json
{
  "version": 1,
  "repos": {
    "acme/widgets": { "models": { "ticket": { "model": "claude-opus-5-5" } } }
  },
  "projects": {
    "<project id>": { "models": { "worker": { "pool": "opus" } } }
  }
}
```

Each role resolves on its own. For `models.ticket` and `models.worker`,
precedence runs, highest first:

1. A choice for one launch only: `wf.launchTicket`'s `model` or `effort`,
   or a model or pool picked for that ticket on the board
   (`source: "launch"`).
2. A [work profile](#work-profiles) that sets the role, when one applies.
3. The project's entry under `projects`.
4. The repository's entry under `repos`.
5. The repository's `.inspan.json`, then its `AGENTS.md` block.
6. Your `workflow.json` defaults.
7. The built-in default.

When a Ticket or Worker choice in `repos` or `projects` names both a
`provider` and a `model`, it uses only the effort in that choice. This keeps
an instance that offers no effort options from inheriting another instance's
effort for the same model.

A role the project's entry leaves out takes its value from the layers below
it, so removing `worker` from the entry above brings back whatever the
repository or your defaults set. A value the entry sets reports
`source: "user project override"`, and `wf.slots` names the entry's id as
`userProject`. The entry applies to ticket launches into the project and to
`wf.slot` and `wf.slots` called with no `repo` from a thread in it, which is
how a ticket picks its workers' model; those calls need the project's
workspace root, as every slot lookup without `repo` does. A call that names `repo` takes the
entry too when that repository is the calling thread's own checkout, such as
`inspan slots --thread <id>` run in it; for any other repository it sees only
the `repos` entry. If that checkout's directory is replaced while the call
reads it, the call fails; call it again. A ticket launched into a project with no workspace root
still takes the project's entry over your defaults. `inspan doctor` checks each
entry's shape by path, such as `workflow.json.projects["<project id>"].models.worker`;
`projects` in a repository's own `.inspan.json` is a problem. `inspan setup
write` merges `projects` entry by entry; `null` for an entry, or
`--unset projects.<project id>`, removes it. The board's
`/api/models/repos/<role>` and `/api/models/projects/<role>` routes save or
clear one role in a `repos` or `projects` entry, as the
[Settings API](board.md#settings-api) describes.
[ADR 0071](https://github.com/OttoOps/inspan/blob/main/docs/adr/0071-keep-per-project-model-overrides-in-the-user-config.md)
records the design.

Earlier releases read `~/.config/t3-workflow/config.json` (under
`$XDG_CONFIG_HOME` when that is set) and `.t3-workflow.json`. Each new file
takes over from its old one the same way `config.json` does: while the new
file does not exist, Inspan reads the old one; once it does, Inspan ignores the old
one and never merges the two. A link that points at nothing counts as no file.
Every write goes to the new file, starting from what Inspan read, so the first
save on an older install copies its settings into the new file and leaves the
old one as it was.

The service reads the workflow config on every slot lookup, so a change
applies at once. `POST /reload` accepts the path of `workflow.json` as well as
`config.json`; for the workflow config, it only refreshes the board.

### Move to the new files

`inspan migrate` copies each old file to its new path:

| Old file | New file |
|---|---|
| `t3-codemode/config.json` | `inspan/config.json` |
| `~/.config/t3-workflow/config.json` | `inspan/workflow.json` |
| `.t3-workflow.json` | `.inspan.json` in the same repository |

It moves a repository's file when you pass `--repo <path>` or run it inside
the repository. It copies a file only when the new one does not exist, so it
never overwrites a new file, and the copy keeps the old file's permissions.
Every old file stays as it was. An old file that fails the checks Inspan
applies when it reads the file is not copied, because the broken copy would
take over from it; fix it and run `migrate` again. `migrate` leaves
`installed.json` alone: the next `inspan skills install` or `update` writes it
to the inspan config folder.

`migrate` also moves the legacy `board.instanceId`, `board.ticketModel`,
`board.ticketEffort` and `board.pool` keys out of `config.json` into
`models.ticket` in `workflow.json`, so no key belongs to both files. When
`workflow.json` already sets `models.ticket`, that setting wins, and `migrate`
removes the board keys without moving them. With `INSPAN_CONFIG` set, it copies no
service config and moves the keys out of that file, unless the file is in the
`t3-codemode` directory.

It prints what it did with each file. A second run changes nothing. Restart
the service afterwards so that it reads `inspan/config.json`.

`inspan doctor` names each old file that has not moved, with the `migrate`
command that moves it. It warns when an old file sits beside its new file:
Inspan ignores the old file, so edits to it no longer apply.

On macOS and Windows, where config and state share one directory, `migrate`
moves only the config. Once `inspan` holds the copied config files, `serve`
no longer moves the `t3-codemode` state directory, so the service keeps its
store there.

### Work profiles

A work profile is a named overlay on the `review`, `passes` and `models`
slots for one kind of work, so one name moves the worker model, the
reviewer model, the review skill's arguments and the passes together. Three
keys carry it, beside the base slots:

- `review` takes `null` (off), a skill name, or `{ "skill", "args"? }`,
  where `args` is a non-empty string the worker passes to the review skill.
  Inspan never parses it.
- `models.reviewer` is the model the review skill runs its reviewer on,
  with the same shape as `ticket` and `worker`: `model` with optional
  `effort` and `provider`, or `pool` alone. It also takes an ordered list
  of those as a fallback chain. For the calling worker, the review slot
  takes the first entry T3 can run whose model family (`claude`, `gpt`,
  `gemini` and so on, read from the model id) differs from the worker's.
  Where a family cannot be read, it compares drivers instead. When every
  entry that can run shares the worker's family, it takes the first of
  them and warns. A lone reviewer, not a list, of the worker's family is
  still taken, with a warning, and a lone pool passes `avoidFamily` and
  `avoidDriver` to `wf.pick` like a pool in a list. A pool entry with no member that can run is
  skipped, and a chosen pool passes `avoidFamily` and `avoidDriver` to
  `wf.pick`, so a mixed pool skips members like the worker. A review of
  work other threads built, on several families, passes the set to
  `wf.slot("review", { avoidFamilies, avoidDrivers })` in place of the
  caller's own family and driver; a chosen pool then passes the set on as
  `avoidFamilies` and `avoidDrivers`. Unset or `null`, it resolves to
  `null`, and the review skill picks its own reviewer.
- `models.ticket` and `models.worker`, in the base slots or a profile's
  overlay, take the same ordered list. With no family to compare, the slot
  takes the first entry that can run: T3 offers its model and effort, or
  its pool has a member `wf.pick` would take. A model entry is skipped
  when T3 can't be reached to confirm it. The slot returns `chain`,
  `chosen`, `skipped` and `reason` as the reviewer does, with `spec` and
  `modelSelection` from the chosen entry, so a launch reads it as it would
  a single model or pool. Board ticket launches and `wf.launchTicket`
  resolve the list again at launch, with stricter rules. An entry that
  names a `provider` runs only on that exact instance. When the launch
  sets an `effort`, a mixed pool is passed over, and any other pool with a
  different effort is checked as its model at the launch's effort. When no entry can run, they
  launch nothing and name each entry's reason.
- `profiles` maps a name to an overlay that sets one or more of `models`,
  `review` and `passes`. Names use letters, digits, `-`, `_` and `.`,
  start with a letter or digit, and are unique ignoring case. In an overlay, a `null` model role clears the
  inherited one; `review: null` turns review off; a skill name switches
  skill and drops inherited `args`; `{ "skill"?, "args"? }` sets either,
  and `"args": null` drops inherited `args`. `passes` replaces the list.
- `routes` is an ordered list of `{ "paths": [<globs>], "profile": <name> }`,
  with globs as in delivery steps (`*`, `**`, `?`, `[...]`, `{a,b}`).

```json
{
  "version": 1,
  "review": { "skill": "review-loop", "args": "rounds=3" },
  "models": {
    "worker": { "pool": "opus" },
    "reviewer": [{ "model": "gemini-4-neon", "effort": "high" }, { "pool": "codex-high" }]
  },
  "profiles": {
    "security": {
      "models": { "reviewer": { "pool": "codex-xhigh" } },
      "review": { "args": "rounds=5 focus=auth" }
    },
    "docs": {
      "models": { "worker": { "model": "claude-sonnet-5-5", "effort": "medium" } },
      "passes": ["pr"]
    }
  },
  "routes": [{ "paths": ["**/auth/**"], "profile": "security" }]
}
```

These keys live only in `workflow.json` and `.inspan.json` (or its legacy
`.t3-workflow.json`); the `AGENTS.md` block has no bullets for them.
Profiles merge across the files by name, ignoring case, and slot by
slot within a profile: `models` per role, `review` per field, `passes`
whole. Routes from the user's `repos` entry for the repository come first,
then those from `.inspan.json`, then the user's, and the first match wins.
A route may name a profile only another layer defines; one
that names no profile is reported as a problem and ignored on its own. Keep
the portable intent, `review.args`, `passes` and `routes`, in the
repository's `.inspan.json`, and the machine-specific models and pools in
your `workflow.json`.

`wf.slot` and `wf.slots` pick the profile per call: the `profile`
argument, else the profile on the caller's link or its parent's, else the
first route matching the call's `files`, else the base slots
([wf](globals.md#wf)). `wf.launchTicket`, `wf.dispatch` and the flow store
a profile on a ticket's link, and a GitHub issue's `profile:<name>` label
gives a flow launch its profile. `inspan slots --profile <name>` or
`--files <path,...>` prints the overlay. `inspan doctor` checks each
profile's schema, skills, models, efforts and pools, each route's globs and
target, and warns when a worker and its reviewer resolve to the same
driver, in the base slots or in a profile that sets either. For a list on
any role it checks every entry and names a bad one by its index, as
`models.worker[1]`, and for a reviewer list it warns when no entry differs
from the worker in model family or driver. `inspan slots` prints each list,
the entry chosen, and why each earlier entry was skipped. `inspan setup
write` merges `profiles` by name, where `null` deletes one, and `--unset`
takes `models.reviewer`, `profiles.<name>`, `profiles` and `routes`.
[ADR 0027](https://github.com/OttoOps/inspan/blob/main/docs/adr/0027-first-class-workflow-profiles.md)
records the design.

### Role catalog

A repository whose pipeline runs more roles than `ticket`, `worker` and
`reviewer` declares them under `roles` in its `.inspan.json`. The catalog
says what each role is for, never which model runs it, so it carries no
model ids or skill names:

```json
{
  "version": 1,
  "roles": {
    "design": { "description": "Senior authoring and design", "side": "worker", "tier": "senior", "needs": ["vision"] },
    "build-grade": { "description": "Per-scene grade", "side": "reviewer", "tier": "mid", "needs": ["vision"] },
    "image-gen": { "description": "Cover and thumbnail art", "side": "worker", "needs": ["imagegen"] },
    "blind-judge": { "description": "3-seat blind panel", "side": "reviewer", "seats": 3, "minFamilies": 2, "needs": ["vision"] }
  }
}
```

- `description`, a non-empty string of at most 200 characters, and
  `side`, `worker` or `reviewer`, are required.
- `tier` names a model tier, such as `senior`.
- `needs` lists up to 16 capability tags, such as `vision`, each once.
- `seats` is how many models fill the role, from 1 to 64 and 1 by
  default, and `minFamilies` how many model families they must span, 1 by
  default and at most `seats`.
- Role names, tiers and tags use letters, digits, `-`, `_` and `.`, start
  with a letter or digit, and have at most 64 characters. Role names are
  unique ignoring case, and `ticket`, `worker` and `reviewer` are reserved
  for `models`.
- A catalog has at most 64 roles, which bounds the size of the list that
  `wf.slots` returns.

The catalog belongs only in `.inspan.json`, or its legacy
`.t3-workflow.json`. A top-level `roles` key in `workflow.json` is refused:
your bindings go under `repos`, as the next section shows. A role with no
binding and no tier default resolves through the model slot of its side,
`models.worker` or `models.reviewer`, as `wf.slot("models")` resolves it
for the same call and [work profile](#work-profiles). An unset
`models.reviewer` leaves such a reviewer-side role with no model, as it
leaves the review skill to pick its own.
`wf.slot("role", { role })` returns the resolution with the declared
fields, as [wf](globals.md#wf) describes, and `inspan slots` and `wf.slots` list every
role. `inspan doctor` checks the catalog with the rest of `.inspan.json`,
so one bad entry sets the file aside, as any other problem there does. It
reports each role that falls through to its side as `info`, never as a
problem, so a repository with roles passes on a machine with nothing
configured.
[ADR 0063](https://github.com/OttoOps/inspan/blob/main/docs/adr/0063-declare-repository-roles-in-the-repo-config.md)
records the design.

#### Role needs

A role's `needs` filter what it resolves to, by the
[capability tags](#capability-tags) of each model and pool member:

- A list slot, such as `models.worker` set to a list, skips each entry
  whose model lacks a needed tag, with the reason `lacks <tag>`, and
  resolves the role to the first entry left that can run. The side's own
  slot, `wf.slot("models")`, is not filtered.
- A pool entry meets the needs when at least one of its members that can
  run now has every needed tag, so a list moves past a pool whose only
  such member is disabled or limited. The role's `modelSelection` then
  carries `needs`, and the `wf.pick` call it names skips the members that
  lack one. A [move](#moving-a-limited-thread) off a limited member never
  lands on a member that lacks a tag the old member had when it was
  picked, even after a config reload changes or removes that member.
- A single model that lacks a tag, a list or pool with no entry or member
  that has them, and an unset `models.reviewer` behind a reviewer-side role
  with needs all resolve the role with a `problem` and a `needsProblem`
  that name what is missing, and `modelSelection` is `null`. A role never
  falls through to a model that lacks what it needs.

`inspan doctor` reports such a role as a problem when its side's slot is
configured, and as a warning when it is the built-in default, so a
repository with roles still passes on a machine with nothing configured.
It also checks each [work profile](#work-profiles) that sets the side's
model, and reports a role no entry of that profile can serve as a problem
that names the profile. Each role in `wf.slots()` lists these as
`profileProblems`, worked out with the inspan service's own config, so doctor
and the service agree.
[ADR 0064](https://github.com/OttoOps/inspan/blob/main/docs/adr/0064-match-role-needs-by-capability-tags.md)
records the design.

### Role bindings and tiers

A catalog names a role's `tier`. You choose the model behind each tier,
and behind any role, in `workflow.json`, so a model upgrade is a one-line
change on your machine and none in the repository:

```json
{
  "version": 1,
  "tiers": {
    "senior": { "pool": "claude" },
    "mid": { "model": "claude-sonnet-5-5" },
    "fast": [{ "model": "claude-haiku-5-5" }, { "pool": "codex" }]
  },
  "repos": {
    "acme/widgets": {
      "roles": {
        "image-gen": { "provider": "codex", "model": "gpt-6.2-sol" },
        "build-grade": { "tier": "senior" }
      }
    }
  }
}
```

- `tiers` sits at the top level of `workflow.json` only. It maps a tier
  name to a model, a pool or a fallback list, in the shapes `models.worker`
  takes. Tier names follow the catalog's rules for names and are matched
  ignoring case. `.inspan.json` refuses `tiers`, because a tier names a
  model.
- `repos["owner/name"].roles` binds a role from that repository's catalog
  to a model, a pool, a fallback list, or `{ "tier": "<name>" }` alone. A
  tier binding must name one of your `tiers` or a built-in tier. A binding
  for a role the catalog does not declare is a `warn:` line in
  `inspan doctor` and `inspan slots`, and is otherwise ignored.

Inspan resolves a role in this order, and the first step that has an
answer wins:

1. Your binding in `repos["owner/name"].roles`. A model, pool or list
   gives `source` `role binding` and `via` `roles.<role>`. A tier binding
   resolves through step 2 or 3 for that tier and keeps the binding in
   `binding`.
2. The role's declared `tier` through your `tiers`: `source` `user tier`,
   `via` `tiers.<tier>`.
3. The built-in tier defaults that ship with Inspan and change with its
   releases: `source` `built-in tier`, `via` `tiers.<tier>`. They are
   `senior`, `claude-opus-5-5` at `high` effort; `mid`,
   `claude-sonnet-5-5`; and `fast`, `claude-haiku-5-5`, each on the
   `claudeAgent` provider kind.
4. The side's model slot, as above, with `via` `models.<side>`.

When T3 does not offer a built-in default's model, or that model lacks a
tag the role [needs](#role-needs), a role that reached it through its
declared tier falls through to its side, and its `info` line says why. A
model you chose, through a binding or your `tiers`, is never skipped: when
it cannot run or lacks a needed tag, its `problem` says why, and
`inspan doctor` reports it as a problem. A role's needs filter a bound list
or pool the same way they filter a side's list. Bindings and tiers apply whatever the work
profile, which changes only the side fallback.
[ADR 0065](https://github.com/OttoOps/inspan/blob/main/docs/adr/0065-bind-roles-and-tiers-in-the-user-config.md)
records the design.

## Change the config

On a local board, [Settings](board.md#settings) edits every key with the same
checks and reload as the commands below, apart from the few files it leaves to
`inspan config edit`. It uses the
[settings API](board.md#settings-api), which takes whole values in place of
paths, so it always saves a list whole.

`inspan config` reads and changes the config file. Before it writes, it checks
the whole result as config load does, so a rejected change prints the field
that failed and leaves the file as it was. After `set`, `unset` or a saved
`edit`, it asks the running service to reload the file and prints the keys
that still need a restart.

| Command | Does |
|---|---|
| `inspan config get [<path>]` | Prints the value in effect as JSON, defaults included. Without a path, it prints the whole config. |
| `inspan config set <path> <value>` | Changes one key. The value is parsed as JSON, and a value that is not JSON is taken as a string. |
| `inspan config unset <path>` | Removes one key from the file so that its default applies, or removes one item from a list. |
| `inspan config edit` | Opens a copy of the file in `$VISUAL` or `$EDITOR` and replaces the file once the copy is valid. |
| `inspan config validate` | Checks the file and exits 1 when it is invalid. |

```sh
inspan config get board.feed
inspan config set board.feed 80
inspan config set deny '["t3_project_delete", "t3_environment_unlink", "t3_thread_interrupt"]'
inspan config set pools.opus '{"driver": "claudeAgent", "model": "claude-opus-5-5", "members": [{"instanceId": "claude-a"}]}'
inspan config set pools.opus.members.0.weight 3
inspan config set 'pools."gpt-6.1".effort' high
inspan config unset board.feed
```

A path joins key names with dots and names a list item by its index from 0,
and setting the index one past the end appends an item. A name that holds a dot goes in
double quotes, with single quotes around the whole path so that the shell
passes them through. To save a string that also reads as JSON, such as `5` or
`true`, quote it twice, as in `'"5"'`.

Each `set` has to leave a valid config, so keys that depend on each other need
an order or one value that holds them all. A new pool is set whole, and
`board.remote.origin` is set before `board.remote.mode`. An edit inside a list
that the key inherits, such as `deny.2` from the defaults or a child role's
`wake.0` from `wake`, copies that list into the file first. A copied list no
longer follows the one it came from.

`get` needs a valid file, and `set` and `unset` write only when their one
change leaves the file valid. Use `edit` to repair a file with several errors
or broken JSON.

When a change adds or alters a pool, Inspan asks the running service whether
each member of that pool is a T3 provider instance and has the pool's
`driver`. A change that repairs another key does not ask about a pool it
leaves alone. When Inspan cannot read a pool's earlier entry, it counts that
pool as changed, so an `edit` that repairs broken JSON asks about every pool.
`validate` asks about every pool. If the service or T3 does not answer, or you
pass `--no-t3`, Inspan warns that it did not check the members and goes on,
since each pick checks them again. `--port` names the service's port when it
is not the default.

### Reload

A reload applies the whole file, so it also picks up what you edited by hand
since the service last read it. The service checks the file first and keeps
the config it was running when the file is invalid. A `set` that changes
nothing still reloads.

The reload goes to the service on `--port` or `INSPAN_PORT`, and that service
reloads only when it reads the file you changed. If it reads another file,
Inspan names that file. If no service answers, or the service is older than this
Inspan, Inspan says that it did not reload and prints the restart command. Inspan
saves the file in each case. When the service rejects the saved file, Inspan
prints its error and exits 1.

Work already under way can finish with the value it started with. An open
link keeps its `link` numbers, a run keeps its CPU and time limits, and an
open ask keeps its poll interval. An `inspan stdio` process reads the file only
at start.

### Restart-only keys

| Key | Why it needs a restart |
|---|---|
| `maxConcurrentRuns` | It sets the service's run slots and memory bound at start. |
| `upstreams` | Every key under it, `allow` and `deny` included, belongs to connections and a catalog built at start. |
| `board.remote` | It sets who can reach the board from another device. To revoke a login, change it and restart. |
| `harness` | It picks the agent harness, which owns the connection the service opens at start. |

Every other key takes effect on reload. The service keeps the starting value
of these four until it restarts, and each reload names the ones whose saved
value differs from that.
[ADR 0009](https://github.com/OttoOps/inspan/blob/main/docs/adr/0009-reload-config-in-place.md)
records why, and
[ADR 0023](https://github.com/OttoOps/inspan/blob/main/docs/adr/0023-harness-interface.md)
adds `harness`.

### How Inspan writes the file

A write replaces the file in one step. It keeps the file's permissions, a
symlink to it, and the formatting of the values it does not change. Inspan
refuses to write when the file changed after it read it, and you run the
command again. `inspan config`, the board, `inspan board expose` and
`inspan board unexpose` take turns through a lock file beside the config,
`.config.json.inspan-lock` for the default name. Your editor does not take that
lock, so its save during a write can still be lost.

When the copy from `edit` is invalid and Inspan runs in a terminal, it offers to
open the copy again. If Inspan does not save a copy that you changed, it keeps
that copy and prints its path.

## Keys

### Sandbox and runs

| Key | Default | Does |
|---|---|---|
| `deny` | `["t3_project_delete", "t3_environment_unlink"]` | T3 tools scripts may not call. The host refuses them; see [Security model](security.md). |
| `cpuBudgetMs` | `2000` | JavaScript CPU time per run. Time spent awaiting host calls does not count. |
| `defaultTimeoutMs` | `60000` | Wall-clock limit when a call gives no `timeout_ms` |
| `maxTimeoutMs` | `600000` | The largest `timeout_ms` a call may ask for, at least 100 |
| `maxConcurrentRuns` | `16` | `execute` and `search` runs allowed at once |
| `runQueueMs` | `10000` | How long a run waits for a free slot before it fails with a retryable busy error |

Each run can use up to 64 MB, so the default `maxConcurrentRuns` bounds sandbox
memory at 1 GB, which equals the Linux unit's `MemoryHigh` before the rest of
the service is counted. On Linux, raise it only with `MemoryHigh` and
`MemoryMax`. The launchd agent and the Windows task set no memory limit.

### Workflow layer

| Key | Default | Does |
|---|---|---|
| `watcherIntervalSecs` | `60` | How often the watcher runs a pass |
| `maxHoldMinutes` | `30` | How long a wake to a busy thread waits in the outbox |
| `link` | `{"down": 45, "miss": 2, "stall": 240}` | Default link policy: idle minutes before a nudge, unanswered nudges before an escalation, busy minutes with nothing sent before the parent hears of it |
| `wake` | `["event", "gate", "blocker", "handoff", "closed", "report", "escalate", "reply"]` | Message kinds that wake the receiver. Other kinds are stored as notes. |
| `bodyCap`, `replyCap` | `1500`, `1500` | Characters of a wake or reply body sent inline; the rest stays behind its handle |
| `digestLines` | `6` | Note and "handled for you" lines in the digest that rides on the next wake |
| `roles` | see below | Per-role overrides for each child role |
| `maxTicketsTotal` | `8` | The most tickets that can be open on the board at once, at least 1. See [the ticket cap](#the-ticket-cap). |
| `maxActiveWork` | unset | The most execution slots the flow fills at once, from 1 to `maxTicketsTotal`. Unset, it equals `maxTicketsTotal`. See [execution slots](#execution-slots). |

The built-in `roles` give an overseer's `ticket` children `down` 75, `stall`
480, `bodyCap` 600, and a `wake` list without `event` and `reply`, so a
ticket's routine events reach an overseer as notes. `ticket` has `worker`
children with the default policy, and `worker` has none.

A child policy also takes `relay`, `true` by default. With it on, a child's
`blocker`, and each `gate` it opens other than `merge` and `delivery:<id>`,
skip its parent when that parent's own link goes to the board: the message
becomes a board card tagged with the child, and the card's answer goes
straight back to the child when it is one of the card's buttons or `hold`.
Any other answer goes to the parent, and so does any answer that starts with
`merge`. Neither step
wakes the parent, which reads each one as a "handled for you" line in the
digest of its next wake. A parent under an overseer thread keeps the usual
path whatever `relay` says, so the switch matters on `ticket` -> `worker` for
board tickets. Set `"relay": false` on a child policy to send those messages
through the parent again. See
[ADR 0013](https://github.com/OttoOps/inspan/blob/main/docs/adr/0013-relay-worker-gates-past-the-ticket.md).
The same switch covers a worker's [`wf.pr`](globals.md#wfpr) events: with
`relay` on, the service checks an opened PR, records a new head and opens
the merge card for a board ticket, and with it off each event wakes the
ticket.

### The ticket cap

`maxTicketsTotal` is the fail-safe on how much work runs at once. Every open
board ticket counts against it, and so does a launch still waiting to join,
whether the Launch form, a new-issue launch, `wf.launchTicket`, `wf.dispatch`
or the flow queue started it. An epic's watcher is the exception and holds no
slot: the ticket waiting on its epic's run card, or an open ticket on the
epic or a nested epic of an active or paused
[flow run](globals.md#flow-runs). It counts again once the run is done or
cancelled. A launch at the cap is refused: it launches
nothing, returns an error that names the cap, and leaves an error card on the
board. The flow queue holds instead, and picks again when a ticket closes.
Nothing raises the cap at run time; change it in the config, from the
board's [Settings](board.md#settings) under **Flow queue**, or from the
`inspan-setup` flow step. `flow.maxTickets` must not be above it: a
config that sets it higher fails validation, and Settings refuses to save it.
The board header shows the count against the cap, such as
"4 running · flow 6 · cap 8".

### Execution slots

`maxActiveWork` is the second budget, on how much of the open work runs at
once. It is unset by default, which makes it equal to `maxTicketsTotal`, so a
config without it behaves as before. Set it from 1 to `maxTicketsTotal`.
`flow.maxTickets` must not be above it either.

Each open board ticket takes execution slots by what it is doing:

| Ticket | Execution slots |
|---|---|
| An epic's watcher, as the ticket cap counts it | 0 |
| Paused ([`wf.pause`](globals.md#wf) or the board's Pause) | 0 |
| [Idle](#idle-tickets) for `flow.idleReleaseMinutes` | 0 |
| Any other, with no open worker | 1 |
| Any other, with open workers | one per open worker that is not paused, at least 1 |

A launch still waiting to join takes 1, and so does a worker that a ticket
opened and that has not joined yet. A ticket handing its work to its first
worker keeps the same 1 slot. A ticket that waits on an approval or a review
follows the same idle rule as any other.

The flow queue and [flow runs](globals.md#flow-runs) launch only while both
budgets have room: a free execution slot under `maxActiveWork` and a free
ticket slot under `maxTicketsTotal`. At either cap the flow holds, and it
picks again when a ticket or worker closes, a ticket is paused, or one has
been idle long enough. A launch
by hand, from the Launch form, `wf.launchTicket` or `wf.dispatch`, checks
`maxTicketsTotal` alone. The execution cap is soft for a ticket's own
workers: `wf.openChild` never refuses a second or later worker, so a ticket
can fan out past it, and the flow waits until the count drops again. A flow
run's `slots` must not be above `maxActiveWork`.

Set `maxActiveWork` below `maxTicketsTotal` to let tickets sit open, paused
or waiting on a person, without holding back the flow. With
`maxActiveWork: 2` and `maxTicketsTotal: 4`, two working tickets fill the
execution slots and the flow waits; pausing one of them frees a pick, while a
ticket running two workers fills both slots on its own. See
[ADR 0028](https://github.com/OttoOps/inspan/blob/main/docs/adr/0028-execution-slots-beside-the-ticket-cap.md).

### Idle tickets

A ticket is idle when nothing has run in it, or in any open worker under it,
for `flow.idleReleaseMinutes`. That is two hours unless you set it, with or
without a `flow` block. An idle ticket takes no [flow slot](#flow-slots) and
no execution slot, even while it waits on you, so the flow can start something
else. It takes both back when it or one of its workers runs again, which can
put the board over `flow.maxTickets` or `maxActiveWork`. Inspan stops nothing
when that happens, and the flow waits until the count drops.

A ticket keeps its slots while any of these holds for it or an open worker
under it:

- It is running, has a background task, or waits on another thread. Its idle
  time starts again when that ends.
- It opened a worker that has not joined yet.
- Inspan has not read its thread since the service started, or the last read
  failed.
- The last read is more than three watcher passes (`watcherIntervalSecs`) old.

An idle ticket is still open. It counts against `maxTicketsTotal`, its issue
stays out of the queue, and it still takes one of its
[flow run](globals.md#flow-runs)'s own slots. Set `idleReleaseMinutes` to `0`
to keep slots until a ticket is paused or closes. See
[ADR 0108](https://github.com/OttoOps/inspan/blob/main/docs/adr/0108-release-slots-of-idle-tickets.md).

### Board

All under `board`:

| Key | Default | Does |
|---|---|---|
| `ticketModel`, `ticketEffort` | `claude-opus-5-5`, `high` | Legacy fallback for ticket launches when `models.ticket` is unset in repo and user workflow configs. Move these into `models.ticket`; `inspan doctor` warns when they are set. |
| `askInstanceId` | unset | Provider instance for the ask box when `askPool` is unset. When unset, defaults to an enabled `claudeAgent` instance for the default ask model. |
| `askModel`, `askEffort` | `claude-haiku-5-5`, unset | Model and effort for the ask box's scratch threads when `askPool` is unset. |
| `askPool` | unset | Pool from `pools` for the ask box. Takes precedence over `askInstanceId`, `askModel` and `askEffort`, running the picked member's model. See [Pools](#pools). |
| `instanceId` | `claudeAgent` | Legacy fallback T3 provider instance for ticket launches when `models.ticket` is unset. No longer applies to the ask box; use `models.ticket` for tickets and `board.askInstanceId` for the ask box. `inspan doctor` warns when it is set. |
| `pool` | unset | Legacy fallback pool from `pools` for ticket launches when `models.ticket` is unset. No longer applies to the ask box; use `models.ticket` for tickets and `board.askPool` for the ask box. `inspan doctor` warns when it is set. See [Pools](#pools). |
| `runtimeMode` | `full-access` | Runtime mode for launches. The service has no thread to inherit a mode from. |
| `askPollSecs` | `4` | How often an open ask is checked for its answer |
| `askTimeoutMinutes` | `15` | How long an ask may run |
| `feed` | `50` | Activity feed entries kept on the page |
| `settleAfterHours` | `24` | Hours a done ticket or closed ask stays in the main lists; `0` turns auto-settle off |
| `undoSecs` | `3` | Seconds a reply or dismiss on a card waits, with an Undo button, before it is sent. From 1 to 60. |
| `reconcileActiveMinutes` | `2` | Minutes between pull request checks, on GitHub and on the GitLab hosts in `forges`, while any tracked pull request is queued or waiting to be queued. From 1 to `reconcileIdleMinutes`. |
| `reconcileIdleMinutes` | `10` | Minutes between pull request checks otherwise; `0` turns the check off, page loads included. See [The board](board.md#github-reconcile). |
| `openLinks` | `desktop` | `desktop`: thread links open in the running T3 Code desktop app, or in a new tab when it is not running. This works on Windows, WSL, Linux and macOS. On Linux and macOS the link also opens in a tab when nothing handles `t3code://` links, or when the launcher refuses the link or takes longer than 2.5 seconds. Once the launcher accepts the link, the app's own handling of it is not checked. `tab`: always a new tab. |
| `layout` | `dispatch` | The board layout a browser opens in while its own Layout, under This browser in Settings, is Board default: `dispatch` or `workspace`. A browser's own pick of Dispatch or Workspace wins until it is set back to Board default. An open page takes a change when it next loads. See [This browser](board.md#this-browser). |
| `remote` | `null` | Opt-in HTTPS remote board access behind a reverse proxy. `null` or `{"mode": "off"}` keeps the board loopback-only. See [Remote board](#remote-board). |

#### Remote board

`board.remote` is off by default (`null`). To serve the board over Tailscale
Serve, run `inspan board expose --tailscale` (which sets `tailscale serve` on
HTTPS port `47732` and writes `board.remote` for you) and restart the service,
or edit `config.json` directly:

```json
{
  "board": {
    "remote": {
      "mode": "tailscale",
      "origin": "https://box.acme.ts.net:47732",
      "allowUsers": ["alice@acme.example"],
      "requirePairing": false,
      "settingsUsers": []
    }
  }
}
```

For Caddy, nginx, or `cloudflared`, use `"mode": "pairing"` with your public
HTTPS origin:

```json
{
  "board": {
    "remote": {
      "mode": "pairing",
      "origin": "https://board.example.com"
    }
  }
}
```

| Key | Default | Does |
|---|---|---|
| `mode` | `"off"` | `"off"`: refuse all remote and proxied requests (403). `"pairing"`: require a session cookie minted via `inspan board pair` and redeemed through `/pair#<token>`. `"tailscale"`: verify `Tailscale-User-Login` (injected by Tailscale Serve) against `allowUsers` or the host's own Tailscale login. |
| `origin` | unset | Required when `mode` is not `"off"`. Canonical `https://` origin with no path, query, fragment, or credentials, such as `"https://box.acme.ts.net:47732"` or `"https://board.example.com"`. |
| `allowUsers` | `[]` | Tailscale logins allowed in `"tailscale"` mode (matched case-insensitively). When omitted or empty, defaults to the host's own login from `tailscale status --json`. When non-empty, it replaces that default, so include your own login if you want to keep access. Ignored outside `"tailscale"` mode. |
| `requirePairing` | `false` | When `true` in `"tailscale"` mode, requires both an allowed `Tailscale-User-Login` and a valid `__Host-inspan_session` pairing cookie minted with `inspan board pair`. Pairing is always required in `"pairing"` mode. |
| `settingsUsers` | `[]` | Tailscale logins that may open the full [Settings](board.md#settings) dialog from a remote board in `"tailscale"` mode (matched case-insensitively). When omitted or empty, only the host's own login may. When non-empty, it replaces that default. Each entry must also be in `allowUsers` when `allowUsers` is set. Ignored outside `"tailscale"` mode, where a remote board gets only the model pickers, This browser and Themes in Settings. |

`/mcp`, `/healthz`, `/reload`, `/update/ready`, `/capabilities`, `/slots` and `/upstream/*` remain strictly loopback-only regardless of `board.remote`.
See [Remote access](board.md#remote-access) for Tailscale Serve, pairing
commands, and reverse-proxy examples, and [Security model](security.md#network)
for the proxy trust rules.

### Pools

`pools` names groups of T3 provider instances, such as two Claude accounts,
each one its own T3 provider instance. A launch from a pool picks one member,
so work spreads across the accounts instead of filling one until it hits its
usage limit. A pool holds instances of one driver and runs one model, unless
it is [mixed](#mixed-pools).

```json
{
  "pools": {
    "opus": {
      "driver": "claudeAgent",
      "model": "claude-opus-5-5",
      "effort": "high",
      "strategy": "weighted",
      "members": [
        { "instanceId": "claude-a", "weight": 1, "reserve": 30 },
        { "instanceId": "claude-b", "weight": 3 }
      ]
    }
  },
  "board": { "pool": "opus" }
}
```

| Key | Default | Does |
|---|---|---|
| `mixed` | `false` | `true` lets members be instances of any driver, each with its own model and effort. See [Mixed pools](#mixed-pools). |
| `driver` | required | The driver every member must be, as `orchestrator_capabilities` reports it in `driverKind`. A mixed pool has none. |
| `model`, `effort` | required, unset | Model and effort for every launch from the pool, so a thread gets the same model whichever account runs it. A mixed pool has none. |
| `strategy` | `weighted` | `weighted` spreads launches by weight. `priority` fills members in order and moves to the next only when one is out. `cheapest` sends launches to the lowest-cost members that can run, by weight among them. `headroom` sends each launch to the member with the most [usage](#usage) left, by weight among ties, and runs by weight alone while no member reports usage. |
| `moveOnLimit` | `ask` | What happens when a thread the pool launched stops on a usage limit: `ask` puts a move card on the board, `auto` moves the thread to a ready member without one, and `never` leaves the thread where it is. See [Moving a limited thread](#moving-a-limited-thread). |
| `members[].instanceId` | required | A T3 provider instance |
| `members[].weight` | `1` | The member's share of `weighted` launches. With weights 3 and 1, three of every four launches go to the first member. |
| `members[].reserve` | the instance's | A share of the account's usage window, 0-100, held for work that names the instance directly. Unset, the member takes its instance's default from [`instances`](#instance-reserves); any value, `0` included, overrides it for this pool. |
| `members[].cost` | `1` | What a launch on the member costs, a number of 0 or more. Only its order against the other members counts, and only `cheapest` reads it. |
| `members[].model`, `members[].effort` | required, unset | Only in a mixed pool: the model and effort for launches on this member |
| `members[].capabilities` | the model's | The member's [capability tags](#capability-tags), which replace its model's when set |

`weighted` is a smooth weighted round robin. Each member's running credit is
in `store.db`, so a run of launches from the same state picks the same
members, and a restart carries on where it stopped. When two members are
level, the one with fewer running threads wins, then the one listed first.

The pick history and the weighted credit are kept by pool name. A pool you
rename leaves both under its old name and starts again with what the new name
holds, which is nothing unless a pool had that name before, because a saved
file can't tell a rename from a removed pool plus a new one. The
[Settings dialog](board.md#settings) renames a pool together with the
settings that name it.

`cheapest` looks at the members a pick has not skipped, takes those with the
lowest `cost`, and spreads launches across them by the same weighted round
robin. It moves to the next cost only when every cheaper member is out. Give a
flat-rate subscription account cost 0 and metered accounts their relative
prices. The pool then fills the subscription until limit marking takes it out,
and the metered accounts take over after that, cheapest first. Cost never overrides a reserve
or a limit. The pick reason names the cost, as in
`cheapest: cost 0, weighted: weight 1 of 2`. Costs come from config only, since
Inspan cannot see provider pricing;
[ADR 0004](https://github.com/OttoOps/inspan/blob/main/docs/adr/0004-cost-for-pool-picks.md)
records the choice.

A pick skips a member that T3 reports as disabled or constrained, a member
that does not list its model or does not offer its effort, and a member
marked limited until its reset time, as [Limits](#limits) describes. A member
with a `reserve` takes picks while its [usage](#usage) left is above the
reserve, and is held once it is at or below it. A member with a reserve that
reports no usage is a last resort: the pool picks it only when every member
without a reserve is out. A launch that names the instance
directly ignores the reserve. When every member is out, the pick fails, nothing
launches, and a board launch leaves an error card that names the pool.

At load, a pool must have at least one member, no member twice, weights of 1
or more, reserves from 0 to 100 and costs of 0 or more, and `board.pool` and
`board.askPool` must name configured pools. A pool that is not mixed must not set `model` or `effort` on a member.
A bad pool fails config load with a message that names it. Only T3 knows
whether each member is a real instance and, in a pool that is not mixed,
whether it is an instance of the pool's `driver`. Every pick checks that
against T3's live `orchestrator_capabilities`. A pick from a pool with an
unknown instance fails, and so does a pick from a pool that is not mixed with
a member of another driver. Either failure names the pool and the member. When
T3 answers at start, the service also logs a bad pool then.

The pick's reason starts with the driver, model and effort it chose, such as
`claudeAgent claude-opus-5-5, effort high; weighted: weight 1 of 4`, and
`wf.pick` returns them as `driver`, `model` and `effort`.

#### Instance reserves

`instances` sets a default reserve per T3 provider instance, so an account
that needs headroom keeps it in every pool it is in without repeating the
reserve on each member:

```json
{
  "instances": { "claude-prime": { "reserve": 40 } },
  "pools": {
    "opus": {
      "driver": "claudeAgent",
      "model": "claude-opus-5-5",
      "members": [
        { "instanceId": "claude-prime" },
        { "instanceId": "claude-b" }
      ]
    }
  }
}
```

| Key | Default | Does |
|---|---|---|
| `instances.<instanceId>.reserve` | `0` | The reserve, 0-100, of every pool member on that instance that sets no `reserve` of its own |

A member's effective reserve is its own `reserve` when it sets one, `0`
included, else its instance's default, else `0`. Picks, `warnings` and
`wf.pools()` all use the effective reserve, and `wf.pools()` reports it with
`reserveInherited`, `true` when the member sets none. A launch that targets
the instance directly, with no pool, never waits on its reserve, but
`wf.usageStats()` and the board's `GET /api/models` warn when its usage is
inside it. At load, an instance
reserve must be from 0 to 100. Set and clear one with
`inspan config set instances.claude-prime.reserve 40` and
`inspan config unset instances.claude-prime.reserve`; `inspan config unset
pools.opus.members.0.reserve` returns a member to its instance's default.

#### Sole members

A pool can depend on one account without saying so: when only one member can
run the pool's model, every launch from the pool waits on that member, and the
pool launches nothing while it is limited. `wf.pools()` flags that member in
the pool's `warnings` and suggests a reserve on it:

```text
only claude-b can run claude-opus-5-5, so the pool launches nothing while claude-b is out. Set a reserve on claude-b to keep room for the work only it can run.
```

When the member reports [usage](#usage), the reserve is a floor that keeps
part of the account's usage for launches that name it directly. When it
reports none, a reserve only makes the member a last resort, as the pick rules
above say, so in this pool, where nothing else can run the model, it changes
no pick.

A member can run the model when T3 lists the model for it and offers the
member's effort. Limits and usage do not count, so the warning does not come
and go as members are benched. A mixed pool's members run different models by
design, so there the check groups members by driver: a member that is the only
one of its driver that can run its model is flagged. Once the member has a reserve, the warning drops the suggestion and
stays, since the pool still has one member for that model. A pool that is not
mixed gets no warning when two members can run its model, and a mixed pool
gets none for a driver with two members that can run their models. A pool
whose `error` is set gets no warning until the error is fixed.

#### Mixed pools

A pool with `"mixed": true` takes members of any driver, and each member names
its own model and, when it wants one, its effort. Use one for work where it
matters less which vendor runs a launch than that the launches spread out,
such as a research swarm on cheap models. A capability tier is a mixed pool
named for its class:

```json
{
  "pools": {
    "frontier": {
      "mixed": true,
      "members": [
        { "instanceId": "claude-a", "model": "claude-opus-5-5", "effort": "high" },
        { "instanceId": "codex-a", "model": "gpt-6-astra", "effort": "xhigh" }
      ]
    },
    "cheap": {
      "mixed": true,
      "strategy": "priority",
      "members": [
        { "instanceId": "claude-a", "model": "claude-haiku-5-5" },
        { "instanceId": "codex-a", "model": "gpt-6-astra-mini", "effort": "low" }
      ]
    }
  }
}
```

A mixed pool has no pool-level `driver`, `model` or `effort`, and config load
rejects one that sets them. Every member needs a `model`. Inspan does not group
models into tiers on its own, so a new model joins a tier when you add it to
the pool. The same instance can be a member of several pools, each with its
own model. Weights and credits are per pool, and a usage limit benches the
instance in every pool it belongs to. With a mixed pool active for a board
launch, passing `model` to `wf.launchTicket` overrides the pool, while passing
`effort` alone fails since each member runs its own model. [ADR 0005](https://github.com/OttoOps/inspan/blob/main/docs/adr/0005-tiers-are-mixed-pools.md)
records why tiers work this way.

#### Capability tags

A capability tag says what a model can do, so a [role's needs](#role-needs)
can choose between models and pool members. Inspan knows three, though
any tag a role needs works the same way:

| Tag | Means |
| --- | --- |
| `vision` | reads images |
| `imagegen` | generates images |
| `local-files` | reads and writes the worktree's files, as an agent harness does |

Built in, `claude`, `gpt` and `gemini` models have `vision` and
`local-files`, except the text-only `o1-mini`, `o1-preview` and `o3-mini`,
which have only `local-files`. Image generators that also read images
have `imagegen` and `vision`: ids that start with `gpt-image` or
`chatgpt-image`, and `gemini-` ids whose `image` word ends the id or is
followed only by `preview`, `generation`, `exp` or a version, such as
`gemini-2.5-flash-image`. Text-to-image models have only `imagegen`: ids
that start with `dall-e` or `imagen-`. Other models have no tags until you
give them some. Override the defaults
under `capabilities`, by model id or by model family (`claude`, `gpt`,
`gemini`, `qwen` and so on, read from the model id):

```json
{
  "capabilities": {
    "models": { "claude-haiku-5-5": ["local-files"], "acme-draw-2": ["imagegen"] },
    "families": { "qwen": ["vision", "local-files"] }
  }
}
```

A model's tags come from the first of these that applies: its pool
member's `capabilities`, its full id under `capabilities.models`, its id
without a `provider/` prefix there, the built-in image and text-only rules,
its family under `capabilities.families`, then the built-in family default.
Keys ignore case, and each key may appear once: config load rejects two
keys that differ only in case. A key written twice in exactly the same
spelling is read as JSON reads it, so the last one wins. Each entry replaces the
tags below it rather than adding to them, so it can also take a tag away.
Tags use letters, digits, `-`, `_` and `.`, start with a letter or digit,
have at most 64 characters, and a list holds at most 16, each once.

#### Limits

The watcher pass marks a member limited when a thread on it stops on a usage
limit, and picks skip the member until the reset. T3 shows no reason for a
snooze, so a snooze alone never marks a member. A thread counts as stopped on
a limit when its status is `failed` and its latest run ends with T3's
`Usage limit reached` error item. The pass reads each failed run once, and it
looks only at runs on pool members from the last 24 hours.

The reset time comes from T3's limit snooze. With T3's "snooze limited
threads" setting on, T3 snoozes a thread that stops on a limit until its
account resets, and Inspan takes that time when it first sees the stop. With the
setting off, Inspan cannot see the reset, so it holds the member for
`limitHoldMinutes` from when it saw the stop. Turn the setting on in T3 to get
exact reset times.

| Key | Default | Does |
|---|---|---|
| `limitHoldMinutes` | `60` | How long a member stays limited after a limit stop whose reset time T3 does not show, from 1 to 10080 (a week) |

A stop with a later reset extends a member's mark, and one with an earlier
reset leaves it as it is. The
pass clears a mark once its reset passes, and the member is picked again.
Marks live in `store.db`, so they survive a restart. `wf.pools()` shows each
mark's reset time and the thread that set it. [ADR 0001](https://github.com/OttoOps/inspan/blob/main/docs/adr/0001-usage-signal-for-pools.md)
records why Inspan reads limits this way.

Board ticket launches and `wf.launchTicket` resolve their pool or model from
the `models.ticket` slot first, checking the user's `projects` entry for the
T3 project, then the user's `repos` entry for the repository, then repo `.inspan.json` and `AGENTS.md`, before the user's
[`workflow.json`](#the-workflow-config) defaults, and fall back to
legacy `board.pool` only when `models.ticket` is unset. `model` or `effort`
passed to `wf.launchTicket` takes precedence over the slot and legacy board
keys; passing `effort` alone over a mixed pool fails because members run
different models. `board.askPool` covers the ask box, running the picked
member's model in place of `askInstanceId`, `askModel` and `askEffort`. Changes
to ticket, worker or ask model modes made from the board UI persist to their
config files and take effect without a restart. The board's worker picker
writes and clears the user-config layer of `models.worker`, the model a ticket
launches its workers with; a repo's `.inspan.json` or `AGENTS.md` still
overrides it ([Settings](board.md#settings)). The Workflow section of the
board's Settings does the same for `review`, `review.args`, `passes`,
`credentials`, `delivery` and `models.reviewer`. Skills pick from a pool with
[`wf.pick`](globals.md#wf), and pick several seats on distinct models at
once, such as a panel of judges, with
[`wf.pickPanel`](globals.md#wf).
The workflow skills do that for each launch when their `model worker` or
`model ticket` slot names a pool, as `"worker": {"pool": "opus"}`, and the
worker does it for its reviewer when `model reviewer` names one, passing
`avoidDriver` so a mixed pool gives it another provider, or `avoidFamily`
for a pool in a reviewer list so it gives another model family, or
`avoidFamilies` and `avoidDrivers` when the review avoids a set; see
[A pool on a model slot](https://github.com/OttoOps/inspan/blob/main/skills/inspan-workflow/slots.md#a-pool-on-a-model-slot).
Pools are per T3 environment, since instance ids belong to one T3 server.

#### Usage

Inspan reads how much of each Claude account's usage window is left, so a
reserve works as a floor and `headroom` has something to compare. For every
pool member whose driver is `claudeAgent`, it finds the instance's Claude home
the way T3 does: the instance's `homePath` in T3's settings, else
`CLAUDE_CONFIG_DIR` from T3's environment, else `~/.claude`. Inspan reads
T3's environment from the server process that
`$T3CODE_HOME/userdata/server-runtime.json` names, which is the `t3` server
or the desktop app's `t3code` process. It can do that only on Linux, and only
while T3 runs, so elsewhere a Claude
instance without a `homePath` reports no usage, since guessing `~/.claude`
could read the wrong account. It reads the account's OAuth token from `.credentials.json` there
and asks `https://api.anthropic.com/api/oauth/usage` what the account has
used. T3's settings come from `$T3CODE_HOME/userdata/settings.json`,
`~/.t3` by default.

Usage left is 100 minus the tighter of the 5-hour and 7-day windows, with
that window's reset time. `wf.pools()` shows it as `usageLeft`, with
`usageResetsAt` and `usageResetsAtLocal`, and the board shows it on each
member. A member at 0% left is marked limited until its reset, as
[Limits](#limits) describes.

Each account is read at most once every 5 minutes, and a reading expires early
at its window's reset. When the endpoint answers 429, Inspan waits for its
`Retry-After`, from 5 to 60 minutes. Inspan never refreshes, writes or logs a
token. When it cannot read a member's usage, because the credentials file is
missing, the token has expired or was refused, or the endpoint answered with an
error, that member reports no usage for the next 5 minutes, and the service
logs a warning that says why. It logs that warning once, and again only when
the reason changes, so a pick or a board refresh does not repeat it. For a
member with a reserve, the warning also says that the reserve holds the member
until every other member is out, and the board's
[Launch routing](board.md#launch-routing) shows it as usage unknown, held,
not at reserve. When a reading comes back, the service logs
that once too. An expired token comes
back once Claude Code runs on that account again.

Members of other drivers report no usage, and neither does Claude Code on
macOS, which keeps its token in the Keychain. Those members pick as they did
before Inspan read usage: a reserve makes them a last resort, and only limit
stops bench them.
[ADR 0020](https://github.com/OttoOps/inspan/blob/main/docs/adr/0020-claude-usage-source.md)
records why Inspan reads usage this way.

#### Moving a limited thread

When a thread that a pool launched stops on a usage limit, the pool's
`moveOnLimit` sets what the watcher pass does:

- `ask`, the default, puts one card on the board: reply `move` to move the
  thread to a ready member of its pool, or `wait` to leave it until the reset.
- `auto` moves the thread at once, with no card, and logs the move to the
  feed. When the move fails, for example because no other member is ready,
  the pass puts up the `ask` card instead. The card says the automatic move
  failed, and its full message gives the reason. When the move goes through
  but the fork cannot be resumed or the old thread settled, the pass puts a
  report card on the fork that says what is left. A card that only reports
  the old thread closes on its own once that thread settles.
- `never` leaves the thread where it is. The member is still marked limited,
  so new picks skip it until the reset.

Config load rejects any other value. `wf.pools()` shows each pool's
`moveOnLimit`.

In a mixed pool, a move considers only the members of the thread's own
driver. A move forks the thread from the run that hit the limit, with its
context and worktree, switches the fork to the new member, moves the thread's
workflow links to the fork, resumes the fork, and settles the old thread.
Until T3 gives the fork a link, the moved links and their cards carry no
thread link, so nothing opens the old thread by mistake. A card reads its thread link from its ticket's or worker's
link as it stands, and falls back to a copy it stored only when that thread
has no link. The pick history and the feed record the move. The links, the pick,
the feed entry and the answer are saved together, so if saving them fails,
nothing moves and the card stays open. Answering `move` again then reuses the
same fork. A failed automatic move keeps its fork the same way, and answering
`move` on its card reuses it.

A thread moves only once. After its move is saved, the fork has replaced it.
If something wakes the old thread and it stops on a limit again, it gets no
second fork and no card, with `ask` and `auto` alike and after a service
restart. A move card still open on it is refused and closes on the next
watcher pass. The fork is a pool thread of its own, so it can move when it
hits a limit itself.

T3 refuses to settle a thread that still has background agents or commands
running. Each watcher pass then tries the old thread again until it settles,
is archived or is gone, and a restart does not lose track of it. If the
service stops after a move is saved but before the fork is resumed, the next
pass puts a report card on the fork that asks you to check it.

Only a thread with a recorded pick is moved or gets a card: a ticket the
board launched, or a launch reported with [`wf.picked`](globals.md#wf). A
thread launched straight on an instance never is, and neither is a board
question or a subagent. T3 cannot carry out a move for a reviewer that a
worker delegated, which runs as a subagent, so its member is marked limited
and the review stops there. A thread that runs again before the answer
loses its card, and a move refuses a thread that is running.

### Flow

The board's [dependency graph](board.md#the-queue--graph-view) works with no `flow`
block. `GET /api/flow` and [`wf.flow({ graph: true })`](globals.md#wfflow)
discover the GitHub repositories attached to active T3 projects from each
project's `repositoryIdentity` or git `origin` remote and read their open
issues. Viewing the graph never enables auto-launching or the flow queue.

Add a `flow` block when you want to override which repositories are covered, or
to enable the flow queue and automatic ticket launches as
[The flow](board.md#the-flow) describes. You can set every `flow` key from the
board's [Settings](board.md#settings) under **Flow queue**, from the
`inspan-setup` interview, or with `inspan config` without editing JSON by
hand, and changes apply on reload with no restart. Existing `flow` blocks keep
working unchanged, except one that sets `flow.maxTickets` above 8: it needs
[`maxTicketsTotal`](#the-ticket-cap) set at least that high, or the config
fails validation.

```json
{
  "flow": {
    "repos": ["acme/widgets", "acme/tools"],
    "optIn": { "label": "flow" },
    "maxTickets": 2,
    "launch": "ask"
  }
}
```

To use the discovered T3 project repositories with an override, omit `repos`
and add `includeRepos` or `excludeRepos`:

```json
{
  "flow": {
    "includeRepos": ["acme/shared"],
    "excludeRepos": ["acme/archive"],
    "maxTickets": 2,
    "launch": "ask"
  }
}
```

A `flow` block without `maxTickets` customizes graph repositories only and
leaves the flow queue and launching off.

| Key | Default | Does |
|---|---|---|
| `repos` | discovered from T3 projects | Explicit `owner/name` repositories to cover instead of discovering active T3 project GitHub remotes. When set, it must name at least one repository, and two entries can't share a short name because an ownerless board ticket label such as `widgets#41` cannot tell them apart. |
| `includeRepos` | `[]` | Extra `owner/name` repositories added to the covered list after `repos` or T3 project discovery. |
| `excludeRepos` | `[]` | `owner/name` repositories removed from the covered list, taking precedence over `repos`, discovery and `includeRepos`. |
| `optIn.label` | unset | Optional label filter for the launch queue. When set, only open issues with this label enter `queue`, `blocked` or `skipped`. Other open issues still appear in the dependency graph so transitive blocker chains stay intact. |
| `optIn.milestone` | unset | Optional milestone title filter for the launch queue, matched ignoring case. When both `optIn.label` and `optIn.milestone` are set, an issue must match both. When `optIn` is omitted, any open issue in a covered repo can enter the queue. |
| `maxTickets` | unset | Enables the launch queue and caps how many [flow slots](#flow-slots) can be in use at once, from 1 to [`maxActiveWork`](#execution-slots), which is [`maxTicketsTotal`](#the-ticket-cap) when unset. Required when `launch` is `ask` or `auto`. Omit it for graph-only repository overrides. It is also the default slot count of a [flow run](globals.md#flow-runs). |
| `idleReleaseMinutes` | `120` | How many minutes nothing may run in a ticket and its open workers before it frees its flow slot and its [execution slots](#execution-slots). A whole number; `0` never frees them. See [idle tickets](#idle-tickets). |
| `launch` | `ask` when `maxTickets` is set, else `off` | How a free slot launches the next ready issue: `ask` raises a launch card, `auto` launches it, and `off` launches nothing. A [flow run](globals.md#flow-runs)'s members launch on their own under `ask` too, and nothing launches under `off`. |
| `serializeFileConflicts` | `false` | When `true`, serializes `fileConflict` pairs: holds an issue out of `queue` while a conflicting ticket is running, and prevents colliding ready issues from launching or being offered at the same time (keeping the higher-priority issue in queue order). |

When `maxTickets` is set, an issue is ready when all of these hold:

- It is open, in a covered repo, and matches `optIn` when `optIn` is set.
- No open issue blocks it through GitHub's blocked-by links or parsed
  issue-body dependencies from `## Flow` `Blocked by:`, `Depends on`,
  `Blocked by`, or `After`, and it has no unresolved blocker reference in its
  body.
- No open stacked pull request (`prStack`) or active sequential `part: n/N`
  predecessor holds it back.
- No open pull request (draft or ready, same-repo or fork) closes or
  references it unless an active board ticket for that particular issue owns
  that pull request. Inspan rechecks live open pull requests and
  cross-references again right before reserving a launch slot.
- When `serializeFileConflicts` is `true`, it shares no overlapping files
  (`fileConflict`) with an open running ticket.
- It is not labelled `blocked` or `blocked: external`.
- No board ticket is open for it.
- It isn't skipped. A skipped issue, or one still open after its board ticket
  finished, comes back once its labels or blockers change.
- It is not a sub-issue whose parent has an open board ticket. That ticket
  works its sub-issues itself.

The queue runs by `priority:` label first, from `priority: high` through
`medium` and `low` to issues with no priority label. Ties go to the earlier
milestone due date, with issues that have no due date last, and then to the
oldest issue.

An issue with a `profile:<name>` label launches with that
[work profile](#work-profiles). When the repository's slots have no profile
of that name, or Inspan cannot read them, the flow launches it without one
and says so in the activity feed.

### Flow slots

An open board ticket, or a launch still waiting to join, takes one
`maxTickets` slot when all of these hold, however many sub-issues or workers it
runs:

- Its issue is open and in a covered repo.
- Its issue is in the flow: it matches `optIn`, or it is a member of an active
  or paused [flow run](globals.md#flow-runs). With no `optIn`, every issue in a
  covered repo is in the flow.
- It isn't an epic's watcher, as [the ticket cap](#the-ticket-cap) describes
  one.
- It isn't paused.
- It isn't [idle](#idle-tickets), so something ran in it or one of its open
  workers within `idleReleaseMinutes`.

A ticket you launch by hand follows the same rule: it takes a slot when its
issue is in the flow, even when that puts the flow over `maxTickets`, and none
when it isn't. A ticket with no recorded issue is matched by its label, such as
`widgets#41`. When that number is a pull request, the ticket takes no slot.

A ticket keeps its slot when Inspan can't tell: when it can't read the ticket's
repo or issue on GitHub, or when the issue it recorded is no longer the one at
that number.

Tickets without a recorded issue reference or repository are matched by
short label only when that repository name is unique among covered repos and
the repos Inspan has asked GitHub about while following a flow run's renamed
repos, including any GitHub couldn't confirm.

[`wf.flow()`](globals.md#wfflow) lists the open tickets for covered issues in
`running`, each with the reason in `uncounted` when it takes no slot. The flow's
picks, the check made when you answer a launch card and each issue's `wait` use
that same count.

The free slots are `maxTickets` minus the slots in use, and never fewer than
zero. They also never exceed the room left under
[`maxTicketsTotal`](#the-ticket-cap), which counts every open board ticket,
flow or not, except an epic's watcher, nor the free
[execution slots](#execution-slots) under `maxActiveWork`.

### Trackers

`trackers` maps non-GitHub ticket references to T3 projects when `wf.launchTicket`
runs without an explicit `project` argument. GitHub and GitLab references match
a T3 project's git `origin` remote by host and repository path first. GitLab
references fall back to `trackers.hosts` when no remote matches, while GitHub
keeps origin-remote and explicit-project matching. Jira keys check
`trackers.jira` by project key first, then `trackers.hosts` for browse URLs.

`trackers` also says where the service reads Jira tickets. A Jira site is
`http://` when it is served over plain HTTP, its host, its port when that
isn't the scheme's default, and its context path, such as
`jira.acme.example/jira` for tickets at
`https://jira.acme.example/jira/browse/PROJ-123`. A URL with no port uses its
scheme's default, so `https://jira.acme.example:80/jira` is the site
`jira.acme.example:80/jira`, and HTTP and HTTPS on one host and port are two
sites. Each site has one reader:

- **A Jira CLI**, when the site's `trackers.sites` entry has `cli`, `config` or
  neither key
  ([ADR 0067](https://github.com/OttoOps/inspan/blob/main/docs/adr/0067-read-jira-through-the-users-jira-cli.md)).
- **An MCP upstream**, when its entry has `upstream` and `adapter`. The service
  then [reads through that upstream only](#reading-through-an-mcp-upstream).
- **An agent's approved Jira connector**, when the site has no entry, or its
  CLI entry gives no access. The service then
  [asks an agent](#reading-through-an-agents-jira-connector).

A browse URL names its own site. A bare key such as `PROJ-123` gets its site
only from `trackers.jira`: a key with no `site` there doesn't read, and never
falls back to `trackers.hosts` or to another site. A Jira launch that sees the
config change before it dispatches its thread stops with "the config changed
while it launched; launch it again".

```json
{
  "trackers": {
    "jira": {
      "PROJ": "my-service",
      "OPS": {
        "project": "my-service",
        "site": "jira.acme.example/jira",
        "terminal": { "delivered": ["Done", "Released"], "dropped": ["Won't Do"] }
      }
    },
    "hosts": {
      "jira.acme.example": "my-service",
      "gitlab.acme.example": "my-service"
    },
    "sites": {
      "jira.acme.example/jira": { "cli": "jira", "config": "~/.config/.jira/acme.yml" }
    }
  }
}
```

| Key | Default | Does |
|---|---|---|
| `jira` | `{}` | Maps a Jira project key such as `PROJ`, matched ignoring case, to a T3 project id or title, or to an object with `project`, `site` or both. `site` is the Jira site that holds the key's tickets, so a bare key can be read, and limits the `project` to bare keys and browse URLs on that site. A bare key with a `site` launches as that site's browse URL, so it and the URL are one ticket. A key with only a `site` launches through an explicit project. |
| `jira.<KEY>.terminal` | Jira's done category | The statuses that end a ticket of the key, for [Jira map runs](#terminal-statuses): `delivered`, a list of at least one status name, and `dropped`, an optional list. Names match ignoring case and surrounding spaces, and no name may be in both lists or in one twice. On an entry with a `site`, it covers that site's tickets only. |
| `hosts` | `{}` | Maps a tracker hostname without scheme, port or path, matched ignoring case, to a T3 project id or title. |
| `sites` | `{}` | Names each Jira site the service reads, as `[http://]<host>[:port][/context path]`. With no scheme the site is HTTPS, on 443 unless it names a port. Start it with `http://` for a Jira served over plain HTTP, on 80 unless it names a port; the same goes for a `trackers.jira` entry's `site`, which also sets the scheme of a bare key's browse URL. HTTP and HTTPS on one host and port are two sites. Host case and trailing slashes are ignored. Context path case counts. |
| `sites.<site>.upstream` | none | The `name` of the entry in [`upstreams`](upstreams.md) that reads this site, in place of `cli` and `config`. It needs `adapter`. An entry with either key next to `cli` or `config`, or an `upstream` that `upstreams` doesn't list, is a config error. |
| `sites.<site>.adapter` | none | How to read that upstream's answers. `"mcp-atlassian"` is the only one. |
| `sites.<site>.cli` | `jira` | The [jira-cli](https://github.com/ankitpokhrel/jira-cli) command the service runs as `<cli> issue view <KEY> --raw`, and as `<cli> issue list ... --raw` to [search for a map's children](#searching-for-a-maps-children). Its sign-in decides what the service can read. Inspan holds no Jira token. |
| `sites.<site>.config` | jira-cli's default | The jira-cli config file for this site, passed as `--config`. A leading `~` means your home directory. Left out, the service passes `.jira/.config.yml` under `$XDG_CONFIG_HOME` or `~/.config`, the file `jira init` writes. A config in another place needs this key. It must be a YAML file of at most 256 KiB with one `server` key that is this site, at most one `login` key and no merge key at its root, or the read stops before the CLI runs. The service gives the CLI a private copy of the file it checked and removes the copy when the CLI exits. It runs with no `JIRA_*` environment variables, so the server and login come from this file. jira-cli then needs a token in `.netrc` or the system keychain to start, even when this file sets `api_token`, which it sends instead when present. It finds that token by host and login, or by login alone, never by context path, so the read stops when another CLI site in `trackers.sites` signs in with the same `login`: give each site its own. It also stops when another CLI site's config file can't be read for its `login`, because the service can't then rule out a shared one. |

A read comes back with one of four verdicts:

- `complete`: Jira answered in full.
- `partial`: the answer was cut short, a field was missing from it, or a field
  ran past the read's bounds (64 KiB of description, 200 subtasks, 200 links).
  `gaps` names each one.
- `inaccessible`: the read can't be used. `reason` is `unmapped` (a bare key
  with no `site` in `trackers.jira`), `noAccess` (no `trackers.sites` entry,
  its config file can't be read or names no server, it signs in with the same
  login as another site's, another site's config file can't be read to
  compare logins, the CLI finds no API token for its login, or the site's
  upstream can't be used, as
  [the upstream section](#when-an-upstream-read-is-held) lists),
  `denied` (HTTP 401 or 403), `missing` (HTTP 404, which Jira also answers for
  a ticket the account can't see), `moved` (Jira answered with another key),
  `wrongSite` (the site's config file names another server, so nothing was
  sent, or the answer came from another site), `unreachable` (the CLI, the
  upstream or the agent's connector failed and there is no earlier read), or `requested` (an
  agent was asked
  to read it through its Jira connector and hasn't answered yet; `request`
  names the request).
- `stale`: the CLI, the upstream or the connector failed, or an agent was asked to read the
  ticket again, so the read is the last good answer, with `fetchedAt` and
  `ageSecs`. `reason` is `unreachable` or `requested`. The service keeps a
  connector answer as the next section says. It keeps a CLI answer in memory
  only, and serves it only while the site's `cli`, `config` and config file contents are
  the ones that took it. A read of that ticket on that site drops it when it
  finds any of them changed, when it ends `inaccessible`, or when the config
  reloads during its call, and changing them back doesn't bring it back. An
  upstream answer is kept the same way, for the `upstream` and `adapter` that
  took it. An
  `unmapped` read names no site, so it leaves the answer in place.

Only a `complete` read with no gaps can count as done, and then only when its
status is terminal, as the next section says.

#### Terminal statuses

A Jira map run
([ADR 0079](https://github.com/OttoOps/inspan/blob/main/docs/adr/0079-refresh-jira-map-runs-in-the-background-and-release-on-delivery.md))
needs to know when a child's work is over, and whether the team delivered it
or dropped it. Without `terminal` on the key's `trackers.jira` entry, a status
in Jira's done category means delivered, and no status means dropped. With
it, only the statuses it names end a ticket: one in `delivered` means the work
was delivered, one in `dropped` means it was dropped, and any other status,
even one in the done category, leaves the ticket open. Name every status your
workflow ends in. For example, a project whose "Done" status still waits on a
release names only "Released" as delivered, and one that closes cancelled
work as "Won't Do" names it as dropped:

```json
{ "trackers": { "jira": { "OPS": { "site": "jira.acme.example/jira",
  "terminal": { "delivered": ["Released"], "dropped": ["Won't Do", "Duplicate"] } } } } }
```

A read that is `partial`, `stale` or `inaccessible`, including one an agent
was asked for and hasn't answered, is never terminal. A delivered child frees
the children it blocks only once it also has no open board ticket or pending
launch. A dropped child never frees them. How a run treats each case, and how
a person settles a child it holds, is in
[the run's docs](globals.md#resolving-a-map-runs-children).

#### Reading through an MCP upstream

A site can read through an MCP server you already run as an
[upstream](upstreams.md), with no Jira CLI
([ADR 0116](https://github.com/OttoOps/inspan/blob/main/docs/adr/0116-read-jira-through-a-bound-mcp-upstream.md)).
The `mcp-atlassian` adapter reads Jira Cloud, Server and Data Center through
[mcp-atlassian](https://github.com/sooperset/mcp-atlassian):

```json
{
  "upstreams": [
    {
      "name": "atlassian",
      "transport": "stdio",
      "stdio": {
        "command": "uvx",
        "args": ["mcp-atlassian==0.24.11"],
        "env": {
          "JIRA_URL": "https://jira.acme.example/jira",
          "JIRA_PERSONAL_TOKEN": "${file:~/.config/inspan/jira.token}"
        }
      },
      "allow": ["jira_get_issue", "jira_search"]
    }
  ],
  "trackers": {
    "jira": { "PROJ": { "project": "my-service", "site": "jira.acme.example/jira" } },
    "sites": {
      "jira.acme.example/jira": { "upstream": "atlassian", "adapter": "mcp-atlassian" }
    }
  }
}
```

- **Version.** The adapter supports mcp-atlassian 0.24.8 to 0.24.11. Pin the
  version, as above. The server doesn't report it, so Inspan can only check
  each tool's arguments and the shape of its answers.
- **`JIRA_PROJECTS_FILTER`.** Leave it unset, because it hides references to
  other projects. With a supported version, a read is never `complete` while it
  is set. Older versions hide the references with no sign of it.
- **Account.** Its Jira account needs to browse the map, its children and their
  blockers. Keep the account's language English, or a status whose category
  has a translated name can leave the read `partial`.
- **Restart.** A change under `upstreams` needs a
  [restart](#restart-only-keys). A change to `trackers` doesn't.
- **Check.** Run `inspan doctor` after the restart. For each bound site it
  says whether the running service has the upstream enabled and connected,
  and whether both tools are allowed, offered and take the adapter's
  arguments. It sends Jira nothing, so preview a map to check the account's
  permissions.

Discovery, preview, start and an active run's background refresh all read a
map on a bound site through the upstream, with no agent turn. A child the map
lists on another site is read the way that site is set up. The board's
docs show [a whole map setup](board.md#setting-up-a-jira-map-run).

The service calls two tools, under the upstream's `allow` and `deny` lists,
and no others:

| Tool | Arguments it sends | What it needs back |
|---|---|---|
| `jira_get_issue` | `issue_key`, `fields`, `expand: "renderedFields"`, `comment_limit: 0`, `update_history: false` | A JSON object with `id`, `key`, `url` (the issue's REST URL), `updated`, `summary`, `status`, and any `parent`, `subtasks`, `issuelinks`, `description` and `rendered_fields.description` |
| `jira_search` | `jql`, `fields`, `limit: 50` | A JSON object with `issues`, `total`, `start_at` and `max_results`, and on Cloud `next_page_token` when more remain |

Each answer is a JSON object as text, or that text under `result` in the
tool's structured content. A tool isn't called when its input schema lacks one
of these arguments, gives one a type or limit that rules out what the adapter
sends, or requires another.

Each call has 30 seconds, as a CLI call does, which includes any connecting and
sign-in renewal. A shorter `timeout_ms` on the upstream still applies.

A read makes both calls. mcp-atlassian leaves out an empty field and a field it
couldn't read alike, so the `jira_search` call checks that a missing
description, link list or subtask list is empty in Jira. A missing `parent`
isn't checked, because mcp-atlassian passes that field on as Jira sent it. On Server and Data
Center the description is the wiki markup from that search. On Cloud it is the
HTML Jira renders, turned into the same text a CLI read gives.

##### When an upstream read is held

The upstream is the site's only reader. When it can't answer, the service runs
no CLI and asks no agent. The read or search says why in `detail`:

| Cause | Verdict and `reason` |
|---|---|
| `allow` or `deny` leaves out a tool, the upstream lacks it, or its arguments are not a supported version's | `inaccessible`, `noAccess` |
| The upstream is disabled, was added since the last restart, needs a login or can't start from its config | `inaccessible`, `noAccess` |
| The upstream's OAuth sign-in doesn't cover a tool | `inaccessible`, `noAccess` |
| `JIRA_PROJECTS_FILTER` is set | `inaccessible`, `noAccess` |
| Jira answers 401 or 403 | `inaccessible`, `denied` |
| Jira has no such ticket, or the account can't see it | `inaccessible`, `missing` |
| The answer's REST URL is on another site or context path, or carries another Cloud site's cloud id | `inaccessible`, `wrongSite` |
| The upstream is down or slow, reports another error, or answers in a format the adapter doesn't know | `stale` with an earlier read, else `inaccessible`, `unreachable` |
| The answer breaks off | `partial`, with a `response` gap |
| The upstream left out a field that Jira holds, or the check couldn't find or compare the ticket | `partial`, with a gap for each field |
| The ticket changed between the two calls, twice | `partial` |
| A Cloud description has HTML the service can't read in full, has text but no plain text to compare it with, or lost an issue key or a dependency word on the way | `partial`, with a `description` gap |
| A search didn't return the map itself, or stopped at a limit | `partial`, with a `candidates` gap |

On Cloud, a code block whose language Jira doesn't know looks like one with no
language, so a Flow block inside it counts as a real one. A CLI read treats it
as code.

#### Reading through an agent's Jira connector

The service has no access to a site when `trackers.sites` has no entry for
it, or when a CLI entry's config file can't be used for a reason that reads as
`noAccess` above. A read made on behalf of a ticket or watcher thread then
asks that thread's agent to read the ticket through its approved Jira
connector, such as Atlassian's remote MCP server
([ADR 0068](https://github.com/OttoOps/inspan/blob/main/docs/adr/0068-read-jira-through-an-approved-agent-connector.md)).
A config file that names another server still reads as `wrongSite` and asks
no one, so a mistake in it stays visible.

1. The service stores a request in its database: an id such as `jr-3`, the
   site, the key, the browse URL, the thread it asks and that thread's link
   binding. It holds no credential. A ticket has at most one open request,
   whichever thread asked for it, and the service holds at most 256 open
   requests. The thread must have an open link; a read for a thread with none
   asks no one and reads as `noAccess`.
2. It wakes the thread with a `Jira read request jr-3` reply that names the
   ticket and gives the [`wf.jira.answer`](globals.md#wfjiraanswer) call to
   answer with. Until the answer comes, the read is `inaccessible` with reason
   `requested`, or `stale` when an earlier connector answer is kept, so the
   ticket never counts as done.
3. The agent answers with the request's id, browse URL and site and Jira's
   answer, at most 1 MiB as JSON, naming in `truncated` any field the
   connector cut short or paged, which makes the read `partial`. The service
   refuses an answer that names another request, ticket or site, whose `self`
   URL is on another site or names no Jira issue or another one, that comes
   from another thread or runs over the bound, and applies nothing from it. Atlassian's API
   gateway (`api.atlassian.com/ex/jira/<cloud id>`) counts as the site only
   for a Jira Cloud site, `<name>.atlassian.net`, and only when its cloud id
   is the site's. The service learns that from the site's public
   `https://<site>/_edge/tenant_info` the first time an answer names a cloud
   id, binds the site to it once in its database, and refuses a gateway
   answer while it has never learned it
   ([ADR 0085](https://github.com/OttoOps/inspan/blob/main/docs/adr/0085-bind-a-jira-cloud-site-to-its-cloud-id.md)).
4. An accepted answer closes the request. The service keeps it in its
   database, for up to 256 tickets, and reads of that ticket serve it to any
   caller, in any inspan process, for 5 minutes. After that, the next read on
   behalf of a thread asks again and serves the last good answer as `stale` in
   the meantime. A failed, refused or partial answer is kept for those 5
   minutes too, unless the map's ticket asks again with
   `wf.flow.discover({ epic, retry: true })`.

Two things read a Jira map on behalf of its open board ticket: the background
refresh of an active run, and the ticket's own
[`wf.flow.discover`](globals.md#discovering-a-jira-map) call, which works
before the first run. Launch, `wf.flow.preview`, `wf.flow.start` and the board
ask no agent. A read on a site bound to an upstream never asks one either.

A request ends when its thread's link closes or the thread rejoins its
parent: the next read or watcher pass drops it, with its wake if that still
waits in the outbox, and an answer to it is refused. The same happens when its
site gets an [upstream entry](#reading-through-an-mcp-upstream). On each
watcher pass after it starts, the service sends again every other open request
it last sent before it started, unless that wake still waits in its outbox, so
a restart never loses one. A read of the ticket through the Jira CLI drops a kept
connector answer and any open request for it, as a change of access drops a
kept CLI answer.

#### Searching for a map's children

To find the issues that belong to a Jira map, the service searches the map's
project for issues whose description names the map
([ADR 0069](https://github.com/OttoOps/inspan/blob/main/docs/adr/0069-search-jira-for-a-maps-backlinks.md)).
It uses the same access as a read. With a CLI entry in `trackers.sites` it runs
`<cli> issue list --project <PROJECT> --jql '<JQL>' --order-by key --reverse
--paginate 0:100 --raw` with the same private config copy, a page at a time,
for at most 5 pages and 200 candidates; each page after the first asks for
the keys after the last one it read. With an
[upstream entry](#reading-through-an-mcp-upstream) it calls `jira_search` with
that JQL, for up to 5 pages of 50, and the JQL also asks for the map itself.
Without an entry, a search made on
behalf of a thread asks that thread's agent, as a read does, with a
`Jira search request js-3` reply answered through
[`wf.jira.answer`](globals.md#answering-a-search-request); search requests have
their own ids and their own limit of 256.

The search is `complete` only when Jira's last page came back and nothing was
cut, capped or left out; anything less is `partial` with a `candidates` gap,
and a denied search is `inaccessible`. Through the CLI, only an empty page is
the last, since Jira may send a short page while more remain, and a config
reload or a change to the CLI's own config file during any page stops the
search there as `partial`. A search through the CLI or an
upstream keeps nothing, so a Jira it can't reach makes it `inaccessible`, never
`stale`. Through an upstream, the last page is the one whose `total` is met or,
on Cloud, that names no next page, and a search that didn't return the map is
`partial`.

A search answered through a connector for a Jira Cloud site that keeps no
candidate is `complete` only when the answer shows which tenant ran it: a
`cloudId` that is the site's, or an issue with a `self` URL.

#### A map's children and dependencies

A map's graph is built from evidence each child confirms
([ADR 0072](https://github.com/OttoOps/inspan/blob/main/docs/adr/0072-build-a-jira-maps-graph-from-confirmed-evidence.md)).
Its candidates are the issues the map lists under a `Children` heading, its
native subtasks, the issues its links call its children ("is parent of"), and
what the search above finds. Each candidate is read again, and it is a child
only when that read names the map, on the same site: a `Part of` line or a
Flow `Parent:` in its description, a native parent field that is the map, or
an "is child of" link to it. The map's related work, its other links and keys
in code or `{code}` blocks are never candidates. A description the read cut
short mid-line loses that line, so half a key names no issue.

A child depends on each issue its description lists under `Blocked by`, in a
Flow block or a plain line, and on each issue an "is blocked by" or "depends
on" link names; the same dependency named twice is one edge. A blocker that is
not a child is an external blocker, kept apart from the children with each
child it blocks. The graph also names what preview shows as warnings: a child
that names another parent or two, a listed child that names none, a candidate
it could not read in full, a reference it can't resolve to one issue, an issue
that names itself, and each dependency cycle. It is `complete` only when the
map's read, the search and every candidate's read are. A search that broke off
leaves it `partial`, so no caller takes it as "no more children".

A Jira Cloud description comes as Atlassian Document Format, which the read
flattens to text with `#` headings, list markers, inline code in backticks
and each block card on its own line. A code block adds nothing to the graph,
except one with no language whose first line is a Flow heading and whose text
holds no `{noformat}`. That is what Jira makes of a wiki Flow block kept in
`{noformat}`, so the parser reads it as one. A block that mentions `{noformat}`
can't have come from wiki markup, since that word would have closed the block,
so it stays code.
An answer a Jira connector gave an earlier inspan was flattened the old way,
so the first read after an upgrade drops it and asks the connector again.

### Forges

`forges` names the git hosts, other than github.com, whose merge requests the
board follows. The [reconcile](board.md#gitlab-merge-requests) tracks a merge
request link on a listed host and wakes its ticket when it merges or closes.
github.com is built in and takes no entry. A link on a host that is not listed
is not tracked, and its ticket follows the repository's own documented steps.

```json
{
  "forges": {
    "gitlab.acme.example": { "kind": "gitlab", "cli": "glab" }
  }
}
```

| Key | Default | Does |
|---|---|---|
| `<host>` | | A hostname without scheme, port or path, matched ignoring case. |
| `<host>.kind` | | `gitlab`, the only kind so far. |
| `<host>.cli` | `glab` | The command the service runs as `<cli> api --hostname <host>`. Its sign-in for that host decides what the board can read. Inspan holds no GitLab token. |

### GitHub App

`githubApp` names the GitHub App that `inspan github-app` mints installation
tokens from, for agents to use in place of your own login. It is unset by
default. [GitHub App for agents](github-app.md) covers registering the App and
the commands. The service reads these keys on each of its own `gh` calls, so
changing them needs no reload.

```json
{
  "githubApp": {
    "appId": "Iv23liExample",
    "privateKeyPath": "~/.config/inspan/agent-app.pem",
    "installations": { "acme": 12345678 }
  }
}
```

| Key | Default | Does |
|---|---|---|
| `appId` | | The App's client ID (a string, which GitHub recommends) or its numeric App ID. It goes into the App JWT's `iss` claim. |
| `privateKeyPath` | | The App's PEM private key. A leading `~` means your home directory. Keep the file `chmod 600`. |
| `installations` | `{}` | Maps an account name, matched ignoring case, to its installation ID. An account left out is looked up through the GitHub API and the answer is cached. |
| `apiUrl` | `https://api.github.com` | The GitHub REST API base. It must be https, or plain http on `127.0.0.1` or `localhost`, with no user name or password. |

### TypeSafe

`typesafe` turns on inspan's client for TypeSafe's
[System One API](https://docs.typesafe.ai/api/system-one), which answers a
bounded question about some content with the Jev model and starts no T3
thread. It is off by default. While it is off, or the section is absent,
inspan sends no request, and only Settings reads the key, to show whether it
can be read. Turning it on lets inspan's own code call TypeSafe. Agents get
the `typesafe` global in `execute` only when `sandbox` is on as well. The
section reloads in place, so a change to it or to the key file takes effect on
the next call with no restart.

```json
{
  "typesafe": {
    "enabled": true,
    "sandbox": false,
    "reviewDuplicates": [],
    "apiKey": "${file:~/.config/inspan/secrets/typesafe-api-key}",
    "model": "jev-1.16.0",
    "baseUrl": "https://api.typesafe.ai",
    "timeoutSecs": 30
  }
}
```

| Key | Default | Does |
|---|---|---|
| `enabled` | `false` | Lets inspan call TypeSafe. While it is `false`, a call fails at once with `disabled`. |
| `sandbox` | `false` | Lets `execute` code call [`typesafe.ask`](globals.md#typesafe), billed to this key. It works only while `enabled` is `true` too. While either is `false`, `execute` has no `typesafe` global and `search` doesn't list it. While both are `true`, the `search` and `execute` tool descriptions name it too, from a client's next session. It can't be on while an enabled upstream is named `typesafe`. |
| `reviewDuplicates` | `[]` | The `owner/name` repositories whose review findings [`wf.reviewDuplicates`](globals.md#wfreviewduplicates) may send to TypeSafe, to suggest findings that report the same failure. Empty, the default, keeps it off: the call sends nothing and returns `status: "off"`. It works only while `enabled` is `true` too, and doesn't need `sandbox`. See [Duplicate review findings](#duplicate-review-findings). |
| `apiKey` | `null` | Where the API key lives: exactly one `${file:path}` or `${env:NAME}` reference, with no text around it. Inspan refuses a key written into the config, and a value that mixes text and references, when it loads the file, on `inspan config set` and on a Settings save, and the error names the key without showing its value. A file reference must be absolute or start with `~/`, and the file must be a regular file of at most 64 KiB, which inspan reads on every call. |
| `model` | `jev-1.16.0` | The Jev model to ask: a versioned ID such as `jev-1.16.0` or an alias such as `jev-latest`. A versioned ID pins the model, so a move of the `jev-latest` alias can't change an answer, and inspan refuses an answer from any other model. With an alias, the answer must name a versioned model of the same family. |
| `baseUrl` | `https://api.typesafe.ai` | `https://api.typesafe.ai`, which TypeSafe may serve from any region, or `https://api.us.typesafe.ai`, which keeps processing in the United States and costs 1.1 times the model rate. Inspan refuses any other value. |
| `timeoutSecs` | `30` | The longest a whole call may take, from 1 to 300, retries and waits included. A caller can set a shorter deadline. |

A call sends one request. On HTTP 429 or 529 it waits for the time in
`retry-after`, or backs off from 250 ms to at most 2 seconds, and tries
again, at most 4 attempts in all. When the wait would run past the deadline,
it fails at once with `rate_limited` or `overloaded`, so the caller can take
its fallback inside its own budget. Every other failure is a typed error with
a fixed code: `no_key`, `unauthorized` (401), `insufficient_credits` (402),
`invalid` (400, 415 or 422), `too_large` (413), `timeout`, `transport`,
`status` for any other HTTP status, a redirect included, and `bad_response`
for an answer that doesn't match the questions asked, contradicts its own
probabilities or repeats the API key. The detail of an `invalid` error holds only fixed text and, for
a 422, the schema path of each problem and its error code when inspan knows
the code, with a question shown by its number, so it never repeats the
request's content.

Inspan checks a request before it sends it: at least one question, 1 to 255
choices for a choice question and 1 to 10 levels for a score question, no more
than 64 levels of nesting in the state, instructions or criteria, and a body of
at most 32 MiB. A request with images or a box question needs the caller's
explicit images flag, a box question needs an image in `assets`, every asset
must be named in the state, instructions or criteria, and long context needs
its own flag. Inspan never sets either header on its own. Each
call that reaches TypeSafe is recorded with its model, token counts, latency
and outcome, and never its content. An answer inspan rejects still records the
tokens TypeSafe reported, because TypeSafe bills them.
[Security model](security.md#typesafe) covers what leaves the machine.

With `enabled` and `sandbox` both on, `execute` code can call TypeSafe through
[`typesafe.ask`](globals.md#typesafe). The service makes the request with the
key and host above, and the code passes only the question set. The run's
`timeout_ms` bounds the call, as do `timeoutSecs` and any shorter `timeoutMs`
the code passes. Each call is counted like any other TypeSafe call.

#### Duplicate review findings

Two reviewers, or two rounds of one, often report the same failure in
different words. With `typesafe.enabled` on and the repository listed in
`typesafe.reviewDuplicates`, and only from a thread whose T3 project is that
GitHub repository, the [review loop](https://github.com/OttoOps/inspan/blob/main/skills/review-loop/SKILL.md)
asks [`wf.reviewDuplicates`](globals.md#wfreviewduplicates) which findings
may be one failure, and shows each likely pair for the worker to confirm.

- **Shortlist first.** Inspan pairs findings locally and asks TypeSafe only
  about a pair from a different reviewer or round, on the same path, within 30
  lines, on the same line or sharing words. It never sends every pair of a
  review history: it considers the closest 512 pairs, leaving the rest for
  the worker to reconcile by hand, and asks at most 12 new ones in one call.
  A finding with no file, line or content revision is never compared.
- **What leaves the machine.** For each pair, the repository-relative path,
  the two line numbers and each finding's claim and trigger, with whitespace
  collapsed. It sends no severity, reviewer, reference or other field. Each of
  those strings goes through the service's redaction of known secrets, URL
  credentials and queries, headers and key-value secrets first, and a pair is
  held, and sent nowhere, when that changes anything. It is held as well
  when a finding's path looks like a secrets file (such as `.env*`, `*.pem`,
  `*.key`, `secrets/` or `credentials`), its excerpt is clipped (marked
  `clipped`, ending in `...`, over 800 characters, or a trigger over 400), or
  its claim has fewer than 4 words.
- **Conservative.** Each pair gets two noul questions: the same failure under
  the same conditions, and whether the two reports contradict each other. A
  pair becomes a suggestion only at 0.8 or more with no contradiction. A
  contradiction, an answer from 0.5 to 0.8, a different content revision of
  the path (the finding's `blob`, so a report that recurs after a fix stays
  separate), and any TypeSafe failure hold the pair instead. The opt-in is
  checked again before each request and each retry, so removing the
  repository or turning TypeSafe off stops the next send.
- **Cache.** An answer is reused only for the same repository, pull request
  (or branch before it opens), both content revisions and both excerpts, for
  the life of the service, up to 4,096 answers; past that the oldest are
  dropped and asked, and billed, again when needed. A reread asks nothing
  again, and a new revision or another pull request asks again. A request
  that may have reached TypeSafe without an answer (a timeout, a broken
  connection, a server error, an answer that fails its checks, or a caller
  that gave up) isn't sent again for that pair for 10 minutes.
- **Fallback.** Off, out of scope, or with TypeSafe failing, the call returns
  no suggestions and the worker reconciles every finding by hand, as before.
- **Never more than a suggestion.** It never drops, merges, re-rates or
  resolves a finding or a thread, a suggestion is not evidence that a fix
  shipped, and the review verdict and the merge checks don't read it.

Each call that reaches TypeSafe is counted under the rubric
`review-duplicates-1` and is billed. The labeled comparison in
`tests/all/review_duplicates.rs` checks the shortlist and holds against the
review loop's current hand merge; see the pull request that added it for the
numbers and what each measures.
[ADR 0084](https://github.com/OttoOps/inspan/blob/main/docs/adr/0084-suggest-duplicate-review-findings-per-repository.md)
records the choice.

[Settings, TypeSafe (Jev)](board.md#the-typesafe-key) edits the section and
manages the key for you. It writes the key to `secrets/typesafe-api-key` in
the folder that holds `config.json`, makes that folder readable only by you
(mode 0700) and the file too (mode 0600), and points `apiKey` at the file when
no reference is set yet. On Windows it sets no ACL, so the file gets the
config folder's access. It refuses a `secrets` folder that is a link, and it
leaves a key in an environment variable or in any other file alone.

### Board decisions

`decisions.provider` picks the model that answers the board's bounded
questions, such as whether some activity needs you, with no T3 thread. It
changes only which model the board asks. The `typesafe` section still governs
every TypeSafe call, and agents' `typesafe.ask` stays TypeSafe whatever this
is set to.

```json
{
  "decisions": {
    "provider": "typesafe",
    "activity": true
  }
}
```

| Key | Default | Does |
|---|---|---|
| `provider` | unset | Picks the board decision model: `off`, `typesafe` or `unridden`. When unset or `null`, follows `typesafe.enabled` (`typesafe` while `true`, `off` while `false`). |
| `activity` | `false` | Separate opt-in that classifies each eligible board progress note into a current activity label (`implementation`, `testing`, `review`, `waiting for CI`, `addressing feedback`, or `unclear` to omit), and each eligible open wait into a [wait reason](#wait-reasons). Off by default, even when `typesafe.enabled` is `true`. |
| `replies` | `false` | Separate opt-in that checks a free-text card reply before it answers a card or relaunches a finished ticket, as [Ambiguous card replies](board.md#ambiguous-card-replies) describes. Off by default, even when `typesafe.enabled` is `true`. |
| `ask` | `false` | Separate opt-in that answers common read-only [Ask](board.md#settings) questions from the board's own data, with no T3 thread. See [Local Ask answers](#local-ask-answers). Off by default, even when `typesafe.enabled` is `true`. |
| `launch` | `false` | Separate opt-in that asks the provider which project a Launch line names before the line goes to the board model's thread. Off by default, even when `typesafe.enabled` is `true`. See [Launch suggestions](#launch-suggestions). |
| `glance` | `false` | Separate opt-in that asks the provider what kind of work a new issue is, what a free-text card wants from you, and which words name a long title. The answers change only what the page shows. Off by default, even when `typesafe.enabled` is `true`. See [Glance judgments](#glance-judgments). |

| Provider | Does |
|---|---|
| `off` | The board asks no model. A board feature uses its own rules. |
| `typesafe` | The board asks TypeSafe's Jev model with the `typesafe` section's key, host and timeout. It needs `typesafe.enabled`, and without it each question fails with `disabled`. It doesn't need `typesafe.sandbox`. |
| `unridden` | The board asks a local Sidepull model on the machine that runs inspan, through the worker inspan [installs](#installing-sidepull) and [runs](#running-sidepull). It never reads or sends the TypeSafe key. A question it can't answer in time fails with `unavailable`, `busy`, `timeout`, `stale` or `unsupported`, the feature uses its own rules, and nothing is sent to TypeSafe in its place. |

When you enable `decisions.replies`, each check sends the provider only the
card's short ask (up to 300 characters), the answers its buttons show, and the
reply (up to 2,000 characters), all redacted, including credentials typed
into the text. Text with a credential field such as `password:`,
`**API key:**` or `API_TOKEN=`, a key block, or a credential word on the same
line as an opaque value or a UUID (up to 40 characters before the value, or 30
after it) is never sent, and the board uses its own rules for it. This is a
short list of common shapes, not a guarantee: don't paste credentials into a
card reply. Inspan never logs the reply or the ask. A check gives the provider
850 ms and waits no more than 1.25 seconds, outside every workflow lock. When the check is off, has no active provider, fails or runs out of time, the
board uses its own rules, as it does with the setting off.

When you enable `decisions.activity`, the board checks **all retained progress
notes**, including notes from closed tickets and notes older than the Activity
feed. It checks again at HTTP or stdio startup and when the effective decision
settings change. With Hosted selected, this can send many billable requests to TypeSafe.
Each request contains a redacted excerpt of up to 400 characters. Inspan skips
generated notices, structured events and notes outside the board, and never
logs the excerpt.

Inspan records whether each note belongs to the board when it saves the
message. Closing a worker or moving its ticket leaves that record intact.
On upgrade, Inspan uses the note’s original destination even if its
worker has since moved or joined another ticket. It checks for a message
the ticket sent to the board after joining and before the worker’s note,
or for the worker’s first binding to that board ticket. For a moved ticket,
Inspan checks the original ticket’s messages against the join sequence
preserved by the move. It skips older worker notes when a later binding
makes the previous membership interval uncertain. After upgrade, the
database records membership even for notes saved by an older process
that still shares the store.

Inspan classifies notes in the background, newest first, with up to four
hosted requests or one local request at a time. Each note keeps its own result.
The board reuses completed decisions, including unclear answers, for the same
message handle, provider, model version, weights and rubric. It remembers the
last version returned for a model alias at that host. When a new answer
reveals that the alias has moved, the board finishes the outstanding work
and requests missing decisions using the resolved model version. These
requests pin that version so they cannot trigger another alias change.
Before each hosted attempt, including a retry, it checks that the saved
settings still allow that provider and model. A timeout or provider error
leaves the note eligible for the next check. Replacing a managed TypeSafe
key in Settings also retries missing hosted decisions.

When several processes share a store, enable local activity labels on the
process running the worker. Both HTTP and stdio worker owners check for
new board notes saved by their peers. Refreshing the board or opening
another browser never starts a check.

Only the latest message can supply the ticket's current label. A late answer
can label an older note in Activity without changing the ticket. When disabled,
unclear or unavailable, the label stays blank. Note storage, wakes, workflow
state, ordering and capacity are independent of classification.

#### Wait reasons

With `decisions.activity` on, inspan also asks the provider why a quiet
ticket waits when the only explanation it has is free text. A wait is the
name a ticket on the board, or one of its open workers, gave a wait it
opened, usually in its own words with `wf.gate({ open: "..." })`. Inspan
asks about a ticket's waits only while all of these hold:

- T3 Code last reported the ticket and its open workers idle, and no read
  has failed since.
- The ticket has no open card, and nothing on it is paused.
- No pull request is ready to merge once its checks pass, sits in a merge
  queue, or is still running its checks.
- No wait on the ticket or its workers is a protocol wait such as `merge`,
  `review`, `user`, `epic_run`, `delivery:...` or `relay:...`.

Inspan stores a wait's words joined by underscores, which hides where a
credential starts and ends, so it sends a wait whole or not at all. It
withholds any wait that the redaction used for activity excerpts would
change, such as one with a credential field, a URL query or a configured
secret, and any wait that holds the start of a known credential, such as
`ghp_` or `sk-`. That list covers common shapes and will miss others, so
keep credentials out of a wait.

The provider picks one reason from `external approval`, `missing input`,
`CI` and `review`, or answers `unclear`. Each request contains only the
wait's own words, with a link's label in place of the link and long opaque
tokens replaced, cut to 200 characters.
It never contains the ticket's name, its thread or any other board data,
and inspan never logs it. With `unridden`, a wait always goes over the
standard local route, even when
[`preparedActivity`](#prepared-activity) is on.

Only the HTTP board server asks. It looks at the open waits every 5
seconds and sends up to four hosted wait requests at a time, beside the
activity labels' own four. With `unridden`, the local model answers one
request at a time across both. Refreshing the board or opening another
browser never starts a check.
While a wait stays open, inspan asks about its words once, and asks again
when the words change. A wait that closes and opens again with the same
words may keep its answer or be asked about again. Answers live in memory
for the provider, model and rubric that gave them, so after a restart or a
change to the decision settings, inspan asks about each open wait once
more.

Inspan checks that the wait is still eligible just before it sends, again
before each hosted retry, and with `unridden` again once the local model is
free to answer. It drops an answer that arrives after its wait changed or
closed, after the settings changed, or once the wait stopped being
eligible, and asks again if the wait becomes eligible. An unsure, unclear,
timed-out or failed answer leaves the board's own text in place, and inspan
does not ask again for that wait until it restarts or the settings change.
With `unridden` selected and the model not installed, nothing is asked and
nothing goes to TypeSafe.

[Glance](board.md#glance) shows a sure answer beside the idle fact as an
inferred reason. The board's state, counts, priority, health, snoozes,
routing and actions never depend on it.

#### Glance judgments

When `decisions.glance` is `true` and a provider is active, inspan asks the
provider three kinds of question about words already on the board:

| Asked about | Question | Answers |
|---|---|---|
| The title of each new issue that is open and not dismissed | What kind of work is it? | `broken`, `experience` or `upkeep` |
| The short ask of each open card you answer in your own words | What does it want from you? | `approve`, `choose`, `provide` or `unblock` |
| Each title longer than 28 characters | Which words name the work? | One of up to 8 phrases copied from the title |

Every question also has the answer `unclear`. Inspan doesn't ask about a card
whose kind or buttons already say what it wants, such as a merge, an
approval, a launch offer or a card with options.

The titles are the initiatives in the flow view, the open tickets, the open
issues that block another open issue, and the new issues, up to 200 in that
order. Inspan reads nothing from GitHub for this. It knows the flow view's
titles once a page has loaded the view since inspan started.

Inspan picks the phrases itself. It drops a leading `Epic:` or a prefix such
as `feat(x):`, then splits the title at punctuation and at joining words such
as `for`, `with` and `after`. A phrase has 1 to 6 words and at most 32
characters. The provider chooses among the keys `c1`, `c2` and so on, and
inspan looks up the phrase for the key, so a name never holds a word that
isn't in the title. A title with fewer than two phrases isn't asked about.

Each request holds one title or one ask, the fixed question, and for a title
its phrases. It holds no other text from the board, no issue number and no
thread. The text is cut to 300 characters, and long opaque tokens are
replaced. Text goes whole or not at all: inspan never sends text that its
redaction would change, such as text with a configured secret or a URL query,
text with a credential field such as `password:`, or text that holds the
start of a known credential, such as `ghp_` or `sk-`. That list covers common
shapes and will miss others, so keep credentials out of titles and asks.
Inspan never logs the text.

Only the HTTP board server asks. It looks for new text every 5 seconds and
sends up to four hosted requests at a time, beside the activity labels' and
wait reasons' own four each. With `unridden`, the local model answers one
request at a time across all of them. A Glance request starts only when no
activity label or wait reason is queued. A card reply, an Ask question or a
Launch line that arrives while the local model answers one waits for it, within its own
time limit. Refreshing the board or opening another browser never starts a
request.

Inspan asks about each text once and keeps the answer in memory for the
provider, model and question that gave it. It asks again after a restart,
after a change to the provider, model or its settings, after you replace a
managed TypeSafe key, and after the local model is installed, switched or
started from Settings. Text that changes or leaves the board loses its
answer, and is asked about again if it comes back. A timeout or an error is not
retried until one of the events above, even if the text comes back. With
Hosted selected, each of these requests can be billed.

Inspan checks the saved settings just before each request and checks the
settings and the text again before it keeps an answer. An unsure or `unclear`
answer counts as no answer, and the page shows what it would show with the
setting off. With `unridden` selected and no model installed, nothing is
asked and nothing goes to TypeSafe.

The page uses the answers in three places. Triage groups reports by kind. The
reply button on a card says what to send, such as **Reply with a yes or no**.
A long title that has no topic of its own, such as `Search: ...`, shows its
short name instead, with the whole title in the tooltip.

The answers reach the page in the `sense` field of the board state, which is
absent when there is nothing to show. Counts, status, order, health, wakes,
routing and capacity never depend on it.

#### Launch suggestions

When `decisions.launch` is `true` and a provider is active, Launch asks the
provider about the free-text lines that would otherwise go to the
board model's Launch [scratch thread](board.md#what-the-page-shows). It asks
only about a line that names exactly one issue number, as `issue 380` or
`#380`, and has no answer typed under a question. A line with another digit,
a path, URL, host or address (`/`, `\`, `@`, or a dotted name such as
`corp.example`), a word or sign that joins two requests (`and`, `or`, `plus`,
`also`, `both`, `then`, `&`, `+`, `;`), a dash that does not join two words, a comma
anywhere but right before the issue reference (as in
`the mobile one, issue 380`),
more than one comma, a second sentence, the word `issues`, or more than 200
characters goes to the thread. Inspan works out the issue number itself, and
the model can't change it.

Inspan lists every project and tracker pair that can take a number: each
active T3 project with a git remote, and each
[`trackers.jira`](#trackers) key. When there are more than 8, the lines go
to the thread. Each pair gets an opaque id (`c1`, `c2`, ...), its tracker
kind (`github`, `gitlab` or `jira`), and its aliases: the project's title,
the last part of its repository path, and the Jira key. A title that is
only the project's id is left out, and so is an alias that holds a path,
host or address, names any active project's id, a pair's host or repository
path, a host in [`trackers.hosts`](#trackers), or a Jira site, or that
another pair also has. When a pair is left with no alias, or a line names
one of those identifiers, or an alias that two pairs share outside a longer
alias of one pair, the line goes to the thread. A project whose git origin
can't be read now still counts: with T3's record of a GitHub repository it
is offered, and an answer naming it is treated as `none`; without one, its
title counts as an alias another project shares. A Jira key with no site
is offered the same way, and an answer naming it is treated as `none`,
since its issue can't be pinned to a site.

The request holds each line with its number replaced by `<number>`, and the
pairs' ids, tracker kinds and aliases. Project ids, repository paths, hosts,
Jira sites, issue references and the number never leave the machine. One
launch asks one question set. The client may resend it after a rate-limit
or overload reply, as it does for every TypeSafe call. Listing the pairs and
the answer together take at most 5 seconds from when the suggestion step
starts, and the request also stops at the `typesafe` section's timeout.

The provider answers each line with one id or `none`. An id with a
confidence of at least 0.6 becomes the line's question in Launch results,
such as `Jev suggests Mobile Client for issue 380. Launch it there?`, with
one button for the exact project and issue. Nothing launches until you press
it. When you do, inspan checks that this suggestion was offered in the last
hour, and that the same project id still takes the same issue from the same
repository or Jira site, read the same way. Then it launches that exact
project, by id, and a Jira issue on the site it checked, with the same
duplicate check and ticket cap as a typed reference. If the settings change
while it launches, it stops instead of routing again. Just before it reserves
the ticket, and again as it reserves it, inspan reads that repository and
Jira site once more, and launches nothing if either changed since the check.
After a
restart, or an hour, the button asks you to send the line again. Dismissing
the question launches nothing.

Any other line, and every line when the answer is `none`, unsure, invalid,
late or an error, goes to the board model's thread as before, keeping its
order and the batch's retry. A batch the thread already holds is followed
there, with no new request. When you send a batch again while the thread
still holds its other lines, Launch shows the same suggestions again and
asks nothing new, even when the setting was turned off in between. Two
submissions of the same batch at once take turns, so the second gets the
first one's answer, and while the setting stays on, a batch whose lines all
got a suggestion shows the same suggestions again for 30 seconds. A
suggestion that fails either check is forgotten, so sending the line again
asks afresh. When the rest of its batch is still with the thread, sending the
batch again keeps following that thread and shows an error for that line,
which you then send on its own. Before it sends, inspan checks the saved settings again,
and sends nothing when they changed. A launch whose lines all get a
suggestion starts no thread.

Inspan never logs the line. It keeps counts in memory of the launches that
asked, the launches that started no thread, the suggestions, the `none` and
unsure answers, invalid answers, errors and timeouts, and the time from the
launch that made each suggestion to that suggestion's first confirmation. It
logs each launch's counts and each confirmation's time at debug level. With the setting off, Launch works as
before and makes no request.

With `provider` unset or `null`, the board follows `typesafe.enabled`:
`typesafe` while it is `true`, `off` while it is `false`, and
`inspan config get decisions.provider` prints the provider that gives. To
keep the board off while TypeSafe is on for agents, set `off`. So a config from before this setting
keeps its behavior, and a fresh install starts at `off`, with no requests and
no downloads. A change applies on save, with no restart. Inspan refuses any
other value. Each answer is recorded with its provider, model, weights and
the version of the feature's questions, and never its content.
[ADR 0073](https://github.com/OttoOps/inspan/blob/main/docs/adr/0073-pick-one-board-decision-provider-with-no-hosted-fallback.md)
records the choice. Settings edits it under **Decisions**.

#### Local Ask answers

With `decisions.ask` on, the Ask box answers three kinds of question from the
board's own data, with no T3 thread:

- what needs you: the open decision cards, with a count of snoozed ones. A
  ticket that watches its epic's flow run, with no open card, is listed as
  watching its run and never as waiting on you, and a paused one as paused.
  The answer doesn't say whether the run itself is paused.
- which pull requests have failing checks: the open pull requests of open
  tickets, their workers and standalone pull requests whose checks failed at
  the last successful read. Checks means the board's check state, which can
  leave out optional checks when the base branch requires others, and the
  answer says so. A pull request inspan
  has never read checks for is listed as unknown, never as passing. The answer
  gives the age of the oldest successful read among the pull requests it
  covers, so a read that keeps failing, such as one without permission, shows
  its real age, and it says the answer may be out of date when that is more
  than twice `board.reconcileIdleMinutes` (at least 30 minutes) ago. With
  `board.reconcileIdleMinutes` at 0, inspan reads no checks and says so.
- how much room you have: free ticket slots and free active-work slots,
  apart, from the same numbers as the board.

The question may name one repository or project the board knows, such as
"what needs me in widgets?". A project scope covers only that project, not
other projects on its repository. When a project has its repository's name
and shares the repository with other projects, say "project" or "repo". inspan sends the decision provider only the
question and a fixed list of these question kinds and scopes, never board
data, and never logs the question. The answer is built in inspan, recorded in
Ask history as answered, with no thread link, and settles like any other
answer. It starts no launch, pool pick, poll or dispatch.

Anything else goes down the usual thread path once: a request to do something
(a question that says retry, rerun, merge, close or another action word, even
beside a read, such as "show failing PRs and retry them", or a sentence or
"and"/"then" clause that doesn't read as a question, such as "please start a
fresh CI run"), a question about anything else or several things, an
uncertain or failed classification, a scope that names no known repository or
project, several of them ("widgets or gizmo"), or one negated ("outside
widgets"), a
capacity question scoped to one repository (the caps are board-wide), or a
provider that is `off` or TypeSafe disabled.
[ADR 0083](https://github.com/OttoOps/inspan/blob/main/docs/adr/0083-answer-common-ask-questions-from-board-data.md)

#### Installing Sidepull

Inspan installs Sidepull itself, on the machine that runs inspan. It needs no
TypeSafe account, checkout or terminal command: in Settings, under
**Decisions**, pick **Local (Sidepull)** as the provider, then use
[Local model (Sidepull)](board.md#local-model-sidepull) to download and
install a model, start the worker, test it, and save the settings. Scripts can
use the [Settings API](board.md#sidepull-install) instead. Pick one of these
models:

Sidepull was called Unridden. Its config keys, the `unridden` provider
value, the `unridden` folder and installed models keep their old names, so
existing settings and installs keep working.

| Model | Download | License | Needs |
|---|---|---|---|
| Gemma 4 E4B (`e4b`) | about 5.13 GB | Apache-2.0 | The smaller, faster option. On Linux, an NVIDIA GPU or, slowly, the CPU. On a Mac, the Apple GPU with about 6 GiB of memory left free |
| Gemma 4 26B-A4B (`26b-a4b`) | about 17 GB | Apache-2.0 | The more accurate option. On Linux, about 18 GiB of free GPU memory or, slowly, the CPU. On a Mac, the Apple GPU with about 18 GiB of memory left free |
| Muse Glimmer 1.5 30B (`glimmer-1.5-30b`) | 16.36 GB NVFP4 or 15.69 GB UD-Q4_K_XL | Apache-2.0 | NVFP4 on a supported Blackwell GPU. UD-Q4_K_XL on other supported GPUs, Apple Silicon or CPU |

Each server has its own pinned Sidepull release:

| Server | When it runs | Sidepull release | The first install fetches |
|---|---|---|---|
| `linked` | The default on Unix | The one this Inspan links, shown as **Required** in [Components & updates](components.md). It moves with Inspan | The native worker bundle for this machine and the model weights |
| `python` | `decisions.unridden.server` is `"python"`, or the build has no linked provider, such as `--no-default-features` | Always 0.6.1 | The same, plus Sidepull's source archive, `uv` 0.13.13, CPython 3.12 and the API's Python dependencies |

Install, **Repair runtime**, updates and the checks before each start all use
the pins of the selected server, and Settings shows that server's release.

Sidepull publishes its worker for two platforms, and inspan installs on either:

- **Linux x86-64**, with glibc 2.39 or newer and OpenMP's `libgomp.so.1`.
  For a supported GPU, Inspan picks the `cuda13` worker with NVIDIA driver
  580.65 or newer and `cuda12` with 525.60 or newer. The CUDA workers support
  compute capabilities 8.0, 8.6, 8.9, 9.0 and 12.0. In `auto` mode an install
  picks the CPU worker when the driver or first GPU is missing or unsupported.
  The largest worker is about 849 MB.
- **macOS on Apple Silicon** (`macos-arm64`), with macOS 14 or newer. Inspan
  picks the `metal` worker, about 5.6 MB, and on the legacy `python` server
  path also the `aarch64-apple-darwin` build of `uv`. It runs no `nvidia-smi`
  and needs no OpenMP there. An Intel Mac is refused, and so is an x86-64
  inspan running under Rosetta on an Apple Silicon Mac: install the
  `aarch64-apple-darwin` build of inspan instead.

If a release lacks something the selected server needs on this machine,
inspan refuses the install before it downloads or replaces anything. When the
other server runs there, the message names the `decisions.unridden.server`
value that selects it.

A model can come in more than one quant, such as NVFP4 and UD-Q4_K_XL. Inspan
picks the first quant, in the order the model lists them, that the worker's
device can run. Under the CUDA worker, that device is the GPU
`decisions.unridden.device` names, or the first one `nvidia-smi` lists for
`auto`, as long as the worker was built for it. Under the `metal` worker it is
the Apple GPU, and in every other case it is the CPU. NVFP4 needs a GPU with
compute capability 10.0 or newer under the CUDA worker. The pinned workers
include 12.0 (RTX 50 series) and omit 10.0. A 10.0 device therefore gets the
CPU worker in `auto` mode. Glimmer uses UD-Q4_K_XL there and with `device: "cpu"`.
[#1407](https://github.com/OttoOps/inspan/issues/1407) tracks adding 10.0
once a Sidepull release builds it.
If you name a GPU by index or UUID and Inspan cannot use it, install and
repair stop before replacing the runtime. If you switch an installed CUDA
worker back to `auto`, the first GPU must be usable. Otherwise, select a
supported GPU, choose `cpu` with a compatible quant, or repair the runtime
to install a CPU worker. Before replacing CUDA with a CPU worker in `auto`
mode, Inspan checks again. If CUDA is available again, the install stops
and keeps the previous runtime. When the selected device cannot run the
active quant, repair makes the requested model active, even if it reuses
the existing worker bundle. If the replacement model cannot fit under
the service's CPU memory limit, repair stops before replacing anything.
A device or context-size change can stop an install or activation. Retry
after the settings settle. When the device changes during startup, Inspan
retries once with the new settings. A second change leaves the worker
idle so the next Activity request can start it.

The Settings quant picker lets you install another
compatible quant. Reinstalling keeps the current quant if the device can run it. Inspan refuses a quant the device
can't run before it downloads anything, again before the new files replace the
installed quant, when you make the model active, and when it starts the worker.
Activation checks the installed worker when it is current. If the runtime
needs repair, activation checks the worker the installer would select for
the configured device. Startup always checks the installed worker.
[ADR 0086](https://github.com/OttoOps/inspan/blob/main/docs/adr/0086-select-an-unridden-quant-by-the-workers-hardware.md)
records how inspan picks a quant. Both Gemma models use UD-Q4_K_XL.

On any other machine inspan refuses the install and says why before it
downloads anything, and it uses no hosted model in its place. It also checks
the free space before it downloads anything, and refuses when it can't read
the free space, the glibc version, whether `libgomp.so.1` is there, or the
macOS version. On a Mac the free space is what APFS reports this user can
write, which leaves out purgeable space, so emptying the Trash or freeing
purgeable space can make room.

On a Mac the model runs in the memory it shares with macOS and your apps.
Sidepull measured how much the two Gemma models take on an M4 Pro, with the GPU at
the default 2048-token context: leave about 6 GiB free for E4B and about
18 GiB for 26B-A4B. Inspan keeps 8 GiB more for macOS and your apps, so it
installs E4B on a Mac with at least 14 GiB of memory and 26B-A4B on one with
at least 26 GiB. Glimmer raised wired memory by about 14.3 GiB on the same
Mac, so Inspan leaves 16 GiB free for it and installs it on a Mac with at
least 24 GiB.
Settings shows each model's figure beside the Mac's memory,
and on a Mac short of memory it disables the model that won't fit and names
the one that does: a 24 GB Mac gets E4B or Glimmer, but not 26B-A4B. Close other large apps if the Mac starts to swap. A larger `contextTokens` needs more memory
than these figures, and inspan doesn't check it on a Mac.

- **Pinned and verified.** Each download has a URL, size and sha256 built
  into inspan, and inspan checks it before anything uses it. On the legacy
  `python` server path, Python and its packages come from the hashes that `uv`
  and Sidepull's `uv.lock` pin, and nothing is compiled. Inspan deletes a file
  that fails its check.
- **Reuse and retry.** A repeated install fetches nothing. An interrupted
  download keeps what arrived, and a retry resumes it. A successful install
  deletes the archives it used, so a repair reuses archives only when the
  verified ones are already in `unridden/downloads`, left by a failed or
  cancelled job or copied there under their SHA-256 names. On the default
  `linked` server those are the worker bundle and the model files, and a
  repair with all of them cached needs no network. On the legacy `python`
  server path, `uv` still builds the environment and can download CPython and
  packages itself unless its own cache has them. A cancelled or failed install
  leaves the last working runtime and models in place.
- **Worker file check.** Each start compares the worker's executable and
  build metadata with the ones this inspan pins for the selected server. If
  they differ, inspan marks the runtime as rejected with a `rejected` file in
  its folder and won't start it, even after a restart. **Repair runtime**,
  installing the model again or an inspan update builds a new runtime and
  keeps the verified model files. A file that can't be read isn't a mismatch:
  that start fails, the runtime stays installed, and the next start checks it
  again.
- **Switching servers.** Inspan keeps one runtime, and one with a Python
  environment serves both servers while they use the same Sidepull release.
  In every other case Settings marks the runtime as not ready after you change
  `decisions.unridden.server`, and **Repair runtime** fetches the new server's
  files. Restarting the service also fetches them after a change from `python` to
  a newer `linked` release. The repair keeps the model files, the active model
  and your settings. If it fails, set the old value again and Local works as before. A runtime
  installed for `linked` has no Python environment, so a switch to `python`
  needs a repair even when both use the same release.
- **Upgrades.** [Components & updates](components.md) shows the installed
  worker and the version required by Inspan. With a model selected, the
  updater stages the matching runtime, keeps compatible weights and
  checks a local decision before retiring the previous pair. A stopped
  worker is checked on its next requested start, and Inspan can update again
  before that. When the update ends,
  Inspan deletes the runtime it no longer uses. When an updater older than
  v1.10.0 or a manual install skipped this, the service
  [prepares the runtime when it starts](components.md#after-an-update-that-skipped-local).
  An update that only moves the linked server's release downloads nothing for the `python`
  server, which keeps its runtime. There are two exceptions: the installed
  worker's files changed, or the machine now picks another worker, for example
  CUDA 13 after a driver upgrade. The update then rebuilds the Python runtime
  from the 0.6.1 files. If you installed with
  `python` and now use `linked`, the first update to a newer linked release
  stages that release's worker, without Python.
- **Downgrades.** To return to an Inspan release that uses Sidepull 0.5.0,
  first select an installed Gemma model. Remove `preparedActivity` and `server`
  from `decisions.unridden` even if they hold their defaults. Older versions
  reject those keys. An older release that can't prepare the runtime itself
  installs without that step. After switching versions, run **Repair
  runtime** in Settings so the older release provisions its Python runtime.
  Going back to any other release that links a different Sidepull can leave
  the `linked` runtime not ready. **Repair runtime** fixes that and keeps the
  model files. The `python` runtime needs no repair when that release also
  runs it on Sidepull 0.6.1.
- **Active model.** You can install all three models. The first becomes
  active. Installing another keeps the current selection while it is usable.
  `PUT /api/settings/unridden/active` switches it. If the active model's file is gone, changed or behind a newer pin, no model is
  active, and the next one you install becomes active.
- **Where.** Everything lives in the `unridden` folder of inspan's
  [state directory](#state), with an `install.json` that records
  what inspan installed.
- **Removing.** Removing a model deletes the file inspan recorded, as long as
  it is unchanged since inspan wrote it or still matches its sha256. Removing
  Sidepull deletes the runtime folders and everything in them, downloads
  finished or not, staging folders, each recorded model unchanged since
  inspan wrote it, a file at a model's name whose bytes match its pin, the
  record, and, in each run folder inspan made for the worker there or in the
  system's temporary folder, the socket and the log, then the folder once
  empty. That run-folder cleanup is best effort: a socket or log inspan
  cannot delete stays behind, and the removal still succeeds. On a clean install
  with no extra files, no symlinked `models` folder, and no run artifact that
  inspan cannot delete, it leaves the `unridden` folder with only its two empty
  lock files, `.install.json.inspan-lock` and `.worker.inspan-lock`, which the
  next install reuses. Neither touches
  any other file inspan didn't write, and an install stops, without overwriting it, when such a file
  sits where its weights go. If a removal fails, repeating it finishes the
  job. If `install.json` is damaged, installing, switching and removing a
  model stop with an error and leave the folder as it is, and removing
  Sidepull clears inspan's files so that a new install can start over. Keep
  every folder inside `unridden` on the same disk, and make only `models` a
  link if you want one elsewhere: an install refuses otherwise.

[Local model install checks](unridden-checks.md) has the measured install
times, start times, latency and memory for both Gemma models on an RTX 5090 and an
M4 Pro Mac. It also records the Glimmer release checks.
[ADR 0076](https://github.com/OttoOps/inspan/blob/main/docs/adr/0076-install-unridden-from-pinned-digests-into-one-managed-folder.md)
records how the install is pinned and laid out,
[ADR 0110](https://github.com/OttoOps/inspan/blob/main/docs/adr/0110-pin-the-python-server-to-its-own-sidepull-release.md)
why each server has its own release, and
[ADR 0081](https://github.com/OttoOps/inspan/blob/main/docs/adr/0081-run-unridden-on-apple-silicon-macs-with-the-metal-worker.md)
how it runs on a Mac.

#### Running Sidepull

Once a model is installed, inspan runs Sidepull's decision worker itself, on
the machine that runs inspan. It starts one worker process for the active
model, talks to it over a Unix socket that only your user can open, and stops
only that process. On linked Unix builds with the default
`decisions.unridden.server: "linked"`, inspan starts every installed model
through `inspan sidepull-worker` (its linked Rust server over the native worker
binary) with no Python environment. On builds without the linked provider or
when `decisions.unridden.server` is `"python"`, inspan runs the legacy Sidepull
0.6.1 Python server (`venv/bin/python -m unridden.api.cli serve`). Either path
serves Sidepull's v1 decision API, never its experimental snapshot routes.
The native process appears as `sidepull-worker` even for the pinned 0.6.1
bundle. If your launcher checks the hidden command name, allow
`inspan sidepull-worker` before upgrading. Inspan still accepts the old
`inspan unridden-worker` spelling for existing callers. Keep the existing
configuration keys, model IDs and install folder.

Settings shows the worker and starts, stops, unloads and tests it under
[Local model (Sidepull)](board.md#local-model-sidepull),
and the [worker routes](board.md#sidepull-worker) do the same for scripts.
Three board features ask it when `decisions.provider` is `"unridden"`:
activity labeling (`decisions.activity`), reply checks (`decisions.replies`)
and local Ask answers (`decisions.ask`).
Activity labels are kept under the installed model's weights, so after a
switch to another model the board shows only the labels that model gave. A
reply check that arrives while the worker is still starting fails with
`unavailable` at once, and the board answers that reply by its own rules.

- **Starting.** The first question after inspan starts, or after an unload,
  starts the worker in the background and fails with `unavailable` at once,
  so no question waits for the model to load. Activity labeling prepares the
  worker in the background and waits for startup before asking its first
  question. It leaves a stopped or failed worker alone.
  `POST /api/settings/unridden/worker/start` starts it on purpose. Loading can take
  minutes. On a Mac the Metal worker passes `--gpu`, without which Sidepull
  runs the Metal bundle on the CPU, and the first start on each Mac also
  compiles Metal's GPU kernels, which took about 14 seconds on an M4 Pro.
  That time counts against `startupTimeoutSecs`, never against a feature's
  question. The worker also applies `timeoutSecs` to inspan's first check,
  so on a Mac keep `timeoutSecs` at its default of 30, or at least 20. Before the worker answers anything, inspan checks that it answers
  choice, score and yes-or-no questions without generating text, reads its
  limits, and asks it a fixed made-up question to confirm that the weights it
  loaded match the installed model's pinned sha256. Both Gemma models report
  `local-gemma-unridden-v1`. Glimmer reports `local-muse-glimmer-unridden-v1`.
  Inspan checks the digest on every answer to distinguish models and quants.
  A worker that exits on its own, fails a check, or reports that its model
  backend stopped is stopped and stays
  down with its reason until you start it again. Sidepull ends the backend
  when a question outlasts the worker's own timeout, which can be after the
  feature gave up, so after a timeout inspan watches the worker's health
  until that timeout has passed. A start from Settings also checks the
  health of a worker that says it is ready, and restarts one whose backend
  stopped.
- **Answering.** The worker answers one question set at a time. A set the
  model can't take, such as a choice or score with more options than the
  model has labels, fails with `unsupported` before anything is sent. The
  token count depends on the model's tokenizer, so the worker checks the
  context itself, and a state too long for it fails with `unsupported` from
  the worker. An answer must cover exactly the questions asked, each with its
  own kind. While the worker is answering, foreground calls return `busy`
  immediately. Background Activity waits for its turn before starting its
  inference deadline. A caller gets `timeout` after `timeoutSecs` or the
  feature's shorter deadline. If the worker is still finishing that request,
  Activity keeps waiting for the worker to be free. Inspan drops an answer
  as `stale` if the model changed or restarted. The worker does not retry
  the request. Each answer is recorded under the `unridden` service with
  the weights' sha256 and the feature's rubric version.
- **Offline.** Running needs no network. Once a model is installed,
  decisions work with the machine offline, and Settings can start, test, stop
  and remove it offline too.
- **No fallback.** Local never falls back to Hosted. While no model is ready,
  or the worker can't answer, each question fails and the feature uses its
  own rules; nothing is sent to TypeSafe in its place.
- **Cleaning up.** **Remove** on a model card, or **Remove Sidepull**, in
  Settings deletes what inspan installed, as [Removing](#installing-sidepull)
  says. Picking another provider doesn't delete anything.
- **Switching, unloading and stopping.** `PUT /api/settings/unridden/active`
  makes another installed model active and restarts a running worker on it.
  If local labeling is enabled, installing the first model, switching
  models or starting the worker in Settings checks for missing labels.
  Background labeling waits for a worker test in progress to finish.
  An unload stops the worker to free its memory, and the next question starts
  it again. A stop keeps it stopped until a start. Removing the running model,
  or Sidepull, stops the worker first, and no worker starts until the files
  are gone. Installing a new runtime stops a worker on the old one before
  deleting it, and the next question starts one on the new runtime. Shutting
  inspan down stops the worker, and nothing starts it again until inspan
  restarts. A stop sends SIGTERM to the
  worker's process group, then SIGKILL after 10 seconds, and on Linux and
  macOS it returns only once every process in that group has exited. If the
  worker outlives SIGKILL by 10 seconds, the stop reports it gone, and inspan
  starts no other worker until it exits. Inspan learns that the worker exited
  from a pidfd on Linux and a kqueue on macOS, without reaping it, so its
  process group can't name anyone else's processes while inspan signals it.
  On Linux, the process inspan started is also sent SIGTERM if inspan dies.
  macOS has no such signal, so a worker whose inspan was killed keeps running
  and holding its lock until it exits. Restart the Mac to stop it.
  A start, stop, unload or switch runs to its end even if the request that
  asked for it is dropped.
- **One worker per folder.** A running worker holds a lock on the `unridden`
  folder, `.worker.inspan-lock`. The worker process holds it too, so the lock
  lasts until the worker exits even if inspan dies first. Sidepull starts its
  model backend without that descriptor, so while inspan runs it keeps the
  lock until every process in the worker's group has exited; if inspan dies
  first, only the worker's own process holds it. While it is held, a
  second inspan service on the same folder starts no worker, its removals
  answer `busy`, and no install or update deletes an old runtime, so nothing
  deletes files a worker uses. Inspan tries again when it next stops its
  worker or starts.
- **Memory.** On Linux the worker runs in inspan's service cgroup and shares
  its memory limit. The CPU worker keeps the weights in memory, so inspan
  refuses to start it on the CPU when the model file plus 1 GiB is over the
  lowest `memory.high` or `memory.max` of that cgroup and the ones above it.
  It counts the context too, at 256 KiB a token, so a `contextTokens` of
  131072 adds 32 GiB.
  The shipped systemd unit sets `MemoryHigh=1G` and `MemoryMax=1536M`, so
  running on the CPU needs a drop-in from `systemctl --user edit
  inspan.service` that raises both, such as `MemoryHigh=20G` and
  `MemoryMax=24G` for the 26B model. A GPU worker keeps the weights on the
  GPU. On a Mac there is no cgroup: the install's memory check above is the
  guard, and the worker's GPU memory comes out of the Mac's own.

`decisions.unridden` sets how inspan starts the worker. Each key applies at
the worker's next start:

```json
{
  "decisions": {
    "provider": "unridden",
    "unridden": {
      "device": "auto",
      "launcher": [],
      "timeoutSecs": 30,
      "startupTimeoutSecs": 600
    }
  }
}
```

| Key | Default | Does |
|---|---|---|
| `server` | `linked` | Which server runs over the native worker: `linked` (inspan's linked Rust `inspan sidepull-worker`, requiring no Python) or `python` (the legacy Sidepull 0.6.1 Python server). Builds without the linked provider (`--no-default-features` or Windows) always use `python` and log a warning if `linked` is set explicitly. A worker still running on the other server shows as unavailable in Settings, and the next start or question replaces it. When the new server's runtime needs **Repair runtime**, the next start or question stops the worker instead. A change during an install fails the install and replaces nothing. |
| `preparedActivity` | `false` | Opt into the rubric-first activity prompt on the `linked` server path with a compatible Glimmer worker. See [Prepared activity](#prepared-activity). |
| `device` | `auto` | Where the worker runs. `auto` uses the first GPU `nvidia-smi` lists for a CUDA worker, the Apple GPU for the `metal` worker, or the CPU for the `cpu` worker. On Linux, a GPU index as `nvidia-smi` lists it, such as `"1"`, or a GPU UUID picks another GPU, and inspan refuses to start on a GPU the installed worker wasn't built for. Those two forms name NVIDIA GPUs, so on a Mac inspan refuses to start with them and says to use `auto` or `cpu`. `cpu` runs the model on the CPU, slowly. Inspan passes the chosen NVIDIA GPU to the worker by its UUID in `CUDA_VISIBLE_DEVICES`, because `nvidia-smi`'s index and CUDA's device number can differ. |
| `launcher` | `[]` | Words put in front of the worker's command, such as a wrapper that queues GPU jobs on a shared machine: `["gpu-queue", "run", "--"]`. Inspan stops the wrapper and everything it starts together. |
| `contextTokens` | Sidepull's 2048 | The model's context, 256 to 131072 tokens. A longer one fits a longer state and uses more memory. |
| `threads` | 2 | CPU inference threads per worker, 1 to 256. Both servers pass this limit to Sidepull, including when the model runs on a GPU. Use a higher value only if you want to dedicate more CPU time to Local. |
| `timeoutSecs` | 30 | How long one question set may take, 1 to 600 seconds. A feature's own deadline can only shorten it. Like every key here it applies at the next start: until then inspan and the worker both keep the value the worker started with. |
| `startupTimeoutSecs` | 600 | How long loading and the first check may take, 10 to 3600 seconds. On a Mac this also covers the first start's Metal kernel compile, so keep it above about 60. |

The worker gets a cleared environment that keeps only `PATH`, `HOME`, `USER`,
`LOGNAME`, `LANG`, `LC_ALL`, `TMPDIR` and `XDG_RUNTIME_DIR`, plus the
variables that point CUDA at the device, and on the legacy `python` path the
variables that point Python at the runtime. On the `linked` path the worker
starts in the runtime's `worker` folder with no `PYTHON*` environment
variables; on the `python` path it starts in `source`. Each start
makes a new private folder under `unridden/run/` for the worker's socket and
its output, `worker.log` (mode 0600), or one under the temporary folder, then
`/tmp`, when that path is too long for a socket or, on a Mac, an ACL on
`unridden/run` or a folder above it grants anything (a deny-only ACL, like
the one on a home folder, grants nothing). Inspan resolves links in the
state path first and uses the resolved path for the socket, so every folder
it checks is one the socket path passes through. Inspan keeps a socket path to
100 bytes, under macOS's limit of 104 and Linux's of 108. On a Mac the
temporary folder sits deep under `/private/var/folders`, so a long state
directory there falls through to `/tmp`. Inspan uses one of those folders
only if it and every folder above it belong to root or your user and either
have the sticky bit or only their owner can write them, on a Mac carry no
ACL that grants anything, and only if the socket path there is short enough; otherwise the start fails and names the
folders, and `TMPDIR` can point at a shorter private one. Its folders there are named
after the `unridden` folder's real path, so services on different folders
never clear each other's. The next start removes the previous
folder, and removing Sidepull removes them all. Inspan clears only a real
folder this user owns with mode 0700, never a link.
[ADR 0077](https://github.com/OttoOps/inspan/blob/main/docs/adr/0077-supervise-one-unridden-worker-over-a-private-unix-socket.md)
records how inspan runs it.

#### Prepared activity

Inspan compiles the fixed activity and Ask questions once per local worker
([ADR 0087](https://github.com/OttoOps/inspan/blob/main/docs/adr/0087-prepare-local-decision-rubrics-per-worker.md)).
Each note or question still gets a new decision. The default worker receives
the same v1 request, with the same option order and size limits.

`decisions.unridden.preparedActivity` also allows a compatible worker to
reuse the model prefix for the six activity options. This requires local
decisions, activity labeling, the `linked` server path on a build linked with
the Rust library, and a Glimmer worker advertising `rubric-prefix-v1`. The
standard Linux and Apple Silicon builds include this support. Set
`decisions.unridden.preparedActivity` to `true` and start the installed Glimmer
worker. Gemma, Ask, reply checks and workers without that capability still run
through `inspan sidepull-worker` on the `linked` path, serving ordinary v1
decisions with no activity route and no capability requirement. A worker that
advertises the capability and starts in prepared mode, but fails to confirm it
at startup, is rejected.

The opt-in prompt puts the rubric before the redacted note and asks
Glimmer to distinguish work in progress from plans and completed work.
This can change probabilities. It keeps the normal abstention thresholds. Labels
are stored separately by layout and render day because the Glimmer template
includes the date. When the day turns, Inspan clears yesterday's badges
even if the worker is stopped. It relabels recent notes in the background
when the worker is ready, even if no new note arrives. A call that crosses midnight
is discarded and asked again under the new day. A new decision replaces
older days' labels for that note and rubric on the same worker configuration.
No note or answer becomes part of the reusable prefix.
Replacing the worker drops the handle. If only the prefix is evicted, the
worker keeps the handle and rebuilds the prefix on the next call. A change to
prepared mode takes effect on Start or when the next uncached activity
note needs the worker. No hosted service is called.

On Linux x86-64, Inspan raises the Glimmer child's soft stack limit to
64 MiB if it is lower, up to the existing hard limit. A custom launcher
that resets limits should restore that allowance before starting the
worker. A smaller stack can interrupt tokenization on long inputs.

On Unix, `cargo build --locked` links the Rust library by default
([ADR 0089](https://github.com/OttoOps/inspan/blob/main/docs/adr/0089-ship-the-glimmer-worker-with-inspan.md)).
Use `--no-default-features` to omit it. Building Inspan installs no model.
Run `tests/support/check-unridden.sh` from the Inspan repository to exercise
the linked provider with a synthetic CPU backend.

For a smoke test with an existing compatible bundle, set
`INSPAN_SMOKE_BIN` to a writable output file before running that check.
With `jq` installed, the check also saves the linked test executable there.
Keep the variable set and run
`tests/support/smoke-unridden.sh cpu <build.json> <model.gguf> <model-sha256>`.
Use `gpu` in place of `cpu` for an allocated GPU. No listener starts. The
test runs two synthetic notes through the activity handler, invalidates
the prefix and repeats both notes. It prints `INSPAN_PREPARED_OK` after
checking reuse, identical prompt hashes, logits and typed answers for
each note on cold and warm calls.

### Harness

| Key | Default | Does |
|---|---|---|
| `harness` | `t3code` | The agent harness the service drives. `t3code`, T3 Code, is the only one so far, and Inspan rejects any other value. It needs a [restart](#restart-only-keys). The shown config leaves it out while it holds the default. |

### Updates

| Key | Default | Does |
|---|---|---|
| `updateCheck` | `true` | Enable service release checks for Inspan, Sidepull and Drawbar, and the Inspan CLI notice. The CLI checks at most once a day. Turning this off also disconnects the release relay and hides the board offer. Explicit `inspan update` still works. See [Update](getting-started.md#update). |
| `updatePush` | `true` | When checks are enabled and the release source is the default, listen for announcements over HTTPS at `https://inspan-release.x8mzpth1zawyt.us-west-2.cs.amazonlightsail.com/releases/json`. The relay sees your public IP address. The service also checks about every 55 minutes, even with push on. |
| `autoUpdate` | `false` | Install new Inspan releases and their matching Local runtimes automatically. [Drawbar has a separate opt-in](components.md#choose-whether-to-use-drawbar). When a release check finds one, the service waits until no tool calls are running, installs it and restarts by itself. It tries each release once. Requires `updateCheck`; works with `updatePush` off. Also requires a signed-in `gh` with `attestation verify --source-ref --signer-workflow` support or access to the same checks through the GitHub App. Without it the board keeps the offer and says why. Saving either key as `false` cancels an update that is still waiting. Releases up to 1.0.0 refuse a config file with this key, so remove it before you go back to one. The board offers to turn it on [once](board.md#the-one-time-offer). See [Automatic updates](board.md#automatic-updates). |

### Upstreams

`upstreams` lists other MCP servers to wrap. It has its own page:
[Upstreams](upstreams.md). An HTTP upstream with an `http.oauth` section takes a
[browser sign-in](upstreams.md#browser-sign-in) with
`inspan upstream login <name>` in place of a token in the config.

## Environment

| Variable | Does |
|---|---|
| `INSPAN_CONFIG` | Path of the config file |
| `INSPAN_STATE_DIR` | State directory, same as `--state-dir` |
| `INSPAN_PORT` | Port for `serve`, `status`, `exec`, `search` and `upstream` (default `47731`) |
| `INSPAN_T3_BIN` | The `t3` binary used to mint pairing codes; see [Security model](security.md#t3-sign-in) |
| `INSPAN_TAILSCALE_BIN` | Override path to the `tailscale` CLI used by `board expose`, `board unexpose`, `doctor`, and Tailscale identity mode (otherwise discovered on `PATH`, in `/Applications/Tailscale.app` on macOS, or under `Program Files\Tailscale\tailscale.exe` on Windows/WSL) |
| `INSPAN_T3_ORIGIN` | T3's origin, when `server-runtime.json` has the wrong one. It must be loopback `http://` or `https://`; see [Security model](security.md#t3-sign-in) |
| `T3CODE_HOME` | T3's home directory (default `~/.t3`) |
| `INSPAN_TZ` | IANA time zone for times `wf` shows and the board API's preformatted time strings, such as `Europe/Berlin` (default: the host's system zone). The board itself shows times in the browser's zone. An unknown zone logs a warning and falls back to the system zone, or to UTC when the system zone cannot be read. |
| `INSPAN_NO_UPDATE_CHECK` | Any value but `0` or `false` turns the release checks off, like `updateCheck: false`, so nothing installs automatically either. `CI` does the same. |
| `INSPAN_GITHUB_APP` | No longer has an effect. `off` used to keep an agent session's `gh` and git on your own login; agent sessions now always use the [GitHub App](github-app.md#route-agents-through-the-app) when it is wired, and say so when the variable is set |
| `INSPAN_RELEASES_URL` | Where `inspan update` and the checks look for releases (default `https://github.com/OttoOps/inspan/releases`); https, or plain http on `127.0.0.1` or `localhost` only, and with no user name, password, query string or fragment in it. The installers read it too. |
| `INSPAN_SIDEPULL_RELEASES_URL` | Sidepull release discovery for the service. Uses the same URL rules as `INSPAN_RELEASES_URL`. With a custom Inspan source, set this separately to enable Sidepull discovery. Worker downloads still follow the compiled pins. |
| `INSPAN_DRAWBAR_RELEASES_URL` | Drawbar release discovery and downloads for the service. With a custom Inspan source, set this separately to enable Drawbar discovery. The release must still have the expected signed identity. |
| `RUST_LOG` | Log level |

## State

State lives in SQLite at `store.db` in the state directory above
(`--state-dir` or `INSPAN_STATE_DIR` override it). It holds the T3 session, `mem`
and `vars`, the workflow links and messages, the board's cards and feed, hashed
remote pairing tokens and browser sessions, pool member credits, limits and pick
history, and the cached T3 catalog for when T3 is down. Everything survives
restarts. Next to it, `update-check.json` holds the latest release the last
check found and when, and `auto-update.json` holds the releases
[automatic updates](board.md#automatic-updates) won't try again.

`upstream-oauth/` (mode `0700`) holds one `grant-<name>.json` (mode `0600`) for
each upstream you [signed in to](upstreams.md#browser-sign-in), with its tokens.
`inspan upstream logout <name>` deletes it. The `.lock` files beside it hold no data.
They keep two Inspan processes from renewing or changing a sign-in at once.

`github-app-tokens.json`, mode `0600`, holds the
[GitHub App](github-app.md) installation tokens and lookups that
`inspan github-app` cached, including owners found to have no installation
and which repositories an installation set to selected repositories can reach,
each for 15 minutes. `github-app-tokens.json.lock` keeps two commands from writing
it at once.
The `unridden` folder holds what [Installing Sidepull](#installing-sidepull)
puts there, and Settings' remove action deletes it.

On Linux and macOS the directory is `0700` and the database `0600`. On Windows
Inspan sets no ACL of its own: the store relies on the per-user ACL that
`%LOCALAPPDATA%` already carries, which grants access to you, SYSTEM and
Administrators, so a `--state-dir` outside your profile gets whatever its parent
grants.

Uninstalling (`install.sh --uninstall` or `install.ps1 -Uninstall`) keeps the
store. Delete the state directory to drop memory and links.
