# Dispatch verification evidence

This page records the integrated checks of
[epic #991](https://github.com/OttoOps/inspan/issues/991) against the board
that shipped, as of `main` at v0.86.2. It also compares the shipped board with
the [review prototype](README.md).
[Issue #1000](https://github.com/OttoOps/inspan/issues/1000) asked for this
record.

The page has two kinds of evidence, kept in separate sections:

- **Layout tests** are automated browser checks of where things are drawn.
  They show that a target, an answer or a stalled row is on screen, whole and
  readable without hover. They cannot show how fast a person reads it.
- **Timed observations** are a person reading the board against a clock. Only
  they can show the three-second decision scan and the ten-second health scan.

## Fixtures

Every screenshot and check here uses synthetic data with made-up `acme/*`
repositories. No live T3 Code service ran.
[`web/e2e/evidence.ts`](../../../web/e2e/evidence.ts) keeps the prototype's
two decisions and its four running workers, and adapts the rest of the workload, so
some differences between the screenshots come from the data, not the
layout.

Kept from the prototype:

- `catalog#48` asks to merge a pull request in another repository,
  `acme/storefront#807`, on step 7 of 8.
- `console#985` asks whether `console#982` already covers its CI timeout.
  The fixture writes its answers in full, `close console#985 as duplicate of
  console#982`, `launch anyway` and `hold`.
- One initiative has been silent for 90 hours and one for 42 hours.
- 4 workers run.

Adapted:

- The silent work is `atlas#348` and `#349` and `jobs#143` and `#150`, where
  the prototype had `console#348` and `jobs#143`.
- The work in progress is `inventory#21` with two workers, `inventory#114`
  and `themes#121`, so PRs in progress lists six pull requests where the
  prototype listed four.
- The six-ask board adds its own blocker, a second merge and two questions,
  not the prototype's four extra asks.
- 11 of 24 execution slots are in use, where the prototype showed 8. The
  board charges an open ticket that is not paused or watching a run at
  least one slot, and one per worker beyond that. None of the fixture's ten
  open tickets is paused or watching, and one has two workers, so they use
  11.
- One addition: a `themes#120` worker has failed with its checks red. The
  prototype had no failure. A failure sorts first in Needs investigation and
  in Issues in progress, so it takes the row the prototype gave to a silent
  initiative.

The fixture's capacity line and popover come from its own tickets: 10 open
tickets of 24, execution slots summed from each ticket as the board charges
them, and running workers counted from the tree.

To capture the screenshots again, from `web/`:

```sh
npx vite build --outDir dist
E2E_PORT=<free port> E2E_PREBUILT=1 EVIDENCE_SHOTS=<folder> npx playwright test evidence
```

Without `EVIDENCE_SHOTS`, the spec still runs its layout tests and skips the
captures.

## Prototype comparison

Each pair shows the prototype on the left and the shipped board on the right,
at the same size.

### Overview at 1280 by 800 with two asks

| Prototype | Shipped |
|---|---|
| ![Prototype overview with two decision tiles](overview.png) | ![Shipped Dispatch with the same two asks](evidence/overview-1280x800-2-asks.png) |

What matches:

- Each tile leads with the ticket number and repository. The decision line
  names the exact target, `Merge PR acme/storefront#807?`, owner and
  repository included, beside a `catalog` ticket.
- All five answers show whole and at equal weight with no hover. The long
  duplicate answer wraps inside its button.
- The capacity line keeps execution slots and running workers apart, as
  `11/24 execution slots · 4 workers running`.
- Stopped work is listed apart from progress, under Needs investigation. Each
  row has a mark, a word and a time, such as the pause bars of `Silent 90h`
  and the cross of `Worker failed`.

What differs:

- The prototype gave Needs investigation its own column beside Initiatives.
  The shipped board keeps the existing panes and puts Needs investigation at
  the top of Initiatives. At 1280 by 800 with two asks, one of its three rows
  shows whole, where the prototype showed two, and it is the fixture's added
  failure. The group's count, `3`, is always in view.
- The prototype's decision line was the question, `Does console#982 already
  cover this CI timeout?`. The shipped line names the target, `Your call on
  issue acme/console#985` (ADR 0058), and the question follows the title
  under the answers.
- Answers keep the agent's exact reply words, such as `merge` and `hold`, not
  title-case labels. Clicking one swaps the answers for those words, `Undo`
  and a countdown, and the reply goes when the countdown ends. An answer
  that opens the thread is a link, and a cut-short answer tapped on a touch
  screen asks before it sends.
- The prototype listed Issues and PRs flat. The shipped lists group by
  initiative. In Issues, groups with a blocked or failed ticket come first,
  then groups with another open card, then stalled ones, and healthy and
  quiet groups start folded to one line; a folded group still names a stall,
  such as `Stalled 90h`. In PRs, a group starts folded only when nothing in
  it needs you and it holds one pull request or only drafts, so the three
  `inventory` pull requests stay open.
- Navigation is the board's own: view tabs, the filter bar, Collapse and
  Maximize on each pane, and Focus on Needs you. The prototype's demo
  controls are not shipped.

### Focused triage at 1280 by 800 with six asks

| Prototype | Shipped |
|---|---|
| ![Prototype triage with a queue of six decisions](triage.png) | ![Shipped Focus with Needs you beside the docked inspector](evidence/focus-1280x800-6-asks.png) |

Both fill the screen with the queue and show the selected decision's details
beside it, with **Back to overview**. The shipped queue is Needs you itself,
one tile wide: the first tile, then **Up next**, which names the action and
target of every decision after the first row, then the next three tiles in
full. The details are
the inspector, docked. The prototype's capture selected the second decision.
This one keeps the shipped default, the first tile, the blocker.

### Phone at 390 by 844 with two asks

| Prototype | Shipped |
|---|---|
| ![Prototype phone layout](phone.png) | ![Shipped phone layout with both asks](evidence/phone-390x844-2-asks.png) |

Both put the first decision near the top, with every answer in view, and the
long duplicate answer whole. The shipped board adds the section bar, `Needs
you 2 · Initiatives 6 · Issues 10 · PRs 6`, so each pane is one tap away.

## Layout tests

All tests ran on `main` at v0.86.2 with this page's spec and fixture added,
with Chromium headless shell and Playwright's Desktop Chrome and Pixel 7
profiles, on 2026-12-14.

### The epic's integrated checks

| Check | Where it is tested | Result |
|---|---|---|
| Default layout with 0, 1, 2 and many asks | `overview.spec.ts`: at 1280 by 800, 1440 by 900 and 1920 by 1080 for 0, 1, 2 and 7 asks, every pane's first row in view, with the target of each tile when two or fewer show and of each tile on the first row when more do; at 390 by 844 for the same counts, each pane's first row and the first ask's target. `evidence.spec.ts`: captures for 0, 1, 2 and 6 asks | Passed |
| Custom layouts | `layouts.spec.ts`: built-in and saved presets, dragged, stacked, hidden and restored panes, resized and saved Needs you heights, and, in the default preset with and without the Workspace sidebar, the first Needs you row whole for 0, 1, 2 and 6 asks. `hierarchy.spec.ts`: the hierarchy in each built-in preset and in the Workspace skin | Passed for what is named. Not run: 0, 1, 2 and 6 asks in Classic 3-Column, Split Triage or a saved or resized layout |
| Degraded data | `overview.spec.ts`: first rows in view with T3 down. `dispatch.spec.ts`: the first decision under 200 px when a full, pooled board goes offline. `evidence.spec.ts`: T3-down capture | Passed |
| Filters | `overview.spec.ts`: first rows in view under a search and a search that misses. `filter.spec.ts`: search, facets, contexts, and a search that survives maximize and collapse. `focus.spec.ts`: a filter that hides the queue | Passed |
| New arrivals and undo | `live-hold.spec.ts`: held cards and tickets, Go to card behind `N new`. `needs.spec.ts`: Undo before a reply sends. `dispatch.spec.ts`: Undo while a header change holds taps | Passed |
| No action moves under the user during live updates | `hierarchy.spec.ts`: an answer and a row action keep their box while asks and tickets arrive. `needs.spec.ts`: hovered and focused cards stay still when cards arrive, resolve or rerank. `overview.spec.ts`: the dock stays still when the status line grows. `dispatch.spec.ts`: a tap where an answer was before the header moved is ignored | Partial: Needs you and Issues in progress pass. PRs in progress ([#1105](https://github.com/OttoOps/inspan/issues/1105)) and Initiatives ([#1110](https://github.com/OttoOps/inspan/issues/1110)) have no hold |
| 1280 by 800, 1440 by 900, 1920 by 1080 and 390 by 844 | `hierarchy.spec.ts` and `overview.spec.ts` at all four, `parity.spec.ts` at 1280, 1440 and 390, `focus.spec.ts` at the three desktop sizes | Passed |
| Zoom | `hierarchy.spec.ts`: reflow at 640 by 400, 720 by 450 and 960 by 540 CSS px. `needs.spec.ts`: duplicate answers whole at 200 and 400 percent. `dispatch.spec.ts`: 130 percent text size on a phone. `evidence.spec.ts`: 125 and 150 percent of 1440 by 900, as the smaller CSS viewport a browser zoom gives, with each `+N` menu opened | Passed |
| Keyboard | `hierarchy.spec.ts`: a visible focus ring on every Dispatch control reached by Tab. `needs.spec.ts`: Tab order through answers, numbered answers. `decision-jumps.spec.ts`: Up next by key. `focus.spec.ts`: `f`, `j`, `k`, Enter and Escape | Passed |
| Touch | `needs.spec.ts`: long press, the `+N` chip, a truncated answer that asks before it sends, a duplicate answer sent and undone by tap. `dispatch.spec.ts`: 40 px tabs, taps ignored after the layout moved. `decision-jumps.spec.ts`: a listed card reached on a phone | Passed |
| Two representative desktop asks show both targets and their options without hover or a scroll inside a tile | `evidence.spec.ts`, with the prototype's two asks at 1280 by 800, 1440 by 900 and 1920 by 1080: each decision line reads exactly as expected, each answer is a visible, enabled button whose label reads whole and exactly, no `+N` chip shows, and nothing in a tile scrolls. `needs.spec.ts`: each tile's exact target in full | Passed |
| Contrast, reduced motion, custom themes and text labels | `hierarchy.spec.ts` in dark, light and a custom theme at each size, with reduced motion and with text labels on. `parity.spec.ts`: every view at AA contrast | Passed |

The whole browser suite, 1164 tests over both profiles: 782 passed, none failed,
and 382 skipped by the specs' own conditions, such as a test that runs on one
profile only or a capture that needs `EVIDENCE_SHOTS`.

### Measurements

These come from the evidence fixture with two asks, unless the row says
otherwise.

| Size | Both targets and all five answers readable, no hover, no `+N` | Needs investigation rows shown whole (of 3) |
|---|---|---|
| 1280 by 800 | Yes | 1, and 12 px of the next |
| 1440 by 900 | Yes | 2, and 12 px of the next |
| 1920 by 1080 | Yes | 2, and 12 px of the next |
| 1280 by 800, no asks | Not applicable | 2, and 12 px of the next |
| 1280 by 800, six asks | First row of three tiles, then Up next | 1, and 12 px of the next |
| 1440 by 900 at 125 percent zoom | Both targets and each first answer; the other answers sit behind a `+N` chip in each tile | 1, and 12 px of the next |
| 1440 by 900 at 150 percent zoom | Both targets and each first answer; the other answers sit behind a `+N` chip in each tile | None whole: the heading and its count show, and the first row is cut |
| 390 by 844 | Both tiles whole on the Needs you tab | Initiatives tab |

At zoom the window is short, so the board moves the answers after the first
behind a `+N` chip rather than let a tile outgrow Needs you, as the
[board guide](../../src/board.md) describes. A click on the chip opens them.
At 150 percent, 960 by 600 CSS px, the window is smaller than the 1280 by 800
the guide promises first rows at, and Initiatives gives up room down to its
96 px floor, which cuts its first row.

### More captures

| | |
|---|---|
| ![Dispatch with nothing waiting: the all-clear line and three items to investigate](evidence/overview-1280x800-0-asks.png) | ![Dispatch with one ask](evidence/overview-1280x800-1-ask.png) |
| No asks, 1280 by 800 | One ask, 1280 by 800 |
| ![Dispatch with six asks: three tiles and Up next](evidence/overview-1280x800-6-asks.png) | ![Dispatch while T3 is not connected](evidence/overview-1280x800-t3-down.png) |
| Six asks, 1280 by 800 | T3 not connected, 1280 by 800 |
| ![A new blocker held behind 1 new in the title bar while the pointer rests on an answer](evidence/held-arrival-1440x900.png) | ![Dispatch at 1440 by 900 with two asks](evidence/overview-1440x900-2-asks.png) |
| A new blocker held behind `1 new · 1 blocker` in the title bar while the pointer rests on an answer, 1440 by 900 | Two asks, 1440 by 900 |
| ![Dispatch at 1920 by 1080 with two asks](evidence/overview-1920x1080-2-asks.png) | ![Dispatch at 125 percent zoom of 1440 by 900, the later answers behind +N chips](evidence/overview-1440x900-2-asks-zoom-125.png) |
| Two asks, 1920 by 1080 | Two asks at 125 percent zoom of 1440 by 900 |
| ![Dispatch at 150 percent zoom of 1440 by 900, the later answers behind +N chips](evidence/overview-1440x900-2-asks-zoom-150.png) | |
| Two asks at 150 percent zoom of 1440 by 900 | |

### Follow-ups

- [#1104](https://github.com/OttoOps/inspan/issues/1104): Initiatives shows
  the top 12 px of the row after its last whole row, at every size measured.
- [#1105](https://github.com/OttoOps/inspan/issues/1105): PRs in progress
  does not hold still while it is in use, as Needs you and Issues in progress
  do. The no-movement checks above cover only those two panes.
- [#1110](https://github.com/OttoOps/inspan/issues/1110): Initiatives has no
  hold either, so a live update can move an Inspect button under a resting
  pointer.

## Timed observations

**Status: not yet observed.** No person has timed either scan on the shipped
board. The layout tests above show that the information is on the first
screen. They do not show that a reader finds it in three or ten seconds.

### Protocol

Run each task with a reader who has not seen this fixture, one task at a
time, on a 1280 by 800 window or the matching screenshot shown full screen.
Start the clock when the board appears and stop it at the reader's first
complete answer.

1. **Decision scan, three seconds.** Show
   [overview-1280x800-2-asks.png](evidence/overview-1280x800-2-asks.png) and
   ask: "Which pull request would merge, and which issue would close as a
   duplicate, of which?" A pass names `acme/storefront#807` and `console#985`
   as a duplicate of `console#982` within three seconds, with no hover.
2. **Health scan, ten seconds.** Show
   [overview-1280x800-0-asks.png](evidence/overview-1280x800-0-asks.png), or
   the live board from the same fixture with no asks, and ask: "Which work
   has stopped and why, how much capacity is in use, and what is moving?" A
   pass names, within ten seconds, the failed `themes` worker, `atlas` silent
   90 hours, `jobs` stalled 42 hours, 11 of 24 execution slots with 4 workers
   running, and `inventory` or `themes#121` as work in progress. On that
   screenshot `jobs` shows as `Stalled 42h` on its folded group in Issues in
   progress, since its Needs investigation row is cut
   ([#1104](https://github.com/OttoOps/inspan/issues/1104)). On the live
   board, scrolling a pane counts toward the time.

### Results

| Date | Reader | Task | Size | Seconds | Correct | Notes |
|---|---|---|---|---|---|---|
| | | Decision scan | 1280 by 800 | | | Not yet observed |
| | | Health scan | 1280 by 800 | | | Not yet observed |
