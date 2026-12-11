# Inspan

Inspan is a Code Mode MCP service and workflow layer for coding-agent harnesses,
in the style of Cloudflare's Code Mode. It supports T3 Code. It puts T3 Code's
MCP tools, and the tools of any other MCP servers you configure (upstreams),
behind two tools, `search` and `execute`. Instead of 74
tool schemas (about 166k chars of JSON) in every session, a client sees two
tools (about 3.3k chars for the whole `tools/list`). The model finds what it
needs with code over a catalog, then runs code against that catalog in a
sandbox.

Beyond T3 Code's tools, the sandbox carries:

- any other MCP server as an upstream, under its own namespace,
- a persistent memory store (`mem`, `vars`),
- a thread-workflow layer (`wf`): parent and child links between threads,
  gates, wakes and a watcher that nudges stalled threads,
- a local web board that acts as the root overseer for ticket threads.

![Inspan Dispatch board showing Needs you decision cards, Initiatives rollup, Issues in progress, and PRs in progress](screenshots/01-dispatch-board.png)

Status: prototype. It builds and passes its tests on Linux and macOS, and
installs as a per-user service on Linux, macOS and Windows. Windows CI and
Windows release binaries are paused until we have a code-signing certificate,
so v0.6.0 is the last release with a Windows archive
([#123](https://github.com/OttoOps/inspan/issues/123)).

## Where to go next

- [Getting started](getting-started.md): requirements, install on each OS, and
  the `inspan` commands.
- [Configuration](config.md): the config file, its defaults, and where state
  lives.
- [The two tools](tools.md): `search` and `execute`, with examples.
- [Execute globals](globals.md): `t3`, upstream namespaces, `tools`, `mem`,
  `vars`, `wf` and `console`.
- [The board](board.md): decision cards, the feed, the ask box and the HTTP
  routes.
- [Upstreams](upstreams.md): wrap any MCP server over stdio or HTTP.
- [Security model](security.md): what the service trusts and what it shuts out.
- [Troubleshooting](troubleshooting.md): the usual failures and how to read
  them.
- [API reference](api.md): the TypeScript declarations the site build generates
  from `inspan types`.
- [Contributing](contributing.md): the contribution guide, the security policy
  and the development checks.

CI builds this site from the `docs/` directory of the
[repository](https://github.com/OttoOps/inspan) and redeploys it on every
push to `main`.
