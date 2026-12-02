# Multi-initiative fixture

Phase 2 of [#380](https://github.com/OttoOps/t3-codemode/issues/380), issue
[#382](https://github.com/OttoOps/t3-codemode/issues/382), audits the board
under the load it was never judged on: several repositories, two flow runs,
a nested epic, a stalled initiative and a ticket cap nearly full. These files
build that load from fake data and capture the board under it. The audit that
reads the captures is [`../current-state-audit.md`](../current-state-audit.md).

The earlier fixtures, [`../../harness/`](../../harness/README.md) and
[`../../live/`](../../live/README.md), predate four changes: the dependency
graph and tracks in #254, Dispatch in #287, Workspace in #316 and flow runs
in #352. Neither has more than one initiative at a time.

## What it seeds

`meta_fixture.rs` runs the real `App` against the in-process fake T3 and fake
GitHub, the way the integration tests do. It replays an 8-hour timeline in
time order and stops the clock at `2026-11-25T18:00:00Z`. Launches go
through `wf.launchTicket` and runs through `wf.flow.start`. Workers join their
tickets and carry PRs, the reconcile reads each PR's checks and review from
the fake GitHub, and tickets send notes, gates and a blocker. The shipped code
computes every number on the board from that seeded state.

All names are made up: four `acme/*` repositories, fake thread links, and no
person, email or real repository.

| Initiative | Repo | What is running | Failure mode it carries |
| --- | --- | --- | --- |
| Sync engine v2, epic `widgets#100` | `acme/widgets` | Flow run `run-1` over the epic, 4 slots. The epic's own ticket watches the run. Nested epic `widgets#110`, Conflict resolution, sits under it. 4 sub-issue tickets running, 6 members waiting, 2 done. | `widgets#103` has a failing PR and a blocker card, and holds 5 issues directly and 6 in all, one of them in another repo. |
| Billing, lane `track: billing` | `acme/ledger` | Flow run `run-2` over the lane, 2 slots: 1 done, 2 running, 3 waiting. | `ledger#58` in this lane waits on `widgets#103` in the other initiative. |
| Ledger v2, `ledger#40` | `acme/ledger` | One ticket split into 3 PRs: PR 1 merged, PR 2 at a merge gate, PR 3 not started. | A multi-PR chain that reads `Step 2 of 3`. |
| Offline mode, epic `gizmo#20` | `acme/gizmo` | Two sub-issue tickets, launched one at a time outside any flow run. | Stalled: last activity about 6 hours before the clock, one ticket paused, a draft PR untouched. |
| Milestone `v2.3` | `acme/atlas` | A proxy bug ticket, with one more issue on the milestone in the queue. | A milestone with a due date and no rollup. |
| Ad-hoc work | `acme/widgets`, `acme/atlas` | A crash bug and a question waiting on the operator. | Work with no initiative mixed into the same lists. |

Load at the fixed clock, from `../current/data.json`:

| Measure | #382 asks | Fixture |
| --- | --- | --- |
| Repositories | 3 to 4, uneven | 4: widgets 6 open tickets, ledger 3, gizmo 2, atlas 2 |
| Open tickets | 10 to 14 | 13, with 16 workers |
| Ticket slots | near `maxTicketsTotal` | 13 of 14, 1 free |
| PRs active or merged | 12 to 18 | 15: 1 failing, 3 ready, 2 in review, 2 checks pending, 2 draft, 5 merged |
| Decision cards | 2 to 4 | 4: a blocker, a scope question that points at a checklist off the board, a merge gate, a flow launch card |
| New issues | 15 or more | 16 across all 4 repos |
| Graph nodes | 35 or more, several tracks | 50 nodes, 38 edges, 11 tracks |
| One blocker holding 4 or more | yes | `widgets#103`: 5 direct, 6 transitive |
| Done and settled | | 4 done, 6 settled |

The fixture also stages the four composites in
[`../cohorts.md`](../cohorts.md#composite-anchors):

| Composite | Where the fixture has it |
| --- | --- |
| Portfolio of initiatives with live agent state | Five initiatives and an ad-hoc group with live tickets, two of them flow runs with progress counts. |
| The blocker that holds the most work, across work items | `widgets#103` blocks members of `run-1` and `ledger#58` in `run-2`. |
| Capacity spread across initiatives | 13 of 14 slots: 5 on Sync engine v2, its watcher included, 2 on Billing, 1 on Ledger v2, 2 on the stalled Offline mode, 1 on milestone `v2.3` and 2 on ad-hoc work. |
| Zoom from portfolio to item | Epic, nested epic, sub-issue ticket, worker and PR, five levels deep under `widgets#100`. |

## Run it

The fixture runs as its own process on its own port with a throwaway state
directory, so it never reads or writes a running t3cm service, its port
47731 or its store. The capture blocks every request that is not a `GET`.

Requirements: the repository's Rust toolchain, `jq`, `curl`, `python3`,
`playwright-cli`, ImageMagick's `convert` and `ss`.

```sh
bash docs/design/board-ux/meta-work/fixture/run.sh docs/design/board-ux/meta-work/current
```

`run.sh` copies `meta_fixture.rs` into `tests/` for the build and deletes the
copy on exit, the same way the older demo board is run. It refuses to start
when `tests/meta_fixture.rs` already exists or the port is taken. Flags:

| Flag | Effect |
| --- | --- |
| `--data-only` | Writes the JSON and skips the browser captures. |
| `--png` | Keeps PNG stills instead of converting them to WebP. |
| `--port N` | Serves on `127.0.0.1:N`. The default is 47795. |

To look at the board by hand, build the test binary as `run.sh` does and run
it with `META_FIXTURE_PORT` set. It serves until stopped.

## What it writes

| File | Contents |
| --- | --- |
| `state.json`, `flow.json`, `flow-runs.json` | `/api/state`, `/api/flow` and `/api/flow/runs` at the fixed clock, keys sorted. `service.modelsSession`, a random per-process id, is replaced with `fixture`. |
| `data.json` | The load profile above, from `measure_data.py`. |
| `<layout>-<view>-<width>-<theme>.webp` | 36 stills: Dispatch and Workspace layouts; Dispatch, New Issues and Queue & Graph views; 1440x900, 1280x800 and 390x844; dark and light. Two `-full` stills show the whole 390 px Dispatch view, one per layout, with the viewport grown until nothing scrolls. |
| `probe-*.webp` | The board after a scripted step: a ticket's drawer, a run's member list, the graph traced from `widgets#103` in each layout, and the Workspace overview. |
| `report.json` | DOM and layout measurements for every still and probe, from `capture.js`: pane boxes, rows in each list and how many are in view, row order, group dividers, parent chips, graph nodes in view, canvas size, and how far the main pane and the graph pane scroll to reach `widgets#103`. |
| `metrics.json` | `analyze.py` over the three files above: each open ticket's initiative, derived from `/api/flow` alone, and how the rendered lists split each initiative. |

Run twice, `state.json`, `flow.json`, `flow-runs.json` and `data.json` come
out byte-identical. The stills are deterministic up to font rendering.

`service.version` reports the crate version, so a rerun after a release
changes that field and nothing else.

## Iteration 1 build round

[`iter1/`](iter1/README.md) holds the #398 blind evaluation of the built
board under this fixture: the captures from `../build/run.sh`, the bundle and
`Z1` trace that `iter1/make_bundle.py` derives from them, the raw panel
replies, the score, and the `G1` check on the #67 live load.
