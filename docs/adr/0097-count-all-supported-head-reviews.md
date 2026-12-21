---
status: accepted
date: 2026-12-21
---

# Count all supported reviews of the head commit

Supersedes [ADR 0051](0051-choose-the-pull-request-reviewer-without-an-adr.md).

## Context and problem statement

When the selected reviewer ran out of credits, the gate ignored an approval
from another supported reviewer on the same head. The selection could also
hide a request for changes. A maintainer had to intervene even when the
available reviews settled the decision.

## Considered options

- Add more reviewers to the repository variable. This also changes when
  throttling permits a first-party fallback and requires ongoing coordination
  with review providers.
- Read all supported verdicts and use the variable only to direct retries
  and decide when throttling permits the fallback.

## Decision outcome

Use all supported verdicts. A rejection blocks the head. In the absence of
a rejection, one passing review suffices. Only when neither is available
does the gate consult `AI_REVIEWER`. The contribution guide describes each
provider's signals and the first-party review-loop fallback.

Keep the single required status, human skips, release exemption, code owner
reviews and thread resolution. A bot review cannot substitute for a required
human approval.

The job that writes statuses fetches the evaluator by the Git blob ID in
the workflow and verifies the ID before execution. It never checks out a
branch. This preserves the trust boundary of ADRs 0060 and 0061 while
letting CI exercise the same Python script. The App cannot change the pin.

## Consequences

- A reviewer can accept or block a head even when automatic reviews are off.
- The gate reads all providers on each evaluation. Unavailable review data
  can prevent a pass.
- Editing the evaluator requires a matching workflow update. CI checks the
  pin against the script.
