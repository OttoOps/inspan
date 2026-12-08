---
status: accepted
date: 2026-12-07
---

# Ask gh for its commands and aliases

## Context and problem statement

The `gh` link in agent sessions (ADR 0030, ADR 0033) decides before `gh`
runs whether the agent App's token goes with the command. It matched the
command's first words against lists of canonical command names, so a
built-in alias such as `gh agent` for `gh agent-task` or `gh pr co` for
`gh pr checkout` never matched, and it sent every user alias from `gh`'s
`config.yml` to the user's login, because it did not know what an alias
expands to. A shell alias has to stay on the user's login, since it runs
another program with the token in its environment, but a plain alias such
as `pv: pr view` could use the App. Issue #626 asks the link to treat both
kinds of alias as the commands they stand for.

The link read alias keys with a hand YAML decoder. Its review left three
forms it decodes differently from `gh` (folded block keys, an indentation
indicator inside a quoted word, chomping of a trailing escaped newline), and
expanding aliases needs their values too, which take the same YAML forms.

## Decision drivers

- An alias routes exactly as the command `gh` runs for it.
- Any alias or command form the link cannot read keeps the user's login.
- A change to the user's aliases or extensions counts at the next call.
- A newer `gh` with more built-in aliases needs no inspan release.

## Considered options

1. Extend the hand decoder to values and to the open YAML forms, and keep a
   table of `gh`'s built-in aliases in inspan.
2. Read `config.yml` with a YAML parser, and keep the built-in alias table.
3. Ask the `gh` on `PATH`: `gh alias list` for the aliases, read with a YAML
   parser, and `gh reference` for the command tree with its built-in
   aliases and the aliases `gh` registered, on every routed call.
4. Option 3 with both answers cached for the session.

## Decision outcome

Chosen option 3.

- **Commands.** `gh reference` lists every visible command, its
  built-in aliases, each extension ("Extension NAME"), and each user alias
  `gh` registered, with "Alias for" or "Shell alias for" as its
  description. An extension, and an alias of one, keeps the user's login,
  since an older `gh` without a built-in command lets an extension take
  that command's name. A user alias that `gh` rejected,
  such as one under a runnable command or one that shadows a command, is
  missing from it. The link asks `gh reference` rather than
  `gh help reference` because an alias named `help` replaces `gh help`,
  while `gh` does not register an alias key `reference`. A one-word quoted key such
  as `'reference x'` still gets the name `reference`, which the probe
  order below covers. The link walks the command's leading words
  through this tree down to a command with no subcommands, and replaces
  each built-in alias with its command's name, so every later check sees
  canonical names. A built-in alias after an option keeps the user's
  login: the link does not know every option that takes a value, so the
  word may be that value, as `co` is in `gh pr --add-assignee co edit 3`,
  and renaming it would change the command `gh` runs.
- **Aliases.** `gh alias list` prints `gh`'s own view of the aliases: the
  config file `gh` uses, its default `co` alias, and the value it picks for
  a repeated key. The link reads it with `saphyr-parser`, a YAML 1.2 event
  parser, and refuses any document that is not one mapping of untagged
  scalars.
- **Expansion.** When the walk reaches an alias the reference lists, with
  no option before its name, the link expands it the way `gh` does: `$1`,
  `$2` and so on until no `$` is left, the remaining arguments appended,
  and the result split with `google/shlex` rules. The expanded command
  then goes through every routing rule. An alias of an alias is not
  followed: `gh` validates each alias against the commands registered
  before it, in map order, so it registers such an alias only some of the
  time.
- **Probe order.** The link reads `gh alias list` first, and stops with
  the user's login when a key can take the name `alias` or `reference`
  (one quoted word such as `'reference x'`), before it runs `gh reference`.
  Both probes share one 10-second deadline.
- **Dispatch.** When the App's token goes with a command, the link runs
  `gh` with the expanded, canonical arguments, not the ones it was given.
  `gh` reloads aliases and extensions when it starts, so running the alias
  by name could reach a different command than the one the link checked.
  If the system cannot start `gh` with them, such as an expansion past the
  argument size limit, the link runs the arguments it was given on the
  user's login, after one line on standard error.
- **Fail safe.** The command keeps the user's login for a shell alias, an
  alias of an alias, an alias of either kind after an option, an alias key that matches the command's words but
  that the walk did not expand, a command the walk cannot follow to a
  command with no subcommands (an empty or `-` word, which cobra skips, or
  an unknown word), two keys for one alias that expand differently, an
  expansion `gh` would refuse, an argument that is not UTF-8, and a
  reference or alias list the link cannot read or that `gh` fails to
  print, the last after one line on standard error.

Option 1 keeps a hand parser for a grammar with a test suite of its own and
re-derives facts `gh` already knows. Option 2 still has to find the config
file the way `gh` does and to know which aliases `gh` accepts, and a table
of built-in aliases goes stale with each `gh` release. Option 4 would save
about 30 ms per call, but a cached alias list or command tree goes stale
when the user edits an alias or installs an extension, and a stale entry
could send the App token to a shell alias or an extension.

### Consequences

- Good: built-in and plain aliases of routed commands use the App.
- Good: the three open YAML forms are gone with the hand decoder.
- Bad: each routed agent `gh` call starts two more `gh` processes, about
  30 ms one after the other, and a `gh` that hangs delays the call by up to
  10 seconds in all before it falls back.
- Bad: `gh` names an alias by its key's first word up to a space and does
  not check that name against its own commands, so a key such as
  `"'pr x'"` can take the name `pr`, and `"'alias x'"` the name of the
  probe `gh alias list` itself. The link refuses such a key in the alias
  list it read, but a shell alias that takes over `gh alias list` can
  print a list without it, and a key written to the config between the
  probes and launch can still take a command's name. The link does not
  defend against a hostile `gh` config: whoever can write it already runs
  code as the user, with the user's own `gh` login, the next time the user
  runs `gh`, through a shell alias that takes a command's name. The App
  token is no harder to reach, since any process of the user can mint it
  with `inspan github-app token`.
- Bad: the link depends on the text layout of `gh reference`. If a
  `gh` release changes it, agents' `gh` falls back to the user's login,
  with a warning on every call, until the parser follows.
- Bad: an alias whose name comes after an option, such as
  `gh -R OWNER/NAME pv` or `gh pr -R OWNER/NAME ls`, an alias of an alias, and a command with an
  unknown word or option value before its subcommand keep the user's
  login, though `gh` may run them.
- Neutral: a new runtime dependency, `saphyr-parser`.
