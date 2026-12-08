---
status: accepted
date: 2026-12-08
---

# A Full message button on every Needs you tile

## Context and problem statement

ADR 0037 laid out the `/v2` Needs you tile. It put Full message in the `⋯`
menu and showed a `Full ask` link under the ask only when the tile clipped
its text. Issue #774 found that most tiles then showed no route to the
full-message dialog, the board's most useful view of a card. The routes it
did have went by three names: Full message in `⋯`, Full ask on long tiles,
and Full ask and context in the row menu. A click on the tile body opens the
inspector, and the inspector's card item had no route to the dialog either.

The survey in
[`card-open-affordances-2026-12.md`](../research/card-open-affordances-2026-12.md)
checked the usual "open the full item" conventions against the board's own
controls. Each corner icon already means something else here: the diagonal
two-arrow is the pane's Maximize, a chevron folds in place, a panel icon
points at the inspector, and `↗` leaves the board. A hover-only control does
not exist on a phone.

This ADR amends ADR 0037's tile anatomy. The rest of ADR 0037 stands.

## Decision drivers

- Every live tile shows the route to the dialog, on short and long tiles.
- The control says what it opens, at every width, without a hover.
- The reply stays the tile's one filled control.
- The tile body keeps opening the inspector, as rows do in every other pane.
- One name for the dialog everywhere: Full message.

## Considered options

- A labelled quiet button under the ask, in place of the `Full ask` link.
- A corner icon button with V1's two-arrow glyph.
- A labelled button in the action row, beside `⋯`.
- The whole tile opens the dialog.
- A control revealed on hover or focus.

## Decision outcome

Chosen option: a labelled quiet button under the ask, because it is the only
option that is visible on every tile at every width, names what it opens, and
borrows no glyph the board already uses.

Each Needs you tile that is not stale shows a **Full message** button in its
body, after the ask and before the bottleneck line, with or without a message
handle. It is a quiet `.nc-btn` with the `message` document glyph beside the
label, named `Full message for <card>` with `aria-haspopup="dialog"`. It is
32 px tall and lines its glyph up with the text above. Under a coarse pointer
it is at least 44 by 44 px. The `Full ask` link is gone. The `⋯` menu keeps
its Full message item, and the row menu's Full ask and context becomes Full
message. The tab order across the tile reads answers, `⋯`, then Full message.

The inspector's card items, under a ticket's Needs you and on a card shown on
its own, get the same button before Go to card, while that exact card is
still on the board. It opens the dialog over the inspector with
`showModal()`. `Esc` closes the dialog alone, and focus returns to the
button. Where `showModal()` is missing, the button closes the inspector first.

The dialog moves out of the Needs you pane into a provider that `Shell`
mounts below its card and ticket routes, so it opens while Needs you is
folded or hidden behind another phone section. It finds its card by
`cardKey` among every live card. An answer from the dialog closes the
dialog and the inspector, goes to the tile, and presses the tile's own
answer button, so the reply still waits in the tile's Undo window.

### Consequences

- Good: every live tile shows a one-click route to the dialog, in the same
  place, on a phone and on a desktop.
- Good: a click on the tile body reaches the dialog in two clicks, through the
  inspector's Full message.
- Good: the board uses one name, Full message.
- Bad: short tiles grow by one quiet line.
- Bad: an answer from the dialog now goes through the shell's card route, so
  the board presses the tile's answer button a few frames later than before.

### Confirmation

`web/src/panes/NeedsYou.test.tsx` checks the button on short, long and
handle-less tiles, the dialog it opens, focus on close, and its absence on a
stale tile. `NeedsYou.menu.test.tsx` checks the row menu's name.
`web/src/inspector/InspectorDrawer.test.tsx` checks the drawer's button for a
card under a ticket and on its own, its absence on a resolved card, `Esc`
over the drawer, and the fallback without `showModal()`.
`web/src/panes/FullMessage.test.tsx` answers from the drawer with Needs you on
another phone section. `web/e2e/needs.spec.ts` checks the tab order, `Esc`
over the drawer in a real browser, and the 44 px target on the phone.
