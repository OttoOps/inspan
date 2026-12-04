---
status: accepted
date: 2026-12-03
---

# Quiet Needs you tiles on /v2

## Context and problem statement

The owner looked at Needs you after #524 and could not tell which ticket
each ask belonged to. He took 43.7 s and 49.4 s, named the replies and no
ticket, and called the board "still messy" and "amateurish". In the #568
interview he said every key reads `t3-codemode#` and only the last digits
differ, that a row holds too many things with no structure, and that
"everything is loud". He picked mockup B: one tile per waiting ticket.

`DESIGN.md` made most of that loudness a rule. The Ochre Interrupt Rule
put ochre on every waiting gate card, and the Full-Border Framing Rule
gave each one a tinted ochre or vermilion frame over a tinted ground, with
answers filled in ochre. On a pane of four asks, every card asked for
attention at once.

## Decision drivers

- The ticket number is the first thing read on each ask.
- One filled control per ask: the reply.
- Urgency stays legible without color fills: blockers keep shape, hue
  and word.
- `src/board.html`, the board at `/`, does not change.

## Considered options

- Keep the ochre frame and tint, and only enlarge the number.
- Group asks into rows under Answer and Merge headings (mockup A).
- One flat tile per ask, number first, with amber only on the pane count
  (mockup B).

## Decision outcome

Chosen option: mockup B, because the owner picked it and it removes the
noise the two rules required.

On `/v2`, each Needs you card is a tile on `panel-elevated` with a
`hairline-border` frame and no tint. It reads top to bottom: the number in
26 px mono with the repository beside it and the kind of ask in plain words
at the right; under it the reply, the age and a `⋯` menu holding Full
message, the PR or issue link, the thread, Reply in your own words and
Dismiss; then the ticket's title and the part of the ask the title, kind and
reply do not already say. The reply sits under the number, not at the foot
of the tile, because the owner's first timed look at the foot layout took
28.8 s against a 17.4 s bar
([`g1-568`](../design/board-ux/meta-work/fixture/iter1/g1-568/README.md)).
The reply is the tile's one filled control, filled in `ink-primary` with
`panel-elevated` text, the highest contrast on the tile without a hue. It
was `code-slate` until his second look, with the reply already under the
number, took 20 s against an 18.0 s bar; with the ink fill his third look
passed in 15.8 s against 16.6 s. A blocker tile stays flat;
its kind line reads `Blocker` in `vermilion-text` with the warning triangle.
Amber marks only the pane's count badge.
The tab order follows the tile's visual order: the answers, `⋯`, then
`Full ask`, in place of the brief's `Full ask`, answers, `⋯`, which assumed
the reply at the foot.

The Ochre Interrupt and Full-Border Framing rules in `DESIGN.md` keep
applying everywhere else, and name these tiles as their exception.

### Consequences

- Good: the number, reply and title sit in the same place on every tile,
  and each number and its reply read together, in one band across the row.
- Good: on fresh `G1` stills the three model readers named every ask, its
  target and its reply on both layouts.
- Bad: the merge answer loses its ochre fill, so a merge reads no louder
  than any other reply. Blockers still sort first and carry the vermilion
  kind line.
- Bad: Reply in your own words and Dismiss move into the `⋯` menu, one
  more activation away.

### Confirmation

`web/src/panes/NeedsYou.test.tsx` checks the tile's number, kind, ask, menu
and answer names, and that no `.nc` rule uses ochre. `web/e2e/needs.spec.ts`
checks the row of equal-height tiles at 2000 px, the theme switch, the
phone width and the 260 px dock. The owner's timed look and the model
readers are recorded in
`docs/design/board-ux/meta-work/fixture/iter1/g1-568/`.
