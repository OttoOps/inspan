---
status: "superseded by ADR 0091 for a bucket's default preset; the rest stands"
date: 2026-12-02
---

# Bundled board frontend with SQLite layouts

[ADR 0091](0091-open-unset-desktop-layouts-in-glance.md) supersedes the
default preset a bucket falls back to. The rest of this decision stands.

## Context and problem statement

The board is one hand-written file, `src/board.html`: about 15,500 lines of
vanilla JavaScript, CSS and markup that `src/web.rs` serves with
`include_str!`. Three problems have grown out of that shape (epic #540).

- **Fixed panes crush work under load.** Since the Dispatch redesign (#287),
  fixed-viewport pane scrolling (#314) and the Initiatives rollup (#397), the
  landing view has fixed pane heights. With seven Needs-you cards, six
  initiatives, eleven issues and four PRs on screen, Issues and PRs in
  progress share about 250 px. No border can be dragged, most panes cannot be
  collapsed, and no pane can be maximized or moved.
- **One untyped file is a bottleneck.** Parallel agent sessions collide in
  the same file. Imperative DOM patching and ancestor CSS selectors fight any
  layout engine. `tests/all/board.rs` runs the page's scripts in `rquickjs`
  against a fake DOM (`tests/support/board_dom.js`), which has no layout at
  all.
- **Browser-local state does not follow the operator.** Pane preferences in
  `localStorage` stay in one browser on one port. The same person on a
  laptop, a phone over Tailscale, and a second port sees three different
  boards.

`DESIGN.md` rules out external runtime dependencies: no CDN scripts, styles
or fonts, and a strict local CSP. It does not require hand-written JavaScript
or `localStorage`.

## Decision drivers

- Panes resize, collapse, maximize and rearrange, on desktop widths, without
  losing the 390 px phone layout.
- Agents working in parallel touch separate, typed files.
- The API contract between Rust and the page is checked at compile time.
- `inspan` stays a single binary that makes zero external requests at runtime.
- The live board on `/` keeps shipping fixes while the new one is built.
- Layouts persist server-side, per viewport size, with named presets.

## Considered options

Frontend:

1. Keep the single-file vanilla JavaScript `src/board.html` and add a layout
   engine to it.
2. A Rust frontend compiled to WebAssembly (Leptos, Yew or Dioxus), sharing
   the server's types directly.
3. A bundled `web/` single-page app: Vite, TypeScript and React, with
   `dockview` for layout, its API types generated from Rust with `ts-rs`.

Layout persistence:

1. `localStorage` only.
2. SQLite in `store.db`, behind board API routes, with `localStorage` at most
   as a first-paint cache.

## Decision outcome

Chosen: frontend option 3 and persistence option 2.

- **Frontend.** A `web/` workspace built with Vite, TypeScript and React.
  `dockview`'s React wrapper provides border resizing with clamps, uniform
  collapse, maximize in place, and an explicit Edit Layout mode that shows
  drag handles and drop zones only while it is on. Styling stays on CSS
  custom properties and container queries, so both themes and both skins in
  `DESIGN.md` carry over.
- **Types.** `ts-rs` derives on the board API's request and response structs
  write TypeScript definitions into `web/src/api/generated/`. A
  `cargo test` check fails when the generated files drift from the Rust
  structs. The layout payloads this ADR adds are plain serde structs, ready
  for those derives.
- **Persistence.** Layouts live in a `board_layouts` table in `store.db`,
  keyed by kind (`preset` or `bucket`) and id, behind
  `GET /api/board/layouts`, `PUT /api/board/layouts/{id}` and
  `DELETE /api/board/layouts/{id}`. Each viewport bucket (`phone`, `tablet`,
  `desktop`, `ultrawide`) has an active preset and, optionally, its own saved
  dockview document. Presets are the three built-ins, which cannot be changed
  or deleted, and up to 50 named custom ones. Every document carries
  `version: 1`. When a stored document fails to parse, fails validation, or
  carries another version, the read skips it, lists its id in `discarded`,
  and gives its bucket the default preset. The routes cap request bodies at
  260 KiB (413) and layouts at 256 KiB (400).
- **Why a dedicated table.** The epic proposed a `board_layouts` namespace
  in the `kv` table, which backs `execute`'s `mem` store, and `mem.ns(name)`
  accepts any name, so sandboxed code could rewrite what the board renders.
  A dedicated table keeps layouts reachable only through the board's
  authenticated routes.

### Why not the other options

- **Single-file vanilla JavaScript.** It keeps the collision and testing
  problems. A layout engine bolted onto imperative patching still fights the
  ancestor selectors, and a fake DOM can never test real geometry.
- **WebAssembly.** It would share Rust types without a generator, but at a
  cost: a second UI framework that few layout libraries target, no
  `dockview`, a heavier build in every OS leg of CI, slower iteration for
  agents, and a CSP that has to admit `'wasm-unsafe-eval'`. `ts-rs` gives the
  same compile-time contract without those.
- **`localStorage` only.** It does not follow the operator across browsers,
  ports and Tailscale devices, and offers nowhere to keep shared presets.

## CSP and deployment invariants

- CI builds `web/dist/` once and shares it with every Rust OS leg. The Rust
  binary embeds the built assets (`rust-embed` or `include_bytes!`), so
  release archives still hold one executable and nothing else.
- `inspan` serves the new page under a self-only policy:
  `default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'`,
  with `img-src`, `manifest-src`, `base-uri`, `form-action` and
  `frame-ancestors` kept as the current board sets them. No inline script or
  style, no CDN, no remote font.
- Every new route sits behind the same board guard as today: loopback with an
  `Origin` check, or a remote request that passes pairing or Tailscale auth,
  and `X-Inspan-CSRF` on every mutating method.

## Migration

The new UI is built at `/v2` against the existing `/api/*` routes (#543,
#544), so fixes to the live board on `/` are not blocked. Once `/v2` reaches
parity on desktop and a 390 px phone (#545), it takes over `/`, and
`src/board.html` and `tests/support/board_dom.js` are removed.

## Consequences

- Good: panes become resizable and rearrangeable, layouts follow the
  operator, and the API contract is type-checked on both sides.
- Good: board work splits into small typed files that parallel sessions can
  edit apart.
- Bad: contributors who touch the board need Node and a Vite build, and CI
  gains a frontend job.
- Bad: until the cutover, two boards exist, and a change to a board API must
  keep both working.
- Neutral: the built-in presets carry no stored layout. The frontend owns
  their arrangement, and the server stores only custom documents.
