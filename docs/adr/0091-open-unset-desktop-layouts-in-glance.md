---
status: accepted
date: 2026-12-20
---

# Open unset desktop layouts in Glance

## Context

[ADR 0030](0030-bundled-board-frontend-with-sqlite-layouts.md) keeps one
active preset per viewport bucket in `board_layouts` and gives a bucket the
default preset when its stored document cannot be read, and Stacked Dispatch
was that default for every bucket.
[#1344](https://github.com/OttoOps/inspan/issues/1344) makes Glance the
default for desktop users who never chose a layout, while people who already
chose one, Stacked Dispatch included, keep their choice.

The board writes a bucket row only when someone picks a preset, changes the
arrangement, saves a preset or presses Reset, so loading the board on its own
leaves the table as it was.

## Considered options

1. Store a marker on each row that says whether its preset was picked, and
   migrate existing rows.
2. Treat a bucket with no row as never chosen and any stored row as chosen.
3. Switch every bucket to Glance and offer a way back.

## Decision

Chosen option 2. Option 1 cannot tell a pick from a resize in the rows that
0.118.0 already stored, so its migration would have to guess, and option 3
throws away choices people already made.

- **Default per bucket.** A bucket with no row follows `glance` for
  `tablet`, `desktop` and `ultrawide`, and `stacked-dispatch` for `phone`.
  The three wider buckets all render the dockview Dispatch with Edit layout,
  and Glance is a single column, which fits tablet widths better than
  Stacked Dispatch's side-by-side bottom row. The phone bucket shows one pane
  at a time whatever its preset, so its default changes nothing there.
- **Stored rows keep their preset.** A row the board can read and honor
  keeps its preset and arrangement. A row it cannot honor falls back to
  Stacked Dispatch as it did before, so an arrangement saved on top of it is
  never shown as Glance. That covers a row that is unreadable or saved under
  another version, and a row whose preset was deleted or is now scoped to
  another bucket, and it replaces ADR 0030's "the default preset" for those
  rows.
- **Both sides name it.** `GET /api/board/layouts` adds a `defaultPreset`
  to each bucket and keeps its top-level `defaultPreset` at
  `stacked-dispatch`, the fallback for a saved row it cannot honor. The
  board page applies the same rule to its first paint before the server
  answers, and a vitest checks that rule against the served fixture.
- **No migration.** A row stored before this change counts as a choice and
  stays as it is. A browser cache that 0.118.0 wrote for an unset bucket
  paints only until the server answers, which then replaces it.

## Consequences

- Desktop users with nothing saved for a width class see Glance at their
  next load, with Stacked Dispatch one pick away under **Presets**.
- Reset on a bucket with no row writes a row for the preset it shows, so a
  later change of default leaves that bucket where it is until someone
  deletes the row through `DELETE /api/board/layouts/{bucket}`.
- The top-level `defaultPreset` now names only the fallback, and keeps that
  name so a board page left open across the upgrade, or across a rollback,
  still reads the other version's answer.
