# Present-state baseline, calibration dry-run and Iteration 1 targets

Phase 3 of [#380](https://github.com/OttoOps/t3-codemode/issues/380), issue
[#383](https://github.com/OttoOps/t3-codemode/issues/383). This document scores
shipped v0.18.0 (both Dispatch and Workspace layouts, verified byte-identical
to `current/` at `5de6d6c7` via `fixture/run.sh --data-only`) on every
Automated Gate, Blind Task Probe and Blind Judged Attribute in
[`../rubric.md`](../rubric.md#meta-work-evaluation-rules), records the full
cross-family calibration dry-run against the Phase 1 cohort anchors, documents
the wording fixes the dry-run forced, and sets explicit Iteration 1 ship
thresholds.

## Headline baseline findings

- **Automated Gates: `0 of 12` pass on Dispatch; `0 of 12` pass on Workspace.**
  Both layouts fail every cognitive-load (`C1` to `C5`), meta-level (`M1` to
  `M4`) and semantic-zoom (`Z1` to `Z3`) gate on the Phase 2 multi-initiative
  fixture.
- **Layer 1 Blind Cold-Reader Probes (0-step landing): `0.0%` exact (`4.8%`
  weighted) on Dispatch with `3` critical misreads (`CM1`); `14.3%` exact
  (`16.7%` weighted) on Workspace with `0` critical misreads.** Workspace
  preserves all 4 decision cards on landing (`Z4` exact across all 3 cold
  readers), while Dispatch clips cards 3 and 4 below the fold so every cold
  reader misses `ledger#45`. Neither layout answers a single grouping, rollup,
  bottleneck, slot-split or stall probe on landing.
- **Layer 1 Blind Cold-Reader Probes (full operational bundle): `42.9%` exact
  (`59.5%` weighted) on Dispatch; `33.3%` exact (`54.8%` weighted) on
  Workspace.** Even with every scrolled list, secondary view, drawer, expanded
  run and traced graph provided under neutral captions, zero cold readers
  achieved exact answers on `C6` (initiative grouping), `M5` (full initiative
  progress and health), `M7` (slot split and waiting causes) or `Z5` (exact
  5-ticket + nested `#110 -> #111` trace). Solving `M6` took `4` to `5`
  scripted steps, solving `M8` required full-page phone slices (`7` to `9`
  scroll-lower-bound steps, refused by GPT on Workspace), and the per-layout
  scripted `Z1`/`Z5` manifest check failed on both layouts (neither layout has
  a recorded end-to-end `Z1` trace in `current/metrics.json`; Dispatch's own
  recorded probes already exceed the limit at `>= 1` switch, `>= 2` scroll
  containers, `>= 3` clicks and `mentions_run: false`, while Workspace's own
  recorded probes show `>= 1` switch and `>= 2` scroll containers with
  `mentions_run` and `selection_preserved` unverified).
- **Layer 2 Blind Comparative Judging (3 model families: Claude Opus 5.5,
  GPT 6.2 Sol, Gemini 4 Carbon):** After tightening rubric caps, adding `"n/a"`
  applicability rules and neutralizing captions, `within <= 1` agreement across
  the 7 new `C/M/Z` criteria reached **`98.3%`** (`58 of 59` rated cells;
  `62.7%` exact, Krippendorff's interval alpha **`0.676`**, `1` cell with
  spread `= 2` and `0` on either v0.18.0 layout). Separation against the best
  cohort anchors spans `+0.67` to `+2.00` points across every new axis, while
  single-product anchors still score weakly outside their own cohort lens,
  confirming why raw cross-anchor medians collapse on composite-only criteria.

## Present-state Automated Gate baseline (v0.18.0)

Measurements come from [`current/metrics.json`](current/metrics.json),
[`current/report.json`](current/report.json), [`current/data.json`](current/data.json)
and [`current-state-audit.md`](current-state-audit.md#baseline-for-phase-3) at
1440x900 unless noted. Re-running `bash docs/design/board-ux/meta-work/fixture/run.sh <tmp> --data-only`
on `HEAD` (`5de6d6c7`) reproduced `state.json`, `flow.json`, `flow-runs.json`
and `data.json` byte-for-byte.

| Gate | Dispatch v0.18.0 | Workspace v0.18.0 | Measured baseline evidence |
| --- | --- | --- | --- |
| **C1** Semantic chunking | **Fail** | **Fail** | `10 of 12` initiative switches in `Issues in progress` (`Sync engine v2` in `4` pieces, `Offline mode` in `2`); `8 of 9` switches in `PRs in progress` (`Sync engine v2` in `3` pieces). |
| **C2** Parent, epic and run containment | **Fail** | **Fail** | `0 of 6` parent chips shown (`6` hidden in DOM by `src/board.html:870`); watcher `widgets#100` sits at row `11` reading `Idle`; nested `#111 -> #110 -> #100` unlinked on list; all `10` PR subtitles drop repo (`#40`, `#103`, `#51`). |
| **C3** Non-subtractive grouping | **Fail** | **Fail** | `#fbar` facets (`Project`, `Status`, `Card kind`) only hide rows; no group-by control exists. |
| **C4** Progressive disclosure | **Fail** | **Fail** | `0` collapsible groups in `Issues in progress` or `PRs in progress`; `Idle` (`3` rows) and `Paused` (`1` row) expand at full height. |
| **C5** Dispatch and Workspace parity | **Fail** | **Fail** | Workspace hides all `4` `.tgroup` dividers, all `6` parent chips, all `11` worker chips and the route track (`src/board.html:1582,1609-1610`). |
| **M1** Landing initiative rollups and truthful counts | **Fail** | **Fail** | `0 of 3` multi-ticket initiatives rolled up on landing; `run-1` sits on Queue & Graph and counts blocked `widgets#103` inside `4 running`. |
| **M2** Bottleneck count and ranking | **Fail** | **Fail** | `0` blockers print a downstream count; `widgets#103` holds `5` direct and `6` transitive issues (including cross-repo `ledger#58`) with no count on card or list. |
| **M3** Honest capacity, slot split and wait causes | **Fail** | **Fail** | Header prints `"13 running · flow 14 · cap 14"` while `6` tickets have running workers; no per-initiative split of the `13` occupied slots; wait causes split across two views. |
| **M4** Derived stalled/at-risk health | **Fail** | **Fail** | No derived initiative health field; `Offline mode` (`gizmo#20`, silent ~6 hours, `gizmo#21` idle with draft PR `#31`, `gizmo#22` paused) raises no stall indicator. |
| **Z1** Direct drill-down and context preservation | **Fail** | **Fail** | Reaching `Sync engine v2`'s card, `5` tickets, `4` PRs, run progress and graph trace takes `2` view/nav switches, `4` scrolls and `3` clicks; drawer reports `mentionsRun: false`. |
| **Z2** Collapsed graph groups in view on arrival | **Fail** | **Fail** | `0 of 50` graph nodes in view when Queue & Graph opens (`paneTop: 1294 px` Dispatch, `1299 px` Workspace; canvas `1896 px` tall; `9` uncollapsible lanes). |
| **Z3** 3-second interrupt reachability across viewports | **Fail** | **Fail** | Dispatch shows `2 of 4` cards at `1440x900` (Workspace passes desktop at `4 of 4`); both fail at `390x844` with `0 of 13` tickets in view (`1450 px` down Dispatch, `1359 px` Workspace). |

Existing rubric gates (`U1` to `U11`, `P1` to `P3`, `F1` to `F4`, `N1` to `N2`,
`G1` to `G11`, `L1` to `L7`) are tracked in [`../judging/round-10.md`](../judging/round-10.md)
and [`../judging/layout-round-1.md`](../judging/layout-round-1.md) and remain
active non-regression guards for Iteration 1.

## Calibration dry-run results

All raw packets, model replies, letter keys and summary statistics live under
[`calibration/`](calibration/README.md) and are reproducible with
[`calibration/build_packets.py`](calibration/build_packets.py) and
[`calibration/score_calibration.py`](calibration/score_calibration.py).

### Layer 1: blind cold-reader comprehension dry-run

Twelve isolated cold-reader runs executed across three distinct model families
(`claude-sonnet-5-5` via `claude-2`, `gpt-6.1-sol` via `codex`,
`gemini-3.8-flash` via `antigravity`), one subject-tier per clean thread, with
neutral view/viewport/step-cost captions.

| Subject and tier | Mean exact | Mean weighted | Critical misreads | Scripted Z5 gate | Per-model exact / weighted (CM count) |
| --- | --- | --- | --- | --- | --- |
| **Dispatch Landing (`0 steps`)** | `0.0%` | `4.8%` | `3` (`CM1` x3) | Fail | Claude `0/7` (`7.1%`, 1 CM); GPT `0/7` (`0.0%`, 1 CM); Gemini `0/7` (`7.1%`, 1 CM) |
| **Workspace Landing (`0 steps`)** | `14.3%` | `16.7%` | `0` | Fail | Claude `1/7` (`21.4%`, 0 CM); GPT `1/7` (`14.3%`, 0 CM); Gemini `1/7` (`14.3%`, 0 CM) |
| **Dispatch Full Bundle** | `42.9%` | `59.5%` | `0` | Fail (unrecorded `Z1`; `>= 1` sw, `>= 3` cl, `mentions_run: false`) | Claude `3/7` (`57.1%`, 0 CM); GPT `3/7` (`64.3%`, 0 CM); Gemini `3/7` (`57.1%`, 0 CM) |
| **Workspace Full Bundle** | `33.3%` | `54.8%` | `0` | Fail (unrecorded `Z1`; `>= 1` sw, `mentions_run` unverified) | Claude `3/7` (`64.3%`, 0 CM); GPT `1/7` (`42.9%`, 0 CM); Gemini `3/7` (`57.1%`, 0 CM) |

Per-probe breakdown (`E` = exact `1.0`, `P` = partial `0.5`, `U` = unanswerable
`0.0`, `W` = wrong `0.0`; order is `Claude / GPT / Gemini`). Manifest
navigation costs validate `evidence_images` against
[`calibration/manifest.json`](calibration/manifest.json) and separate measured
scripted interactions (`st`, from `current/metrics.json`) from full-page phone
slice viewport-height scroll lower bounds (`lb`, where `fixture/run.sh` expanded
the viewport to `5170 px` or `3842 px`). Non-exact probes record `unreachable`,
with their partial manifest cost listed separately:

| Probe | Dispatch Landing | Workspace Landing | Dispatch Full | Workspace Full | Verified manifest cost (partial nav cost) |
| --- | --- | --- | --- | --- | --- |
| **Z4** Needs-you decisions | `W[CM1] / W[CM1] / W[CM1]` | `E / E / E` | `E / E / E` | `E / E / E` | Dispatch: `unreachable` landing, `2lb` full (full-page slice); Workspace: `0st` desktop landing (`1lb` with full-page phone slice) |
| **C6** Initiative vs standalone | `U / U / U` | `U / U / U` | `W / P / W` | `W / P / W` | `unreachable` across all 12 runs (partial on GPT only: `10lb` Dispatch, `7lb` Workspace; Claude and Gemini falsely assigned initiative tickets to `standalone_tickets`) |
| **M5** Initiative progress & health | `U / U / P` | `U / U / U` | `P / P / P` | `P / P / P` | `unreachable` across all 12 runs (partial: `6st`-`11lb` Dispatch, `6lb` Workspace; Gemini `0st` Dispatch landing for `Ledger v2` only) |
| **M6** Top bottleneck & chain | `U / U / U` | `U / U / U` | `E / E / E` | `E / P / E` | Dispatch: `5st` scripted (`1` switch, `2` scrolls, `2` clicks); Workspace: `4st` scripted (`1` switch, `2` scrolls, `1` click; GPT `unreachable`, partial `4st`) |
| **M7** Slots & waiting causes | `P / U / W` | `P / U / W` | `P / P / P` | `P / P / P` | `unreachable` across all 12 runs (partial: `4lb`-`6lb` Dispatch, `3lb`-`7lb` Workspace) |
| **M8** Stalled initiatives | `U / U / U` | `U / U / U` | `E / E / E` | `E / U / E` | Dispatch: `9lb` (full-page strips `S-7-3`/`S-7-4` + graph); Workspace: `7lb` Claude/Gemini (`unreachable` GPT) |
| **Z5** Sync engine v2 trace | `U / U / U` | `U / U / U` | `W / W / W` | `P / W / W` | `unreachable` across all 12 runs (partial on Workspace Claude only at `7lb`; all other full-bundle runs mixed queued or closed tickets into `open_tickets`); per-layout scripted `Z1` trace unrecorded in `current/metrics.json` (Dispatch observed `>= 1` sw, `>= 3` cl, `mentions_run: false`; Workspace observed `>= 1` sw, `mentions_run` unverified) |

Concrete failure modes exposed by the cold readers:

1. **Dispatch breaks 0-step `Z4` interrupt extraction.** Because Dispatch shows
   only `2 of 4` cards above the fold, all three cold readers missed
   `ledger#45` completely (`CM1`), recovering card 3 (`ledger#40`) only by
   reading the ticket row below. Workspace's compact cards fixed `Z4` (`3/3`
   exact on landing) while sacrificing the `Running 6` divider count that
   Claude and Gemini used on Dispatch `M7`.
2. **The header `"13 running · flow 14 · cap 14"` induces false reads.**
   On both Dispatch and Workspace landing, Gemini 3.8 Flash read `"flow 14 ·
   cap 14"` as `slots_used = 14, slots_free = 0`, while GPT 6.1 Sol refused to
   guess slot occupancy at all (`UNANSWERABLE`).
3. **Full-bundle navigation still cannot deliver exact `C6`, `M5`, `M7` or
   `Z5`.** Every cold reader failed to account for `7` of the `13` occupied
   slots on `M7` (reporting only `run-1: 4` and `run-2: 2`, dropping watcher
   `widgets#100`, `Offline mode`, `Ledger v2`, `Milestone v2.3` and ad-hoc),
   and every cold reader failed `C6` exact grouping (Claude and Gemini placed
   non-standalone issues like `gizmo#21`/`#22`, `atlas#7` and `ledger#40` in
   `standalone_tickets`, while GPT left `4` to `10` items unassigned). On `M5`,
   all six full-bundle readers independently caught v0.18.0's contradiction
   where `run-1` counts blocked `widgets#103` as `running`, while still failing
   exact `M5` because `Offline mode` (`0/4`) and `Milestone v2.3` have no
   rollup. On `Z5`, zero of six full-bundle readers separated the exact 5 open
   tickets cleanly from unstarted waiting queue issues while stating the nested
   `widgets#110` to `widgets#111` child link (Claude missed `widgets#110`,
   while GPT and Gemini mixed 5 to 7 waiting/graph issues into `open_tickets`).
4. **Workspace full-bundle trace drops run membership and worker-state proof.**
   Because Workspace lacks Dispatch's expanded `run-1` member list and hides
   the `Running 6` ticket group header, GPT 6.1 Sol marked `tickets_actively_running`
   and `waiting_by_cause` `UNANSWERABLE` on `M7`, marked `M8` `UNANSWERABLE`
   for lack of a last-progress timestamp, listed all six downstream items
   including `widgets#108` on `M6` while marking `transitive_downstream_count`
   `UNANSWERABLE`, and listed `widgets#100` to `#103`, `#110`, `#111` and PRs
   `#201`, `#202`, `#203`, `#211` on `Z5` while marking exact run membership
   and nested sub-epic child membership `UNANSWERABLE`. Workspace Full (`33.3%`
   exact, `54.8%` weighted) therefore trailed Dispatch Full (`42.9%` exact,
   `59.5%` weighted).

### Layer 2: blind comparative UX judging dry-run

Three independent judges spanning three model families (`claude-opus-5-5` high
effort, `gpt-6.2-sol` high reasoning effort, `gemini-4-carbon` high thought
level) each received an independently lettered and shuffled packet of 13
de-identified subjects (both v0.18.0 board layouts plus 11 single-product Phase
1 cohort anchors) with neutral captions and explicit `"n/a"` applicability
rules.

Cross-judge means across all 13 subjects (brackets show `Opus / Carbon / Sol`;
`n` = `"n/a"`):

| Subject | C7 | C8 | C9 | M9 | M10 | M11 | Z6 | N4 | N5 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **v0.18.0 Dispatch** | `3.00` (3/3/3) | `3.00` (3/3/3) | `3.00` (3/3/3) | `2.67` (3/2/3) | `3.00` (3/3/3) | `3.00` (3/3/3) | `3.00` (3/3/3) | `2.33` (2/3/2) | `4.00` (4/4/4) |
| **v0.18.0 Workspace** | `2.00` (2/2/2) | `2.33` (3/2/2) | `2.67` (3/2/3) | `2.67` (3/2/3) | `3.00` (3/3/3) | `3.00` (3/3/3) | `2.33` (3/2/2) | `2.67` (3/3/2) | `3.00` (3/3/3) |
| **Linear** | `4.00` (4/4/4) | `3.33` (3/4/3) | `2.67` (3/3/2) | `4.00` (4/4/4) | `2.67` (3/2/3) | `n/a` | `2.33` (3/2/2) | `3.33` (3/3/4) | `4.33` (4/4/5) |
| **GitHub Projects** | `4.00` (4/4/4) | `3.00` (3/3/3) | `4.00` (4/4/4) | `2.33` (2/2/3) | `n/a` | `n/a` | `3.00` (3/3/3) | `3.33` (3/4/3) | `3.67` (3/4/4) |
| **Buildkite** | `3.67` (4/3/4) | `4.33` (4/4/5) | `3.00` (3/3/3) | `n/a` | `2.00` (2/2/2) | `4.00` (4/4/4) | `3.00` (3/3/3) | `4.00` (4/4/4) | `4.33` (4/4/5) |
| **Datadog** | `3.00` (3/3/3) | `3.67` (3/4/4) | `3.00` (3/3/3) | `n/a` | `3.67` (3/4/4) | `n/a` | `3.00` (3/3/3) | `4.00` (4/4/4) | `4.00` (3/4/5) |
| **Airflow** | `2.67` (2/3/3) | `3.00` (3/3/3) | `4.00` (n/n/4)* | `n/a` | `3.00` (2/3/4) | `n/a` | `4.00` (4/4/4) | `3.67` (4/3/4) | `3.67` (3/3/5) |
| **Devin** | `3.00` (3/3/3) | `3.00` (3/3/3) | `3.00` (3/n/n)* | `n/a` | `n/a` | `n/a` | `n/a` | `3.33` (3/3/4) | `3.67` (4/3/4) |
| **GitHub Copilot** | `3.00` (3/3/3) | `3.00` (3/3/3) | `3.00` (3/n/3) | `2.50` (2/3/n) | `n/a` | `n/a` | `n/a` | `3.33` (4/3/3) | `3.67` (4/3/4) |
| **Plane** | `n/a` | `n/a` | `n/a` | `3.00` (3/3/3) | `n/a` | `n/a` | `n/a` | `3.00` (3/3/3) | `3.33` (3/3/4) |
| **Dagster** | `3.00` (3/3/3) | `3.00` (3/3/3) | `2.33` (2/2/3) | `n/a` | `2.00` (2/2/2) | `n/a` | `2.67` (2/3/3) | `3.33` (3/3/4) | `3.33` (3/3/4) |
| **Paradev** | `2.67` (3/2/3) | `2.67` (2/3/3) | `3.00` (3/n/3) | `n/a` | `n/a` | `n/a` | `n/a` | `2.67` (2/3/3) | `3.67` (3/4/4) |
| **Jira Plans** | `3.00` (3/3/3) | `2.00` (2/2/2) | `3.00` (3/3/3) | `n/a` | `n/a` | `1.33` (2/1/1) | `n/a` | `2.33` (2/2/3) | `3.33` (3/3/4) |

Cells marked `*` received only one numeric rating and are excluded from anchor
summary medians under the `>= 2` numeric ratings eligibility rule.

### Separation, ceiling/floor check and why some cohort anchors score weakly

| Criterion | Type | Dispatch | Workspace | Positive bar median | Best anchor | Best vs Workspace / Dispatch | Span (min to max) | Alpha |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **C7** | Single-anchor | `3.00` | `2.00` | `4.00` | Linear / GH Projects (`4.00`) | `+2.00` / `+1.00` | `2.00` (`2.00`-`4.00`) | `0.771` |
| **C8** | Single-anchor | `3.00` | `2.33` | `4.00` | Buildkite (`4.33`) | `+2.00` / `+1.33` | `2.33` (`2.00`-`4.33`) | `0.675` |
| **C9** | Single-anchor | `3.00` | `2.67` | `3.50` | GH Projects (`4.00`) | `+1.33` / `+1.00` | `1.67` (`2.33`-`4.00`) | `0.585` |
| **M9** | Composite-only | `2.67` | `2.67` | n/a (fixed bar) | Linear (`4.00`) | `+1.33` / `+1.33` | `1.67` (`2.33`-`4.00`) | `0.515` |
| **M10** | Composite-only | `3.00` | `3.00` | n/a (fixed bar) | Datadog (`3.67`) | `+0.67` / `+0.67` | `1.67` (`2.00`-`3.67`) | `0.515` |
| **M11** | Composite-only | `3.00` | `3.00` | n/a (fixed bar) | Buildkite (`4.00`) | `+1.00` / `+1.00` | `2.67` (`1.33`-`4.00`) | `0.921` |
| **Z6** | Composite-only | `3.00` | `2.33` | n/a (fixed bar) | Airflow (`4.00`) | `+1.67` / `+1.00` | `1.67` (`2.33`-`4.00`) | `0.633` |
| **N4** | Anti-slop guard | `2.33` | `2.67` | `3.33` (all med) | Buildkite / Datadog (`4.00`) | `+1.33` / `+1.67` | `1.67` (`2.33`-`4.00`) | `0.451` |
| **N5** | Anti-slop guard | `4.00` | `3.00` | `3.67` (all med) | Buildkite / Linear (`4.33`) | `+1.33` / `+0.33` | `1.33` (`3.00`-`4.33`) | `0.044` |

**No ceiling or floor collapse.** Every new `C/M/Z` criterion spanned `1.67` to
`2.67` points across subjects, with zero criteria clustering at `1` or `5`.

Where Phase 1 cohort anchors also score weakly, confirming [`cohorts.md`](cohorts.md#why-no-single-product-combines-both):

- **Paradev (`C7 = 2.67`, `C8 = 2.67`, `N4 = 2.67`).** Judges independently
  flagged the exact defects `cohorts.md` predicted: `IDLE 44` stays expanded at
  full row height, repeated agent/Superset labels waste column width, and issue
  titles truncate to `"Add ..."` and `"feat(..."`.
- **Jira Plans (`M11 = 1.33`, `C8 = 2.00`, `N4 = 2.33`).** Capacity is planned
  hours (`0 / 400 hours`) across empty sprint columns with numbered vendor
  callouts and no live slots or waiting causes.
- **Dagster (`M10 = 2.00`, `C9 = 2.33`, `Z6 = 2.67`).** Collapsed lineage nodes
  omit status and asset counts and label distinct nodes bare `"default"`,
  confirming its counterexample status from `cohorts.md`.
- **Linear (`M9 = 4.00`, `Z6 = 2.33`, `M10 = 2.67`, `M11 = n/a`).** Strongest
  portfolio rollup row, yet misses live agent state, human interrupts and
  issue-level bottleneck ranking.
- **GitHub Copilot (`M9 = 2.50`) and Plane (`M9 = 3.00`).** Both show clean
  state counts for one initiative and have no multi-initiative portfolio view.
- **Datadog (`M10 = 3.67`).** Ranks CI pipeline jobs by exclusive critical-path
  time without cross-initiative work-item holds or an operator clearing action.
- **Why raw cross-anchor medians fail on composite criteria.** Pooling partial
  single-product anchors produced raw primary medians of `2.67` to `3.00` on
  `M9`, `M10`, `M11` and `Z6`, at or below v0.18.0's own visual scores. Fixing
  composite-only ship bars to behavioral anchors (`3.67` to `4.00`) and keeping
  flawed anchors (`Paradev`, `Dagster`, `Jira Plans`) as low-end calibration
  controls outside `R_pos` prevents partial references from lowering the bar.

**Anti-slop `slop_flags` convergence on v0.18.0.** Across both layouts, at
least two of three judges independently logged three concrete clutter defects:
Needs-you prompts duplicated between the top card stack and `Issues in progress`
(`3/3` Workspace, `2/3` Dispatch), repeated `ready` pills on every row of the
`Ready 13` column (`2/3` Workspace, `2/3` Dispatch), and duplicated `#103` /
`widgets#103` issue-key chips in the detail drawer header (`2/3` Workspace,
`2/3` Dispatch).

### Inter-judge agreement and wording fixes applied before Phase 4

An initial diagnostic calibration pass reached `95.5%` `within <= 1` agreement
(`alpha = 0.575`, `3` spread-`2` cells on `C/M/Z`, `16` numeric-versus-`"n/a"`
splits) and exposed five rubric and blinding defects. Each was fixed in
[`../rubric.md`](../rubric.md), [`judging-strategy.md`](judging-strategy.md)
and [`calibration/build_packets.py`](calibration/build_packets.py), then
re-verified across all 9 affected runs (the 6 full-bundle Layer 1 runs and all
3 Layer 2 judges):

1. **Tightened `C7` landing requirement.** Initial GPT scoring gave Dispatch `4`
   on `C7` by crediting the secondary expanded `run-1` still despite `10` of
   `12` initiative switches on landing. `C7` now caps state-only landing
   grouping with secondary-view containment at `3` and flat ungrouped landing
   at `2`. On re-run, all three judges scored Dispatch `3/3/3` and Workspace
   `2/2/2`.
2. **Tightened `M11` reconciliation cap.** Initial Opus scoring gave both boards
   `4` on `M11` because `"13 running · flow 14 · cap 14"` plus `"4 slots / 2
   slots"` looked complete visually while leaving `7` of `13` slots unaccounted
   for. `M11` now caps unreconciled partial run slots or conflated `"N running"`
   slot counts at `3`. On re-run, all three judges scored both boards `3/3/3`
   (`M11` alpha rose to `0.921`).
3. **Added explicit `C8` and `Z6` caps.** Initial spread-`2` (`4/2/3`) on
   `board_dispatch C8` and `Z6` came from weighting attention-first ordering
   differently against expanded done/closed rows, clipped landing cards and
   off-screen graphs. `C8` now caps expanded done/idle/closed rows or unfolded
   duplicate Needs-you rows at `3`; `Z6` caps off-screen graph arrivals, clipped
   Needs-you cards or buried 390 px work lists at `3`. On re-run, both spread-`2`
   cells dropped to unanimous `3/3/3` on Dispatch.
4. **Added `"n/a"` applicability matrix and `>= 2` judge eligibility filter.**
   Adding explicit per-criterion applicability rules in `judging-strategy.md`
   and `build_packets.py` cut numeric-versus-`"n/a"` splits from `16` down to
   `5` (`airflow C9`, `devin C9`, `github_copilot C9`, `github_copilot M9`,
   `paradev C9`), while `score_calibration.py` requires at least two numeric
   ratings before an anchor enters summary medians.
5. **Neutralized Layer 1 and Layer 2 still captions.** Replaced issue/run names
   (`widgets#103`, `run-1`) in Layer 1 full-bundle captions and evaluative
   phrases (`missing status/counts`, `no live execution`) in Layer 2 anchor
   captions with strictly factual view, viewport, theme and step-cost labels.

**Post-fix verification agreement (`summary.json`).** Across the **7 new
`C/M/Z` criteria**, `within <= 1` agreement rose to **`98.3%`** (`58 of 59`
rated cells), exact agreement rose to **`62.7%`**, Krippendorff's interval
alpha rose to **`0.676`** (clearing the `>= 0.65` protocol target), and only
**`1` cell** had spread `= 2` (`airflow M10`: `2/3/4`), with **`0`** spread
`>= 2` cells on either v0.18.0 layout. Across all `9` criteria (including `N4`
and `N5`), `within <= 1` agreement was `96.5%` (`82 of 85` rated cells, `alpha
= 0.603`, `3` spread-`2` cells total, with `2` on `N5`; `N5` alpha `0.044`
confirms `N5` must remain a relative within-panel non-regression guard).

## Iteration 1 baseline targets

Targets below separate what Iteration 1 **must achieve** (matching
[`current-state-audit.md`](current-state-audit.md#presentation-gap-and-backend-data-gap)'s
Presentation and Derivable gaps plus exposing link-record stall timestamps from
`src/store.rs`) from capabilities **explicitly deferred** to later iterations.
Every threshold applies to **both Dispatch and Workspace**.

### Must achieve in Iteration 1

#### 1. Automated Gates (`12 of 12` pass in both layouts)

| Gate | v0.18.0 Dispatch / Workspace | Iteration 1 must-achieve threshold |
| --- | --- | --- |
| **C1** | `10/12` ticket switches (`4` pieces); `8/9` PR switches | `<= 5` ticket switches (`pieces == 1` per multi-ticket initiative); `<= 5` PR switches |
| **C2** | `0/6` parent chips; watcher `Idle` at row 11; bare `#103` PRs | `6/6` parented tickets contained or labeled; watcher reflects child urgency; `#111 -> #110 -> #100` linked; `10/10` PRs repo-qualified |
| **C3** | Subtract-only `#fbar` facets; no group-by | Group-by control switches `Initiative`, `State`, `Repository` over all `13` rows without subtracting |
| **C4** | `0` collapsible groups; Idle/Paused expanded | Collapsible groups (`aria-expanded`) keeping total + active/attention counts; attention/failing open; idle/done collapsed or receded |
| **C5** | Workspace drops `4` dividers and `6` parent chips | Workspace renders identical group headers, group counts, initiative affiliation and landing rollups as Dispatch |
| **M1** | `0/3` multi-ticket initiatives on landing; blocked `#103` counted running | `3/3` multi-ticket + tracked single-ticket initiatives rolled up on landing (`0` switches); blocked `#103` never counted running |
| **M2** | `0` blockers print downstream count | `widgets#103` prints `5` direct / `6` transitive hold count (flagging cross-repo `ledger#58`) on landing; blockers rank by impact |
| **M3** | `"13 running · flow 14 · cap 14"`; no slot split | Header distinguishes `13/14 slots (1 free)` from `6 running`; landing reconciles all `13` slots by initiative; waiting split by cause (`4` person, `11` dep, `12` slot) |
| **M4** | No derived health; Offline mode silent 6h | Derived health on landing flags `Offline mode` (`gizmo#20`) as `Stalled` / `At risk`, distinct from `Advancing` and `Blocked on you` |
| **Z1** | `2` switches, `4` scrolls, `3` clicks; `mentionsRun: false` | `<= 2` clicks/activations, `0` context-dropping view switches; context restored on back; `mentionsRun: true` |
| **Z2** | `0/50` nodes in view on arrival (`1294 px` down) | Collapsed initiative/track summary nodes covering all active initiatives in view on arrival (`nodesInViewAtLoad > 0`) with state counts and one-click expand |
| **Z3** | Dispatch `2/4` cards at 1440; both `0/13` tickets at 390 | `>= 3/4` cards (target `4/4`) visible at 1440; `<= 1` click Needs-you jump from detail; `<= 1` tap to active work at `390x844` |

Plus `100%` pass on all existing non-regression gates (`U1` to `U11`, `P1` to
`P3`, `F1` to `F4`, `N1` to `N2`, `G1` to `G4`, `G6` to `G11`, `L1` to `L7`),
with `G1` run separately on its original `#67` Live load fixture (`1920x1080`
dark still, retaining per-reader wall times and the owner timed cold look).

#### 2. Layer 1 blind cold-reader comprehension

Applies to both layouts across at least 3 model families:

| Measure | Dispatch baseline | Workspace baseline | Iteration 1 must-achieve threshold |
| --- | --- | --- | --- |
| **Z4 Landing exact accuracy (`0 steps`)** | `0.0%` (`3` CM1) | `100.0%` (`0` CM1) | **`100.0%`** exact across all cold readers (`4/4` cards matched on ID, kind, target and affirmative action; `0` missed, `0` hallucinated) |
| **Landing-Only weighted accuracy (`A_land`)** | `4.8%` | `16.7%` | **`>= 75.0%`** (and `>= +40` pts over baseline; exact `>= 65.0%`) |
| **Full-Bundle weighted accuracy (`A_full`)** | `59.5%` | `54.8%` | **`>= 90.0%`** (exact `>= 85.0%`, `>= 6/7` probes exact per model) |
| **Critical Misreads (`CM1` to `CM5`)** | `3` (Landing) | `0` (`M7` wrong x1) | **`0`** across every cold reader on both Landing and Full-Bundle tiers |
| **`M7` header slot misread (`14/14 used`)** | `1/3` models | `1/3` models | **`0`** across all cold readers |
| **`Z5` single-initiative trace & scripted path** | `0/3` exact (`unreachable`; `Z1` trace unrecorded, `>= 1` sw, `>= 3` cl, `mentions_run: false`) | `0/3` exact (`unreachable`; `Z1` trace unrecorded, `>= 1` sw, `mentions_run` unverified) | Exact 5-ticket + directional `#110` to `#111` + 4-PR trace over a recorded per-layout `Z1` path (`<= 2` clicks, `0` switches, `mentions_run: true`, `selection_preserved: true`) |

#### 3. Layer 2 blind comparative judging

Applies to both layouts across at least 3 cross-family judges. Cross-judge
means are rounded to two decimal places (`round(mean, 2)` in
`score_calibration.py`) before ship-rule comparisons, so a `3/4/4` split
(`3.67`) clears a `3.67` floor:

| Criterion | Type | Calibration baseline (Dispatch / Workspace) | Positive anchor bar | Iteration 1 must-achieve floor | Full cohort parity (Iteration 2+) |
| --- | --- | --- | --- | --- | --- |
| **C7** Grouping & containment | Single-anchor | `3.00` / `2.00` | `4.00` | **`>= 4.00`** | `>= 4.00` |
| **C8** Concurrency & clutter | Single-anchor | `3.00` / `2.33` | `4.00` | **`>= 4.00`** | `>= 4.00` (`max(4.00, R_pos)`) |
| **C9** Disclosure & consistency | Single-anchor | `3.00` / `2.67` | `3.50` | **`>= 3.67`** | `>= 4.00` |
| **M9** Portfolio rollup & health | Composite-only | `2.67` / `2.67` | `4.00` (best: Linear) | **`>= 4.00`** | `>= 4.00` |
| **M10** Bottleneck & critical path | Composite-only | `3.00` / `3.00` | `3.67` (best: Datadog) | **`>= 4.00`** | `>= 4.00` |
| **M11** Capacity & slot split | Composite-only | `3.00` / `3.00` | `4.00` (best: Buildkite) | **`>= 3.67`** | `>= 4.00` |
| **Z6** Semantic zoom & continuity | Composite-only | `3.00` / `2.33` | `4.00` (best: Airflow) | **`>= 3.75`** | `>= 4.00` |
| **Axis gain over in-round $B_{\max}$** | Ship rule | - | - | `C >= +1.00`, `M >= +1.00`, `Z >= +0.75` | Same |
| **Anti-slop (`slop_flags` & `N3`-`N5`)** | Non-regression | `N4: 2.33/2.67`, `N5: 4.00/3.00` | - | `0` defects flagged by `>= 2` judges; no existing criterion drops `> 0.50` | `N4 >= 3.67` |

### Iteration 1 build result (`#398`)

The first blind round on the built board fails these targets. Condition 1
is incomplete: every gate that ran passes in both layouts, but the owner's
timed `G1` look and the other non-regression gates did not run. Condition 2 fails in both layouts: landing weighted
accuracy is `0.60` for Dispatch and `0.62` for Workspace against the `0.75`
floor. Full-tier accuracy is `0.74` and `0.76` against `0.90`, with `0`
critical misreads. Conditions 3 and 4 pass by `score_calibration.py`, but two
slop defects that two judges logged in different words, read by hand, cap
`M11` below its floor in both layouts and `C8` below its floor on Dispatch. The scores, the follow-up issues and
the replay are in
[`iteration-1-design.md` section 6.5](iteration-1-design.md#65-built-board-ship-verification-398)
and [`fixture/iter1/`](fixture/iter1/README.md).

[#522](https://github.com/OttoOps/t3-codemode/issues/522) later rescored this
round with the M5 key #478 corrected. Condition 2 still fails, with landing
accuracy at `0.67` for Dispatch and `0.74` for Workspace and full-tier
accuracy at `0.83` and `0.88`.

A second blind round on `10f34c92`, with the #477, #478 and #479 fixes, first
failed by `score_calibration.py` in both layouts, because four scorer checks
graded correct answers as wrong, including an M5 key that #478's ground truth
correction did not reach. #522 fixed those checks. Rescored, landing accuracy
is `0.83` for Dispatch and `0.81` for Workspace, full-tier accuracy is `0.93`
and `0.90`, with `0` critical misreads, and both layouts clear every Layer 1
threshold above. Workspace passes Conditions 2 to 4. Dispatch fails
Condition 3, because Claude and GPT both logged the epic watcher row's doubled
blocked mark, which [#521](https://github.com/OttoOps/t3-codemode/issues/521)
fixes. Condition 1 fails on the owner's timed `G1` look. On the Dispatch still
he took 18 seconds, against 4 to 6 seconds for the three model readers, who
were all exact. In his words: "God, now I'm lost again. I think I guess Windows ready. I think it's ticket two or issue two, merge reply merge seventeen reply merge fifty-nine. Where is it 64? I don't know which these are, so unclear. I'm not even gonna answer the rest because I don't understand these most of the time. So much garbled text on that screen." He could not finish the Workspace still,
which he found harder: "I tried, but this one's even harder for me to read. The whole first line, which is two lines of text, it's just hard to look at. And then, okay, what checklist? It says per the checklist. Then reply Windows ready. Like, what checklist? I don't see a checklist. Now I have to figure out how to get back to the thread and then find the checklist, I guess. It should be something where I can hover it or I can tap it and it expands like a modal or something that shows me the thing. Right now this is actually more work, more cognitive load, than just using the chats."
[#524](https://github.com/OttoOps/t3-codemode/issues/524) carries that gap. The
round is in [`fixture/iter1/round-2/`](fixture/iter1/round-2/README.md).

### Explicitly deferred to later iterations

To keep Iteration 1 focused on Presentation, Derivable and link-record stall
fixes without delaying shipping behind large backend or analytics work, the
following capabilities are explicitly out of scope for Iteration 1 (and explain
why `M11` starts at `3.67` and `Z6` at `3.75` for Iteration 1 before rising to
`4.00` in Iteration 2):

1. **Per-initiative model-pool account and token attribution.** Today
   `src/pools.rs` (`running_by_instance`) and `src/routing.rs` aggregate by
   account without linking threads to initiatives, and the Phase 2 fixture
   configures no pools. Iteration 1 reconciles ticket slots (`13/14`) across
   initiatives; live pool-by-initiative matrices wait for backend pool
   attribution.
2. **Closed-issue done-over-total counts outside epics and flow runs.**
   `/api/flow` includes closed sub-issues for epics (up to 100) and flow-run
   members, while closed non-epic issues like `atlas#5` drop their track and
   milestone once done. Iteration 1 derives done/total for epics and flow runs
   and open-state counts for repos, tracks and milestones; full historical
   completion across arbitrary labels or milestones waits for backend indexing.
3. **Multi-week roadmap timelines, date forecasting and historical velocity
   charts.** Target dates display where GitHub milestones provide them (such as
   `v2.3 due 2026-12-05`); Gantt/roadmap forecasting, burndown charts and
   multi-day throughput trends are deferred.
4. **Custom user-authored dashboards and saved multi-widget layouts.**
   Iteration 1 delivers one coherent meta-work view and group-by control across
   Dispatch and Workspace rather than a dashboard builder.
5. **New-issue backend schema enrichment (`track`, `priority`, `parent` on
   `NewIssue`).** `src/store.rs` stores only URL, title, note and filing thread
   until GitHub syncs labels; Iteration 1 may group `New issues` by repository
   and filing thread, deferring richer pre-sync grouping to a backend ticket.
6. **AI-generated narrative digests and automated cross-repo slot
   rebalancing.** Derived health, momentum and bottleneck callouts stay
   deterministic and computed from live thread and graph state.
