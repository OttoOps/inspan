# GitHub App for agents

Agent sessions call the GitHub API through `gh`, through t3cm's own `gh`
calls, and through git pushes. When they all sign in as one person, they
share that person's rate limit. A GitHub App installation has its own limit,
so `inspan github-app` mints installation tokens for agents to use instead.
[ADR 0029](https://github.com/OttoOps/t3-codemode/blob/main/docs/adr/0029-agent-github-traffic-through-an-app.md)
records the decision.

This page covers registering the App, setting it up in the config, and the
commands that mint tokens. Agent sessions do not use the tokens yet. Wiring
`GH_TOKEN` and the git credential helper into agent sessions comes in a later
change.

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

[Configuration](config.md#github-app) describes the keys.

## Mint a token

```sh
inspan github-app token --owner OttoOps
inspan github-app token --repo OttoOps/t3-codemode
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

## Git credential helper

```sh
printf 'protocol=https\nhost=github.com\npath=OttoOps/t3-codemode.git\n\n' | inspan github-app credential get
```

`credential` answers git's
[credential helper protocol](https://git-scm.com/docs/gitcredentials). For
`get` on an `https` URL on github.com, it answers with the user name
`x-access-token`, the installation token as the password, and the token's
expiry. It reads the owner from the request's `path`, so git must send the
path, which it does only with `credential.useHttpPath` set for github.com.

It answers nothing, and git goes on to its other helpers, when:

- the host is not github.com, or the request has no path;
- the owner has no installation of the App;
- `githubApp` is not set;
- minting fails. It then prints one line on standard error.

It ignores `store` and `erase`.
