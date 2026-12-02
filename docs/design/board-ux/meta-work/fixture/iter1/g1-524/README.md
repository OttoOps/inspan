# Iteration 1: G1 after #524's fixes

I reran `G1` on the board after the first three #524 PRs. I wanted to know
whether their fixes made Needs you readable to me as well as to the model
readers, which already read it exactly in round 2. The board is `main`
at `79f89257` with #534, #559 and #565, captured the same way
[round 2](../round-2/README.md#g1) was. #524 PR 4 also changed
[`rubric.md`](../../../../rubric.md) so that my timed cold look is a hard
part of `G1`, which means the model readers can no longer pass it without
me.

## Verdict

`G1` fails on both layouts, because I took 43.7 and 49.4 seconds against
the model readers' 3 to 9 seconds and named no ticket on either still. The
model readers again named all four tickets and replies on both layouts,
with one unsure extra from Haiku on Workspace.

| Reader | Dispatch | Workspace |
| --- | --- | --- |
| `claude-haiku-5-5` | exact, 5.3 s | four right, `t3-codemode#67` unsure, 8.7 s |
| `claude-sonnet-5-5` | exact, 3.0 s | exact, 3.5 s |
| `claude-opus-5-5` | exact, 4.2 s | exact, 6.9 s |
| Owner | replies only, no tickets, unsure, 43.7 s | replies only, no tickets, unsure, 49.4 s |

The four tickets waiting on me are `t3-codemode#2` (`windows ready`) and
`#17`, `#59` and `#56` (`merge`). Sonnet's Workspace answer gave each reply
as a longer answer taken from the card's prompt line, with the exact quoted
reply inside it, so I scored it exact. Haiku's unsure `#67` would fail Workspace even without my look.
All three readers stumbled on the same ticket in the `G1` baseline.

## My look

I took one look at each still on a page that showed it only while a clock
ran, then dictated my answer. On Dispatch:

> Okay, so first one dispatch needs me okay. I guess reply windows ready reply merge, reply merge, reply merge I think that's all of them.

On Workspace:

> Yeah Okay, and then this the other one, whatever it is, workspace, these don't seem any different than they were before. I don't know. Maybe it's just because they're still messy. I don't know. They look they look amateurish. Anyway, yeah, so I don't know Windows ready, merge, merge, merge. I don't know. I mean, this is not a very good test.

And on the times:

> And then let's see, the times I probably did this poorly, but dispatch was 43.7 seconds and workspace was 49.4 seconds

I got the four replies right on both layouts and named no ticket on either,
so nothing in my answer ties a `merge` to `#17`, `#59` or `#56`, and I was
not sure I had them all. My round 2 look took 18 seconds on Dispatch, so
this one was slower, at about eight times the slowest model reader. On
Workspace I finished this time, where round 2's look never did, at about six
times the slowest model reader.

Two things I said go past this one test. I could not see a difference from
round 2's board, and the rows still read to me as messy and amateurish. I
also don't think much of the test as I ran it, though I did not say why at
the time. This PR records the result and leaves the board alone.
[#568](https://github.com/OttoOps/t3-codemode/issues/568) carries the board
work, and both points go there.

## Files

| Path | Contents |
| --- | --- |
| `dispatch-1920-dark.webp`, `workspace-1920-dark.webp` | The stills every reader and I saw, from `live/state.json` at 1920x1080 dark. |
| `prompt.txt` | The prompt each model reader got, with `IMAGE` set to its own copy of the still. |
| `results.json` | Each reader's answer and wall time, and my words and times. |

## Reproduce

Fill the page's `{{LAYOUT}}`, `{{VERSION}}` (`0.3.0`) and `{{LOCAL}}`
(`true`), serve it with `live/replay.py` against `live/state.json`, and run
`live/capture.js` with the clock at `2026-11-19T00:26:30Z`, as
[`live/README.md`](../../../../live/README.md) describes. The `1920-dark`
still it writes, saved as lossless WebP, is the one here.

Each model reader ran in its own delegated run with only `prompt.txt` and a
copy of the still under a random folder name, and its wall time is the
run's reported duration.

## Limits

- The model readers' times include starting a delegated run, so they
  overstate the time spent looking. My times run until I pressed Done.
- My look is one person, once, and I had seen these boards before, so it is
  not cold in the way the model readers are.
