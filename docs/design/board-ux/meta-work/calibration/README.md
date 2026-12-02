# Meta-work judging calibration dry-run

Artifacts from the Phase 3 ([#383](https://github.com/OttoOps/t3-codemode/issues/383))
calibration dry-run scoring v0.18.0 Dispatch and Workspace against the Phase 1
cohort anchors under the Phase 2 deterministic fixture. Analysis and
post-calibration wording fixes live in [`../baseline.md`](../baseline.md), and
the protocol lives in [`../judging-strategy.md`](../judging-strategy.md).

The scripts also build and score rounds under the
[#525](https://github.com/OttoOps/t3-codemode/issues/525) panel: new Layer 2
seats, the perception tier and the visual-presentation questions. The
committed calibration run predates it and replays unchanged.

## Files

| File | Contents |
| --- | --- |
| [`panel.py`](panel.py) | Every seat's family, exact model and effort. `build_packets.py` writes the round's panel into `manifest.json` `_round.panel`. |
| [`build_packets.py`](build_packets.py) | De-identifies stills (pixel-masks product titles, logos and the `T3` prefix; slices tall 390 px captures into readable strips) and generates isolated Layer 1 cold-reader packets, independently randomized (or `--key`-replayed) Layer 2 judge packets, `key.json` and `manifest.json`. Requires a fresh output directory (or `--force`). |
| [`score_calibration.py`](score_calibration.py) | Deterministically grades all 12 Layer 1 cold-reader responses against the Phase 2 ground truth and `manifest.json` (including scripted `Z5` path status), and computes Layer 2 cross-judge means, positive-anchor medians, inter-judge spread, Krippendorff's interval alpha and ceiling/floor diagnostics. |
| [`perception_packets.py`](perception_packets.py) | The #525 packet additions: glance packets, Set-of-Mark region marks, the presentation section, owner rules, pairwise pairs and negative anchors. |
| [`perception_scoring.py`](perception_scoring.py) | Scores the #525 additions for `score_calibration.py`: the glance tier, the owner's `G1` looks, the measured checks, mark citations, owner rules, pairwise choices and contradictions with measurement. |
| [`g1_variant.py`](g1_variant.py) | Writes a fresh `G1` fixture variant per layout from the `#67` live state, with new numbers and replies, and its `truth.json`. |
| [`perception.js`](perception.js), [`perception.sh`](perception.sh) | Playwright pass that captures the `G1` and landing stills and reads text colours, x-heights, control cues, pane and card boxes, prompt lines and the text before each card's action. |
| [`perception.py`](perception.py) | Turns `perception.sh` reports into `perception.json`: WCAG 1.4.3 and 1.4.11, APCA, x-height in px and degrees, lines and identifiers per card, characters before the action, density and clutter per pane. |
| [`clutter.py`](clutter.py) | Feature Congestion pooled per region, promoted from `../research/pilot/clutter.py`. |
| [`perception-reference.json`](perception-reference.json) | The measured checks on the round 2 `G1` stills the owner could not read (`src/board.html` at `10f34c92` replayed against `live/state.json`). `score_calibration.py` reports them beside every round's candidate and baseline. |
| [`negative-anchors.json`](negative-anchors.json) | The round 2 `G1` stills the owner could not read and the owner's words, pinned in every candidate-round judge packet. |
| [`test_perception.py`](test_perception.py) | `unittest` cases for the #525 path: `--key` replays of this run and round 2, contrast and identifier checks, `G1` grading, and a synthetic round built, replayed and scored end to end. |
| [`test_score_calibration.py`](test_score_calibration.py) | `unittest` regression cases for the scorer's checks, taken from the Iteration 1 round 2 replies. Run with `python3 -m unittest discover -s docs/design/board-ux/meta-work/calibration`. |
| [`key.json`](key.json) | Per-judge letter-to-subject key and presentation order for the committed Layer 2 calibration run (never placed inside any judge packet). |
| [`manifest.json`](manifest.json) | Measured per-tier Layer 1 capture manifest (image dimensions, `capture_method`, scripted interaction counts vs full-page slice viewport-height scroll lower bounds, probe `evidence_tags` and `scripted_z5_path` from `current/metrics.json`). |
| `layer1-<tier>-<model>.json` | Raw JSON replies from 12 isolated cold-reader runs across 3 model families (`claude-sonnet-5-5`, `gpt-6.1-sol`, `gemini-3.8-flash`) on 4 tiers (`dispatch-landing`, `workspace-landing`, `dispatch-full`, `workspace-full`). |
| `layer2-<judge>.json` | Raw JSON scores, one-sentence image-cited evidence and `slop_flags` from 3 independent judges across 3 model families (`claude-opus-5-5`, `gpt-6.2-sol`, `gemini-4-carbon`, the panel before #525) over 13 blinded subjects. |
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
directory. Reusing a non-empty directory fails unless `--force` is passed. A
round with a candidate also needs `--perception` and usually `--g1-dir`; the
full steps are in [Run a round under the #525 panel](#run-a-round-under-the-525-panel).

Re-score the committed calibration outputs:

```sh
python3 docs/design/board-ux/meta-work/calibration/score_calibration.py \
  docs/design/board-ux/meta-work/calibration
```

## Run a round under the #525 panel

1. Write fresh `G1` variants, alternating `--first` from the previous round:

   ```sh
   python3 docs/design/board-ux/meta-work/calibration/g1_variant.py \
     docs/design/board-ux/live/state.json /tmp/g1-variants --first workspace
   ```

2. Serve the candidate board against the Phase 2 fixture (as `build/run.sh`
   does) and against each variant's `state.json` (with `live/replay.py`), then
   run the perception pass. Do the same for the v0.18.0 baseline:

   ```sh
   bash docs/design/board-ux/meta-work/calibration/perception.sh /tmp/perc-candidate \
     http://127.0.0.1:47795/ http://127.0.0.1:47811/ http://127.0.0.1:47812/
   python3 docs/design/board-ux/meta-work/calibration/perception.py /tmp/perception.json \
     candidate=/tmp/perc-candidate baseline=/tmp/perc-baseline \
     --monitor <diagonal-in>,<width-px>,<height-px> --distance-cm <cm>
   ```

   Clutter needs visual-clutter 1.0.7 installed without its pinned
   dependencies, beside numpy, scipy, scikit-image, opencv-python and
   pyrtools; without it, `perception.json` records clutter as not measured.
   About 50 seconds per still on the CPU.

3. Put the candidate's two `G1` stills in a folder as
   `<layout>-1920-dark.png` beside the variants' `truth.json`, and build.
   Region marks go on the desktop landing stills, which a candidate's
   `bundle.json` names with `"landing": "light"` or `"landing": "dark"` on
   their `layer2` entries (`fixture/iter1/make_bundle.py` writes both):

   ```sh
   python3 docs/design/board-ux/meta-work/calibration/build_packets.py \
     docs/design/board-ux/meta-work /tmp/round \
     --candidate-dir /path/to/candidate-captures \
     --perception /tmp/perception.json --g1-dir /tmp/g1-stills
   cp /tmp/perception.json /tmp/round/perception.json
   ```

   `build_packets.py` needs a fresh output folder, so `perception.json` goes
   into the round folder after the build.

4. Run each Layer 1, Layer 2 and glance packet in its own fresh context on its
   seat from [`panel.py`](panel.py), and save the replies in the round folder
   as `layer1-<tier>-<seat>.json`, `layer2-<seat>.json` and
   `glance-<packet>.json`. Record the owner's timed looks in `g1-owner.json`
   (see [`../judging-strategy.md`](../judging-strategy.md#1-the-owners-timed-g1-look-gates-condition-1)).

5. Score: `python3 docs/design/board-ux/meta-work/calibration/score_calibration.py /tmp/round`.

A round built this way replays with `--key <round>/key.json` and the same
`--candidate-dir` and `--g1-dir`; the region marks come from `_round` in the
manifest beside the key.
