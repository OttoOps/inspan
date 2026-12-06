---
status: accepted
date: 2026-12-05
---

# Serve the web app at the root

## Context and problem statement

ADR 0030 chose a bundled React app in `web/` for the board and served it at
`/v2`, beside the classic page, `src/board.html`, at `/`. Issue #545 ported
the classic page's views, dictation and Settings to the app over eight pull
requests, and the last of them brought `/v2` to parity with a Playwright
suite at three sizes in both themes. Two boards now render the same state and
answer through the same routes, so every board change is built and tested
twice.

The cutover has to settle four things: what `/` serves, what happens to
`/v2` bookmarks and installed shortcuts, how a build that never ran `npm`
behaves, and where the classic page's tests go.

## Decision drivers

- One board to build, test and document.
- Old `/v2` bookmarks and home-screen shortcuts keep working.
- Remote access keeps its guards: the Tailscale and pairing checks, the
  CSRF token, the sign-in screen and its Try again.
- Every release binary and every source install carries the board, with no
  extra step for the person installing it.
- A debug build and `cargo test` keep working without Node.

## Considered options

- Serve the app at `/`, redirect `/v2` to `/`, and delete the classic page
- Serve the app at `/` and keep serving it at `/v2` too
- Keep the classic page at `/` until the app has run at `/v2` longer

## Decision outcome

Chosen: serve the app at `/`, redirect `/v2` to `/`, and delete the classic
page.

- `GET /` serves `web/dist/index.html` with the CSRF token, version and
  layout filled in, under the app's CSP: `script-src 'self'` and
  `style-src 'self'`, with no `'unsafe-inline'`. The hashed files move from
  `/v2/assets/` to `/assets/`, behind the same board guard. Old
  `/v2/assets/` paths answer 404.
- `GET /v2` and `/v2/` answer 308 to `/`, keeping the query, with
  `Cache-Control: no-store`. The browser keeps the fragment, so a `/v2/#queue`
  bookmark opens Queue & Graph. The redirect sits behind the board guard, so
  an unpaired remote browser sees the sign-in screen at either address.
- The sign-in screen and `/pair` lose their `/v2` branches. Open pairing page
  goes to `/pair`, pairing lands on `/`, and the screen tells everyone to scan
  the QR code or open the pairing link.
- The app links the one web manifest, whose `start_url` is `/`, with
  `crossorigin="use-credentials"` so a remote browser fetches it with its
  session.
- `build.rs` builds the app itself in a release-profile build (`--release`,
  `--profile dist`, `cargo install`) when `web/dist/` is missing or stale,
  such as a bundle built for `/v2` before this change, and fails when it
  cannot, so a release binary never ships without the board. A debug build
  treats a stale bundle as missing.
  `INSPAN_REQUIRE_WEB=1` still makes any build refuse to skip it, and
  `INSPAN_REQUIRE_WEB=0` lets a release build skip it, which the chaos and
  fuzz nightlies do. A debug build without `web/dist/` still serves a 503 page
  at `/` that says how to build the app.
- `src/board.html`, its DOM shim and the Rust tests that ran it in QuickJS are
  deleted. Their server assertions move to API-level Rust tests, and the
  app's own Vitest and Playwright suites cover the page.

### Consequences

- Good: there is one board to build, test and document.
- Good: the board's CSP no longer allows inline scripts or styles.
- Good: `/v2` bookmarks and shortcuts land on the same board, at the same
  view.
- Bad: building a release from source needs Node 24 as well as Rust, and its
  first build runs `npm ci`.
- Bad: the classic page's deliberate differences from the app are gone for
  good: the phone All tab, the left nav's per-view entries, and the card
  number as a Show in Tickets button (ADR 0037).
- Neutral: rolling back means installing the previous release. It serves the
  classic page at `/` and the app at `/v2`, and since the redirect is not
  cached, `/v2` serves the app again.

## Pros and cons of the options

### Serve at `/`, redirect `/v2`, delete the classic page

- Good: one board and one address.
- Bad: no fallback page inside the binary if the app has a bug.

### Serve at both `/` and `/v2`

- Good: no redirect.
- Bad: two addresses for one board, and an installed shortcut keeps its old
  scope.

### Keep the classic page at `/` for longer

- Good: a fallback stays one click away.
- Bad: every board change keeps landing twice, and the parity suite has
  already done the comparison a longer run would.

## More information

Issue #545. ADR 0030 chose the app and its build, ADR 0037 its Needs you
tiles, and ADR 0008 the remote board's trust boundary.
