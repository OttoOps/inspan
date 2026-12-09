---
status: accepted
date: 2026-12-09
---

# Choose the pull request reviewer without an ADR

Supersedes [ADR 0032](0032-gate-merges-on-a-codex-review-status.md).

## Context and problem statement

ADR 0032 recorded a switch from CodeRabbit to Codex as the pull request
reviewer. Which tool reviews is a matter of cost, quota and quality that changes
often; Codex credits running low is reason enough to switch back. Recording each
switch as an ADR treats a tool choice as architecture.

## Decision outcome

Every pull request to `main` gets an automated AI review before merge, and its
findings block merge until resolved. That requirement is the decision. Which
reviewer does it (CodeRabbit, Codex or another) is an implementation detail,
switched at will without an ADR. The current reviewer and how it gates merges
are described in `.github/CONTRIBUTING.md`; dropping automated review
altogether would need a new ADR.

### Consequences

- Good: switching reviewers is a config and docs change, not a decision record.
- Bad: the history of reviewer switches lives in git, not in `docs/adr/`.
