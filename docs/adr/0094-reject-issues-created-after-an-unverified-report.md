---
status: accepted
date: 2026-12-21
---

# Reject issues created after an unverified report

## Context

When GitHub is unavailable, a thread can report an issue before the board
knows its node id. [ADR 0069](0069-verify-a-reported-issue-before-trusting-its-state.md)
allowed the reporting machine's clock to run up to a minute behind GitHub's.
That minute also lets a replacement issue at the same address take over the
report. A background check can bind the replacement to the original thread
before anyone reports the replacement ([#1244](https://github.com/OttoOps/inspan/issues/1244)).

## Decision

This supersedes the clock allowance in ADR 0069. On both a retry and a
background check, accept a first node id for an existing unverified report
only within the hour ending at the report time. Include the same second
because the board records times to the second. Keep the address checks.
Once verified, the node id decides identity.

## Consequences

The order of a retry and a background check no longer decides which thread
gets the issue. If the reporting clock lags, the original report can stay
unverified and a verified retry can add a separate entry. Checking for a
second report before applying the allowance would miss replacements that
GitHub returns before the second thread reports them.
