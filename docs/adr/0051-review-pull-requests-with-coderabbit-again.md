---
status: accepted
date: 2026-12-09
---

# Review pull requests with CodeRabbit again

Supersedes [ADR 0032](0032-gate-merges-on-a-codex-review-status.md).

## Context and problem statement

Codex reviewed every pull request on GitHub, and the pre-PR review loop also
reviews each change with Codex. Both draw on the same Codex credits, which are
nearly spent, so every pull request cost two Codex reviews.

## Decision outcome

CodeRabbit reviews pull requests automatically again, and its approval
satisfies the `main` ruleset's one required approval. The `codex-review gate`
workflow is removed. Codex stays the pre-PR reviewer in the review loop, and
`@codex review` still works on request.

### Consequences

- Good: one Codex review per change instead of two.
- Bad: CodeRabbit's weekly limit can slow reviews to one an hour at high pull
  request volume, which is what ADR 0032 worked around.
