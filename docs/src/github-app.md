# GitHub App for agents

Agent sessions call the GitHub API through `gh`, through Inspan's own `gh`
calls, and through git pushes. When they all sign in as one person, they
share that person's rate limit. A GitHub App installation has its own limit,
so `inspan github-app` mints installation tokens for agents to use instead.
[ADR 0029](https://github.com/OttoOps/inspan/blob/main/docs/adr/0029-agent-github-traffic-through-an-app.md)
records the decision.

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
   choose the repositories that agents work in.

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
```

`token` prints an installation token for the account that owns the
repositories, ready for `GH_TOKEN`. It looks up the installation for that
account, signs a short-lived App JWT, and trades the JWT for a token that
GitHub lets live for an hour. It exits 1 when the account has no installation
of the App or when minting fails.

`token` caches tokens in `github-app-tokens.json` in the
[state directory](config.md#state), with mode `0600`, and reuses a cached token
until 5 minutes before it expires, so a run of commands mints one token an hour
for each installation. The cache also keeps each installation lookup. When a
cached installation stops answering because the App was installed again,
`token` looks the account up once more. Changing `appId` starts a fresh cache.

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
  `GH_TOKEN` to an installation token for the repository's owner. The link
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
  repository each push goes to and the helper picks that repository's owner.
  `gh`'s helper ignores the path, so your own git keeps working the same way.

`inspan github-app setup --remove` undoes both, and the uninstallers run it.
It leaves `useHttpPath` set when it was set before `setup` ran.

To find the owner for `gh`, the link looks at these, in order:

1. `-R` or `--repo`,
2. `GH_REPO`,
3. an argument that is a pull request or issue URL on github.com,
4. a `repos/OWNER/...` path given to `gh api`,
5. the current repository's remote, as `gh` picks it, which is the one `gh
   repo set-default` chose, else `origin`.

A command that names no owner, such as `gh search repos`, or a repository on
another host, runs with your own login. So does a command with a pull request
or issue URL argument whose owner differs from the one the link picked. So does every `gh` call that already
has `GH_TOKEN` or `GITHUB_TOKEN` set, and every one with `GH_HOST` set to a
host other than github.com.

**Your own login stays the fallback.** In an agent session, `gh` and git use
your own login, after one line on standard error, when:

- `githubApp` is not set;
- the owner has no installation of the App;
- minting fails.

An owner without an installation is looked up again after 15 minutes, and
it warns only on a fresh lookup. To use a new installation sooner, run
`inspan github-app token --owner <owner>`, which always looks again.

**Opting out.** `INSPAN_GITHUB_APP=off` in a session's environment turns the
routing off for that session.

**Identity checks.** An installation token cannot read `/user`, so in an
agent session `gh api user` fails with `Resource not accessible by
integration`. That failure means `gh` runs as the App. To see your own login
from an agent session, run `INSPAN_GITHUB_APP=off gh api user -q .login`.
Commits keep your git identity and your DCO signoff. Pull requests an agent
opens with `gh` show the App's bot as their author.

**The service's own calls.** The service's `gh` calls run with an
installation token when every repository they name has one owner, which
covers its batched reads. Writes that name only node IDs, such as adding a
label, linking issues or setting an issue's status, use the owner of the
repository they change, and of both repositories when they link two issues.
Merges and merge-queue entries stay on your own login, which keeps your
rights on the repository's rules. When minting fails,
the service logs one warning for each owner and reason. `inspan update` checks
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
expiry. It reads the owner from the request's `path` when git sends one, which
it does with `credential.useHttpPath` set. Otherwise it reads the remotes of
the repository git runs it in, and answers only when all of their github.com
URLs share one owner after `insteadOf` and `pushInsteadOf` rewrites, so a fork
with an `upstream` remote keeps your own login. `setup` sets `useHttpPath`, so
the path is there unless you unset it.

It answers nothing, and git goes on to its other helpers, when:

- the process is not in an agent session, or `INSPAN_GITHUB_APP` is `off`;
- the host is not github.com;
- the request has no path and the repository's remotes name more than one
  owner, or none;
- the owner has no installation of the App;
- `githubApp` is not set;
- minting fails;
- git's credential helpers for github.com, including a repository's own
  config and helpers scoped to a repository path, list a helper other than
  `gh`'s, because git would hand that helper the token after a push.

The last four print one line on standard error.

It ignores `store` and `erase`.
