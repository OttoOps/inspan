# Benchmark: review briefs on #461

December 2026. Every reviewer reviewed the same commit of #461, "feat(board):
dictate into Ask and card replies" (`1cf8b409`, about 1,100 added lines).
CodeRabbit's first round reviewed that commit too. Each review was scored
against a list of real defects in that commit, built from every reviewer's
findings and checked against the code.

## Method

- **Defects.** G1-G22 come from earlier rounds: CodeRabbit's four review rounds,
  14 PR-Agent, Codex and long-context reviews, and verifiers who read the code
  and T3 Code's source. This round's reviews added G23-G28, six minor or nit
  defects. Weights: major 3, minor 1, nit 0.25; a defect that is only partly
  valid counts half. G1-G22 weigh 24.75.
- **Scoring.** One verifier agent per group of reviews ruled each finding
  valid, partly valid, invalid or not a defect, and mapped it to a defect only
  when it described the same failure. Weighted recall is the share of defect
  weight a review caught. Strict precision counts partly valid findings as
  half.
- **Setup.** Each run reviewed its own copy of an exact replay of the commit,
  with author details removed. It could read the whole repository and T3 Code's
  source on the same machine. Every run was given the pull request description
  as it stood when CodeRabbit reviewed this commit. A later version of the
  description describes a fix for G3, and it had leaked into an earlier
  prototype's prompt; that prototype is rerun here as "whole-project prompt".

## Configurations

| Configuration | Model | Runs |
|---|---|---|
| Current loop brief: the first-round brief the review loop sent on #461, pointed at this commit | GPT-6.2 Sol high, `codex exec` | 3 |
| Rewritten brief: read the whole project, description as claims to verify, probes encouraged, severity by impact, up to 15 findings, verdict last | GPT-6.2 Sol high, `codex exec` | 3 |
| Whole-project prompt (the earlier prototype, with the correct description) | GPT-6.2 Sol high, `codex exec` | 2 |
| Rewritten brief | Claude Opus 5.5 high, `claude -p` | 2 |
| Rewritten brief | Gemini 4 Neon high, `agy -p` | 3 |

## Results

Weighted recall is over G1-G22, so it compares with the earlier rounds:
CodeRabbit round 1 scored 42.4% and the best diff-only PR-Agent run 27.3%.

| Configuration | Weighted recall, mean (range) | Strict precision, mean | Findings per run | Time per run |
|---|---|---|---|---|
| Current loop brief | 5.1% (5.1-5.1) | 54% | 4-5 | 96-414 s |
| Rewritten brief, Sol | **56.6%** (35.4-75.8) | 77% | 12-15 | 412-593 s |
| Whole-project prompt, Sol | 49.0% (47.5-50.5) | 78% | 11-12 | 313-374 s |
| Rewritten brief, Opus | 22.7% (21.2-24.2) | 65% | 6-8 | 473-501 s |
| Rewritten brief, Neon | 32.0% (26.8-38.9) | 85% | 6-9 | 755-877 s |

Per run:

| Run | Findings | Valid / partly / invalid / not a defect | Strict precision | Weighted recall | Majors caught |
|---|---|---|---|---|---|
| current-1 | 5 | 2 / 1 / 0 / 2 | 50% | 5.1% | - |
| current-2 | 4 | 2 / 1 / 0 / 1 | 62% | 5.1% | - |
| current-3 | 5 | 2 / 1 / 0 / 2 | 50% | 5.1% | - |
| rewritten-1 | 14 | 6 / 5 / 0 / 3 | 61% | 35.4% | G3 |
| rewritten-2 | 12 | 10 / 2 / 0 / 0 | 92% | 58.6% | G1, G3 |
| rewritten-3 | 15 | 10 / 4 / 0 / 1 | 80% | 75.8% | G1, G3, G4 |
| whole-project-1 | 12 | 8 / 4 / 0 / 0 | 83% | 47.5% | G3 |
| whole-project-2 | 11 | 7 / 2 / 0 / 2 | 73% | 50.5% | G1, G4 |
| opus-1 | 8 | 5 / 0 / 1 / 2 | 62% | 21.2% | G2 |
| opus-2 | 6 | 4 / 0 / 1 / 1 | 67% | 24.2% | G1, G3 |
| neon-1 | 6 | 5 / 1 / 0 / 0 | 92% | 30.3% | G1, G2 |
| neon-2 | 9 | 6 / 2 / 0 / 1 | 78% | 38.9% | G1, G3 |
| neon-3 | 7 | 5 / 2 / 0 / 0 | 86% | 26.8% | G1 |

Combining runs (union of the defects caught, over G1-G22):

| Combination | Weighted recall |
|---|---|
| Two rewritten-brief Sol runs, mean of the three pairs | 70.4% |
| One rewritten-brief Sol run plus one Opus run, mean of the six pairs | 66.8% |
| One rewritten-brief Sol run plus one Neon run, mean of the nine pairs | 68.6% |
| Two Neon runs, mean of the three pairs | 45.6% |
| All three rewritten-brief Sol runs | 75.8% |
| Both whole-project runs | 77.8% |
| All three Sol runs plus all three Neon runs | 92.4% |

## What it shows

- **The brief is most of the gap.** The same model on the same commit went
  from 5.1% with the current brief to 56.6% on average with the rewritten one.
  The current brief returned four or five findings, led every time by the same
  overstated "blocker", and caught no major defect in any run.
- **The rewritten brief beats CodeRabbit's first round on average** (56.6%
  against 42.4%), at higher precision than diff-only review. Its weakest run
  (35.4%) is below CodeRabbit.
- **Runs vary a lot.** The three rewritten-brief runs ranged from 35% to 76%.
  A second sample of the same model is the cheapest gain: two runs averaged
  70.4%.
- **Opus and Neon did not add much here.** With the same brief Opus scored
  22.7% and Neon 32.0%. Neon was the most precise reviewer (85% strict
  precision) and one Neon run found G2, which no Sol run did, but it took
  12-15 minutes a run. Pairing either with a Sol run did slightly worse than
  pairing two Sol runs (66.8% and 68.6% against 70.4%). This is one pull
  request, so it does not settle which second reviewer is best.
- **The leaked description inflated the earlier prototype by a few points,
  not a lot.** Rerun with the correct description, it scored 47.5% and 50.5%,
  against 52.5% before; one rerun still found G3.

## Limits

- One pull request, in one area of the code, with two or three runs per
  configuration.
- One verifier per group of reviews, not two independent judges. Earlier
  rounds had two judges, who agreed on every metric.
- The runs could read T3 Code's source, which CodeRabbit cannot.
- G23-G28, and four nits the Neon runs found, were found by the reviews being scored; the recall figures above
  leave them out.
- The current brief was run on Sol through `codex exec`; on #461 itself the
  loop ran on a different model and reviewed an earlier commit.
