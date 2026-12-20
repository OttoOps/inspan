---
status: accepted
date: 2026-12-20
---

# Refresh release offers on push

## Context

In [#1408](https://github.com/OttoOps/inspan/issues/1408) the board still
offered 0.118.0 thirteen minutes after GitHub published 0.119.0. An hourly
check leaves that window open even though the installer looks up the latest
release again. GitHub cannot deliver a webhook directly to every private
installation.

## Considered options

1. Shorten the polling interval for every installation.
2. Check only when the user opens the update panel.
3. Subscribe once per service and recheck on demand.

## Decision

Choose option 3. After publication, a separate GitHub Actions job presents a
short-lived OIDC identity to the relay. The relay verifies the repository,
tag and workflow before announcing the release through ntfy. A notification
failure leaves the published artifacts available.

The service listens to a bounded, newline-delimited JSON stream over HTTPS.
Opening the stream, receiving a message or opening the offer triggers a
lookup against the configured release source. Only that lookup can change
the offer. The relay has no authority to choose a download or start an
installation. The existing board stream carries the changed offer to all
tabs.

## Consequences

The relay sees the public IP of each subscriber. No inbound port, account
or subscriber credential is required. Turning off update checks stops the
connection. Turning off only push keeps hourly checks, as does selecting
a different release source.

On a disconnect, the service retries with backoff and uses hourly checks
until the stream returns. A missed publication on a healthy stream can
remain unseen until the panel opens, the stream reconnects or the service
restarts. The CLI continues to share the cache without subscribing.
