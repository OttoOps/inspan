# Card open affordances, December 2026

Survey for [#774](https://github.com/OttoOps/inspan/issues/774). The
full-message dialog is the most useful view of a Needs you card on `/v2`, and
most cards show no way to reach it. This survey looks at how card-based UIs
signal "open the full item", checks each convention against the controls the
board already has, and recommends one affordance. The second pull request for
#774 builds it.

## Summary

- **The board has three routes to one dialog, under three names, and none is
  always visible.** The `⋯` menu says **Full message**, the inline link says
  **Full ask** and shows only when the card clips its text, and the row
  context menu says **Full ask and context**. A click on the card body opens
  the inspector drawer instead, and the drawer's card item has no route to
  the dialog. [`docs/src/board.md`](../src/board.md#the-full-message) already
  promises "a card's **Full message** button".
- **Each corner convention already means something else on this board.** The
  diagonal two-arrow icon, Lucide's `maximize-2`, is the pane header's
  Maximize, and V1's per-card button drew the same motif. Chevrons fold panes
  and groups in place. A panel icon would point at the inspector. A northeast
  arrow, `↗`, marks links that leave the board.
- **Whole-card click is already in use.** Trello and Jira open the item when
  you click the card, but on `/v2` the card body opens the inspector, as rows
  do in every other pane, so the dialog needs a control of its own.
- **A hover-only control would miss the phone.** The board is used from a
  phone over remote access, where the primary pointer cannot hover, and the
  issue's complaint is that the route is hard to discover.

**Recommendation.** Replace the conditional **Full ask** link with an
always-on quiet button in the same place under the ask, showing the board's
document glyph and the words **Full message**. It is a real `<button>` named
`Full message for <card>`, with `aria-haspopup="dialog"`, 32px tall on
desktop and 44px under a coarse pointer. The inspector drawer's card item gets
the same button. The [recommendation](#recommendation) section gives the full
spec for PR 2.

## Method

I read the board's code at `d04701d4` on `main`, and V1's board at the
`v0.42.0` tag, for every route to the dialog and every control that already
uses an "open", "expand" or "maximize" icon. For the conventions I used vendor
help centres, vendor changelogs, design-system documentation and W3C
specifications. One claim, Notion's expand control on a peek, has only a
secondary source, and the text marks it.

**Limits.**

- Linear documents Peek, but none of its pages that I read say what a click
  on an issue row does, or show a panel toggle icon. The survey cites only
  what the pages say.
- GitHub documents the Projects item side panel only in its changelog, so
  the survey cites the changelog.
- Apple's Human Interface Guidelines and Material 3 render their pages with
  JavaScript, and I could not quote them. The target sizes below come from
  WCAG 2.2 instead, which is the stricter source for a web page.

## What the board does today

| Route | Where | Label | When it shows |
|---|---|---|---|
| `⋯` menu item | [`NeedsYou.tsx`](../../web/src/panes/NeedsYou.tsx), `items` near line 423 | Full message | On every card whose action row shows, disabled on a stale card. While a reply sends or waits, `.nc-sending` replaces the row and its `⋯`. Two activations. |
| Inline link | [`NeedsYou.tsx`](../../web/src/panes/NeedsYou.tsx), near line 571 | Full ask | Only when `(cut \|\| titleCut \|\| more) && !stale`, that is when the card clips its title or ask, or the ask has detail the card leaves out |
| Row context menu | [`NeedsYou.tsx`](../../web/src/panes/NeedsYou.tsx), `build` near line 958 | Full ask and context | Right-click, or long-press on touch, on a card with no reply in flight. Nothing on the card shows it exists. |
| Card body click | `openDetails`, [`NeedsYou.tsx`](../../web/src/panes/NeedsYou.tsx) near line 265 | none | Opens the inspector drawer |

The body click goes through `resolve` in
[`inspector/model.ts`](../../web/src/inspector/model.ts). A card whose ticket
is live opens that ticket in the drawer, with the card listed under **Needs
you** as a `CardItem` in
[`InspectorDrawer.tsx`](../../web/src/inspector/InspectorDrawer.tsx), near
line 234. Any other card opens `CardBody`, near line 478. Each shows the ask
and **Go to card**, and neither can open the full message, so the click a new
user is most likely to try ends one step short of the dialog.

Two board controls already use the icons a card's corner would borrow.

- **Pane header.** [`PaneFrame.tsx`](../../web/src/layout/PaneFrame.tsx)
  gives every pane a Collapse button with a chevron and a Maximize button.
  The `maximize` path in [`icons.tsx`](../../web/src/layout/icons.tsx) is two
  diagonal arrows pointing out of opposite corners. The Needs you pane's
  header sits directly above the first card, so its Maximize icon is a few
  pixels above that card's top-right corner.
- **V1's per-card button.** V1 had a `fullbtn` on each card, at line 4768 of
  `src/board.html` in `v0.42.0`. It was a quiet icon-only button, hidden when
  the card had no message handle, named "Full ask and context for <card>",
  with `aria-haspopup="dialog"`. Its glyph, at line 867, draws the same two-arrow
  motif as the `/v2` pane Maximize, with a different path and view box. V1 had
  no pane maximize, so the motif was free there, and on `/v2` it is already
  the pane's.

The document glyph `message` in `icons.tsx` is a page with three text lines.
It is defined and used nowhere.

## How card UIs signal "open the full item"

| Affordance | What the convention says | Example | Conflict on `/v2` |
|---|---|---|---|
| Diagonal expand icon (`maximize-2`, `expand`) | Make this bigger, go full screen | Notion's peek to full page | Pane Maximize uses this glyph |
| Peek or page | The same item opens in a side panel, a centred modal or a full page, chosen per view | Notion | None; it sets where the item opens and adds no control |
| Open in a side panel (generic glyph: `panel-right-open`) | Show the item in a side panel | GitHub Projects and Jira open it from a click on the item, Linear from a key; none documents an icon | The inspector drawer is the board's side panel |
| Chevron or disclosure arrow | Show or hide content in place | APG Disclosure | Pane Collapse and group folds use chevrons |
| Whole-card click | The card is the link to its item | Trello, Jira | Card body opens the inspector |
| Outward arrow (`external-link`) | Leave for another page or site | Lucide tags | `↗` marks links that leave the board |
| Labelled button | Says what it opens | V1's `fullbtn` name, GitHub Primer and Atlassian label rules | None |

### Corner expand icons

Lucide's [`maximize-2`](https://lucide.dev/icons/maximize-2) is tagged
"fullscreen, expand, unfold" and filed under layout, and
[`expand`](https://lucide.dev/icons/expand) carries "fullscreen, maximize,
minimize, contract". Both say the thing you are looking at gets more room.
Notion uses diagonal arrows for that step, from a peek to the full page. A
third-party guide describes "the diagonal arrows in the top left corner of
the panel" in
[MakeUseOf](https://www.makeuseof.com/change-notion-side-peek-setting/), a
secondary source, because the Notion help pages I read do not describe the
control.

On `/v2` that meaning belongs to the pane header. A two-arrow icon in a
card's top-right corner, one row below the pane's own two-arrow icon, would
read as "maximize this card" or be mistaken for the pane's control. The
dialog also shows more than a bigger card would, since it lays the message out
in **Your call**, **Details** and **Thread's last message** sections.

### Peek or page: Notion

Notion lets each database view choose how its pages open. Its
[help centre](https://www.notion.com/help/views-filters-and-sorts) lists
"Open pages in" with Side peek ("Open pages on the right side of the
database"), Center peek ("Open pages in a focused, center modal") and Full
page ("Open pages as full pages directly"). Table, board, list and timeline
views default to side peek, and gallery and calendar to center peek. The
[release note](https://www.notion.com/releases/2022-07-20) that added the
setting says "This setting affects everyone who uses the database view."

In Notion the click on the item stays one gesture, and the view decides
whether that click opens a panel, a modal or a page. The board has fixed
destinations instead, the drawer for context and the dialog for the message,
so each one needs its own route.

### Open-in-panel: Linear, GitHub Projects, Jira

- **Linear** has [Peek](https://linear.app/docs/custom-views). "Peek is a
  default setting in Linear available on many issue and project views", and
  "To temporarily turn it on, hold the `Space` bar down." Its
  [board layout](https://linear.app/docs/board-layout) page says "Use `Space`
  while hovering your cursor over a card to peek for more detail". Peek is a
  keyboard and hover gesture with no visible control, so it does nothing for
  a touch user and nothing for discovery.
- **GitHub Projects** opens an item in a side panel over the view. Its
  [July 2023 changelog](https://github.blog/changelog/2023-07-20-github-issues-projects-july-20th-update/)
  added "You can now pin the item side panel in your project by selecting the
  pin icon in the top right corner", and the
  [January 2023 changelog](https://github.blog/changelog/2023-01-05-github-issues-january-5th-update/)
  added deep links that open an issue "in the item side-panel".
- **Jira** says to "Select a work item to open the work item detail view" on
  [one support page](https://support.atlassian.com/jira-software-cloud/docs/create-edit-and-delete-work-items-on-the-board/),
  and a board setting picks the container on
  [another](https://support.atlassian.com/jira-software-cloud/docs/customize-your-view-of-the-board-and-backlog/).
  "When turned on, work items you select open as a sidebar on the right. When
  turned off, work items open as a centered dialog."

None of these documents a visible icon on the item for opening it. The
panel opens from a click on the item or, in Linear, from a key, and GitHub's
one documented icon pins a panel that is already open. As a generic glyph
for the gesture, Lucide's
[`panel-right-open`](https://lucide.dev/icons/panel-right-open) is tagged
"sidebar, secondary, drawer". On this board the panel that opens from
a card is the inspector drawer, so a panel icon on the card would point at
the drawer.

### Chevron and disclosure

The WAI-ARIA Authoring Practices
[Disclosure pattern](https://www.w3.org/WAI/ARIA/apg/patterns/disclosure/)
defines "a widget that enables content to be either collapsed (hidden) or
expanded (visible)". Its button carries `aria-expanded`, and an arrow or
triangle on it turns when the content opens. Lucide's
[`chevron-right`](https://lucide.dev/icons/chevron-right) carries "next,
forward, navigation". Neither reading fits the dialog, which does not open in
place and is not the next item. The board already uses chevrons for pane
Collapse and Expand and for the group headers in Issues in progress and PRs
in progress, which fold in place.

### Whole-card click: Trello and Jira

Trello's [help](https://support.atlassian.com/trello/docs/commenting-on-cards/)
says "To view the back of a card, click on the card to open it", and Jira's
board opens its detail view the same way. In both, the card is one large
target with few controls of its own.

Heydon Pickering's
[Inclusive Components: Cards](https://inclusive-components.design/cards/)
describes the usual build, a link stretched over the card, "making it
clickable like a button". He names its costs. "It's now difficult to select
the text within the card (the link acts as a mask over the top of it)", and
with more controls inside, "things start to get even more confusing". His
alternative is a click handler on the container that "triggers the click
method on the link inside it", with the real link still in the card.

A Needs you card holds up to eight answer buttons, a reply form, a dictation
button, an Undo, a `⋯` menu and links inside its text. The board already
runs Pickering's alternative, because `openDetails` ignores clicks that land
on an `a` or a `button`, and the row menu's **Inspect** is the keyboard route
to the same drawer. Making the body open the dialog would break the rule that
a row's body opens the inspector, which holds for Issues in progress, PRs in
progress and New issues, and it would take the drawer's most direct route
away.

### Outward arrows

Lucide's [`square-arrow-out-up-right`](https://lucide.dev/icons/square-arrow-out-up-right)
is tagged "leave, exit, external, link" and
[`external-link`](https://lucide.dev/icons/external-link) "outbound, open,
redirect". The dialog puts `↗` before links that leave the board. An outward
arrow on the card would say the thread or the PR opens in another window.

### Labelled controls

Design systems that allow icon-only buttons require a name that says what
the button does. GitHub Primer's
[IconButton](https://primer.style/components/icon-button/accessibility) says
"You must provide a sufficiently descriptive `aria-label`", and "The tooltip
visually replicates the accessible name of the button." Atlassian's
[icon button](https://atlassian.design/components/button/icon-button/usage)
says "All icon buttons require a clear name for tooltips (and screen
readers)." A tooltip needs a hover, which a phone does not have, and every
icon above already has a job on this board. The clearest form left is a glyph
the board does not use elsewhere, beside its name in words.

## Two "open" meanings on one card

After the change a card opens two things, and each needs its own visible
name.

| Gesture | Opens | What it shows | Named |
|---|---|---|---|
| Click on the card body; row menu **Inspect** | Inspector drawer | Ticket, workers, dependencies, the card's ask | **Inspect** in the row menu |
| The new button; `⋯` **Full message**; row menu | Full-message dialog | Your call, Details, Thread's last message | **Full message** |

The body click stays an unlabelled pointer shortcut, as on every other pane's
rows, and the dialog gets the only labelled "open" control on the card. The
one button on the card that opens something then says what it opens. The
drawer's card item gets **Full message** too, so a click on the card body
leaves the user one click from the dialog. The three names become one,
**Full message**, which the `⋯` menu and `docs/src/board.md` already use.

## Always visible or revealed on hover

Revealing the control on hover keeps a quiet card quieter, and Notion does
that on desktop. Its [mobile help](https://www.notion.com/help/notion-for-mobile)
notes that some desktop icons "only appear on hover". Three things count
against it here.

- **Touch.** The board is used from a phone over remote access, as
  [Using the board from a phone or laptop](../src/board.md#using-the-board-from-a-phone-or-laptop)
  describes. Media Queries Level 4
  [defines](https://www.w3.org/TR/mediaqueries-4/#hover) `hover: none` as
  "the primary pointing device can't hover, or that there is no pointing
  device. Examples include touchscreens". Notion says of its own app, "There
  are no hover states on mobile." For that user a hover-only control does not
  exist.
- **Discovery.** The issue's complaint is that a new user has no reason to
  look for the dialog. A control that appears only under the pointer is found
  by the users who already know it is there.
- **Keyboard.** A control revealed on focus appears only once focus has
  already reached it, so a keyboard user finds it only by tabbing through
  every card. Under
  [Understanding 1.4.13](https://www.w3.org/WAI/WCAG22/Understanding/content-on-hover-or-focus.html),
  a button revealed by its own focus is exempt, while a button revealed by
  hovering the card is additional content, which then has to be hoverable
  and persistent, dismissible if it covers other content, and shown on
  keyboard focus as well.

A hover reveal with a touch fallback, as `DESIGN.md` asks of triage buttons
below 820px, fixes the phone and leaves the desktop discovery problem as it
is.

The cost of an always-on control is one more control on every card. ADR 0037
made the reply the card's one filled control, and moved Reply in your own
words and Dismiss into `⋯` to keep cards calm. A quiet button has no fill, no
border and `ink-secondary` text. Placed where the **Full ask** link already
sits on long cards, it leaves the reply as the only filled control, and short
cards gain one quiet line under the ask.

## Accessibility requirements

- **A real button.** It is a `<button type="button">`, operable with Enter
  and Space and in the tab order. It is not a link, because it opens a dialog
  on this page.
- **A name that contains the visible label and names the card.** WCAG 2.2
  [Label in Name](https://www.w3.org/WAI/WCAG22/Understanding/label-in-name.html)
  says "the name contains the text that is presented visually." With the
  label **Full message**, the name `Full message for c1 widgets#12`, built
  from the card's `cardName`, starts with that label. A voice user can say
  "click Full message", and a screen reader user tabbing through the list
  hears which card each button belongs to.
- **`aria-haspopup="dialog"`.** WAI-ARIA 1.2
  [defines](https://www.w3.org/TR/wai-aria-1.2/#aria-haspopup) the value as
  "the popup is a dialog". The `/v2` dialog mounts only while it is open, so
  the button carries no `aria-controls`.
- **Focus returns to the button.** The APG
  [modal dialog pattern](https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/)
  says "When a dialog closes, focus returns to the element that invoked the
  dialog". `NeedsYou` already returns focus to the opener passed to
  `openFull`.
- **Target size.** WCAG 2.2
  [2.5.8 Target Size (Minimum)](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html),
  level AA, asks for "at least 24 by 24 CSS pixels", and
  [2.5.5 Target Size (Enhanced)](https://www.w3.org/WAI/WCAG22/Understanding/target-size-enhanced.html),
  level AAA, asks for 44 by 44. The board does not meet 2.5.5 everywhere: the
  card's `⋯` stays 32px under a coarse pointer, and `.insp-act` is 36px. It
  has precedents for 44px on touch, `.insp-btn` with a 44px minimum height and
  the 44 by 44 mic button. The 32px `.nc-btn` height clears 2.5.8 on desktop.
- **Contrast.** The glyph sits beside its label and stays `aria-hidden`, as
  every `Icon` does, and
  [non-text contrast](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html)
  does not apply to a graphic whose meaning the visible text already gives.
  The label's text contrast and the focus ring's 3:1 do apply, in both
  themes.

## Recommendation

Put one always-on, labelled **Full message** button in the card's body,
under the ask, in place of the **Full ask** link.

1. **Form.** A quiet button, `className="nc-btn nc-quiet nc-full"`, holds
   `<Icon name="message" small />` and the text **Full message**. The
   `message` glyph, a page with text lines, is defined in `icons.tsx` and
   used nowhere else, so it has no other meaning on the board. The `maximize`,
   `restore`, `expand`, `collapse` and `chevron` icons, a panel icon and an
   outward arrow are all ruled out, for the reasons above. The label shows at
   every width, because the body row has the full card width and the label is
   what makes the control easy to find.
2. **Placement.** The button takes the place `.nc-full` has today, inside
   `.nc-body`, after the ask paragraph `.nc-q` and before the bottleneck line,
   aligned to the text's left edge. It sits next to the text it expands, in
   the same place on every card. It also sits outside the action row, so it
   stays visible while a reply is sending or waiting for its ticket, when
   `.nc-sending` replaces the action row and its `⋯`. It stays away from the
   card's top-right corner, which sits under the pane header's Maximize. The
   relative order ADR 0037 set holds: the answers come before `⋯`, and `⋯`
   before this button. Other controls can sit between them on some cards,
   such as **Preview run…** after the answers, or a reply form and reference
   chips in the title and ask before this button.
3. **When it shows.** It shows on every card that is not stale, with or
   without `card.handle`, and is hidden on a stale card, as the link is now.
   A card without a handle can still gain from the dialog. Its text is one
   stored line, cut at 400 characters plus an ellipsis (`card_text` in
   `src/board.rs`). When the card has answers, as an epic run offer does, the
   dialog lays them out with their consequences, and on the local board it
   adds the thread's last message for a card with a ticket.
   One rule with no clipping test also keeps the button in the same place on
   every card.
4. **Accessible name.** Use `aria-label={`Full message for ${name}`}`, where
   `name` is the card's `cardName(card)`, and `aria-haspopup="dialog"`. Leave
   out `title`, since the label is visible.
5. **Sizing.** On desktop it has the `.nc-btn` height of 32px, with the quiet
   button's horizontal padding trimmed so the icon lines up with the text
   above. Under a coarse pointer, a new `@media (pointer: coarse)` rule in
   `needs.css` gives `.nc-full` a `min-height` and `min-width` of 44px, and the
   drawer's button gets the same through `.insp-btn`, whose label is wider
   than 44px. The board's touch rules all key on `pointer: coarse`, and this
   one follows them.
6. **The Full ask link** goes away. The new button takes its place, its class
   and its `onClick`, and its condition widens to the rule in item 3. The
   `⋯` menu keeps its **Full message** item. The row context menu's **Full
   ask and context** item becomes **Full message**, so the board uses one
   name.
7. **The inspector drawer.** `CardItem` and `CardBody` in
   `InspectorDrawer.tsx` each get a **Full message** button before **Go to
   card**, named `Full message for card ${cardLabel(c)}`, with
   `aria-haspopup="dialog"`. The button shows while the card's exact
   instance, matched by `cardKey`, is still on the live board, and a card the
   drawer keeps after it resolved gets no button. It opens the same dialog
   over the drawer. On close, focus returns to that
   button and the drawer stays open, and `Esc` closes only the dialog.
   - **Host.** The dialog cannot live inside the Needs you pane for this,
     because a folded pane hides its body, and on a phone the section bar
     hides every pane but the selected one. Move the `full` state and the
     `FullMessage` render out of `NeedsYou` into a provider, with a
     `useOpenFull()` hook, as `RunProvider` and `useOpenRun` do for the run
     preview dialog. Mount it inside `Shell` below the `CardGo`, `TicketGo`
     and `GoCheck` providers, so reference chips in the message keep their
     routes, and outside every pane. Like `RunProvider`, it closes its dialog
     and opens none while the board's auth has failed.
   - **Identity.** The hook takes the card's `cardKey` and the opener,
     `openFull(cardKey(card), from)`. The provider resolves that key against
     every card on the live board, filtered or not, and closes the dialog when
     that instance is gone, as `NeedsYou` does today. A card ID alone can name
     a later decision that reuses it.
   - **Answers.** Today an answer from the dialog closes it, focuses the
     tile's numbered answer button and clicks it, so the reply runs through
     the tile's Undo window and the tile moves focus to its Undo. Nothing
     happens when the tile is not mounted. The provider keeps that path. It
     closes the dialog, then closes the drawer if one is open, as the
     drawer's **Go to card** does with `close(false)`, so the drawer no longer
     covers the tile or traps focus. Then it calls the shell's
     `goToCard(id, then)`, which reveals Needs you, opens a folded pane and
     switches the phone section before calling `then` with the tile. In
     `then`, it checks that the `data-key` on the card's `.nc-item` is the
     dialog's `cardKey`, then focuses and clicks the answer button. A card
     the filter hides whose tile is kept mounted for a dictation draft is
     the same decision instance, and it gets the reply. A card with no tile
     gets `goToCard`'s announcement, that it is hidden by the filter or no
     longer waiting, and no reply.
   - **Focus and Escape.** The drawer keeps a document `focusin` trap that
     pulls focus back to its title, a layout effect that does the same, its
     own `Escape` handler, and a scrim over the page. The dialog stays over
     the drawer only under a native `showModal()`, which puts it in the top
     layer and makes the rest of the page inert, so neither the trap nor the
     scrim can reach it, and the dialog's own `Escape` handler stops the
     event. Where `showModal` is missing and `FullMessage` falls back to
     setting `open`, the drawer's **Full message** closes the drawer first,
     as `RunProvider` does before its dialog. On close, focus goes through
     `goToCard(id)`, which reveals Needs you and focuses the card, or the
     pane body when the card is filtered out or gone. Unit tests that keep the drawer open stub `showModal`.
8. **Tests.** `NeedsYou.test.tsx` checks that the button is present on a
   short card and on a long card, opens the dialog, gets focus back on close,
   and is absent on a stale card. `NeedsYou.menu.test.tsx` checks the renamed
   row menu item. `InspectorDrawer.test.tsx` checks that the drawer's **Full
   message** opens the dialog, for a card under a ticket and for a card on its
   own, that it is absent on a card the drawer kept after it resolved, and
   that `Escape` closes the dialog and leaves the drawer open. A provider test answers from a dialog
   opened from the drawer with Needs you on another phone section, and checks
   that the reply goes through the tile's Undo window. `web/e2e/needs.spec.ts`
   renames the Full ask test, keeps its fixture's tab sequence of answers,
   `⋯`, Full message, checks in a real browser that `Escape` from a dialog over
   the drawer returns focus to the drawer's button, and checks on the phone
   project that the button is visible and at least 44 by 44px.
9. **Records.** The change amends the card anatomy in ADR 0037, which put
   Full message in `⋯` and showed **Full ask** only on long cards, so PR 2
   adds an ADR for it. The Needs you description in `DESIGN.md` gains the
   button. `docs/src/board.md` already describes "a card's **Full message**
   button", and PR 2 makes that true.

**The alternatives, and why they lost.**

- **A corner icon button with V1's glyph.** It brings back V1's control as it
  was, and it is the smallest option. On `/v2` its motif is the pane Maximize's
  one row above, and an unlabelled corner icon is what the issue calls hard to
  discover.
- **A labelled button in the action row, beside `⋯`.** It groups the control
  with the card's other actions. At 390px, two answers, the label, the age and
  `⋯` do not fit on one row, so the row wraps on most phone cards, and the
  button disappears with the action row while a reply sends.
- **Whole-card click to the dialog.** It saves a gesture and follows Trello
  and Jira. It takes the body click from the inspector, which every other
  pane's rows keep, and a card with this many controls inside makes a poor
  stretched link.
- **Hover reveal.** It is quieter at rest, and it is absent on touch and
  hidden from the new users the issue is about.

## Reproducing

The board code is at `d04701d4` on `main`, and V1 is `src/board.html` at the
`v0.42.0` tag, read with `git show v0.42.0:src/board.html`. I read the sources
on 2026-12-08. Product help pages change, and the Lucide tag lists are as the
icon pages showed them on that date.
