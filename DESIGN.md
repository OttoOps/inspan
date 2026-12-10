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
  go: "#e29524"
  go-hover: "#eba336"
  go-ink: "#170f00"
  series-1: "#7cc4fa"
  series-2: "#f0a46a"
  series-3: "#5fd0c4"
  series-4: "#c99bf0"
  brand: "#e29524"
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

Every architectural surface follows a strict hierarchy of urgency. Waiting human decisions lead the canvas with full-border tinted frames and one-click resolution controls, then collapse into a quiet single-line all-clear strip when zero gates remain. Beneath the interrupt zone, the Initiatives rollup gives each initiative's health and progress, then human-readable active issues grouped by initiative sit on the left while an aligned PR readiness ledger, grouped the same way, tracks open, merge-gated, and recently landed pull requests on the right.

The system defaults to Nocturnal Station Slate for sustained low-glare readability alongside terminal and editor environments, paired with an Architectural Swiss Daylight light toggle that preserves the dark Railway Navy command bar as a constant navigational anchor. Built with zero external runtime dependencies - system sans and tabular monospace typography, inline drawn SVGs, and vanilla CSS custom properties - the interface runs cleanly under strict local CSP constraints across desktop monitors and 390px remote mobile check-ins.

**Key Characteristics:**
- Interrupt-first spatial hierarchy: waiting decision gates command the top of the workspace when present and collapse to a compact emerald confirmation bar when clear.
- Human titles over opaque identifiers: issue numbers and PR badges anchor monospace metadata while real human-readable titles and multi-PR progress chains take primary visual weight.
- Plain-text PR progress: a ticket split into several pull requests reads `Step n/m` in a blue text pill, with the merged count in its tooltip, so the row stays one line of words rather than a drawn track.
- Zero-dependency architectural precision: crisp 3px and 4px corners, 2px structural panel header rules, flat tonal elevation, system neo-grotesque and tabular monospace type, and unified 16x16 inline SVG iconography.
- Dual-theme operational parity: Nocturnal Station Slate default paired with an Architectural Swiss Daylight light mode and a comfortable/compact row density switch.

## Colors

Colors come from a theme laid over a fixed set of roles (ADR 0049). Each role is one CSS custom property on `:root`, named `--theme-<role>`. `web/src/theme/tokens.css` sets the roles for the built-in Dispatch and Workspace themes, a picked theme sets them through the CSSOM, and `web/src/theme/aliases.css` maps the variable names the components read onto the roles. The colors in this file's front matter are the Dispatch theme's dark values, the board's default, and `web/src/theme/builtins.ts` holds every built-in palette in both modes.

### Roles

| Group | Roles | What they paint |
|---|---|---|
| Ground | `canvas`, `strip`, `surface`, `surface-raised`, `surface-hover`, `surface-receded`, `code`, `code-text` | The viewport, the telemetry strip, panels, group headers and inset bars, row hover and selection, the receded Standalone ground, and reference badges with their text |
| Command bar | `header`, `header-border`, `header-text`, `header-muted`, `header-hover` | The sticky top bar, its rule, its labels, and the Workspace skin's hovered and pressed bar buttons |
| Lines | `border`, `border-strong`, `rule`, `track` | Hairlines between panels and rows, frames on buttons, inputs, popovers and drawers, the 2px panel header rule, and the empty track of thin meters |
| Ink | `text`, `text-2`, `text-3` | Titles and values, metadata and summaries, and tertiary timestamps, placeholders and icons |
| Primary action | `go`, `go-hover`, `go-ink` | Launch and approval buttons, the selected tab underline, and hot tab counts |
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

- **The Ochre Interrupt Rule.** Reserve the interrupt family strictly for human-action interrupts and active operational focal points: waiting decision gate cards, primary approval and Launch buttons, active navigation tab underlines, warning count badges, and `Merge gate` pills. Never spend ochre on decorative chrome, passive labels, or completed states. Two exceptions are named. Needs you tiles (ADR 0037) spend no ochre, and amber marks only the pane's count badge. The Dispatch brand mark (ADR 0049) draws its signal stroke in Dispatch's interrupt fill, as it did before themes, so the default look stays pixel for pixel; every other theme keeps `brand` out of the interrupt band.
- **The Full-Border Framing Rule.** Frame waiting gate cards, blocker alerts, and the all-clear confirmation bar with complete four-sided 1px tinted borders (`interrupt-border`, `blocker-border`, `done-border`) over the family's `surface`. Never use thick one-sided left accent stripes, which break Swiss grid alignment and introduce visual noise. Needs you tiles are the exception (ADR 0037): each sits flat on `surface-raised` with a `border` frame and no tint, and its one filled control, the reply, sits under the ticket number, filled in `text` with `surface-raised` text. A blocker tile stays flat and keeps its triple encoding in its kind line: `Blocker` in `blocker-text` with the warning triangle.
- **The Triple-Encoded Status Rule.** Express every operational state through three simultaneous cues: the family's hue, a distinct geometric shape or icon (diamond for merge gates, warning triangle for blockers, check for ready/merged, play triangle for building workers, clock for review), and explicit uppercase monospace wording. Never rely on color alone. The signal hue bands keep the hue cue true in every theme.

## Typography

The Inspan board uses strictly zero-dependency system typography so local `inspan` serving renders instantaneously under CSP policies that forbid remote font requests.

- **Display & UI Sans (`--font-sans`):** `system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif`
- **Technical Monospace (`--font-mono`):** `ui-monospace, "SF Mono", "Cascadia Mono", Menlo, Consolas, monospace`
- **Character:** Authoritative Swiss departure-board legibility. Extra-bold tight-tracked headings (`800`, `-0.015em` to `-0.02em`) establish clean vertical landmarks, medium-bold titles (`700`) make human issue and PR descriptions immediately scannable, and uppercase technical monospace locks identifiers, commit SHAs, and status pills into rigid alignment.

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
- **The Tabular-Telemetry Rule.** Apply font-variant-numeric: tabular-nums (.num) to every live metric, slot fraction, progress percentage, timestamp, tab counter, and 5-second undo countdown so dynamic updates never jitter neighboring columns or shift layout widths.

## Layout

The board is structured as a full-bleed operational shell paired with a `1640px` maximum-width centered workspace (`padding: 20px 24px 40px`, `20px` vertical grid gap).

- **Sticky Command Header (`.topbar`):** Full-width `56px` Railway Navy bar pinned to `top: 0` (`z-index: 40`). Houses the `26x26` railway switch brand mark and `Inspan` title on the left, horizontally scrollable primary view tabs (`Dispatch`, `New Issues`, `Queue & Graph`, `Activity & Settled`) with one canonical count badge each in the center, and compact utility actions (`Ask`, primary `Launch`, density toggle, theme toggle, keyboard shortcuts) on the right.
- **Live Telemetry & Filter Strip (`.telemetry`):** Full-width status rail directly below the header (`padding: 7px 24px`, `12.5px` text) separated by `1px` vertical dividers. Displays connection status and snapshot timestamp, clickable flow-slot utilization (`2 / 2 slots`), landed PR total, an interactive pool routing popover trigger (`Pool claude: claudeSpare 100%`), scenario selector, and the `220px` `/` live search filter.
- **Collapsible Interrupt Zone (`.needs-zone`):** Full-width region at the top of Dispatch. Expands into stacked decision gate cards when count > 0, and collapses into a single-line emerald `All clear` confirmation strip (`padding: 10px 16px`) when count = 0 so active work immediately rises into the top viewport.
- **Two-Column Dispatch Split (`.dispatch-grid`):** Asymmetric `minmax(0, 1.24fr) minmax(0, 1fr)` grid with `24px` column gap (`align-items: start`). The wider left column gives the grouped `Issues in progress` rows room (plus a quiet blocked-queue footer bar when flow blockers exist). The right column holds `PRs in progress` (with an `Active 10 | Merged 1 | All 11` segmented control), grouped like the left column.
- **Secondary Workspace Views:** `New Issues` uses a single full-width triage ledger with reveal-on-hover actions; `Queue & Graph` stacks the flow queue above a full-width track-grouped dependency map (`270px` DAG cards with click-to-trace blocker/unlock highlighting); `Activity & Settled` uses a `1.3fr / 1fr` split grouping consecutive feed updates per ticket beside settled archives.
- **Density Mode (`data-density`):** Toggled via the header button or `d` shortcut. `comfortable` sets row padding to `16px 20px` (`--pad-row-y: 16px`, `--pad-row-x: 20px`); `compact` tightens row padding to `10px 16px` (`--pad-row-y: 10px`, `--pad-row-x: 16px`) for high-load sessions without shrinking font sizes.
- **Responsive Breakpoints:**
  - `<= 1180px`: Telemetry strip wraps gracefully (`padding: 8px 18px`).
  - `<= 1120px`: `.dispatch-grid` and `.act-grid` collapse into a single column (`minmax(0, 1fr)`).
  - `<= 820px`: `.topbar` drops `.main-nav` onto a full-width second row (`order: 3`), hides text labels on the update and skills header buttons unless text labels are on, expands DAG cards to `100%`, keeps triage action buttons permanently visible (`opacity: 1`), and tightens workspace padding to `14px`.
  - `<= 720px`: Phone section bar. A fixed `44px` `#phone-bar` (`role="tablist"`) replaces the view tabs and the Workspace section nav directly below a `48px` header, in both layouts: `All N | Initiatives N | Issues N | PRs N | Graph`, then `New` and `Activity`, scrolling sideways inside the bar when they do not fit. `Issues in progress` is one tap away. `Initiatives` stays hidden until its `#p-init` pane exists. Needs you cards compact to a 2-line question, a 1-line context and one action row with `32px` tap targets, where Reply and Dismiss become labelled icon buttons, so all four fixture cards sit above the fold at `390x844`. `.tk` and `.prow` rows stack onto 2 lines: key and full title, then parent chip, status pill and a right-aligned age. Row Pause and Close stay inline as `44x44` icon buttons, and the long-press menu carries them too.
  - `<= 640px`: Phone layout (`390px` target) abbreviates tab labels (`Issues`, `Graph`, `Activity`), hides secondary telemetry separators and desktop-only shortcut triggers, increases touch targets (`38px` header buttons, `36px` inputs and selects, full-width `38px` primary gate actions), and wraps issue and PR titles cleanly beneath their badges and pills.

## Elevation & Depth

The Inspan board relies on flat architectural tonal layering rather than drop-shadow depth.

- **Grounded Surfaces (Elevation 0):** The `canvas`, telemetry `strip`, panels on `surface`, group headers and inset bars on `surface-raised`, and decision cards on `interrupt-surface`, `blocker-surface` and `done-surface` sit flush with zero box-shadows, separated cleanly by tonal steps, `1px` hairlines, and `2px` panel header rules.
- **Floating Layers (Elevation 1):** Shadows appear exclusively when an element detaches above the workspace plane - specifically the `360px` pool routing `.popover` (`z-index: 50`), `460px` right-edge slide-over `.drawer` overlays (`z-index: 60`), native `<dialog>` shortcuts modal, the top-right `.done-dock` confirmations (`z-index: 35`, below the top bar and beneath the drawer scrims; top-center at phone width), and the bottom-center `.tp-toast-dock` theme notices (`z-index: 50`). Floating surfaces carry `--shadow-pop`, a `0 12px 32px` shadow in dark mode and `0 12px 28px` in light mode, in the theme's `shadow-pop` color.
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

- **Icon buttons (`.icon-btn`, `IconButton`):** One shared control draws an icon-only action. Its name (the `name` prop, else its `label`) is the accessible name, and it shows as a tooltip above the button on hover (after `300ms`) and at once on keyboard focus, or below it when the scrolling pane's top edge would clip it: `12px` `600` text on `--surface` with a `1px` `--border-strong` edge, `3px` corners and `--shadow-pop`, with any shortcut key in a small monospace `kbd` after it. It is at most `320px` wide and no wider than the clipping pane or viewport, wraps a long name, and aligns to the button's left edge, sliding left only as far as it must to stay inside. The tooltip sits beside the button, not inside it, so a click on it does nothing. Hover and keyboard focus each keep it open, and placement is measured again as the pane scrolls; it hides while the pane has scrolled the button out of view or text labels are on. Escape hides it until hover and focus both end. When the button itself has focus, the tooltip takes that Escape from the board's row and search handlers; anywhere else the key goes on to its usual handler. The **Show text labels** header toggle (`data-labels="on"`, stored as `t3board.labels`) puts the short `label` beside the icon instead, so a row's Pause reads `Pause` while its name and tooltip say `Pause widgets#12`. While the control it opens is expanded (a menu or a composer), the tooltip stays shut. Icon buttons are the top bar's Ask, Launch, Edit layout, density, text labels, theme, layout, Settings and Keyboard shortcuts buttons (`44x44` under a coarse pointer); the Issues in progress row's Pause, Resume, Close, Retry and Drop (`24x24`, `ink-secondary`, `44x44` under a coarse pointer); the Needs you tile's Open full message and `⋯` More buttons and the notice dismiss; and the inspector card's Full message. Menus keep their words with a `13px` glyph before each item, and status pills keep their words (the Triple-Encoded Status Rule).

### Status Pills
- `.status-pill` renders as an inline-flex `3px`-radius monospace badge (`11px`, `700`, uppercase, `0.02em` tracking, `2px 8px` padding) combining a `13px` semantic icon, explicit label, tinted surface, and `1px` tinted border across six states: `gate`, `ready`, `running`, `review`, `blocked`, and `merged`.

### Panels
- `.panel` encloses tabular ledgers on `surface` with a `1px solid` `border` and `4px` corners. `.panel-head` locks title (`17px`, `800`) and metadata or `.seg` segmented filters above the `2px` `--rule-top` divider; `.panel-foot-bar` attaches quiet summary strips on `surface-raised`.

### Decision Gate Cards & 5-Second Undo
- `.gate-card` uses a full four-sided `1px` border (`interrupt-border` for gates, `blocker-border` for `.kind-blocker`), `14px 18px` padding, a `28x28` filled icon badge (diamond or warning triangle), human headline, single-line metadata with external PR link, primary option buttons, and quiet `Reply` / `Details` / `Dismiss` triggers.
- Clicking any answer replaces the card body in place with a DOM-stable 5-second `.undo-bar` countdown (`100ms` interval updates on `.undo-fill` and remaining seconds without re-rendering or stealing keyboard focus from the `Undo` button) before committing and emitting a `.toast`.
- On `/v2`, each Needs you tile (ADR 0037, ADR 0046) shows an always-on quiet **Open full message** icon button under its ask: the `message` document glyph in a `32x32` square, `ink-secondary` with no fill or border, and at least `44x44` under a coarse pointer. It opens the full-message dialog, and the inspector's card items carry a Full message icon button before Go to card.
- When zero decisions wait, `.needs-zone` renders `.all-clear` (`done-surface` fill, `done-border` frame, `done-text` ink).

### Issue Groups
- `Issues in progress` groups rows under full-width `.tgroup` header buttons on `surface-raised`: a chevron, the initiative name, quiet metadata (`run-1 · epic widgets#100`), and a right-aligned tabular tally (`5 tickets · 1 blocked · 3 running · 2/12 done`). A folded header keeps its monospace member keys and a violet `Stalled 6h` when the initiative is silent. `Standalone` work and its one-line `.tquiet` fold sit on the receded `--surface-receded` ground, always last.
- An epic watcher leads its group on a faint `active-surface` tint with an `epic watcher · run-1` chip. Sub-issue rows indent beside a `1px` `border-strong` tree rail with low-contrast `of widgets#100` chips on `code`; a nested epic gets a one-line `.tsub` header. A blocked row that holds other work adds a vermilion `Holds 5/6` badge, the only red on a healthy group.
- A ticket split into pull requests reads `Step 3/4` in a blue text pill in both layouts, with the merged count in its tooltip, instead of a station track.
- `PRs in progress` reuses the same `.tgroup` headers in the same initiative order, with a pull request tally (`4 PRs · 1 failing · 1 ready`) on the right. A folded group lists its members as `PR #31 (gizmo#21)`. Each row's parent line is repo-qualified (`ledger#40 · Step 2/3`), never a bare `#40`.
- `New issues` takes a `Repository | Filing thread | Newest` segmented control. Its `.ngroup` headers are plain labels with a count, not toggles, since triage wants every row in view.
- A merge gate reads `Merge gate` everywhere it shows: the card's tag, the ticket row's jump button and the pull request's pill.

### Inputs & Filters
- `.search-box` houses a `30px`-tall (`36px` mobile) input with left magnifier icon, `0 28px 0 32px` padding, `active-text` text caret, `/` focus shortcut, and conditional clear button.
- Drawer form controls (`.field input`, `.field textarea`) sit on `canvas` with `border-strong`, `4px` radius, and `2px solid` `active-text` `:focus-visible` outlines.

### Navigation
- `.main-nav` implements WAI-ARIA `role="tablist"` with roving `tabindex` (`ArrowLeft`, `ArrowRight`, `Home`, `End`, plus `1`-`4` shortcuts). Selected tabs lock a `3px` bottom `go` bar and a full-brightness `header-text` label; `.nav-count` badges switch to solid ochre with dark ink when waiting decisions exceed zero.

### Slide-Over Drawers, Popovers & Dialogs
- **Detail Inspector & Launch/Ask Drawers (`.drawer`):** `460px` (`max-width: 100vw`) right-aligned surfaces sliding in over `200ms` (`cubic-bezier(0.16, 1, 0.3, 1)`), with `surface-raised` headers, scrolling sections, external GitHub/T3 links, and automatic focus return on `Esc` or close.
- **Routing Popover (`.popover`):** `360px` floating telemetry panel showing pool member share bars (`done-fill` ready, `interrupt-fill` reserve) and a 24-hour picks bar chart (`active-fill` active buckets).
- **Shortcuts Dialog (`<dialog>`):** Centered `440px` modal documenting all single-key dispatch bindings (`1-4`, `/`, `l`, `a`, `t`, `d`, `j/k`, `g i/s/r`, `Enter`/`Space`, `Esc`, `?`).

### Keyboard and Screen Readers
- Four skip links lead the DOM and show on `:focus`: `Skip to Needs you`, `Skip to Initiatives` (hidden until `#p-init` exists), `Skip to Issues in progress` and `Skip to PRs in progress`.
- `j`/`k` walk one roving list at a time, stopping on rows and on the group headers that `#open`, `#prs` and `#nis` carry. `Enter` or `Space` folds a focused header in `#open` or `#prs`, or opens a focused row in the inspector. The New issues headers are labels with no fold. `g i`, `g s` and `g r` group Issues in progress by Initiative, State or Repo.
- A polite `aria-live` region announces group-by switches, folds and the inspector opening or closing. When a repaint hides a focused row, focus moves to its group header.
- Every status pill carries its glyph beside its label in both layouts, never color alone.

## Do's and Don'ts

### Do:
- Do lead with the Needs-you interrupt zone when any gate or blocker waits, and collapse it into the single-line emerald all-clear bar when the queue is empty.
- Do pair every semantic color with a distinct icon and an explicit text label so states stay legible under color-vision deficiency and across both themes.
- Do run interactive gate resolutions through the DOM-stable 5-second Undo countdown bar so operators can catch accidental clicks before a reply dispatches to a live agent thread.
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
