# Building an AI pull request reviewer that rivals CodeRabbit

December 2026. CodeRabbit gives the most useful reviews of any reviewer tried
on this project, but at this project's pull request volume its rate limits
make reviews get skipped. The local review loops, which hand the change to
another model, find much less. This folder asks how to build a reviewer that
matches or beats CodeRabbit on finding real defects.

| File | Contents |
|---|---|
| [methods.md](methods.md) | How strong AI reviewers are built, with measured effects and sources |
| [options.md](options.md) | Hosted and self-run reviewers: limits, pricing, model access, published evidence |
| [benchmark.md](benchmark.md) | The current review-loop brief against a rewritten one, scored on #461 |

Related: [ai-pr-reviewers-2026-11.md](../ai-pr-reviewers-2026-11.md) (how 45
community projects run AI review, and the security of their setups) and
[coderabbit-rounds-2026-11](../coderabbit-rounds-2026-11/) (what repeated
CodeRabbit rounds did to #78 and #80).

## Conclusions

1. **Drop PR-Agent.** On a 22-defect benchmark of #461 it sees only the
   diff, makes one model call and has no tools. Its best run, with GPT-6.2 Sol,
   found 27% of the severity-weighted defects. The same model run as an agent
   with `codex exec` and a good brief found 57% on average.
2. **The local loops are limited by their brief, not their model.** The
   reviewer is an agent with full access, but the brief limits it to the
   diff, omits the pull request description (written after the review), asks
   for a verdict as early as possible, and classes other paths and rare cases
   as nits. On #461 that brief, given to GPT-6.2 Sol, caught 5% of the
   weighted defects in each of three runs. A rewritten brief, given to the same
   model, caught 57% on average (35-76%), against 42% for CodeRabbit's first
   round ([benchmark.md](benchmark.md)).
3. **CodeRabbit's recall is near the top of the market; its precision is
   not.** On Martian's independent benchmark it has recall 59.5 against a best
   of about 66, and precision 32.6, the lowest of the established tools.
   Beating it on defects found is realistic.
4. **The throttling can be bought away, but not by a plan upgrade.** The
   binding limit is weekly (60-80 included reviews per 7 days, then one an
   hour). At about 130-195 reviews a week, only usage-based reviews ($0.25 per
   reviewed file, with a spending cap) remove it.
5. **A local 27B-class model is not a primary reviewer.** Nothing published
   supports it. It may be useful later as an extra sample or a triage pass.

## What the evidence supports, strongest first

1. The strongest model at high reasoning effort.
2. An agent that explores the repository and is prompted to find problems.
   Cautious prompts cost recall even with good agents.
3. Several independent reviews, ideally from different model families, with
   their findings combined.
4. The pull request description and issue, given as claims to check.
5. Targeted context (callers, callees, the other side of each boundary), not
   bulk context.
6. A separate verification pass that must show evidence, tuned so it does not
   cut recall.

Weaker evidence: short scoped repository rules, learning from fixed and
ignored findings (helps precision), running code to confirm, specialist
sub-agents, fine-tuning (company scale only), and severity triage with a
findings ledger (helps the loop converge, not recall).

## Recommended setup

**Before the pull request (the review loop):**

- The reviewer may read the whole project: callers, callees, the other side
  of each boundary, configuration and security policy. Out of scope limits
  what is reported, never what is read.
- The pull request description and acceptance criteria are written before the
  review and passed as claims to verify, with the author's test results.
- Up to about 15 findings ordered by severity, each naming the code outside
  the diff it relies on and when the problem shows up, with the verdict last.
- Cheap probes are encouraged (existing tests, throwaway scripts), and each
  finding says whether it was reproduced or only read.
- Severity follows impact and likelihood. Wrong-target sends, data loss,
  disclosure, wedges on normal paths, broken boundary contracts and broken
  documentation promises are never nits.
- On non-trivial changes, two independent first-round reviews, findings
  combined and checked. On #461 a second GPT-6.2 Sol run added more than a
  Claude Opus run (70% against 67% for the pair). Later rounds use one
  reviewer on open findings and changed code, with a round cap.

**At pull request time:**

- Codex cloud review (`@codex review`), included in the ChatGPT plan with its
  own review allowance. It posts only P0 and P1 findings.
- CodeRabbit once per pull request as the final check: started by a label or
  with incremental reviews off, usage-based overflow with a monthly cap, and
  a re-request after a rate-limit notice instead of a skipped review.
