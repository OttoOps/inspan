# Built-board gates for Issues in progress

PR 1 of [#396](https://github.com/OttoOps/t3-codemode/issues/396) builds
sections 2.1, 2.2 and the `#p-tix` rows of 2.5 of
[`../iteration-1-design.md`](../iteration-1-design.md) into `src/board.html`.
These files check the built board against the gates the
[mockups](../mockups/README.md) were judged on, using the Phase 2
[fixture](../fixture/README.md) instead of the mockup's static data.

## Run it

```sh
bash docs/design/board-ux/meta-work/build/run.sh docs/design/board-ux/meta-work/build/captures
```

`run.sh` builds the fixture the way [`../fixture/run.sh`](../fixture/run.sh)
does, serves it on its own port (`47798` by default, `--port N` to change it)
with a throwaway state directory, and never touches a running t3cm service.
The capture blocks every request that is not a `GET` to the fixture, and
stops the clock at the fixture's `2026-11-25T18:00:00Z`.

Requirements: the repository's Rust toolchain, `jq`, `python3`,
`playwright-cli`, ImageMagick's `convert` and `ss`.

## What it checks

`tix_capture.js` loads Dispatch and Workspace at 1440x900 in light and dark,
then in each layout presses Expand all, Fold healthy, each group-by button and
the first card jump. `tix_gates.py` reads its `report.json` and writes
`gates.json`:

| Gate | Passes when |
| --- | --- |
| `C1` | Every initiative's rows sit together: one piece each, at most 5 switches. |
| `C2` | 6 parent chips in the DOM, at least 4 shown on landing and all 6 after Expand all, with the expected text (`of widgets#110 → #100` for the nested ticket). `widgets#100` leads `Sync engine v2` with `epic watcher · run-1` and `Blocked on you`, and `widgets#111` sits under the `widgets#110` sub-header. |
| `C3` | Initiative, State and Repo each render all 13 rows. The switch is a `role="group"` with `aria-pressed`. |
| `C4` | The 6 groups come in the section 2.2 order. Only the groups with an open card start open, every folded header lists its tickets, Expand all opens all 13 rows, and Fold healthy goes back to the defaults. `widgets#140` folds into one quiet row. |
| `rows` | Rows with a card show `Blocked · aN` or `Needs you · aN` and no question prose, and the jump focuses the card. Only `widgets#103` shows `Holds 5/6`. No station dots; `ledger#40` reads `Step 2/3`. |
| `G11` | The lowest text contrast inside `#p-tix` is at least 4.5:1 in light and dark. `gates.json` also records the page-wide minimum. |
| `CSP` | No console errors on the board and no request leaves the fixture. |

`captures/` holds the last run: `report.json`, `gates.json` and the landing
and Expand all stills for each layout.
