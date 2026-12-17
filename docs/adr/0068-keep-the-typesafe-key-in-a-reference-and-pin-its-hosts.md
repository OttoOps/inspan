---
status: accepted
date: 2026-12-16
---

# Keep the TypeSafe key in a reference and pin its hosts

## Context

[#1216](https://github.com/OttoOps/inspan/issues/1216) adds a client for
TypeSafe's System One API, so a board handler can ask Jev a bounded question
without starting a thread. That is the first paid API the service calls with a
key of its own, and every call sends request content off the machine. The
config file is something people paste into issues and the board shows in
Settings, so a key written into it leaks the first time anyone shares it.
Upstreams already resolve `${env:...}` and `${file:...}` references, though
they accept a literal value under a name that doesn't look secret.

## Considered options

1. Take only one reference for `typesafe.apiKey`, read it on every call, and
   send only to the two TypeSafe hosts.
2. Accept a literal key in `config.json` and redact it wherever the config is
   shown.
3. Keep the key in the store and manage it only through the board.

## Decision

Chosen option 1.

- **One reference.** `typesafe.apiKey` must be exactly one `${file:...}` or
  `${env:...}` reference, parsed by the upstream reference parser, with no
  literal text around it. Config load, `inspan config set` and a Settings save
  all refuse anything else, with an error that names the field without
  showing its value. The service reads the reference on every call and keeps
  no copy, so a replaced or removed key takes effect on the next call with no
  restart.
- **Two hosts.** `typesafe.baseUrl` is `https://api.typesafe.ai` or
  `https://api.us.typesafe.ai` and nothing else. The client sends over https
  only, follows no redirect and ignores proxy settings. Tests reach a local
  server through a constructor compiled only for tests, which no config value
  can select.

Redacting a literal key everywhere it might show, option 2, depends on finding
every place, and the config file itself still holds the key in plain text.
Option 3 suits the Settings panel that a later pull request adds, which writes
an inspan-managed key file and points the reference at it. A reference still
lets someone keep the key in a secrets manager's environment or their own
file.

## Consequences

Someone who only has the key has to put it in a file or an environment
variable before inspan can use it. Reading the file on each call costs a small
read per request, which is cheap next to a network round trip. A proxy that a
network requires can't carry TypeSafe traffic. Supporting a third TypeSafe
region, or a proxy, means superseding this ADR, as would letting the sandbox
name a host.
