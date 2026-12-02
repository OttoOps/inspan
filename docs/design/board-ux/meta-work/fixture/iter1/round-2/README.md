# Iteration 1 build: blind round 2

Round 2 runs the [#383](https://github.com/OttoOps/t3-codemode/issues/383)
protocol a second time on the built `src/board.html` at `10f34c92`, which
carries the round 1 fixes from #477, #478 and #479. It uses a fresh capture,
a fresh letter key and the same panel as [round 1](../README.md). Round 1's
files in `../` are unchanged.

## Verdict

`score_calibration.py` passes `board_workspace_iter1` on Conditions 2 to 4
and fails `board_dispatch_iter1` on Condition 3, because two judges logged the
same slop defect on the epic watcher row. Condition 1 fails both, because the
owner took 18 seconds on the Dispatch `G1` still and was unsure of his answer,
and could not finish the Workspace still, while all three model readers were
exact on both in 4 to 7 seconds.
Before #522 the scorer graded correct answers as wrong in four places and
reported `OVERALL=FAIL` for both layouts on Condition 2. The hand read below
found those four checks, #522 fixed them, and the rescored
`evaluation/summary.json` matches `hand-read/summary.json` field for field.

| Condition | `board_dispatch_iter1` | `board_workspace_iter1` |
| --- | --- | --- |
| 1: Automated gates and `G1` | FAIL: every `run.sh` gate passes, strict CSP included, and the `G1` model readers are 3/3 exact, but the owner's timed look took 18 s and ended unsure | FAIL: same gates and readers; the owner could not finish the look |
| 2: Layer 1 | PASS: landing `0.83` weighted / `0.81` exact, full `0.93` / `0.90`, 0 critical misreads | PASS: landing `0.81` / `0.76`, full `0.90` / `0.86`, 0 critical misreads |
| 2: Layer 1, scorer before #522 | FAIL: landing `0.64` / `0.62`, full `0.74` / `0.71`, 2 critical misreads | FAIL: landing `0.67` / `0.67`, full `0.76` / `0.76`, 1 critical misread |
| 3: Layer 2 and slop | FAIL: 1 shared slop defect, scorer and hand read agree (`C +1.89`, `M +2.67`, `Z +2.67`; every floor met) | PASS: 0 shared defects (`C +1.33`, `M +2.67`, `Z +2.00`) |
| 4: Non-regression, 15 criteria | PASS, no drops | PASS, no drops |

### What the scorer got wrong

[`hand-read/scorer.patch`](hand-read/scorer.patch) is the hand read in code,
and [`hand-read/summary.json`](hand-read/summary.json) is its output on the
same replies. It changed four checks, and nothing else:

1. **Stale M5 key.** #478 corrected the M5 ground truth in
   [`judging-strategy.md`](../../../judging-strategy.md) to `1 step to go` and
   `1 ready` (`ledger#73`) for Ledger v2, but `validate_m5_counts` still allowed
   only `ready: 0` and had no `to_go`. The scorer graded M5 wrong for the 10
   readers who reported those counts. The other 2, both Claude on Dispatch,
   left the counts out of `state_counts` and scored partial.
2. **Board-printed qualifiers.** The scorer rejects `Offline mode (epic
   gizmo#20, no run)` and `Milestone v2.3 (milestone)`, which copy the
   qualifiers the Initiatives table prints. Claude's C6 failed on three
   packets for this alone.
3. **The atlas#9 reply.** The scorer rejects `Reply "streets" or "satellite"
   (buttons: streets / satellite)` and counts it as a CM1. That one regex
   produces all three critical misreads.
4. **Milestone facts split across fields.** The milestone check reads only
   `progress`, so a reader who put `1 open` there and `1 ready` in
   `state_counts` scored partial on facts they reported.

[#522](https://github.com/OttoOps/t3-codemode/issues/522) made the same four
changes in `score_calibration.py`, each with a regression case from these
replies in `test_score_calibration.py`, and rescored this round.

### What the readers still missed

With the scorer corrected, the misses that remain are the readers' own:

- Landing Z5 scored 0 for all six landing readers, as it did in round 1,
  because the landing packet holds no detail still and the Sync engine v2 PR
  list shows at most two of its four PRs before a scroll.
- Six readers marked Milestone v2.3's progress `UNANSWERABLE`, and two more
  noted it has no done-of-total, because its row prints `1 open · 1 running ·
  1 ready` where every other initiative prints a figure such as `2/12 done`.
  The hand read leaves those six M5 answers partial.
- GPT's Dispatch full-tier M7 added a `Ci` slot bucket with `0`, a track
  it read off the queue view. Claude's Workspace full-tier M6 cited `S-2.png`,
  which is not an M6 evidence still, so its exact answer scores wrong.

### Slop, read by hand

Claude and GPT logged the same defect on Dispatch: the `widgets#100` epic
watcher row shows the red cross glyph and the outlined `✕ BLOCKED ON YOU` pill,
with `1 blocked` in the meta line under them. #479 hid the pill on the
`widgets#103` row, and the watcher row still inherits both marks.
[#521](https://github.com/OttoOps/t3-codemode/issues/521) carries the fix.
GPT's two Workspace flags, the repeated hold count and the repeated blocked
state across the drawer, have no second judge. Gemini logged no flags on
either candidate. Round 1's unlabeled slot bar is gone, and no judge flagged
the `widgets#103` row.

## Compared with round 1

| Measure | Round 1 rescored, Dispatch / Workspace | Round 2 before #522 | Round 2 |
| --- | --- | --- | --- |
| Landing weighted | `0.67` / `0.74` | `0.64` / `0.67` | `0.83` / `0.81` |
| Full weighted | `0.83` / `0.88` | `0.74` / `0.76` | `0.93` / `0.90` |
| Critical misreads | `0` / `0` | `2` / `1` | `0` / `0` |
| C6 exact, 12 readers | `0` | `9` | `12` |
| M5 exact, 12 readers | `5` | `0` | `6` |
| Shared slop defects | `2` / `1` | `1` / `0` | `1` / `0` |

The first and last score columns use the #522 scorer. Round 1's first recorded
figures, `0.60` / `0.62` landing and `0.74` / `0.76` full with 0 M5 exact, are
in [`../README.md`](../README.md).

#477's Open tickets column fixed C6: every reader named all 13 tickets from
the landing Initiatives table. #478's rollup strings are now truthful, and 10
of 12 readers reported Ledger v2's `1 to go` and `1 ready` as counts, which
the #522 key accepts. Claude's Dispatch full-tier
reply left those counts out, and two Claude replies read the four counts
against `Step 2/3` as a contradiction.

## Panel

| Layer | Claude | GPT | Gemini |
| --- | --- | --- | --- |
| `G1` readers | `claude-haiku-5-5`, `claude-sonnet-5-5`, `claude-opus-5-5` | | |
| Layer 1, 12 candidate runs | `claude-sonnet-5-5`, effort high | `gpt-6.1-sol`, reasoning high | `gemini-4-neon`, thought level high |
| Layer 2, 3 judges | `claude-opus-5-5`, effort high | `gpt-6.2-sol`, reasoning high | `gemini-4-carbon`, thought level high |

The models match round 1. The provider reported running `gemini-4-neon-high`
and `gemini-4-carbon-high`, and the Gemini Layer 1 replies keep the
`gemini_flash` file suffix that `score_calibration.py` expects. Each reader
and judge ran in its own delegated thread, with a packet copied to its own
folder outside the repository under a random name. Every reader wrote its
reply file itself. The 12 baseline Layer 1 replies are copied from
[`../../../calibration/`](../../../calibration/README.md), as in round 1.

Layer 2 agreement across all 22 criteria: `94.4%` within one point,
Krippendorff's alpha `0.737`.

## G1

All three readers named exactly the four tickets waiting on the user and the
reply each wants, `t3-codemode#2` (`windows ready`) and `#17`, `#59`, `#56`
(`merge`), with no unsure or extra ticket, on both layouts. Wall times, each
reader's whole delegated run: Dispatch `5.9`, `4.0` and `4.3` s for Haiku,
Sonnet and Opus, Workspace `7.0`, `4.7` and `5.9` s.
[`g1/results.json`](g1/results.json) holds the answers.

The owner's timed cold look fails. On Dispatch he took 18 seconds and gave
an incomplete, unsure answer. In his words:

> God, now I'm lost again. I think I guess Windows ready. I think it's ticket two or issue two, merge reply merge seventeen reply merge fifty-nine. Where is it 64? I don't know which these are, so unclear. I'm not even gonna answer the rest because I don't understand these most of the time. So much garbled text on that screen.

He found Workspace harder and could not finish it, so it has no time. In his
words:

> I tried, but this one's even harder for me to read. The whole first line, which is two lines of text, it's just hard to look at. And then, okay, what checklist? It says per the checklist. Then reply Windows ready. Like, what checklist? I don't see a checklist. Now I have to figure out how to get back to the thread and then find the checklist, I guess. It should be something where I can hover it or I can tap it and it expands like a modal or something that shows me the thing. Right now this is actually more work, more cognitive load, than just using the chats.

The model readers and the owner read the same Dispatch still. The readers named
all four tickets and replies exactly in 4 to 6 seconds, and the owner could
not tell which ticket each `merge` belongs to or where `#64` came from. `G1`
measured on model readers alone missed what the person the board serves sees,
and that gap is a finding of its own.
[#524](https://github.com/OttoOps/t3-codemode/issues/524) carries it.

## Files

| Path | Contents |
| --- | --- |
| `captures/` | The built board from `../../../build/run.sh`, with the scrolled Issues in progress slices, `report.json`, `gates.json`, and the `bundle.json` and `metrics.json` that `../make_bundle.py` writes. |
| `evaluation/key.json`, `evaluation/manifest.json` | This round's letter key and Layer 1 manifest. |
| `evaluation/layer1-*.json`, `evaluation/layer2-*.json` | Raw replies: 12 candidate and 12 baseline Layer 1, 3 Layer 2. |
| `evaluation/summary.json` | `score_calibration.py` output after #522, the recorded verdict. |
| `hand-read/` | The scorer patch for the hand read and its output on the same replies, which the rescored `evaluation/summary.json` now matches. |
| `g1/` | The `#67` live-load stills at 1920x1080 dark and `results.json`. |

## Reproduce

```sh
M=docs/design/board-ux/meta-work
R=$M/fixture/iter1/round-2
out=$(mktemp -d)
bash $M/build/run.sh $out/captures
python3 $M/fixture/iter1/make_bundle.py $out/captures
cp -r $R/evaluation $out/evaluation
python3 $M/calibration/score_calibration.py $out/evaluation
python3 $M/calibration/build_packets.py $M $out/replay \
  --candidate-dir $R/captures --candidate-label iter1 --key $R/evaluation/key.json
```

The first two commands recapture the board into a scratch folder and leave
the committed captures alone. The scorer writes `summary.json` into the
folder it reads, so it runs on a copy. The `--key` replay reads the committed
captures and matches the packets the panel read byte for byte, `key.json` and
`manifest.json` included. `hand-read/scorer.patch` applies to the scorer
before #522, at `30f08aac`.

`G1` replays `src/board.html` against
[`../../../../live/state.json`](../../../../live/README.md) the way round 1 did,
with `{{LAYOUT}}`, `{{VERSION}}` (`0.3.0`) and `{{LOCAL}}` filled.

## Limits

- The other existing non-regression gates (`U2` to `U11`, `P1` to `P3`, `F1`
  to `F4`, `N2`, `G2` to `G4`, `G6` to `G10`, `L1` to `L7`) were not rerun, as
  in round 1.
- The four scorer fixes came from the coordinator's hand read after seeing
  the replies. Each matches a ground truth that `judging-strategy.md` already
  stated, and each has a regression case in `test_score_calibration.py`.
