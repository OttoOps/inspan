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
   no webhook, Contents, Pull requests, Issues and Workflows read and write,
   and Checks, Statuses, Actions and Metadata read only. GitHub takes a
   manifest only as a form post, so build a one-button page from it and open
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
   select repositories**, agents use your own login for the others, after
   one warning line (see
   [Your own login stays the fallback](#route-agents-through-the-app)).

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
installation grants it. A
[review thread](#review-threads-run-without-github-credentials) can mint no
other kind, so there `token` without `--read-only` exits 1.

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

`inspan github-app setup --remove` undoes both, and the uninstallers run it.
It leaves `useHttpPath` set when it was set before `setup` ran.

The link routes only commands that act on one repository: `gh api`,
`cache`, `issue`, `label`, `pr`, `release`, `run` and `workflow`, and the
`gh repo` commands that name an existing repository, `view`, `clone`,
`sync`, `edit`, `delete`, `archive`, `unarchive`, `rename`, `set-default`,
`deploy-key` and `autolink`. `gh secret`, `variable`, `ruleset` and
`attestation`, and `gh repo create` and `fork` for an organization, route
too when the installation grants what they need, as
[Commands that need more permissions](#commands-that-need-more-permissions)
describes. Every other command runs with your own login.
That covers account commands such as `gh ssh-key` and `gh gist`,
`gh repo list`, `gh discussion`, whose URLs the link
does not read, `gh label clone`, whose source repository the link does not
check, the commands that start another program, such as `gh browse`,
`gh copilot` and `gh extension`, `gh auth`, `gh config`, and every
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
owner. So does every `gh` call that already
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
commands, including `gh auth git-credential`, which git runs as a credential
helper after inspan's own helper has decided. When one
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
runs the command as you gave it, with your own login. These keep your own
login:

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
- a command with an argument that is not valid UTF-8;
- every command, after one line on standard error, when `gh alias list` or
  `gh reference` fails, when the two together take over 10 seconds, or when
  either prints something the
  link cannot read, or when an alias key can take the name of `gh alias`
  or `gh reference`, such as the single quoted word `'reference x'`, which
  `gh` names `reference`.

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
of the owner's repositories, so one that was deleted or moved to another
owner keeps your own login.

`gh secret` and `gh variable` do not use the repository `gh repo
set-default` chose: `gh variable` takes the first remote in `gh`'s order, and
`gh secret` asks which one when the remotes name several. Without `-R` or
`GH_REPO`, the link routes them only when every remote of the checkout,
fetch and push URLs alike, names the same github.com repository; a remote on
any other host keeps your own login.

The link reads these commands' options from tables of the options `gh`
2.106.1 lists for them. These keep your own login: an option the table does
not hold, or one missing its value; `gh secret --user`, `-a codespaces` and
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
- `gh agent-task` drives Copilot's coding agent, which acts only for a
  person with a Copilot seat, and an App has none.

**Your own login stays the fallback.** In an agent session, `gh` and git use
your own login, after one line on standard error, when:

- `githubApp` is not set;
- the owner has no installation of the App;
- the owner's installation is set to selected repositories, and the
  repository is not one of them;
- the installation does not grant a permission the command needs, as
  [Commands that need more permissions](#commands-that-need-more-permissions)
  lists;
- minting fails, or GitHub fails to say whether the installation reaches
  the repository.

An installation set to all repositories reaches every repository its account
owns, so it costs no lookup beyond minting. For one set to selected
repositories, inspan asks GitHub (`GET /repos/OWNER/NAME/installation`)
whether it reaches the repository, and keeps the answer for 15 minutes. An
owner without an installation, and a repository outside the selection, are
looked up again after 15 minutes, and each warns only on a fresh lookup. To
use a new installation sooner, run `inspan github-app token --owner <owner>`,
and for a repository just added to the selection, `inspan github-app token
--repo <owner>/<name>`; both always look again. A change between all and
selected repositories takes effect when the cached token is next minted,
within the hour.

**Opting out.** `INSPAN_GITHUB_APP=off` in a session's environment turns the
routing off for that session.

**Identity checks.** An installation token cannot read `/user`, so in an
agent session `gh api user` fails with `Resource not accessible by
integration`. That failure means `gh` runs as the App. To see your own login
from an agent session, run `INSPAN_GITHUB_APP=off gh api user -q .login`.
Commits keep your git identity and your DCO signoff. Pull requests an agent
opens with `gh` show the App's bot as their author.

**The service's own calls.** The service runs `gh` with
`INSPAN_GITHUB_APP=off`, so the `gh` link never overrides its choice. Its
`gh` calls run with an
installation token when every repository they name has one owner, which
covers its batched reads, and when the owner's installation reaches every
one of those repositories. Writes that name only node IDs, such as adding a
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
URLs share one owner after `insteadOf` and `pushInsteadOf` rewrites, so a fork
with an `upstream` remote keeps your own login. Without a path it answers
only for an installation set to all repositories, because git may be pushing
to a URL that names none of the checkout's remotes. `setup` sets `useHttpPath`, so
the path is there unless you unset it.

It answers nothing, and git goes on to its other helpers, when:

- the process is not in an agent session, `INSPAN_GITHUB_APP` is `off`, or
  it is a review thread (`INSPAN_REVIEWER` is `1`);
- the host is not github.com;
- the request has no path and the repository's remotes name more than one
  owner, or none, or one of them is a local path;
- the owner has no installation of the App;
- the owner's installation is set to selected repositories, and the
  repository is not one of them, or the request has no path;
- `githubApp` is not set;
- minting fails;
- git's credential helpers for github.com, including a repository's own
  config and helpers scoped to a repository path, list a helper other than
  `gh`'s, because git would hand that helper the token after a push.

The last five print one line on standard error.

It ignores `store` and `erase`.

## Review threads run without GitHub credentials

A review thread reads code and reports findings, so it needs no way to write
to GitHub. T3 Code's `delegate_task`, which the review loop uses to start a
reviewer, has no way to set the reviewer's environment, and the review
role only changes its prompt. A T3 provider instance does carry an
environment that T3 sets on every agent it starts, so reviewers run on
provider instances of their own, whose environment holds no credential.

Print that environment, and prepare the folders it names, with:

```sh
inspan github-app reviewer-env
inspan github-app reviewer-env --json
inspan github-app reviewer-env --codex-args
inspan github-app reviewer-env -- codex exec ...
inspan github-app reviewer-env -- claude -p ...
```

It sets:

- `GH_TOKEN`, `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN`,
  `GITHUB_ENTERPRISE_TOKEN`, `GIT_ASKPASS`, `SSH_ASKPASS` and
  `GIT_CONFIG_PARAMETERS` to empty, so no inherited `git -c` helper survives;
- `GH_CONFIG_DIR` to an empty folder, `reviewer/gh` in the
  [state directory](config.md#state), so `gh` finds no login;
- `GIT_CONFIG_GLOBAL` to `reviewer/gitconfig` beside it, which names no
  credential helper, with `GIT_CONFIG_NOSYSTEM=1` and
  `GIT_TERMINAL_PROMPT=0`;
- `GIT_CONFIG_COUNT=2` with `credential.helper` and `core.askPass` set to
  empty at command scope, which git reads last, so a helper a repository's
  own config names is dropped too and `git credential fill` answers nothing;
- `ZDOTDIR` to an empty folder, `reviewer/zdotdir`, so zsh reads none of
  your own startup files, such as `~/.zshenv` and `~/.zshrc`;
- `BASH_ENV` and `ENV` to empty, so a non-login bash or `sh` reads no
  startup file either, and `CLAUDE_ENV_FILE` to empty, so Claude Code runs
  no script before each command;
- `SHLVL=1`, so bash does not read `~/.bashrc` for a command when it
  thinks sshd started it, which it does when `SSH_CLIENT` is set at the
  first shell level;
- `CLAUDE_CODE_PLUGIN_DIRS` to empty, so a Claude Code reviewer loads no
  plugin from a folder the T3 server's environment names. inspan does not
  require this one of a Codex instance, and refuses a Claude Code instance
  only when the value it gets, from its own environment or else the T3
  server's, is not empty;
- `INSPAN_REVIEWER=1`, which marks the process as a review thread.

With a command after `--`, it runs that command in the environment instead
of printing it, and runs nothing when it cannot prepare the folders, or
when a shell startup file it cannot turn off changes one of these
variables (see below), checking the command itself too when it is a zsh or
bash. When
the command is `codex`, inspan also passes the `--codex-args` overrides
ahead of the command's own arguments, so Codex's `shell_environment_policy`
cannot drop the variables from the commands the reviewer runs, and starts
nothing when the command's own arguments would. When the command is
`claude`, inspan passes `--setting-sources user` ahead of its arguments
and judges its Claude Code settings as it judges a Claude Code instance's
(below), starting nothing when they would put a variable back.

In T3 Code's settings, add a provider instance for each driver a reviewer
runs on, such as a `codex-review` instance of the Codex driver, and give it
these variables. `--json` prints them as the list T3 keeps in an instance's
`environment`.
On Windows, an instance that is not Codex also needs three more:
`CLAUDE_CODE_GIT_BASH_PATH`, set to the absolute path of the Git Bash
`bash.exe` Claude Code should run, such as
`C:\Program Files\Git\bin\bash.exe`; `CLAUDE_CODE_SHELL`, set to empty
(or to the absolute path of a bash or zsh); and `HOME`, set to the absolute
path of your home folder, such as `C:\Users\you` (see below).

A Codex instance needs one more setting. Codex does not hand its own
environment to the shell commands its model runs: it builds theirs with
its `shell_environment_policy`, and `inherit = "core"` or `"none"`, an
`exclude` or an `include_only` there drops the variables above, so `gh` and
git fall back to your own login. It also replays your login shell's
exports over them. Only the policy's `set` entries survive both.
`--codex-args` prints three `-c` arguments. Two pin the variables with
`set` and clear `include_only`. The third sets `allow_login_shell=false`,
so Codex does not run a command in a login shell, whose startup files would
run after Codex sets the environment, unless a managed requirement inspan
cannot read forces one (see below). Add them to the instance's **Launch
arguments**
in T3's settings (ADR 0047, ADR 0049). On Windows, inspan accepts no Codex
reviewer, so give a Windows reviewer a Claude Code instance (ADR 0050,
ADR 0051, see below).

A Claude Code instance needs two more. Claude Code applies the `env` block
of each settings file it loads to its own process, over the environment T3
gives it, and runs the hooks those files and its plugins define, which can
write the file it sources before each command or rewrite a command. So:

- Add `--setting-sources user` to the instance's **Launch arguments**, so
  Claude Code loads no project or local settings from the review checkout.
  inspan cannot read those before the review starts, and the checkout is
  the branch under review. The reviewer then also skips the checkout's
  `CLAUDE.md`. The launch arguments may hold only `--setting-sources`,
  `--add-dir`, `--permission-mode`, `--dangerously-skip-permissions`,
  `--append-system-prompt`, `--append-system-prompt-file`,
  `--thinking-display`, `--verbose`, `--debug`, `--model`,
  `--fallback-model`, `--effort` and `--max-turns`, read as T3 reads them.
- Give the instance a Claude home of its own, its **Home path** in T3's
  settings, with no hooks and no plugins, and sign in to Claude Code there
  once. Your usual `~/.claude` most likely has both (ADR 0052).

**What inspan enforces.** `wf.slot("review")` reads T3's provider instance
settings and returns `reviewerInstances`, the instances whose environment
matches: every variable above but `CLAUDE_CODE_PLUGIN_DIRS` set to its
value, empty ones included, no
variable set twice, an absolute `GH_CONFIG_DIR` with no `hosts.yml`, an
absolute `GIT_CONFIG_GLOBAL` that names no credential helper and includes
no other config, and an absolute `ZDOTDIR` folder that holds no zsh startup
file, compiled (`.zwc`) or not.
It then starts each `zsh` and `bash` it finds on its own `PATH`, in the
usual system folders, as your account's login shell, or on the `PATH` or
named by `SHELL` or `CLAUDE_CODE_SHELL` in the instance's environment
(else the T3 server's), as
`<shell> -c` with that environment, the way Codex and Claude Code run a
command. It refuses the instance when the shell comes up with any of those
variables changed. That catches a startup file the environment cannot turn
off, such as `/etc/zshenv` or `/etc/zsh/zshenv`, which zsh reads for every
command whatever `ZDOTDIR` says. inspan also refuses the instance when a
shell fails or takes more than 10 seconds to start.
For an instance that is not Codex, it starts each shell a second time as a
login shell, `<shell> -l -c`, because Claude Code runs every command that
way when it has no shell snapshot. That catches `~/.bash_profile`,
`~/.profile` and `/etc/profile`, which no variable turns off.
On Windows, Claude Code runs commands in Git Bash, so inspan starts the Git
Bash that Claude Code would find: the one `CLAUDE_CODE_GIT_BASH_PATH` names
in the instance's environment (else the T3 server's),
`C:\Program Files\Git\bin\bash.exe`,
`C:\Program Files (x86)\Git\bin\bash.exe`, and the `bin\bash.exe` two
folders above each `git.exe` on its own `PATH` or the instance's. inspan
cannot read the T3 server's environment on Windows, which could pick
another shell or another home folder for the startup files, so it refuses
a Claude Code instance unless the instance's own environment sets
`CLAUDE_CODE_GIT_BASH_PATH` to the absolute path of a Git Bash `bash.exe`,
`CLAUDE_CODE_SHELL` to empty or the absolute path of a bash or zsh (Claude
Code tries that shell before Git Bash), and `HOME` to an absolute path.
A Git Bash login shell sets an empty `SSH_ASKPASS` to Git's own
`git-askpass.exe` or `git-gui--askpass` in `/etc/profile.d/env.sh`, a
dialog that asks the person at the desktop and stores nothing, so inspan
lets those values through.
It also starts `cmd.exe /c` and refuses the instance when its `AutoRun`
commands, under `Software\Microsoft\Command Processor` in the registry,
change a reviewer variable, since any command can start `cmd.exe`
(ADR 0051).

For a Claude Code instance it reads the settings files Claude Code loads:
the managed `managed-settings.json` and the `*.json` files in
`managed-settings.d` beside it (in `/etc/claude-code`,
`/Library/Application Support/ClaudeCode` on macOS, or
`C:\Program Files\ClaudeCode` on Windows), and `remote-settings.json` and
`settings.json` in the instance's Claude home (its home path, its
`CLAUDE_CONFIG_DIR`, the T3 server's `CLAUDE_CONFIG_DIR`, or `.claude`
under `HOME`, `USERPROFILE` on Windows). It refuses the instance when:

- any of them sets one of the variables above, or
  `CLAUDE_CODE_PLUGIN_DIRS`, in its `env`;
- any of them defines a hook or enables a plugin, whatever
  `disableAllHooks` says, since another layer can turn hooks back on;
- a managed file names a `policyHelper`, whose policy inspan cannot read;
- a skill, agent or command file under the Claude home, or under `.claude`
  in the managed folder, declares `hooks` in its YAML frontmatter, or has
  frontmatter that does not parse or a top-level `<<` merge key, which
  inspan does not resolve;
- a file is not a regular file holding a JSON object;
- the `CLAUDE_CODE_PLUGIN_DIRS` it gets is not empty: the instance's own
  value, or the T3 server's when the instance sets none, which refuses it
  too when inspan cannot read the server's environment;
- the launch arguments do not set `--setting-sources user`, or pass a flag
  outside the list above.

A macOS configuration profile or Windows registry key for Claude Code's
managed settings, which inspan cannot read, refuses every Claude Code
instance, and so does, on WSL, a Windows managed settings file,
`managed-settings.d` folder or registry key that Claude Code can inherit.
For a Codex instance it also checks that the agent's shell commands keep
those variables. It reads the `shell_environment_policy` from
`/etc/codex/config.toml`, the instance's CODEX_HOME `config.toml` (its
CODEX_HOME path, shadow home, `CODEX_HOME` variable, the T3 server's
`CODEX_HOME`, or `.codex` under the `HOME` Codex gets), the profile file a
`--profile` launch argument selects, and the launch arguments' `-c`
overrides, skipping the home's files when `--ignore-user-config` tells
Codex to, taking `T3CODE_CODEX_LAUNCH_ARGS` from the instance's
environment or the T3 server as T3 does. It accepts the instance only when
its launch arguments pin every variable above to its value with `set`, set
`include_only` so the pins survive it, and set `allow_login_shell=false`.
A config file is not enough for any of these, since a trusted project's
`.codex/config.toml` ranks above it and can undo them, so an instance
pinned only in `config.toml` or a profile file is refused with a message
that says to move the pins into its launch arguments. A
Codex home T3
manages, a `/etc/codex/requirements.toml` or `managed_config.toml` that
sets the policy or `allow_login_shell`, a secret `CODEX_HOME` or `T3CODE_CODEX_LAUNCH_ARGS`, a
`CODEX_HOME` or `HOME` that is not an absolute path, no `CODEX_HOME` and no
`HOME` (on Windows, no `CODEX_HOME`),
or a T3 server environment inspan cannot read when one of those comes from
it, leaves the instance out. On Windows, every Codex instance is left out.
There Codex merges `set` keys case-sensitively, though variable names
ignore case, and applies them in no fixed order, so a trusted project's `set` entry that spells a
pinned variable in another case, such as `gh_token`, can win over the
launch arguments. inspan cannot read that entry, so it refuses every Codex
instance on Windows, and `reviewer-env -- codex ...` refuses to run there.
It checks the environment T3 will start the agent with: when T3 runs
under an administrator's managed policy (`/etc/t3code/policy.json`,
`/Library/Application Support/T3Code/policy.json` on macOS, or
`C:\Program Files\T3Code\policy.json` on Windows), inspan applies
the policy's provider pins and `maxRuntimeMode` first, as T3 does. A
policy inspan cannot read (a macOS configuration profile, the Windows
registry, or a file it cannot parse or that holds a field inspan does not
know) leaves no instance in the list. T3
reads its policy when it starts and records its fingerprint in
`server-runtime.json`. Inspan fingerprints the file the same way. When the
file was added, removed or changed since then, whatever its modification
time, or T3 recorded no fingerprint, the list is empty until T3 restarts. With `INSPAN_T3_ORIGIN` naming a T3 server other than
the one whose settings inspan reads, the list is empty too. It
chooses the reviewer only among those instances, and gives a `problem`
when none runs the reviewer's model, so the review loop stops rather than
start a reviewer with your login. `wf.pick` with `reviewer: true` picks
only such pool members, and throws when inspan cannot read T3's settings.
The pick records that it was for a reviewer. A review thread that stops on a
usage limit benches its member like any other, but the board never offers to
move it, as [Moving a limited thread](config.md#moving-a-limited-thread)
says.

**Reading pull requests.** In a review thread, including one started with
`reviewer-env -- <command>` outside T3, the `gh` link mints a
read-only installation token for the repository, as
[Route agents through the App](#route-agents-through-the-app) describes for
other agents. Without an installation that reaches the repository, `gh`
runs with no credentials, and most `gh` commands then stop and ask for a
login; the reviewer reads the change from its checkout instead.

**What it does not stop.** These are environment settings, not a sandbox.
The reviewer runs as you, so a command that reads a credential file by its
path, such as `~/.config/gh/hosts.yml` or the App's private key, or one that
puts your own git config back, still reaches it. A `gh` login kept in the
system keyring stays reachable through the keyring. For a Codex reviewer,
inspan does not read Codex's project config (`.codex/config.toml` in a
trusted checkout), enterprise cloud config, cloud or macOS managed
requirements, or macOS managed preferences. It accepts only pins in the
instance's launch arguments, which rank above project and cloud config, so
a trusted project's config cannot undo them. On Windows, where a
project's `set` entry in another case could still win, inspan accepts no
Codex reviewer. Managed requirements can still force a value such as
`allow_login_shell`.

Your own shell startup files do not reach a reviewer's commands as
exports, unless a Codex managed requirement forces a login shell. Codex and
Claude Code each run your login shell once when a session starts, to take a
snapshot of your shell. They then run every command as a plain
`<shell> -c`. `ZDOTDIR` keeps zsh from reading your
files there, and empty `BASH_ENV` and `ENV` do the same for bash and `sh`.
Codex puts the `set` variables back after it loads its snapshot, and
Claude Code's snapshot keeps no variable except `PATH`. So a variable that
your `~/.profile` or `~/.bashrc` exports during the snapshot does not reach
a command. The snapshot does keep functions and aliases. Codex's bash
snapshot sources `~/.bashrc`, and Claude Code's snapshot sources
`~/.bashrc` or `~/.zshrc` from your home folder whatever `ZDOTDIR` says. A
function or alias there that runs `gh` or git with your token, such as
`alias gh='GH_TOKEN=... gh'`, still reaches the reviewer. inspan checks
only the shells it finds named `zsh` and `bash`, so it does not check
another login shell such as fish.

On Windows, inspan checks Git Bash and the `cmd.exe` in `System32`. Claude
Code's PowerShell tool always passes `-NoProfile`, so it runs no
PowerShell profile, and inspan does not start PowerShell to check one. None
of the reviewer variables crosses into WSL, so `wsl gh`, or the `bash.exe`
in `System32` that starts WSL, runs with the gh login and git config inside
WSL.

The shell check runs each shell with the reviewer environment, `PATH` and
`HOME` only, and on Windows the system variables such as `SYSTEMROOT` and
`USERPROFILE`. A system startup file that changes a reviewer variable only
when some other variable from the agent's environment is set gets past it.

For a Claude Code reviewer, inspan does not run hooks to see what they
change. A hook runs any command, so inspan refuses an instance where one
can run at all: a hook in a settings file, an enabled plugin, which can
carry hooks, or a skill, agent or command that declares hooks. It does not
read a plugin's own files, so it refuses every enabled plugin, hooks or
not, and it does not count `disableAllHooks`. Some of what a Claude Code
session loads is out of its reach. Claude Code fetches server-managed
settings for a Team or Enterprise account when it starts, so a cached
`remote-settings.json` can be older than what the session gets, and an
account with none cached yet can still receive hooks. Plugins and skills
synced from your claude.ai account load without an `enabledPlugins`
entry. Skills under a directory T3 adds with `--add-dir`, such as the
review checkout, are not checked. And inspan does not judge the settings T3
passes Claude Code itself.

And none of this stops a command that reads your startup files on purpose,
such as `bash -l`, `zsh -i` or `source ~/.zshenv`, including a command you
hand to `reviewer-env --` itself: the files stay readable.
