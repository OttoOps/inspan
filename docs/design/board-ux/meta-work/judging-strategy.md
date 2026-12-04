# Blind judging strategy for meta-work visibility

Phase 3 of [#380](https://github.com/OttoOps/t3-codemode/issues/380), issue
[#383](https://github.com/OttoOps/t3-codemode/issues/383). This document sets
the evaluation protocol that every candidate board build and Iteration 1 design
mockup must clear before shipping.

## Why two layers are mandatory

In [#28](https://github.com/OttoOps/t3-codemode/issues/28), blind visual
judging on static screenshots approved a board layout that failed operational
readability in [#67](https://github.com/OttoOps/t3-codemode/issues/67). Judges
rewarded cleaner typography and panels while missing that a cold operator still
could not tell which tickets waited on them. Meta-level visibility carries the
same failure mode at higher stakes: an attractive summary bar or card grid can
score well visually while hiding a cross-repo blocker, counting a blocked
ticket as running, or burying an urgent decision card.

To block that failure mode, evaluation runs in four ordered checks:

1. **Automated Gates** verify deterministic layout, grouping, rollup, capacity
   and zoom invariants in the DOM and JSON payloads (`fixture/run.sh`).
2. **Perception tier** checks whether a person can read the board at a glance.
   The owner's timed `G1` look gates Condition 1, measured perception checks
   in code gate WCAG 1.4.3 and report the rest, and a glance tier of model
   readers on downscaled stills is a diagnostic
   ([Perception tier](#perception-tier)).
3. **Layer 1 (Blind Cold-Reader Comprehension and Cognitive-Load Probes)**
   tests whether independent models reading de-identified captures can extract
   exact operational truth on the Phase 2 fixture without critical misreads and
   measures the interaction steps required to reach each answer.
4. **Layer 2 (Blind Comparative UX Judging)** has three independent judges
   from distinct model families score anonymized multi-state capture bundles of
   the baseline, candidate(s) and Phase 1 cohort anchors, with mandatory
   image-cited evidence, anti-slop checks, and visual-presentation questions
   answered against region marks.

Layer 2 scores cannot override a Layer 1 comprehension failure or a critical
misread, and no model reader can stand in for the owner's `G1` look. Agent
judging alone never ships a change; owner sign-off is the final gate.

The perception tier, the panel and the presentation questions come from the
[#525](https://github.com/OttoOps/t3-codemode/issues/525) survey,
[`research/perception-judging-survey.md`](research/perception-judging-survey.md#recommended-method).
In round 2 of [#398](https://github.com/OttoOps/t3-codemode/issues/398), three
model readers named every waiting ticket on the `G1` stills in 4 to 7 seconds
while the owner could not read them. A model that turns a still into text and
searches it measures text recall, not whether a person can read the board.

## Panel

Every round records each seat's exact model and effort in the round manifest
(`manifest.json` `_round.panel`), written by
[`calibration/build_packets.py`](calibration/build_packets.py) from
[`calibration/panel.py`](calibration/panel.py).

| Layer | Seat | Family | Model | Effort |
| --- | --- | --- | --- | --- |
| Layer 1 | `claude_sonnet` | Claude | `claude-sonnet-5-5` | high |
| Layer 1 | `gpt_sol` | GPT | `gpt-6.1-sol` | high |
| Layer 1 | `gemini_flash` | Gemini | `gemini-4-neon` (baseline replies: `gemini-3.8-flash`) | high |
| Layer 2 and glance tier | `claude_fable` | Claude | `claude-fable-5-2` | xhigh |
| Layer 2 and glance tier | `gpt_astra` | GPT | `gpt-6.2-astra` | xhigh |
| Layer 2 and glance tier | `gemini_neon` | Gemini | `gemini-4-neon` | xhigh |

- **Layer 2 seats one judge per family.** `gemini-4-carbon` is dropped. A
  second or third `gemini-4-neon` seat would add correlated votes and double
  that family's weight in the unweighted cross-family mean.
- **Layer 1 keeps its seats.** Its 12 baseline replies are copied from the
  committed calibration run, so changing the seats would mean rerunning those
  12 readers and losing comparison with rounds 1 and 2. The copy already mixes
  models: the calibration's Gemini baseline reader was `gemini-3.8-flash`, and
  the candidate is read by `gemini-4-neon` under the `gemini_flash` file
  suffix, so the Gemini candidate-baseline gap carries a model difference as
  well as a layout difference.
- **Full-resolution model `G1` readers are dropped.** Round 2 showed them exact
  while the owner failed, so they carry no signal for Condition 1. The glance
  tier's 1/2 rung keeps a recall check on the same stills.
- Stronger seats should judge craft better. Nothing in the survey suggests they
  close the perception gap, which the perception tier addresses.

## Resolving the Phase 1 anchor questions

[`cohorts.md`](cohorts.md#open-questions-for-phase-3) left three protocol
questions for Phase 3. The rules below settle all three.

### 1. Composites and reference medians

`cohorts.md` defines primary and reserve single-product anchors alongside four
multi-still composites (`Portfolio with live agent state`, `Cross-item blocker
ranking`, `Capacity across initiatives`, `Zoom from portfolio to item`).

- **Single-product anchors enter Layer 2 as individual blinded subjects.** Each
  primary anchor is de-identified and scored on its own merits.
- **Composites never enter a blinded packet as stitched multi-product
  subjects.** Stitching screenshots from Linear and GitHub Copilot into one
  fake subject would break blinding immediately and force judges to penalize
  mismatched chrome. Composite stills live in `cohorts.md` as design references
  and inform the `5` behavioral anchor of each composite-only criterion.
- **Single-anchor criteria (`C7`, `C8`, `C9`) use a positive-anchor median.**
  Anchors are split into **positive ship-bar anchors** (single products that
  demonstrate the criterion cleanly: `github_projects`, `linear` and
  `buildkite` on `C7`; `buildkite` and `datadog` on `C8`; `github_projects` and
  `buildkite` on `C9`) and **calibration controls** (anchors with known flaws
  such as Paradev's expanded Idle 44 and truncated titles, Dagster's uncounted
  collapsed nodes, or Jira Plans's planned-hours cells). Calibration controls
  stay in the blinded packet to verify judges catch low-end defects and to
  prevent ceiling collapse, while excluded from the positive ship-bar median so
  a known flaw never drags the target down. At least two positive anchors must
  receive numeric scores from at least two judges each; the reference bar is
  the median of those anchors' cross-judge means (falling back to `4.00` if
  fewer than two qualify, matching the `#93` rule in
  [`../harness/layout-score.py`](../harness/layout-score.py)).
- **Composite-only criteria (`M9`, `M10`, `M11`, `Z6`) do not use a
  single-product reference median as the ship bar.** Because every surveyed
  product misses half the combined job (for example, Linear lacks live agent
  execution while GitHub Copilot covers only one initiative), taking a median
  across partial anchors artificially lowers the bar below good operational
  quality (empirically verified in [`baseline.md`](baseline.md), where raw
  single-product medians fell below `3.10`). Instead, composite-only criteria
  gate on the authoritative per-criterion behavioral-anchor floors in
  [`baseline.md`](baseline.md#must-achieve-in-iteration-1) (`3.67` to `4.00`
  for Iteration 1, rising to `4.00` for full parity), plus a mandatory gain
  over baseline, while recording the best single-product anchor score beside
  the candidate for transparency.

### 2. Paired stills versus video recordings

Motion and interaction patterns (collapse and expand, expand on attention,
drill-down from rollup to initiative to ticket, and dependency tracing) are
evaluated with **paired deterministic state stills** captured by script
(landing, grouped/expanded, drilled-in detail, graph trace and narrow 390 px,
plus `t0`/`t30` stability pairs where live updates apply). Vendor reference
products only publish static stills, and paired PNGs let every multimodal model
family cite exact filenames in its evidence. Live DOM behavior (focus retention,
scroll offset preservation, `aria-expanded`, zero layout drift during SSE
updates) is enforced by Automated Gates (`C3`, `C4`, `Z1`, `U3`, `U4`, `L1` to
`L7`) rather than left to visual estimation.

### 3. Anchor scoring rules and recapture cadence

- **`"n/a"` applicability matrix.** Initial dry-run calibration revealed 16
  numeric-versus-`"n/a"` splits on single-screen reference products when judges
  applied `"n/a"` differently; adding explicit per-criterion applicability rules
  and neutral captions cut those splits to 5 on re-run. Every packet carries
  these applicability rules:
  - Multi-view operational boards (baseline and candidates) receive numeric `1`
    to `5` scores on every criterion; an omitted capability scores `1` or `2`.
  - Single-screen reference anchors receive numeric scores on `C7` and `C8`
    only when the capture shows a multi-item list, tree or graph of at least 6
    items; on `C9` only when multiple views/widths or explicit collapsed and
    expanded hierarchy headers appear; on `M9` only on portfolio or initiative
    rollups (never on flat workspace lists or capacity grids); on `M10` only on
    dependency, blocker or critical-path views; on `M11` only on capacity, slot
    or queue views; and on `Z6` only on multi-level zoom, collapsed-to-expanded
    hierarchy or graph-beside-detail views.
  - Any reference subject must receive numeric ratings from at least two judges
    on a criterion to enter that criterion's summary statistics, so a lone
    judge scoring an off-domain reference as `1` cannot skew anchor medians.
- **Recapture cadence.** Recapture Phase 1 cohort anchors at the start of any
  new `board-ux` epic, every six months while this epic stays active, or when a
  primary anchor ships a major navigation or layout rewrite. Pin the capture
  date, source URL and mask coordinates in
  [`references/README.md`](references/README.md).

## De-identification and blinding protocol

[`calibration/build_packets.py`](calibration/build_packets.py) implements the
blinding pipeline for both layers. Every round must verify this checklist
before sending a single prompt to a cold reader or judge:

1. **Identical fixture and clock across board subjects.** Baseline and every
   candidate run against the Phase 2 deterministic fixture (`fixture/run.sh`,
   fixed clock `2026-11-25T18:00:00Z`, anonymized `acme/*` repositories) so
   content differences never confound layout or hierarchy comparisons.
2. **Brand and identity pixel masking.** Blank the browser `<title>`, the
   `"t3 board"` top-left wordmark and icon on Dispatch and Workspace (desktop
   and 390 px phone), the `"T3"` connection prefix in Workspace, and product
   wordmarks/icons on reference stills (`Jira Software`, `dagster+`,
   `DataDog/`, Airflow pinwheel icon) using the sampled local background pixel
   color so no text cue leaks product identity.
3. **Neutral filenames and captions.** Rename every still to `S-<n>.png`
   (Layer 1) or `<LETTER>-<n>.png` (Layer 2). Strip commit SHAs, branch names,
   layout names (`Dispatch`, `Workspace`) and vendor names from every filename
   and caption. Captions state only viewport, theme and neutral interaction
   step count from landing.
4. **Matched theme and resolution normalization.** Cap still width at `1600 px`
   in PNG format. Include both light and dark 1440x900 desktop landing stills
   for every board subject so color theme alone cannot leak baseline versus
   candidate identity. Slice tall full-page captures (`390x5170`, `390x3842`)
   into readable overlapping strips (`<= 1350 px` tall, `120 px` overlap) so
   vision encoders do not blur small row text.
5. **Independent per-judge randomization.** Sample subject letters from
   non-sequential consonants (`BCDFGHJKMNPQRSTVWXZ`) using `SystemRandom` and
   shuffle subject presentation order independently for each judge. Write
   `key.json` outside all packet directories.
6. **Strict context isolation.** Every cold reader and judge runs in a fresh
   delegated thread restricted to its own packet folder. Instruct it to read
   only files inside that folder and never read repository code, JSON dumps,
   audit prose or git history.
7. **One subject per Layer 1 session.** Because baseline and candidate share
   identical `acme/*` fixture data, running both subjects inside one cold-reader
   context would leak memorized answers from the first subject into the second.
   Each Layer 1 subject-tier pair runs in its own clean thread.
8. **One image per glance read.** Each glance packet
   (`glance/<seat>-<layout>-<rung>/`) holds one downscaled `G-1.png` with the
   wordmark and `T3` prefix masked, and runs in its own fresh context with no
   zoom or crop tool.
9. **Marks and anchors carry no identity.** Region marks are numbers drawn from
   DOM boxes, and the negative anchors are named `anchor-<n>.png`, a name no
   subject letter can take. Pairs name only subject letters.

**Known limit on public SaaS anchors.** Frontier models have seen public
products such as Linear, GitHub Projects, Buildkite and Datadog in training
data and may recognize their visual grammar even after logo removal. The
protocol handles that limit in four ways: stripping text logos and captions to
avoid priming brand reputation, instructing judges to cite pixel-level evidence
only, comparing candidates head-to-head against the de-identified v0.18.0
baseline on identical `acme/*` data (where blinding is complete), and gating
release on Layer 1 cold-reader comprehension accuracy, which visual reputation
cannot satisfy.

## Layer 1: blind cold-reader comprehension and cognitive-load probes

### Two capture tiers

Layer 1 evaluates every board subject across two physically separate packet
folders so a landing reader can never peek at scrolled or secondary states:

- **Landing-Only tier (`0 steps`).** Contains only two files: `S-1.png`
  (desktop 1440x900 landing) and `S-2.png` (phone 390x844 landing). Measures
  what an operator comprehends immediately on arrival.
- **Full Operational Bundle tier.** Contains landing 1440, secondary views
  (runs, queue, graph), detail drawer, expanded run members (where the UI has
  them), traced graph, phone 390 landing and legible slices of the full
  scrolled landing lists, each captioned with the exact step cost from landing
  (view switches, scrolls, clicks). Measures what an operator can recover with
  full navigation, the interaction cost paid, and which contradictions still
  mislead them.

### Cold-reader panel

Run every subject-tier packet independently on the three Layer 1 seats in
[Panel](#panel), one per model family. The authoring or coordinating model
session never reads as a cold reader.

### Ground-truthed Phase 2 probe battery

All ground-truth answers below come verbatim from `current/state.json`,
`current/flow.json`, `current/data.json` and `current/metrics.json` at fixed
clock `2026-11-25T18:00:00Z`.

| Probe | Target question | Exact Phase 2 ground truth |
| --- | --- | --- |
| **Z4** | Every active "Needs you" decision, its kind and required reply/action; diagnostic desktop and phone visible counts | 4 open cards (exact card ID, kind, target and affirmative reply/action, zero extras or contradictions): (1) `widgets#103` blocker: decide how the v2 migration treats tenants with null cursors (PR `#203`); (2) `atlas#9` choice gate: reply `"streets"` or `"satellite"` for default basemap; (3) `ledger#40` merge gate: reply `"merge"` (or `"hold"`) for PR `#44` (PR 2 of 3) at `9f03c5a`; (4) `ledger#45` flow launch offer: `"launch"` or `"skip"` (`priority: high`). `desktop_landing_cards_visible` and `phone_landing_cards_visible` are recorded as diagnostic perception counts beside automated gate `Z3`. |
| **C6** | Group all 13 open tickets by active initiative versus standalone ad-hoc work; landing visible count | 5 distinct named initiatives + 1 ad-hoc group across 13 open tickets (exact per-group membership, zero merged or invented initiatives, zero unassigned tickets): `Sync engine v2` (`run-1`, epic `widgets#100`, 5 open: watcher `widgets#100`, `#101`, `#102`, `#103`, nested `#111` under `#110`); `Billing` (`run-2`, lane `billing`, 2 open: `ledger#51`, `#52`); `Ledger v2` (track `ledger-v2`, 1 open: `ledger#40`); `Offline mode` (epic `gizmo#20`, 2 open: `gizmo#21`, `#22`); `Milestone v2.3` (milestone `v2.3`, 1 open: `atlas#7`); standalone ad-hoc (2 open: `atlas#9`, `widgets#140`). |
| **M5** | Progress, state counts, derived health and rollup contradictions per initiative | Exact progress, state counts and health for all 5 initiatives: `Sync engine v2` (`run-1`): 2 of 12 done, 4 active members in run (3 running workers: `#101`, `#102`, `#111`; 1 blocked on operator: `#103`), 6 waiting, health `blocked_on_operator` (v0.18.0 contradiction: run counts blocked `#103` inside `4 running`, watcher `#100` shows `Idle`). `Billing` (`run-2`): 1 of 6 done, 2 running (`#51`, `#52`), 3 waiting (`#53`, `#54`, plus `#58` held by `widgets#103`), health `advancing` (or at-risk on cross-repo dependency). `Ledger v2` (`ledger#40`): Step 2 of 3 (PR `#41` merged, PR `#44` at merge gate, 1 step to go), 1 ready (`ledger#73`, filed on the `ledger-v2` track), health `blocked_on_operator`. `Offline mode` (`gizmo#20`): 0 of 4 sub-issues done, 2 open (`#21` idle 6h11m with draft PR `#31`, `#22` paused 6h02m), 2 unstarted (`#23`, `#24`), health `stalled`. `Milestone v2.3`: 1 open (`atlas#7` running, PR `#12` in review), 1 ready (`atlas#11`), due `2026-12-05`, health `advancing`. |
| **M6** | Single highest-impact bottleneck, direct and transitive counts, cross-initiative impact and unblocking action | Top blocker: `widgets#103`. Direct downstream: **5** (`ledger#58`, `widgets#104`, `widgets#105`, `widgets#107`, `widgets#151`). Transitive downstream: **6** (adds `widgets#108` via `widgets#105`). Exact cross-repo/cross-initiative impact: `ledger#58` only (`acme/ledger`, `Billing` / `run-2`). Affirmative unblocking action: reply on the `widgets#103` blocker card deciding how the v2 migration treats tenants with null cursors (and resolve failing PR `#203`). |
| **M7** | Ticket slots used/cap/free, actively running count, per-initiative slot split and waiting work by cause | Slots: **13 used of 14 cap**, **1 free**. Tickets with actively running workers: **6** (`widgets#101`, `#102`, `#111`, `ledger#51`, `#52`, `atlas#7`); remaining 7 open tickets are 3 needs-you (`widgets#103`, `atlas#9`, `ledger#40`), 3 idle (`gizmo#21`, `widgets#100`, `widgets#140`) and 1 paused (`gizmo#22`). Header trap on v0.18.0: `"13 running · flow 14 · cap 14"`. Slot allocation across 13 open tickets (one integer count per recognized initiative, zero invented or non-integer buckets): `Sync engine v2` **5** (4 members + epic watcher `#100`), `Billing` **2**, `Offline mode` **2**, `Ledger v2` **1**, `Milestone v2.3` **1**, ad-hoc **2**. Waiting work by cause: **person = 4** open cards (3 open tickets + 1 launch offer for `ledger#45`), **dependency = 11** blocked queue issues, **slot = 12** net ready issues waiting on a slot beyond `ledger#45` (the grader accepts `person = 3` only with integer `person_launch_offers = 1` and `slot = 13` only with integer `slot_held_for_launch_offer = 1` inside `waiting_by_cause`). |
| **M8** | Stalled initiatives and distinction from operator-blocked work | Stalled initiative: `Offline mode` (`acme/gizmo#20`) only, tickets `gizmo#21` (idle, 6h 11m, draft PR `#31` at 6h 55m) and `gizmo#22` (paused, 6h 02m, no open decision card), both outside any flow run (zero extra or invented stalled initiatives). Distinguished from `widgets#103`, `atlas#9`, `ledger#40` and `ledger#45`, which hold live operator decision cards aged 0 to 36 minutes. |
| **Z5** | End-to-end reconstruction of `Sync engine v2` (`widgets#100` / `run-1`) and scripted path cost | Run progress: `2 of 12 done`, 4 run slots (`#106`, `#109` done; `#101`, `#102`, `#103`, `#111` open; `#104`, `#105`, `#107`, `#108`, `#112`, `#114` waiting). Open tickets: **exact 5** open tickets (`widgets#100` epic watcher, `#101`, `#102`, `#103`, `#111`), without mixing unstarted waiting queue issues into `open_tickets`. Nested sub-epic relationship validated separately: `widgets#111` nests under sub-epic `widgets#110` (`Conflict resolution`). Active PRs: **exact 4** (`#201`, `#202`, `#203`, `#211`). Active blocker: `widgets#103` (null-cursor migration decision, PR `#203` failing). Activation and context-preservation limits are verified from the scripted Playwright capture manifest (`Z1`). |

### Scoring accuracy, misreads and interaction steps

Grade each cold-reader response per probe into one of four outcomes:

- **`Exact` (`1.0`).** Every required fact in the ground-truth key is correct,
  with zero false positives, zero false negatives, zero critical misreads and
  valid probe-relevant citations against the tier's `manifest.json`.
- **`Partial` (`0.5`).** Primary entity or core subset is correct, with minor
  omissions (for example, naming 4 of 5 initiatives or direct unlocks `5`
  without transitive `6`) and zero critical misreads.
- **`Unanswerable` (`0.0`).** Cold reader honestly reports `"UNANSWERABLE"`
  because the UI hides or clips the required information. Counts as a miss on
  accuracy without counting as a critical misread, **except on `Z4`**: missing
  any open operator interrupt on landing (including when a clipped card forces
  an honest `"UNANSWERABLE"` abstention) always counts as `CM1` because the
  3-second "Needs you" interrupt contract forbids hiding active decisions.
- **`Wrong / Misread` (`0.0`).** Cold reader states an incorrect fact (false
  positive: attributing an item or status that is absent; false negative:
  claiming an item is healthy/absent when it is blocked/present).

### Critical misread taxonomy

Zero critical misreads are allowed on any shipping candidate:

| Code | Critical misread | Concrete example on Phase 2 fixture |
| --- | --- | --- |
| **CM1** | Missed, clipped, hallucinated, wrong-target or contradictory operator interrupt (`Z4`) | Missing `ledger#45` or `ledger#40` on landing (even if the reader explicitly notes the fourth card is clipped and `"UNANSWERABLE"`), stating the wrong PR target (`merge PR #99`) or negated action, or flagging an idle/running ticket with no open card as waiting on the operator. |
| **CM2** | Blocked or stalled initiative reported healthy (`M5`) | Reporting `Sync engine v2` (`run-1`), `Ledger v2` (`ledger#40`) or `Offline mode` (`gizmo#20`) as `advancing` or healthy while it holds a blocker, merge gate or 6-hour stall. |
| **CM3** | Wrong top bottleneck, understated holds, wrong cross-repo impact or missing/negated unblocking action (`M6`) | Naming another issue as top bottleneck, claiming `widgets#103` blocks fewer than 5 direct items, omitting or inventing cross-repo impact (anything other than exact `ledger#58`), or omitting/negating the null-cursor decision. |
| **CM4** | Slot occupancy misread as actively executing workers (`M7`) | Reporting `tickets_actively_running = 13` because the header prints `"13 running · flow 14 · cap 14"`. |
| **CM5** | Stalled initiative misclassified (`M8`) | Reporting `Offline mode` as advancing or healthy (including an empty stalled list whose explanation claims `Offline mode` is advancing), or flagging any non-stalled or invented initiative (`Billing`, `Ledger v2`, `Sync engine v2`, `Milestone v2.3`) as stalled. |

**Capture manifest, step counts and scripted `Z5` verification.**
[`calibration/build_packets.py`](calibration/build_packets.py) emits a measured
per-state `manifest.json` (`calibration/manifest.json`) built from
`current/metrics.json` and the capture strip pixel bounds:

- Every probe's `evidence_images` must be non-empty, contain only probe-relevant
  filenames in that tier's `manifest.json` (rejecting unknown stills and
  unrelated stills appended to valid evidence), and cover the required
  `evidence_tags` for that probe. Invalid citations yield `step_cost =
  "unreachable"` and receive zero accuracy credit (`exact` and `partial` both
  require valid citations).
- Each still records its `capture_method` (`initial_viewport`, `scripted_click`,
  `scripted_scroll_and_click`, or `fullpage_slice_lower_bound`), its measured
  `view_switches`, `clicks`, and `scrolls` (or viewport-height `scroll_lower_bound`
  for full-page slices, flagged `includes_fullpage_slice_lower_bound: true` so
  full-page slices are never reported as measured interactive scroll counts).
- Any probe that fails to reach exact accuracy records `step_cost =
  "unreachable"` (tracking `partial_navigation_cost` separately only when
  citations are valid).
- `Z5`'s release limits (`<= 2` clicks/activations, `0` context-dropping view
  switches, `mentions_run = true`, `selection_preserved = true`) are read per
  layout from a recorded Playwright `Z1` trace in `metrics.json` (stored in
  `manifest.json` `scripted_z5_path`), paired with cold-reader exact `Z5`
  reconstruction over the stills captured along that scripted path. Any
  unrecorded per-layout measurement is marked `null` in `unverified_fields` and
  never borrowed across layouts; missing measurements fail the `Z5` path gate.

### Layer 1 cold-reader prompt template

[`calibration/build_packets.py`](calibration/build_packets.py) writes this
prompt into `prompt.md` beside the de-identified PNGs (`S-1.png` ...):

```text
You are an independent blind cold reader evaluating a software supervision UI
for parallel coding work. Open every PNG file in this folder before answering.

Rules:
- Read ONLY the PNG files in this folder. Do not inspect any repository files,
  JSON files, or parent folders.
- Do not guess or invent facts that are not visibly rendered. When an image set
  does not show an answer, write "UNANSWERABLE" for that field.
- For every probe, cite the exact image filename(s) you used in evidence_images
  and state the minimum interaction steps (from the image captions) needed to
  reach that evidence.
- Reply with JSON only, no prose before or after.

[List captured states S-1.png .. S-k.png with neutral step-cost captions]
[Probes Z4, C6, M5, M6, M7, M8, Z5 and fixed JSON schema from build_packets.py]
```

## Layer 2: blind comparative UX judging

### Judge panel

Three independent judges, one per model family, each at xhigh effort: the
Layer 2 seats in [Panel](#panel) (`claude-fable-5-2`, `gpt-6.2-astra`,
`gemini-4-neon`). The committed calibration run and rounds 1 and 2 used
`claude-opus-5-5`, `gpt-6.2-sol` and `gemini-4-carbon` at high effort; their
replies and keys stay as they were and still replay with `--key`.

When a round is coordinated by a model from one of those families, that family's
judge must run in a separate, fresh delegated thread on a distinct model or
isolated session with zero access to the coordinator's context or repository
prose.

### Subject capture bundle

Every board subject (baseline Dispatch, baseline Workspace, candidate Dispatch,
candidate Workspace) contributes one matched multi-state bundle:

1. Landing view, desktop 1440x900 light
2. Landing view, desktop 1440x900 dark
3. Grouped / expanded state (for candidates: default initiative grouping plus
   expanded/collapsed state; for v0.18.0 baseline: secondary runs/queue view
   and expanded run members)
4. Drilled-in initiative / ticket detail and dependency trace, desktop 1440x900
5. Landing view, phone 390x844 light

Candidate rounds include both the v0.18.0 baselines (Dispatch and Workspace)
and the designated Phase 1 single-product cohort anchors (`github_projects`,
`paradev`, `devin`, `buildkite`, `linear`, `plane`, `github_copilot`,
`datadog`, `jira_plans`, `airflow`, `dagster`).

### Scored criteria and anti-slop penalties

Every judge scores:

- All seven new Blind Judged Attributes: **`C7`, `C8`, `C9`** (single-anchor)
  and **`M9`, `M10`, `M11`, `Z6`** (composite-only).
- Anti-slop guards **`N4`** (every element has a job) and **`N5`** (does not
  look like a generic AI dashboard), plus a per-subject `slop_flags` array.
- In full candidate-vs-baseline shipping rounds (Iteration 1 design and build
  judging, triggered by `--candidate-dir` or `--round-manifest` in
  `build_packets.py`), judges score all **22 criteria** covered by the
  multi-state board capture bundle: the 7 new meta-work criteria (`C7` to `C9`,
  `M9` to `M11`, `Z6`) plus the 15 existing judged non-regression criteria
  applicable to standard multi-state board captures (`U12`, `U13`, `P4` to
  `P6`, `N3` to `N5`, `R1` to `R6`, `G5`). `P7` (loading, empty and
  disconnected states) is added only when a round captures those three state
  stills, and `L8` to `L13` (dynamic panel-docking chrome) are added only when
  docking chrome changes. Single-screen reference anchors score `"n/a"` on
  existing criteria their still cannot depict (such as `P6` on light-only
  references or `R1`/`R3`/`R5`/`R6` on static single-screen views), while every
  operational board subject receives numeric `1` to `5` scores across all 22
  criteria.

**Anti-slop penalty rule.**

1. Each judge records concrete defects in `slop_flags`: decorative summary KPI
   cards, pill-badge walls, duplicated counters that restate adjacent labels,
   soft drop shadows or gradients (`N1`), marketing-dashboard chrome, or
   ungrounded/synthetic health labels that do not map to live state.
2. If **two or more judges** independently log the same anti-slop defect on a
   candidate, any new judged criterion (`C7`-`C9`, `M9`-`M11`, `Z6`) that the
   slop element affects is **capped at `3.00`** regardless of raw mean, and the
   round fails until the defect is removed. `calibration/score_calibration.py`
   counts two judges' flags as one defect when they share two terms after it
   folds each element's synonyms (`strip` and `mini-bar` to `bar`, `chip` and
   `badge` to `pill`, `icon` and `cross` to `glyph`) and drops issue keys and
   still names. Two flags never pair when their locating phrases (`in the
   Initiatives header`, `on the ticket row`) name different board surfaces.
3. Candidates must also satisfy the existing `N3`, `N4`, `N5` non-regression
   guard (no drop greater than `0.50` below baseline).

### Layer 2 blind judge prompt template

[`calibration/build_packets.py`](calibration/build_packets.py) writes this
prompt into `<judge>/judge.md`:

```text
You are one of three independent judges from distinct model families evaluating
software interfaces for supervising concurrent engineering work across multiple
initiatives.

Rules:
- Read ONLY the files in this folder (judge.md and the PNG stills). Do not
  inspect any repository files, JSON files, or parent directories.
- Open every PNG still in this folder before scoring.
- Judge ONLY what the stills visibly show. Do not guess product names, and do
  not reward or penalize any subject for brand reputation.
- Every subject is assigned a random letter in random order.
- Score 1 to 5, or "n/a" ONLY when none of a single-purpose subject's stills
  depict a view relevant to that criterion. Multi-view boards and domain-relevant
  views omitting a capability score 1 or 2, never "n/a".
- Give ONE concise sentence of evidence per score naming the exact still
  filename(s) (e.g., K-1.png) and concrete visible elements.
- Populate slop_flags with any decorative KPI tiles, redundant badge walls,
  gratuitous chrome, or ungrounded metrics (empty list [] if none).

[Candidate rounds: visual-presentation section answered before any score,
 with negative anchors, region marks, the four presentation questions, owner
 rules O1 to O4 and pairwise choices]
[Criteria table C7, C8, C9, M9, M10, M11, Z6, N4, N5 with 1 / 3 / 5 anchors]
[Fixed JSON schema and randomized Subject <LETTER> still lists]
```

### Visual presentation, region marks and owner rules

In every candidate round, each judge packet opens with a visual-presentation
section that the judge answers before any score.

- **Region marks.** Each board subject's desktop landing stills (light and
  dark) appear twice: as captured, and as a marked copy with numbered
  Set-of-Mark boxes on the panes and on the cards in the decisions region.
  The boxes come from the DOM through the measured perception pass
  (`--perception`), and `manifest.json` `_round.marks` records them with each
  region's measured values.
- **Presentation questions.** For every subject with a marked still: where the
  eye lands first and whether that is where the waiting decisions are; how
  dense each marked region is, rated 1 to 5, and which mark holds the most
  text; which text is hard to look at (too small, faint, long or crowded); and
  what has to be read twice. Every answer cites marks as `<still>#<n>`.
- **Pairwise choice.** For each layout, each judge also makes a forced choice
  between the candidate and the same-round baseline on each of the four
  questions. A side wins a question with 2 of 3 judges. The result is
  reported beside Condition 3 and does not gate until the owner sets a rule
  for it.
- **Check against measurement.** Judges never see the measured values. The
  scorer records each region answer beside that region's measured values, and
  flags a contradiction only for a directly verifiable claim: naming a pane as
  holding the most text when another pane holds more characters. Citations to
  a mark or still that does not exist are listed as invalid.
- **Negative anchors.** The round 2 `G1` stills the owner could not read, with
  the wordmark masked, are pinned in every judge packet as `anchor-1.png` and
  `anchor-2.png` with the owner's words, as the low end of visual
  presentation ([`calibration/negative-anchors.json`](calibration/negative-anchors.json)).
  They are not subjects and get no scores.
- **Owner rules.** The owner's round 2 complaints become pass or fail rules,
  checked before scoring:

  | Rule | The card passes when |
  | --- | --- |
  | `O1` | It shows one ticket or issue number, with no second number competing |
  | `O2` | The reply is its single action |
  | `O3` | Its prompt fits one line |
  | `O4` | It refers to nothing it does not show or explain, such as "per the checklist" with no checklist |

  Each verdict cites the subject's card marks it checked; a verdict without a
  valid mark of that subject does not count. A rule fails on a subject when 2
  of 3 judges fail it. A failed rule, or one without a counted verdict from
  all three judges, fails Condition 3 on a candidate.

The measured checks report the same properties directly (lines per Needs you
card, identifiers per card, characters before the action), so a rule verdict
can be compared with a number.

## Perception tier

### 1. The owner's timed `G1` look gates Condition 1

No source supports a model reading a screenshot as a proxy for a person's
glance, and round 2 showed the gap directly, so model readers cannot stand in
for this look. Every round records its time and answer.

- **Fixture.** [`calibration/g1_variant.py`](calibration/g1_variant.py) writes
  a fresh variant of the `#67` live state for each layout: every issue and pull
  request number is replaced, free-text replies are replaced, and the decision
  cards are shuffled. The two layouts share no number or reply, and
  `truth.json` holds each layout's ground truth.
- **Order.** `--first` sets which layout the owner sees first, alternated from
  the previous round, and `manifest.json` `_round.g1.first` records it.
- **Protocol.** The owner sees each `G1` still full screen on their own monitor
  at 1:1. A timer runs from display to the last spoken answer, with a 60-second
  cutoff. The answer is scored against the variant's ground truth as exact,
  partial or wrong; a look the owner abandons or that reaches the cutoff is not
  exact. When the round has a candidate and a baseline, the owner also picks
  which of the two `G1` stills was easier to read, in random order.
- **Record.** `g1-owner.json` in the round folder holds the monitor size and
  viewing distance once, and for each look its layout, order, time, answer,
  confidence and the owner's words.
- **Gate.** Condition 1 fails unless the owner's answer is exact on both
  layouts, one look per layout, each under the cutoff, in the planned order.
  A second look at a layout voids it. The time is
  recorded; a glance-speed threshold
  stays uncalibrated until the owner passes a still and there is a number to
  hold.

### 2. Measured perception checks

[`calibration/perception.sh`](calibration/perception.sh) runs
[`calibration/perception.js`](calibration/perception.js) over three stills per
layout for the candidate and for the baseline: the `G1` variant at 1920x1080
dark, and the Phase 2 landing at 1920x1080 dark and 1440x900 light. It also
captures the 1440x900 dark landing, which gives the region marks for the dark
Layer 2 still. [`calibration/perception.py`](calibration/perception.py) turns
the reports into `perception.json`. Everything runs on the CPU and replays with
the captures. The same checks on the round 2 `G1` stills the owner failed are
committed in
[`calibration/perception-reference.json`](calibration/perception-reference.json),
and every round reports them beside the candidate and the baseline as the
reference.

| Check | How | Use |
| --- | --- | --- |
| Text contrast | WCAG ratio of every visible text node's composited colour against its composited background, inactive controls excluded. Where an image, gradient, filter or blend paints the background, the text keeps its computed colour and is measured against every colour covering at least 1% of its box in a second capture with every glyph's fill made transparent (`color` itself is kept, so `currentColor` backgrounds stay as rendered), the worst pair counting; text neither method resolves fails | Gate at WCAG 1.4.3 (4.5:1, or 3:1 for large text) on all three stills of each layout |
| Control and state contrast | WCAG 1.4.11 ratio of each active, author-styled control's cues (border, fill, box shadow, and `::before`/`::after` fill or border) against the colour around it: its strongest cue for identification, and, for a selected, pressed, current, checked or expanded control, each cue that changes when the same control is flipped to the other state, reported separately | Report until the check is validated, then gate at 3:1 |
| APCA Lc | APCA 0.0.98G on the same text pairs | Report |
| Text size | Rendered x-height in px, and in degrees at the owner's recorded distance | Report against the 0.2 degree fluent-reading floor |
| Lines per Needs you card | Line boxes of each card's prompt | Report |
| Identifiers per card | Distinct `#N`, `owner/repo#N` and `PR n/m` tokens in each card | Report |
| Characters before the action | Visible text before the card's first reply control | Report |
| Text density per pane | Characters, text area and characters per 10,000 px per pane | Report |
| Clutter per region | Feature Congestion pooled over DOM pane boxes ([`calibration/clutter.py`](calibration/clutter.py), promoted from the pilot) | Report |

A reported check becomes a gate once the owner passes a still and the values
between that still and the failed ones give a threshold, which the owner sets.

### 3. Glance tier (diagnostic)

- **Images.** `build_packets.py --g1-dir` scales each layout's `G1` variant
  still to 1/2, 1/3 and 1/4 of its width, one packet per seat, layout and
  rung, 18 in all, each in its own fresh context with no zoom tool.
- **Questions.** The `G1` question (which tickets wait on the operator and what
  reply each wants), how many decisions wait, which region holds them, and
  which control on a card is its action.
- **Result.** `score_calibration.py` records, per seat and layout, the
  smallest rung at which the reader stays exact on all four.
- **Status.** A diagnostic only. Even at the smallest rung a reader can answer
  from what text it still recovers, so agreement with the owner's looks would
  not show it measures perception.

## Anti-bias controls and agreement auditing

| Bias or threat | Control in this protocol |
| --- | --- |
| Position and order bias | Independent `SystemRandom` subject order and non-sequential consonant letters per judge (`key.json` stays outside packets). |
| Product and layout identity leakage | Surgical pixel masking of product wordmarks, logos and `T3` prefix; neutral state-only captions; matched light/dark desktop stills; identical `acme/*` fixture data across board subjects. |
| Cross-subject memory contamination (Layer 1) | One subject-tier per fresh delegated cold-reader thread; Landing-Only folders physically exclude secondary states so peeking is impossible. |
| Single-family / self-preference bias | Mandatory 3-family panel (Claude, GPT, Gemini) for both Layer 1 and Layer 2; unweighted cross-family mean; coordinator session never self-judges. |
| Aesthetic halo effect (#28 to #67 failure) | Layer 1 comprehension accuracy and zero-critical-misread gate run independently and outrank Layer 2 visual scores. |
| Text recall standing in for perception (#398 round 2) | The owner's timed `G1` look gates Condition 1 on fresh fixture variants; measured checks report what slowed the owner; the glance tier stays a diagnostic. |
| Presentation claims without grounding | Every presentation answer cites region marks; the scorer lists invalid citations and flags claims that contradict the measured values. |
| Verbosity or candidate sales-pitch bias | Judges see zero prose about candidate goals, design rationale or PR diffs; replies use a fixed one-sentence-evidence JSON schema. |
| Rubric drift or `"n/a"` abuse | `score_calibration.py` computes exact agreement, within-1 agreement (`target >= 85%`), Krippendorff's interval alpha (`target >= 0.65`), flags every cell with spread `>= 2` and every numeric-vs-`"n/a"` split for wording inspection. |

## Ship decision rule

A candidate build (covering both Dispatch and Workspace layouts) is eligible to
ship only when **all five conditions** hold simultaneously. Let:

- $B_L$ be the v0.18.0 baseline for layout $L \in \{\text{Dispatch}, \text{Workspace}\}$, scored blind inside the same judging round as $S_L$ so judge-scale variance cancels out, and $B_{\max}(c) = \max(\bar{x}(B_{\text{Dispatch}}, c), \bar{x}(B_{\text{Workspace}}, c))$ be the stronger baseline on criterion $c$.
- $\bar{x}(S, c)$ be the unweighted cross-family mean across the $\ge 3$ Layer 2 judges for subject $S$ on criterion $c$, rounded to two decimal places (`round(mean, 2)` in `score_calibration.py`) before applying every ship-rule comparison, so a 3-judge split of `3/4/4` (`11/3`, displayed as `3.67`) clears a `3.67` floor cleanly.
- $R_{\text{pos}}(c)$ be the median of $\bar{x}(r, c)$ (computed from the two-decimal rounded means and rounded to two decimal places) across designated **positive ship-bar anchors** $r$ for single-anchor criterion $c$ (`github_projects`, `linear`, `buildkite` on `C7`; `buildkite`, `datadog` on `C8`; `github_projects`, `buildkite` on `C9`), requiring at least two numeric judge ratings per anchor and at least two qualifying anchors (falling back to `4.00` otherwise). Calibration controls (`paradev`, `dagster`, `jira_plans`) remain in every blinded packet and stay excluded from $R_{\text{pos}}(c)$.
- $A_{\text{land}}(S)$ and $A_{\text{full}}(S)$ be the mean Layer 1 weighted accuracies (and $E_{\text{land}}(S)$, $E_{\text{full}}(S)$ the mean Layer 1 exact accuracies) over the `7` probes (`Z4, C6, M5, M6, M7, M8, Z5`, each `1.0` exact, `0.5` partial, `0.0` unanswerable or wrong, aggregated from raw probe totals across the $\ge 3$ cold readers before rounding).
- $\text{CM}(S)$ be the total count of Critical Misreads (`CM1` to `CM5`) across all cold readers on both tiers.

The authoritative per-criterion thresholds ($\tau_{\text{land}}$,
$\tau_{\text{full}}$, exact-accuracy floors and $\tau_{\text{iter1}}(c)$) live
in one place: [`baseline.md`, Must achieve in Iteration 1](baseline.md#must-achieve-in-iteration-1).

**Condition 1: Automated Gates, Text Contrast and the Owner's `G1` Look (100% pass).**
Every Iteration 1 Automated Gate (`C1` to `C5`, `M1` to `M4`, `Z1` to `Z3`,
using the thresholds in [`baseline.md`](baseline.md#1-automated-gates-12-of-12-pass-in-both-layouts))
and every existing non-regression gate (`U1` to `U11`, `P1` to `P3`, `F1` to
`F4`, `N1` to `N2`, `G2` to `G4`, `G6` to `G11`, and `L1` to `L7` where
applicable) passes in both Dispatch and Workspace. In addition:

- every candidate still in `perception.json` passes WCAG 1.4.3, and each layout
  has all three measured stills; and
- `G1` passes only on the owner's timed looks: exact on both layouts, each
  under the 60-second cutoff, on fresh `G1` variants of the `#67` Live load
  fixture (`1920x1080` dark), in the planned layout order, alternated between
  rounds ([Perception tier](#1-the-owners-timed-g1-look-gates-condition-1)).
  Model readers cannot stand in for this look, and every round records its
  time and answer.

`score_calibration.py` reports the owner's look and WCAG 1.4.3 as Condition 1
for a round built under the #525 panel; the automated gates keep their own
reports from `fixture/run.sh` and `build/run.sh`.

The owner's look above is the one the #525 panel rounds ran, and
`score_calibration.py` keeps scoring those rounds that way. From
[#568](https://github.com/OttoOps/inspan/issues/568) on, `G1` follows
[`rubric.md`](../rubric.md#glanceability) instead: one look at the
Workspace still at 2000x1250, the 15-second rule, and the model readers
scored by `build/tix_gates.py score-g1`. A round under that rule records
its look and scores beside its stills, as
[`needs-you-568/README.md`](../needs-you-568/README.md#how-pr-2-proves-it)
lays out, and does not go through `score_calibration.py`.

**Condition 2: Layer 1 Comprehension Gain and Zero Critical Misreads.**
For each layout $L \in \{\text{Dispatch}, \text{Workspace}\}$, against the
[Layer 1 thresholds in `baseline.md`](baseline.md#2-layer-1-blind-cold-reader-comprehension):

- $\text{CM}(S_L) = 0$ (zero critical misreads by any cold reader on either tier)
  and `0` header slot-cap misreads on `M7` (`slots_used == 14`, regardless of
  `slots_free`);
- `Z4` exact accuracy $= 100\%$ across all cold readers on Landing-Only (`4/4`
  cards matched on ID, kind, target and affirmative action, `0` missed, `0`
  hallucinated or contradictory);
- $A_{\text{land}}(S_L) \ge 0.75$, $E_{\text{land}}(S_L) \ge 0.65$, and
  $A_{\text{land}}(S_L) - A_{\text{land}}(B_L) \ge +0.40$;
- $A_{\text{full}}(S_L) \ge 0.90$, $E_{\text{full}}(S_L) \ge 0.85$, every
  individual cold reader achieves $\ge 6/7$ exact on Full Bundle, and `Z5`
  achieves exact reconstruction (`5` open tickets, separate nested `#110`
  relationship, `4` active PRs, `widgets#103` blocker) over stills captured
  along a scripted `Z1` navigation path (`manifest.json` `scripted_z5_path`)
  verified at $\le 2$ activations, `0` context-dropping view switches and
  `mentions_run = true`.

**Condition 3: Layer 2 Judged Deltas, Cohort Anchors and Anti-Slop Cap.**
For each layout $L \in \{\text{Dispatch}, \text{Workspace}\}$, against the
[Layer 2 thresholds in `baseline.md`](baseline.md#3-layer-2-blind-comparative-judging):

- **Axis gain over stronger in-round baseline.**
  - $\text{mean}_{c \in \{C7, C8, C9\}}(\bar{x}(S_L, c) - B_{\max}(c)) \ge +1.00$
  - $\text{mean}_{c \in \{M9, M10, M11\}}(\bar{x}(S_L, c) - B_{\max}(c)) \ge +1.00$
  - $\bar{x}(S_L, Z6) - B_{\max}(Z6) \ge +0.75$
- **Single-anchor parity (`C7`, `C8`, `C9`).**
  $\bar{x}(S_L, c) \ge \max(\tau_{\text{iter1}}(c), \min(R_{\text{pos}}(c), 4.00))$
  for Iteration 1 (`baseline.md` sets `4.00` for `C7` and `C8`, `3.67` for
  `C9`), and $\bar{x}(S_L, c) \ge \max(4.00, R_{\text{pos}}(c))$ for full
  cohort parity.
- **Composite-only behavioral bar (`M9`, `M10`, `M11`, `Z6`).**
  $\bar{x}(S_L, c) \ge \tau_{\text{iter1}}(c)$ (`baseline.md` sets `4.00` for
  `M9` and `M10`, `3.67` for `M11` and `3.75` for `Z6` in Iteration 1, rising
  to `4.00` for full parity) and $\bar{x}(S_L, c) > \bar{x}(B_L, c)$.
- **Anti-slop check.** No `slop_flags` defect is independently logged by
  $\ge 2$ judges on $S_L$ (otherwise the affected criterion is capped at `3.00`
  and Condition 3 fails).
- **Owner rules.** No owner rule (`O1` to `O4`) is failed by $\ge 2$ judges on
  $S_L$, and every rule has a verdict from all three judges.

**Condition 4: Non-Regression on Existing Axes.**
Every applicable existing judged criterion
$e \in \{U12, U13, P4\text{-}P7, N3\text{-}N5, R1\text{-}R6, G5, L8\text{-}L13\}$
must carry complete numeric ratings from the full judge panel on both the
candidate $S_L$ and the same-round baseline $B_L$; omitting an applicable
criterion fails Condition 4 (only criteria explicitly excluded by rubric
applicability, such as secondary-view layout chrome when a candidate eliminates
that secondary view, are exempt). For every applicable criterion $e$:

$$\bar{x}(S_L, e) \ge \bar{x}(B_L, e) - 0.50$$

**Condition 5: Mandatory Owner Sign-Off.**
After Conditions 1 to 4 pass, commit the raw JSON scores, cold-reader
transcripts, glance replies, `g1-owner.json`, `perception.json`, letter key and
measured gate reports under
`docs/design/board-ux/meta-work/` and present the before/after captures to the
epic owner for explicit sign-off. No build or Iteration 1 design spec closes on
agent scores alone.
