# Built-board gates for the grouped lists

PR 1 of [#396](https://github.com/OttoOps/t3-codemode/issues/396) builds
sections 2.1, 2.2 and the `#p-tix` rows of 2.5 of
[`../iteration-1-design.md`](../iteration-1-design.md) into `src/board.html`.
PR 2 builds sections 2.3, 2.4, the `#p-prs` and `#p-new` rows of 2.5 and
polish item 6.4(c). These files check the built board against the gates the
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
and at 1280x800 in light. In each layout it then presses Expand all, Fold
healthy, each group-by button and the first card jump in Issues in progress;
opens and folds Recently merged and presses Merged, All and Active in PRs in
progress; and opens New Issues, presses Repository, Filing thread and Newest,
and reloads it dark. `tix_gates.py` reads its `report.json` and writes
`gates.json`, with the gates under `tix`, `prs`, `new` and `page` for each
layout:

| Pane | Gate | Passes when |
| --- | --- | --- |
| `tix` | `C1` | Every initiative's rows sit together: one piece each, at most 5 switches. |
| `tix` | `C2` | 6 parent chips in the DOM, at least 4 shown on landing and all 6 after Expand all, with the expected text (`of widgets#110 → #100` for the nested ticket). `widgets#100` leads `Sync engine v2` with `epic watcher · run-1` and `Blocked on you`, and `widgets#111` sits under the `widgets#110` sub-header. |
| `tix` | `C3` | Initiative, State and Repo each render all 13 rows. The switch is a `role="group"` with `aria-pressed`. |
| `tix` | `C4` | The 6 groups come in the section 2.2 order. Only the groups with an open card start open, every folded header lists its tickets, Expand all opens all 13 rows, and Fold healthy goes back to the defaults. `widgets#140` folds into one quiet row. |
| `tix` | `rows` | Rows with a card show `Blocked · aN`, `Merge gate · aN` or `Needs you · aN` and no question prose, and the jump focuses the card. Only `widgets#103` shows `Holds 5/6`. No station dots; `ledger#40` reads `Step 2/3`. |
| `tix` | `G11` | The lowest text contrast inside `#p-tix` is at least 4.5:1 in light and dark. `gates.json` also records the page-wide minimum. |
| `prs` | `C1` | Every initiative's pull requests sit together, at most 5 switches, with the groups in the `#p-tix` order. |
| `prs` | `C2` | Every parent line, Recently merged included, starts with a repo-qualified key such as `widgets#103`, and PR #44's reads `ledger#40 · Step 2/3`. |
| `prs` | `C3` | `Active 10`, `Merged 1` and `All 11` match the rows each shows, All is Active plus Merged with no repeats, and the switch is a `role="group"` with `aria-pressed`. |
| `prs` | `fold` | `Sync engine v2`, `Ledger v2` and `Billing` start open; each folded group holds one pull request and names it, `PR #31 (gizmo#21)` among them. |
| `prs` | `mergeGate` | PR #44, its card and the `ledger#40` row all read `Merge gate`. |
| `prs` | `merged` | Recently merged sits inside `#p-prs` at its bottom edge, folded to `PR #41 (ledger#40)`, and opens to one row reading `ledger#40 · Step 1/3`. |
| `prs` | `G11` | The lowest text contrast inside `#p-prs` is at least 4.5:1 in light and dark. |
| `new` | `C1` | Repository and Filing thread keep each group's rows together with one header per group; Newest has no headers. |
| `new` | `C3` | Repository, Filing thread and Newest each render all 16 rows, and the switch is a `role="group"` with `aria-pressed`. |
| `new` | `G11` | The lowest text contrast inside `#p-new` is at least 4.5:1 in light and dark. |
| `page` | `U1` | The page neither scrolls nor scrolls sideways at 1440x900 light and dark or 1280x800. |
| `page` | `N1` | No pane, card, drawer or group header has a gradient or box shadow, in light or dark. |
| | `C5` | Dispatch and Workspace show the same ticket groups and parent chips, the same pull request groups, rows and parents, Recently merged, and the same New issues groups, with at most one context bar and one slot counter. |
| | `CSP` | No console errors on the board and no request leaves the fixture. |

`captures/` holds the last run: `report.json`, `gates.json` and, for each
layout, the landing stills, Expand all, Recently merged opened and New issues
by repository.
