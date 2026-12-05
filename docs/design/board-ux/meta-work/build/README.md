# Built-board gates for the grouped lists

PR 1 of [#396](https://github.com/OttoOps/t3-codemode/issues/396) builds
sections 2.1, 2.2 and the `#p-tix` rows of 2.5 of
[`../iteration-1-design.md`](../iteration-1-design.md) into `src/board.html`.
PR 2 builds sections 2.3, 2.4, the `#p-prs` and `#p-new` rows of 2.5 and
polish item 6.4(c). PR 3 builds section 4: the keyboard and screen-reader
contract and the 390 px phone layout. PR 1 of
[#397](https://github.com/OttoOps/t3-codemode/issues/397) builds sections 3.1
and 3.4: the truthful `#tele` strip, impact-ranked Needs you cards and the
Top bottleneck row on the top blocker card. PR 2 of #397 builds sections 3.2
and 3.3: the `#p-init` Initiatives rollup and its derived health. PR 3 of #397
builds the Level 1 and Level 2 part of section 3.5: the semantic zoom drawer.
PR 4 of #397 builds the Level 3 part of section 3.5 and its section 5.4 rows:
graph-first Queue & Graph.
[#477](https://github.com/OttoOps/t3-codemode/issues/477) names each
initiative's open tickets in an `Open tickets` column of `#p-init` and adds
the scrolled Issues in progress slices. These files
check the built board against the gates the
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

## Scoring a G1 reader

Rubric `G1` gives each model reader one still and
[`g1-prompt.txt`](g1-prompt.txt), with `IMAGE` set to the reader's own copy
of the still. Save the reader's JSON answer and score it:

```sh
python3 docs/design/board-ux/meta-work/build/tix_gates.py score-g1 <truth.json> <answer.json> [layout]
```

`<truth.json>` is a list of `{"ticket": "<repo>#<n>", "replies": [...]}`,
with `replies` set to `null` for a card that offers no answers, and a
`target` such as `"PR #63"` on each of two asks that share a ticket (the
scorer refuses a truth file that leaves one out). A reader's target matches
by its number, and by its kind (PR or issue) and repository wherever both
sides give them, or a file
that holds one such list per layout, scored with the layout named.
`run.sh` writes `<out-dir>/g1-truth.json` for the Phase 2 fixture, one list
per layout. A fresh `G1` still from
[`../calibration/g1_variant.py`](../calibration/g1_variant.py) is scored
against that tool's `truth.json`, whose `options` stand in for `replies`.
That file also lists every ticket label its still shows under `visible`,
so a bare number counts only when it names one ticket on the still, not
only one ticket that waits.
An answer must hold a `waiting` list of
`{"ticket", "target", "reply"}` strings, `target` optional, and an `unsure` list; any other shape scores
as invalid. The score pairs answers with asks so that the most match, in
any order, and counts a missing or wrong target on a shared ticket as a
wrong reply. It prints the missed, extra and unsure tickets and any
wrong reply, and exits 1 unless the answer is exact.

## What it checks

`tix_capture.js` loads Dispatch and Workspace at 1440x900 in light and dark,
and at 1280x800 in light. At 1440x900 light it scrolls Issues in progress
down until the first row or header not wholly in view sits at the top of the
pane, captures that slice, and repeats to the end of the pane. In each layout it then presses Collapse and Expand
on Initiatives, Expand all, Fold
healthy, each group-by button and the first card jump in Issues in progress;
presses Inspect on the Top bottleneck row and closes the drawer with Escape;
opens and folds Recently merged and presses Merged, All and Active in PRs in
progress; and opens New Issues, presses Repository, Filing thread and Newest,
and reloads it dark. At 390x844 it lands on Dispatch and taps the Initiatives,
Issues, PRs and All tabs of the phone bar. At 1440x900 it drives the keyboard: the skip
links, `j`/`k` across Issues in progress, Space and Enter on a group header,
Enter, Escape and Space on a row, `g s`/`g r`/`g i`, `/`, `1` to `4` and `t`,
then folds a PR group under a focused row and reads the chevron transition with
and without reduced motion. Before all of that, in each layout it opens Queue & Graph at 1440x900 light and dark and at
1280x800, expands `Sync engine v2` from its summary node at both sizes, opens
`widgets#103` from the expanded graph with Enter and closes it with Escape,
presses Collapse group and the Critical path button, presses Trace on Graph in
the `Sync engine v2` drawer from Dispatch, and taps the Graph tab at 390x844.
Last, it drives the semantic zoom drawer: with
Issues in progress and PRs in progress scrolled, it opens `Sync engine v2` from
its `›`, presses Inspect on its blocker chain, steps back through the
breadcrumb, presses `j` and Escape, opens `Offline mode` by a row click and
closes it from the breadcrumb, closes by the backdrop, and presses `Needs you`
in the drawer, in the command bar, from a graph node on Queue & Graph and from
a 390x844 Issues row, after opening and closing `Sync engine v2` from the keyboard
at 390x844. Then it opens the `atlas#9` card's context by a tap on its prompt in
light and dark and at 390x844, and by Enter on its full-ask button, and closes it
with Escape. `tix_gates.py` reads its `report.json` and writes
`gates.json`, with the gates under `tix`, `prs`, `new`, `page`, `needs`, `init`,
`phone`, `keys`, `zoom` and `graph` for each layout:

| Pane | Gate | Passes when |
| --- | --- | --- |
| `tix` | `C1` | Every initiative's rows sit together: one piece each, at most 5 switches. |
| `tix` | `C2` | 6 parent chips in the DOM, at least 4 shown on landing and all 6 after Expand all, with the expected text (`of widgets#110 → #100` for the nested ticket). `widgets#100` leads `Sync engine v2` with `epic watcher · run-1` and `Blocked on you`, and `widgets#111` sits under the `widgets#110` sub-header. |
| `tix` | `C3` | Initiative, State and Repo each render all 13 rows, each probe with its own button and no other pressed. The switch is a `role="group"` with `aria-pressed`. |
| `tix` | `C4` | The 6 groups come in the section 2.2 order. Only the groups with an open card start open, every folded header lists its tickets, Expand all opens all 13 rows, and Fold healthy goes back to the defaults: the rows shown on landing, with every row of a folded group hidden. Both probes run with Initiative pressed. `widgets#140` folds into one quiet row. |
| `tix` | `rows` | Rows with a card show `Blocked · in Needs you`, `Choice gate · in Needs you` or `Merge gate · in Needs you`, naming the card's kind, and no question prose, and the jump focuses that row's ticket's card. A row with a card shows no status pill, so `widgets#103` carries one blocked mark: the glyph and `Blocked · in Needs you` on Dispatch, `Blocked · in Needs you` alone on Workspace. The `widgets#100` epic watcher marks the state it inherits once in both layouts, with the `Blocked on you` pill and no leading glyph. No row shows `Holds`, since the only blocked ticket has a card. No station dots. |
| `tix` | `repeat` | At 1440x900 light and dark and 1280x800, the rows of the 3 tickets with a card, `widgets#103`, `atlas#9` and `ledger#40`, repeat no code from it: each shows its jump, and no status pill, `Holds n/m`, `Step n/m`, worker line, card key such as `a4`, `n/m` split or bare `#n` chip. In `#p-init`, each Attention fact about them reads as words, `widgets#103 blocked`, `atlas#9 choice gate` and `ledger#40 merge gate`, with no `holds n/m`. |
| `tix` | `scroll` | At 1440x900 light, the landing view and the scrolled slices together show every open ticket key wholly in view under its own group, in a row, a folded header or the quiet row, and the last slice reaches the end of the pane. |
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
| `needs` | `M2` | The cards rank `widgets#103`, `atlas#9`, `ledger#40`, `ledger#45`, each with its own prompt as sent, its pull request numbers written `PR #n`. Only the first carries the Top bottleneck row, reading `widgets#103 holds 5 direct (ledger#58 in Billing, widgets#104, widgets#105, widgets#107, widgets#151) · 6 total (adds widgets#108 via #105)`, and its Inspect opens `widgets#103` in the drawer without leaving Dispatch, with Escape returning focus to Inspect. The blocker offers `Reply with decision` and no Reply; each option card offers only its options, all styled alike. |
| `needs` | `M3` | At 1440x900 light and dark and 1280x800, `#tele` reads `11/13 active (2 free) · 12/14 open · 6 workers running` and `Waiting: 4 person · 11 dep · 12 slot`. The `widgets#100` epic watcher holds no execution slot while its run is open. |
| `needs` | `cardRead` | At 1440x900 light and dark and 1280x800, each card's row names one ticket key, its own; any other number is written `PR #n` or `issue #n`, with no `PR n/m` or `(PR n of m)` split marker, so `ledger#40` reads `Reply "merge" to merge PR #44 ready at head 9f03c5a`, its PR a ref chip that carries its state, beside `Review PR #44`. The card's reply (its first option, or `Reply with decision`) is its first action and sits on the prompt's row, left of the prompt, and the prompt keeps to one line. |
| `needs` | `context` | The `atlas#9` card asks for a reply "per the checklist", and the checklist is not on the board. A tap on its prompt at 1440x900 light and dark and at 390x844, and Enter on its full-ask button, open a modal over Dispatch without leaving it: focus on the dialog's title `atlas#9`, the card's whole prompt, and the checklist from both the gate's full message and the asking thread's last message, wholly in view with nothing scrolling sideways. Escape closes it and returns focus to the card or the button. |
| `needs` | `cardsInView` | All 4 cards sit wholly inside their scroll box and the viewport at 1440x900 light and dark, 1280x800 and 390x844, with nothing scrolling sideways. |
| `needs` | `G1` | The floor rubric `G1`'s model readers stand on, for the board at `/`: at 1440x900 dark the cards name `widgets#103`, `atlas#9`, `ledger#40` and `ledger#45` in that order, each by its full repository-qualified key, each wholly in view, and each shows the answers the fixture gives it: `Reply with decision` alone on the blocker, `streets` and `satellite`, `merge` and `hold`, `launch` and `skip`. Those fixture answers, not the rendered buttons, go to `g1-truth.json`, the ground truth `score-g1` reads. |
| `init` | `M1` | At 1440x900 light and dark and 1280x800, `#p-init` sits between Needs you and the lists, its first row is wholly in view, and each of its 6 rows comes wholly into view below the column headers when the pane's own list scrolls to it: `Sync engine v2`, `Ledger v2`, `Offline mode`, `Billing` and `Milestone v2.3` in the body and `Standalone` in the footer, under the 6 column headers and a visually hidden `Inspect` header over the `›` buttons. Health reads `Blocked on you`, `Needs you`, `Stalled 6h`, `Advancing`, `Advancing`, `Needs you`, each with its glyph. `Sync engine v2` reads `2/12 done · 3 running · 1 blocked · 6 waiting` and `4 +w`, and the `widgets#100` epic watcher row's run line reads the same split, `2/12 done · 3 running · 1 blocked · 6 waiting`, uncut. `Ledger v2` reads `Step 2/3 · 1 merged · 1 needs you · 1 to go · 1 ready`: its unstarted third PR is `1 to go`, and `1 ready` is the queued `ledger#73` on its track. `Milestone v2.3` ends with its whole due date, `due 2026-12-05`. The Slots column sums to the 11 execution slots in use, and at 1440x900 no Health, Progress, Open tickets, Slots or Attention cell is cut off. Collapse folds the table and Expand opens it again. |
| `init` | `M3` | At 1440x900 light and dark and 1280x800, the Slots column gives the split of execution slots: under a `Slots` header the rows read `4 +w`, `1`, `1`, `2`, `1` and `2`, summing to 11, with the paused `gizmo#22` and the watcher holding none, each cell wholly in view once the pane scrolls to its row. The header carries no slot bar or other graphic, and never repeats `11/13` as text. |
| `init` | `M4` | `Offline mode` comes wholly into view in the pane's own scroll with `Stalled 6h`, `1 idle` and `1 paused`, and its attention reads `Silent 6h (gizmo#21/#22) · no card` while no Needs you card belongs to it. |
| `init` | `C6` | At 1440x900 light and dark and 1280x800, the Open tickets column names every open ticket under its initiative, each key wholly in view once the pane scrolls to its row: `widgets#100 #101 #102 #103 #111`, `ledger#40`, `gizmo#21 #22`, `ledger#51 #52`, `atlas#7`, and `atlas#9 widgets#140` for `Standalone`. No row's keys, progress, slots or attention name the `ledger#45` launch offer. |
| `init` | `G11` | The lowest text contrast inside `#p-init` is at least 4.5:1 in light and dark. |
| `phone` | `Z3` | At 390x844 a 44 px `role="tablist"` bar sits right under the header, in place of the view tabs and Workspace nav, with All, Initiatives, Issues, PRs and Graph in order. One tap on Initiatives shows only `#p-init`, its top in the first third of the screen, with Initiative, Health and Progress as 3 unclipped columns and the `›` buttons for all 6 rows. All 4 Needs you cards end above the fold with 30-36 px action buttons. One tap on Issues shows only Issues in progress, its top in the first third of the screen; PRs shows only PRs in progress, and All shows all three. Nothing scrolls sideways. Each ticket and PR row puts its key and whole title on line 1 and its status and right-aligned age below, PR status beside the parent, and each pane header keeps its title above its group-by controls. |
| `keys` | `skip` | The skip links read Needs you, Initiatives, Issues in progress and PRs in progress, the first Tab shows the first link, and each link lands focus in its list or, for Initiatives, on `#p-init`. |
| `keys` | `jk` | `j` walks every visible row and group header of Issues in progress in DOM order, `k` steps back, and each stop shows a 2 px solid focus outline. |
| `keys` | `toggle` | Space folds a focused group header and Enter opens it again, focus stays on the header and the live region says `collapsed.` |
| `keys` | `drawer` | Enter on a row opens the dialog with focus on its title and announces it; Escape closes it, returns focus to the row and keeps the scroll offset; Space opens it too. |
| `keys` | `groupBy` | `g s`, `g r` and `g i` press State, Repo and Initiative and announce the switch. |
| `keys` | `shortcuts` | `/` focuses search and `j` then types into it, `2`, `3`, `4` and `1` switch views, and `t` cycles the theme through light and dark with an announcement each time. |
| `keys` | `rescue` | Folding the PR group that holds the focused row moves focus to that group's header. |
| `keys` | `a11y` | The chevron transition is `0s` under reduced motion and not otherwise, every status pill in view has its glyph, and the landmarks, dialog, live region, header buttons and `role="group"` switches carry the section 4.1 roles. |
| `zoom` | `Z1` | `›` (named `Inspect Sync engine v2`) opens a 540 px `role="dialog"` `aria-modal="true"` drawer over the same view with focus on its title, the breadcrumb `Initiatives / Sync engine v2`, run-1 named, Run progress `2/12 done`, a blocker chain reading `Holds 5 direct`, `ledger#58 (cross-repo acme/ledger, in Billing (run-2))` and `6 transitive total` with `widgets#108 via widgets#105` and one button, `Inspect widgets#103`, 5 open tickets led by `widgets#100` as `epic watcher` with `Blocked on you` and the `widgets#110` sub-epic line, its pull requests and its backlog. Inspect opens `Migrate sync state to the v2 schema` under `Initiatives / Sync engine v2 / widgets#103` with `5 direct · 6 transitive`: `ledger#58` (tagged cross-repo), `widgets#104`, `widgets#105`, `widgets#107` and `widgets#151` as direct unlocks and `widgets#108` transitive via `widgets#105`. The initiative crumb steps back, `j` keeps focus in the drawer, and Escape closes it with the view, the `#open` and `#prs` scroll offsets and focus on the `›` as they were. A row click opens `Offline mode`, and the Initiatives crumb and the backdrop close the drawer with focus back on the row's `›`. |
| `zoom` | `Z3b` | The drawer and the command bar both show `Needs you 4` while zoomed. Pressing it in the drawer from landing, in the command bar, in a drawer opened from a Queue & Graph node, and in a drawer opened from a 390x844 Issues row closes the drawer, shows Dispatch and focuses the top card, with all 4 cards wholly in view and nothing scrolling sideways. At 390x844, Enter on the `Sync engine v2` `›` opens it and Escape returns focus to that `›`. |
| `zoom` | `Z1` (chain) | The `Sync engine v2` blocker chain offers `Inspect widgets#103` and `Trace on Graph`. |
| `graph` | `Z2` | Queue & Graph arrives grouped: `#p-graph` sits above `#p-flow` at a 52/48 split that ends inside the view, with `Grouped` pressed in a `role="group"` zoom switch and `Critical path: widgets#103 (6 held)`. A one-line banner reads `Critical holding edge: widgets#103 (Sync engine v2) blocks 5 direct (...) and 1 transitive (+widgets#108, 6 total), crossing into Billing via ledger#58.` Every initiative summary node is wholly in view at 1440x900 (at least 6 at 1280x800), their graph node counts sum to all 50 nodes under a header naming 38 edges, `Sync engine v2` reads `run-1 · epic widgets#100 · 19 graph nodes`, `2/12 done · 4 slots +w · 3 run · 6 wait` and `→ Holds 1 cross-group edge to Billing (widgets#103 → ledger#58)`, and `Billing` reads `← Waiting on Sync engine v2 (widgets#103 blocks ledger#58)`. One click on `Sync engine v2` compacts the summaries into a strip and opens the 4-column DAG (`Root & epic watcher`, `Top bottleneck & active`, `Direct unlocks (5)`, `Transitive (+1) & nested queue`) at a 67/31 split, with `widgets#103` hot, all 6 held nodes highlighted, `ledger#58` marked `Cross-repo (Billing)`, every other node dimmed, and every node wholly in view. Enter on `widgets#103` opens its Level 2 inspector over Queue & Graph and Escape returns focus to the node; Collapse group returns to the summaries with focus on `Sync engine v2`; Critical path and the drawer's Trace on Graph both open the expanded DAG with `widgets#103` focused. `Flow queue` reads `Ready (13 · 1 offered, 12 wait for slot)` with no ready pill on any row, `ledger#45` as `Offered free slot (a5)` and the other 12 as `Waits for slot`, beside `Blocked by dependency (11)` with the 5 issues `widgets#103` holds directly highlighted. |
| `graph` | `U1` | Queue & Graph neither scrolls the page nor sideways at 1440x900 light and dark, 1280x800, expanded at both, or on the 390x844 Graph tab. |
| `graph` | `N1` | No pane, summary node or graph node in Queue & Graph has a gradient or box shadow. |
| `graph` | `G11` | The lowest text contrast in view inside Queue & Graph is at least 4.5:1 in light, dark and expanded. |
| | `C5` | Dispatch and Workspace show the same ticket groups and parent chips, the same pull request groups, rows and parents, Recently merged, and the same New issues groups, with at most one context bar and one slot counter. |
| | `CSP` | No console errors on the board and no request leaves the fixture. |

The fixture always runs with the flow on, so the section 5.4 cases for these
parts (flow off, a stale flow cache, an older `/api/state` or `/api/flow`
without the #395 fields, and an empty board) are covered by the
`the_strip_separates_slots_from_running_and_waits_by_cause` and
`needs_you_ranks_by_impact_and_names_the_top_bottleneck_on_its_card` tests in
`tests/all/board.rs`, and for the Initiatives rollup by
`initiatives_roll_up_health_progress_and_every_slot` and
`initiatives_derive_groups_and_health_without_the_server_rollup`, which also
cover Jira tickets, and for Queue & Graph by
`queue_and_graph_groups_initiatives_and_expands_one_on_its_critical_path` and
`queue_and_graph_degrades_when_flow_is_off_stale_or_tracked_elsewhere`: the
`Flow queue is off` note, the `GitHub sync <age> ago` note in the graph
header, and a Jira group marked local state only.

`captures/` holds the last run: `report.json`, `gates.json` and, for each
layout, the landing stills, Expand all, Recently merged opened, New issues
by repository, the Issues in progress scroll slices and the 390x844 landing,
Initiatives and Issues tabs, plus the
zoom drawer at both levels and on the phone, Queue & Graph on arrival,
expanded and after Trace on Graph, and the `atlas#9` card's context in light,
dark and at 390x844.
