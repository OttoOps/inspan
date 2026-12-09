---
status: accepted
date: 2026-12-09
---

# Adopt a role-based theme model

## Context and problem statement

The board has one palette per skin, hard-coded in `web/src/theme/tokens.css`,
and a `system | dark | light` switch stored per browser in
`web/src/theme/prefs.ts`. Nobody can pick, import or customize a theme, which
is what epic #839 asks for. T3 Code, the harness the board runs beside,
already does all three: a fixed list of color roles, themes as sparse files
with two seeds, VS Code and Open VSX import, an in-app editor, and agent tools
that read and set themes. The research note
[T3 Code theming, December 2026](../research/t3-code-theming-2026-12.md)
reads that system end to end and sets the baseline step counts.

The board cannot take T3 Code's design as it is. The board serves a strict CSP, with `connect-src 'self'`, `script-src 'self'`,
`style-src 'self'` and `img-src 'self' data:`, and loads nothing from outside
its own origin. `DESIGN.md` gives each signal color a meaning, so Signal Ochre
marks only waiting human decisions under the Ochre Interrupt Rule, and
emerald, blue, vermilion and violet mark done, in flight, blocked and paused.
A click on the board answers a live worker, so a stylesheet that moves or
relabels a control can send an answer to the wrong place.

What theme model does the board adopt, which sources can it import in v1,
how does an AI model customize a theme, and where do themes persist?

## Decision drivers

- Out of the box the board looks the same as today, pixel for pixel, with
  Dispatch as the default.
- Status colors keep their meaning in every theme, and every theme a user
  adds stays readable, because the server checks contrast before it stores
  the theme.
- The page makes no request to another origin, and the CSP does not loosen.
- Themes follow the operator across browsers and devices, as layouts do
  under ADR 0030.
- Each core task takes no more steps than in T3 Code. The core tasks are
  switch theme, follow system, import, customize and revert. AI
  customization is the one exception: it adds a click to apply.
- An agent can help, but it changes the board only when the user applies its
  proposal there, and Undo takes the change back.

## Considered options

Theme model:

1. Keep fixed palettes and add more hand-written ones.
2. T3 Code's model as it is: its 61 roles, free status roles, and raw CSS.
3. T3 Code's shape with the board's own roles: two seeds, sparse files,
   light and dark in one theme, checked signal families, and no raw CSS.

Persistence:

1. `localStorage`, as T3 Code does.
2. `store.db` behind board API routes, with the light/dark/system mode kept
   per browser.

Open VSX:

1. Fetch it from the page, as T3 Code does.
2. Proxy it through the Rust server.
3. Leave it out of v1.

AI customization:

1. Let an agent set the active theme directly, as `t3_theme_set` does.
2. Let an agent propose a theme through `execute`. The server validates it
   and the user applies it.

## Decision outcome

Chosen: theme option 3, persistence option 2, Open VSX option 2, AI option 2.

### Theme model

A theme is a sparse JSON file:

```json
{
  "version": 1,
  "name": "Harbor Night",
  "appearance": "dark",
  "canvas": "#0e141b",
  "accent": "#4ea1e8",
  "colors": { "surface": "#131b24" },
  "variants": { "light": { "canvas": "#f5f7f8" } },
  "source": { "kind": "vscode", "label": "Harbor" }
}
```

- **Roles.** The roles are the board's own, named for what they paint, and
  each becomes one CSS custom property on `:root`. They are today's tokens in
  these groups:
  - ground: `canvas`, `strip`, `surface`, `surface-raised`, `surface-hover`,
    `surface-receded`, `code`, `code-text`
  - command bar: `header`, `header-border`, `header-text`, `header-muted`
  - lines: `border`, `border-strong`, `rule`, `track`
  - ink: `text`, `text-2`, `text-3`
  - primary action: `go`, `go-hover`, `go-ink`
  - chart series: `series-1` to `series-4`
  - effects: `shadow-pop`, `flash`

  The components keep reading today's variable names, which one file defines
  from the roles. The model PR also replaces each literal color that pairs
  with a themed role, such as the white ink on the blocker badges in
  `web/src/layout/workbench.css`, with that role's token, so every pair the
  board renders is a pair the contrast check covers.
- **Signal families.** Five role groups carry state: `interrupt` is ochre,
  `done` emerald, `active` blue, `blocker` vermilion and `paused` violet. Each
  has `fill`, `ink` on the fill, `text`, `surface` and `border`. A theme may
  retint a family, but the server and the page refuse a value whose OKLCH hue
  leaves that family's band. The bands are warm amber for `interrupt`, red
  for `blocker`, green for `done`, blue for `active` and purple for `paused`,
  and `interrupt` must stay apart in hue from `blocker`. The interrupt band is
  reserved, so no role outside the `interrupt` family and `go` may take a
  saturated color inside it, and a theme cannot spend ochre on passive text or
  chrome. The model PR moves each decorative use of `--ochre` or `--go`, such
  as the brand mark in `web/src/shell/shell.css`, onto a separate `brand`
  role, which stays out of the interrupt band in every theme a user adds.
  The model PR sets the exact bands and the chroma floor. This keeps the
  Triple-Encoded Status Rule true in every theme and the Ochre Interrupt Rule
  true in every theme a user adds. The `dispatch` built-in keeps today's ochre
  brand mark, which already breaks the Ochre Interrupt Rule; the model PR
  writes it into that rule in `DESIGN.md` as a named exception, beside the
  ADR 0037 one, so the default look stays pixel for pixel.
- **Seeds.** `canvas` and `accent` derive every role in OKLCH, as T3 Code's
  generator does. `accent` seeds `active` and focus and never touches
  `interrupt`. The `interrupt`, `done`, `blocker` and `paused` families come
  from fixed hues solved for contrast on the canvas. `colors` overrides single
  roles, and `variants.light` or `variants.dark` carries the other mode.
- **Contrast.** The gate runs over every text and visible-control pair the
  board renders, which the model PR lists: `text`, `text-2` and `text-3` on
  each surface, `header-text` and `header-muted` on `header`, `code-text` on
  `code`, every family's `text` on its surface and on `canvas`, and every
  `ink` on its fill. Each reaches 4.5:1, and borders meant to be seen reach
  3:1. The generator aims `text` at 7:1 and settles for the best it can reach,
  which on a midtone canvas such as `#777777` is about 4.7:1. When a solve
  misses 4.5:1, the generator falls back to black or white, whichever is
  higher, which on an opaque canvas always reaches at least 4.58:1. An importer
  first moves a failing source color in lightness only, keeping its hue, and
  refuses the import when that cannot pass. The server refuses an override
  that misses, and the refusal names the role, the pair and the ratio. The
  check covers every theme except `dispatch` and `workspace`, which keep
  today's exact values. A test lists their pairs that fall short, such as the
  dark control border on the panel surface at 2.86:1, so a change to the
  built-ins cannot add one without notice.
- **Light and dark.** A theme carries both modes or one. A one-mode theme
  gets the other mode generated from its canvas and accent, so it never
  forces its mode on the user.
- **Built-ins.** `dispatch` is today's Nocturnal Station Slate and Swiss
  Daylight, and stays the default. `workspace` is today's workspace palette. A
  small curated set built from seeds joins them, each with light and dark. A
  skin keeps its layout and defaults to its namesake theme, so nothing changes
  until a user picks a theme, and a picked theme applies under either skin.
- **Reserved ids.** `system`, `light`, `dark`, `t3-code` and every built-in id
  are reserved. Ids match `[a-z0-9][a-z0-9-]{0,47}`, and names are 1 to 48
  characters.
- **No raw CSS and no background images.** A theme sets colors only.

### Where themes persist

- **Library and pick.** The theme library holds the user's imported and
  custom themes. The active pick is one theme, or one per mode. Both live in
  `store.db` behind `GET /api/board/themes`, `PUT /api/board/themes/{id}`,
  `DELETE /api/board/themes/{id}` and `PUT /api/board/theme`. These routes
  follow the layout routes' CSRF and remote-access rules from ADR 0008 and
  ADR 0030. Built-ins live in code, and no route overwrites or deletes them.
- **Mode.** The mode stays per browser in `t3board.theme`, because a phone and
  a desktop can follow different systems.
- **First paint.** The server links the active theme as a same-origin
  stylesheet, `/api/board/theme.css?rev=<n>`, through a placeholder in
  `index.html` like the layout meta. The first frame gets the right colors
  with no inline script and no CSP change. Previews and drafts set the custom
  properties through the CSSOM, which the board already does.
- **Export.** Export writes the same JSON file, and import 5 below reads it
  back, so a theme moves between boards as a file.

### Import sources in v1

1. **VS Code theme JSON**, pasted, chosen or dropped. The page parses it as
   JSONC, which allows comments and trailing commas, and maps it onto the
   board's roles with T3 Code's key table. VS Code's red, yellow and green
   colors go to the signal families only when they fall inside the bands.
2. **Open VSX**, through the Rust server, with
   `GET /api/board/themes/openvsx/search` and
   `POST /api/board/themes/openvsx/install {namespace, name, version}`. The
   server:
   - builds every URL from the fixed `https://open-vsx.org` origin and
     validated names, and takes no URL from the client
   - follows a redirect only to `https://openvsx.eclipsecontent.org`, where
     Open VSX sends its file downloads, and checks every hop against those
     two hosts
   - sets a deadline on every request
   - caps each response body while it streams: 512 KiB for search, 256 KiB
     for a detail or a manifest, and 256 bytes for a checksum
   - keeps T3 Code's limits: a 20 MiB VSIX, 5,000 entries, 100 MiB
     uncompressed, a compression ratio of 200, 256 KiB per file, 40 themes,
     and an include depth of 8
   - keeps T3 Code's license allowlist, `0BSD`, `Apache-2.0`, `BSD-2-Clause`,
     `BSD-3-Clause`, `CC0-1.0`, `ISC`, `MIT`, `MPL-2.0` and `Unlicense`, and at
     install fetches the detail again and checks its license, the fetched
     manifest's and the packaged manifest's against the allowlist and each
     other
   - reads the ZIP in Rust with a capped inflate
   - returns sanitized theme objects for the page to map, with icons as capped
     `data:` PNG, JPEG or WebP and never SVG

   An extension with one palette applies it on install. An extension with
   several, such as a light and a dark flavor family, installs them all and
   then lists them with previews, and the user's pick applies one.
3. **base16 and base24 schemes** from tinted-theming, pasted or chosen, in the
   legacy or the `palette:` form. `base00` maps to `canvas`, `base05` to
   `text`, `base0D` to `accent` and `active`, `base08` to `blocker`, `base0A`
   or `base09` to `interrupt`, `base0B` to `done`, and `base0E` to `paused`.
4. **T3 Code theme files**, pasted or chosen, mapped group by group from T3's
   roles.
5. **Board theme files**, the board's own export format, which round-trips
   with no mapping.

Terminal schemes from Ghostty, iTerm2, Alacritty and Windows Terminal wait,
because they reuse the base16 mapping through four more parsers. shadcn and
tweakcn CSS waits too, because those themes carry no signal color beyond
`--destructive`.

### Follow T3 Code

"Follow T3 Code" is one choice in the theme picker, off until picked. While
it is picked, the server reads `t3_theme_read` on connect, when a board page
loads, and on a timer of its own, so it keeps following when PR
reconciliation is off. It maps a
published T3 theme through the T3 importer, and maps T3's five built-ins from
copies of their palettes kept in the board under T3 Code's MIT notice. The
board follows T3 Code's default theme, which is all `t3_theme_read` reports.
It cannot see a theme someone picked in their own T3 browser, and the picker
says so. Picking Follow T3 Code accepts T3's default as it changes, including
a change an agent makes with `t3_theme_set`. T3 accepts that call from a
full-access client or from a thread with full-access runtime and default
interaction mode, and inspan's `execute` forwards it unless the config's deny
list names it. The followed theme still passes the contrast check. When it
fails, the board keeps its current theme and says why. When it changes, the
board shows a toast with Undo. Each refresh makes two reads: `t3_theme_read`
with no argument for the default's id, then, for a published default,
`t3_theme_read({ themeId })` for its file, which the board uses only when the
second read's `current` still names that id. T3 does not return the `setAt`
it keeps beside the default, so the board can only see a change in what it
reads. Undo keeps Follow on and
skips the theme it just left, by id and a hash of its file, until either one
changes. Setting the same theme again in T3 with nothing changed is
invisible to the board, so the board does not return to it. An empty id
means either no default or T3's stock theme, and the board shows its own
default for both. When T3 cannot be reached, the board keeps what it has.

### AI customization

- `execute` gains `wf.theme.read()` and
  `wf.theme.propose({ theme, basedOn? })`.
  `read` returns the active theme file, the library, the role list, the signal
  bands and the contrast rules. `propose` validates a whole theme file and
  stores it in the library marked as proposed. A refusal names each failing
  role and ratio, so the model can fix the file and propose again without
  seeing the board.
- The theme picker and the theme editor have a "Describe a change" box. It
  sends the request and the current theme to the Ask agent, with the same
  launch and model setting as the header's Ask. The brief tells the agent to
  read the theme, change the file and propose it.
- Every proposal waits in the library as a draft until the user applies it,
  however it arrived. No proposal carries authority of its own, so nothing
  depends on caller metadata such as the `X-T3-Thread` header or the
  `thread` argument, which the loopback MCP endpoint does not authenticate,
  and nothing secret travels in a brief, which any agent with thread-history
  access can read. While a request is open, its box shows the newest valid
  draft as a live preview with Apply and Discard, and names the thread that
  proposed it. Apply is the user's go-ahead: it sets the theme and shows a
  toast whose Undo restores the previous one. A draft that arrives with no
  request open shows as a quiet notice that spends no ochre, and opens no
  decision card.

### Task flows

Selection applies at once, as in T3 Code. The board adds three things T3 Code
lacks. The header theme button opens a picker, and the `t` key still cycles
the mode. Highlighting a theme in the picker previews it. Every apply shows a
toast with Undo.

These are the targets for the parity issue, each at most T3 Code's baseline
in the research note except AI customization, which adds the Apply click on
purpose:

| Task | Steps, at most |
|---|---|
| Switch theme | 2 |
| Follow system | 2 |
| Import a VS Code file | 5 |
| Import from Open VSX, one-palette extension | 5 |
| Import from Open VSX, picking one palette of several | 6 |
| Customize by hand | 5 |
| Customize with AI, from the picker | 3, or 2 with the box already open |
| Revert to the previous theme with Undo | 1 |
| Revert to the default | 2 |

### Consequences

- Good: every theme keeps the board's status meaning, and every theme a user
  imports, follows or gets from an agent passes the same contrast rules.
- Good: themes follow the operator across browsers and devices, as layouts
  do, and the first frame is right without an inline script.
- Good: the page still makes no request to another origin, and Open VSX goes
  through one fixed, validated server route.
- Good: an agent can make a theme, and it reaches the board only through a
  click on Apply or a followed T3 default, each with Undo.
- Bad: customizing with AI takes one more step than in T3 Code, where the
  agent's set applies with no confirm. The Apply click is what keeps an
  agent from changing the board on its own.
- Bad: some imported themes look less like their source. A VS Code theme
  whose error color is orange keeps the board's red for blockers.
- Bad: the server gains a ZIP reader with a capped inflate and an outbound
  route to Open VSX, which runs only when the user searches or installs.
- Bad: the built-ins keep a few sub-threshold pairs that the gate would
  refuse in a user's theme, because the default look stays pixel for pixel.
- Bad: Follow T3 Code cannot follow a theme picked only in T3's browser
  settings, and someone has to update the copied T3 built-in palettes by hand
  when T3 changes them.
- Bad: with no raw CSS, a theme cannot restyle shapes, fonts or spacing. A
  later ADR can revisit that with a design that cannot move or relabel
  controls.
