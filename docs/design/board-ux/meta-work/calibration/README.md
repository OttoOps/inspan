# Meta-work judging calibration dry-run

Artifacts from the Phase 3 ([#383](https://github.com/OttoOps/t3-codemode/issues/383))
calibration dry-run scoring v0.18.0 Dispatch and Workspace against the Phase 1
cohort anchors under the Phase 2 deterministic fixture. Analysis and
post-calibration wording fixes live in [`../baseline.md`](../baseline.md), and
the protocol lives in [`../judging-strategy.md`](../judging-strategy.md).

## Files

| File | Contents |
| --- | --- |
| [`build_packets.py`](build_packets.py) | De-identifies stills (pixel-masks product titles, logos and the `T3` prefix; slices tall 390 px captures into readable strips) and generates isolated Layer 1 cold-reader packets, independently randomized (or `--key`-replayed) Layer 2 judge packets, `key.json` and `manifest.json`. Requires a fresh output directory (or `--force`). |
| [`score_calibration.py`](score_calibration.py) | Deterministically grades all 12 Layer 1 cold-reader responses against the Phase 2 ground truth and `manifest.json` (including scripted `Z5` path status), and computes Layer 2 cross-judge means, positive-anchor medians, inter-judge spread, Krippendorff's interval alpha and ceiling/floor diagnostics. |
| [`test_score_calibration.py`](test_score_calibration.py) | `unittest` regression cases for the scorer's checks, taken from the Iteration 1 round 2 replies. Run with `python3 -m unittest discover -s docs/design/board-ux/meta-work/calibration`. |
| [`key.json`](key.json) | Per-judge letter-to-subject key and presentation order for the committed Layer 2 calibration run (never placed inside any judge packet). |
| [`manifest.json`](manifest.json) | Measured per-tier Layer 1 capture manifest (image dimensions, `capture_method`, scripted interaction counts vs full-page slice viewport-height scroll lower bounds, probe `evidence_tags` and `scripted_z5_path` from `current/metrics.json`). |
| `layer1-<tier>-<model>.json` | Raw JSON replies from 12 isolated cold-reader runs across 3 model families (`claude-sonnet-5-5`, `gpt-6.1-sol`, `gemini-3.8-flash`) on 4 tiers (`dispatch-landing`, `workspace-landing`, `dispatch-full`, `workspace-full`). |
| `layer2-<judge>.json` | Raw JSON scores, one-sentence image-cited evidence and `slop_flags` from 3 independent judges across 3 model families (`claude-opus-5-5`, `gpt-6.2-sol`, `gemini-4-carbon`) over 13 blinded subjects. |
| [`summary.json`](summary.json) | Machine-generated output of `score_calibration.py` backing every table in [`../baseline.md`](../baseline.md). |

## How to reproduce

Rebuild the exact blinded packets cited by the committed calibration replies
into a fresh scratch directory outside the repo (packets are omitted from git
to avoid duplicating the WebP images in `current/` and `references/`):

```sh
python3 docs/design/board-ux/meta-work/calibration/build_packets.py \
  docs/design/board-ux/meta-work /tmp/meta-work-packets-replay \
  --key docs/design/board-ux/meta-work/calibration/key.json
```

Generate freshly randomized packets for a new judging round into a fresh output
directory (pass `--candidate-dir <dir>` or `--round-manifest <json>` to include
baseline and candidate board subjects in the same round; reusing a non-empty
directory fails unless `--force` is passed):

```sh
python3 docs/design/board-ux/meta-work/calibration/build_packets.py \
  docs/design/board-ux/meta-work /tmp/meta-work-packets-new \
  --candidate-dir /path/to/candidate-captures
```

Re-score the committed calibration outputs:

```sh
python3 docs/design/board-ux/meta-work/calibration/score_calibration.py \
  docs/design/board-ux/meta-work/calibration
```
