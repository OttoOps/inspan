# Board text

Agents write Markdown, and so do the people who write issue titles and review
comments. The board shows that text in many places, and each place follows one
of the contracts below, so nobody has to read raw `**`, backticks,
`[label](url)` or `[[pr:acme/widgets#81]]`. Read this page before you change
text in `web/src/`, or shorten text for the board in `src/`.

## The contracts

| Contract | Shows | Use |
| --- | --- | --- |
| Inline | Links, bold, italics and code in one line. A ref token becomes a chip. | `<RefText text>` or `mdLine()` with `<Inlines>` |
| Plain | Words only. A link shows its label and a ref token its id. | `plain()` |
| Blocks | Inline, plus lists, headings, tables, quotes and code blocks. | `<Markdown blocks={mdBlocks(text, cut)}>` |
| Approval | Plain, with each link's URL after its label, so a one-time exception hides nothing from the person approving it. A URL from a broken or cut link goes at the end. | `plainWithUrls()` |
| Source | The text as it was written. | None |

These rules hold for every contract but Source:

- Only `http://` and `https://` URLs become links. A link with any other URL
  shows its label.
- A link the server cut shows its label, never a link to half a URL. Pass
  `cut` to `mdBlocks()` when the text was cut. `mdLine()` and `plain()` look
  for the `...` themselves.
- Strip the text before you cut it. `plain(text).slice(0, 80)` is safe, while
  `plain(text.slice(0, 80))` can cut inside a link. The service can't strip
  text it sends as Markdown, so it cuts with the
  [helper below](#text-the-service-shortens).
- Tooltips, `aria-label`, `aria-description`, live regions, notifications and
  button labels are Plain, because none of them can hold a link. A one-time
  exception stays Approval there too.
- The board rewrites some lines before it shows them, to shorten commit hashes
  and name pull requests. The tables below mark these lines as shortened.
  Their links, ref chips and code that holds marks stay. Their bold, italics
  and other code show as plain words. The full message and an expanded update
  show the formatting.
- HTML, strikethrough and backslash escapes aren't part of any contract and
  show as written.
- A bare URL inside bold or italics ends at the first closing mark, as on
  GitHub, so a `*` or `_` in it can drop out. `<https://...>` and
  `[label](url)` keep every character.

`store/plainFields.ts` makes titles, reasons and error messages Plain once,
when a board snapshot, a flow read or an action's reply arrives.
`api/errors.ts` does the same for a refused request. A new server field that
holds one line of someone else's text belongs in that list. Leave a field out
if any place shows it as Inline or Blocks, because its links are gone once the
list strips it.

A dispatched ticket's label holds the first words of the request, so labels go
through `store/plainFields.ts` too. When that changes a label, `rawLabel()`
returns the original. Use it to send the label back to the service, to tell two
tickets apart, or to show a card headline as Inline.

Strip a text once. Plain text can hold marks that came from code, such as the
`__init__` in `` Fix `__init__` ``. A second `plain()`, or an Inline component,
reads those marks as Markdown and drops them.

## Where each contract applies

### Needs you

| Text | Contract |
| --- | --- |
| Card headline (`panes/NeedsYou.tsx`) | Inline |
| Card request and note | Inline, shortened |
| Card headline, when it is the ticket's title | Plain |
| Card tooltip, card label, announcements and the group's shared cause | Plain |
| Answer buttons, menu entries, reply and Discuss labels | Plain. Answers that read the same show their URLs, or their source when those match too. |
| Clarifying question on a reply | Plain |
| A question you asked | Plain |
| The answer to it | Inline |
| One-time exception (`panes/ExceptionDecision.tsx`) | Approval |
| Its action and target as written, when Approval changes them | Source |
| Snooze line and the condition it waits for | Plain |
| Split plan (`panes/SplitSummary.tsx`) | Inline |
| Answer details (`panes/AnswerDetail.tsx`) | Plain |
| Your draft or reply | Source |

### Full message

| Text | Contract |
| --- | --- |
| Heading and what each answer does (`panes/FullMessage.tsx`) | Inline |
| Decision and evidence | Inline, or Inline shortened when they come from the card's request |
| Message body | Blocks |
| A body over 64,000 characters or 2,000 lines | Source, with ref tokens as ids |
| Why a message could not load | Plain |
| Why a loose pull request needs you | Inline |

### Work in progress

| Text | Contract |
| --- | --- |
| Initiative names, health and milestones (`panes/Initiatives.tsx`) | Plain |
| Issue titles, latest note and cause (`panes/IssuesInProgress.tsx`) | Plain |
| Pull request titles (`panes/PrsInProgress.tsx`) | Plain |
| Glance tiles, calm board and hour lanes (`panes/Glance*.tsx`, `panes/Calm.tsx`, `panes/HourLanes.tsx`) | Plain |
| Ref chip name and tooltip (`panes/RefChip.tsx`) | Plain |

### Triage, queue and graph

| Text | Contract |
| --- | --- |
| New issue titles, notes, reasons and filing threads (`panes/NewIssues.tsx`, `panes/SortedTriage.tsx`) | Plain |
| Focused report and its related work (`panes/TriageFocus.tsx`, `panes/TriageLead.tsx`) | Plain |
| Flow queue and its lead, map and path (`panes/Flow*.tsx`, `panes/Queue*.tsx`) | Plain |
| Flow triage proposals (`panes/Triage.tsx`) | Plain |
| Plan and run previews (`panes/PlanWork.tsx`, `graph/RunDialog.tsx`) | Plain |
| Graph nodes, warnings, sync results and selection (`graph/`) | Plain |
| Launch routing (`panes/LaunchRouting.tsx`, `shell/RoutePopover.tsx`) | Plain |

### Activity and finished

| Text | Contract |
| --- | --- |
| Update line (`panes/Activity.tsx`) | Inline, shortened |
| Expanded update | Inline |
| Update tooltip, ticket title and board moves | Plain |
| Finished and settled titles, and questions (`panes/Finished.tsx`) | Plain |
| Answers | Blocks |

### Inspector

| Text | Contract |
| --- | --- |
| Decision: reason and context (`inspector/DecisionPanel.tsx`) | Inline, shortened |
| Decision: question, answers and errors | Plain |
| Decision: one-time exception | Approval |
| Story of a ticket (`inspector/StoryTrack.tsx`) | Inline, shortened |
| Latest message (`inspector/InspectorDrawer.tsx`) | Blocks |
| Note on a new issue (`inspector/IssuePanels.tsx`) | Blocks |
| Titles, notes, blockers, related work and warnings | Plain |
| Requested changes and replies (`inspector/parts.tsx`) | Plain |
| Dependency edits (`inspector/DepEdit.tsx`) | Plain |

### Launch and Ask

| Text | Contract |
| --- | --- |
| Results, clarifying questions, choices and refusals (`launch/Composer.tsx`) | Plain |
| Answers | Blocks |
| Announcements (`launch/ComposerProvider.tsx`) | Plain |
| What you type or dictate (`voice/Voice.tsx`) | Source |
| Why dictation is unavailable or stopped (`voice/dictation.ts`) | Plain |

### Shell, search and settings

| Text | Contract |
| --- | --- |
| Browser notifications (`shell/notify.ts`) | Plain, or Approval for a one-time exception |
| Update, restart and service notices (`shell/ServicePops.tsx`, `shell/AutoUpdateOffer.tsx`) | Plain |
| Capacity and connection popovers (`shell/Telemetry.tsx`) | Plain |
| Tabs, menus, toasts and shortcuts (`shell/`, `layout/`) | Plain |
| Search choices, contexts and announcements (`filter/`) | Plain |
| Workflow lines, warnings, problems and role descriptions (`settings/workflow.ts`) | Plain |
| Model, pool, component, TypeSafe key and Sidepull status and errors (`settings/`) | Plain |
| Setting values and theme names you edit | Source |
| Theme chat replies and recaps, Open VSX extension, palette and pack names and descriptions (`theme/`) | Plain |

Ticket and worker labels are Plain everywhere. Ids and names show as they are:
cards, repositories, branches, logins, paths, GitHub labels, models and threads.

## Text the service shortens

The service sends Markdown, so a cut in the middle of `[label](url)` would
reach the board as a broken link. `src/markdown.rs` shortens text without
cutting inside a link, URL, code span, bold or italic run, or ref token. It
reads Markdown the way `panes/markdown.ts` does.

| Function | Result |
| --- | --- |
| `cut(text, max)` | Up to `max` characters, then `...` |
| `fit(text, max)` | The same, with the `...` inside `max` |
| `clip(text, max)` | One line that ends on a whole word, with a `…` inside `max` |
| `head(text, max)`, `head_words(text, max)` | Up to `max` characters with no mark. `head_words` ends on a whole word. |
| `find(text, patterns)` | The first match outside a link, run, code span or token, for text that ends at a sentence or a phrase |

The text ends before a construct that doesn't fit. When that would throw away
more than half the room, the construct's words stay instead: a link's label, a
run's or code span's text, a ticket or worker token's id, or the host of a URL
that opens the text. Loose marks such as `**` at the end go too, and dots
already there aren't doubled. A URL that fits gets a space before the `...`, so
the board doesn't take it for a cut one. A fenced code block can be cut
anywhere, because the board shows an open fence as code. A closed one gets a
new line before the `...`, so it stays closed.

Every path that shortens this text for the board, or for a list that agents
read, is in this table.

| Text | Path | Limit |
| --- | --- | --- |
| Card headline | `board.rs` `card_text` | 400 |
| The message behind a card, for the Glance layout | `board.rs` `board_state` | 2,000 |
| Update line | `board.rs` `feed` through `flat_head` | 200 |
| A ticket's or worker's latest message | `board.rs` `last_view` through `flat_head` | 140 |
| Note on a message sent straight to the board, or on a moved pull request head | `wf.rs`, `wf_pr.rs` through `flat_head` | 120 |
| Title of a question's or launch line's thread | `board.rs`, `launch_line.rs` through `flat_head` | 50 |
| Label of a dispatched ticket | `board.rs` `dispatch_topic` | Six words or 40 |
| Answer to a question you asked | `board.rs` `ask_view_with` | 1,500 |
| Reason beside a card in an answer from the local model | `ask_local.rs` `reason_of` | 100 |
| Clarifying question on a launch line, and its error | `launch_line.rs` `line_view` | 300 and 200 |
| Flow triage summary and reasons | `flow_triage.rs` `parse_triage_proposal`, `triage_view` | 400 and 240 |
| Theme chat reply | `board_theme_sessions.rs` `shown_reply` | 1,500 |
| Name and description of an Open VSX extension, and theme labels | `theme/openvsx.rs`, `theme/vsix.rs` `clean` | 300 for a description, 128 for the rest |
| Review comment: headline and excerpt | `review_text.rs` `summary`, `github_host.rs` with `clip` | 120 and 240 |
| Title of a finished pull request | `dispatch_history.rs` with `clip` | 240 |
| Failing check names on a loose pull request's card | `reconcile.rs` `failing_names` | 40 each |
| Digest, inbox and child list in `wf` replies | `store.rs` `Message::head` | 90 to 200 |
| Update and note labels, as sent to the classifier | `activity.rs` `prepare_excerpt` | 400 |
| Wait labels, as sent to the classifier | `wait_label.rs` `gate_excerpt` | 200 |
| Asks, reports and ticket names, as sent to the classifier | `board_sense.rs` `whole_excerpt` | 300 |
| Ask, answers and reply in a reply check | `reply_check.rs` `clip` | 300, 120 each and 2,000 |

The board shows only a label for the four classifier rows. The label comes
from a fixed list or from whole words of the excerpt.

A shorter cut means the length no longer tells the board that text is missing.
A card says so with `textCut` and `glanceCut`, and an answer with `answerCut`.
Read those flags rather than the length: a pull request number at the end of
cut text can be half of one.

Before the board names a pull request from cut text, it finds the card's line in
`glanceText`, the longer message behind the card. In a cut message with no action
line, that is the first line, if it starts with the card's own words. When the
line is cut there too, or the card has no longer message, a request with its link
or number missing asks which pull request it means, even if the text names
another one.

These paths don't use the helper:

- `truncate_chars()` is for logs, errors and protocol text: errors from T3,
  model providers and MCP servers, a refused launch, and the list of children
  in an agent's brief. The board shows some of the errors as Plain.
- Text for an agent keeps its own cap: issue bodies in the flow triage prompt,
  the notes and problems of each role in `wf.slots()`, and message bodies in a
  wake. The last two end with the call that returns the rest.
- MCP server names and descriptions, which agents read, keep theirs too.
- Answers, questions and replies that an older version stored can already be cut
  at exactly the limit. The service leaves those as they are, apart from hiding
  the start of a secret at the end, and the board copes with the broken end.

## Tests

`web/src/api/fixtures/markdown-corpus.json` lists the edge cases: links, long
and cut links, unsafe URLs, emphasis, code, broken brackets and ref tokens.
Each case gives its `source`, the `plain` text it reads as, the `links` it may
make and the `refs` it names. Rust tests can read the same file.

- `panes/markdownCorpus.test.tsx` runs every case through the helpers, and
  cuts each one along its length.
- `panes/markdownCuts.test.ts` reads `api/fixtures/markdown-cuts.json`, which
  holds what `markdown::cut` makes of every case at every length. No cut may
  read as a broken link or show a mark the whole text hides.
- `src/markdown/check.rs` runs every case, nested and damaged ones included,
  through the helper. `check::every_cut` does the same for one path, with the
  limit falling at each place in the case.
- `shell/surfaces.test.tsx` puts every case in every pane, the inspector, the
  launch drawer and the whole board, then looks for raw Markdown in the text,
  tooltips, accessible labels and link targets.

When you show new text on the board, add a row here and put the text in the
board state that `surfaces.test.tsx` mounts. When a Rust path shortens it, add
the path to the table above and call `check::every_cut` in its tests. When you
find text that still reads wrong, add a case to the corpus, then run
`INSPAN_WRITE_BINDINGS=1 cargo test --lib the_board_reads_the_same_cuts`.
