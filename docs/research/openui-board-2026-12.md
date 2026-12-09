# OpenUI for the board, December 2026

Evaluation for [#838](https://github.com/OttoOps/inspan/issues/838), an idea
from @alexcfpho: should OpenUI replace or augment the board's frontend? Three
unrelated projects share the name. This note pins down which one the idea
can mean, weighs it against the board's stack (React 19, dockview-react,
Vite, Vitest and Playwright in `web/`, served from the Rust binary), and ends
in a recommendation.

## Summary

- **The candidate is Thesys OpenUI.** It is the only one of the three that
  is a library the board could import: an MIT-licensed generative UI
  framework whose React renderer draws UI that a model writes in its own
  language, OpenUI Lang. wandb/openui is a standalone app that generates UI
  code for a person to copy, and the W3C Open UI Community Group writes
  proposals that browsers implement, so it has nothing to install.
- **The board would gain little.** Its panes are live views over the
  store, with holds, keyboard paths and reply routing written for each one.
  None of them is content a model writes. Where agents do write what the
  board draws, the board already handles it: message bodies become Markdown,
  tables, live chips and reply buttons, and Triage DAG proposals are parsed
  and checked in Rust before the user confirms them. Bodies also reach
  T3 threads as plain text, where OpenUI Lang would not read.
- **The cost is out of proportion to that gain.** Built with the board's
  own Vite config, the renderer adds about 193 KB to the 1.29 MB of
  JavaScript the board serves today, and its stock component library adds
  about 2.7 MB of JavaScript and 357 KB of CSS. The stock components load
  remote images that the board's Content Security Policy blocks, and the
  core package tries to send install telemetry from every `npm ci` unless
  turned off.
- **It could be adopted one pane at a time.** `Renderer` is a plain React
  component, so a pane body or a card could mount it with no rewrite. That
  makes adoption cheap to try, but does not make it worth doing.

**Recommendation: no.** Do not adopt Thesys OpenUI for the board, and do not
adopt wandb/openui. The W3C Open UI work needs no adoption decision,
because its results ship in browsers. The one place it could help, the
hand-positioned row menu, is an ordinary board issue
([Open UI](#the-w3c-open-ui-community-group)).

## Method

I read the board's code at `e4ffcef7` on `main` and built it with
`vite build` to get today's bundle size, measured as the bytes of every
emitted chunk, with each chunk gzipped on its own (level 6) as an estimate
for a proxy that compresses. inspan itself serves the assets uncompressed.
For each candidate I read its
repository, README, LICENSE and package manifests through the GitHub API,
on December 9, 2026. For Thesys OpenUI I also read its docs source in the
same repository, installed `@openuidev/react-lang@1.3.0` and
`@openuidev/react-ui@0.20.3` from npm into a scratch directory with
`--ignore-scripts`. I then built a copy of `web/` with the board's own
Vite config twice: once with a one-component OpenUI renderer imported from
`main.tsx`, and once with the renderer and the stock component library.
Each probe renders only when the URL hash is `#probe`, so the bundler keeps
it in the entry chunk. I also searched the built bundles for the calls
the board's CSP blocks. Browser support comes from MDN's
[browser-compat-data](https://github.com/mdn/browser-compat-data) at
`8285048d`.

**Limits.**

- The probes import OpenUI eagerly. A real trial could load it lazily, as
  the board does for the graph, which moves the cost off the first load
  but leaves it in the binary.
- I did not run the renderer under the board's Content Security Policy in a
  browser. The CSP findings come from reading the bundles for the calls the
  policy blocks, and from the independent review of this note, which
  rendered the components in jsdom.
- Thesys's token and latency comparisons are its own benchmarks. This note
  does not rely on them.

## Which OpenUI

| | Thesys OpenUI | wandb/openui | W3C Open UI |
|---|---|---|---|
| What it is | Generative UI framework: a language, a streaming renderer, component libraries | A web app that turns a prompt into HTML or React code | A W3C Community Group that drafts proposals for HTML, CSS and ARIA |
| Ships as | npm packages (`@openuidev/react-lang` and others) | A Docker image and a Python backend with a React frontend | Proposals, then browser features |
| License | MIT | Apache-2.0 | W3C Software and Document License, W3C CLA for contributions |
| Activity | Commit on 2026-12-09; `react-lang` 1.3.0 on 2026-12-07, 31 releases | Last commit 2026-06-30, no GitHub releases | Commit on 2026-12-08 |

Sources: [thesysdev/openui](https://github.com/thesysdev/openui) and its
[LICENSE](https://github.com/thesysdev/openui/blob/main/LICENSE);
[wandb/openui](https://github.com/wandb/openui) and its
[LICENSE](https://github.com/wandb/openui/blob/main/LICENSE);
[openui/open-ui](https://github.com/openui/open-ui), its
[charter README](https://github.com/openui/open-ui/blob/main/README.md) and
[LICENSE.md](https://github.com/openui/open-ui/blob/main/LICENSE.md).

**wandb/openui is out.** Its README calls it a tool that lets you "describe
UI using your imagination, then see it rendered live", and compares it to
v0: "It's like v0 but open source and not as polished". It runs as its own
server with LLM API keys and produces code for a developer to take away. The
board could not import it, and as a code generator it is one more way to
write the hand-written panes the idea hoped to reduce.

**W3C Open UI is not a dependency.** Its charter says the group is "tasked
with creating recommendations for those working groups, not defining the
standards themselves". What it produces reaches the board through the
browser, with nothing to install. It is covered
[below](#the-w3c-open-ui-community-group).

**Thesys OpenUI is the candidate.** Its README describes "a full-stack,
framework-agnostic Generative UI framework built around a compact,
streaming-first language". You define the components a model may use,
with Zod schemas for their props, generate a system prompt from that library, have the
model write OpenUI Lang, and render it with `Renderer` as it streams. This
is the only reading of "agent-rendered panes" that names a real library, so
the rest of this note evaluates it.

## What the board would gain

**Agent-rendered panes.** The board's panes are not content an agent
writes. Each is a React view over the store with behaviour built for it:
Needs you holds its order while the owner works in it
([`liveEdge.ts`](../../web/src/panes/liveEdge.ts)), rows have keyboard
paths and a row menu ([`RowMenu.tsx`](../../web/src/shell/RowMenu.tsx)),
and a reply goes to exactly one ticket. A model drawing these from a prompt
would lose the guarantees those views exist to give.
[ADR 0037](../adr/0037-quiet-needs-you-tiles-on-v2.md) and the
[stable card layout](stable-card-layout-2026-12.md) survey show how much of
the board's work is getting that behaviour right.

**Agent-written message bodies.** This is where OpenUI fits, and the board
already covers it. Agents write gate, blocker and report bodies with
`wf.send`. The board parses them with its own Markdown subset, pipe tables
included ([`markdown.ts`](../../web/src/panes/markdown.ts)), turns
[board references](../src/board.md) such as `[[pr:widgets#81]]` into live
chips, and makes each quoted answer on an action line, or each entry in
`options`, a reply button ([Reply buttons](../src/board.md#reply-buttons)).
OpenUI would add forms, charts and interactive tables to a body. Most
bodies are read as text somewhere too. A worker's send that wakes its
ticket arrives as a T3 message capped at `bodyCap`
([globals](../src/globals.md)). A send with `wake: false`, other than a
`handoff` or `closed` that wakes the ticket anyway, waits for the ticket's
next digest, which shows the first 120 characters of the latest note. A
body relayed past the ticket to the board leaves a note in that digest with
a 120-character excerpt, which the digest cuts again at 200 characters
including the note's prefix. Each limit counts characters after runs of
whitespace collapse to one space (`relay_up` and `digest_for` in
[`wf.rs`](../../src/wf.rs)). A body in OpenUI Lang (`root = Card(...)`)
reads worse in each place, and each cut can end a program mid-statement.
Every agent that writes bodies would also need the library's generated
prompt in its skills.

**Agent proposals.** Triage DAG asks a read-only agent thread for missing
dependency edges, parents, tracks and priorities. The server parses its
answer into typed changes (`parse_triage_proposal` in
[`flow_triage.rs`](../../src/flow_triage.rs)), and the board shows them as
a diff the user confirms change by change or all at once before anything
reaches GitHub
([board docs](../src/board.md#the-queue--graph-view)). That design keeps
the model's output as data that Rust checks. OpenUI would hand the model
the layout and the buttons too, which this flow has no use for.

**Less hand-written UI per feature.** Only for UI a model writes at run
time. A new board feature still needs its pane, its store slice and its
tests, written by a person or a coding agent. OpenUI does not generate
those.

**Better components.** `@openuidev/react-ui` brings Radix-based charts,
forms, tables and chat layouts. They are built for chat apps, styled by
their own CSS, and sized for a full page, which is roomier than a dockview
pane. The board would take them on as a second design system beside its
own.

## What it would cost

**Bundle size.** The board's build is embedded in the `inspan` binary by
[`build.rs`](../../build.rs). With the board's Vite config, in bytes:

| Build | JS raw | JS gzip (est.) | Entry chunk gzip (est.) | CSS raw |
|---|---:|---:|---:|---:|
| The board today | 1,289,532 | 380,099 | 61,839 | 284,636 |
| Plus `react-lang` and a one-component library | 1,482,676 | 439,222 | 120,973 | 284,636 |
| Plus the stock `react-ui` library and its CSS | 3,999,212 | 1,414,974 | 614,897 | 641,863 |

inspan serves these files uncompressed ([`app.rs`](../../src/web/app.rs)),
so the raw column is what a browser loads from it; the gzip columns
estimate the transfer behind a proxy that compresses each file. The
renderer adds about 193 KB raw (59 KB gzip), 15% more JavaScript than the
board serves today, and imported eagerly it nearly doubles the entry chunk.
The stock component library adds about 2.7 MB raw (1.03 MB gzip), twice
the board's JavaScript, split across 1,669 chunks against the board's 17,
and 357 KB of CSS. Vite could load either
lazily, as the board does for the graph, but the binary carries it either
way.

**Runtime dependencies.** The board has three runtime packages today:
`react`, `react-dom` and `dockview-react`
([`package.json`](../../web/package.json)). The renderer adds `zod` and
three `@openuidev` packages, with `@modelcontextprotocol/sdk` as an
optional peer. The component library brings about 30 more, from Radix,
D3 and TanStack Table to `react-markdown`, KaTeX and a syntax highlighter
([`react-ui` package.json](https://github.com/thesysdev/openui/blob/main/packages/react-ui/package.json)).
Releases come often: `react-lang` shipped 1.2.0, 1.2.1 and 1.3.0 in the
two weeks before this note, and `react-ui` is still 0.x.

**Content Security Policy.** The Rust server sends
`style-src 'self'` with no `'unsafe-inline'`, and `img-src 'self' data:`
([`app.rs`](../../src/web/app.rs), line 12). `react-lang`'s default query
loader calls `document.createElement("style")` to add an `openui-spin`
keyframe, which the policy blocks, so its spinner would not animate. A
trial with static content, or its own `queryLoader`, avoids that call. The
stock library is harder. Its image block renders whatever remote URL the
model writes, and its citations fetch favicons from
`https://www.google.com/s2/favicons`, so the policy blocks both, and the
bundle holds a further runtime `<style>` injection that I did not trace to
a component. Loosening the policy to fit a dependency weakens the board's
defence against injected content, and `.github/SECURITY.md` puts a leak
through the board in scope.

**Offline and self-hosted use.** The renderer makes no network calls of its
own: the only URLs in the `react-lang` probe bundle are documentation links,
and the docs say "Browser calls never send runtime telemetry"
([telemetry](https://github.com/thesysdev/openui/blob/main/docs/content/docs/openui-lang/telemetry.mdx)).
Installing it tries to send data. `@openuidev/lang-core` has a
`postinstall` script, and its docs say "Installation telemetry is on by
default". It attempts to send an installation ID, a project ID derived locally, and version, OS,
CI and Docker facts to a PostHog capture endpoint behind CloudFront, the
`getPostHogConfig` default in the installed `lang-core` 1.3.0.
A failed request does not fail the install, so a blocked network hides
the attempt rather than stopping it. Every `npm ci` that runs lifecycle
scripts would attempt to report: the web jobs in
[`ci.yml`](../../.github/workflows/ci.yml) and
[`release.yml`](../../.github/workflows/release.yml), a release build whose
`build.rs` finds `web/dist` missing or stale and rebuilds it, and each
contributor's install. Each of those would have to set
`OPENUI_TELEMETRY_DISABLED=1` or `DO_NOT_TRACK=1`
(`OPENUI_TELEMETRY_DEBUG=1` also skips the send and prints the payload
instead).

**Licensing.** Thesys OpenUI is MIT, "Copyright (c) 2011-2024 Thesys Inc.",
the same license as inspan. The installed tree for the renderer and
component library is MIT, ISC, BSD, 0BSD and CC0, with one package,
`@ag-ui/core` (a `react-headless` dependency for chat), declaring no
license in its manifest. Licensing does not block adoption.

**Fit with dockview and the panes.** A pane is a `PaneSpec` whose `Body` is
any React component
([`registry.ts`](../../web/src/layout/registry.ts)), so a pane could render
`<Renderer>` without dockview knowing. The renderer has no notion of the
board's holds, row navigation or reply routing, so any pane that mounts it
gives those up inside the rendered area.

**The Rust server boundary.** The server stores and relays message bodies
as text, and the board's API would carry OpenUI Lang unchanged, so the
work sits in the board. Clicks in generated UI arrive as `onAction`
events, and `Query` and `Mutation` statements call whatever functions the
host passes as `toolProvider`, which "run in the browser"
([queries and mutations](https://github.com/thesysdev/openui/blob/main/docs/content/docs/openui-lang/queries-mutations.mdx),
[actions](https://github.com/thesysdev/openui/blob/main/docs/content/docs/openui-lang/actions.mdx)).
The board would have to map each event to an API call. A model-written
button that sends a reply is the wrong-target risk the board's review
guidelines rate P0, so every mapping would need the same checks the reply
buttons carry today.

**Tests.** `Renderer` is a React component, so Vitest with jsdom and the
Playwright suite can render fixed OpenUI Lang strings. What a model writes
varies, so tests would cover the library and the action mapping, and the
prompt would need its own checks.

## Incremental or rewrite

Incremental. Nothing in OpenUI asks the board to give up dockview, Vite or
its panes. One card body, or one new pane, could mount `Renderer` with a
small component library and a hand-written action map. A trial would cost
the bundle and CSP work above, the telemetry opt-out in every install, and
a prompt for every agent that writes bodies. What it buys is forms and
charts in message bodies, which no body agents send today needs.

## The W3C Open UI Community Group

Open UI's proposals have shipped in browsers. The ones that bear on the
board, with first versions from MDN's compatibility data:

| Feature | Chrome | Firefox | Safari |
|---|---:|---:|---:|
| `popover` attribute | 114 | 125 | 17 |
| CSS anchor positioning (`anchor-name`) | 125 | 147 | 26 |
| Invoker commands (`commandfor`) | 135 | 144 | 26.2 |
| Customizable `<select>` (`appearance: base-select`) | 135 | 149, behind a flag | 27 |

The board does not use the `popover` attribute today. Its four dialogs use
`<dialog>` with `showModal()`, which predates the group, and its popovers
are hand-built on shared helpers in
[`popover.tsx`](../../web/src/shell/popover.tsx). Its row menu ([`RowMenu.tsx`](../../web/src/shell/RowMenu.tsx), 337 lines)
places itself with `position: fixed` and its own focus handling
([`rowMenu.css`](../../web/src/shell/rowMenu.css)). A popover anchored to
its row could drop some of that code. That is an ordinary board issue, to
weigh against the menu's ties to the Needs you hold, and it needs no
decision about OpenUI. Customizable `<select>` is not ready to rely on
while Firefox ships it behind a flag.

## Recommendation

**No.** Do not adopt Thesys OpenUI, and close #838 with these findings.

- The board's panes are views with behaviour a model should not redraw.
  Where agents do write what the board shows, message bodies already render
  as rich Markdown and must still read as text in a thread, and Triage DAG
  keeps agent output as typed data that Rust checks.
- The cost is out of proportion: 15% more JavaScript for the renderer
  alone, twice the board's JavaScript for the stock components, which also
  conflict with the board's CSP, install telemetry attempts in every
  `npm ci`, and a
  fast-moving 0.x component library.
- wandb/openui is a standalone app that the board cannot import. W3C Open
  UI needs no adoption step, and a row menu built on `popover` and anchor
  positioning can be filed as a board issue if it is wanted.

If agents later need structured content the reply buttons cannot express,
such as a form with several fields, revisit this with that case in hand.
The better first step then would be a few more body forms in the board's
own Markdown parser, which adds no dependency.
