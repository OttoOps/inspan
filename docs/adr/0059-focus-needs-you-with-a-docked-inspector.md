---
status: accepted
date: 2026-12-12
---

# Focus Needs you with a docked inspector

## Context and problem statement

Epic #991 found that routine glances and sustained decisions compete for
the four Dispatch panes. Issue #998 asks for one obvious action that narrows
Dispatch to the pending queue and the selected item's context, and the same
action, `Esc` or the inspector's way back to return to the layout the user
had, in one step. Selection, drafts, scroll, focus, filters and saved sizes
must carry over both ways. Arrivals must never switch modes, and Focus must
not change the Workspace layout, a built-in arrangement or a saved preset.
The board already has a pane Maximize, which hides the other panes without
saving the layout, and the inspector, a modal drawer 540 px wide that dims
the board.

## Decision drivers

- Leaving restores the earlier layout exactly, to the pixel, with no layout
  write.
- The queue stays usable beside the details: keyboard focus, `j` and `k`, the
  answers, Undo and the single-key shortcuts.
- Build on Maximize and the inspector rather than a second triage surface.
- Nothing moves under the user during live updates (ADR 0037, ADR 0046).

## Considered options

- A modal triage dialog with its own queue list and detail, as in the
  review prototype.
- Maximize Needs you and dock the inspector in a grid column that narrows the
  workbench.
- Maximize Needs you and dock the inspector over the right of an unchanged
  workbench, with the maximized pane inset by the inspector's width.

## Decision outcome

Chosen option: maximize Needs you and dock the inspector over the right of an
unchanged workbench. Narrowing the workbench resized the hidden panes'
splits proportionally, so a saved Issues and PRs split of 55% came back at
77%, and the Stacked Dispatch fit replanned Needs you at the narrow width. A
modal dialog would have duplicated the tiles, their answers and Undo, and
would have hidden the queue's live updates behind a scrim.

Focus is page state, held by the shell and never saved: a reload starts in
the overview. Entering records whether the inspector was open and what had
focus, maximizes Needs you through the workbench controller, and selects the
card open in the inspector, else the focused or last focused card, else the
first. Maximize is not a layout change, so nothing is persisted. The docked
inspector is a region, not a modal dialog: no scrim, no focus trap, and
opening a new item there leaves keyboard focus where it was. Its Close
becomes **Back to overview**. Leaving puts back the pane that was maximized
before, closes the inspector unless it was open before, and moves focus only
when the focused element is gone. The browser's Back leaves through the same
history entry the drawers use. When the user's own action takes Needs you out
of Maximize, such as Restore, the Workspace sidebar's Overview, a `g` key or
Edit layout, Focus ends without undoing that action. Focus is not offered at
720 px and below, where Dispatch shows one pane at a time.

### Consequences

- Good: pane sizes, folds and saved layouts are untouched by a round trip,
  and the existing Maximize scroll handling keeps each pane's scroll.
- Good: the queue and its details are visible together at 1280 by 800 and
  wider, and every tile keeps its answers and Undo.
- Bad: Needs you has a narrower body in Focus, so it often shows one column
  of tiles at 1280 px.
- Bad: the inspector now has two modes, modal and docked, which its focus
  handling and Escape must both honour.

### Confirmation

`web/e2e/focus.spec.ts` checks entering and leaving by button, `f`, `Esc`,
**Back to overview** and the browser's Back with pane boxes equal to the
pixel; selection and focus following `j`, `k`, Enter and clicks; an open
inspector docking and staying open; drafts, scroll and the search filter;
empty and filtered queues; arrivals and a selected card resolved elsewhere;
an answer and its Undo; a saved layout with no layout write; a maximized pane
coming back; the Workspace sidebar; Edit layout; 1280 by 800, 1440 by 900
and 1920 by 1080; and no control on a phone. `web/src/layout/Workbench.test.tsx`
and `web/src/inspector/InspectorDrawer.test.tsx` check the controller and the
docked region.
