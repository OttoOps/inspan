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
[`web/e2e/evidence.ts`](../../../web/e2e/evidence.ts) mirrors the prototype's
sample data:

- `catalog#48` asks to merge a pull request in another repository,
  `acme/storefront#807`, on step 7 of 8.
- `console#985` asks whether `console#982` already covers its CI timeout. Its
  three answers are `close console#985 as duplicate of console#982`, `launch
  anyway` and `hold`.
- `atlas` has been silent for 90 hours and `jobs` for 42 hours, and a
  `themes` worker has failed.
- `inventory` is healthy, and `themes#121` has a draft pull request.

The six-ask board adds a blocker, a second merge and two questions.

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
- Every answer shows whole and at equal weight with no hover. The long
  duplicate answer wraps inside its button.
- The capacity line keeps execution slots and running workers apart, as
  `8/24 execution slots · 4 workers running`.
- Stopped work is listed apart from progress, under Needs investigation. Each
  row has a mark, a word and a time, such as the pause bars of `Silent 90h`
  and the cross of `Worker failed`.

What differs:

- The prototype gave Needs investigation its own column beside Initiatives.
  The shipped board keeps the existing panes and puts Needs investigation at
  the top of Initiatives. At 1280 by 800 with two asks, one of its three rows
  shows whole, where the prototype showed two. The group's count, `3`, is
  always in view.
- The prototype's decision line was the question, `Does console#982 already
  cover this CI timeout?`. The shipped line names the target, `Your call on
  issue acme/console#985` (ADR 0058), and the question follows the title
  under the answers.
- Answers keep the agent's exact reply words, such as `merge` and `hold`, not
  title-case labels. A tap sends those words.
- The prototype listed Issues and PRs flat. The shipped lists group by
  initiative: groups holding a blocker or another open card come first, and
  healthy and quiet groups start folded to one line. A folded group still
  names a stall, such as `Stalled 90h`.
- Navigation is the board's own: view tabs, the filter bar, and the
  Collapse, Maximize and Focus buttons on each pane. The prototype's demo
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
you 2 · Initiatives 6 · Issues 10 · PRs 4`, so each pane is one tap away.

## Layout tests

All tests ran on `main` at v0.86.2, with Chromium headless shell and
Playwright's Desktop Chrome and Pixel 7 profiles, on 2026-12-14.

### The epic's integrated checks

| Check | Where it is tested | Result |
|---|---|---|
| Default layout with 0, 1, 2 and many asks | `overview.spec.ts`: every pane's first row and every ask's target at 1280 by 800, 1440 by 900 and 1920 by 1080 for 0, 1, 2 and 7 asks, and at 390 by 844 for the same counts. `evidence.spec.ts`: captures for 0, 1, 2 and 6 asks | RESULT-DEFAULT |
| Custom layouts | `layouts.spec.ts`: presets, saved presets, hidden and restored panes, resized and saved Needs you heights, with and without the Workspace sidebar for 0, 1, 2 and 6 asks. `hierarchy.spec.ts`: the hierarchy in each built-in preset and in the Workspace skin | RESULT-CUSTOM |
| Degraded data | `overview.spec.ts`: first rows in view with T3 down. `dispatch.spec.ts`: the first decision under 200 px when a full, pooled board goes offline. `evidence.spec.ts`: T3-down capture | RESULT-DEGRADED |
| Filters | `overview.spec.ts`: first rows in view under a search and a search that misses. `filter.spec.ts`: search, facets, contexts, and a search that survives maximize and collapse. `focus.spec.ts`: a filter that hides the queue | RESULT-FILTERS |
| New arrivals and undo | `live-hold.spec.ts`: held cards and tickets, Go to card behind `N new`. `needs.spec.ts`: Undo before a reply sends. `dispatch.spec.ts`: Undo while a header change holds taps | RESULT-ARRIVALS |
| No action moves under the user during live updates | `hierarchy.spec.ts`: an answer and a row action keep their box while asks and tickets arrive. `needs.spec.ts`: hovered and focused cards stay still when cards arrive, resolve or rerank. `overview.spec.ts`: the dock stays still when the status line grows. `dispatch.spec.ts`: a tap where an answer was before the header moved is ignored | RESULT-STILL |
| 1280 by 800, 1440 by 900, 1920 by 1080 and 390 by 844 | `hierarchy.spec.ts` and `overview.spec.ts` at all four, `parity.spec.ts` at 1280, 1440 and 390, `focus.spec.ts` at the three desktop sizes | RESULT-SIZES |
| Zoom | `hierarchy.spec.ts`: reflow at 640 by 400, 720 by 450 and 960 by 540 CSS px. `needs.spec.ts`: duplicate answers whole at 200 and 400 percent. `dispatch.spec.ts`: 130 percent text size on a phone. `evidence.spec.ts`: 125 and 150 percent of 1440 by 900 | RESULT-ZOOM |
| Keyboard | `hierarchy.spec.ts`: a visible focus ring on every Dispatch control reached by Tab. `needs.spec.ts`: Tab order through answers, numbered answers. `decision-jumps.spec.ts`: Up next by key. `focus.spec.ts`: `f`, `j`, `k`, Enter and Escape | RESULT-KEYS |
| Touch | `needs.spec.ts`: long press, the `+N` chip, a truncated answer that asks before it sends, a duplicate answer sent and undone by tap. `dispatch.spec.ts`: 40 px tabs, taps ignored after the layout moved. `decision-jumps.spec.ts`: a listed card reached on a phone | RESULT-TOUCH |
| Two representative desktop asks show both targets and their options without hover or a scroll inside a tile | `evidence.spec.ts`, with the prototype's two asks at 1280 by 800, 1440 by 900 and 1920 by 1080. `needs.spec.ts`: each tile's exact target in full | RESULT-TWO |
| Contrast, reduced motion, custom themes and text labels | `hierarchy.spec.ts` in dark, light and a custom theme at each size, with reduced motion and with text labels on. `parity.spec.ts`: every view at AA contrast | RESULT-HIERARCHY |

The whole browser suite, RESULT-SUITE.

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
[board guide](../../src/board.md) describes. They need a click, not a hover.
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
| ![Dispatch at 1920 by 1080 with two asks](evidence/overview-1920x1080-2-asks.png) | ![Dispatch at 150 percent zoom of 1440 by 900, the later answers behind +N chips](evidence/overview-1440x900-2-asks-zoom-150.png) |
| Two asks, 1920 by 1080 | Two asks at 150 percent zoom of 1440 by 900 |

### Follow-ups

- [#1104](https://github.com/OttoOps/inspan/issues/1104): Initiatives shows
  the top 12 px of the row after its last whole row, at every size measured.
- [#1105](https://github.com/OttoOps/inspan/issues/1105): PRs in progress
  does not hold still while it is in use, as Needs you and Issues in progress
  do. The no-movement checks above cover those two panes, not this one.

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
   ask: "Which repository does the merge land in, and which issue would close
   as a duplicate, of which?" A pass names `acme/storefront` and `console#985`
   as a duplicate of `console#982` within three seconds, with no hover.
2. **Health scan, ten seconds.** Show the live board from the same fixture,
   or [overview-1280x800-0-asks.png](evidence/overview-1280x800-0-asks.png),
   and ask: "Which work has stopped, why, and how much capacity is in use?"
   A pass names the failed `themes` worker, `atlas` silent 90 hours, `jobs`
   silent 42 hours, and 8 of 24 execution slots, within ten seconds. Scrolling
   a pane counts toward the time.

### Results

| Date | Reader | Task | Size | Seconds | Correct | Notes |
|---|---|---|---|---|---|---|
| | | Decision scan | 1280 by 800 | | | Not yet observed |
| | | Health scan | 1280 by 800 | | | Not yet observed |
