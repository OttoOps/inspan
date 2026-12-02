# Iteration 1 build: blind evaluation

Issue [#398](https://github.com/OttoOps/t3-codemode/issues/398) runs the
[#383](https://github.com/OttoOps/t3-codemode/issues/383) protocol
([`../../judging-strategy.md`](../../judging-strategy.md)) on the built
`src/board.html` at `0db31df0`, the first build with all of #395, #396 and
#397. The [mockup round](../../mockups/evaluation/README.md) judged the design;
this round judges what shipped.

## Round 2

[`round-2/`](round-2/README.md) reran the protocol on `10f34c92`, the build
with #477, #478 and #479. With the four scorer checks that
[#522](https://github.com/OttoOps/t3-codemode/issues/522) corrected,
`score_calibration.py` passes Workspace on Conditions 2 to 4. Dispatch fails
Condition 3 on one shared slop defect, the epic watcher row's doubled blocked
mark, filed as [#521](https://github.com/OttoOps/t3-codemode/issues/521).
Condition 1 fails on the owner's timed `G1` look, which the model readers
passed, filed as [#524](https://github.com/OttoOps/t3-codemode/issues/524).
The rest of this page is round 1, unchanged apart from the #522 rescore note
under its verdict.

## Verdict

Both layouts fail. `score_calibration.py` reports `OVERALL=FAIL` for
`board_dispatch_iter1` and `board_workspace_iter1`, on Conditions 2 and 3.

| Condition | `board_dispatch_iter1` | `board_workspace_iter1` |
| --- | --- | --- |
| 1: Automated gates and `G1` | Incomplete: 12/12 C/M/Z gates, `U1`, `N1`, `G11` and CSP pass and `G1` 3/3 readers exact; the owner's timed look and the other non-regression gates did not run | Incomplete: same |
| 2: Layer 1 cold readers | FAIL: landing 0.60 weighted, 0.57 exact; full 0.74 and 0.71; 0 critical misreads | FAIL: landing 0.62 and 0.57; full 0.76 and 0.71; 0 critical misreads |
| 3: Layer 2 judged deltas and slop | FAIL: 2 shared slop defects, the slot bar and the triple blocked marking | FAIL: 1 shared slop defect, the slot bar |
| 4: Non-regression, 15 criteria | PASS, no drops | PASS, no drops |

[#522](https://github.com/OttoOps/t3-codemode/issues/522) corrected the
scorer's M5 key to the ground truth #478 set, and rescored this round with
it. Both layouts still fail Conditions 2 and 3. Dispatch
landing is now `0.67` weighted and `0.57` exact, full `0.83` and `0.76`;
Workspace landing is `0.74` and `0.67`, full `0.88` and `0.81`. M5 moves from
12 wrong to 5 exact and 7 partial, because the corrected key holds the
`1 ready` that Ledger v2's rollup printed. `evaluation/summary.json` is the
rescored output; the table above keeps the scores as first recorded.

Condition 2 fails on two probes that every reader missed, and neither is a
misread. On the landing tier C6 scored 3 partial and 3 wrong, because the
`Issues in progress` pane shows about two and a half rows at 1440x900 and
nothing on the landing names Billing's open tickets or the idle standalone
`widgets#140`. The full tier also scored 3 partial and 3 wrong, on the
seven-still packet, which names `atlas#9` but no other ticket-level evidence
for Billing's open tickets or the standalone `widgets#140`.
That packet lacks the scrolled pane `judging-strategy.md` asks for, so C6
with that evidence is still unmeasured. M5 scored 12
wrong because the rollup prints `1 ready` for Ledger v2's unstarted third PR,
a count the ground truth does not hold. Two more strings would keep M5 short
of exact after that fix: Milestone v2.3's due date is cut to `due 2026-…`,
and the `widgets#100` watcher row still reads `4 running` under a rollup that
says `3 running · 1 blocked`. The other
five probes passed: Z4 was exact for all 12 readers on both tiers, M6, M7 and
M8 were exact throughout, and Z5 was exact for every full-tier reader on the
2-activation scripted path. Z5 also scored 0 for all six landing readers,
as it does for the baseline, because the landing packet holds no detail
still. That caps landing accuracy at 6 of 7 probes before C6 and M5.

On Condition 3, Claude and GPT both logged the unlabeled slot bar in the
Initiatives header on both layouts, and the triple blocked marking on
`widgets#103` rows on Dispatch. Either defect caps `M11` or `C8` at 3.00,
below its floor. The scorer first counted 0 shared defects, because the two
judges worded each defect differently, and only a hand read caught them.
#479 made the scorer fold each element's synonyms before it pairs flags, and
the rescored `evaluation/summary.json` reports both defects.

Follow-ups under #380:
[#477](https://github.com/OttoOps/t3-codemode/issues/477) for C6,
[#478](https://github.com/OttoOps/t3-codemode/issues/478) for M5, and
[#479](https://github.com/OttoOps/t3-codemode/issues/479) for the two slop
defects and the scorer's matching.

## Panel

| Layer | Claude | GPT | Gemini |
| --- | --- | --- | --- |
| `G1` readers | `claude-haiku-5-5`, `claude-sonnet-5-5`, `claude-opus-5-5` | | |
| Layer 1, 12 candidate runs | `claude-sonnet-5-5`, effort high | `gpt-6.1-sol`, reasoning high | `gemini-4-neon`, thought level high |
| Layer 2, 3 judges | `claude-opus-5-5`, effort high | `gpt-6.2-sol`, reasoning high | `gemini-4-carbon`, thought level high |

`gemini-3.8-flash`, the calibration's Layer 1 Gemini reader, was not offered,
so `gemini-4-neon` took its slot; the provider reported running
`gemini-4-neon-high`. Its replies keep the `gemini_flash` file suffix because
`score_calibration.py` keys Layer 1 models by that name. Every reader and
judge ran in its own delegated thread, restricted to a packet folder outside
the repository with a random name, so no folder name carried `iter1` or a
layout. The 12 baseline Layer 1 replies are copied from
[`../../calibration/`](../../calibration/README.md), as the mockup round did.

One Sonnet reader returned its JSON in its thread without writing the reply
file. `layer1-iter1-workspace-landing-claude_sonnet.json` is that reply,
copied from the thread unchanged.

## Files

| Path | Contents |
| --- | --- |
| [`make_bundle.py`](make_bundle.py) | Writes `captures/bundle.json` (Layer 1 tiers, Layer 2 stills, masks, captions and step costs, in the mockup round's shape) and `captures/metrics.json` (the `Z1` trace per layout) from `captures/report.json` and `captures/gates.json`. When `report.json` records scrolled Issues in progress slices, the full tier adds them as `S-8.png` onward, each captioned with its scroll count. |
| `captures/` | The built board under the Phase 2 fixture from `../../build/run.sh`: stills, `report.json`, `gates.json`, and the two generated files above. |
| `evaluation/key.json`, `evaluation/manifest.json` | Letter key and Layer 1 manifest for this round, never inside a packet. |
| `evaluation/layer1-*.json`, `evaluation/layer2-*.json` | Raw replies: 12 candidate and 12 baseline Layer 1, 3 Layer 2. |
| `evaluation/summary.json` | `score_calibration.py` output, with `candidate_audit` for Conditions 2 to 4. |
| `g1/` | The `#67` live-load stills at 1920x1080 dark for each layout and `results.json` with each reader's answer and wall time. |

## Reproduce

Capture, bundle and score:

```sh
bash docs/design/board-ux/meta-work/build/run.sh docs/design/board-ux/meta-work/fixture/iter1/captures
python3 docs/design/board-ux/meta-work/fixture/iter1/make_bundle.py docs/design/board-ux/meta-work/fixture/iter1/captures
python3 docs/design/board-ux/meta-work/calibration/score_calibration.py docs/design/board-ux/meta-work/fixture/iter1/evaluation
```

Rebuild the exact packets the panel read, outside the repository:

```sh
python3 docs/design/board-ux/meta-work/calibration/build_packets.py \
  docs/design/board-ux/meta-work /tmp/meta-work-iter1-build-replay \
  --candidate-dir docs/design/board-ux/meta-work/fixture/iter1/captures \
  --candidate-label iter1 \
  --key docs/design/board-ux/meta-work/fixture/iter1/evaluation/key.json
```

The replay matches the panel's packets byte for byte, `key.json` and
`manifest.json` included.

`G1` replays `src/board.html` against [`../../../live/state.json`](../../../live/README.md)
with `replay.py` and `capture.js` from that folder, as its README describes.
The page needs `{{LAYOUT}}`, `{{VERSION}}` and `{{LOCAL}}` filled before
`replay.py` serves it; `{{VERSION}}` takes the snapshot's `0.3.0`, so the
page does not show a reload button a live board would not. `capture.js`
stops at the 390 light view, because its `.card` wait finds the first card
hidden behind a phone tab, after the 1920 stills `G1` needs are written.

## Limits

- `G1` also asks the owner to time one cold look at each layout. That is a
  person's step and is not recorded here.
- Condition 1 ran the gates `build/run.sh` checks. The other existing
  non-regression gates (`U2` to `U11`, `P1` to `P3`, `F1` to `F4`, `N2`,
  `G2` to `G4`, `G6` to `G10`, `L1` to `L7`) were not rerun on this build.
- The full tier uses the mockup round's seven stills. Neither it nor the
  capture script included the scrolled `Issues in progress` pane that
  `judging-strategy.md` lists for the full bundle. #477 adds it to
  `build/tix_capture.js` and `make_bundle.py`; these captures predate it, so
  `make_bundle.py` still rebuilds this round's seven-still bundle unchanged.
