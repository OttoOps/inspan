# Theming parity with T3 Code, December 2026

Check for [#845](https://github.com/OttoOps/inspan/issues/845), the last
step of the theming epic [#839](https://github.com/OttoOps/inspan/issues/839).
The epic's bar is that each core theming task takes no more steps on the
board than in T3 Code. This note sets the board's measured step counts beside
the T3 Code baseline from the
[survey](t3-code-theming-2026-12.md#task-flows-baseline-step-counts), and
names the end-to-end test that proves each board count.

## Summary

- **Customizing with AI takes one step more than in T3 Code, the Apply
  click, and that step is the epic's one accepted exception.** `Shift+D`
  opens the picker with focus in Describe a change, so the task takes 3 steps
  from a closed picker against T3 Code's 2 from a new thread, and 2 with the
  box open and focused against T3 Code's 1 in an open thread, settled in
  [#971](https://github.com/OttoOps/inspan/issues/971). The Apply click stays
  because ADR 0049 chose it. The loopback MCP endpoint cannot tell which
  thread a draft came from, so the click keeps any agent from changing the
  board's theme on its own.
- **One task takes more steps on the board than in T3 Code, and it blocks
  closing #839.** Following the system takes 2 steps from Dark against
  T3 Code's 1, tracked in
  [#972](https://github.com/OttoOps/inspan/issues/972).
- **Every other core task ties T3 Code or beats it.** Switching,
  customizing by hand, reverting an unsaved edit, reverting to the default and importing
  one palette of several from Open VSX tie. Importing a VS Code file,
  importing a one-palette Open VSX extension, going back to the previous
  theme, and following the system from Light each take one step fewer.
- **The board imports a source T3 Code cannot.** Base16 and tinted-theming
  YAML, added in [#843](https://github.com/OttoOps/inspan/issues/843), import
  by paste, drop or file in the same steps as a VS Code file. T3 Code has no
  importer for them.
- **The T3 Code baseline has not changed since the survey.** Its keybindings
  and theme components show no change to any counted flow up to upstream
  commit `12a68cfb` of 11 December 2026.

## Method

A step is what the survey counts: one click, one key chord, one typed query
with its Enter, or one pick in the system file dialog. Moving focus to a
field counts as its own step when the field is not focused already, and so
does a key chord such as select-all. The paste box takes a click first, and
so does the picker's Describe a change box when `Shift+T` or the Themes
button opened the picker. `Shift+D` opens the picker with that box focused.

**Board.** Each board count is asserted in an end-to-end test under
`web/e2e/`. The tests share the `Steps` helper and the `T3_STEPS` table in
`web/e2e/themes.ts`. Every counted action goes through `Steps.take`.
`atOrUnderT3(task, n)` asserts that the flow took exactly `n` steps and that
`n` is at most T3 Code's count for the task. `measure(task, n)` asserts the
count alone. The tests use it for the tasks that take more steps than in
T3 Code and for sources T3 Code cannot import. Each test runs on the desktop and the phone project of the
Playwright config, with the same counts on both.

**T3 Code.** I re-checked the survey's counts against T3 Code's source. The
survey read `pingdotgg/t3code` at `590b24ce` of 9 December 2026. Between it
and `12a68cfb` of 11 December, `packages/shared/src/keybindings.ts` did not
change, and the theme components changed in three places that add no step
and remove none: the editor's role search folds accents, the import editor
highlights JSON comments, and the Appearance panel lost a search target. The
T3 Code Nightly installed on this machine, `0.1.15-nightly.20261206`, is
older than both commits. The one theme change between its build and
`590b24ce` is `aa05ccdc`, which makes custom theme names that differ only in
Unicode form count as one, and it adds no step either. I did not drive T3 Code's interface,
because the running copy is the desktop app hosting live agent threads.

**Time.** Board times are the wall time from the first step to the applied
result on the page: the new canvas color, or for a mode change the new
`data-theme`. They come from one run of the tests in headless Chromium
against a stubbed service, so they show that the page itself answers at once
and include no network, Open VSX or real agent time. The customize-with-AI
time is mostly the board's 3-second draft check. I did not time T3 Code, for
the reason above, so the comparison rests on step counts.

## Comparison

T3 Code's counts are its fastest path from the survey.

| Task | T3 Code steps | Board steps | Board path | Board time | Test that proves it |
|---|---|---|---|---|---|
| Switch theme | 2 | 2 | Themes, click the theme | 0.1 s | `theme-picker.spec.ts`: switches the theme in two clicks and goes back to the previous one in one |
| Follow system, from Dark | 1 | **2** | `t`, `t`; or Themes, System | 0.1 s or less | `theme-picker.spec.ts`: follows the system in two steps from Dark and one from Light, and t and the picker stay in step |
| Follow system, from Light | 2 | 1 | `t` | under 0.1 s | same test |
| Import from Open VSX, one palette | 6 | 5 | `Shift+T`, Import a theme, type the query, Install, Save and apply | 2.8 s | `theme-import.spec.ts`: imports and applies Solarized from Open VSX in five steps |
| Import from Open VSX, one palette of several | 6 | 6 | as above, plus click the palette | 2.9-3.5 s | `theme-import.spec.ts`: imports Dracula from Open VSX and applies one of its palettes in six steps; imports Catppuccin from Open VSX and applies one palette in six steps |
| Import a VS Code file, dropped | 5 | 4 | `Shift+T`, Import a theme, drop the file, Save and apply | 1.3-1.4 s | `theme-import.spec.ts`: imports and applies Dracula from a dropped file in four steps; Solarized from a dropped file |
| Import a VS Code file, chosen | 6 | 5 | `Shift+T`, Import a theme, Choose a file, pick it, Save and apply | 1.3-1.4 s | `theme-import.spec.ts`: imports and applies Dracula from a chosen file in five steps; Solarized from a chosen file |
| Import a VS Code theme, pasted | 6 | 5 | `Shift+T`, Import a theme, click the paste box, paste, Save and apply | 0.9-1.7 s | `theme-import.spec.ts`: imports and applies Dracula from pasted text in five steps; opens the import panel from Settings |
| Import base16 or tinted-theming YAML | not supported | 4 dropped, 5 chosen or pasted | as for a VS Code file | 1.1-1.6 s | `theme-import.spec.ts`: imports and applies Catppuccin from pasted text, from a dropped file and from a chosen file; Solarized from pasted text; imports Solarized from a dropped file and resolves a name clash by keeping both |
| Customize by hand (change the accent, keep it) | 5 | 5 | Themes, Customize, click Accent, type the color, Save | 0.6 s | `theme-editor.spec.ts`: customizes the current theme by hand in five steps, saves the copy and applies it with Undo |
| Customize with AI, from scratch | 2 | **3** | `Shift+D`, type the request and press Enter, Apply | 3.5 s | `theme-ai.spec.ts`: customizes with AI from Shift+D in three steps, or two with Describe a change open and focused |
| Customize with AI, already in place | 1 | **2** | type the request and press Enter, Apply | 3.5 s | same test |
| Revert an unsaved edit | 1 | 1 | Escape in the editor | under 0.1 s | `theme-editor.spec.ts`: restores the page on Escape and on Cancel without saving |
| Revert to the default | 2 | 2 | `Shift+T`, click Default | 0.1 s | `theme-picker.spec.ts`: reverts to the default in two steps |
| Revert to the previous theme | 2-3 | 1 | Undo in the notice | 0.2 s | `theme-picker.spec.ts`: switches the theme in two clicks and goes back to the previous one in one |

Notes on the counts:

- **Follow system.** T3 Code's `mod+alt+shift+a` cycles System, Light, Dark,
  so it takes 1 step from Dark and 2 from Light. The board's `t` cycles Dark,
  Light, System, so it takes 1 from Light and 2 from Dark. The picker's
  System button takes 2 from any mode.
- **Open VSX.** The import panel opens with its search box focused, so the
  query needs no click. A click on a T3 Code collection card applies its
  first light and first dark variants, and a specific variant also takes 6.
  The board's 6 always picks the palette the user chose, after a preview.
- **Customize with AI.** T3 Code's count assumes a full-access thread is
  already open with its composer focused, and leaves out the agent's own
  tool calls. Its 2 adds opening a new thread. The board's start in place is
  the picker open with Describe a change focused, which `Shift+D` gives on a
  desktop and on a phone. `Shift+T` and the Themes button still open the
  picker on its search box, or on the theme list on a phone. The one step
  over T3 Code from either start is the Apply click that
  [ADR 0049](../adr/0049-adopt-a-role-based-theme-model.md#ai-customization)
  chose so that an agent cannot change the board on its own, because the
  loopback MCP endpoint cannot tell which thread a draft came from. It is the epic's
  one accepted exception.
- **Customize by hand.** T3 Code's color picker is a Base UI popover with
  no `modal` setting, which closes on an outside click and lets the click
  through, so by its source the click on Create theme closes it and saves at
  once, the 5 the survey left open. I did not confirm this in a running
  T3 Code. The board's Accent swatch is the browser's own color input; the
  independent reviewer of this change found that in headed Chrome on Linux
  its picker stays open over Save and takes a click to close, so the swatch
  path takes 6. The hex path takes 5, and the test drives it because a test
  can run it for real. The editor opens with Name focused, and a click that
  focuses a hex field selects its whole value, so typing replaces the old
  value with no select-all.
- **Revert to the previous theme.** T3 Code has no undo, so it means picking
  the old theme again by name: 2 steps by the palette, 3 when the name has to
  be typed. Every apply on the board shows a notice with Undo, which restores
  the previous pick for both modes in one click.
- **Other formats.** The board also imports a T3 Code theme file and its own
  theme file in 5 steps. They are not in the table because the survey sets
  no T3 Code baseline for them.

## Blockers for closing #839

| Task | Gap | Issue |
|---|---|---|
| Follow system, from Dark | 1 step more than T3 Code | [#972](https://github.com/OttoOps/inspan/issues/972) |

Customizing with AI no longer blocks closing #839, because
[#971](https://github.com/OttoOps/inspan/issues/971) removed the focus click
and kept the Apply click, the one extra step ADR 0049 accepted, as the
epic's accepted exception. The follow-system gap was not known when ADR 0049
was written, so its issue asks for a fix or for the epic's acceptance line
to record an exception. The tests
assert these counts with `measure` rather than `atOrUnderT3`, so whatever
each issue decides changes its test with it.

Customizing by hand took 6 steps until
[#973](https://github.com/OttoOps/inspan/issues/973) made a hex field select
its whole value on focus. It now ties T3 Code at 5, and its test asserts
that with `atOrUnderT3`.
