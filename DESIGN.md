---
name: "Inspan board"
description: "Nocturnal Swiss Railway Dispatch design system for the Inspan board (dark default with architectural daylight toggle)."
colors:
  canvas: "#0c1017"
  strip: "#101621"
  surface: "#121822"
  surface-raised: "#161e2b"
  surface-hover: "#1b2434"
  surface-receded: "#0f141c"
  code: "#1c2738"
  code-text: "#dbe6f5"
  header: "#131c2b"
  header-border: "#24334a"
  header-text: "#f4f7fb"
  header-muted: "#9eb0c9"
  header-hover: "#39404d"
  border: "#233044"
  border-strong: "#4c6282"
  rule: "#3a5378"
  track: "#2c3b52"
  text: "#eef2f7"
  text-2: "#a3b3c9"
  text-3: "#8395ae"
  go: "#eef2f7"
  go-hover: "#ffffff"
  go-ink: "#0c1017"
  series-1: "#7cc4fa"
  series-2: "#f0a46a"
  series-3: "#5fd0c4"
  series-4: "#c99bf0"
  brand: "#7cc4fa"
  interrupt-fill: "#e29524"
  interrupt-ink: "#170f00"
  interrupt-text: "#f5bd63"
  interrupt-surface: "#1d170c"
  interrupt-border: "#5e4419"
  done-fill: "#2da46e"
  done-ink: "#04140c"
  done-text: "#6ee0a8"
  done-surface: "#0f1d16"
  done-border: "#224f3a"
  active-fill: "#46a0e6"
  active-ink: "#ffffff"
  active-text: "#7cc4fa"
  active-surface: "#0f1e2e"
  active-border: "#244a6e"
  blocker-fill: "#c93830"
  blocker-ink: "#ffffff"
  blocker-text: "#ff948d"
  blocker-surface: "#241214"
  blocker-border: "#6b2929"
  blocker-mark: "#e5534b"
  paused-fill: "#b9a3f7"
  paused-ink: "#160d33"
  paused-text: "#b9a3f7"
  paused-surface: "#18142a"
  paused-border: "#4a3d78"
typography:
  headline:
    fontFamily: 'system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif'
    fontSize: "17px"
    fontWeight: 800
    lineHeight: "22px"
    letterSpacing: "-0.015em"
  title:
    fontFamily: 'system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif'
    fontSize: "15.5px"
    fontWeight: 700
    lineHeight: "1.35"
    letterSpacing: "0em"
  body:
    fontFamily: 'system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif'
    fontSize: "14px"
    fontWeight: 400
    lineHeight: "1.45"
    letterSpacing: "0em"
  label:
    fontFamily: 'system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif'
    fontSize: "13px"
    fontWeight: 600
    lineHeight: "1.3"
    letterSpacing: "0em"
  code:
    fontFamily: 'ui-monospace, "SF Mono", "Cascadia Mono", Menlo, Consolas, monospace'
    fontSize: "12px"
    fontWeight: 700
    lineHeight: "1.4"
    letterSpacing: "0.02em"
rounded:
  sm: "3px"
  md: "4px"
  pill: "999px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
components:
  button-primary:
    backgroundColor: "{colors.go}"
    textColor: "{colors.go-ink}"
    typography: "{typography.label}"
    rounded: "{rounded.md}"
    padding: "0 13px"
    height: "32px"
  button-secondary:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text}"
    typography: "{typography.label}"
    rounded: "{rounded.md}"
    padding: "0 13px"
    height: "32px"
  button-danger:
    backgroundColor: "{colors.blocker-fill}"
    textColor: "{colors.blocker-ink}"
    typography: "{typography.label}"
    rounded: "{rounded.md}"
    padding: "0 13px"
    height: "32px"
  panel:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text}"
    rounded: "{rounded.md}"
    padding: "16px 20px"
  status-pill-gate:
    backgroundColor: "{colors.interrupt-surface}"
    textColor: "{colors.interrupt-text}"
    typography: "{typography.code}"
    rounded: "{rounded.sm}"
    padding: "2px 8px"
  gate-card:
    backgroundColor: "{colors.interrupt-surface}"
    textColor: "{colors.text}"
    typography: "{typography.title}"
    rounded: "{rounded.md}"
    padding: "14px 18px"
  input-search:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text}"
    typography: "{typography.body}"
    rounded: "{rounded.md}"
    padding: "0 28px 0 32px"
    height: "30px"
    width: "220px"
  nav-tab:
    backgroundColor: "{colors.header}"
    textColor: "{colors.header-muted}"
    typography: "{typography.label}"
    padding: "0 14px"
    height: "56px"
---

# Design System: Inspan board

## Overview

**Creative North Star: "Nocturnal Swiss Railway Dispatch"**

The Inspan board is the live operational control surface for autonomous ticket and pull request workflows, run through harnesses such as T3 Code. Rather than burying live engineering state inside multi-column kanban boxes or generic chat feeds, the interface draws from nocturnal Swiss railway departure boards: high-contrast typography, rigid horizontal alignments, unambiguous signal colors, and instant scannability built for 3-to-15-second operational glances between coding sessions.

Every architectural surface follows a strict hierarchy of urgency, tuned for two glances: a decision and its exact target in about three seconds, then stopped work, capacity and healthy progress in about ten. Waiting human decisions lead Dispatch as flat, card-sized Needs you tiles whose decision line names the exact target and whose answers sit whole and at equal weight, then collapse into a quiet single-line all-clear strip when zero decisions remain. Beneath them, the Initiatives pane opens with Needs investigation, the work that has stopped, each row marked with a shape, a word and a time, above each initiative's health and progress. Human-readable active issues grouped by initiative sit on the left, while a PR readiness ledger, grouped the same way, tracks open, merge-gated and recently landed pull requests on the right. Healthy work stays quiet, so the eye lands on decisions first and stopped work second. The three and ten seconds are targets: `docs/design/dispatch-triage/evidence.md` records the layout tests behind them and the protocol for timing them with a reader.

The system defaults to Nocturnal Station Slate for sustained low-glare readability alongside terminal and editor environments, paired with an Architectural Swiss Daylight light toggle that preserves the dark Railway Navy command bar as a constant navigational anchor. Built with zero external runtime dependencies - system sans and tabular monospace typography, inline drawn SVGs, and vanilla CSS custom properties - the interface runs cleanly under strict local CSP constraints across desktop monitors and 390px remote mobile check-ins.

**Key Characteristics:**
- Interrupt-first spatial hierarchy: waiting decisions command the top of the workspace when present and collapse to a compact emerald confirmation bar when clear. Stopped work comes next, under Needs investigation, and healthy work last and quietest.
- Human titles over opaque identifiers: issue numbers and PR badges anchor monospace metadata while real human-readable titles and multi-PR progress chains take primary visual weight.
- Plain-text PR progress: a ticket split into several pull requests reads `Step n/m` in a blue text pill, with the merged count in its tooltip, so the count reads as words. The four stops beside it show where the ticket is, from launch to merge.
- Zero-dependency architectural precision: crisp 3px and 4px corners, 2px structural panel header rules, flat tonal elevation, system neo-grotesque and tabular monospace type, and unified 16x16 inline SVG iconography.
- Dual-theme operational parity: Nocturnal Station Slate default paired with an Architectural Swiss Daylight light mode and a comfortable/compact row density switch.

## Colors

Colors come from a theme laid over a fixed set of roles (ADR 0049). Each role is one CSS custom property on `:root`, named `--theme-<role>`. `web/src/theme/tokens.css` sets the roles for the built-in Dispatch and Workspace themes, a picked theme sets them through the CSSOM, and `web/src/theme/aliases.css` maps the variable names the components read onto the roles. The colors in this file's front matter are the Dispatch theme's dark values, the board's default, and `web/src/theme/builtins.ts` holds every built-in palette in both modes.

### Roles

| Group | Roles | What they paint |
|---|---|---|
| Ground | `canvas`, `strip`, `surface`, `surface-raised`, `surface-hover`, `surface-receded`, `code`, `code-text` | The viewport, the telemetry strip, panels, group headers and inset bars, row hover and selection, the receded Standalone ground, and reference badges with their text |
| Command bar | `header`, `header-border`, `header-text`, `header-muted`, `header-hover` | The sticky top bar, its rule, its labels, and the selected view and hovered bar buttons |
| Lines | `border`, `border-strong`, `rule`, `track` | Hairlines between panels and rows, frames on buttons, inputs, popovers and drawers, the 2px panel header rule, and the empty track of thin meters |
| Ink | `text`, `text-2`, `text-3` | Titles and values, metadata and summaries, and tertiary timestamps, placeholders and icons |
| Primary action | `go`, `go-hover`, `go-ink` | The primary action and its hover and text colors |
| Chart series | `series-1` to `series-4` | Chart lines and bars |
| Effects | `shadow-pop`, `flash` | The color of the floating-layer shadow, and the row arrival flash |
| Brand | `brand` | The signal stroke in the brand mark |

The command bar also carries three values that no theme sets, because the board derives them. `header-veil` is white over a dark bar and black over a light one, and tints the bar's buttons. `header-focus` and `header-interrupt` are the `active` and `interrupt` text colors of whichever mode matches the bar's ground, so a light theme with a dark bar, such as Swiss Daylight, keeps readable focus rings and drift labels on it.

### Signal families

Five families carry state, and each keeps its meaning in every theme. Each family has `fill`, `ink` for text on the fill, `text`, `surface` and `border`. Blocker adds `blocker-mark`, the brighter red of status dots, bars and invalid-field borders, because its fill darkens to carry white ink.

| Family | Meaning | OKLCH hue band |
|---|---|---|
| `interrupt` (ochre) | A human decision waits | 58 to 95, warm amber |
| `done` (emerald) | Merged, ready, healthy | 130 to 175, green |
| `active` (blue) | In flight, keyboard focus, links | 225 to 270, blue |
| `blocker` (vermilion) | Blocked or failing | 350 to 38, red |
| `paused` (violet) | Paused or stalled | 280 to 330, purple |

A color counts as saturated at an OKLCH chroma of 0.06 or more. A family's `fill` and `text` must be saturated and inside its band. Its other parts may be near-neutral, but a saturated one must sit inside the band too. The interrupt and blocker bands stay 20 degrees apart. The interrupt band is reserved: no role outside the interrupt family and `go` may take a saturated color inside it.

### Seeds and contrast

A theme file names two seeds, `canvas` and `accent`, which derive every role in OKLCH, and `colors` overrides single roles. The accent seeds `active` and focus, held inside the active band, and never touches `interrupt`. The interrupt, done, blocker and paused families come from fixed hues solved for contrast on the canvas. A theme that names one mode gets the other generated from its seeds.

Every theme except Dispatch and Workspace passes the contrast gate in `web/src/theme/gate.ts` before it applies:

- 4.5:1 for `text`, `text-2` and `text-3` on each ground surface, `header-text` and `header-muted` on the bar and on its strongest button veil, `header-text` and `header-interrupt` on `header-hover`, `header-interrupt` on the bar and its strongest veil, `code-text` on `code`, each family's `text` on its `surface` and on `canvas`, body `text` on each family's `surface`, each `ink` on its fill, `go-ink` on `go` and `go-hover`, and `canvas` on `active-fill`. A translucent background counts at its worst over each ground it can sit on.
- 3:1 for `border-strong` on `canvas`, `surface` and `surface-raised`, `blocker-mark` on `surface`, and `header-focus` and `brand` on the bar.

The generator aims `text` at 7:1, and falls back to black or white when a solve misses 4.5:1. Dispatch and Workspace keep their exact values, and a test lists their pairs below threshold, so a change to them cannot add one without notice.

### Built-in themes

- **Dispatch**, the default: Nocturnal Station Slate in dark mode, and Architectural Swiss Daylight in light mode, which keeps the dark Railway Navy command bar.
- **Workspace**: the workspace skin's palette.
- **Harbor**, **Graphite**, **Fjord** and **Linen**: built from seeds, each with light and dark.

Each skin defaults to its namesake theme.

### Named Rules

- **The Ochre Interrupt Rule.** Reserve the interrupt family strictly for human-action interrupts and active operational focal points: the Needs you count, the diamond and words that flag a decision in another pane, links to a decision (`Merge?`, `Decide`), `Merge gate` pills, and hot tab counts. The Launch button, dialog confirm buttons and the brand mark are neutral ink in Dispatch, because none of them is something the owner owes. Never spend ochre on decorative chrome, passive labels, completed states or counts that do not count decisions: Initiatives, Issues in progress and PRs in progress keep a neutral count beside their decision flag, and turn red only for a blocker or failure. One exception is named. Needs you tiles (ADR 0037) spend no ochre at rest: amber marks the pane's count badge, and tints a decision only as it arrives. Every theme, Dispatch included, keeps `brand` out of the interrupt band.
- **The Full-Border Framing Rule.** Frame waiting gate cards, blocker alerts, and the all-clear confirmation bar with complete four-sided 1px tinted borders (`interrupt-border`, `blocker-border`, `done-border`) over the family's `surface`. Never use thick one-sided left accent stripes, which break Swiss grid alignment and introduce visual noise. Needs you tiles are the exception (ADR 0037): each sits flat on `surface-raised` with a `border` frame and no tint, and its one filled control, the reply, sits under the ticket number, filled in `text` with `surface-raised` text. A blocker tile stays flat and keeps its triple encoding in its kind line: `Blocker` in `blocker-text` with the warning triangle.
- **The Quiet Health Rule.** Inside a pane body, draw a border only where it separates rows, frames a control, or frames something that needs attention: a tile, an answer, the all-clear strip, and the need, fail, alert and pause pills. Healthy and waiting pills show their mark and word with no outline, a step pill and an epic watcher chip are tint only, and `Advancing` reads in `text-2`. Name a stall or a failure in words and a shape, `Silent 90h` with pause bars or `Worker failed` with a cross, never color alone, and keep an expected wait, such as a ticket waiting on a release, apart from failure.
- **The One Answer Rule.** Each view opens with the answer to its own question, in Glance's large type where the view has a lead: Triage says how many reports wait, Queue says what starts next or why nothing can, Activity says what broke, merged, waits and started since the last look, and whether anything is failing now. Say each fact once on a screen. When every row of a group shares a state, the group header says it and the rows keep only their mark. Work that is idle and healthy folds into one line that counts it.
- **The One Status Rule.** An initiative takes its status, name and reason from the same source in every view (`projectBriefs`). A view never words them for itself.
- **The Motion Says Something Rule.** Every movement answers one question, and the Signals table lists them all. Before adding one, name the fact it carries; if the still page already says it and nothing changed, leave it out. Nothing loops, spins or pulses to look busy. A refresh with the same content moves nothing, a list where more than 12 items change place moves none of them, more than 3 changes at once skip the tint, and a held pane or a row under the pointer or focus stays still. Movement uses the four springs in `web/src/layout/spring.ts`: `fast` for a glyph, `move` for a row, `slow` for a drawer (`move` as it closes) and `tint` for a fade, which never overshoots. What opens with a movement closes with its counterpart ([Opening and closing](#opening-and-closing)). `prefers-reduced-motion` turns all of it off, and nothing is lost, because each signal also has a word or a shape.
- **The Peek Rule.** At rest a row shows what it is, its state and what you can do about it, and its second line, the class `peek-line` inside a `peeks` row, keeps the facts you scan for in quiet grey: the reference, the age, the cause and a failing pull request. Those children carry `data-rest`. The others, such as the worker, its branch and the subject, are the peek. They keep their space, so the title never moves and the page never reflows. A lone element outside that line takes the class `peek`. The peek fades in once the pointer has rested on a row for `300ms`, at once on keyboard focus, and stays up for the neighbours until the pointer has been away for `500ms`. **Show text labels** keeps every line up, and a touch screen reaches the same facts through the inspector. Never put a decision, a consequence, a blocker, a cause or a failure in a peek, and keep the words on a button that acts on the work.
- **The Triple-Encoded Status Rule.** Express every operational state through three simultaneous cues: the family's hue, a distinct geometric shape or icon (diamond for merge gates, warning triangle for blockers, check for ready/merged, play triangle for building workers, clock for review), and explicit uppercase monospace wording. Never rely on color alone. The signal hue bands keep the hue cue true in every theme.

### Signals

One table for what color, shape and movement mean. A new signal gets a row here first, and one signal never means two things.

| Signal | Means |
| --- | --- |
| Amber | You need to act |
| Red | Broken: a failure or a blocker |
| Violet | Stalled or paused |
| Blue | Running, launching or in review |
| Green | Done or ready |
| Ring around a running glyph | Minutes since the last report, read like a clock face: a quarter gone is 15 minutes, an empty ring is an hour or more |
| Ring refills | The worker just reported |
| Glyph rises into place | The state got better |
| Glyph drops into place | The state got worse |
| Tint behind a row, fading over `800ms` | It just changed, in the new state's color: red for a failure or blocker, amber for a decision, green for done, violet for a stall, blue otherwise |
| Tint on a Needs you card, fading over `4s` | It just arrived: amber for a decision, red for a blocker, grey for a report |
| Row slides | Its place changed, or a group above it opened or closed |
| Row fades in | It is new |
| Phone view slides in from the right or left | You went forward or back in the order of the tabs. The line follows the selected view |
| Sheet rises from the phone bar | The board stays in place underneath. Pull the handle down to return to it |
| Phone bar totals | Blockers in red and decisions in amber, as **Needs you** splits them, then initiatives blocked or stalled and workers running across the whole board. With no blocker the first total reads "6 due". A total of zero is left out, except decisions due |
| Mark, number and words beside a pane's count (`1 blocked`, `4 need you`, `2 stalled`) | How many of the pane's rows carry that mark. A row counts once, and a state with no rows has no tally. The phone's section list shows the same tallies |
| Mark, number and refs at the end of the last hour (`3 more waiting`) | What the lane above counts that has no row of its own |
| Dot on the phone section or Menu | New items in that section or an answer waiting in Ask |
| Inspector slides in from the right, with the selected row or card shaded | The inspector shows details for that selection |
| Drawer, sheet, dialog, menu, notice or section goes back the way it came, as the board behind it brightens | You closed it |
| Hover or focus highlights the same ticket across panes | These rows are one piece of work |
| Cells beside the Flow slots count | One per slot: a used slot takes its ticket's state color, in the order of the list; a faint cell is free |
| Branch before a pull request | Open or draft with no check or review running; a clock means one is running |
| A line joins rows in the margin or points from a ticket to its crew | Follow one live change from source to result. The margin line requires CSS anchor positioning and at least two visible stops, all near the left edge. A filled stop marks the destination. A folded ticket names its old and new states. |
| Tile in the Flow slots row | One ticket holding a flow slot, in its state color, with its age. Tickets that need you or are blocked come first. The blue outline marks the one the line below describes |
| Violet `Idle <age>` tile in the Flow slots row | A ticket holding a flow slot with no work past the stall threshold; the longest idle comes first |
| Red dashed frame on the Flow slots row (`N over`) | Flow tickets hold more slots than the flow limit; nothing new launches until the count drops below it |
| Dashed `Open` tile in the Flow slots row, `N free` in green | A free flow slot ready for the next queued issue |
| Dashed `N more in use` tile in the Flow slots row | Slots held by launches or tickets the page cannot name yet |
| Tinted first row in the Flow queue | The issue that starts next: green when a slot is free for it, amber when its launch card waits on you, neutral while it waits for a slot |
| State badge beside a blocker | The blocker holds a flow slot now, and this is its live state |
| Row of cells behind the slots button | One cell per execution slot, in the state color of the ticket that holds it. The words under it name each color with its count. A faint cell is free |
| Crossed-out key | That shortcut is off |
| Menu or panel grows out of a point, and shrinks back to it | It belongs to the row or button at that point |
| Slot marks beside a project | Its occupied flow slots, in the same order as the list above. The outline follows the selected ticket. |
| Branches from an issue | Issues waiting on it. Only the ones with no other known condition count as released when it closes. |
| Dot beside a Triage report | Filed in the last 24 hours |
| Solid glyph | Yours or broken: the amber diamond is a decision and the red triangle is a failure or blocker, the same shape in every pane. Every other state is drawn in outline |
| Weight `650` on a row | The row waits on you or is broken. Healthy rows stay at `500` |
| Verdict line on a decision | What the board can tell before you answer: `Ready to merge`, `Checks still running`, `Your call` |
| Solid green answer | The pull request is ready and its checks pass; a plain answer is your call |
| `?` beside a check | The board does not know it |
| Row of cells under the answers | The initiative: green is done, amber is this decision (red when it is a blocker), solid gray waits on it, faint is the rest |
| Glyph on an answer | Where the work goes: branch is main, pause is on hold, arrow is back to a worker, bin is dropped |
| Token flies from a card to the title bar | Your answer was sent, and that is where the work went |
| Card rises from Up next | The next decision takes the place of the one you answered |
| Four dots on a line in an issue or pull request row | The stages Launch, Build, Review and Merge. Filled dots are behind it, the large dot is where it is, in its state's color, and the stage's word follows. The dot travels the distance the ticket advanced |
| Interactive stage ribbon and Now/Next deck in the inspector | Four clickable/keyboard stage tabs (`Launch`, `Build`, `Review`, `Merge`, or `Blocked`, `Ready queue`, `Launch` on a graph issue): neutral filled dot for a passed stage, green tick only when approval or merge is proven, sliding marker that travels when the ticket advances, over the stage card and a dashed `Before it can merge` deck whose conditions turn to a green tick in place when cleared and fold away once pointer and focus leave |
| `silent` before a row's age | No progress for more than 10 minutes while launching, or an hour while building, in review or merging. It turns to a violet `stalled` with the stall bars once it passes the stall threshold, and the pane's header counts it. Never said of work that waits on you or has failed |
| Glyph and worker count (`9 workers`) before a row's state | Live workers on the ticket, in the lead worker's state |
| Row grows a story under itself | The story belongs to that row: stage, crew, checks, latest message and actions |
| Named lanes over the Activity clock | What happened in the last hour in true time, one lane per kind: `Broken` red triangles, `Merged` green squares, `Waiting` amber diamonds, `Started` blue play triangles. The count beside the name is the number of events. Marks that would touch share one shape with a small number above it. A lane with nothing in it is not drawn. While you use the view no lane appears or goes: a new kind shows as a name and count beside the headline until you leave |
| Line to `Now` in an Activity lane | Still open: it runs from when the question or the blocker was raised. A failure without a card has no line, because the board knows only its latest update. It is brightest where several overlap. A red triangle sits at the latest update, so it matches its row, and a small word over the start of its line says what began there. A merge or a start has no line, because it is over |
| Mark that lands large and settles in an Activity lane | It happened while you were watching |
| `Nothing failing now` beside `Last hour` | No failed ticket, no blocker that is due, no pull request with failing checks, a conflict or changes asked for, no status the board could not refresh, and no latest update that says something failed. Left out while the board is offline or filtered |
| `Queued → Refused in 3h 5m` at the end of an Activity row | The stage the ticket started from, the stage it is at, and how long that took |
| Dashed vertical line across the Activity lanes | When you last visited; everything to its right is new since then |
| Time break between Activity rows | Nothing happened on the board for 15 minutes or more |
| Shape beside a Triage report | Report kind and guessed impact: solid red triangle for a severe broken wording cue or reopened issue, outlined red triangle for broken, outlined blue upward-arrow circle for improvement, muted ring for upkeep or handled |
| Violet age on a Triage report | The report has waited 4 days or more |
| Underline on a word in the Triage focus card | Red underline marks the title word behind a broken impact guess; blue underline marks the term shared with a possibly overlapping active ticket |
| Bracketed group of Triage rows | Reports with similar titles, grouped to review before launching both. The header names the repository, or says they span several |
| Overlap chip on a Triage report | Active ticket(s) in the same repository sharing a title or progress-note term (`ticket +N · term?`, guess only, not confirmed coverage) |
| Row of slot cells above Launch in Triage | Ticket-slot capacity and whether pressing Launch has room to start now (blue open, bright cell is this launch, faint free, red cap full) |
| Row of cells above the models in Launch | One cell for each ticket the board can hold: blue is open now, empty is free, and white (dark in the light theme) is what this launch takes |
| Mark and word on a typed line in Launch | What pressing Launch does with that line: it starts, is open already, is refused, waits to be read, or is held until you fix another line |
| Amber note on a typed line in Launch | It will start, but check this first: it may overlap a running ticket, is blocked, is closed or finished once |
| `At once` on an Ask tile | The board answers this itself, with no thread |
| Pins beside `merged` on a calm board | Merges (green, tall) and launches (blue, short) across the last hour in true time |
| Part tag (`PR 1/2`) and indented `└` row in PRs in progress | Pull requests belonging to the same ticket, distinguished by part and keeping the ticket reference instead of repeating the title |
| Bar with a vertical tick beside a launch model or a pool member | Remaining usage on that instance (green ready, amber at reserve, red over limit), with the tick at its reserve threshold |
| Neutral circle with a horizontal bar beside a Triage report | Closed on GitHub; who closed it and whether it was fixed is unknown |

### Opening and closing

What moves as it opens moves back as it closes: along the same line, to the same edge or point, and usually quicker. `useLeaving` in `web/src/layout/leaving.ts` keeps a closing layer drawn until its transitions end, and `Exits` in `web/src/layout/Exits.tsx` does the same for a layer its parent stops rendering.

- **Closing is over at once.** From the first frame of its exit a layer is inert, carries no dialog or menu role, and holds no focus. Focus, clicks and shortcuts go to the board while the layer is still fading. A modal `<dialog>` closes for real and finishes its exit as a manual popover, so the page behind it is live. It stays above a drawer it hands over to, so Plan work slides off Launch as Launch slides in.
- **Reopening turns it around.** A layer opened again while it leaves reverses from where it is, with its current content. One that starts over on each open, such as Run, Plan work, Full message, a row's menu or the theme editor, opens fresh above the one still leaving.
- **Write entrances as `@starting-style` and transitions.** A keyframe entrance can't be turned around, and it replays when a rule that switched it off no longer applies.
- **Reduced motion skips both ways.** Nothing leaves: the layer is gone on the next paint.

Every interaction on the board that opens and closes, or shows and hides, is in this table. A new one gets a row here.

| Surface | Opens | Closes | Status |
| --- | --- | --- | --- |
| Inspector, Launch and Ask, with their backdrops | Slide in from the right edge | Slide back to the right edge as the backdrop fades | Paired |
| The same drawers on a phone | Rise from the phone bar | Slide back down, from where the finger let go if they were pulled | Paired |
| Work story in the inspector | Unfolds | Folds | Paired |
| Second line of a row (`peek`), and the filter pickers at rest | Fade in under the pointer or focus | Fade out | Paired |
| Decision picked from **Up next** | Trades places with the tile | Trades back when the other one is picked | Paired |
| Chevron on a group, row or section | Turns | Turns back | Paired |
| Selected view's underline, and the phone view that slides in | Moves toward the picked tab | Moves the other way for the tab before it | Paired |
| Settings and Keyboard shortcuts, with their backdrops | Fade in and rise | Fade out and sink | Fixed |
| Run dialog, with its backdrop | Fades in and rises | Fades out and sinks | Fixed |
| Full message, with its backdrop | Fades in, rises and grows a little | Fades out, sinks and shrinks as much | Fixed |
| Plan work, with its backdrop | Slides in from the right edge | Slides back to it | Fixed |
| Rules in Plan work | Drops in under its button | Lifts back up | Fixed |
| Dispatch and Search sheets on a phone, with their backdrops | Rise from the phone bar | Slide back down, from where the finger let go if they were pulled | Fixed |
| Menu in the header, and the menu of a row or card opened with a right click or a long press | Grows out of its button or the pointer | Shrinks back to it | Fixed |
| Routing, capacity, update, skills and version popovers | Grow out of their button | Shrink back to it | Fixed |
| Theme picker and theme editor | Grow out of the Menu button | Shrink back to it. The editor grows as the picker it replaces shrinks | Fixed |
| Options of a filter, and Context | Fade in | Fade out | Fixed |
| Done notice | Drops in from the top | Lifts back up as it fades. The other notices stay | Fixed |
| Expanded group in the graph | Slides down as it fades in | Slides back up as it fades | Fixed |
| Earlier updates of a row, the board log, and the list a lane opens, in Activity | Fade in | Fade out | Fixed |
| Editor of a model in Settings | Rises as it fades in | Sinks as it fades | Fixed |
| Inspector on leaving Focus | Stays where the docked panel was | Stays | Fixed: it slid in again if it was first opened on a narrow window |
| **This launch only** choices in the Launch drawer | Stay put while the drawer moves | Stay put, and fold once the drawer is gone | Fixed: they folded during the slide |
| Sheet reopened with a key while a finger still holds its handle | A key lets go of the handle | Lifting the finger does nothing | Fixed: the sheet closed again |
| Options of a filter on a phone when another filter opens | The next filter's options fade in | Gone at once | Exception: both sit in the flow of the sheet, so two at a time would push the filters around |
| Content of the inspector when another row is picked, and the view under a tab | The new content fades in | The old content is replaced | Exception: a swap has no closed state, and it looks the same in both directions |
| Selected report in Triage | Its details fade in | The old details are replaced | Exception: one report is always open |
| Message in the queue map's focus line | Fades in | The next message replaces it | Exception: a swap |
| Theme editor inside Settings | Replaces the list with no motion | Replaces the editor with no motion | Exception: nothing moves either way |
| Card's **More** menu, answer tooltips and confirmations, settings search results, theme notice, native `<details>` | No motion | No motion | Exception: nothing moves either way |
| Tint on a new or changed row, `Saved` flash, a tick, a ticket picked up in another pane | Plays once | None | Exception: feedback on something that happened, with nothing to undo |
| Glyph that rises or drops, a row that slides, the line that follows a live change | Plays once per change | None | Exception: the opposite change plays its own movement |
| Line that takes the place of a report launched or dismissed in Triage | Slides in from the side | The list closes over it | Exception: it says what you did, then runs out |
| Answer that flies to the title bar, and the bar that drains while **Undo** is offered | Plays once | None | Exception: it shows where the answer went, or time running out |

## Typography

The Inspan board uses strictly zero-dependency system typography so local `inspan` serving renders instantaneously under CSP policies that forbid remote font requests.

- **Display & UI Sans (`--font-sans`):** `system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif`
- **Technical Monospace (`--font-mono`):** `ui-monospace, "SF Mono", "Cascadia Mono", Menlo, Consolas, monospace`
- **Character:** Authoritative Swiss departure-board legibility. Extra-bold tight-tracked headings (`800`, `-0.015em` to `-0.02em`) establish clean vertical landmarks, medium-bold titles (`700`) make human issue and PR descriptions immediately scannable, and uppercase technical monospace locks identifiers, commit SHAs, and status pills into rigid alignment.

### Ink scale

Five sizes and three weights, set as tokens in `web/src/theme/tokens.css`. `web/src/layout/ink.css` snaps the panes onto them, so a pane states a role and not a number.

| Token | Value | Role |
| --- | --- | --- |
| `--fs-micro` | `11px` | Counts inside badges |
| `--fs-meta` | `12px` | References, ages, state words, pills |
| `--fs-text` | `13px` | Controls, summaries, prose |
| `--fs-title` | `14px` | Row titles and base copy |
| `--fs-head` | `16px` | Pane titles, decision titles, the brand |
| `--w-text` | `400` | Metadata and prose |
| `--w-ui` | `500` | Row titles, tabs, buttons, numbers |
| `--w-mark` | `650` | Only what a scan needs: a decision, its answers, broken work, a link to a decision, pane titles |

The lead (`22px`) and Glance's fluid display sizes sit above the scale. Every number is tabular: `body` sets `font-variant-numeric: tabular-nums`.

### Hierarchy

| Role | Font Family | Size | Weight | Line Height | Letter Spacing | Primary Usage |
| --- | --- | --- | --- | --- | --- | --- |
| `headline` | `--font-sans` | `17px` | `800` | `22px` | `-0.015em` | Brand title (`-0.02em`), panel headers, drawer headers |
| `title` | `--font-sans` | `15.5px` | `700` | `1.35` | `0em` | Decision gate headlines, active issue titles (`14.5px` for PR rows) |
| `body` | `--font-sans` | `14px` | `400` | `1.45` | `0em` | Base copy, issue sub-summaries (`13px`), inspector prose (`13.5px`) |
| `label` | `--font-sans` | `13px` | `600` | `1.3` | `0em` | Buttons, navigation tabs (`13.5px`), telemetry strip (`12.5px`), form labels |
| `code` | `--font-mono` | `12px` | `700` | `1.4` | `0.02em` | Reference badges (`#254`, `PR #283`), uppercase status pills (`11px`), raw gate payloads |

### Named Rules

- **The Human-Title-First Rule.** Always lead issue rows, PR ledger entries, decision headlines, and inspector headers with the cleaned human-readable title in bold 14.5px-17px sans-serif rather than raw thread handles or bare issue numbers. Monospace reference badges (#254, PR #283) serve as fixed-width scanning anchors beside the title, never as substitutes for it.
- **The Bold Is A Signal Rule.** Weight `650` marks a decision, its answers, broken work and pane titles. A healthy row, a tab, a button and a count stay at `500` or lighter, so a blurred screen still shows the decisions first and the failures second.
- **The Tabular-Telemetry Rule.** Apply font-variant-numeric: tabular-nums (.num) to every live metric, slot fraction, progress percentage, timestamp, tab counter, and undo countdown so dynamic updates never jitter neighboring columns or shift layout widths.

## Layout

The board is structured as a full-bleed operational shell paired with a `1640px` maximum-width centered workspace (`padding: 20px 24px 40px`, `20px` vertical grid gap).

- **Sticky Command Header (`.topbar`):** Full-width `56px` Railway Navy bar pinned to `top: 0` (`z-index: 40`). Houses the `26x26` railway switch brand mark and `Inspan` title on the left, horizontally scrollable primary view tabs (`Dispatch`, `Triage`, `Queue & graph`, `Activity & Settled`) with one canonical count badge each in the center, and compact utility actions (`Ask`, primary `Launch`, density toggle, theme toggle, keyboard shortcuts) on the right. The selected view has a filled tab and a 3px line facing the content, using `header-focus` on desktop and the active color on phones. The line follows the selection unless reduced motion is on. Within a pane, the selected filter or list has a tinted background and a 2px line. Hot Dispatch counts use the interrupt fill. The mark and title sit under one transparent button (`.ver-btn`, `34px` tall, at least `44x44` under a coarse pointer) that shows the running version: as a tooltip after `2s` of hover, or as a popover at once on a click, a tap, Enter or Space. In Workspace on Dispatch the button is on the sidebar's mark and title instead. It adds no visible text at rest.
- **Live Telemetry & Filter Strip (`.telemetry`)** spans the width below the header (`padding: 7px 24px`, `12.5px` text) with `1px` vertical dividers. It shows connection status and the snapshot time, a clickable capacity summary (`10 workers running · 23 issues in progress · room for 7`), the pool routing popover trigger (`Pool claude: claudeSpare 100%`), the scenario selector and the `220px` `/` live search filter. With flow enabled, the summary says `7 below ticket cap` to distinguish ticket capacity from open flow slots.
- **Automatic updates offer (`.auto-offer`):** A one-time, full-width strip in its own row between the telemetry strip and the panes, on `surface-raised` with `1px` `border` hairlines above and below. It pushes the panes down and covers nothing. A `14px` `700` question, one or two `13px` lines in `text-2`, then one filled button and one outlined button of equal height (`44px` at phone width or under a coarse pointer). An error shows inside the strip in the fail family. It scrolls past `45dvh`, and it uses no interrupt or blocker color because it is not a decision that blocks work.
- **Stacked Dispatch workbench:** Dispatch is a workbench of panes (`.pane`), each with a title bar (`.pane-bar`, a `1px` `border` hairline under it), Collapse and Maximize, and a body that scrolls its own list. The default preset, Stacked Dispatch, stacks Needs you over Initiatives over Issues in progress beside PRs in progress, Issues a little wider. Each pane first gets the height of its first row. Needs you then takes whole rows of tiles while room lasts, and Initiatives shows its whole list when that is at most `320px` tall, or as many whole rows as fit, while the work row keeps `236px`; a longer list fits whole rows up to `168px`. On a window too short for every first row, Needs you gives up room first, down to the answers of its first row, then Initiatives, down to `96px`, which can cut its first row. Classic 3-Column, Split Triage and Glance are the other built-in presets, and a saved preset keeps its own sizes. Glance stacks a compact Needs you over Initiatives: one status line when nothing is due (never "nothing needs you" while loading, offline, stale or filtered), or the line with the total and the top ask in full when work is due, up to 60% of the dock or down to the top ask's answers, with Initiatives taking the rest.
- **Needs you:** When count > 0, tiles fill as many columns at least `340px` wide as the pane fits, at card size and left-aligned when fewer tiles than columns wait. The first four show; Up next lists the next decisions by action, target and age. When count = 0 it collapses into a single-line emerald `All clear` confirmation strip so active work rises into view.
- **Focus:** On a desktop, the Focus button in the Needs you title bar, or `f`, fills Dispatch with Needs you and docks the inspector beside it, the selected decision's details. It never saves a layout, and Escape or Back to overview puts back the exact layout before it. The other panes have Collapse and Maximize only.
- **Still targets:** Needs you, Issues in progress, PRs in progress and Initiatives hold still while in use, each on its own triggers, which the board guide lists: Needs you while a mouse or pen is over it, focus is in it or in a menu or dialog it opened, an answer waits out its Undo, a reply is dictated, for 5 seconds after a touch or scroll in it, or while its list is scrolled away from the top; Issues in progress while the pointer or focus is in it or its list is scrolled away from the top; PRs in progress while the pointer is in its list or on its header buttons, focus is anywhere in it, for a few seconds after a touch or scroll, or while its list is scrolled away from the top; Initiatives on Needs you's pointer, focus, touch and scroll triggers. A held pane keeps its cards, rows and buttons where they are, arrivals wait behind an `N new` button, and held changes land together once the pane is left alone. The one exception is a card you answered from the front row of Needs you: the first decision in Up next takes its place, but only once the pointer moves, never under a resting one, and a click on it is ignored for its first 400 ms. Needs you also never resizes while the pointer or focus is in a pane below it. On a phone, a tap that lands where an answer was just before the header changed height is ignored rather than sent to what moved there.
- **Secondary Workspace Views:** `New Issues` uses a single full-width triage ledger with its actions, reference and age always visible and the filing thread in a peek; `Queue & Graph` leads with a bounded `Up next` summary (the flow slots as one row of tiles with `Plan work` beside them, then the next ready issue or why nothing can start, with the waiting and open run counts as routes; an issue the Flow queue already marks as next is not said twice) that fits the first screen at every size, then stacks the full-width track-grouped dependency map (`270px` DAG cards with click-to-trace blocker/unlock highlighting) and the flow queue; `Activity & Settled` opens with what changed since the last look and uses a `1.3fr / 1fr` split grouping consecutive feed updates per ticket beside settled archives.
- **Density Mode (`data-density`):** Toggled via the header button or `d` shortcut. `comfortable` sets row padding to `16px 20px` (`--pad-row-y: 16px`, `--pad-row-x: 20px`); `compact` tightens row padding to `10px 16px` (`--pad-row-y: 10px`, `--pad-row-x: 16px`) for high-load sessions without shrinking font sizes.
- **Responsive Breakpoints:**
  - `<= 1180px`: Telemetry strip wraps gracefully (`padding: 8px 18px`).
  - `<= 1120px`: `.act-grid` collapses into a single column (`minmax(0, 1fr)`).
  - `<= 820px`: `.topbar` drops `.main-nav` onto a full-width second row (`order: 3`), hides text labels on the update and skills header buttons unless text labels are on, expands DAG cards to `100%`, keeps triage action buttons permanently visible (`opacity: 1`), and tightens workspace padding to `14px`.
  - `<= 720px`, or a short touch screen (the `phone` layout bucket): Dispatch shows one pane at a time, and one bar (`.phone-bar`) at the bottom of the screen replaces the top bar. Its first row reads the whole board: due, blocked, stalled and running. Its second row holds the four view tabs, Search, Launch and Menu. The Dispatch tab names the open section, and tapping it again opens a sheet (`role="tablist"`, `Board sections`) with Glance and each pane's count and flag. Needs you tiles stack one per row, each keeping its decision line and answers. Row Pause and Close are in the long-press menu and in the row's unfolded details.
  - `<= 640px`: Phone layout (`390px` target) abbreviates tab labels (`Issues`, `Graph`, `Activity`), hides secondary telemetry separators and desktop-only shortcut triggers, increases touch targets (`38px` header buttons, `36px` inputs and selects, full-width `38px` primary gate actions), and wraps issue and PR titles cleanly beneath their badges and pills.

## Elevation & Depth

The Inspan board relies on tonal layering and light. A pane has no outline: it sits on `canvas` with a `1px` top highlight and a soft contact shadow (`--lift`), and its title bar is parted from its body by a faint hairline (`--hairline`) with no fill of its own, so a tile inside a pane is one box and not three.

- **Grounded Surfaces (Elevation 0):** The `canvas`, telemetry `strip`, panels on `surface`, group headers and inset bars on `surface-raised`, and decision cards on `interrupt-surface`, `blocker-surface` and `done-surface` sit flush with zero box-shadows, separated cleanly by tonal steps, `1px` hairlines, and `2px` panel header rules.
- **Floating Layers (Elevation 1):** Shadows appear exclusively when an element detaches above the workspace plane - specifically the `360px` pool routing `.popover` (`z-index: 50`), right-edge `.insp` and `.cmp` drawers (`z-index: 60`), native `<dialog>` shortcuts modal, the top-right `.done-dock` confirmations (`z-index: 35`, below the top bar and beneath the drawer scrims; top-center at phone width), and the bottom-center `.tp-toast-dock` theme notices (`z-index: 50`). Floating surfaces carry `--shadow-pop`, a `0 12px 32px` shadow in dark mode and `0 12px 28px` in light mode, in the theme's `shadow-pop` color.
- **Light mode:** White surfaces stand on a blue-gray `canvas`, so depth comes from the ground and a soft shadow instead of outlines. Glyphs, bars and cells use the `--need-mark`, `--fail-mark`, `--done-mark`, `--run-mark` and `--pause-mark` colors. Light mode brightens them from the same text roles and keeps them at 3:1 or better, while words keep the darker role at 4.5:1. They derive from the roles, so a custom theme gets them too.
- **Modal Scrims:** Drawers dim the underlying workspace with `rgba(6, 9, 14, 0.45)` (`.backdrop`, `z-index: 55`), while native modal dialogs use `rgba(6, 9, 14, 0.55)`.

## Shapes

Geometry stays crisp, rectilinear, and engineered for dense information grids.

- **Architectural Corners:** `3px` (`--r-sm`) for compact inline elements (reference badges, status pills, tab counts, keyboard focus outlines); `4px` (`--r-md`) for structural containers and interactive controls (panels, buttons, inputs, decision cards, popovers, dialogs, toasts); `999px` (`--r-pill`) reserved for pill-shaped modifiers where explicitly needed.
- **2px Panel Header Rules:** Every `.panel-head` ends with a `2px solid` bottom rule in `rule`, creating an unmistakable horizontal ledger line across both columns.
- **Iconography:** All icons are inline drawn `16x16` SVGs with `1.7px-2px` strokes (`15px` `.ico` for controls and alerts, `13px` `.ico-sm` for pills and inline links).

## Components

### Buttons
- **Primary (`.btn.primary`, `.hbtn.primary`):** `32px` height, `0 13px` padding (`0 12px` in header), `4px` radius, `go` background, `go-ink` text, `700` weight. Reserved for primary approvals and `Launch`.
- **Secondary (`.btn`, `.hbtn`):** `32px` height, `surface` fill with a `1px solid` `border-strong` frame on the workspace, or a 4% `header-veil` fill with a 28% `header-veil` border inside the command bar.
- **Danger (`.btn.danger`):** `blocker-fill` with `blocker-ink` bold text, used strictly for primary blocker resolutions.
- **Quiet & Small (`.btn.quiet`, `.btn.sm`):** Borderless transparent ghost actions for secondary utilities (`Pause`, `Reply`, `Details`, `Dismiss`); `.sm` tightens height to `28px` with `0 10px` padding and `12px` type.

- **Icon buttons (`.icon-btn`, `IconButton`):** One shared control draws an icon-only action. Its name (the `name` prop, else its `label`) is the accessible name, and it shows as a tooltip above the button on hover (after `300ms`) and at once on keyboard focus, or below it when the scrolling pane's top edge would clip it: `12px` `600` text on `--surface` with a `1px` `--border-strong` edge, `3px` corners and `--shadow-pop`, with any shortcut key in a small monospace `kbd` after it. It is at most `320px` wide and no wider than the clipping pane or viewport, wraps a long name, and aligns to the button's left edge, sliding left only as far as it must to stay inside. The tooltip sits beside the button, not inside it, so a click on it does nothing. Hover and keyboard focus each keep it open, and placement is measured again as the pane scrolls; it hides while the pane has scrolled the button out of view or text labels are on. Escape hides it until hover and focus both end. When the button itself has focus, the tooltip takes that Escape from the board's row and search handlers; anywhere else the key goes on to its usual handler. The **Show text labels** header toggle (`data-labels="on"`, stored as `t3board.labels`) puts the short `label` beside the icon instead, so a card's Reply reads `Reply` while its name and tooltip say which card it answers. While the control it opens is expanded (a menu or a composer), the tooltip stays shut. Issues in progress rows have no icon buttons: Pause, Resume, Close, Retry and Drop are worded buttons in the row's unfolded details. Icon buttons are the top bar's Ask, Launch, Edit layout, density, text labels, theme, layout, Settings and Keyboard shortcuts buttons (`44x44` under a coarse pointer); the Needs you tile's Open full message, open-thread and `⋯` More buttons and the notice dismiss; and the inspector card's Full message. Menus keep their words with a `13px` glyph before each item, and status pills keep their words (the Triple-Encoded Status Rule).

### Status Pills
- `.status-pill` renders as an inline-flex `3px`-radius monospace badge (`11px`, `700`, uppercase, `0.02em` tracking, `2px 8px` padding) combining a `13px` semantic icon, explicit label, tinted surface, and `1px` tinted border across six states: `gate`, `ready`, `running`, `review`, `blocked`, and `merged`.

### Panels
- `.panel` encloses tabular ledgers on `surface` with a `1px solid` `border` and `4px` corners. `.panel-head` locks title (`17px`, `800`) and metadata or `.seg` segmented filters above the `2px` `--rule-top` divider; `.panel-foot-bar` attaches quiet summary strips on `surface-raised`.

### Needs you Tiles & Undo
- Each tile (`article.nc`, ADR 0037) sits flat on `surface-raised` in a neutral `border` frame. Its top line gives the verdict, a mark and a word (`Ready to merge`, `Checks still running`, `Blocker`, `Your call`), and how long it has waited; the oldest card says `Longest wait`. The decision line under it names the exact target with owner and repository, such as `Merge PR acme/storefront#807?` on a `catalog#48` tile, or says what it cannot tell, muted, behind a warning icon (ADR 0058).
- The checks behind the verdict sit above the answers, with what the board does not know said last behind a `?`. The answers follow, the same button each, except that `Merge` is solid green only for a live, answerable `Ready to merge` request. This applies on the card, in its inspector and in the full message. The label wraps inside the button. An answer longer than five lines is cut short; pointing at it or focusing it shows the whole text, and a tap on one shows it and asks before sending. The answers get a height budget, the taller of four rows of one-line answers or one cut-short answer and a row beside it; only a set taller than that, or a short window in Stacked Dispatch, puts the rest behind a `+N` chip that opens them in full. Three answers that each wrap to several lines can pass the budget even in a tall pane. When the board cannot tell the target, the decision line says so and points to Full message. The answers of every tile in a row start level. The title, the ask and the quiet icon row come after.
- Clicking an answer replaces the tile's answer row in place with the reply's words, `Undo` and a DOM-stable `.nc-undo-bar` countdown (`board.undoSecs`, 3 seconds by default; the fill and seconds update without re-rendering or stealing keyboard focus from `Undo`) before the reply goes. An answer that opens the thread is a link, not a reply, and a cut-short answer tapped on a touch screen asks before it sends.
- On `/v2`, each Needs you tile (ADR 0037, ADR 0046) shows an always-on quiet **Open full message** icon button under its ask: the `message` document glyph in a `32x32` square, `ink-secondary` with no fill or border, and at least `44x44` under a coarse pointer. It opens the full-message dialog, and the inspector's card items carry a Full message icon button before Go to card. A tile whose thread T3 can link puts an **Open the thread** icon link beside it (`Open <worker>` when the card names its worker), drawn the same way with the `open` glyph and the same tooltip, as an `<a href>` through `ThreadLink`, so a plain click opens the thread in T3 Code and a modified click falls back to the browser. On a tile kept after its card closed or changed, it turns into a hidden, disabled placeholder that holds its place, as the tile's other icons do.
- When zero decisions wait, Needs you renders `.all-clear` (`done-surface` fill, `done-border` frame, `done-text` ink).

### Issue Groups
- `Issues in progress` groups rows in `.ix-group` items, each opened by a full-width `.ix-hd` header button on `surface-raised`: a chevron, the initiative name, quiet metadata (`run-1 · epic widgets#100`), and a right-aligned tabular tally (`5 tickets · 1 blocked · 3 running · 2/12 done`). Groups with a blocked or failed ticket come first, then groups with another open card, then stalled initiatives, then busy ones, then idle ones. A group with an open card or a failed ticket starts open, and healthy and quiet groups start folded. A header ends with the initiative's status mark and word, with the silent time beside `Stalled` in `ink-secondary`, and a folded one keeps its monospace member keys. `Standalone` work and its one-line fold sit on the receded `--surface-receded` ground, always last.
- An epic watcher leads its group on a faint `active-surface` tint with an `epic watcher · run-1` chip. Sub-issue rows indent beside a `1px` `border-strong` tree rail with low-contrast `of widgets#100` chips on `code`; a nested epic gets a one-line `.tsub` header. A blocked row that holds other work adds a vermilion `Holds 5/6` badge, the only red on a healthy group.
- A ticket split into pull requests reads `Step 3/4` in a blue text pill in both layouts, with the merged count in its tooltip, instead of a station track.
- `PRs in progress` uses the same shape, `.pr-group` items with `.pr-hd` header buttons, in the same initiative order, with a pull request tally (`4 PRs · 1 failing · 1 ready`) on the right. A folded group lists its members as `PR #31 (gizmo#21)`. Each row's parent line is repo-qualified (`ledger#40 · Step 2/3`), never a bare `#40`.
- `Triage` (`newIssues`, `#issues`) takes a `To triage | Unverified | Routed | Closed | All` filter, each button carrying its count (or `matched/total` when filtered), beside a `Kind | Repository | Filing thread | Newest` control (`Kind` only while `decisions.glance` has sorted the reports) and `Show dismissed`. Its `.ni-hd` headers are labels with a count, not toggles, since triage wants every row in view. On a wide pane each has a button to the next group. Routed rows offer Follow work or View PR, ended-coverage or unverified rows offer Review status (with deliberate Relaunch in the inspector only when GitHub confirms current open state and an explicit target), and confirmed closed rows never offer launch. Explicit row selection supports reversible local dismissal with clear scope and partial failure recovery.
- A merge gate asks `Merge?` on the ticket row and the pull request row, and both panes count it in the amber `need you` tally beside every other decision, so the same decision never has two names in two headers.

### Inputs & Filters
- `.search-box` houses a `30px`-tall (`36px` mobile) input with left magnifier icon, `0 28px 0 32px` padding, `active-text` text caret, `/` focus shortcut, and conditional clear button.
- Drawer form controls (`.field input`, `.field textarea`) sit on `canvas` with `border-strong`, `4px` radius, and `2px solid` `active-text` `:focus-visible` outlines.

### Navigation
- `.main-nav` implements WAI-ARIA `role="tablist"` with roving `tabindex` (`ArrowLeft`, `ArrowRight`, `Home`, `End`, plus `1`-`4` shortcuts). Selected tabs lock a `3px` bottom `go` bar and a full-brightness `header-text` label; `.nav-count` badges switch to solid ochre with dark ink when waiting decisions exceed zero.

### Slide-Over Drawers, Popovers & Dialogs
- **Desktop drawers** slide in from the right. The inspector (`.insp`, `540px`) uses the slow spring. Launch and Ask (`.cmp`, `560px`) use the move spring. Both fit within the viewport and slide back on the move spring as the backdrop fades. Closing returns focus to the opener.
- **Routing Popover (`.popover`):** `360px` floating telemetry panel showing pool member share bars (`done-fill` ready, `interrupt-fill` reserve) and a 24-hour picks bar chart (`active-fill` active buckets).
- **Shortcuts Dialog (`<dialog>`):** Centered `440px` modal documenting all single-key dispatch bindings (`1-4`, `/`, `l`, `a`, `t`, `d`, `j/k`, `g i/s/r`, `Enter`/`Space`, `Esc`, `?`).

### Keyboard and Screen Readers
- Four skip links lead the DOM and show on `:focus`: `Skip to Needs you`, `Skip to Initiatives` (hidden until `#p-init` exists), `Skip to Issues in progress` and `Skip to PRs in progress`.
- `j`/`k` walk one roving list at a time, stopping on rows and on the group headers that `#open`, `#prs` and `#nis` carry. `Enter` or `Space` folds a focused header in `#open` or `#prs`, or opens a focused row in the inspector. The Triage headers are labels with no fold, and `x` on a focused Triage row toggles its selection checkbox. `g i`, `g s` and `g r` group Issues in progress by Initiative, State or Repo.
- A polite `aria-live` region announces group-by switches, folds and the inspector opening or closing. When a repaint hides a focused row, focus moves to its group header.
- Every status pill carries its glyph beside its label in both layouts, never color alone.

## Do's and Don'ts

### Do:
- Do lead with the Needs-you interrupt zone when any gate or blocker waits, and collapse it into the single-line emerald all-clear bar when the queue is empty.
- Do pair every semantic color with a distinct icon and an explicit text label so states stay legible under color-vision deficiency and across both themes.
- Do run interactive gate resolutions through the DOM-stable Undo countdown bar so operators can catch accidental clicks before a reply dispatches to a live agent thread.
- Do hold a pane still while it is in use, and let live changes land together once the user moves away.
- Do keep secondary surfaces - Launch/Ask composers, pool routing telemetry, detail inspection, and keyboard shortcuts - inside slide-over drawers, popovers, or dialogs rather than crowding the Dispatch canvas.
- Do use tabular numerals (.num) for all timestamps, PR step ratios, utilization shares, and counters, and system fonts only so strict local CSP headers never block rendering.
- Do honor prefers-reduced-motion: reduce by disabling CSS transitions and animations, and restore focus to the triggering element when closing drawers or dialogs.

### Don't:
- Don't add thick one-sided left border bars to decision cards, issue rows, or alert strips - always use full four-sided 1px borders and tonal surfaces.
- Don't use the interrupt family, Signal Ochre in Dispatch, for decorative highlights, passive tags, or completed items; preserve it exclusively for waiting decisions, active CTAs, and active tab focus. The Dispatch brand mark is the one named exception.
- Don't apply drop shadows to grounded cards, panels, or table rows; reserve --shadow-pop strictly for floating popovers, slide-over drawers, modal dialogs, and toasts.
- Don't import remote web fonts, external icon libraries, or third-party CSS frameworks that break the embedded, self-only serving and production CSP rules.
- Don't duplicate counts or status chips across the top bar, telemetry strip, and panel headers - state each live metric once in its canonical location.
- Don't trap mobile operators with desktop-only hover actions or cramped hit targets - reveal triage buttons permanently below 820px and expand primary controls to 36px-38px below 640px.
