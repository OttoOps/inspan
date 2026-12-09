# T3 Code theming, December 2026

Survey for [#840](https://github.com/OttoOps/inspan/issues/840), the first
step of the theming epic [#839](https://github.com/OttoOps/inspan/issues/839).
The board has a fixed palette today: Nocturnal Station Slate dark, Swiss
Daylight light, a `system | dark | light` switch and two skins. T3 Code
already lets people pick, import, edit and generate themes. This note reads
T3 Code's theme system end to end, sets the step counts the parity issue
measures against, looks at the other common theme sources, and checks each
piece against the board's own rules. [ADR 0049](../adr/0049-adopt-a-role-based-theme-model.md)
records the decision.

## Summary

- **T3 Code themes are sparse files over a fixed role list.** 61 color roles
  feed 61 CSS custom properties. A theme file carries a name, a base
  appearance, two seeds (`canvas` and `accent`), optional per-role overrides,
  an optional block for the other appearance, and optional raw CSS. A
  generator in OKLCH fills every missing role and aims text at 7:1 and
  other foregrounds at 4.6:1, settling for less where a canvas cannot reach
  them. Nothing checks an explicit override.
- **Selection is per browser; a server can only push a default.** The active
  theme, the light/dark/system mode and a per-mode mix sit in
  `localStorage`. The T3 server keeps a default theme with a timestamp, and
  each client adopts each new default once, then its own picks win.
  Published themes are JSON files in the T3 home's `userdata/themes`.
- **Import is broad and runs in the browser.** VS Code theme JSON comes in
  by paste, file or drop. Open VSX search and install read the VSIX with a
  checksum, ZIP-bomb guards, path checks and a 9-id license allowlist. All of it is a direct `fetch` from the page, which works only
  because T3's CSP allows any `https:` origin.
- **Agents restyle T3 through two MCP tools.** `t3_theme_read` returns the
  catalog, the current default and a guide; `t3_theme_set` publishes a whole
  theme file and switches everyone to it. The guide tells the model it cannot
  see the result.
- **T3's flows are short because selection is instant.** Switching takes 2
  steps, following the system 1 or 2, customizing 5, resetting 2. Import is
  the slow one at 5 or 6, and nothing previews a theme before it is applied.
- **Most of it fits the board.** The role model, the seed generator,
  server-held themes and VS Code import all fit. Free-form CSS does not fit,
  because one click on the board answers a live worker, and a stylesheet that
  hides or relabels a control is a wrong-target risk. Browser-direct Open VSX
  breaks `connect-src 'self'`, so it has to go through the Rust server.
- **base16 is the best second source.** Its 16 slots carry the same meaning
  in every scheme. `base08` is red, `base0A` yellow, `base0B` green, `base0D`
  blue and `base0E` magenta, which gives each of the board's signal colors a
  source slot. The scheme collection is MIT licensed.
- **The board can follow T3 Code's theme only partly.** `t3_theme_read`
  reports T3's server default and published files; it cannot see the theme a person
  picked in their own T3 browser, and it names built-ins by id only.

**Recommendation.** Adopt T3's shape, with a role list, two seeds, sparse
files, and light and dark in one theme, over the board's own roles, where
the five signal families carry state and the server checks them. Store themes and the active pick
in `store.db` beside the layouts, and keep the light/dark/system mode per
browser. Import VS Code JSON, Open VSX through the Rust server, base16, and
T3 Code's own theme files in v1. Let an agent propose a theme through
`execute`, validated by the server and applied only on the user's click.
Offer "Follow T3 Code" as an opt-in theme. Leave out raw CSS and background
images.

## Method

I read T3 Code's public source, `pingdotgg/t3code` at commit `590b24ce` from
9 December 2026, cloned into a scratch directory. Paths below are relative
to that repository. Line references were taken at that commit. I did not run
T3 Code's web app, so the step counts come from reading the components, their
keybindings and their tests. I called `t3_theme_read` once against a live
T3 Code to confirm the agent tool's output shape. I read the board's
`web/src/theme/`, `web/src/shell/TopBar.tsx`, the CSP in `src/web/app.rs`,
`src/store.rs` and `DESIGN.md` at `e4ffcef7`, and the base16 styling guide,
version 0.4.2, from `tinted-theming/home`.

## Data model

### Color roles

`THEME_COLOR_ROLES` (`packages/shared/src/themePalettes.ts:30-92`) lists 61
roles in eight groups: chrome and toolbar (8), surfaces and text (8), accent,
secondary and muted (9), status (9: error, warning and update, each with a
foreground and a surface), chat emphasis (7), code and search (6), sidebar
(8) and terminal (6). Each maps one to one onto a `--app-theme-<kebab>`
custom property (`apps/web/src/themePalette.ts:1687-1749`).

A resolved theme has every role. A theme file needs only both seeds or one
override (`packages/contracts/src/server.ts:1048-1053`). Missing roles come
from `createVividThemeColors(appearance, canvas, accent)`
(`apps/web/src/themePalette.ts:879-1013`), or from the T3 Chat palette when
there are no seeds. The generator works in OKLCH:

- The generator reads direction from the canvas's luminance and ignores the
  declared appearance. Surfaces step lighter on a canvas under 0.179, where
  black and white text tie, and darker above it.
- Surfaces are the canvas moved by fixed lightness steps, tinted by the
  accent's hue.
- `text` is bisected in lightness toward 7:1 on the canvas. When no
  lightness reaches it, the search keeps the end of its range, so a midtone
  canvas such as `#777777` gets at most about 4.7:1
  (`apps/web/src/themePalette.ts:724-748`). Foregrounds on filled surfaces
  aim at 4.6:1, and muted text aims at the stock ratio of 4.705 in light and
  5.082 in dark. These are targets: when one is out of reach, the helper
  returns the color it was given (`apps/web/src/themePalette.ts:1036-1073`),
  and on `#777777` even pure black reaches only 4.69:1.
- Status colors use fixed error and warning hues, solved for contrast on
  their own surfaces (`apps/web/src/themePalette.ts:846-877`).
- Overrides always win over the generated value.

**Only the generator enforces contrast.** An explicit override only
has to parse as a CSS color (`apps/web/src/themePalette.ts:1541-1563`), and
the server checks no contrast at all.

### Light and dark

A theme has a base `appearance` and `colors`, plus an optional
`variants.light` or `variants.dark` for the other mode
(`packages/shared/src/themePalettes.ts:104-116`). All five built-ins carry
both. A one-mode theme forces its own mode, even when the system wants the
other. The mode is stored apart from the theme, in `t3code:theme`,
`t3code:theme-appearance-mode`, and `t3code:theme-halves:v1`, a mix that
lets light come from one theme and dark from another
(`apps/web/src/hooks/useTheme.ts:41`, `apps/web/src/themePalette.ts:49-53`).
Following the system is a `matchMedia` listener.

### Built-ins, reserved ids and collections

The built-ins are `t3-chat`, `grove`, `ocean`, `ember` and `iris`; the stock
look is `t3-code`. Reserved ids are `system`, `light`, `dark`, the built-ins
and five legacy aliases (`packages/shared/src/themePalettes.ts:7-24`). Every
layer refuses them, and lookup runs built-in, then the user's own themes,
then published themes, so a pushed theme can never shadow either. Ids match
`[a-z0-9][a-z0-9-]{0,47}`; names are 1 to 48 characters. A `collection`
groups the themes one Open VSX extension installed, so they update and
remove together. `managed: true` marks a theme generated from seeds alone,
which the editor may regenerate.

### Custom CSS and backgrounds

`css` holds up to 100,000 characters and is applied as one constructed
stylesheet after the app's own (`apps/web/src/themeCss.ts:121-142`). Its only
guard is against network fetches: a text check at publish, then a pass over
the parsed rules that strips anything that could load a URL. It does not
restrict selectors, `content:` or positioning. T3 publishes 29 stable hook
selectors for it, and a test fails when one disappears. A separate
background image of up to 16 MB sits beside the theme file.

### Persistence and sync

| Store | Shape | Where |
|---|---|---|
| Built-ins | full definitions | code |
| The user's themes | full definitions, canonical OKLCH | `localStorage["t3code:themes:v1"]`, per browser |
| Published themes | sparse JSON files | `<T3 home>/userdata/themes/<id>.json` on the server |
| Server default | `defaultTheme` and `defaultThemeSetAt` | the server's `settings.json` |
| Active pick and mode | ids and `light`/`dark`/`system` | `localStorage`, per browser |

`apps/server/src/environmentTheme.ts` watches the themes directory and
serves at most 32 files, each up to 616,384 bytes, 2 MiB in all. Publishing
takes a lock file, writes to a staging file and renames it, then re-reads the
catalog and rolls back if the new theme is not served. Changes stream to
clients that opt in. Each client adopts a new server default once per
`theme@setAt` generation; after that, its own picks win
(`apps/web/src/hooks/useDefaultTheme.ts:117-133`). The CLI has
`t3 theme set <id|file>`, `clear` and `show`. Electron gets only the mode,
for its native chrome. Mobile ignores custom and published themes. An inline
boot script in `apps/web/index.html` resolves the theme from `localStorage`
and a hand-copied mini palette before any bundle loads, so the first frame
has the right colors.

## UI

All theme UI is on the web and desktop app. Mobile only picks a mode and a
theme per mode.

- **Settings, Appearance.** `apps/web/src/components/settings/ThemeSettings.tsx`
  shows a Color scheme group of three tiles, each a live `ThemeWireframe` of
  the app in the colors that will apply, with the System tile split light and
  dark. Below it sits a grid of theme cards: T3 Code, the five built-ins, published
  themes, then the user's themes grouped by collection.
- **Theme cards.** A click applies the theme to both modes. Each card has one
  `ThemePreviewCircles` orb per mode; clicking an orb assigns the theme to
  that mode only. Hover icons offer Duplicate on every card and Edit, Export
  and Remove on the user's own. Remove asks first. Built-ins cannot be
  edited. Hovering a card never previews it on the app.
- **ThemeImportDialog.** The "Add a theme" dialog puts `ThemeSearchSection`
  above a drop zone and a JSON textarea. The search section is Open VSX, with
  an autofocused search box, a 350 ms debounce, Popular chips, a sort and
  Install buttons. One pasted or dropped file
  installs and activates on "Add theme"; an Open VSX install or a batch
  installs without activating. An id that exists opens an inline "Already
  installed" panel: Update existing, Keep both, Back, Cancel.
- **ThemeEditorPanel.** The editor is a floating, draggable, resizable,
  non-modal panel that previews the draft over the whole live app. Simple mode has two
  fields, Background and Accent, and regenerates the rest. Advanced mode has
  22 color families in five groups with a filter box. An Inspect mode lets
  you click any element to jump to the role that paints it, and a usage
  spotlight outlines every element a role paints. A new theme saves only the
  current mode. Closing discards the draft without asking.
- **Command palette.** `apps/web/src/components/CommandPaletteThemeItems.tsx`
  adds three items. Change theme, on `mod+alt+a`, lists each theme with its
  orbs. Change appearance, on `mod+alt+shift+a`, cycles System, Light and Dark
  with a toast. Toggle theme editor is on `mod+alt+shift+t`. Root search reaches "Change theme:
  Ocean" directly. Highlighting a row does not preview it.

## Import

### VS Code theme JSON

`apps/web/src/vscodeThemeImport.ts` parses JSONC (comments and trailing
commas; any other error rejects) and routes it to the VS Code mapper when it
has dotted `colors` keys or a `tokenColors` array; native T3 files stay strict
JSON. The paste path ignores `include` chains. The mapper reads about 46
VS Code keys into 34 of the 61 roles, each with a fallback list, and derives
the rest from the canvas and accent:

| T3 role | VS Code keys, in order |
|---|---|
| canvas (required) | `editor.background`, `editorPane.background` |
| accent, focus | `focusBorder`, `button.background`, `textLink.foreground`, `activityBarBadge.background`, `progressBar.background`, `badge.background` |
| text | `editor.foreground`, `foreground` |
| textMuted | `descriptionForeground`, `disabledForeground` |
| surface, surfaceRaised, surfaceOverlay | `editorWidget.background`, `dropdown.background`, `menu.background`, `quickInput.background` |
| border | `panel.border`, `editorGroup.border`, `contrastBorder` |
| input | `input.background`, `input.border` |
| error, warning | `editorError.foreground`, `errorForeground`; `editorWarning.foreground` |
| sidebar, sidebarForeground | `sideBar.background`, `activityBar.background`; `sideBar.foreground` |
| codeBackground | `textCodeBlock.background` |
| terminal roles | `terminal.*`, `terminalCursor.foreground`, `scrollbarSlider.background` |

Translucent `#rrggbbaa` values are blended onto the surface they sit on. An
accent must stand apart from the canvas (1.1:1) and every foreground must
reach 4.5:1, else the derived value, else white or black. Error and warning
keep their hue and move only in lightness until they reach 4.5:1.
`tokenColors` map into 28 syntax token types. Light and dark files whose
names differ only by the word light or dark pair into one theme.

### Open VSX

`apps/web/src/openVsxThemes.ts` searches
`https://open-vsx.org/api/-/search?category=Themes&size=16`, then fetches each
result's detail, manifest and a `HEAD` of its VSIX: up to 49 requests per
search, at most 8 results shown. A result survives only with
`contributes.themes`, a license on the allowlist that matches in the detail
and the manifest, and a VSIX under 20 MiB. Install downloads the VSIX,
checks its SHA-256 against Open VSX's own `.sha256` file, pre-scans the ZIP
central directory by hand, checks every entry path, re-reads
`extension/package.json` from inside the VSIX to match publisher, name,
version and license, resolves `include` chains (depth 8, cycle check, 320
files) and TextMate plists, keeps 47 allowlisted color keys, and maps each
theme as above. One failed theme fails the whole extension.

### Safety limits and license allowlist

| Limit | Value |
|---|---|
| VSIX | 20 MiB, streamed cap |
| ZIP entries | 5,000; ZIP64 refused; ZIP comment stripped |
| Uncompressed total | 100 MiB declared |
| Compression ratio | 200 per entry |
| Any file read from the VSIX | 256 KiB, declared and actual |
| Themes per extension | 40 |
| Include depth, files | 8, 320 |
| Token rules | 2,000 |
| Search and detail timeout | 10 s; installs have none |
| Paste or file | 256 KiB |

Licenses must be one of `0BSD`, `Apache-2.0`, `BSD-2-Clause`,
`BSD-3-Clause`, `CC0-1.0`, `ISC`, `MIT`, `MPL-2.0` or `Unlicense`, exact.
Anything else, SPDX expressions included, drops silently from the results.

License checks run at three points. Search requires the detail's license on
the allowlist and the manifest's license to match it. Install compares the
packaged `extension/package.json` license with the license recorded at
search (`apps/web/src/openVsxThemes.ts:804-806`), but it neither fetches the
detail again nor compares the manifest it fetches at install.

Open VSX answers a file download with a 302 to
`openvsx.eclipsecontent.org`. I saw that on 9 December 2026 for
`dracula-theme.theme-dracula` 2.25.1, and a reviewer saw it for two more
popular theme extensions, so a proxy that pins one host breaks installs.

Gaps a port should not copy:

- The checksum comes from the same origin, so it proves integrity and says
  nothing about authenticity.
- Installs have no timeout.
- Only the first URL is host-checked, so a redirect can go anywhere.
- A missing `content-length` passes the size filter.
- Install trusts the license recorded at search instead of checking a fresh
  detail.

### Where it runs

Every Open VSX request is a `fetch` from the page, and extension icons load
straight from `open-vsx.org`. Nothing in `apps/server` proxies it. The web
app's CSP is only `frame-ancestors 'none'`
(`apps/server/src/http.ts:884-888`); the desktop app allows `connect-src
https:` and `img-src https:` (`apps/desktop/src/electron/ElectronProtocol.ts:86-93`).
Under the board's `connect-src 'self'; img-src 'self' data:` every one of
those requests is blocked. It needs `jszip`, `@noble/hashes`, `jsonc-parser`,
`culori` and the browser's `DOMParser`.

## Agent surface

Two MCP tools (`apps/server/src/mcp/toolkits/theme/tools.ts`):

- `t3_theme_read({ themeId? })`, read-only, returns `{ current, builtIn,
  published: [{ id, name, hasCss, hasBackground }], theme?, themesDir,
  guide }`. `current` is the server default, empty for stock. The guide
  lists every role and the 29 selectors, explains seeds, overrides and CSS,
  and ends: "You cannot see the result. Make small changes, then ask the user
  how it looks."
- `t3_theme_set({ themeId?, theme?, appearance? })` publishes `theme` as
  `themeId`, replacing the whole file, and makes it the server default, or
  switches to an existing id, or sets only the mode. It needs a full-access
  client, or a live calling thread with full-access runtime and default
  interaction mode that does not come through a link paired below full
  access (`apps/server/src/mcp/McpToolAccess.ts:355-390`,
  `apps/server/src/mcp/threadAccess.ts:260-277`,
  `apps/server/src/mcp/linkOrigin.ts:31-35`). A full-access thread in
  plan mode is refused. inspan's own T3 client is full-access, and `execute`
  forwards any T3 tool the config's deny list does not name, which by
  default it does not, so an agent can also reach the tool through inspan.

There is no partial edit and no delete, so a model reads the file, changes it,
and sets it again. The evals (`evals/mcp-tool-use/cases/themes.ndjson`) check
that "restyle T3 Code" reads then sets, that "swap me to dark mode" sets only
the appearance, that a request about the user's own project theme touches
neither tool, and that a wallpaper is copied beside the theme file instead
of embedded in its CSS. The server validates shape and size and never checks contrast.

## Task flows: baseline step counts

These are the numbers the parity issue measures against. A step is one
click, one key chord, one typed query, or one pick in an OS file dialog.
Start: T3 Code's chat view, focus outside the terminal, default keybindings.
Reaching the theme page takes 2 clicks (Settings, then Appearance), because
Settings opens on General.

| Task | T3 fastest path | Steps | T3 settings path | Steps |
|---|---|---|---|---|
| Switch theme (to another built-in) | `mod+alt+a`, click the theme | **2** | Settings, Appearance, click the card | 3 |
| Follow system | `mod+alt+shift+a` cycles System, Light, Dark | **1-2** | Settings, Appearance, System tile | 3 |
| Import from Open VSX | none faster | - | Settings, Appearance, Add theme, type a query or click a chip, Install, click the new card | **6** (7 to update one already installed) |
| Import a VS Code file | none faster | - | Settings, Appearance, Add theme, drop the file, Add theme | **5** (6 with Choose files or paste) |
| Customize (change the accent, keep it) | `mod+alt+shift+t`, type a name, Accent swatch, pick a color, Create theme | **5** | Settings, Appearance, Duplicate, Accent swatch, pick, Create theme | 6 |
| Customize with AI | type the request in an open full-access thread and send; the agent reads and sets the theme, which applies with no confirm | **1** (2 when a new thread has to be opened first) | - | - |
| Revert an unsaved edit | Esc in the editor | **1** | - | - |
| Revert to the default | `mod+alt+a`, Enter | **2** | Settings, Appearance, T3 Code card | 3 |
| Revert to the previous theme | no undo or history; pick it again by name | 2-3 | - | 3 |
| Delete a custom theme | - | - | Settings, Appearance, trash, confirm | 4 |

Notes on the counts:

- The customize path is 5 when the click on Create theme also closes the
  color popover, 6 if the first click only closes it; I did not confirm
  which. Seeded from a built-in such as Ocean, the editor opens in Advanced
  mode, and finding Accent can cost one more step.
- A customized theme covers one mode. A light and dark pair takes a second
  pass with the same name.
- A pasted or dropped one-mode theme is assigned to its own mode only
  (`apps/web/src/components/settings/ThemeSettings.tsx:934`). Importing a
  dark theme while the app shows light changes nothing visible until the
  user switches the mode, which costs one more step.
- An Open VSX extension with several palettes installs them all as one
  collection. A click on the collection's card applies its first light and
  first dark variants, so the 6 steps apply the collection's defaults
  (`apps/web/src/components/settings/ThemeSettings.tsx:494-527`). A specific
  variant is a click on its orb in the fan that opens when the pointer rests
  on the card's light or dark orb, so it also takes 6 clicks when the hover
  is not counted.
- The AI count leaves out the agent's own tool calls and any round of "how
  does it look" that follows. T3's guide tells the model to make small
  changes and ask.
- Neither the palette nor the cards preview a theme before it is applied, so
  comparing themes costs about 2 steps per look.

For comparison, the board today cannot switch themes at all. The
header theme button and the `t` key cycle Dark, Light, System, so following
the system takes 1 step from Light and 2 from Dark; there is no import,
customize or revert beyond cycling back.

## Other theme sources

| Source | Format | Size of the ecosystem | Maps onto the board's roles | License picture |
|---|---|---|---|---|
| base16 / base24 (tinted-theming) | flat YAML, 16 (base24: 24) hex slots, legacy or `palette:` form, `variant: dark|light` | hundreds of schemes in `tinted-theming/schemes`, one-to-one with many editor and terminal themes | **cleanly**: `base00` canvas, `base01` raised surface, `base02` selection, `base03` muted text, `base05` text, `base08` red to blocker, `base09`/`base0A` orange and yellow to interrupt, `base0B` green to done, `base0D` blue to active, `base0E` magenta to paused | scheme repository MIT |
| Terminal schemes: Ghostty, iTerm2, Alacritty, Windows Terminal | Ghostty `key = value`, iTerm2 XML plist, Alacritty TOML, Windows Terminal JSON; all carry background, foreground, cursor, selection and 16 ANSI colors | very large; `mbadolato/iTerm2-Color-Schemes` ships hundreds in every format | well: the same mapping as base16 through the ANSI red, yellow, green, blue and magenta, with bright black as muted text | the collection's repository declares no single license, and individual schemes come from many authors |
| shadcn/ui and tweakcn | CSS custom properties in `:root` and `.dark` blocks (`--background`, `--card`, `--primary`, `--destructive`, `--border`, `--ring`, `--chart-1`..`5`, ...), often `oklch()` | the default theme format of the shadcn ecosystem; tweakcn generates them, with AI | partly: neutrals and `--destructive` map well, `--primary` is a brand color with no tie to the board's interrupt or active meaning, and there is no success or warning slot | tweakcn is Apache-2.0; exported themes are the user's own |
| T3 Code theme files | the sparse JSON above | the user's own T3 themes and anything an agent published | well: the role names line up group by group | the user's own; T3's built-in palettes are MIT |

base16 is the strongest second source, because every scheme assigns the same meaning
to the same slot, so the board can keep its status semantics without
guessing, and most popular editor and terminal themes have a base16 port.
Terminal schemes would add the same mapping through four more parsers, and
their licensing is mixed, so they can wait. shadcn themes carry no signal
colors beyond `--destructive`, so the board would derive four of its five
families, which makes them a later option for after v1.

## Following T3 Code's theme

The board reaches T3 Code through its MCP connection, so it can call
`t3_theme_read`, a read-only tool. I called it from a T3 thread; inspan's
server calls T3 tools over the same MCP endpoint (`src/t3_http.rs`), so the
board would make the same call. It gets the T3 server's default theme id and, for a published theme, the full
file. Three limits:

- **It sees only the server default.** T3 keeps each
  browser's active theme in that browser's `localStorage`. If someone picks
  Ocean in T3's settings but no default is set, `current` stays empty.
- **Built-ins come as ids.** `t3-chat`, `grove`, `ocean`, `ember` and `iris`
  have no file to read; following them needs their palettes copied into the
  board, under T3 Code's MIT license and its notice.
- **There is no change event for inspan.** T3 streams theme changes to its
  own clients over its WebSocket. inspan would read again on connect, on
  page load and on a timer of its own; the reconcile tick cannot carry it,
  because `reconcileIdleMinutes: 0` turns that tick off (`src/reconcile.rs:330`).

So "Follow T3 Code" is worth offering as one theme choice, labelled for what
it follows (T3 Code's default theme), and falling back to the board's
default when T3 has none, and keeping the last theme when T3 cannot be
reached.

## Fit with the board's rules

| T3 piece | Board rule it meets | Verdict |
|---|---|---|
| Role list, seeds, sparse files, light and dark variants | CSS custom properties are already the board's whole styling layer (`web/src/theme/tokens.css`) | **Adopt**, with the board's own roles |
| Generator and contrast solving | WCAG AA and the Triple-Encoded Status Rule | **Adopt**, and make contrast a gate on every role |
| Status colors as free roles | Ochre Interrupt Rule; emerald, blue, vermilion and violet carry state | **Adapt**: signal families keep their meaning; a theme may retint them only within their hue family and contrast |
| `localStorage` themes and pick | ADR 0030 moved layouts to `store.db` so they follow the operator across browsers | **Adapt**: themes and the pick in `store.db`; the light/dark/system mode stays per browser |
| Inline boot script with a copied mini palette | `script-src 'self'` forbids inline scripts | **Adapt**: the server links the active theme as a same-origin stylesheet, so the first frame is right with no inline script |
| Applying colors | `style-src 'self'` | Fits: the board already sets custom properties through the CSSOM (`web/src/layout/IconButton.tsx:56`), which CSP does not govern |
| Raw `css` and background images | a click answers a live worker; a stylesheet that moves, hides or relabels a control can send an answer to the wrong place | **Skip** |
| VS Code JSON paste and file | no network | **Adopt**, in the page |
| Open VSX from the page | `connect-src 'self'`, `img-src 'self' data:`; no external runtime dependencies in the page | **Adapt**: the Rust server proxies a fixed origin, reads the VSIX, closes T3's gaps, and returns sanitized theme objects |
| `jszip`, `culori`, `jsonc-parser`, `@noble/hashes` | DESIGN.md: zero external runtime dependencies | Replace: ZIP, inflate and SHA-256 in Rust (`sha2` is already a dependency); OKLCH math and a small JSONC reader in the page |
| Agent read and set tools | `execute` is the agent surface; replies to workers go through the user | **Adapt**: read and propose in `execute`, validated by the server, applied on the user's click, with Undo |
| Command palette items | the board has single-key shortcuts and a header theme button | **Adapt**: a theme picker on the header button, keeping `t` |
| No preview before apply, no undo | the board's 5-second undo and toasts | **Improve**: preview on highlight, undo on apply |

## Sources

- T3 Code, `pingdotgg/t3code` at `590b24ce`: `packages/shared/src/themePalettes.ts`,
  `packages/shared/src/themeCss.ts`, `apps/web/src/themePalette.ts`,
  `apps/web/src/themeCss.ts`, `apps/web/src/hooks/useTheme.ts`,
  `apps/web/src/hooks/useDefaultTheme.ts`, `apps/server/src/environmentTheme.ts`,
  `apps/server/src/cli/theme.ts`, `apps/server/src/mcp/toolkits/theme/`,
  `apps/web/src/vscodeThemeImport.ts`, `apps/web/src/openVsxThemes.ts`,
  `apps/web/src/components/settings/Theme*.tsx`,
  `apps/web/src/components/CommandPaletteThemeItems.tsx`,
  `apps/mobile/src/features/settings/appearance/sections/ThemeAppearanceSection.tsx`,
  `evals/mcp-tool-use/cases/themes.ndjson`.
- Base16 Styling Guidelines, version 0.4.2, `tinted-theming/home`, `styling.md`.
- Licenses from the GitHub API: `tinted-theming/schemes` MIT,
  `jnsahaj/tweakcn` Apache-2.0, `mbadolato/iTerm2-Color-Schemes` no single
  license asserted, `pingdotgg/t3code` MIT.
- The board at `e4ffcef7`: `DESIGN.md`, `web/src/theme/`,
  `web/src/shell/TopBar.tsx`, `src/web/app.rs`, `src/store.rs`,
  [ADR 0030](../adr/0030-bundled-board-frontend-with-sqlite-layouts.md).
