---
status: accepted
date: 2026-12-22
---

# Give every signal on the board one meaning

## Context

[#1510](https://github.com/OttoOps/inspan/issues/1510) asks for fewer words on
every view except Glance, with the same information or more. The owner also
asked for motion on a par with Material 3 Expressive, on the condition that
each movement tells them something about their work.

Two kinds of words were in the way. Some repeated a fact the row already
showed. Others were true and useful, such as the worker, its branch and its
age, but only for the row being read. Taking the second kind off the page would
lose information, and showing it all the time buries the state and the action.

Motion had the opposite problem. An early version of this work lifted each
title on hover to make room for its detail, and spun the glyph of running work.
Both looked lively and said nothing: the title moved because of the pointer,
and the glyph spun the same way for a worker that had just reported as for one
that had been silent for an hour.

## Considered options

1. Cut the words and put them only in the inspector.
2. Keep one detail line per row in place, hidden until the pointer rests on the
   row, and let the title lift to make room for it.
3. The same line in space it always owns, so nothing moves, and movement kept
   for changes in the work.

## Decision

Chosen option 3.

- **A detail line that owns its space.** The reference, the age, the cause and
  a failing pull request stay on it in grey. The rest of the line fades in
  after the pointer has rested on a row for 300 ms, so crossing a list shows
  nothing. Neighbours
  then show at once, until the pointer has been away for 500 ms. Keyboard
  focus and an open inspector show it immediately, and **Show text labels**
  keeps every line up. A touch screen has no hover, so it reaches the same
  facts through the inspector.
- **What may not hide.** A decision, its consequence, a blocker, a failure and
  what a stopped piece of work holds up are always on the page.
- **One table of signals.** `DESIGN.md` lists what each color, shape and
  movement means. A signal has one meaning, and a new one gets a row there
  before it ships.
- **Running work shows its silence.** The ring around a running glyph drains
  over the hour since the worker's last report, and refills when it reports.
- **Direction carries good and bad.** A glyph rises into place when the state
  improved and drops into place when it got worse. The row behind it takes the
  new state's color for 800 ms, unless more than three rows changed at once.
- **Material's springs, without its library.** Four springs use the damping and
  stiffness from Material 3 Expressive, sampled into CSS `linear()` curves. The
  page's security policy allows no remote code, and the board adds no
  dependency. A test keeps the CSS curves equal to the ones the scripts use.

Option 1 costs a click for every fact. Option 2 moved the words being read.

The first version of option 3 hid the whole line. Blind judges, shown the old
and new screens without being told which was which, preferred the new one on
four of five screens but the old one for Triage, where too much was hidden.
With the reference, age and cause kept in view, they preferred the new one on
all five.

## Consequences

- A row is as tall as its two lines even while part of one is hidden, so the
  board does not fit more rows than before. It is quieter, not denser.
- A script or a test that presses a control in a detail line has to point at
  the row first.
- Reduced motion turns the movement off. The ring still drains, since it is a
  drawing and not an animation, and every state keeps its word and shape.
- The signals have to be learned. Each one repeats something the page also says
  in words, in the row, its tooltip or the inspector.
