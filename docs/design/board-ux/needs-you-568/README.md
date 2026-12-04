# Needs you redesign brief (#568)

[#568](https://github.com/OttoOps/inspan/issues/568) is the board work the
owner's `G1` look still needs after #524. On the #524 fixes he took 43.7 s
and 49.4 s, named the replies and no ticket, and called the board "still
messy" and "amateurish"
([`g1-524`](../meta-work/fixture/iter1/g1-524/README.md)). He also said the
test itself was not a good one.

PR 1 interviewed him, rewrote `G1` in [`rubric.md`](../rubric.md) from his
answers, and drew two mockups. He picked mockup B. PR 2 builds it in the
React Needs you pane on `/v2` (`web/src/panes/NeedsYou.tsx`) and leaves
`src/board.html` alone.

## What the owner said

He answered on the board, one question at a time. A button answer is
recorded with the words its button carried; anything he said in his own
words is quoted as he said it.

**Why didn't the ticket keys register?** He picked "keys all look alike":
every key reads `t3-codemode#`, and only the last digits differ.

**What makes Needs you read as messy?** In his words:

> If I could, I would select all three of these things, which is there's too many things per row. There definitely doesn't seem like there's any structure, because it's just kind of jumbled. It's just hard for the eyes to find where to focus on, and everything is loud. Yeah, that's definitely the case. Like, this is, at this point, it now, especially the version that you show in the screenshots, which I don't use because it's just so loud, it looks obnoxiously similar to the one of the themes that is very much AI slopped right now. I don't remember what the theme is called, but it looks a lot like this, and I hate it. It just grates at me, and I'm not able to concentrate on anything.

**Which board, theme and layout do you use?** He sent a screenshot of his
board: the board at `/`, Workspace layout, theme set to System (dark on his
machine), comfortable rows, in a window about 2000 px wide. In his words:

> I use this one, whichever one this is I don't recall any of these being called classic dark or V2 dark. I use this one even though it's pretty ugly and jumbled looking too. It's just got so much information on there that's very dense

When asked, he said he does not have `/v2`, and that the redesign should
not copy the board he uses:

> What are you talking about? I don't have the V2 board. How would I have the V2 board? I don't believe that that's even released yet

> Well, okay, great, but why would you want to make it look like my board? Because I already said my board sucks and I hate it. Like, if you have a better redesign like I've been asking for for days, then use that because this is garbage, straight up garbage at this point

So `G1` takes his view settings (Workspace, dark, comfortable, about 2000
px), not his board's look.

**What do you do when a card lands?** He picked "reply from the card": he
reads the card and presses the reply right on the board.

**Which mockup?** Shown both stills below at 2000 px dark, he picked
"B: tiles".

**Do this `G1` and this brief go in as they are?** Shown the new `G1` and
this brief with mockup B, he answered "approve".

## What goes wrong today

Every point comes from his answers, checked against the
[#524 Workspace still](../meta-work/fixture/iter1/g1-524/workspace-1920-dark.webp).

- **The keys look alike.** Four keys share the 12-character
  `t3-codemode#` prefix, so the part that tells them apart is the last one
  or two characters of a small grey chip, squeezed between a gold kind chip
  and a filled reply button.
- **Too many things per row.** Each row holds a kind chip, the key, the
  reply button, a prompt that repeats the reply (`Reply "merge" to merge
  PR`), a PR chip, an age, a link and three icons: about ten things on one
  line.
- **No structure.** The rows run edge to edge with the same weight, so the
  eye has nowhere to land.
- **Everything is loud.** Gold-tinted rows, gold chips and amber buttons
  all ask for attention at once. [`DESIGN.md`](../../../../DESIGN.md)
  requires most of this: its Ochre Interrupt and Full-Border Framing rules
  put a gold frame and tint on every decision card and fill its answers in
  ochre.

He replies from the card, so the card has to say which ticket it is, what
the reply does, and hold the reply, without his going back to the chat.

## The design: one tile per ticket

![Mockup B: one tile per ticket](mockup-b.webp)

Source: [`mockup-b.html`](mockup-b.html), drawn with the four asks from the
#524 still. Mockup A, which he did not pick, grouped one row per ask under
Answer and Merge headings:
[`mockup-a.html`](mockup-a.html), [`mockup-a.webp`](mockup-a.webp).

### A tile

Each waiting card is one tile, read from top to bottom:

1. **The number**, `#17`, in 26 px mono, the largest text on the tile. The
   repository sits beside it in 12 px secondary text. The kind of ask sits
   at the right of that line in plain words: `Question`, `Merge PR #63`,
   `Launch`, or `Blocker`.
2. **The ticket's title**, in 15 px bold, at most two lines.
3. **The ask**, in 13 px secondary text, at most two lines: the part of the
   prompt that the title, the kind and the reply do not already say. A merge
   card's ask drops `Reply "merge" to merge PR #n`, which the kind and the
   button say, and keeps any note after it. A choice card keeps its
   question. When the prompt is cut, a `Full ask` button after the clamped
   text, never inside it, opens the existing full-message dialog.
4. **The foot**: the reply, the age, and `⋯`.
   - The reply is the card's answers, all in one style, as `G6` and `U8`
     ask, or `Reply with decision` on an answerable card with none. Who can
     answer stays as `NeedsYou.tsx` decides today: a report with no ticket
     to reply to shows no reply control, only the age and `⋯`, and its kind
     line says `Report`.
   - The age is a relative time with the absolute time in its tooltip
     (`G8`).
   - `⋯` opens a menu with Full message, the issue or PR link, Dismiss,
     and Reply in your own words on a card with a ticket to reply to, the
     same check `NeedsYou.tsx` makes today.

Pressing an answer starts the existing Undo window in the foot, in place of
the buttons, so nothing in the tile moves (`U3`, `U8`).

Two cards on one ticket, such as two merge gates from two workers, are two
tiles. Each keeps its own kind line, `Merge PR #63` and `Merge PR #64`, so
the reader tells them apart and each answer goes to its own card.

### The pane

- Tiles sit in a grid of `repeat(auto-fit, minmax(min(340px, 100%), 1fr))`:
  four across at 2000 px, three or four at 1440, and one column that shrinks
  to the pane in a narrow dock or at 390 px. In a tile narrower than its
  answers, the answers wrap to a second line, and each answer button is at
  most the tile's width, its text wrapping inside it as `needs.css` does
  today. The existing 260 px dock test
  in `web/e2e/needs.spec.ts` keeps passing. Every
  tile in a row is the same height, so numbers, titles and buttons line up
  across the row.
- Tiles keep today's order: the most urgent first, blockers above gates,
  ranked by impact (`U7`, `M2`). The top blocker's Top bottleneck line stays
  on its tile, under the ask.
- More cards than fit wrap to new rows. The pane keeps `Z3`: at least 3
  tiles wholly in view at 1440x900, and every tile one tap away at 390 px.

### Quiet by default

- Flat tiles on `panel-elevated` (`#161e2b`) with a `hairline-border`
  frame, on the `panel-slate` pane. No gold tint or gold frame on a tile,
  and no kind chip.
- Amber appears only on the pane's count badge. The reply is the one filled
  control on a tile, in `code-slate` with a `control-border` frame and
  `ink-primary` text: the most weight on the tile without color (`G6`).
- A blocker keeps its triple encoding (`G3`): its kind reads `Blocker` in
  `vermilion-text` with the warning-triangle glyph. Its tile stays flat.
- PR 2 updates `DESIGN.md` to match: the Ochre Interrupt and Full-Border
  Framing rules stop applying to Needs you tiles, and the change gets an
  ADR.

### React and accessibility

- A `NeedsTile` component replaces the card `article` in
  `web/src/panes/NeedsYou.tsx`, and the pane renders the tiles as a
  `ul` of `li`. Each tile is an `article` labelled by its number and title,
  so a screen reader hears `t3-codemode#17, Publish T3 workflow skills with
  a setup skill`.
- Every control names its ticket: `merge, reply to t3-codemode#17`. `⋯` is
  a `button` with `aria-haspopup="menu"` and `aria-expanded`; its menu takes
  arrow keys, Escape closes it, and focus goes back to `⋯`.
- The tab order in a tile is `Full ask` when shown, the answers, then `⋯`. The pane's existing
  `j`/`k` row navigation and its skip link reach the tiles.
- Text keeps `G11` contrast in both themes. The light theme maps the same
  tokens to their daylight values.

## How PR 2 proves it

PR 2 runs the new `G1` from [`rubric.md`](../rubric.md#glanceability)
before it merges:

1. Make fresh variants of the live state with
   [`g1_variant.py`](../meta-work/calibration/g1_variant.py). On a rerun,
   take a new seed until no number or free-text reply the still shows
   repeats one from an earlier round's still, and add phrases to the
   tool's reply pool when it runs short.
2. Capture the `/v2` board on each variant, at 2000x1250 dark, comfortable
   rows, Workspace and Dispatch. [`live/replay.py`](../live/replay.py)
   serves only the board at `/`, and the snapshot predates fields the React
   board needs, such as `capacity`. So serve the built `/v2` page through
   the Playwright fixture adapter in `web/e2e/board.ts`, `serveBoard` and
   `holdStream` together as `web/e2e/needs.spec.ts` does, so the event
   stream stays open and the board stays online. Feed it the variant with
   those fields filled in the current `/api/state` shape, taking every
   structured number, such as a PR's `number`, from the variant's
   renumbered text so no original number shows. Before each capture,
   check that every reply control is enabled.
3. Check the floor on `/v2`: every card wholly in view, with its ticket key
   and its answers. The `needs.G1` gate in `build/run.sh` checks the board
   at `/` only.
4. Run the Haiku, Sonnet and Opus readers on each still with
   [`g1-prompt.txt`](../meta-work/build/g1-prompt.txt), and score each with
   `tix_gates.py score-g1`.
5. Ask the owner for his look at the Workspace still, which stays on
   screen while the clock runs, and record his words and time.
6. Record all of it under
   `docs/design/board-ux/meta-work/fixture/iter1/g1-568/`.

When his look fails, PR 2 reworks the tiles on the same branch and asks
him to look again.

## Out of scope

- `src/board.html`, the board at `/`, stays as it is.
- The rest of `/v2`: Initiatives, Issues in progress, PRs in progress and
  the chrome. He called the whole board dense; this brief covers Needs you
  only.
