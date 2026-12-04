# Gate full-message dialog (#604)

Before and after stills of a choice gate's **Full message** dialog, using
the inspan#494 review-loop gate that prompted the issue.

| Still | Board | Message |
| --- | --- | --- |
| `before-prose.png`, `before-prose-full.png` | `main` | the gate as the worker sent it |
| `after-prose.png` | this branch | the same message, unchanged |
| `after-template.png`, `after-template-full.png`, `after-template-full-light.png` | this branch | the same facts in the [gate body shape](../../../../skills/inspan-workflow/gate-bodies.md) |
| `after-template-phone.png` | this branch | the template at 390x844 |

`-full` stills lift the dialog's height cap so the whole body shows in one
image. The others are what the dialog shows first at 1440x1000.

What changed:

- **Renderer.** The old dialog painted the body as one paragraph in a
  `<pre>`, with `**` marks showing and the action line repeated under
  **Asked**. The new one leads with **Your call** (the question and one row
  per answer: its button and what it does), drops the action line from the
  body, and renders the rest as markdown: headings, nested lists, `[x]`
  items, `**Label:** value` grids, code and tables.
- **Template.** A prose gate still gets the answer rows, from its action
  line. The template version adds the question, the at-a-glance grid and
  the evidence table, which no renderer can infer from prose.

## Reproduce

`msgs.py` writes `state.json` (the live replay's state with card `b6`
turned into the inspan#494 gate) and `msgs.json` (both message bodies).
`capture.cjs` opens each card's dialog through Playwright, serving the
message and thread context by route, and saves the stills.

```sh
cap=/tmp/gate-cap; mkdir -p "$cap"
python3 docs/design/board-ux/gate-message/msgs.py docs/design/board-ux/live/state.json "$cap"
cp docs/design/board-ux/gate-message/capture.cjs "$cap"/
git show origin/main:src/board.html > "$cap/before.html"
python3 docs/design/board-ux/live/replay.py "$cap/before.html" "$cap/state.json" 47795 &
python3 docs/design/board-ux/live/replay.py src/board.html "$cap/state.json" 47796 &
node "$cap/capture.cjs" "$PWD/web" docs/design/board-ux/gate-message
```

`capture.cjs` reads `msgs.json` from its own folder, so run the copy in
`$cap`.
