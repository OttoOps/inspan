# GitHub App for agents

Agent sessions call the GitHub API through `gh`, through Inspan's own `gh`
calls, and through git pushes. When they all sign in as one person, they
share that person's rate limit. A GitHub App installation has its own limit,
so `inspan github-app` mints installation tokens for agents to use instead.
[ADR 0029](https://github.com/OttoOps/inspan/blob/main/docs/adr/0029-agent-github-traffic-through-an-app.md)
records the decision, and
[ADR 0033](https://github.com/OttoOps/inspan/blob/main/docs/adr/0033-route-through-the-app-only-where-it-reaches-the-repository.md)
records how an installation set to selected repositories is handled.

This page covers registering the App, setting it up in the config, routing
agent sessions' `gh` and git through it, and the commands that mint tokens.

## Register the App

These steps need an owner of the OttoOps organization. Each one is done once.

1. **Create the App from the manifest.**
   [`github-app-manifest.json`](github-app-manifest.json) describes the App:
   no webhook, Contents, Pull requests and Issues read and write, and Checks,
   Statuses, Actions and Metadata read only. It has no Workflows permission,
   as [Rulesets that hold the App](#rulesets-that-hold-the-app) explains.
   GitHub takes a manifest only as a form post, so build a one-button page from it and open
   that page in a browser:

   ```sh
   python3 - docs/src/github-app-manifest.json > /tmp/agent-app.html <<'PY'
   import html, json, sys
   manifest = json.dumps(json.load(open(sys.argv[1])))
   print('<form method="post" action="https://github.com/organizations/OttoOps/settings/apps/new">'
         f'<input type="hidden" name="manifest" value="{html.escape(manifest)}">'
         '<button>Create the agent App</button></form>')
   PY
   ```

   Click the button, keep or change the App's name, and create it. GitHub
   then sends the browser to the repository page with `?code=...` in the
   address bar.

2. **Exchange the code for the App's credentials** within the hour. This
   saves the private key and prints the App's IDs, and writes nothing else to
   disk:

   ```sh
   umask 077
   mkdir -p ~/.config/inspan
   app=$(gh api -X POST /app-manifests/CODE/conversions)
   jq -r .pem <<<"$app" > ~/.config/inspan/agent-app.pem
   chmod 600 ~/.config/inspan/agent-app.pem
   jq '{id, client_id, slug}' <<<"$app"
   unset app
   ```

   Replace `CODE` with the code from the address bar. The key can live
   anywhere you choose, but keep it `chmod 600`.

3. **Install the App on OttoOps.** Open
   `https://github.com/apps/<slug>/installations/new`, pick OttoOps, and
   choose the repositories that agents work in. With **All repositories**,
   every repository the account owns goes through the App. With **Only
   select repositories**, agents' `gh` and git stop on the others, after
   one line that says to add the repository (see
   [Where the App cannot route](#route-agents-through-the-app)).

4. **Set the config**, with the client ID that step 2 printed:

   ```sh
   inspan config set githubApp '{"appId": "<client_id>", "privateKeyPath": "~/.config/inspan/agent-app.pem"}'
   ```

5. **Check it.** The installation's rate limit shows up in place of yours:

   ```sh
   GH_TOKEN=$(inspan github-app token --owner OttoOps) gh api rate_limit --jq .resources.core
   ```

6. **Route agents through it:**

   ```sh
   inspan github-app setup
   ```

   The installers run this too, whenever `githubApp` is set.
   [Route agents through the App](#route-agents-through-the-app) says what
   it changes.

[Configuration](config.md#github-app) describes the keys.

## Mint a token

```sh
inspan github-app token --owner OttoOps
inspan github-app token --repo OttoOps/inspan
inspan github-app token --repo OttoOps/inspan --read-only
```

`token` prints an installation token for the account that owns the
repositories, ready for `GH_TOKEN`. It looks up the installation for that
account, signs a short-lived App JWT, and trades the JWT for a token that
GitHub lets live for an hour. It exits 1 when the account has no installation
of the App or when minting fails. With `--repo`, it also exits 1 when the
installation is set to selected repositories and that repository is not one
of them. It always asks GitHub again, so it also records a repository newly
added to the selection.

`--read-only` mints a token that can only read: Actions, Checks, Contents,
Issues, Metadata, Pull requests and Statuses, each only where the
installation grants it.

`token` caches tokens in `github-app-tokens.json` in the
[state directory](config.md#state), with mode `0600`, and reuses a cached token
until 5 minutes before it expires, so a run of commands mints one token an hour
for each installation, and one read-only token beside it. With each token it keeps whether the installation
covers all of the account's repositories or only selected ones, and the
permissions the token holds, as GitHub reports them when the token is
minted. The cache also keeps each installation
lookup. When a cached installation stops answering because the App was
installed again, `token` looks the account up once more. Changing `appId`
starts a fresh cache.

The token appears only on `token`'s standard output and in the credential
helper's answer to git. Errors, warnings and logs never contain it. An error
shows GitHub's status and message, with anything shaped like a GitHub token
replaced by `<redacted>`.

## Route agents through the App

`inspan github-app setup` changes two things, and only agent sessions act on
them. An agent session is a process with `T3CODE_THREAD_ID` set, which T3
Code gives every agent it runs. Everywhere else, `gh` and git work as they did
before.

- **`gh`.** It adds a link named `gh` to `inspan` in the folder that holds
  `inspan`, usually `~/.local/bin`. Called as `gh`, `inspan` runs the next
  `gh` on `PATH`, with the same arguments. In an agent session it first sets
  `GH_TOKEN` to an installation token for the repository's owner, when that
  installation can reach the repository. The link
  works only when its folder comes before the real `gh` on `PATH`, and
  `setup` says so when it does not. When that folder already holds a
  different `gh`, `setup` leaves it alone.
- **git.** It adds `inspan github-app credential` as git's first credential
  helper for `https://github.com`, right after the empty entry that `gh auth
  setup-git` writes, so it answers before `gh`. It wires git only when that
  empty entry exists and `gh`'s helper is the only one after it, because an
  earlier helper would answer first, and git hands every helper after a push
  the token it used, which a storing helper would then keep. Otherwise
  `setup` leaves git alone and says why. It also sets
  `credential.https://github.com.useHttpPath`, so that git names the
  repository each push goes to and the helper picks that repository's owner
  and checks that the installation can reach it.
  `gh`'s helper ignores the path, so your own git keeps working the same way.
  When git also has helpers for `https://gist.github.com`, which `gh auth
  setup-git` writes too, it adds inspan's helper there as well, right after
  their empty entry, so an agent's git stops there rather than reach `gh`'s
  helper. Without that empty entry it leaves them alone and says so, and
  an agent's git can then still reach `gh`'s helper for gists.

`setup` also warns when `gh` keeps your token in plain text in its
`hosts.yml`, because an agent that reads that file can print the token
without asking `gh` at all. The warning names the file and the hosts, never
the token. [Keep your gh login in the keyring](#keep-your-gh-login-in-the-keyring)
says how to clear it.

`inspan github-app setup --remove` undoes both, and the uninstallers run it.
In a helper list that holds a value that is not UTF-8, which `setup` leaves
alone, it removes only inspan's own entry and keeps the other bytes.
It leaves `useHttpPath` set when it was set before `setup` ran.

The link routes only commands that act on one repository: `gh api`,
`cache`, `issue`, `label`, `pr`, `release`, `run` and `workflow`, and the
`gh repo` commands that name an existing repository, `view`, `clone`,
`sync`, `edit`, `delete`, `archive`, `unarchive`, `rename`, `set-default`,
`deploy-key` and `autolink`. `gh secret`, `variable`, `ruleset` and
`attestation`, and `gh repo create` and `fork` for an organization, route
too when the installation grants what they need, as
[Commands that need more permissions](#commands-that-need-more-permissions)
describes. Every other command runs with your own login, except the
commands the link refuses in an agent session, listed below.
That covers `gh repo list` for a named owner, `gh discussion`, whose URLs the link
does not read, `gh label clone`, whose source repository the link does not
check, the commands that start another program, such as `gh browse`,
`gh copilot` and `gh extension`, `gh auth status`, `gh config`, and every
extension. An alias of a command routes as that command, as described
below. A command that sets its `--web` option, as `-w`, inside bundled
flags such as `-cw`, or as `--web` in any form, even `--web=false`, runs
with your own login too, because the browser's session decides what it can
open.

**Options are read as `gh` reads them.** The link takes each command's
options from the tables `gh reference` prints, adds `--help`, adds `-R`/`--repo`
to the commands that inherit it from `gh`, such as every `gh pr`, `gh issue`
and `gh run` command but not `gh repo view`, and parses the arguments the way
`gh`'s own parser does: `--name=value`, `--name value`, bundled short
options, `-fvalue`, `-f=value`, and `--`. So it knows that `-w` names a
workflow in `gh run list -w ci.yml`, that `-w` is the title in
`gh pr create -t -w`, that the `-R` in `gh pr list --search -R` is a search,
and that `acme/widgets` in `gh pr --add-assignee acme/widgets edit 3` is a
value, not a command. An option `gh` accepts before the command words, such
as `gh -R OWNER/NAME pr view 3`, counts as it does for `gh`. A command keeps
your own login when one of its options is one the link cannot size:

- an option the command's `gh reference` entry does not list, such as one
  `gh` hides from its help, except the hidden `--confirm` of `gh issue
  delete`, `gh label delete` and `gh repo archive`, `delete`, `rename` and
  `unarchive`, which the link knows;
- an option whose line in `gh reference` the link cannot read, which makes
  every option of that command unreadable;
- an option that needs a value and has none, or other option syntax `gh`
  rejects.

Older `gh` versions print a bool option with no `[=true|false]`, so when
the whole reference shows none, the link reads an option line with no value
as a bool, as those versions parse it.

The link does not check option values or the number of arguments. A
command whose arguments `gh` rejects while parsing them, such as
`--limit abc`, fails in `gh` before it reaches GitHub. A value `gh` checks
later, such as an unreadable `--parent` reference, can fail after `gh` has
looked up the repository the link checked.

To find the repository for `gh`, the link looks at these, in order:

1. the `OWNER/NAME` or URL argument of a routed `gh repo` command,
2. a `repos/OWNER/...` endpoint given to `gh api`,
3. a URL on github.com that picks the pull request or issue. For a `gh pr`
   command it is the first argument, when that is a pull request URL, or an
   issue URL for `gh pr lock` and `unlock`. For a `gh issue` command it is
   the first argument, after the subcommand for `gh issue artifact`, or the
   first URL among the arguments of `gh issue edit`, when it is an issue or
   pull request URL. As in `gh`,
   this URL wins over `-R`, `--repo` and `GH_REPO`. The value of an option,
   such as `--body` or `--title`, never picks one. A URL whose repository
   name ends in `.git` keeps your own login, because `gh` asks GitHub for
   that name as written,
4. `-R` or `--repo`, the last one when the command repeats it; an empty
   value counts as none, as in `gh`,
5. `GH_REPO`, for `gh api` and for the commands that inherit `-R` from
   `gh`'s repository override, such as `gh pr`, `gh issue` and `gh run`,
   the only ones `gh` applies it to. It does not fill in the `-R` that
   `gh attestation` defines for itself. An `-R` or `GH_REPO` value keeps your own login
   unless it is `OWNER/NAME`, `HOST/OWNER/NAME` or an `https://` or
   `http://` URL, made only of letters, digits, `-`, `.`, `_` and `/`, that
   names a whole repository on github.com. So does a bare
   `OWNER/NAME.git`, which `gh` reads with the `.git`,
6. the current repository's default, as `gh` picks it. The link reads
   `git remote -v` and each remote's fetch URL, or its push URL when the
   fetch URL names no `OWNER/NAME` on any host. It keeps the remotes whose
   URL names a repository on github.com, also with a port, a user name,
   `www.`, an SCP-style `HOST:OWNER/NAME` or a `git://` scheme, and the
   remotes on a host `gh` is logged in to. It skips the rest, as `gh` does:
   a local path such as `../acme/widgets`, `acme/widgets` or
   `C:/work/widgets`, another host such as `gist.github.com` or
   `api.github.com`, and a github.com URL whose path is not two segments,
   such as `/acme/widgets/tree/main`. An SSH URL's host goes through
   `ssh -G`, as `gh` does, so a `Host` alias in your SSH config counts and
   `ssh.github.com` reads as github.com; when `ssh` cannot run, the host
   stays as written. Of the kept remotes, the first one with a
   `gh repo set-default` mark wins, and an empty mark counts as none. The link ranks remotes named `upstream`,
   `github` and `origin` first, in that order, then the rest by name. With
   no mark, the link takes the first kept remote in that order, but only
   when `gh` cannot prompt; when it can, `gh` asks GitHub about the
   remotes' network and may ask you, so the link keeps your own login.
   With more than 12 remotes, `gh`'s sort can put remotes of the same rank
   in any order, so when two of them could be picked the link keeps your
   own login. The count follows `gh`'s, in which each run of
   `git remote -v` lines that `gh` reads under one name counts once, also for remotes the link
   skips, and the link may count more than `gh` but never fewer.
   When `git remote -v` or the marks print text that is not valid UTF-8,
   the link keeps your own login.
   The chosen remote keeps your own login when it is on a host other than
   github.com, names an owner or repository GitHub does not allow, or has a
   URL the link reads only in part, such as one with an IPv6 host.

In a `gh api` endpoint, `{owner}` and `{repo}` take their values from the
rest of the list, the way `gh` fills them in, also inside a longer segment
such as `{repo}-docs`; an endpoint it cannot fill keeps your own login. A full
`https://api.github.com/repos/...` URL counts like the path, and a URL on any
other host keeps your own login. Any other `repos/OWNER/NAME` argument to
`gh api` has to be reachable too.
`gh issue transfer` also needs the destination repository it names. For the
`gh repo` commands, every argument shaped like `OWNER/NAME` counts unless it
is the value of an option that never names a repository, such as `--branch`
or `--homepage`, so a value the link cannot place keeps the command on your
own login rather than on the wrong installation.

A command that names no owner, such as `gh search repos`, or a repository on
another host, runs with your own login. So does a command with a pull request
or issue URL argument whose owner differs from the one the link picked, such
as a second URL to `gh issue edit`, the `--duplicate-of` of `gh issue close`,
a `--parent`, `--blocked-by`, `--blocking` or sub-issue URL to
`gh issue create` or `edit`, or a `gh issue develop --branch-repo` of another
owner. The refusals in
[Route agents through the App](#route-agents-through-the-app) come first:
a refused command stays refused whatever these rules say. Past them, so
does every `gh` call that already
has `GH_TOKEN` or `GITHUB_TOKEN` set, and every one with `GH_HOST` set to a
host other than github.com. Without `GH_HOST`, `gh` defaults to the only host
it knows when it knows just one, from `hosts.yml` or the `hosts` key of
`config.yml` in its config folder (`GH_CONFIG_DIR`, else
`$XDG_CONFIG_HOME/gh`, else `~/.config/gh`). So when either file names one
host and it is not github.com, or the link cannot read either file, your own
login is kept too. So does every call when either file sets `api_host` for
any host, or `config.yml` sets `http_unix_socket`: `gh` then sends API
requests, with the token, to that gateway or socket rather than to GitHub.
A key repeated within one mapping in either file keeps your login as well. So
does every one with a `--hostname` argument
naming another host, wherever it appears. So do the `gh auth` and `gh config`
commands the link does not refuse. When one
remote carries several `gh repo set-default` marks, the link uses the last,
as `gh` does. A command
that names an owner but no repository, such as `gh api repos/OWNER`, uses the
owner's installation without checking a repository. When a pull request or
issue URL argument, one of those option URLs, a `--branch-repo`, or a
`gh issue transfer` destination, names another
repository of the same owner, the installation has to reach both.

**Aliases route as the commands they stand for.** Before it routes a
command, the link asks the `gh` on `PATH` for your aliases
(`gh alias list`) and then for its commands (`gh reference`), on every call, so an alias you just set or an extension you just installed
counts at once. A built-in alias resolves to its command: `gh agent` routes
as `gh agent-task`, `gh ext` as `gh extension`, `gh pr co` as
`gh pr checkout`. An alias you set, such as `pv: pr view` or
`issue mine: issue list --mention @me`, expands the way `gh` expands it:
`$1`, `$2` and so on take the arguments until no `$` is left, and the
remaining arguments follow. The expanded command then goes through every
rule above, so `gh pv https://github.com/OWNER/NAME/pull/3` checks
`OWNER/NAME`. When the App's token goes with the command, the link runs
`gh` with the expanded command and the built-in names, such as
`gh pr view 3` for `gh pv 3`. If the system cannot start `gh` with the
expanded command, for example because an alias repeats a long argument
past the system's limit, the link prints one line on standard error and
stops, as [Where the App cannot route](#route-agents-through-the-app)
describes. These keep your own login:

- a shell alias, one whose expansion starts with `!`, because it runs
  another program;
- an alias of an alias, because `gh` registers it only some of the time;
- an extension, and an alias of one, which `gh reference` describes as
  `Extension NAME`;
- a command whose words match an alias key the link did not expand, such
  as an alias `gh reference` does not list or does not call an alias, and
  a key `gh` ignores because it names a command;
- an alias, built-in or yours, whose name comes after an option the link
  cannot size, because it cannot tell whether the word is the command or
  the option's value. After an option it can size, such as
  `gh -R OWNER/NAME pv` or `gh issue -R OWNER/NAME mine`, the alias
  resolves as `gh` resolves it;
- a command the link cannot follow down to one of `gh`'s commands, such as
  one with an empty or `-` argument among its command words, or a group
  such as `gh pr` on its own;
- two alias keys that name the same alias and expand differently, and an
  expansion `gh` refuses, such as one missing its `$1`;
- one of `gh`'s own commands with an argument that is not valid UTF-8;
- every command, after one line on standard error, when `gh reference`
  fails, runs past the 10 seconds the link gives both calls, or prints
  something the link cannot read;
- one of `gh`'s own commands, after one line on standard error, when
  `gh alias list` fails, runs past those 10 seconds, or prints something
  the link cannot read, or when an alias key can take the name of
  `gh alias` or `gh reference`, such as the single quoted word
  `'reference x'`, which `gh` names `reference`. The link refuses any other
  command then, as the refusals below describe.

**Commands that need more permissions.** These commands need permissions
beyond the ones every installation of the App holds, so the link checks the
permissions GitHub granted the token as well as the repository
([ADR 0045](https://github.com/OttoOps/inspan/blob/main/docs/adr/0045-route-commands-by-the-permission-the-installation-grants.md)).
`list`, `get`, `view`, `check`, `download` and `verify` need read access,
and the other subcommands write access. A permission granted `write`
covers `read`.

| Command | Repository or owner | Permission |
| --- | --- | --- |
| `gh secret` | `-R`, else `GH_REPO`, else the checkout's one repository | `secrets` |
| `gh secret -a dependabot` | the same | `dependabot_secrets` |
| `gh secret -e ENV` | the same | `environments` |
| `gh secret --org ORG` | `ORG` | `organization_secrets`, or `organization_dependabot_secrets` with `-a dependabot` |
| `gh variable` | `-R`, else `GH_REPO`, else the checkout's one repository | `actions_variables` |
| `gh variable -e ENV` | the same | `environments` |
| `gh variable --org ORG` | `ORG` | `organization_actions_variables` |
| `gh ruleset` | `-R`, else `GH_REPO`, else the checkout | `metadata` read |
| `gh ruleset --org ORG` | `ORG` | `organization_administration` write |
| `gh attestation download`, `verify` | `-R OWNER/NAME` | `attestations` read |
| `gh attestation download`, `verify` | `--owner OWNER` | `attestations` read |
| `gh repo create ORG/NAME` | `ORG`, an organization | `administration` write, with `contents` read for `--template` and `members` read for `--team` |
| `gh repo fork SOURCE --org ORG` | `ORG`, an organization | `administration` write and `contents` read |

A command in the table that names an owner rather than a repository (the
`--org` and `--owner` forms, `gh repo create` and `gh repo fork`) also needs
an installation set to all of that owner's repositories, because on one set
to selected repositories GitHub hides the rest from the token. The
repositories in `gh secret --org` or `gh variable --org` `--repos` must
belong to that organization and be reachable. A `gh repo create` template
must belong to the new repository's owner and be reachable. A fork's source
must belong to the organization the fork goes to and be reachable: the token
belongs to that organization's installation, and another owner's private
repository is out of its reach even when the App is installed there too.
inspan asks GitHub which installation holds each of these repositories on
every such command, without its cache, even when the installation covers all
of the owner's repositories, so the command stops when one was deleted or
moved to another owner.

`gh secret` and `gh variable` do not use the repository `gh repo
set-default` chose: `gh variable` takes the first remote in `gh`'s order, and
`gh secret` asks which one when the remotes name several. Without `-R` or
`GH_REPO`, the link routes them only when every remote of the checkout,
fetch and push URLs alike, names the same github.com repository; a remote on
any other host keeps your own login.

The link reads these commands' options from tables of the options `gh`
2.106.1 lists for them. These keep your own login: an option the table does
not hold, or one missing its value; `-a codespaces` and
`-a agents`; `--repos` without `--org`; `--env` beside `--org`;
`gh ruleset view` without a ruleset ID, with or without `--org`, which
lets you pick an organization's ruleset; both `-R` and `--owner` for `gh attestation`, or
neither; `gh attestation trusted-root`; `gh repo create` with no owner or no
name, which creates a repository for you or asks for one, and with
`--clone`, `--source` or `--push`, whose git commands would carry the token
to a push the installation may not allow; and `gh repo fork` without `--org`
or without a source repository argument, which forks into your account or
into the checkout's repository, with `--clone`, which also fetches the
source with the organization's token, and, when `gh` can prompt (standard
input on a terminal, standard output on one or `GH_FORCE_TTY` set, and
`GH_PROMPT_DISABLED` unset, and `prompt` not `disabled` in `config.yml`), without
`--clone`, since `gh` then asks whether to clone. An empty `--env` names no
environment, as in `gh`.

Some commands that name a repository or owner keep your own login, because
the App's token would change what they do:

- `gh search` searches across GitHub, and with an installation token its
  results shrink to the repositories the installation reaches.
- `gh project` acts on projects that belong to a person or an
  organization, takes `@me` for your own login, which an installation token
  cannot resolve, and copies between two owners with `gh project copy`.
- `gh skill` mixes subcommands that read a repository (`install`,
  `preview`), search across GitHub (`search`), publish from a local folder
  (`publish`), and update the skills installed on this machine (`update`),
  so no one rule names the repository each call reaches.

**The link refuses the commands that print or change your login.** In an
agent session, these exit with an error and one line on standard error,
and never reach `gh`:

- `gh auth token`, which prints your token;
- `gh auth status` with `--show-token` (`-t`), which prints it too;
- `gh auth git-credential get`, `gh`'s git credential helper, which answers
  with your token;
- `gh auth login`, `logout`, `refresh`, `switch` and `setup-git`, which
  change your login or git's helpers;
- `gh config get oauth_token`, which prints your token, and
  `gh config set` of `oauth_token` or `user`, which replace your token or
  the account `gh` picks;
- `gh ssh-key` and `gh gpg-key`, which manage the keys on your account;
- `gh gist`, `gh codespace` (or `gh cs`), `gh secret --user` and `gh repo list` (or
  `gh repo ls`) with no owner or an empty one, which act on your account rather than a repository, so no
  installation can serve them;
- `gh agent-task` (and its aliases `gh agent`, `gh agents` and
  `gh agent-tasks`), which drives Copilot's coding
  agent on your Copilot seat.

An alias of one of them is refused too, through up to eight aliases of
aliases. The link reads each alias from `gh alias list` as well as from
`gh reference`, so it also expands an alias of `gh auth git-credential`,
which `gh reference` does not list, and an alias `gh reference` left out
or could not be read for. Like `gh`, it skips an alias whose name is a
built-in command. It finds the command words as `gh` does, past options
such as `--hostname` placed before them, so `gh auth --hostname github.com
token` is refused like `gh auth token`. When `gh alias list` fails, takes
over 10 seconds, or prints something the link cannot read, or when an
argument is not valid UTF-8, the link cannot tell what an alias runs, so it
also refuses any command, such as an alias or an extension, whose first
word is not one of the commands, command aliases (such as `gh rs`) or help
topics (such as `gh reference`) built into `gh` 2.106.1, leaving out the
completion commands `__complete` and `__completeNoDesc`. `gh` also accepts
an alias nested under a command group that cannot run by itself, such as
`pr x`, `repo deploy-key x` or `reference x`, so the link refuses a command
group, help topic or `gh actions` followed by a word that is not one of its
built-in subcommands or their aliases (such as `gh pr ls`) in `gh` 2.106.1.
A value given to an option before such a word, as in `gh pr -R
acme/widgets list`, counts as that word, so put options after the
subcommand. The link checks the installed `gh` with `gh --version` first, and
refuses every command while `gh alias list` fails unless that `gh` is
2.106.1, since another version can take a name in its list as an alias.
Run them from your own shell. `gh auth status` without `--show-token`, or
an alias of it, still runs with your own login and masks the token. When
`gh reference` lists `--no-refresh` for it, the link adds that option unless
it is already set to true, so the command never refreshes or drops a stored
credential. `gh auth git-credential store` and
`erase`, which git calls after a push, still run.

**Where the App cannot route.** In an agent session, a `gh` command the
link routes to an owner stops instead of running with your own login, as
git does ([ADR 0056](https://github.com/OttoOps/inspan/blob/main/docs/adr/0056-stop-agent-gh-where-the-app-cannot-route.md)).
It exits 1 without running, after one line on standard error that gives the
reason and ends `gh stops here instead of using your own GitHub login`,
when:

- `githubApp` is not set, or the config cannot be read;
- the owner has no installation of the App;
- the owner's installation is set to selected repositories, and the
  repository is not one of them. The line says to add it to the
  installation;
- the installation does not grant a permission the command needs, as
  [Commands that need more permissions](#commands-that-need-more-permissions)
  lists, or covers selected repositories where the command needs all of
  them, or the owner is not an organization where the command needs one;
- the App's key cannot be read, minting fails, or GitHub fails to say
  whether the installation reaches the repository;
- `gh` cannot start with the expanded command.

That covers reads as well as writes, so an agent cannot use `gh` on a
repository the App does not reach. Run such a command from a terminal
outside T3 Code, or add the repository to the installation. The commands
the link does not route, listed above, still run with your own login, and
so does a command run with `GH_TOKEN` or `GITHUB_TOKEN` already set.

An installation set to all repositories reaches every repository its account
owns, so it costs no lookup beyond minting. For one set to selected
repositories, inspan asks GitHub (`GET /repos/OWNER/NAME/installation`)
whether it reaches the repository, and keeps the answer for 15 minutes. An
owner without an installation, and a repository outside the selection, are
looked up again after 15 minutes. Until then, `gh` stops on them without
asking GitHub, and its line says the reason comes from that earlier lookup. To
use a new installation sooner, run `inspan github-app token --owner <owner>`,
and for a repository just added to the selection, `inspan github-app token
--repo <owner>/<name>`; both always look again. A change between all and
selected repositories takes effect when the cached token is next minted,
within the hour.

**No opt-out in agent sessions.** `INSPAN_GITHUB_APP=off` no longer turns
the routing off in an agent session. It used to, and agents that copied it on to `gh
pr create` opened pull requests as you
([ADR 0055](https://github.com/OttoOps/inspan/blob/main/docs/adr/0055-ignore-the-app-opt-out-in-agent-sessions.md)). It now has no effect in
an agent session: the `gh` link and the credential helper route as usual,
keep the refusals above, and write one line to standard error saying the
variable was ignored. To run `gh` or git with your own login, use a
terminal outside T3 Code, where `T3CODE_THREAD_ID` is not set. To stop
routing agents through the App altogether, run `inspan github-app setup
--remove`.

**Identity checks.** An installation token cannot read `/user`, so in an
agent session `gh api user` fails with `Resource not accessible by
integration`. That failure is the identity check passing: `gh` runs on an
installation token. An agent does not need to read your own login.
Commits keep your git identity and your DCO signoff. Pull requests an agent
opens with `gh` show the App's bot as their author.

**The service's own calls.** The installed service unit and launchd agent
do not set `T3CODE_THREAD_ID`, and the service removes it from each `gh`
call's environment in any case, so the `gh` link passes the call through and
never overrides its choice. `inspan update` does the same, also when an
agent runs it. The service uses an installation token when the repositories
in a call share an owner and the installation reaches them all. For reported
issues, closing and standalone pull requests, and pull request readiness,
the board splits each owner's batch by repository access. It uses the App
token for repositories the App can reach and sends a separate query with
your login for the rest. It does the same when it checks for renamed
repositories. If the App returns no issue for a known node id, the board
asks for that id again with your login. This lets it find a reported issue
or its closing pull requests after a transfer outside the installation.
The retry starts on the first page and keeps your login for every page.
Writes that name only node IDs, such as adding a
label, linking issues or setting an issue's status, use the repository they
change, and both repositories when they link two issues; the installation
must reach each of them.
Merges and merge-queue entries stay on your own login, which keeps your
rights on the repository's rules. When minting fails, or a
repository is outside the selection, the service logs one warning for each
owner and reason. A read that pages over several queries, such as the board's
closing pull request read or a flow read of a repository, chooses once, on
its first page, and runs every later page the same way, so a mint that fails
partway through cannot split the read between the App and your login. On
your login, each page uses the credential `gh` picks for itself: a
`GH_TOKEN` or `GITHUB_TOKEN` in the service's environment, else its active
account. `inspan update` checks
the release's build attestation with an installation token for OttoOps first,
then with your own login.

**Windows.** `setup` wires git, but makes no `gh` link on Windows.

## Git credential helper

```sh
printf 'protocol=https\nhost=github.com\npath=OttoOps/inspan.git\n\n' | inspan github-app credential get
```

`credential` answers git's
[credential helper protocol](https://git-scm.com/docs/gitcredentials), in agent
sessions only. To try it from your own shell, set `T3CODE_THREAD_ID` to any
value. For `get` on an `https` URL on github.com, it answers with the user name
`x-access-token`, the installation token as the password, and the token's
expiry. It reads the owner and repository from the request's `path` when git
sends one, which it does with `credential.useHttpPath` set. Otherwise it reads the remotes of
the repository git runs it in, and answers only when all of their github.com
URLs share one owner after `insteadOf` and `pushInsteadOf` rewrites, so in a
fork with an `upstream` remote git stops. Without a path it answers
only for an installation set to all repositories, because git may be pushing
to a URL that names none of the checkout's remotes. `setup` sets `useHttpPath`, so
the path is there unless you unset it.

It answers nothing, and git goes on to its other helpers, when:

- the process is not in an agent session;
- the host is not github.com or gist.github.com.

Once `setup` has wired it, in an agent session it never lets git go on to
`gh`'s helper for github.com, which would answer with your own token. Where no App token applies, it answers
`quit=true`, so git stops with an error and asks no other helper, after one
line on standard error that says why. That happens when:

- the host is gist.github.com, which the App cannot reach;
- git's request cannot be read, or is not valid UTF-8;
- the request has no path and the repository's remotes name more than one
  owner, or none, or one of them is a local path;
- the owner has no installation of the App;
- the owner's installation is set to selected repositories, and the
  repository is not one of them, or the request names no repository;
- `githubApp` is not set;
- minting fails;
- git's credential helpers for github.com, including a repository's own
  config and helpers scoped to a repository path, list a helper other than
  `gh`'s, because git would hand that helper the token after a push;
- the request's path names no valid owner, or the config cannot be read.

An owner or repository the App does not reach is looked up again after 15
minutes, and until then git stops without asking GitHub again. For a
single branch push to the project's origin, an agent can ask for an
[owner push](board.md#one-time-exceptions). You can also push yourself
from a terminal outside T3 Code.

It ignores `store` and `erase`.

## Keep your gh login in the keyring

The gh link and the credential helper keep agents from asking `gh` for your
token, but they cannot stop a process that reads `gh`'s config file. When
`gh` stores your login with insecure storage, the token sits in
`hosts.yml` as `oauth_token`, or as `refreshable_oauth_token` for a login
whose token expires and is refreshed. The file is in `GH_CONFIG_DIR` when that is
set, else in `XDG_CONFIG_HOME/gh`, else in `%AppData%\GitHub CLI` on Windows
or `.config/gh` in your home folder. Move the token to the system keyring, so that
reading the file shows none:

1. **Log in again from your own shell**, since the gh link refuses
   `gh auth login` in an agent session:

   ```sh
   gh auth login --hostname github.com
   ```

   Leave out `--insecure-storage`. `gh` saves the token in the keyring and
   removes that account's token lines from `hosts.yml`. Do this
   for each account and host that `gh auth status` lists.
2. **Check where `gh` keeps it.** `gh auth status` shows `(keyring)` after
   each account it reads from the keyring. When no keyring service is
   running, as on a headless Linux box without one, `gh` falls back to
   `hosts.yml` and says so. Start one, such as GNOME Keyring, and log in
   again.
3. **Check the file.** Run `inspan github-app setup` again. It prints no
   warning once `hosts.yml` holds no token.

The keyring is no boundary against an agent that sets out to read it, because
the agent runs as you and can reach your session's keyring. This step closes the
accidental read of a file, such as an agent that prints `~/.config/gh` while
it debugs.

## Rulesets that hold the App

Where the App routes a request, an agent holds only an installation token,
which lasts an hour, and the App's permissions and each repository's
rulesets set the worst it can do with that token. A `gh` command the link
runs with your own login, `gh` on Windows, which has no link, and T3's own
GitHub tools act as you, so your permissions and the rulesets' bypass list
for you apply to them instead. The App has no Administration permission, so it can change no
ruleset, branch protection or repository setting, and its Statuses
permission is read only, so it cannot post a status of its own.

On each repository that agents work in, the default branch's ruleset should
hold these rules:

| Rule | Setting | What it holds |
|---|---|---|
| Restrict deletions | on | the App cannot delete the branch |
| Block force pushes | on | the App cannot rewrite the branch |
| Require linear history | on | merges replay commits, as the rebase method does |
| Require a pull request before merging | code owner review required, conversations resolved, rebase only | every change goes through a pull request; a change to `.github/` or the review config needs a code owner's approval |
| Require status checks to pass | `check`, `DCO` and `ai-review`, each from GitHub Actions | the App cannot merge until GitHub Actions reports a passing `ai-review` status |

The bypass list holds only the repository admin role, in pull request mode,
and never the App. Pinning each required check to GitHub Actions means a
status of the same name from any other source does not count.

To check a repository, read its rulesets with your own login, from a
terminal outside T3 Code, since GitHub shows the bypass list only to admins. The ruleset should target the
default branch, `~DEFAULT_BRANCH`, with `enforcement` set to `active`:

```sh
gh api repos/OWNER/REPO/rulesets
gh api repos/OWNER/REPO/rulesets/ID \
  --jq '{target, enforcement, conditions, rules, bypass_actors}'
```

`current_user_can_bypass` describes whoever reads the ruleset, so read it
once more with an installation token, where it should be `never`. Mint the
token first, so that a failed mint stops the read instead of falling back to
your login:

```sh
token=$(inspan github-app token --repo OWNER/REPO --read-only) &&
  GH_TOKEN=$token gh api repos/OWNER/REPO/rulesets/ID --jq .current_user_can_bypass
```

The `ai-review` gate runs its workflow from the pull request's own branch,
with Statuses write. A workflow on a branch could therefore post a passing
`ai-review` status on another pull request's head commit. Pinning the check
to GitHub Actions cannot stop it, because every workflow in the repository
posts its statuses as GitHub Actions, the gate and a branch's own workflow
alike. Code owner review stops the pull request that changes the workflow
from merging, but not the run on its branch. So the App has no Workflows
permission (ADR 0060), and GitHub refuses any push through it that creates
or changes a file under `.github/workflows/`. Each workflow definition on a
branch an agent pushed came from `main` or from a person's own push, never
from the App.

An agent can prepare a workflow change and request a
[one-time push](board.md#one-time-exceptions) with `wf.exception` and
`kind: "githubPush"`. Review the commits before choosing **Push once**.
The board service uses your named GitHub CLI login for that push. Keep a
PR rule on the default branch for this account too. The board checks the
current default before pushing, but Git cannot lock that setting. You can
also push from your own terminal outside T3 Code. The App's permissions,
PR authorship and code owner review stay the same. For an HTTPS push of
a workflow change with a GitHub CLI OAuth login, that login needs the
`workflow` scope. If needed, run this yourself in your terminal.

```sh
gh auth refresh --hostname github.com --scopes workflow
```

The App can still push changes to `.github/scripts/`, but no job that runs
code from a pull request or a dispatched branch holds Statuses write (ADR
0061). The `ai-review` gate fetches only the evaluator blob pinned in
the workflow and verifies its Git object ID before execution (ADR 0097).
Changing the evaluator in a branch cannot change that pin.
`mutants-nightly-v2.yml` posts `mutants/full` from a job of its own that
checks out nothing and runs only its workflow's inline steps. That job takes
the report job's counts as data and posts nothing unless they match the
expected form, so a branch's scripts can at most misreport its own commit's
`mutants/full`, never set another context such as `ai-review`.

GitHub runs a dispatched workflow from the file on the dispatched ref, so
the fix needed a new path. Every commit from before it carries the old
`mutants-nightly.yml`, whose report job ran those scripts with Statuses
write, and an agent can push a new branch from any such commit without
touching `.github/workflows/`. The old workflow is disabled on GitHub, which
refuses to dispatch it on any ref. Keep it disabled, and keep
`mutants-nightly.yml` off `main`. This check prints `disabled_manually`, or
`deleted` once GitHub notices the file is gone from `main`:

```sh
gh api repos/OWNER/REPO/actions/workflows/440350885 --jq .state
```

Either way, GitHub must refuse to dispatch it on `v0.84.1`, a tag that
carries the old file. The command has to fail with an error from the
dispatch endpoint (HTTP 422 or 404), not a sign-in or network error:
`gh workflow run 440350885 -R OWNER/REPO --ref v0.84.1 -f drill='^$' -f stop=1`.

The App can add the `ai-review-skip` label, but the gate ignores a label that
a bot or GitHub App added last, so the label passes the gate only for a
maintainer, as the
[contribution guide](https://github.com/OttoOps/inspan/blob/main/.github/CONTRIBUTING.md#ai-review)
describes.

### Audit every repository the App reaches

The App can push to every repository its installation reaches. Where no pull
request rule holds a repository's default branch, an agent can push straight
to it, unless the repository is archived or some other rule blocks the push.
This audit lists the repositories the installation reaches and prints each
one whose default branch has no active pull request rule that the App cannot
bypass. It reads with a read-only installation token, so
`current_user_can_bypass` describes the App, and it covers organization
rulesets as well as repository ones, because GitHub returns every active
rule that applies to the branch. Replace `OWNER` with the account the App is
installed on:

```sh
(
  set +x -euo pipefail
  owner=OWNER
  lower=$(printf %s "$owner" | tr '[:upper:]' '[:lower:]') || exit 1
  export GH_CONFIG_DIR GH_TOKEN
  GH_CONFIG_DIR=$(mktemp -d) || exit 1
  trap 'rm -rf -- "$GH_CONFIG_DIR"' EXIT
  GH_TOKEN=$(inspan github-app token --owner "$owner" --read-only) || exit 1
  repos=$(gh api --hostname github.com --paginate /installation/repositories \
    --jq '.repositories[] | [.owner.login, .full_name, .default_branch] | @tsv') || exit 1
  [ -n "$repos" ] || { echo "the installation reaches no repository" >&2; exit 1; }
  checked=0 exceptions=0
  while IFS=$'\t' read -r login repo branch <&3; do
    login=$(printf %s "$login" | tr '[:upper:]' '[:lower:]') || exit 1
    [ "$login" = "$lower" ] || { echo "the installation returned a repository outside $owner" >&2; exit 1; }
    checked=$((checked + 1))
    encoded=$(jq -rn --arg b "$branch" '$b | @uri') || exit 1
    ids=$(gh api --hostname github.com --paginate "repos/$repo/rules/branches/$encoded" \
      --jq '.[] | select(.type == "pull_request") | .ruleset_id') || exit 1
    held=no
    while read -r id <&4; do
      [ -n "$id" ] || continue
      bypass=$(gh api --hostname github.com "repos/$repo/rulesets/$id" \
        --jq .current_user_can_bypass) || exit 1
      if [ "$bypass" = never ]; then held=yes; fi
    done 4<<<"$ids" || exit 1
    if [ "$held" = no ]; then
      exceptions=$((exceptions + 1))
      echo "$repo: no pull request rule the App cannot bypass on $branch"
    fi
  done 3<<<"$repos" || exit 1
  echo "$checked repositories checked, $exceptions exceptions"
  [ "$exceptions" -eq 0 ]
)
```

The audit runs in a subshell, so a failure ends the audit and leaves your
terminal open, and it turns off shell tracing so the token is never printed.
It works in bash and zsh. It sends every request to `github.com` whatever
`GH_HOST` is set to, and runs `gh` with an empty config directory, so no
`http_unix_socket` or `api_host` in your `gh` config can send the token
elsewhere. It exits 0 only when it has checked at least one repository and
found no exception. A failed mint, a refused or failed API read, a failed
temporary directory, or an installation that reaches no repository stops it
with exit 1 and the error, never with a pass, even inside an `if`. So does a
repository whose owner is not `OWNER`, which means the token came from
another account's installation. It checks only the pull request rule and its
bypass, so read a repository's rulesets for the rest of the table above.

The audit reads an organization ruleset only through the rules it applies
to a branch. To read the organization's rulesets themselves, sign in as an
organization owner and open
`https://github.com/organizations/OWNER/settings/rules`, or from a terminal
outside T3 Code, with a login that has the `admin:org` scope:

```sh
gh auth refresh --hostname github.com --scopes admin:org
gh api --hostname github.com --paginate orgs/OWNER/rulesets --jq '.[] | {id, name, target, enforcement}'
```

Without that scope GitHub answers 404 Not Found, which means the read
failed and says nothing about whether the organization has rulesets.

On OttoOps, as of December 2026, the installation is set to selected
repositories, six of them, and the audit prints no exception. The
organization's rulesets page, read as an organization owner, lists no
rulesets, so repository rulesets do the enforcement. Each of the six has
one active on its default branch, with `current_user_can_bypass` set to
`never` for the App. Two apply the full set of rules above. The other four
require a pull request with no approving review, restrict deletions, block
force pushes, and keep any status checks they already required.

## Review threads

A review thread runs on the same T3 provider instances as every other agent
thread, and its `gh` and `git` go through the App like any agent's (ADR
0053). Inspan no longer keeps separate credential-free instances for
reviewers. Those instances cost a second copy of every provider and were no
boundary: a reviewer still runs as you, and T3's own GitHub tools act with
your login for any thread. Workers read the same untrusted issues, comments
and code with write credentials, so a reviewer-only guard closed one door of
several.

The risk this accepts: an agent that a prompt injection turns against you
can reach what your user account reaches, such as the system keyring, the
App's private key and T3's GitHub tools. That was already true of every
worker. A reviewer's git and `gh` stop wherever the App cannot route them,
its `gh` refuses the commands that would print your token, and the commands
the link does not route run with your own login, as
[Route agents through the App](#route-agents-through-the-app) describes, the
same as a worker's.

## Pull request authorship

GitHub does not allow a pull request's author to submit an Approve or
Request changes review on their own pull request. When an agent opens a
worker PR on a repository routed through `githubApp`, the PR must be
authored by the configured App's bot (`<slug>[bot]`), not by the
maintainer's personal GitHub account.

Two PR-creation paths exist inside T3 Code:

- **App-routed `gh pr create` (required for routed GitHub repositories).**
  Running `INSPAN_REQUIRE_GITHUB_APP=1 gh pr create --repo <owner>/<name> ...`
  in an agent session pins the target repository, forces Inspan's `gh` shim
  to fail closed if App routing cannot run (instead of passing through to
  ordinary `gh`), mints an installation token for the configured App, and
  opens the PR as `<slug>[bot]`. The worker then calls `link_pull_request`
  so T3 Code tracks the PR.
- **T3's `pull_request_create` tool (bypasses the shim).** T3 Code's own
  `pull_request_create` tool uses T3's personal GitHub credentials rather
  than Inspan's `gh` shim, attributing the PR to the maintainer's account.
  For App-routed GitHub repositories, the `inspan-ticket` split approval
  and launch brief carry the user's explicit authorization to open worker
  PRs with App-routed `gh pr create`, and `inspan-worker` forbids
  `pull_request_create` on those repositories. Non-routed GitHub
  repositories and other forges preserve their existing PR-creation path.

As a backstop before merge, [`wf.pr`](globals.md#wfpr) checks the PR's
recorded forge author against the configured App's slug (from `GET /app`)
on every GitHub repository the App's installation reaches:

- On `opened`, a mismatch returns `status: "refused"` with `expectedAuthor`,
  `actualAuthor`, and `reason`, skips recording the misattributed PR on the
  worker link (and releases any matching primary PR slot, open merge cards,
  or pending merge approvals), skips moving the issue to In review, and
  records a handled note in the ticket digest.
- On `ready` (including reconcile retries and fallback paths such as
  `gate: "never"`, `no_ci`, `mergeOnly`, follow-up PRs, and `relay: false`),
  Inspan resolves the App policy before reading the PR, retires any open
  merge cards and pending merge approvals on mismatch, and returns
  `status: "refused"` before opening a human merge card or handing off to
  `inspan-merger`'s autonomous merge path. `wf.merge` and reconcile's merge
  advancement also recheck authorship for tracked worker PRs and board
  merge answers before submitting a merge or queue entry.
- If `githubApp` is configured and Inspan cannot verify whether the
  repository is routed, cannot read the App's slug, or cannot read the PR's
  author on a routed repository, `opened` stays provisional (without
  claiming the worker link's primary PR slot) and falls back to `ticket`,
  while `ready` fails closed with `status: "refused"`.
- Non-routed GitHub repositories (no `githubApp` configured, or an
  installation that does not include the repository), GitLab merge requests,
  and unlinked loose PR reports keep their existing behavior.

When a mismatch occurs, either close the misattributed PR and reopen it
from the worker with App-routed `gh pr create` (after confirming `gh`
routes through the App), or have a maintainer review and merge it manually.
