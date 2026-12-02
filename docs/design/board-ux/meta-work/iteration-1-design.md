# Iteration 1 Design Specification: Board Meta-Work Organization and Visibility

Phase 4 of epic [#380](https://github.com/OttoOps/t3-codemode/issues/380),
sub-issue [#384](https://github.com/OttoOps/t3-codemode/issues/384).

This document specifies Iteration 1 of the board redesign: how active work is
organized to reduce cognitive load (Problem 1), how meta-level portfolio
progress, bottlenecks, capacity and stalled work appear without losing the
3-second `Needs you` interrupt (Problem 2), how semantic zoom links landing
rollups to item detail and `Queue & Graph`, how keyboard, accessibility and
390 px phone layouts work, and the exact additive `/api/state` and `/api/flow`
contracts (including degradation when flow is off, GitHub data is stale, or
Jira/GitLab trackers are present).

Companion artifacts:

- [`PRODUCT.md`](../../../../PRODUCT.md): updated board glance contract
- [`cohorts.md`](cohorts.md): Phase 1 reference cohort steal/avoid synthesis
- [`current-state-audit.md`](current-state-audit.md): Phase 2 baseline audit
  and gap classification (`Presentation`, `Derivable`, `Backend`)
- [`judging-strategy.md`](judging-strategy.md) and [`baseline.md`](baseline.md):
  Phase 3 rubric, blind protocol and Iteration 1 ship thresholds
- [`mockups/`](mockups/README.md): self-contained strict-CSP interactive
  mockups (`board.html`), 46 WebP captures (`1440x900`, `1280x800`, `390x844`,
  dark and light plus interactive probes), automated gate audit (`gates.json`)
  and blind evaluation results (`evaluation/`)

---

## 1. Design goals and non-negotiable constraints

Iteration 1 targets every Presentation and Derivable gap plus link-record stall
visibility identified in [`current-state-audit.md`](current-state-audit.md#presentation-gap-and-backend-data-gap),
while keeping larger backend work (per-initiative model-pool attribution,
closed-issue completion outside epics/runs, multi-week timeline forecasting and
pre-sync `NewIssue` metadata) explicitly deferred per
[`baseline.md`](baseline.md#explicitly-deferred-to-later-iterations).

1. **Preserve the 3-second `Needs you` interrupt.** Every open decision card
   (`widgets#103`, `atlas#9`, `ledger#40`, `ledger#45` in the Phase 2 fixture)
   stays pinned at the top of landing at `1440x900`, `1280x800` and `390x844`
   (`Z3`, `Z4`), ranked by urgency and transitive downstream hold count, with
   in-place replies and a `<= 1` click `Needs you` return control while inside
   any detail overlay.
2. **Deliver 10-second meta-level and structural comprehension on landing.**
   Without switching views or scrolling at `1440x900`, an operator reads which
   initiatives are active, how each splits by state (`done`, `running`,
   `blocked`, `waiting`), which initiative is silently stalled without an open
   card, which single blocker holds the most downstream work (including
   cross-repo edges), how all `13/14` occupied slots allocate across
   initiatives versus `6` actively running workers, and why queued work waits
   (`person`, `dependency`, `slot`).
3. **Eliminate flat interleaving across both Dispatch and Workspace.** Active
   tickets and PRs group by initiative by default, contain ADR-0021 epic
   watchers and nested sub-epics visibly, support non-subtractive group-by
   switching (`Initiative | State | Repo`), collapse healthy work without
   hiding counts, and maintain strict structural parity between Dispatch and
   Workspace.
4. **Preserve strict CSP and zero runtime dependencies.** The production board
   stays a single self-contained HTML document served under `src/web.rs`'s
   strict CSP (`default-src 'none'; script-src 'unsafe-inline'; style-src
   'unsafe-inline'; connect-src 'self'; img-src 'self' data:; manifest-src
   'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'`).
5. **Anti-slop discipline (`N1`-`N5`, `G4`, `G6`, `G11`).** Zero gradients or
   box-shadows on panels/cards, WCAG 2.1 AA contrast (`>= 4.5:1`), restrained
   semantic color roles (amber exclusively for open operator interrupts; red
   exclusively for failed/blocked items and critical bottleneck holds; violet
   for paused/stalled; emerald for ready/merged/advancing; neutral for
   running/idle), triple encoding (shape + word + color), equal-weight action
   options on decision cards, and zero duplicated prose or redundant status
   pills.

---

## 2. Problem 1: Individual-item organization

### 2.1 Initiative membership derivation (canonical precedence)

Every open ticket and active PR maps to exactly one primary group in
`Initiative` mode using a deterministic precedence chain shared between server
and client:

1. **Active flow run (`epic_run` or `lane_run`)**: Any open ticket whose issue
   belongs to a flow run's `target.epic`, `members[]` or `nested[]` (for
   example `run-1` maps to `Sync engine v2`, `run-2` maps to `Billing`).
2. **Parent epic without a flow run (`epic`)**: Walk `parent` pointers to the
   root epic (`resolve_epic`); tickets sharing a root epic without a run form
   an epic initiative (for example `gizmo#21` and `gizmo#22` map to `Offline
   mode` under `gizmo#20`).
3. **Explicit track label (`track`)**: Tickets whose flow node carries
   `trackBy: "label"` (for example `ledger#40` maps to `Ledger v2`).
4. **Milestone (`milestone`)**: Tickets whose flow node carries
   `trackBy: "milestone"` (for example `atlas#7` maps to `Milestone v2.3`, due
   `2026-12-05`).
5. **Standalone (`ad_hoc`)**: Open tickets with no run, parent epic, track or
   milestone (for example `atlas#9` and `widgets#140`). Always sorted last and
   styled on a receded background (`--surface-receded`) so planned initiatives
   stand apart from ad-hoc work.

### 2.2 Issues in progress (`#p-tix`): grouping, containment, collapse and sort

- **Group-by control (`C3`, non-subtractive):** Segmented control in the pane
  header switches `Initiative` (default) | `State` | `Repo` across all open
  tickets without hiding rows. The existing `#fbar` facet filters remain
  orthogonal when an operator deliberately wants to narrow by repository or
  status.
- **Group ordering (attention-first, deterministic):**
  1. Groups with an open blocker card, ranked by highest transitive downstream
     hold count (`Sync engine v2`).
  2. Groups with an open non-blocker decision card (`Ledger v2`).
  3. Silently stalled initiatives (`Offline mode`).
  4. Healthy `Advancing` initiatives, ordered by occupied slots descending then
     nearest due date (`Billing`, `Milestone v2.3`).
  5. `Standalone (ad-hoc)` always last.
- **Default collapse rules (`C4`, `C8`):**
  - Open by default: groups with an open blocker or decision card (`Sync engine
    v2`, `Ledger v2`, plus `Standalone` because `atlas#9` holds a choice gate).
  - Collapsed by default: healthy `Advancing` groups (`Billing`, `Milestone
    v2.3`) and silent idle/paused groups with no open card (`Offline mode`), so
    zero idle or paused ticket rows sit expanded on landing while `Offline
    mode` stays visible in the landing `Initiatives` table (`Stalled 6h`).
    Every collapsed group header keeps its `aria-expanded="false"` state, total
    ticket count, live state tally, progress ratio and inline monospace member
    keys (for example `Offline mode · epic gizmo#20 · no run (gizmo#21 Idle 6h,
    gizmo#22 Paused 6h) · 2 tickets · Stalled 6h · 0/4 done` and `Billing ·
    run-2 · lane billing (ledger#51, ledger#52) · 2 tickets · 2 running · 1/6
    done`).
  - Within an expanded group, quiet `Idle` standalone tickets with no open card
    (for example `widgets#140`, idle 5m) fold into a compact single-line
    disclosure bar (`▸ 1 idle · widgets#140: ... · PR #240 CI pending · 5m`)
    that expands inline on click.
  - An `Expand all` / `Fold healthy` toggle in the `#p-tix` header lets an
    operator expand every group and quiet row in one click.
- **ADR-0021 epic watcher containment (`C2`):**
  - Under [ADR-0021](../../../adr/0021-epic-tickets-watch-their-run.md), an
    epic watcher ticket (`gate: "epic_run"`, e.g. `widgets#100`) sits as the
    **lead row** of its initiative group with a subtle left accent and
    `epic watcher · run-1` chip, replacing the v0.18.0 placement at flat row 11
    as `Idle`.
  - Its displayed status **inherits child urgency** (`Blocked on you` when any
    sub-issue holds a blocker card, followed in priority order by `Needs you`,
    `Running`, `Paused`, and `Idle`), never reading `Idle` while sub-issues
    actively run or block.
  - Direct sub-issue tickets (`widgets#103`, `widgets#101`, `widgets#102`)
    render indented beneath the watcher with a vertical tree rail and visible
    `of widgets#100` parent chip (removing the `display: none` rule at
    `src/board.html:870`).
  - Nested sub-epics (e.g. `widgets#110` *Conflict resolution* under
    `widgets#100`) render as a compact structural sub-header row (`└─ Sub-epic
    widgets#110 Conflict resolution (of widgets#100)`) with open children
    (`widgets#111`) indented beneath and labeled `of widgets#110 → #100`.
- **In-group sort order:**
  1. `blocked` (ranked by transitive downstream holds descending)
  2. `need` (open choice/merge/launch gate)
  3. `run` (running worker; sub-sorted by PR readiness/activity)
  4. `pause`
  5. `idle`
- **No duplicated Needs-you prose (`C8`, `N4`):** Ticket rows with an open card
  never repeat the card's question sentence inline. Instead they show a compact
  interactive jump button (`Blocked · a2`, `Needs you · a4`) that scrolls and
  focuses the corresponding card in `#p-dec`.
- **Restrained bottleneck emphasis (`G4`):** The red `Holds 5/6` impact badge
  appears only on blocked/failing items (`widgets#103`), never on healthy
  running or idle rows.

### 2.3 PRs in progress (`#p-prs`)

- **Default grouping:** Grouped by the same initiative buckets as `Issues in
  progress`, which removes the `8 of 9` initiative switches measured on v0.18.0
  (`C1`).
- **Repo-qualified parent subtitles (`C2`, `C9`):** Every PR row renders its
  parent ticket with repo prefix (`widgets#103`, `ledger#40 · Step 2/3`,
  `ledger#51`, `atlas#7`, `gizmo#21`), never bare `#103` across multi-repo
  boards.
- **Consistent verdicts:** A PR waiting on a merge gate (`ledger#40` PR `#44`)
  displays `Merge gate` consistently across `#p-dec`, `#p-tix` and `#p-prs`.
- **Collapse and filter:** Header segmented control switches `Active 10 |
  Merged 1 | All 11`. Attention/active groups (`Sync engine v2`, `Ledger v2`,
  `Billing`) open by default; single-PR quiet/draft groups (`Offline mode`,
  `Milestone v2.3`, `Standalone`) collapse by default with their PR number and
  parent key printed in the header (`PR #31 (gizmo#21)`). The collapsible
  `Recently merged` footer stays pinned at the bottom of `#p-prs` in **both**
  Dispatch and Workspace.

### 2.4 New issues (`#p-new`)

- **Group-by switch (`C3`):** Segmented control in `#p-new` header switches
  `Repository` (default) | `Filing thread` | `Newest` over all 16 items without
  dropping rows.
- **Scope boundary:** Because `NewIssue` (`src/store.rs:446-463`) stores URL,
  title, note and filing thread without `track`, `priority` or `parent`,
  grouping by repository and filing thread eliminates the 9/15 repo switches
  today; richer pre-sync grouping by track/priority/parent stays deferred to a
  later backend story per [`baseline.md`](baseline.md#explicitly-deferred-to-later-iterations).

### 2.5 Dispatch and Workspace structural parity (`C5`)

Workspace keeps its calmer aesthetic (persistent 192 px left sidebar, neutral
panel chrome, hidden inline PR pill on ticket rows; both layouts replace
v0.18.0 route-step dot glyphs with concise `Step 2/3` text and avoid duplicate
sidebar slot counters) **without removing structure**:

| Structural element | v0.18.0 Dispatch | v0.18.0 Workspace | Iteration 1 Dispatch | Iteration 1 Workspace |
| --- | --- | --- | --- | --- |
| `Needs you` 4 cards on landing | 2/4 in view | 4/4 in view | **4/4 in view** | **4/4 in view** |
| `Top bottleneck` callout | Absent | Absent | **Integrated on Card 1** | **Integrated on Card 1** |
| `Initiatives` rollup & slot bar | Absent | Absent | **5 active + Standalone footer** | **5 active + Standalone footer** |
| Ticket group headers & counts | State only (4) | Hidden (`0`) | **6 initiative groups** | **6 initiative groups** |
| Parent chips (`of widgets#100`) | Hidden (`0/6`) | Hidden (`0/6`) | **6/6 (`4` on landing + `2` in folded `Offline mode`)** | **6/6 (`4` on landing + `2` in folded `Offline mode`)** |
| Epic watcher & nested `#110` | Flat row 11 | Flat row 11 | **Contained lead + rail** | **Contained lead + rail** |
| `Recently merged` PR footer | Shown | Hidden | **Shown** | **Shown** |
| Context / Search bar location | Telemetry right | Top bar | Telemetry right only | Top bar only (no duplicate) |

---

## 3. Problem 2: Meta-level views and semantic zoom

### 3.1 Truthful telemetry and waiting-by-cause strip (`#tele`, `M3`)

The persistent strip below the top command bar separates occupied slots from
actively running workers and breaks queued demand down by cause:

```text
● Live  |  13/14 slots (1 free) · 6 running  |  Waiting: 4 person · 11 dep · 12 slot
```

- **Honest occupancy vs execution:** `13/14 slots (1 free)` counts open ticket
  slots (including watchers, blocked, paused and idle tickets); `6 running`
  counts only tickets with an actively running worker (`widgets#101`, `#102`,
  `#111`, `ledger#51`, `#52`, `atlas#7`). Never prints `"13 running"`.
- **Reconciled waiting causes:**
  - `4 person` = 3 open tickets holding cards (`widgets#103`, `atlas#9`,
    `ledger#40`) plus 1 ready issue offered the free slot (`ledger#45`, shown
    in `Needs you` and labeled `Offered free slot (a5)` in `Queue & Graph`).
  - `11 dep` = open flow nodes blocked by an unfinished dependency.
  - `12 slot` = `13` ready issues minus the `1` launch offer (`ledger#45`)
    already offered the free slot (explicitly reconciled in `Queue & Graph` as
    `Ready 13 · 1 offered, 12 wait for slot`).

### 3.2 Portfolio / Initiatives rollup (`#p-init`, `M1`, `M3`, `M4`)

Pinned directly between `Needs you` and the active lists (`#open`, `#prs`) on
landing (collapsible via `Collapse` / `Expand`, expanded by default):

- **Header slot ledger:** Stacked proportional bar across all `14` slots paired
  with `Slots 13/14 (1 free)` in the panel header; exact per-initiative counts
  live in the `Slots` column itself (avoiding redundant per-initiative text in
  the header) and sum strictly to `13/14` with zero unaccounted slots.
- **Table structure:** The 5 active initiatives render in `<tbody>`, separated
  from a recessed `<tfoot>` footer row for `Standalone` (`non-initiative · 2
  tickets`) so operators never confuse ad-hoc tickets with planned initiatives
  while still reconciling all `13/14` slots in one place.
- **Columns:**
  1. **Initiative**: Name + canonical scope metadata (`run-1 · epic
     widgets#100`, `track ledger-v2 · ledger#40`, `epic gizmo#20 · no run`,
     `run-2 · lane billing`, `milestone v2.3 · due 2026-12-05`; footer
     `Standalone · non-initiative · 2 tickets`).
  2. **Health**: Deterministic derived state mark (`✕ Blocked on you`,
     `◆ Needs you`, `‖ Stalled 6h`, `● Advancing`).
  3. **Progress & live state**: Multi-segment state bar (done emerald, running
     blue, blocked red, needs-you amber, idle/paused violet, waiting muted)
     paired with exact full-word counts (`2/12 done · 3 running · 1 blocked · 6
     waiting`; `Step 2/3 · 1 merged · 1 needs you · 1 remaining`; `0/4 done · 1
     idle · 1 paused · 2 waiting`; `1/6 done · 2 running · 3 waiting`; `0/2
     done · 1 running · 1 ready`; footer `2 open · 1 needs you · 1 idle (5m)`).
     Blocked members are **never** counted inside `running`.
  4. **Slots**: Exact occupied slot count per initiative, marking the epic
     watcher (`5 (4+w)` for `Sync engine v2` so operators immediately reconcile
     run-1's 4 active workers + 1 watcher = 5 total slots).
  5. **Attention / bottleneck**: Highest-signal operational fact (`widgets#103
     holds 5/6 (incl. ledger#58)`, `Silent 6h (gizmo#21/#22) · no card`,
     `ledger#58 held by widgets#103`, etc.).
  6. **Row drill-down (`›`)**: Clicking any row or its right-aligned `›`
     chevron button (`aria-label="Inspect <initiative>"`) opens the Level 1
     Initiative Focus drawer in place (`0` view switches) without repeating
     `"Inspect"` text on every row.

### 3.3 Deterministic derived stall / at-risk health (`M4`)

Health is computed strictly from live store and flow state (never manually
posted):

1. **`blocked_on_operator`** (red `✕`): Initiative has `>= 1` open `blocker`
   card.
2. **`needs_you`** (amber `◆`): No blocker card, `>= 1` open choice/merge/launch
   gate card.
3. **`stalled`** (violet `‖`): `0` open decision cards, `0` actively running
   workers, `>= 1` open ticket, and `min(now - lastProgressAt)` across its open
   tickets `>= STALL_THRESHOLD_MINS` (`120` minutes default; configurable via
   board setting). Displays the shortest silence duration across the
   initiative's open tickets (e.g. `Stalled 6h` for `Offline mode` where
   `gizmo#21` is idle 6h 11m and `gizmo#22` is paused 6h 02m) and explicitly
   notes `no card` so operators distinguish a silent stall from an active
   operator decision wait.
4. **`advancing`** (emerald `●`): `>= 1` actively running worker and `0` open
   decision cards (even if a downstream backlog item like `ledger#58` is held
   cross-repo, which appears in the Attention column).
5. **`idle`** (neutral `○`): `0` running, `0` open cards, silence `< 120m`
   (e.g. `widgets#140` idle 5m with PR `#240` CI pending).

### 3.4 Critical-path bottleneck display (`M2`)

- **Transitive walk and ranking:** Over all open nodes in `/api/flow`, compute
  direct downstream set `direct(u) = unlocks(u)` and transitive reachable set
  `trans(u)` via BFS/DFS (cycle-safe visited set), tagging edges where
  `repo(v) != repo(u)` or `initiative(v) != initiative(u)` as cross-scope.
  Rank open blockers by `(card_kind_priority, transitive_count DESC,
  direct_count DESC, age DESC)`.
- **Integrated Card 1 bottleneck sub-row:** The #1 bottleneck impact chain sits
  as a compact sub-row directly inside Card 1 (`widgets#103`) so `Needs you`
  avoids adding a duplicate standalone banner above the card list. It names the
  direct count and labels, cross-initiative impact, transitive total and
  indirect additions:
  `Top bottleneck: widgets#103 holds 5 direct (ledger#58 in Billing,
  widgets#104, widgets#105, widgets#107, widgets#151) · 6 total (adds
  widgets#108 via #105)` with an inline `Inspect` button that opens
  `widgets#103`'s detail drawer directly.
- **Card action discipline (`Z4`, `N4`):** Card 1 (`widgets#103`, blocker with
  no fixed option buttons) carries an explicit `Reply with decision` CTA; choice
  and gate cards (`atlas#9`, `ledger#40`, `ledger#45`) render their authentic
  fixture prompt text and equal-weight option buttons, plus a quiet `Reply`
  beside `Dismiss`. `Reply` is the only way to answer outside the offered
  options (typed or dictated), so it is never a duplicate of them. Both are one
  button: primary `Reply with decision` when a card has no options, quiet
  `Reply` when it does.

### 3.5 Four-level semantic zoom contract and `Queue & Graph` (`Z1`, `Z2`, `Z3`)

```mermaid
flowchart LR
  L0["Level 0: Landing Portfolio\nNeeds you + Initiatives + Grouped Lists\n(0 switches, 0 scrolls)"]
  L1["Level 1: Initiative Focus Drawer\nRun progress, blocker chain, contained\ntickets, active PRs, backlog (1 click)"]
  L2["Level 2: Item Detail Drawer\nTicket/PR/card + direct/transitive\ndownstream table (2 clicks, 0 switches)"]
  L3["Level 3: Queue & Graph\nCollapsed initiative nodes on arrival\n-> 1-click inline DAG + Critical Path"]

  L0 -- "1 click Inspect / row" --> L1
  L1 -- "1 click ticket / blocker" --> L2
  L0 -- "1 click ticket / card link" --> L2
  L2 -- "Breadcrumb click" --> L1
  L1 -- "Esc / Close (scroll restored)" --> L0
  L2 -- "Esc / Close (scroll restored)" --> L0
  L1 -- "Trace on Graph" --> L3
  L0 -- "Queue & Graph tab / nav" --> L3
  L3 -- "1 click node" --> L2
```

- **Zero context loss (`Z1`):** Opening Level 1 or Level 2 slides a 540 px
  right-hand drawer (`role="dialog" aria-modal="true"`) over the active view
  without changing `#app[data-view]` or resetting `#open` / `#prs` scroll
  positions. Pressing `Escape`, clicking the backdrop, or clicking `Close` or
  `Initiatives` in the 1-line breadcrumb (`Initiatives / Sync engine v2 (run-1)
  / widgets#103`) restores exact scroll offsets and returns keyboard focus to
  the invoking element.
- **Persistent interrupt reachability (`Z3b`):** Both the drawer top bar and
  the main command bar expose a `Needs you 4` jump button while zoomed in,
  closing the drawer and focusing the top card in `1` click.
- **Relationship to `Queue & Graph` (`Z2`):**
  - `Queue & Graph` flips the v0.18.0 stacking order to **graph-first** above
    `Flow queue` (`52%/48%` vertical split in grouped mode; `67%/31%` when an
    initiative group expands).
  - On arrival (`0` scrolls), `#p-graph` displays a 1-line critical holding
    edge banner above **6 collapsed initiative summary nodes** (3x2 grid on
    desktop) covering all 50 graph nodes and 38 edges. Each summary node shows
    name, derived health, scope + node count, progress, slot share, live
    running/waiting counts, and explicit aggregated cross-group holding edges
    (`→ Holds 1 cross-group edge to Billing (widgets#103 → ledger#58)`).
  - Clicking `Sync engine v2` (or `Expand Sync` / `Critical path: widgets#103`)
    compacts the 6 summary cards into a single top strip and opens an inline
    4-column expanded DAG (`Root & Epic Watcher`, `Top Bottleneck & Active`,
    `Direct Unlocks (5)`, and `Transitive (+1) & Nested Queue`) with off-path
    nodes dimmed and all 6 held nodes highlighted (red border on cross-repo
    `ledger#58`), all visible in view with zero scrolling.
  - Below the graph, `Flow queue` splits `Ready (13 · 1 offered, 12 wait for
    slot)` (omitting redundant `ready` pills on every row, marking `ledger#45`
    as `Offered free slot (a5)` and the other 12 as `Waits for slot`) beside
    `Blocked by dependency (11)` with `widgets#103` holds highlighted in red.

---

## 4. Keyboard navigation, accessibility and 390 px phone layout

### 4.1 Keyboard and screen-reader contract

- **Skip links:** Four visually hidden skip links at top of DOM (`Skip to Needs
  you`, `Initiatives`, `Issues in progress`, `PRs in progress`) become visible
  on `:focus`.
- **Landmarks and ARIA:**
  - `<header>`, `<nav aria-label="Board views">` (`role="tablist"`), Workspace
    `<nav aria-label="Board sections">` (`aria-current="page"`), `<main>`,
    drawer `<aside role="dialog" aria-modal="true" aria-labelledby="dr-title">`,
    and polite `<div aria-live="polite" aria-atomic="true">` announcing group-by
    switches, expand/collapse state changes and drawer transitions.
  - Group headers use native `<button aria-expanded="true|false">`; segmented
    controls use `role="group"` with `aria-pressed="true|false"`.
- **Shortcuts:** `/` focuses search; `j`/`k` move roving focus across items in
  the focused list; `Enter`/`Space` activates focused group toggle or opens
  item drawer; `Escape` steps back or closes drawer (restoring scroll and
  trigger focus); `g i` / `g s` / `g r` switch group-by (`Initiative`, `State`,
  `Repo`); `t` toggles light/dark theme; `1`-`4` switch primary views.
- **Visual accessibility:** Verified `>= 4.5:1` WCAG 2.1 AA minimum contrast on
  every visible text element (`5.19:1` light, `5.54:1` dark in the audited
  mockups), `2px solid` high-contrast `:focus-visible` outlines, unique SVG
  glyph + text label on every status mark (never color alone), and
  `prefers-reduced-motion: reduce` disabling chevron transitions.

### 4.2 390 px phone layout (`Z3c`)

At `<= 720 px` (`390x844` target):

1. **1-tap section bar (`#phone-bar`):** Fixed 44 px tall 5-tab bar sits
   directly below the top header (`All 4 | Initiatives 5 | Issues 13 | PRs 10 |
   Graph`), reaching `Issues in progress` in **1 tap** (replacing v0.18.0's
   1450 px scroll).
2. **Compact landing cards (`4/4` in view):** All four `Needs you` cards (with
   the integrated `Top bottleneck` sub-row on `widgets#103`) fit cleanly above
   the fold on `390x844` landing with `30px`-`36px` tappable action buttons and
   zero horizontal overflow (`sideways: false`).
3. **Stacked mobile rows:** `.trow` and `.prow` switch to clean 2-line flex
   columns (line 1: key + full unwrapped title; line 2: parent chip + PR/status
   + right-aligned age), `.ph` headers wrap cleanly onto 2 lines above group-by
   controls, and the `Initiatives` table drops `Slots`, `Attention` and chevron
   columns to keep `Initiative`, `Health` and `Progress` legible in 3 unclipped
   columns without sideways scroll.

---

## 5. Additive backend API contracts (`/api/state` and `/api/flow`)

All contract changes are **strictly additive** (using
`#[serde(skip_serializing_if = "Option::is_none")]` for optional fields). No
existing field on `/api/state` or `/api/flow` is renamed, retyped or removed,
so older board clients and CLI consumers stay unaffected.

### 5.1 Mapping to `current-state-audit.md` gap classes

| Audit gap class | Audit rows covered in Iteration 1 | Contract strategy |
| --- | --- | --- |
| **Presentation** (data already sent, hidden or secondary-only) | Parent chips (`parentIssue`), track/milestone, run membership, finished runs, direct `unlocks`, `Recently merged` in Workspace | Rendered directly in `src/board.html` on landing and in Workspace; no breaking schema change needed. |
| **Derivable** (inputs reach browser today; no server total/ranking) | Root epic walk (`#111` to `#110` to `#100`), transitive `unlocks` count and bottleneck ranking, epic/track/milestone open rollups, per-initiative slot split, waiting-by-cause split | Computed once per refresh on the server in `src/flow.rs` as additive fields (`FlowView.initiatives`, `FlowView.topBottleneck`, `FlowView.waitingByCause`, `GraphNode.transitiveUnlocksCount`) **with an identical client-side fallback** when talking to older `/api/flow` payloads or when flow is off. |
| **Backend** (missing from current JSON payloads) | (a) `RunProgress.blocked` logic fix (`src/flow_run.rs:517-547` counting blocked `#103` as running); (b) Link stall timestamps from `src/store.rs:91-133` (`busy_since`, `gate_since`, `nudges`, `escalated`, `last_progress_at`) emitted on `NodeView` in `src/board.rs:3460`; (c) Global `BoardState.capacity` split (`slotsUsed` vs `activeRunningWorkers`). | Small additive Rust changes in `src/board.rs`, `src/flow.rs`, `src/flow_run.rs` (Story 1 in the build DAG). |
| **Deferred Backend** (out of scope for Iteration 1 per `baseline.md`) | Per-initiative model-pool attribution (`src/pools.rs`), closed-issue done/total outside epics/runs, multi-week timeline velocity, `NewIssue` pre-sync `track`/`priority`/`parent` (`src/store.rs:446`). | Not added in Iteration 1; documented as follow-up Iteration 2+ extensions. |

### 5.2 Additive `/api/state` contract (`src/board.rs`)

Added to `NodeView` (`src/board.rs:3460`) from existing `Link` fields in
`src/store.rs:91-133`:

```ts
interface NodeViewAdditive {
  // Existing fields unchanged: ticket, label, issue, parentIssue, part,
  // status, paused, pausedAt, gate, upAt, progress, workers, ...
  isEpicWatcher?: boolean;      // true when link.gate == Some("epic_run") (ADR-0021)
  busySince?: string;           // ISO-8601 from link.busy_since
  gateSince?: string;           // ISO-8601 from link.gate_since
  lastProgressAt?: string;      // max(worker.upAt, link.last_up, card.at); drives stall age
  nudges?: number;              // from link.nudges
  escalated?: boolean;          // from link.escalated
  tracker?: "github" | "jira" | "gitlab"; // normalized from Tracker enum (src/board.rs:115)
}
```

Added to top-level `BoardState`:

```ts
interface BoardStateAdditive {
  // Existing fields unchanged: openTickets, maxTicketsTotal, cards, tree, newIssues, ...
  capacity?: {
    slotsUsed: number;                 // openTickets (e.g. 13)
    slotsCap: number;                  // maxTicketsTotal (e.g. 14)
    slotsFree: number;                 // max(0, slotsCap - slotsUsed) (e.g. 1)
    activeRunningWorkers: number;      // open tickets with >= 1 running worker (e.g. 6)
    waitingPersonOpenTickets: number;  // open non-flow cards (e.g. 3)
    waitingPersonLaunchOffers: number; // open flow launch offer cards (e.g. 1)
  };
  stallThresholdMins?: number;         // default 120; drives M4 client/server parity
}
```

### 5.3 Additive `/api/flow` contract (`src/flow.rs`, `src/flow_run.rs`)

1. **Fix `RunProgress` (`src/flow_run.rs:166, 517-547`):** Separate members
   whose open ticket currently holds an open blocker or gate card into a new
   additive `blocked: usize` field (keeping `running` strictly for actively
   running unblocked members; `done + running + blocked + ready + waiting ==
   total`).

```ts
interface RunProgressAdditive {
  done: number;
  running: number;  // actively executing unblocked members ONLY (widgets#103 excluded)
  blocked: number;  // NEW: open members holding an open blocker or gate card
  ready: number;
  waiting: number;
  total: number;
}
```

2. **Add transitive downstream & root-epic fields on `GraphNode` (`src/flow.rs`):**

```ts
interface GraphNodeAdditive {
  // Existing fields unchanged: id, repo, number, title, parent, subIssues,
  // moreSubIssues, unlocks, blockedBy, track, trackBy, milestone, ticket, ...
  rootEpic?: string;                 // resolved top-most epic id (e.g. "acme/widgets#100")
  initiativeId?: string;             // canonical group key matching FlowView.initiatives[].id
  directUnlocksCount?: number;       // unlocks.length
  transitiveUnlocksCount?: number;   // |reachable(unlocks)| via cycle-safe BFS
  transitiveUnlocks?: string[];      // sorted reachable issue ids
  crossScopeUnlocks?: string[];      // subset in another repo or initiativeId (e.g. ["acme/ledger#58"])
}
```

3. **Add top-level portfolio rollups, top bottleneck, waiting causes and
   freshness to `FlowView` (`src/flow.rs`):**

```ts
type InitiativeKind = "epic_run" | "lane_run" | "epic" | "track" | "milestone" | "ad_hoc";
type InitiativeHealth = "blocked_on_operator" | "needs_you" | "stalled" | "advancing" | "idle";

interface InitiativeRollup {
  id: string;                        // stable key (e.g. "run:run-1", "epic:acme/gizmo#20", "ad_hoc")
  name: string;                      // display title ("Sync engine v2", "Offline mode", ...)
  kind: InitiativeKind;
  repo: string;                      // primary repo or comma-joined repos for ad_hoc
  runId?: string;
  epicId?: string;
  dueOn?: string;                    // ISO date from milestone if present ("2026-12-05")
  progress: {
    done: number;
    total?: number;                  // omitted when backend cannot count closed items (non-epic tracks)
    running: number;
    blocked: number;
    needsYou: number;
    idle: number;
    paused: number;
    waiting: number;
    ready: number;
    moreSubIssues?: boolean;         // true when epic exceeds 100 sub-issue GraphQL page
  };
  slots: {
    used: number;                    // sum across all initiatives == BoardState.capacity.slotsUsed
    activeWorkers: number;           // sum == BoardState.capacity.activeRunningWorkers
    includesWatcher: boolean;        // true for ADR-0021 epic runs (displays "5 (4+w)")
  };
  health: {
    state: InitiativeHealth;
    stalledMins?: number;            // populated when state == "stalled"
    reason: string;                  // concise factual string ("Silent 6h · no open card")
  };
  nestedEpics?: Array<{
    id: string;
    title: string;
    parentId: string;
    openChildTickets: string[];
  }>;
  topBottleneckIssueId?: string;
  crossGroupEdgesOut?: Array<{ toInitiativeId: string; fromIssue: string; toIssue: string }>;
}

interface FlowViewAdditive {
  initiatives?: InitiativeRollup[];
  topBottleneck?: {
    issueId: string;
    cardId?: string;
    initiativeId: string;
    directCount: number;
    directIssues: string[];
    transitiveCount: number;
    transitiveIssues: string[];
    crossScopeIssues: Array<{ issueId: string; repo: string; initiativeId: string }>;
  };
  waitingByCause?: {
    personOpenTickets: number;
    personLaunchOffers: number;
    dependency: number;
    slot: number;                    // max(0, queue.length - personLaunchOffers)
  };
  syncedAt?: string;                 // ISO-8601 timestamp of last GitHub flow sync
  stale?: boolean;                   // true when syncedAt exceeds configured freshness TTL
}
```

### 5.4 Graceful degradation matrix

| Condition | What still works live (from `/api/state`) | What degrades cleanly | Visual signal |
| --- | --- | --- | --- |
| **Flow off** (`flow` disabled / `404` or empty) | `Needs you` cards, `Slots N/cap · M actively running`, `Issues in progress` and `PRs in progress` grouped by `parentIssue`, then `repo`/`project`, then `Standalone`, ADR-0021 watcher containment, `Initiatives` rollup with open-ticket counts and derived `Stalled` health (from `NodeView.lastProgressAt`). | `Waiting: dep / slot` omitted from `#tele`; `Top bottleneck` cross-issue chain hidden (cards still rank blockers first); `done/total` omitted outside `progress` steps (`Step 2/3`); `Queue & Graph` shows an informational "Flow queue is off" empty state. | None alarming; single neutral `Flow off` indicator in `Queue & Graph`. |
| **GitHub flow cache stale** (`flow.stale == true` or sync error) | All local `t3cm` execution state (`Needs you`, worker status, PR verdicts, `Slots used`, `Stalled` health) remains 100% live and actionable. | Dependency counts (`11 dep`), queue counts (`12 slot`), `done/total` epic progress and `Top bottleneck` chain serve last-known cached values. | Compact neutral freshness note (`GitHub sync 18m ago`) in `#p-init` and `#p-graph` headers; never blocks or dims live cards or buttons. |
| **Jira / GitLab trackers present** (`NodeView.tracker` is `"jira"` or `"gitlab"`) | Client merges GitHub `/api/flow` initiatives with `/api/state`-derived groups for non-GitHub tickets (keyed by `parentIssue` epic key such as `PROJ-10` or `project`/`repo`). Repo/project-qualified keys (`PROJ-123`, `group/proj#42`) render identically in grouped lists, PR subtitles and the `Initiatives` table, with full `Stalled` health and slot accounting. | Non-GitHub rows show live open state counts (`2 open · 1 run · 1 needs you`) without fabricating `done/total` or GitHub-only `unlocks` counts. `Queue & Graph` annotates non-GitHub groups as local-state only (`no GitHub dependency edges`). | Subtle `Jira` / `GitLab` scope tag in initiative `meta` column; zero broken links or `"undefined"` counts. |
| **Empty / zero-active board** | Header shows `0/14 slots (14 free) · 0 running`, `Needs you 0` collapses to a calm 1-line "All clear" bar, `Initiatives` collapses to a 1-line empty summary, and `Queue & Graph` remains reachable for launching ready work. | No empty boilerplate cards or decorative placeholder charts. | Calm single-line states preserving `N3` and `N4`. |

---

## 6. Pre-build blind evaluation results (`#383` protocol)

Both Iteration 1 layouts (Dispatch and Workspace) were evaluated under the
Phase 3 blind protocol ([`judging-strategy.md`](judging-strategy.md),
[`baseline.md`](baseline.md)) across all three required model families with
zero builder context shared with any delegate:

- **Layer 1 blind cold readers (12 candidate runs + 12 v0.18.0 baseline runs):**
  `claude-sonnet-5-5`, `gpt-6.1-sol`, `gemini-3.8-flash`
- **Layer 2 blind comparative judges (15 blinded subjects: 11 Phase 1 anchors +
  same-round v0.18.0 Dispatch & Workspace + Iteration 1 Dispatch & Workspace,
  each judge given an independent random letter key and subject ordering):**
  `claude-opus-5-5` (`effort: high`), `gpt-6.2-sol` (`reasoningEffort: high`),
  `gemini-4-carbon` (`thought_level: high`)

All committed artifacts, keys, manifests, raw delegate replies and replay
commands live under [`mockups/evaluation/`](mockups/evaluation/README.md)
(backed by [`mockups/evaluation/summary.json`](mockups/evaluation/summary.json)
and [`mockups/captures/gates.json`](mockups/captures/gates.json)).

### 6.1 Ship-condition summary (Conditions 1-4)

Both layouts clear **all four Iteration 1 ship conditions** from
[`baseline.md`](baseline.md#iteration-1-ship-criteria):

| Condition | Threshold (`baseline.md`) | `board_dispatch_iter1` | `board_workspace_iter1` | Verdict |
| --- | --- | --- | --- | --- |
| **Cond 1: Automated Gates** | `12/12` C/M/Z + `U1`, `N1`, `G11`, strict CSP | `12/12` PASS (`G11`: `5.19` L / `5.54` D) | `12/12` PASS (`G11`: `5.19` L / `5.54` D) | **PASS / PASS** |
| **Cond 2: Layer 1 Cold Readers** | `0` CMs, `Z4` 100%, `A_land >= 75%` (`+40pp`), `E_land >= 65%`, `A_full >= 90%`, `E_full >= 85%`, `Z5` trace pass | Land `97.6%` wtd (`+92.9pp`) / `95.2%` exact; Full `100.0%` / `100.0%`; `0` CMs; `Z5` PASS | Land `95.2%` wtd (`+78.6pp`) / `90.5%` exact; Full `100.0%` / `100.0%`; `0` CMs; `Z5` PASS | **PASS / PASS** |
| **Cond 3: Layer 2 C/M/Z + Slop** | All 7 floors, `C >= +1.0`, `M >= +1.0`, `Z >= +0.75`, `0` shared slop defects (`>= 2` judges) | `C +2.22`, `M +2.89`, `Z +2.67`; `7/7` floors; `0` shared slop | `C +2.11`, `M +2.89`, `Z +2.34`; `7/7` floors; `0` shared slop | **PASS / PASS** |
| **Cond 4: Non-Regression (15 U/P/N/R/G)** | `0` drops `> 0.33` vs same-round v0.18.0 baseline | `15/15` PASS (`0` drops; min delta `+0.67`) | `15/15` PASS (`0` drops; min delta `+0.34`) | **PASS / PASS** |

### 6.2 Layer 1 cold-reader accuracy (v0.18.0 baseline vs Iteration 1)

| Tier | Mean Exact | Mean Weighted | Critical Misreads | Scripted `Z5` Gate | Per-Model Exact / Weighted (`CM`) |
| --- | --- | --- | --- | --- | --- |
| `dispatch-landing` (v0.18.0) | `0.0%` | `4.8%` | `3` | FAIL | Sonnet `0/7` (`7.1%`, CM=1); Sol `0/7` (`0.0%`, CM=1); Flash `0/7` (`7.1%`, CM=1) |
| `workspace-landing` (v0.18.0) | `14.3%` | `16.7%` | `0` | FAIL | Sonnet `1/7` (`21.4%`); Sol `1/7` (`14.3%`); Flash `1/7` (`14.3%`) |
| `dispatch-full` (v0.18.0) | `42.9%` | `59.5%` | `0` | FAIL | Sonnet `3/7` (`57.1%`); Sol `3/7` (`64.3%`); Flash `3/7` (`57.1%`) |
| `workspace-full` (v0.18.0) | `33.3%` | `54.8%` | `0` | FAIL | Sonnet `3/7` (`64.3%`); Sol `1/7` (`42.9%`); Flash `3/7` (`57.1%`) |
| **`iter1-dispatch-landing`** | **`95.2%`** | **`97.6%`** | **`0`** | n/a (landing) | Sonnet `6/7` (`92.9%`); Sol `7/7` (`100.0%`); Flash `7/7` (`100.0%`) |
| **`iter1-workspace-landing`** | **`90.5%`** | **`95.2%`** | **`0`** | n/a (landing) | Sonnet `6/7` (`92.9%`); Sol `6/7` (`92.9%`); Flash `7/7` (`100.0%`) |
| **`iter1-dispatch-full`** | **`100.0%`** | **`100.0%`** | **`0`** | **PASS** (`0` sw / `0` scr / `2` clk) | Sonnet `7/7` (`100.0%`); Sol `7/7` (`100.0%`); Flash `7/7` (`100.0%`) |
| **`iter1-workspace-full`** | **`100.0%`** | **`100.0%`** | **`0`** | **PASS** (`0` sw / `0` scr / `2` clk) | Sonnet `7/7` (`100.0%`); Sol `7/7` (`100.0%`); Flash `7/7` (`100.0%`) |

All 12 candidate cold-reader runs returned `0` critical misreads (`Z4` 100%
exact at `0` steps on desktop and phone; `M5`, `M6`, `M8`, `Z5` 100% exact on
both landing and full packets). The only three non-exact cells across all 84
candidate task cells were `partial` (Sonnet listing the parenthetical sub-epic
qualifier `(via sub-epic widgets#110)` inline on `C6` landing, and Sol noting
that the landing-only telemetry strip does not state the 1-slot hold split
shown in `Queue & Graph`).

### 6.3 Layer 2 blind comparative judging (all 22 criteria)

Inter-judge reliability across all 15 blinded subjects:
- **7 new C/M/Z criteria:** Krippendorff's interval `alpha = 0.750`, within-1
  agreement `93.3%`
- **All 22 criteria:** Krippendorff's interval `alpha = 0.700`, within-1
  agreement `88.5%`

| Criterion | Type | Floor / Bar | v0.18.0 Dispatch | v0.18.0 Workspace | **Iter 1 Dispatch** | **Iter 1 Workspace** | Best Anchor | Alpha |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `C7` | New (C) | `>= 4.00` (`pos 4.00`) | `2.67` | `1.67` | **`4.33`** | **`4.00`** | Linear (`4.00`) | `0.656` |
| `C8` | New (C) | `>= 4.00` (`pos 3.67`) | `2.00` | `2.00` | **`4.67`** | **`4.67`** | Buildkite (`4.33`) | `0.704` |
| `C9` | New (C) | `>= 3.67` (`pos 3.33`) | `2.00` | `2.00` | **`4.33`** | **`4.33`** | ParaDev (`3.50`) | `0.556` |
| `M9` | New (M) | `>= 4.00` | `1.33` | `1.33` | **`5.00`** | **`5.00`** | Linear (`3.67`) | `0.916` |
| `M10` | New (M) | `>= 4.00` | `2.67` | `2.67` | **`5.00`** | **`5.00`** | Datadog (`3.33`) | `0.833` |
| `M11` | New (M) | `>= 3.67` | `2.33` | `2.33` | **`5.00`** | **`5.00`** | Buildkite (`3.67`) | `0.900` |
| `Z6` | New (Z) | `>= 3.75` | `2.00` | `2.33` | **`5.00`** | **`4.67`** | Airflow (`3.67`) | `0.620` |
| `U12` | Non-reg | no drop `> 0.33` | `2.33` | `4.00` | **`5.00`** (`+2.67`) | **`5.00`** (`+1.00`) | Copilot (`4.00`) | `0.860` |
| `U13` | Non-reg | no drop `> 0.33` | `3.67` | `4.00` | **`5.00`** (`+1.33`) | **`5.00`** (`+1.00`) | Plane (`4.33`) | `0.400` |
| `P4` | Non-reg | no drop `> 0.33` | `3.67` | `3.67` | **`5.00`** (`+1.33`) | **`5.00`** (`+1.33`) | Buildkite (`3.67`) | `0.599` |
| `P5` | Non-reg | no drop `> 0.33` | `2.67` | `3.33` | **`4.33`** (`+1.66`) | **`3.67`** (`+0.34`) | GH Projects (`4.67`) | `0.436` |
| `P6` | Non-reg | no drop `> 0.33` | `4.00` | `4.00` | **`5.00`** (`+1.00`) | **`5.00`** (`+1.00`) | GH Projects (`4.33`) | `0.705` |
| `N3` | Non-reg | no drop `> 0.33` | `2.67` | `3.33` | **`5.00`** (`+2.33`) | **`5.00`** (`+1.67`) | Linear (`5.00`) | `0.542` |
| `N4` | Non-reg | no drop `> 0.33` | `2.00` | `2.67` | **`4.33`** (`+2.33`) | **`4.00`** (`+1.33`) | Copilot (`4.00`) | `0.593` |
| `N5` | Non-reg | no drop `> 0.33` | `3.00` | `3.00` | **`5.00`** (`+2.00`) | **`5.00`** (`+2.00`) | Linear (`4.33`) | `0.247` |
| `R1` | Non-reg | no drop `> 0.33` | `2.67` | `2.67` | **`4.00`** (`+1.33`) | **`4.00`** (`+1.33`) | n/a | `0.725` |
| `R2` | Non-reg | no drop `> 0.33` | `4.00` | `4.33` | **`4.67`** (`+0.67`) | **`5.00`** (`+0.67`) | Copilot (`4.00`) | `0.887` |
| `R3` | Non-reg | no drop `> 0.33` | `4.00` | `4.33` | **`5.00`** (`+1.00`) | **`5.00`** (`+0.67`) | Airflow (`5.00`) | `0.031` |
| `R4` | Non-reg | no drop `> 0.33` | `2.00` | `2.00` | **`4.33`** (`+2.33`) | **`4.33`** (`+2.33`) | Copilot (`5.00`) | `0.674` |
| `R5` | Non-reg | no drop `> 0.33` | `1.67` | `2.67` | **`5.00`** (`+3.33`) | **`4.00`** (`+1.33`) | Dagster (`5.00`) | `0.830` |
| `R6` | Non-reg | no drop `> 0.33` | `3.67` | `4.00` | **`5.00`** (`+1.33`) | **`5.00`** (`+1.00`) | Airflow (`5.00`) | `0.919` |
| `G5` | Non-reg | no drop `> 0.33` | `3.67` | `4.00` | **`5.00`** (`+1.33`) | **`5.00`** (`+1.00`) | Airflow (`4.00`) | `0.288` |

### 6.4 Blind-iteration refinements and build-time polish notes

Running the blind protocol before implementation caught four concrete design
issues that were fixed in the mockups and specification prior to sign-off:

1. **Authentic `Needs you` card phrasing (`Z4`):** Summarizing `PR 2 of 3` as
   `PR 2/3` caused cold readers to misread `PR #2`, and inverting `atlas#9`'s
   option text hurt clarity. Using the exact fixture prompt copy plus an
   explicit `Reply with decision` CTA on Card 1 eliminated all `Z4` errors
   (`12/12` exact across both layouts).
2. **Removing duplicate controls (`N4`, `N5`, shared slop `3` down to `0`):**
   Removing Workspace's redundant sidebar capacity summary, integrating the
   `Top bottleneck` chain inside Card 1, dropping repeated per-initiative slot
   counts from the `#p-init` header, removing duplicate `Reply` links on option
   cards (reverted: see Section 3.4, `Reply` is not a duplicate), replacing repeated `"Inspect"` button text with `›`, and separating
   `Standalone` into `<tfoot>` lifted `N4` from `2.33` to `4.33` / `4.00` and
   `N5` to `5.00` / `5.00` with `0` shared slop defects.
3. **Collapsing `Offline mode` by default in `Issues in progress` (`C8`):**
   Leaving idle/paused `gizmo#21`/`gizmo#22` expanded pushed `atlas#9` and
   `widgets#140` against the `1440x900` fold and tripped `C8`'s no-expanded-idle
   rule (`3.67`). Folding `Offline mode` by default in `#p-tix` (with
   `(gizmo#21 Idle 6h, gizmo#22 Paused 6h)` in its header while keeping
   `Stalled 6h` prominent in the landing `Initiatives` table) lifted `C8` to
   `4.67` on both layouts and eliminated bottom clipping.
4. **Build-time polish notes (single-judge flags for Stories 2 and 3):** Although
   `0` defects were flagged by `>= 2` judges, individual judges noted three
   lightweight polish items worth considering during implementation: (a) pair
   the `#p-init` header slot bar with matching color dots beside initiative
   names and omit repeating `13/14` directly beneath `#tele`, (b) keep child
   `of widgets#100` chips low-contrast so they satisfy `C2`
   (`parentChipsShown`) without visually competing with ticket titles, and (c)
   evaluate hiding Dispatch's inline PR badge on ticket rows when `PRs in
   progress` is already visible beside it (matching Workspace).

### 6.5 Built-board ship verification (`#398`)

[#398](https://github.com/OttoOps/t3-codemode/issues/398) reran the same
protocol on the built `src/board.html` at `0db31df0`, with fresh packets, a
fresh letter key and the same three model families. The build does not ship
yet: both layouts score `OVERALL=FAIL` on Condition 2, and two slop defects
logged by two judges each fail Condition 3 when read by hand. The artifacts,
the panel and the replay commands are in
[`fixture/iter1/`](fixture/iter1/README.md).

| Condition | `board_dispatch_iter1` | `board_workspace_iter1` |
| --- | --- | --- |
| 1: Automated gates and `G1` | Incomplete: 12/12 C/M/Z, `U1`, `N1`, `G11`, CSP and `G1` 3/3 pass; owner's timed look and other non-regression gates not run | Incomplete: same |
| 2: Layer 1 | FAIL: landing `0.60` weighted / `0.57` exact, full `0.74` / `0.71`, `0` CMs | FAIL: landing `0.62` / `0.57`, full `0.76` / `0.71`, `0` CMs |
| 3: Layer 2 and slop | Scorer PASS (`C +2.00`, `M +2.78`, `Z +2.67`); FAIL on 2 shared slop defects read by hand | Scorer PASS (`C +1.89`, `M +2.78`, `Z +2.67`); FAIL on 1 shared slop defect read by hand |
| 4: Non-regression | PASS | PASS |

The mockup's `97.6%` landing accuracy did not survive the build. The six
landing readers missed C6, because the `Issues in progress` pane shows about
two and a half rows at 1440x900 and nothing on landing names Billing's open
tickets or `widgets#140`. The six full-tier readers missed it on a packet
with no scrolled-pane still, so C6 with that evidence is unmeasured. Every reader missed M5, because the Ledger v2 rollup prints
`1 ready` for an unstarted PR. Z4, M6, M7 and M8 stayed exact for all 12
readers, and the scripted `Z1` path reached an exact Z5 in 2 activations.
Landing Z5 scored 0, as it does for the baseline, because the landing packet
holds no detail still.
[#477](https://github.com/OttoOps/t3-codemode/issues/477),
[#478](https://github.com/OttoOps/t3-codemode/issues/478) and
[#479](https://github.com/OttoOps/t3-codemode/issues/479) under #380 carry the
fixes, and each asks for a fresh blind round on the fixed build.
[#522](https://github.com/OttoOps/t3-codemode/issues/522) later rescored this
round with the corrected M5 key. It still fails Conditions 2 and 3: Dispatch
landing `0.67` / `0.57`, full `0.83` / `0.76`, Workspace landing `0.74` /
`0.67`, full `0.88` / `0.81`, with M5 at 5 exact and 7 partial.

#### Round 2

The second round ran on `10f34c92`, with fresh captures, a fresh key and the
same panel. The build still does not ship. Rescored with the #522 scorer,
`score_calibration.py` passes Workspace on Conditions 2 to 4 and fails
Dispatch on Condition 3, and Condition 1 fails both. The artifacts are in
[`fixture/iter1/round-2/`](fixture/iter1/round-2/README.md).

| Condition | `board_dispatch_iter1` | `board_workspace_iter1` |
| --- | --- | --- |
| 1: Automated gates and `G1` | FAIL: every `run.sh` gate and strict CSP pass, `G1` model readers 3/3 exact; owner's timed look 18 s and unsure | FAIL: owner could not finish the look |
| 2: Layer 1 | PASS: landing `0.83` weighted / `0.81` exact, full `0.93` / `0.90`, 0 CMs | PASS: landing `0.81` / `0.76`, full `0.90` / `0.86`, 0 CMs |
| 2: Layer 1, scorer before #522 | FAIL: landing `0.64` / `0.62`, full `0.74` / `0.71`, 2 CMs | FAIL: landing `0.67` / `0.67`, full `0.76` / `0.76`, 1 CM |
| 3: Layer 2 and slop | FAIL: 1 shared slop defect (`C +1.89`, `M +2.67`, `Z +2.67`) | PASS (`C +1.33`, `M +2.67`, `Z +2.00`) |
| 4: Non-regression | PASS | PASS |

The fixes worked where they reached. With #477's Open tickets column, every
reader grouped all 13 tickets from the landing table, and 10 of 12 readers
reported #478's Ledger v2 counts as printed. Before #522 the scorer's M5 key
still expected the old Ledger v2 string, and three other checks rejected
answers that match the ground truth, so its Condition 2 numbers were lower
than what the readers got right. A hand read found those four checks, and
#522 fixed them; the rescored summary matches the hand read field for field. On
Dispatch, Claude and GPT both flagged the `widgets#100` epic watcher row, which
still shows the cross glyph beside the `Blocked on you` pill that #479 removed
from `widgets#103`.
[#521](https://github.com/OttoOps/t3-codemode/issues/521) fixes that row. The owner's `G1` look failed where the model readers
passed: he could not tell which ticket each `merge` card belongs to, and
called the screen "garbled text".
[#524](https://github.com/OttoOps/t3-codemode/issues/524) carries that gap.

---

## 7. Design trade-offs (owner sign-off approved)

The owner signed off on all six proposed trade-offs below via the
`design-signoff` gate before the Iteration 1 build stories were filed:

1. **Inline landing `Initiatives` rollup table vs secondary `Initiatives` tab:**
   - *Proposed (in mockups):* Keep the compact 6-row `Initiatives` table inline
     between `Needs you` and `Issues in progress` (collapsible with `Collapse`),
     so all 5 active initiatives, derived health and the reconciled `13/14`
     slot bar answer meta questions in `0` switches and `0` scrolls at
     `1440x900` while still fitting all 4 `Needs you` cards and all 6 ticket
     group headers above the fold.
   - *Alternative:* Move `Initiatives` to a secondary tab/view and keep only a
     1-line slot bar on landing. Frees ~175 px for more expanded ticket rows,
     but reverts landing meta-comprehension (`M1`, `M4`, `M5`) to 1 view switch.
2. **Default collapse of healthy (`Billing`, `Milestone v2.3`) and silent idle/paused (`Offline mode`) groups in `Issues in progress`:**
   - *Proposed:* Keep groups with an active operator card (`Sync engine v2`,
     `Ledger v2`, `Standalone`) expanded on landing, and collapse healthy
     `Advancing` (`Billing`, `Milestone v2.3`) and silent idle/paused (`Offline
     mode`) groups by default so zero idle or paused rows stay expanded on
     landing while keeping member keys and states (`gizmo#21 Idle 6h, gizmo#22
     Paused 6h`) in the collapsed header and highlighting `Offline mode` as
     `Stalled 6h` in the landing `Initiatives` table (`Expand all` toggle in
     pane header).
   - *Alternative:* Expand `Offline mode` (or all 6 groups) by default on
     desktop. Shows idle/paused or running tickets without clicking, but pushes
     lower groups below the `1440x900` fold and mixes silent idle rows into the
     immediate attention list.
3. **ADR-0021 epic watcher (`widgets#100`) as visible lead row vs absorbed into group header:**
   - *Proposed:* Keep `widgets#100` as the contained lead row inside `Sync
     engine v2` (tagged `epic watcher · run-1`, inheriting child urgency
     `Blocked on you`, and counted visibly in `5 (4+w)` slots) so operators can
     click/pause/inspect the watcher thread directly and slot math (`5` rows =
     `5` slots) stays visually exact.
   - *Alternative:* Absorb the watcher into the `Sync engine v2` group header
     and hide its ticket row. Saves 24 px, but makes the 5th occupied slot
     (`4` worker tickets + `1` hidden watcher) harder to inspect or pause.
4. **Derived stall threshold (`120` minutes default):**
   - *Proposed:* Flag an initiative as `Stalled <dur>` when it has `>= 1` open
     ticket, `0` open decision cards, `0` running workers, and all open tickets
     have been silent for `>= 120` minutes (2 hours), styled in violet (`‖`) to
     separate silent stalls from amber operator gates and red blockers.
   - *Alternative:* Shorter threshold (e.g. `60m`) catches stuck work sooner
     but risks false alarms during slow CI or intentional short pauses; longer
     threshold (`4h`) reduces noise further.
5. **Graph-first `Queue & Graph` layout with collapsed initiative summary nodes:**
   - *Proposed:* Place `#p-graph` above `#p-flow` (`52%/48%` grouped, `67%/31%`
     expanded) and open `#p-graph` with collapsed initiative summary nodes
     showing counts and aggregated cross-group holding edges, expanding inline
     on click. Clears `Z2` (`6/6` groups in view on arrival vs `0/50` nodes
     1294 px down in v0.18.0).
   - *Alternative:* Keep `Flow queue` on top and move the dependency graph to
     its own top-level view tab. Preserves queue-first scanning for operators
     who rarely open the graph, at the cost of an extra top-level view.
6. **Server-computed rollups (`src/flow.rs`) + client fallback vs client-only derivation:**
   - *Proposed:* Compute `FlowView.initiatives`, `topBottleneck`,
     `waitingByCause` and `RunProgress.blocked` in Rust (`src/flow.rs` /
     `src/flow_run.rs`) and emit link stall timestamps on `/api/state`
     (`src/board.rs`), while retaining client-side fallback derivation in
     `src/board.html` for flow-off, Jira/GitLab and older-server resilience.
   - *Alternative:* Keep all rollup/transitive math client-side in
     `src/board.html` and limit Rust edits strictly to `RunProgress.blocked`
     and `NodeView` stall timestamps. Smaller Rust diff, but duplicates
     canonical initiative/bottleneck logic if CLI/API consumers want it later.

---

## 8. Filed Iteration 1 build story DAG (under `#380`)

Following owner sign-off on Section 7, these four build stories were filed in
dependency order under epic [#380](https://github.com/OttoOps/t3-codemode/issues/380)
(`track: board-ux`) with native GitHub sub-issue and `blockedBy` links:

1. **[#395](https://github.com/OttoOps/t3-codemode/issues/395) (`priority: high`, blocked by `#384`):** `feat(board): expose rollup, stall, capacity and bottleneck fields in /api/state and /api/flow`
   - *Touches:* `src/board.rs`, `src/flow.rs`, `src/flow_run.rs`, `docs/src/board.md`
   - *Scope:* Fix `RunProgress.blocked` separation, emit link stall/activity
     timestamps and `capacity` on `/api/state`, emit additive `initiatives`,
     `topBottleneck`, `waitingByCause`, `rootEpic` and `transitiveUnlocks*` on
     `/api/flow`, with unit/fixture tests covering flow-off, stale cache and
     Jira/GitLab degradation.
2. **[#396](https://github.com/OttoOps/t3-codemode/issues/396) (`priority: high`, blocked by `#395`):** `feat(board): group active tickets, PRs and new issues with epic containment and Workspace parity`
   - *Touches:* `src/board.html`
   - *Scope:* Initiative grouping (default) plus non-subtractive `Initiative |
     State | Repo` switcher, ADR-0021 watcher lead row and nested sub-epic
     indentation, visible low-contrast parent chips (`6/6`), collapse/fold rules
     with counts, repo-qualified PR grouping plus `Recently merged` footer in
     both layouts, `New issues` grouping (`Repository | Filing thread | Newest`),
     390 px 1-tap phone section bar and stacked rows, and full keyboard/ARIA
     behavior (`C1`-`C5`, `Z3`).
3. **[#397](https://github.com/OttoOps/t3-codemode/issues/397) (`priority: high`, blocked by `#395` and `#396`):** `feat(board): add landing initiatives rollup, bottleneck callout, semantic zoom drawer and collapsed graph`
   - *Touches:* `src/board.html`
   - *Scope:* Truthful `#tele` slot/running/waiting strip, integrated Card 1
     `Top bottleneck` sub-row and impact-ranked `Needs you` cards, collapsible
     `Initiatives` portfolio table with derived `Stalled` health and reconciled
     slot bar, in-place slide-over Level 1 Initiative Focus and Level 2 Item
     Inspector drawer (`0` view switches, scroll preservation, persistent `Needs
     you` jump), and graph-first `Queue & Graph` with collapsed initiative
     summary nodes, 1-click inline DAG expand and critical-path highlighting
     (`M1`-`M4`, `Z1`-`Z2`).
4. **[#398](https://github.com/OttoOps/t3-codemode/issues/398) (`priority: medium`, blocked by `#397`):** `test(board): run blind #383 evaluation and G1 live-load check on Iteration 1 build`
   - *Touches:* `docs/design/board-ux/meta-work/fixture/`, `docs/design/board-ux/meta-work/baseline.md`, `docs/design/board-ux/meta-work/iteration-1-design.md`
   - *Scope:* Capture live built `src/board.html` over the Phase 2 fixture via
     `fixture/run.sh`, verify `12/12` Automated Gates plus non-regression gates
     (including `G1` on the `#67` live-load fixture), run the final blind Layer
     1 and Layer 2 panel against the same-round v0.18.0 baseline, and record
     Iteration 1 ship verification.
