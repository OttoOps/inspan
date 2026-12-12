---
status: accepted
date: 2026-12-12
---

# Name the decision target on Needs you tiles

## Context and problem statement

ADR 0037 gave a Needs you tile a top line with the ticket number, its
repository, a kind word and a pill naming the pull request, then the answers,
then the title and the ask. The live-board review in epic #991 found that the
tile still did not say what the answers act on. A pill read `PR #81` with no
repository, so a merge gate in `catalog` for a pull request in `storefront`,
or two tiles for `#5` in two repositories, looked alike. A blocker that named
two pull requests showed no pill at all. On a narrow tile the kind word and
pill could wrap between the number and its repository. Text labels off made
the tile's Full message an unlabelled glyph, against ADR 0046, and its dialog
looked like the inspector. Issue #994 asks every tile to name its exact
target, or say that it cannot, without hover.

## Decision drivers

- Every tile shows a repository-qualified target, or plain uncertainty, at
  every supported width and without hover.
- The target comes only from what the card or board states: the card's
  `prUrl` and `repo`, its ticket and worker, its structured ask and options,
  and links in its text. The board never guesses.
- Reply routing, the answers' equal weight and ADR 0057's wrapping, the
  title, the age, Discuss and the tab order keep working.
- Tiles in a row keep equal heights and start their answers level.

## Considered options

- Qualify the existing pill in the top line.
- Put the target inline at the end of the top line.
- A decision line of its own between the top line and the answers, with the
  pill folded into it.

## Decision outcome

Chosen option: a decision line of its own, because it reads as the question
the answers reply to, keeps the number and repository together, and leaves
the top line one row at every width. Putting the target inline wrapped the
top line on narrow tiles and broke level answers across a row.

The top line keeps the number and repository together and holds only the
kind word after them. The decision line comes next. It opens with a verb for
the card's kind, `Merge …?` for a merge gate, `Launch …?` for a flow card,
`About …` for a report and `Your call on …` for anything else, then names
the target: `PR acme/storefront#807`, `MR gitlab.acme.example/group/gizmo!48`,
or `issue acme/widgets#12` when the card names no change. The host is left
out for github.com and gitlab.com. A pull request with a known URL is the
link that the pill used to be. When the card's worker has a step, the line
ends with `Step n of m`.

The card and its ticket settle a bare number such as `PR #81` first, in this
order: the card's own `prUrl`, then the ticket's worker pull requests with that
number, then the card's `repo`. A pull request the board knows elsewhere only
adds a link once the card or its ticket has settled the target. A short token
such as `gizmo#48` needs the card's own repository or exactly one pull request
on the board to name its owner. A merge gate whose ask links a different pull
request from the one the card merges, worker pull requests that disagree,
answers that choose between different changes, or an issue the card links
beside the ticket's own, make the line uncertain. Issue links on GitHub,
GitLab and Jira compare by the server's issue identity, host, port and path
included. With no change named, the target is the addressed worker's issue,
else the ticket's; a card label counts only when it reads as an issue
reference. When the card has no worker thread, its exact pull request finds
the worker whose step the line shows. An uncertain line is muted, leads with a
warning icon, asks the question it cannot answer, such as `Which one: PR
acme/widgets#152 or PR acme/gizmo#152?`, `Merge PR #81 from which
repository?` or `No target named.`, and ends with `See Full message.`. In each
row, the decision line grows so that the top line and decision line together
match the tallest pair, so the answers still start level.

This ADR also restores ADR 0046's label, so the tile's **Full message** button
shows its word at every text-label setting, and its tooltip is gone. The
Full message dialog opens with a `Full message` eyebrow, so it never reads
as the inspector. It amends ADR 0037's tile anatomy; the quiet frame, the
answers band and ADR 0057's wrapping stand.

### Consequences

- Good: a cross-repository merge, same-number pull requests in two
  repositories and a blocker that names two changes each read differently
  before any click, and the line names the change a reply acts on.
- Good: a tile with no reliable target says so and points to the full
  message.
- Bad: every tile is about 20 px taller. In Stacked Dispatch at 1280 by
  720, a tile with two answers can move its second answer behind `+N` and
  **Preview run** into `⋯`, which ADR 0057 allows for a short window.
- Bad: the labelled Full message takes more of the icon row, so a tile with
  the Top bottleneck badge shortens labels whatever the label setting.

### Confirmation

`web/src/panes/NeedsYou.test.tsx` checks cross-repository merges,
same-number pull requests with exact reply routing, bare numbers qualified by
`repo` or by a worker pull request and disagreeing ones, a board pull request
that never overrides the card, a merge gate whose link and stored pull request
differ, short tokens, written-out and option-named pull requests, a linked
issue beside the ticket's, a worker's own issue, missing and multiple links, a
blocker on a Jira key, a GitLab host, the step by worker and by exact pull
request, a duplicate decision whose consequence shows once and whose exact
answer is sent, and the tab order with focus returning from the dialog.
`web/e2e/needs.spec.ts` checks that every target is visible and unclipped at
1280 by 800 and on a phone, the routed reply URL, the duplicate decision and
its sent answer, level answers beside a wrapped target or top line, the tab
order, the dialog's eyebrow, and the labelled Full message with text labels
off and on.
