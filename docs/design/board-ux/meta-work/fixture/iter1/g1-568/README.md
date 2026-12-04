# Iteration 1: G1 on the #568 Needs you tiles

#568 PR 2 builds mockup B from the [redesign brief](../../../../needs-you-568/README.md)
in the React Needs you pane on `/v2`, with one flat tile per waiting ticket. This
folder holds every `G1` round run on it before merge, each on fresh stills
of `/v2` at 2000x1250, dark, comfortable rows.

## Verdict

`G1` passes on round 3. The owner named all four tickets and their replies
in 15.8 s against a 16.6 s bar, then said he could do all of them from the
board. Haiku, Sonnet and Opus read every round exactly on both layouts.

| Round | Tiles | Seed | Bar | Owner | Result |
| --- | --- | --- | --- | --- | --- |
| [1](round1/results.json) | reply at the foot of the tile | 285167126 | 17.4 s | all four right, 28.8 s, "from the board" for two | fail: time |
| [2](round2/results.json) | reply row under the number | 456245883 | 18.0 s | all four right, sure, yes for each, 20 s | fail: time |
| [3](round3/results.json) | reply under the number, filled in `ink-primary` | 409701362 | 16.6 s | all four right, sure, 15.8 s; yes from the board | pass |

The bar is 15 s or twice the slowest model reader's time on that round,
whichever is longer.

## The owner's looks

Each look used the page that shows the Workspace still only while its clock
runs. His words, verbatim:

1. "seven zero two I would press keys ready and yes on the board six seven zero I would press merge yes it was on the board 197 I'd press merge 614 I would press merge I think that's everything", in 28.8 s
2. "Three twenty access ready yes eight fifty two merge yes nine zero nine merge yes four seventeen merge yes.", in 20 s
3. "252 resume one oh seven merge six thirteen merge seven eleven merge fifteen point eight seconds and yes I was able to do everything from the board", in 15.8 s

After look 2 the owner changed his part of `G1`. Inside the clock he names
only each ask's ticket number and the button he would press, and after the
clock stops he says once whether he could do all of them from the board.
[`rubric.md`](../../../../rubric.md) says so now. Look 3 followed it.

## Model readers

Each reader got one look at each still with [`prompt.txt`](prompt.txt)
(the same text as [`build/g1-prompt.txt`](../../../build/g1-prompt.txt))
and was scored with `tix_gates.py score-g1` against the round's
`truth.json`. Every answer was exact, with nothing unsure. Wall time is the
whole delegated run.

| Round | Layout | Haiku | Sonnet | Opus |
| --- | --- | --- | --- | --- |
| 1 | Workspace | 8.7 s | 3.1 s | 4.9 s |
| 1 | Dispatch | 8.6 s | 3.0 s | 4.5 s |
| 2 | Workspace | 7.9 s | 3.3 s | 5.1 s |
| 2 | Dispatch | 9.0 s | 3.5 s | 4.6 s |
| 3 | Workspace | 6.9 s | 3.4 s | 5.9 s |
| 3 | Dispatch | 8.3 s | 3.0 s | 4.7 s |

Every still also passed the floor on `/v2`, with each tile wholly in view, its
number matching its ticket, its answers matching the card's, and every
answer enabled. The checks are in `<layout>-floor.json`.

The review before merge found that the floor counted a tile clipped by the
pane's own scroll box as in view, and asked for small fixes that change the
tiles' look a little. The repository and age text moved from `ink-muted` to
`ink-secondary` for contrast, and the Undo strip now fits the reply row.
`capture.mjs` now measures each tile against the pane too, and the round 3
states pass that floor on the fixed build, in
`round3/<layout>-floor-recheck.json`. The stills stay as the owner and the
readers saw them.

## Round 3, unlooked

[`round3-unlooked/`](round3-unlooked/results.json) was drawn on the round 2
tiles, with seed 438787621, after the owner asked to keep the design fixed, and
sent as a look. His third look had already been taken on the round 3 still,
and passed, so nobody looked at it. Its readers were exact too. It stays
here because later rounds would have to avoid its numbers.

## Files

Each round folder holds `variants/<layout>/state.json` and `truth.json`
from [`g1_variant.py`](../../../calibration/g1_variant.py), the stills
as `<layout>-2000-dark.webp`, the floor checks, each reader's answer under
`answers/`, and `results.json` with the scores, times and the owner's look.

## Reproduce

Build the web board with `npm run build` in `web/` and serve it with
`npx vite preview --outDir dist --port 4199` from `web/`. Then, from the
repository root:

```sh
F=docs/design/board-ux/meta-work/fixture/iter1
python3 docs/design/board-ux/meta-work/calibration/g1_variant.py \
  docs/design/board-ux/live/state.json /tmp/g1 --first workspace --seed 409701362
cd web
for L in workspace dispatch; do
  node ../$F/g1-568/capture.mjs . http://127.0.0.1:4199/v2/ /tmp/g1/$L/state.json $L /tmp/g1/$L-2000-dark.png
done
```

Rounds 1 and 2 used the plain tool with their seeds. Round 3 was drawn the
same way, with each candidate seed checked against the numbers and replies
the earlier stills show. The tool's `--avoid` option, added after round 3,
does that check in the draw; `round3-unlooked` used it with `--avoid` for
`g1`, `g1-524`, `round-2/g1` and `g1-568`.
