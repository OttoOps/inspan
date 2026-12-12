---
status: accepted
date: 2026-12-11
---

# Wrap Needs you answers before hiding any

## Context and problem statement

ADR 0037 put a Needs you tile's answers, its age and its `⋯` menu in one
band under the ticket number. To keep that band one row high, the tile cut
long answers short with an ellipsis and moved the ones that still did not
fit behind a `+N` button (#920, #955). The cut answer showed its whole text
only on hover, on keyboard focus or after a tap that asked to confirm.

The live-board review in epic #991 found that this hid the decision itself.
At 1440 px the duplicate example `Close #985 as duplicate of #982`,
`Launch anyway` and `Hold` lost two answers to ellipses and put `Hold` behind
`+1`. At 390 px only part of the first answer survived beside `+2`, without
either ticket number. Two answers that share a long prefix looked the same,
because the ellipsis cut the words that told them apart. Issue #993 asks for
every answer to be readable without hovering.

## Decision drivers

- Every answer shows its whole text without hover, at every supported width.
- All answers keep equal weight: no answer is smaller, shorter or hidden
  while another shows.
- Exact outbound values, number keys, the tooltip, the touch confirm, custom
  replies and Undo keep working.
- The age and `⋯` never overlap an answer.
- Needs you still fits its pane by whole rows (#992).

## Considered options

- Keep one row and only widen the readable minimum before truncation.
- Wrap answers inside a fixed answer column beside the age and `⋯`.
- Wrap answers across the whole band, with the age and `⋯` after the last
  one.

## Decision outcome

Chosen option: wrap answers across the whole band, because it gives each
answer the tile's full width and keeps the age and `⋯` clear of every
answer at any width.

The band is one wrapping flex line. Each answer's text wraps inside its
button, breaking an unbroken string where it must, and answers that do not
fit on one line move to the next. Answers on the same line share one height.
The age and `⋯` follow the last answer, at the right of its line, or on a
line of their own when that line is full. An answer is cut short only past
five lines of text, which is where the tooltip and the touch confirm still
apply. The answers may take four rows of one-line answers, or one answer cut
at five lines and a row beside it, whichever is taller. In Stacked Dispatch
the whole band, the age and `⋯` included, is also no taller than leaves the
tile's row inside the most height Needs you can take, which the fit publishes
on the pane as `data-room`; a maximized or folded pane clears it, and a tile
refits whenever its row changes height. Only a set taller than that moves the
rest behind `+N`, whose menu lists each in full; the number keys open the menu
on a hidden answer as before. The first answer always stays on the tile, as
the fit keeps the first row whole when even that is taller than the room. **Preview run** moves into `⋯` when it,
the age and `⋯` leave no room for a short answer beside them, as before.

This ADR amends ADR 0037's one-row band. Tiles in a row still start their
answers at the same height. When one tile's answers wrap and its neighbours'
do not, its title sits lower than theirs, and the tile is taller, as #775
allows.

### Consequences

- Good: the 1440 px and 390 px duplicate examples show all three answers in
  full, with both ticket numbers.
- Good: answers with a long common prefix stay distinct.
- Bad: a tile whose answers wrap is taller than its neighbours, and its title
  no longer lines up with theirs.
- Bad: in a narrow dock even `merge` and `hold` can push the age and `⋯` onto
  a second line.

### Confirmation

`web/e2e/needs.spec.ts` checks the duplicate example at 1440, 1280 and
390 px, long common prefixes and an unbroken string from 1800 down to a
260 px dock, 200% and 400% zoom, number keys, touch and the exact text each
answer sends, and that no answer or `+N` overlaps the age or `⋯`.
`web/src/panes/NeedsYou.test.tsx` checks when answers move behind `+N`, which
answer is marked cut short, and the band's CSS.
