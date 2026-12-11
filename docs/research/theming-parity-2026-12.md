# Theming parity with T3 Code, December 2026

Check for [#845](https://github.com/OttoOps/inspan/issues/845), the last
step of the theming epic [#839](https://github.com/OttoOps/inspan/issues/839).
The epic's bar is that each core theming task takes no more steps on the
board than in T3 Code. This note sets the board's measured step counts beside
the T3 Code baseline from the
[survey](t3-code-theming-2026-12.md#task-flows-baseline-step-counts), and
names the end-to-end test that proves each board count.

## Summary

- **Every core task but one is equal to T3 Code or better.** Switching,
  following the system, reverting an unsaved edit and reverting to the default
  tie. Every import path, customizing by hand and going back to the previous
  theme each take one step fewer.
- **Customize with AI takes one more step than in T3 Code.** The board needs
  3 steps from a closed picker, or 2 with it open; T3 Code needs 1 in an open
  thread, or 2 from a new one. The extra step is the Apply click
  [ADR 0049](../adr/0049-adopt-a-role-based-theme-model.md#ai-customization)
  chose so that an agent cannot change the board on its own.
  [#971](https://github.com/OttoOps/inspan/issues/971) tracks it, and it
  blocks closing #839.
- **The board imports a source T3 Code cannot.** Base16 and tinted-theming
  YAML, added in [#843](https://github.com/OttoOps/inspan/issues/843), import
  by paste, drop or file in the same steps as a VS Code file. T3 Code has no
  importer for them.
- **The T3 Code baseline has not changed since the survey.** Its keybindings
  and theme components show no change to any counted flow up to upstream
  commit `12a68cfb` of 11 December 2026.

## Method

A step is what the survey counts: one click, one key chord, one typed query
with its Enter, or one pick in the system file dialog. Typing into the paste
box counts as two steps on the board, the click into the box and the paste,
though a focused box would make it one.

**Board.** Each board count is asserted in an end-to-end test under
`web/e2e/`. The tests share the `Steps` helper and the `T3_STEPS` table in
`web/e2e/themes.ts`: every counted action goes through `Steps.take`, and
`atOrUnderT3(task, n)` asserts that the flow took exactly `n` steps and that
`n` is at most T3 Code's count for the task. `measure(task, n)` asserts the
count alone, and only the customize-with-AI test uses it. Each test runs on
the desktop and the phone project of the Playwright config, with the same
counts on both.

**T3 Code.** I re-checked the survey's counts against T3 Code's source. The
survey read `pingdotgg/t3code` at `590b24ce` of 9 December 2026. Between it
and `12a68cfb` of 11 December, `packages/shared/src/keybindings.ts` did not
change, and the theme components changed in three places that add no step
and remove none: the editor's role search folds accents, the import editor
highlights JSON comments, and the Appearance panel lost a search target. The
T3 Code Nightly installed on this machine, `0.1.15-nightly.20261206`, is
older than both commits, and the one theme change between its build and
`590b24ce` (`aa05ccdc`, custom theme names that differ only in Unicode form
count as one) adds no step either. I did not drive T3 Code's interface,
because the running copy is the desktop app hosting live agent threads.

**Time.** Board times are the wall time from the first step to the applied
result being visible, from one run of the tests in headless Chromium against
a stubbed service. They show that the page itself answers at once; they
include no network, Open VSX or real agent time, and the customize-with-AI
time is mostly the board's 3-second draft check. I did not time T3 Code.

## Comparison

T3 Code's counts are its fastest path from the survey. Where the survey gives
a range, the table takes the worse end, and the notes below say why.

| Task | T3 Code steps | Board steps | Board path | Board time | Test that proves it |
|---|---|---|---|---|---|
| Switch theme | 2 | 2 | Themes, click the theme | 0.1 s | `theme-picker.spec.ts`: switches the theme in two clicks and goes back to the previous one in one |
| Follow system, from the picker | 2 | 2 | Themes, System | 0.1 s | `theme-picker.spec.ts`: follows the system in two steps, and t and the picker stay in step |
| Follow system, by key from Dark | 1-2 | 2 | `t`, `t` | under 0.1 s | same test |
| Import from Open VSX, one palette | 6 | 5 | `Shift+T`, Import a theme, type the query, Install, Save and apply | 2.8 s | `theme-import.spec.ts`: imports and applies Solarized from Open VSX in five steps |
| Import from Open VSX, one palette of several | 6 | 6 | as above, plus click the palette | 2.9-3.5 s | `theme-import.spec.ts`: imports Dracula from Open VSX and applies one of its palettes in six steps; imports Catppuccin from Open VSX and applies one palette in six steps |
| Import a VS Code file, dropped | 5 | 4 | `Shift+T`, Import a theme, drop the file, Save and apply | 1.3-1.6 s | `theme-import.spec.ts`: imports and applies Dracula from a dropped file in four steps |
| Import a VS Code file, chosen | 6 | 5 | `Shift+T`, Import a theme, Choose a file, pick it, Save and apply | 1.3-1.4 s | `theme-import.spec.ts`: imports and applies Dracula from a chosen file in five steps; Solarized from a chosen file |
| Import a VS Code theme, pasted | 6 | 5 | `Shift+T`, Import a theme, click the paste box, paste, Save and apply | 1.7 s | `theme-import.spec.ts`: imports and applies Dracula from pasted text in five steps |
| Import base16 or tinted-theming YAML | not supported | 4 dropped, 5 chosen or pasted | as for a VS Code file | 1.2-1.6 s | `theme-import.spec.ts`: imports and applies Catppuccin from pasted text, from a dropped file and from a chosen file; Solarized from pasted text |
| Customize by hand (change the accent, keep it) | 5 | 4 | Themes, Customize, type the accent, Save | 0.2-0.3 s | `theme-editor.spec.ts`: customizes the current theme by hand in four steps, saves the copy and applies it with Undo |
| Customize with AI, from scratch | 2 | **3** | `Shift+T`, type the request and press Enter, Apply | 3.5 s | `theme-ai.spec.ts`: customizes with AI from the picker in three steps, or two with the box open |
| Customize with AI, already in place | 1 | **2** | type the request and press Enter, Apply | 3.4 s | same test |
| Revert an unsaved edit | 1 | 1 | Escape in the editor | under 0.1 s | `theme-editor.spec.ts`: restores the page on Escape and on Cancel without saving |
| Revert to the default | 2 | 2 | `Shift+T`, click Default | 0.1 s | `theme-picker.spec.ts`: reverts to the default in two steps |
| Revert to the previous theme | 2-3 | 1 | Undo in the notice | 0.2 s | `theme-picker.spec.ts`: switches the theme in two clicks and goes back to the previous one in one |

Notes on the counts:

- **Follow system.** T3 Code's `mod+alt+shift+a` cycles System, Light, Dark,
  so it takes 1 step from Dark and 2 from Light. The board's `t` cycles Dark,
  Light, System, so it takes 1 from Light and 2 from Dark. The picker's
  System button takes 2 from any mode.
- **Open VSX.** A click on a T3 Code collection card applies its first light
  and first dark variants, and a specific variant also takes 6. The board's
  6 always picks the palette the user chose, after a preview.
- **Customize with AI.** T3 Code's count assumes a full-access thread is
  already open, and leaves out the agent's own tool calls. Its 2 adds opening
  a new thread. The board's like-for-like counts are 2 with the picker open
  and 3 from a closed picker, so the board is one step behind either way.
- **Revert to the previous theme.** T3 Code has no undo, so it means picking
  the old theme again by name: 2 steps by the palette, 3 when the name has to
  be typed. Every apply on the board shows a notice with Undo, which restores
  the previous pick for both modes in one click.
- **Customize by hand.** T3 Code's 5 assumes the click on Create theme also
  closes the color popover; the survey did not confirm it, so T3 Code may
  take 6. The board counts typing a hex value into the Accent field as one
  step; its color swatch opens the browser's color picker instead, which
  adds a step only when it is used.

## Blocker for closing #839

| Task | Gap | Issue |
|---|---|---|
| Customize with AI | 1 step more than T3 Code from either start | [#971](https://github.com/OttoOps/inspan/issues/971) |

ADR 0049 accepted this gap when it chose to make every agent proposal wait
for the user's Apply. The epic's acceptance line does not name an exception,
so #971 asks for a decision: remove a step without trusting a proposal's
unauthenticated caller metadata, or amend the acceptance line to record the
exception. `web/e2e/theme-ai.spec.ts` asserts the board's 3 and 2 exactly,
with `measure` rather than `atOrUnderT3`, so whatever #971 decides changes
that test with it.
