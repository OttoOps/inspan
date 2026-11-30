# Iteration 1 mockup blind evaluation

Committed artifacts from the final blind evaluation round of the Iteration 1
board mockups (Dispatch and Workspace) for epic
[#380](https://github.com/OttoOps/t3-codemode/issues/380) / sub-issue
[#384](https://github.com/OttoOps/t3-codemode/issues/384), executed under the
[#383](https://github.com/OttoOps/t3-codemode/issues/383) protocol
([`../../judging-strategy.md`](../../judging-strategy.md),
[`../../baseline.md`](../../baseline.md)). Full analysis and design synthesis
live in [`../../iteration-1-design.md`](../../iteration-1-design.md#6-pre-build-blind-evaluation-results-383-protocol).

## Outcome summary

Both Iteration 1 layouts pass **all four ship conditions** (Automated Gates +
Layer 1 cold-reader probes + Layer 2 comparative judging on the 7 new C/M/Z
criteria + Condition 4 non-regression across all 15 U/P/N/R/G criteria with 0
shared slop defects):

| Layout | Cond 1 (Auto) | Cond 2 (L1 Landing / Full) | Cond 3 (L2 C/M/Z + Slop) | Cond 4 (15 Non-Reg) | Overall |
| --- | --- | --- | --- | --- | --- |
| `board_dispatch_iter1` | `12/12` PASS | `97.6%` wtd (`95.2%` exact) / `100%`, `0` CMs | PASS (`C +2.22`, `M +2.89`, `Z +2.67`, `0` shared slop) | PASS (`0` regressions) | **PASS** |
| `board_workspace_iter1` | `12/12` PASS | `95.2%` wtd (`90.5%` exact) / `100%`, `0` CMs | PASS (`C +2.11`, `M +2.89`, `Z +2.34`, `0` shared slop) | PASS (`0` regressions) | **PASS** |

- **Layer 2 inter-judge reliability (15 blinded subjects: 11 Phase 1 anchors +
  same-round v0.18.0 Dispatch/Workspace + Iteration 1 Dispatch/Workspace):**
  - 7 new C/M/Z criteria: `alpha = 0.750`, within-1 agreement `93.3%`
  - All 22 criteria: `alpha = 0.700`, within-1 agreement `88.5%`
- **Panel models (all 3 required model families, zero context shared with the
  builder thread):**
  - Layer 1 cold readers (12 candidate runs + 12 baseline runs):
    `claude-sonnet-5-5`, `gpt-6.1-sol`, `gemini-3.8-flash`
  - Layer 2 comparative judges (3 independent letter assignments & orderings):
    `claude-opus-5-5` (`effort: high`), `gpt-6.2-sol` (`reasoningEffort: high`),
    `gemini-4-carbon` (`thought_level: high`)

## Files

| File | Contents |
| --- | --- |
| [`key.json`](key.json) | Per-judge randomized letter-to-subject key and presentation order for the 15-subject Layer 2 blind run (never shown to any judge). |
| [`manifest.json`](manifest.json) | Measured per-tier Layer 1 capture manifest covering both v0.18.0 baseline tiers and Iteration 1 candidate tiers (including audited `scripted_z5_path` from `captures/metrics.json`). |
| `layer1-iter1-<layout>-<tier>-<model>.json` | 12 raw JSON replies from isolated blind cold-reader runs on Iteration 1 Dispatch and Workspace (`landing` and `full` tiers across 3 model families). |
| `layer1-<layout>-<tier>-<model>.json` | 12 baseline v0.18.0 Layer 1 cold-reader replies (copied from `../../calibration/` so `score_calibration.py` computes exact same-suite landing gains). |
| `layer2-<judge>.json` | 3 raw JSON Layer 2 scoring files covering all 15 blinded subjects across all 22 criteria (`C7`-`C9`, `M9`-`M11`, `Z6`, `U12`-`U13`, `P4`-`P6`, `N3`-`N5`, `R1`-`R6`, `G5`) plus per-subject `slop_flags`. |
| [`summary.json`](summary.json) | Machine-generated output of `score_calibration.py` including `candidate_audit` for Conditions 2, 3 and 4. |

## How to reproduce

Rebuild the exact blinded PNG packets used for this evaluation into a scratch
directory outside the repo (PNG packets are omitted from git to avoid
duplicating `current/`, `references/` and `mockups/captures/` WebP stills):

```sh
python3 docs/design/board-ux/meta-work/calibration/build_packets.py \
  docs/design/board-ux/meta-work /tmp/meta-work-iter1-replay \
  --candidate-dir docs/design/board-ux/meta-work/mockups/captures \
  --candidate-label iter1 \
  --key docs/design/board-ux/meta-work/mockups/evaluation/key.json
```

Re-score the committed blind replies and verify `summary.json`:

```sh
python3 docs/design/board-ux/meta-work/calibration/score_calibration.py \
  docs/design/board-ux/meta-work/mockups/evaluation
```
