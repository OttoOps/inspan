# The board

The service is the root of the link tree, in place of an LLM overseer thread. A
fixed virtual node, `board`, always exists, and ticket threads join it with
`wf.join({ parent: "board", label, role: "ticket" })`, or with
`wf.init({ role: "ticket" })` when a thread starts a ticket on its own. No
overseer thread runs, so no ticket's messages land in any model's context until
someone asks.

The page is `http://127.0.0.1:47731/` on the default port; use the port you
gave `--port` or `INSPAN_PORT` if you changed it. The page is a web app built
from `web/` and carried inside the inspan binary, so it makes no external
requests. It comes in light and dark, and it raises a browser notification for
each new card while the tab is hidden. Release builds and
`deploy/install.sh --from-source` include it. A binary built without it answers
`/` with a 503 page that says how to build it. An old `/v2` address takes you
to `/`.

## What the page shows

The page is a command bar over four views. The bar holds the view tabs, Ask,
Launch, the update and skills alerts while they apply, and **Menu**. Menu
holds Edit layout on Dispatch, Show text labels, the mode, Themes,
notifications, Settings and Keyboard shortcuts. Each tab
carries one count: Dispatch the cards waiting on you, Triage the reports
waiting for a decision (`counts.newIssues`), Queue & Graph the issues in the flow queue's Ready list,
across every covered repository, and Activity &
Settled the finished tickets waiting to be settled. A filter never changes the
tab counts. A filled tab and a line at its edge mark the current view.
The tabs follow the WAI-ARIA
tab pattern, so the arrow keys, Home and End move between them, and the page
remembers the last view in its address and in this browser. Below 1440 px the
last two tabs read Queue and Activity, and at 1149 px and below the tabs move
to their own row under the bar.

Under the bar, one telemetry line shows the connection, the capacity
summary, what waits, where the next ticket launch goes, as
[Launch routing](#launch-routing) describes, and the
[filter bar](#filtering-the-page) with search. Below 1180 px the line wraps.
When that takes a line more, as when "Stale" joins it on a phone, the capacity
summary shortens to "23 issues · room for 7" and then to "23 issues", if that
saves the line, so the page below stays under your finger.

Above 1180 px, a status item that would make the line taller, as when a live
update adds one, makes the status items give up detail instead, so the panes
below stay where the pointer left them. In order: the capacity summary
shortens to "10 workers · 23 issues · room for 7", Launch routing shows only its dot,
what waits leaves the line, the connection's details leave the line, and the
room, such as "room for 7" or "cap full", leaves the capacity summary. The capacity details still count what waits
and say when the cap is full, the capacity dot keeps its warning ring, and the
connection's tooltip still holds its details. The board takes
the fewest of these steps that make the line as short as it can be. When
every step together still leaves the line taller, the board takes all of them
and keeps the filter bar on one row by shortening the labels of the picked
filters, each down to its first few letters. Only a filter bar that still
does not fit, as with every filter picked and new decisions hidden in a
window just above 1180 px, wraps to a second row, and then the panes move.
The wrapped line keeps only the fewest steps that make it as short as it can
be, so status details can come back when the filter bar wraps.

The connection reads **Offline, reconnecting** when the live stream drops,
and its tooltip names the time of the last data shown. The board also counts
a stream as dropped when nothing arrives on it for 55 seconds, as when a
network route dies without closing the connection, since the service sends a
`ping` event whenever the stream has been idle for 25 seconds. While offline, the panes, the telemetry
counts and the section counts dim so stale numbers do not read as live. The
board reconnects with growing waits, and at once when the browser comes back
online or the tab becomes visible again.

The capacity summary reads like "2 workers running · 3 issues in progress ·
room for 1". On a phone the line starts at the issues, and the bar at the bottom
of the screen counts the workers running.

- **workers running** counts the running workers under open tickets.
- **issues in progress** is the open tickets the board lists, the number the
  Issues in progress pane shows with no filter on. An epic's watcher is on that
  list too.
- **room for** is how many more issues you can launch before the board reaches
  the [ticket cap](config.md#the-ticket-cap), `maxTicketsTotal`. Launches still
  waiting to join use that room, and epic watchers do not. With flow on,
  the summary says "7 below ticket cap" so you can tell this room apart
  from free flow slots. The flow can be full while the board has room.

Click or tap the summary, or press Enter or Space on it, for its details. They
open with the room under the ticket cap, such as "Room for 7 more tickets",
then who uses the [execution slots](config.md#execution-slots): a
ticket takes one per unpaused worker, launching workers included, and at least
one, so 23 issues can use 24 slots. A paused ticket, an
[idle](config.md#idle-tickets) one or an epic watcher takes none.

**Every count, explained** holds the rest. With the flow queue on, they open with a **Flow queue** section built from
the `capacity` in `GET /api/flow`, each number with a line under it that
says what it counts, so nothing needs a hover:

- **Free flow slots**, how many issues the ordinary flow has room for, and
  which limit holds it below the flow's own room: the flow limit, the ticket
  cap or the execution slots. With launch off it adds that the flow fills
  none of them on its own,
- **Launch mode**, `flow.launch`, and what a free slot does under it,
- **Flow limit**, `flow.maxTickets` used and free, counting
  [flow slots](config.md#flow-slots),
- **In line**, the launches under way, the open launch cards and the ready
  issues the flow may launch,
- one row per active or paused flow run, its slots busy and free.

When a flow refresh failed and the board keeps the last read, a line under
the heading says so, since its numbers can differ from the board counts
below until the next read.

Then come the board-wide counts, the ticket cap and execution slots each with
a line saying what counts against them:

- the execution slots used and free,
- the [ticket cap](config.md#the-ticket-cap), `maxTicketsTotal`: the
  tickets open on the board, launches still waiting to join included and
  epic watchers left out, and the free ones,
- the workers running,
- the flow's `maxTickets`, the most [flow slots](config.md#flow-slots) in use
  at once, when a flow queue is set but has not loaded,
- the open epic watchers, which use neither budget,
- every wait cause, zeros included, and "flow waits unknown" while the flow
  queue has not loaded,
- the pull requests merged on open tickets,
- the health of the launch pool, counted by member state,
- a link to Queue, which moves focus into the Queue view.

Escape, a click elsewhere, moving focus out or opening Launch routing closes
them. The button's name is its full text, words a crowded line or a phone
leaves out included. Its description spells the counts out in words.

Both counts come from `capacity` in `/api/state`. Full limits show while
the details are closed. A full ticket cap turns the room into "cap full", full
execution slots turn it into "slots full", and the dot turns to a warning ring, which stays as a grey ring while offline. With
flow launching on, the flow then holds its next pick, and at the ticket cap new
launches are refused too.

A waiting count follows when something waits, such as "Waiting: 2 person ·
6 dep". It shows only the causes with a count above zero. **person** is the
open board cards that wait on you, flow launch offers included. With a flow
queue on, **dep** is the flow queue's issues held by other work: an open or
unresolved blocker, a blocker list GitHub cut short, `blocked: external`, a
stacked pull request or a file conflict. It is not every unstarted issue in
the dependency graph. **slot** is the ready flow queue issues minus the open
flow launch offers, never below zero. The capacity details say the same in
words.

For a compact overview, open Dispatch and select **[Glance](#glance)** in
the top bar. On a phone, tap the **Dispatch** tab in the bottom bar to list its
sections, then tap **Glance**.

On larger screens Dispatch's four panes fill the window, and each pane scrolls its own list.
Their arrangement comes from a preset, as
[Dispatch layouts](#dispatch-layouts) describes. Wherever Dispatch shows
several panes at once, a width class with no saved layout opens in
[Glance](#glance).
Stacked Dispatch sizes Needs you to what it holds, puts Initiatives under it, and
sets Issues in progress and PRs in progress side by side below, Issues in
progress a little wider. Each pane first gets the height of its first row:
Needs you's first row of tiles, or one line when nothing waits; Initiatives'
first initiative, or the first item or notice under Needs investigation; and
the first ticket and pull request below, at least 120 px. Needs you then
takes more whole rows while the room lasts. Initiatives shows its whole list
when that is at most 320 px tall, or as many whole rows as fit, while the
panes below keep 236 px. A longer list fits whole rows up to 168 px. No part
of the next row is in view. When the window is too
short for every first row, Needs you gives up room first, down to the bottom of
the answers on its first row of tiles; the titles, text and question threads
below the answers then scroll within Needs you, and the answers keep their
room. Initiatives gives up room next, down to 96 px. At 1280 by 800 and
larger, every pane's first row and the target and answers of every ask on
the first row of tiles show without resizing; when a tile carries a question
thread, or long titles in a wider system font make the rows taller, the
rest of that tile row may need a scroll. To make that room, a pane puts its own controls in its title bar
when the bar has space for them: the Needs you line for held cards, the
Initiative, State and Repo buttons, and the Active, Merged and All buttons.
In a narrow pane they stay in a line above the list. While Issues in progress
or PRs in progress holds its layout, its filters stay where they are unless
you resize the pane. An idle pane checks the space again when its summary
changes, so answering a decision can put the filters back in the title bar.
As asks arrive and resolve, Needs you grows or shrinks to match, but not
while the pointer or focus is in a pane below it, on a border between panes,
or in a menu or dialog, so nothing moves under you. It fits once you move
away, or once you switch to another window or hide the tab: the focus left
in a pane then counts again only when you come back to the window, and the
pointer left on one only when it moves again. While
the pointer or focus is in Needs you, it grows at once but shrinks only
when the pointer and the focused control stay inside it. While
a pane is folded or maximized, or while you edit the layout, the height
stays as it is. Drag the line between two panes to resize them. The panes
on either side of the line trade height, and the next line moves only once
the pane you drag toward reaches its minimum height, so you can drag
Initiatives as tall as the panes below allow, well past the 168 px Stacked
Dispatch picks for it. Once you
resize, hide or show a pane, or open or save a preset of your own, Needs you
and Initiatives keep the heights they have, through a reload, Maximize and
Restore, and folding and expanding other panes. **Reset** on Stacked Dispatch fits it again, and on
a preset you saved puts back its saved sizes. Triage fills the window as
one pane, and Queue & Graph stacks its panels and scrolls as one page.
Activity & Settled sets Activity and Finished side by side when the window
is at least 1080 px wide and there is finished work to show, and stacks them
otherwise. Each scrolls its own list in a window at least 1080 px wide and
600 px tall, or 641 px wide and 700 px tall. In a smaller one the view
scrolls as one page.

Each Dispatch pane has Collapse and Maximize buttons in its header, in both
layouts. A folded pane shrinks to its header, which keeps its title and live
count, and its neighbors take the room. In Stacked Dispatch, folding
Issues in progress and PRs in progress gives their room to Initiatives and
leaves Needs you as it was.

The header counts the rows the pane lists, then one tally per state that needs
a look, each with its own mark, color and words: red `1 blocked`, `1 failing`
or `1 in conflict`, amber `4 need you` and violet `2 stalled`. Each tally
equals the number of rows in the pane that carry that mark, and a row counts in
one tally only. When a pane holds broken rows of more than one kind, its red
tally adds them up as `2 to fix`, and pointing at it in Issues in progress says
which: `1 blocked, 1 failed`. A state with no rows has no tally, so a pane with
nothing to flag shows its count alone. An issue counts as stalled once it has
been silent past the stall threshold with nothing to explain it: not while it
waits on checks, a snoozed card or a card on its way out, nor when T3 Code cannot
confirm its state. `need you` means the same everywhere: an open
decision of yours. Needs you splits its own count into blockers and decisions
when it holds both, and adds a red `1 to check` while an answer the board
refused waits for you to read it. PRs in progress counts pull requests only. The workers
still building one show on their own rows, and in the header of a pane folded to
its title bar as `2 workers building`. Its Active,
Merged and All buttons give the count of the other lists, and no number where
it would repeat the one shown. As a pane gets
narrower, its tallies drop their words from the last one back and keep the mark
and number. The phone's list of sections and the
Workspace sidebar count the same way. In the expanded Workspace sidebar, a
warning triangle on the left counts blocked or failing rows. The number on
the right still counts all the rows in that pane. If investigations fill
the Initiatives pane, **Show all** opens the list. Once some initiatives
are visible, **N more initiatives** counts only those out of view.
The phone's Initiatives list
folds the ones with no active work into one line, such as
`15 with no active work · 4 blocked`. Its header counts the rows on show, Standalone work
among them, so opening that line adds them to the count and the tallies. In Dispatch, Initiatives lists the
blocked ones first, since the cards in Needs you already name what waits on
you. The phone's Issues section opens with a line such as `9 issues moving`, which
leaves out an issue that has stalled. Tap it for their names, then tap one to
go to its ticket. A folded pane's header also says what its hidden body would
have shown and no tally counts, such as Initiatives' `1 to investigate`, even in a narrow
column whose open header drops its words. A pane folded to a rail shows its
counts as marks and numbers first, then its icon and short name when there is
room. The tooltips have the words. When more initiatives sit below the
edge of the pane, its header links to them, such as `2 more initiatives`, which
opens the pane whole. A maximized pane keeps
the same header. Expand opens it again. Collapse is
off while the pane has no open neighbor to give its room to, and while you
edit the layout. Maximize fills Dispatch with that pane, and Restore or `Esc`
puts the others back. The board saves each fold with the layout, and a jump
into a folded pane, such as Go to card, a ticket chip or a `g` key, opens it.
Each Collapse button reports its state with `aria-expanded`.

**Dispatch** is the first view. Its four panes are Needs you, Initiatives,
which [Initiatives, bottlenecks and waiting causes](#initiatives-bottlenecks-and-waiting-causes)
describes, Issues in progress and PRs in progress:

![Dispatch with a blocker, two merges and a question in Needs you, Up next below them, Needs investigation at the top of Initiatives, and Issues in progress beside PRs in progress](screenshots/01-dispatch-board.png)

The panes are ordered for two glances. In the first, look at Needs you: each
tile's decision line names what its answers act on, such as `Merge PR
acme/storefront#807?`, and its answers sit under it, a long one wrapped
rather than cut, so a decision and its target read without a hover. Only an
answer over five lines is cut short, and only a set taller than four rows of
one-line answers, or a short window, puts answers behind a `+N` button, as Needs you below
describes. In the second, look at the top of
Initiatives: Needs investigation lists the work that has stopped, each row
with a mark, a word and how long, such as `Silent 90h` or `Worker failed`,
and its count shows even when the pane is short. Capacity is the telemetry
line's `4 workers running · 11 issues in progress · room for 13`, and healthy work sits
below, quiet. The
[verification evidence](https://github.com/OttoOps/inspan/blob/main/docs/design/dispatch-triage/evidence.md)
records these layouts at each reference size.

On a calm board, with no decision or only one waiting, Dispatch uses the spare
room for what is moving, what went silent and what comes next.

- **Needs you** adds the running workers, the merges of the last hour and a
  **Next in queue** line. The line names the next issue with the same word
  Queue uses, such as `Starts next` or `Flow limit full`, or `Waits on GitHub`
  while GitHub has not confirmed that the issue is free. Beside a single
  decision on desktop, and on a phone, it lists up to three queued issues.
  Press an issue to open its details, or **Next in queue** to open Queue.
  While you use the pane the line keeps its issues in place. One that started
  or was removed reads `Left the queue`, and all read `Not confirmed` while
  the queue cannot be read.
- **Initiatives** names each silent ticket of a stalled initiative with how
  long it has been silent, then the latest note of the first that has one,
  instead of `Cause unknown`. With no note it says `no worker` when none is on
  the work. Its tooltip gives every silent ticket's workers and last note.
- **Issues in progress** opens groups by itself while each one fits whole and
  every other group header stays in view: pull requests to fix first, then
  stalled groups that hold other work, other stalled groups and running work.
  It never opens or folds a group while the pointer or focus is in the pane,
  its title bar included, and a group you folded or opened stays that way.
  Maximizing or restoring the pane fits the groups to the new size once. A
  folded header counts its tickets by state, each ticket once, such as
  `1 CI failing · 2 running · 1 idle`. A running or idle ticket with a broken
  pull request counts as that pull request, whichever of its workers opened
  it. The ticket's row shows its first two broken pull requests and a `+1`
  that opens the ticket for the rest.
- **PRs in progress** keeps the pull requests of one ticket together, also
  when one of them needs you and moves to the top. Those
  with the same title are told apart by part (`PR 1/2`, `└ PR 2/2`) beside
  their number. `Merged` counts merged pull requests on open tickets and shows
  no number at zero.

An initiative has one status, one name and one reason wherever the board
shows them: [Glance](#glance), the Initiatives table, the Issues in progress
headers, the grouped graph on Queue and the inspector. The one exception is
the Initiatives table, which names the silent tickets where the others say
`Cause unknown`. PRs in progress uses the same name. The words are `Blocked`, `Blocked on you`, `Stalled`,
`Needs you`, `Advancing`, `Ready`, `Waiting`, `Snoozed`, `Idle`,
`Status unconfirmed` and `Completed`. Stopped work comes first, so an
initiative with a failed worker beside a running one reads `Blocked`. How
long a stalled initiative has been silent is a detail beside the word, such
as `Stalled` with `6h`. The status covers all of the initiative's work, so a
filter that hides a ticket or a card doesn't change it. A state that every
row of a group shares is said once in the group's header.

Rows are short at rest: a mark, a title, its state and its actions, with the
reference and the age in grey under the title. What went wrong, what work is
waiting for and a failing pull request always show too. Rest the pointer on a
row for a moment, or move keyboard focus to it, and the rest of that second
line fades in, such as the worker, its branch and the project. The title does
not move. Needs you never hides anything this way. **Show text labels** in the
top bar's Menu keeps every second line whole, and on a touch screen a tap on
the row opens the same details in [the inspector](#the-inspector).

Movement always carries a fact:

| You see | It means |
|---|---|
| the ring around a running mark | minutes since the worker's last report, like a clock face: a quarter gone is 15 minutes, an empty ring is an hour or more |
| that ring fills up again | the worker just reported |
| a mark rises into place | the work got better, such as waiting to running |
| a mark drops into place | the work got worse, such as running to failed |
| a tint behind a row that fades | the row just changed, in its new state's color |
| a row slides | its place in the list changed, or a group opened or closed |
| a row fades in | it is new |
| the inspector slides in from the right on desktop | it shows the selected row or card |
| a line runs up or down the left margin in Stacked Dispatch | a live change links the marked rows. The filled dot marks the destination |
| matching rows and cards light up when you hover or focus one | they belong to the same ticket |
| a drawer, sheet, dialog, menu or notice goes back the way it came | you closed it, and the board behind it is live again |
| an opened section slides or fades back out | you folded it |

A refresh with the same content moves nothing, and a row under the pointer or
focus stays put. When more than three rows of a list change at once, the tint
is left out. Reduced motion turns all of it off; the marks and words still say
the same things.

- **Needs you.** Gates, blockers, reports and the watcher's escalations each
  become a tile, blockers first. Tiles fill as many columns at least 340 px
  wide as the pane fits, and a narrower pane shows one column at its full
  width. A tile keeps its column's width when fewer tiles than columns
  wait, so one or two tiles sit at the left at card size. Needs you shows the first four tiles. With more waiting,
  **Up next** follows the first row. It lists the next four decisions in
  a wide pane or up to six in a one- or two-column pane. Each entry names
  the action, its target and how long it has waited. If the list won't fit
  below the answers, look for **Up next** in the pane header. When there's
  room beside the status updates, this shortcut counts the remaining
  decisions and moves focus to the list without answering.
  **Check target** means the board could not
  identify a single target. Select an entry to focus its full tile without
  sending a reply. If needed, the board expands the list to reach it.
  With an entry focused, `r` opens its reply. On desktop, `f` opens its
  details in Focus mode if the inspector was closed. If a decision changes
  while you are on its entry, the shortcuts wait for you to pick a live one.
  **Show all** gives the total in its accessible name, shows every tile and
  moves to the first tile it adds. **Show fewer** goes back to four. A tile past
  the first four that holds your draft or a dictation, a reply you can
  still undo, or a failed reply stays in the short list. While the list is
  held, the control stays put, dimmed, even when nothing is left to fold
  away, until the hold ends or the filter changes. Go to card, the
  `r` key, **N new** and **N updates** show every tile when the card they
  reach is past the first four. Every tile sits flat in a neutral frame (ADR 0037). Its top
  line holds the ticket number and the repository, kept together, then a
  kind word only where the buttons do not already say it: `Blocker`, `Error`
  or `Escalated` in red with a warning icon, `Report`, or `Launch`. Under it
  a decision line names what the answers act on (ADR 0058). It opens with a
  verb for the card's kind, `Merge …?` for a merge gate, `Launch …?` for a
  flow card, `About …` for a report and `Your call on …` otherwise, then the
  target with its owner and repository, such as `PR acme/storefront#807` on
  a `catalog#48` card, `MR gitlab.acme.example/group/gizmo!48`, or
  `issue acme/widgets#12` when the card names no pull request. The host
  shows for every forge except github.com and gitlab.com. When the card's worker is on a step
  of a ticket with several, the line ends with `Step 2 of 4`. The target is the pull request a merge
  gate's `here:` link points at, else the one pull request the card text
  names, else the one the card's full message links; a card whose text names
  two takes the one its ask links, else the one its message links. A
  target whose URL the card lacks takes it from a pull request the board
  knows in the card's repository, and a known URL makes the target a link
  that opens the pull request in a new tab. A bare number such as `PR #81`
  takes the card's own pull request link, else its ticket's one worker pull
  request with that number, else the card's repository; a pull request the
  board knows elsewhere only adds the link. A short token such as
  `gizmo#48` needs the card's repository or one pull request on the board to
  name its owner. With no pull request named, the target is the addressed
  worker's issue, else the ticket's. The board never guesses. When the
  target is missing or the candidates disagree, such as a merge gate whose
  link names another pull request than the one it merges, an answer that
  names a different pull request, a pull request number or link the
  card's 400-character preview may have cut short, two changes that share one
  name, or a linked issue beside the ticket's, the line is muted, leads
  with a warning icon, asks what it cannot tell, such as `Which one: PR
  acme/widgets#152 or PR acme/gizmo#152?`, `Which PR? Its number may be
  cut short.`, `Which MR gitlab.acme.example/team/widgets!81? More than
  one has that name.`, `Merge PR #81 from which repository?` or `No
  target named.`, and ends with `See Full message.` In each row the decision line
  grows so that the top line and decision line together match the tallest
  pair, so the answers start level. The ask itself
  comes next: when the card's text holds an `ACTION NEEDED:` line, a
  `Your call:` sentence, or a question after other sentences, the tile shows
  that ask, and the rest of the text stays in the full message. A merge gate
  whose
  pull request belongs to a worker on the board reads as that pull request and
  its title, such as "Merge PR #283: feat: sync parsed links", with the head
  commit on the line below. An ask that names a pull request in
  another repository than the card's keeps its owner and repository. Needs you is the one
  place an ask appears: Initiatives, Issues in progress and PRs in progress
  each show a short link back to the card instead. Then come the ticket, its issue title and how long
  the card has waited. When nothing waits, the pane shows one green line,
  "All clear. Nothing is waiting on you.", and when a filter hides every card
  it says so instead.
  Its answers are the filled buttons, as [Reply buttons](#reply-buttons)
  describes, followed by a link to the PR or issue the message names and the
  quieter Reply and Dismiss controls. A solid green **Merge** means the
  board is live, the request is ready to merge and you can still reply.
  If the board disconnects, a ready request loses that fill. For a ready PR
  or one with pending or failing checks, the verdict shows the time of the
  last read when known. A failed check stays marked as a warning. Reconnecting
  brings back the current verdict.
  Hold stays beside it. The same cue appears in the inspector and the full
  message. An answer wraps inside its button, and answers that do
  not fit on one line wrap onto the next, with the age and the More button
  after the last one. Only an answer longer than five lines is cut short,
  and only a set taller than four rows of one-line answers, or than one cut
  answer and a row beside it, puts the rest behind a `+N` button, which
  opens the More menu with each of them in full. In Stacked Dispatch a short
  window also moves answers after the first behind `+N` before a card
  grows past the most height Needs you can take; a maximized Needs you shows
  them all. A card too narrow to fit **Preview run**, the age and More beside a
  short answer moves **Preview run** into the More menu.
  [One-time exceptions](#one-time-exceptions) have a **Review exception** button.
  On other cards, the document icon under the ask opens
  [the full message](#the-full-message). Its label is **Full message** or,
  on compact phone cards, **Read**. A card whose thread T3 can link adds
  an arrow out of a box, **Open the thread**, or
  **Open widgets#12 PR 2/4** when the card names its worker, which opens that thread in
  one click, where the More menu's item would
  ([thread links](#using-the-board-from-a-phone-or-laptop)), and in a new tab with a
  modifier key held. A card with no thread link
  has no such button, and a card kept on screen after it closed or changed shows none that
  works. A card with a ticket adds a speech bubble, **Reply in your own words**, and two
  bubbles, **Discuss this card**. The card's More menu and its [menu](#context-menus) have
  the same two items. The More menu also [snoozes the card](#snoozing-a-card). A flow card and a pool's `move`/`wait` card, which `/api/state`
  marks `moveOffer`, have no Discuss.
  The card holding the flow's top bottleneck adds a red **Top bottleneck**
  badge at the right end of that icon row, so it keeps the same height as
  the cards beside it. While a card shows the badge,
  every card's icon row stays on one line and shortens labels that do not
  fit. On a touch screen each icon keeps a 44 px target, and Needs you is
  at least 260 px wide so four of them fit on one line. In a Needs you pane
  narrower than about 280 px, a badge card with all four icons moves the
  badge to its own line under them. Hovering over the badge or focusing it
  from the
  keyboard shows the whole chain, what the bottleneck holds directly and in
  total. It stays open while the pointer moves onto it, and a chain taller
  than the window scrolls, with the wheel or with the Up and Down arrow keys
  while the badge has focus. A tap or click keeps it open until you tap
  elsewhere or press Escape. When the bottleneck is another issue rather than the card's own
  ticket, a click on the badge opens that issue in
  [the inspector](#the-inspector), and on a touch screen the first tap
  shows the chain and the second opens the issue.
  A click on the card's top
  line, with its ticket number, outside the pill, opens the card in
  [the inspector](#the-inspector), and the card's [menu](#context-menus) has
  Show in Tickets, which jumps to the ticket's row.
  An answer waits `board.undoSecs` seconds in [the config](config.md), 3 by
  default, before it goes, with an Undo button and a bar
  that drains as the seconds count down. The countdown changes only the bar
  and the seconds, so Undo keeps keyboard focus and a reply half typed in
  another card stays put.
  An answer the board refuses, one whose response never came back, or one
  dropped because its card was resolved or moved first, stays as a red
  notice at the top of the pane with the reply's text until you dismiss it,
  even after its card is gone. The pane's header counts these notices as
  "N to check" with the blocker icon, so a folded pane still shows them, and
  a pane folded to a rail keeps the words as the icon's tooltip.
  While you use the pane, its cards hold still, so the card under your
  pointer or your focus stays where you aimed. The pane is in use while a
  mouse or pen is over it, its title bar included, while focus is in it or
  in a menu or dialog it opened, while an answer waits out its Undo, while a
  reply is being dictated, for 5 seconds after a touch or a scroll in it,
  and while its list is scrolled away from the top. A collapsed pane is
  never in use, so it takes every change at once and shows them when you
  expand it. Switching to another window or hiding the tab lets go of the
  focus and the pointer left in the pane, so it takes new cards while you
  work elsewhere. Moving the pointer over it holds it again, even while
  another window has focus, and focus left in it, or in a menu or dialog it
  opened, holds it again once you come back to the window. Focus on the "All
  clear" line, on "No cards match the filter", or on the dashed lines cards
  left behind when no card or kept draft remains in the pane does not count
  as use. When the card that has focus leaves, focus moves to its dashed
  line, and when the hold ends, to the card that takes that slot. If you
  last clicked or tapped, focus moved this way does not count as use until
  you press a key. A click on a tooltip takes no focus, so it does not count
  as a click here. So after you answer or snooze a card with the mouse, the
  held changes land one second after the pointer leaves the pane, with no
  click elsewhere needed. A list scrolled away from the top, or any other
  use listed above, still holds the pane. Moving the pointer back in within
  that second keeps them held. If you last pressed a key, keyboard focus on
  the dashed line holds the pane as any other focus in it does. A card that
  arrives while the pane is empty, with no card, dashed line, kept draft,
  Snoozed group or refused reply showing, appears at once, even while the
  pane is in use, and focus on "All clear"
  moves to it. Otherwise a new card waits behind an "N new" button on a
  line of its own, in the pane's title bar when it has room or else above
  the cards, which also counts a held blocker. A card
  that resolves or changes leaves a dashed line of its own height in its
  place, a card whose rank changes keeps its slot, and a new question or
  answer on a card waits behind an "N updates" button on that line, which
  shows it on its card and focuses that card while the rest stays held. The
  dashed line of a card you answered in the first row says where the work went,
  such as "Merge sent widgets#12". The first card in Up next then takes that
  place, once the pointer has moved if it was resting there. A
  question sent from this page shows on its card at once. The Top bottleneck
  badge stays on the card that had it. A refused answer shows on the same line as a
  count, such as "1 reply not sent", which opens the full notices, and when
  only a rerank waits the line says "Order updates when you move away". One
  second after the pane stops being in use, or at once when the browser tab
  is hidden, every held change lands together: cards slide to their new
  places over at most 200 ms, or jump there when the system asks for reduced
  motion, and a click on a card that moved or arrived is ignored for 400 ms
  so that it cannot land on a card you did not aim at. When that leaves no
  card in the pane and Needs you sets its own height, the dashed line stays
  until the pane can shrink too. The pane waits while the pointer is over any
  pane, a mouse button is down, focus is in another pane, a dialog is open,
  you are editing the layout or the tab is hidden. The dashed line then goes
  and the panes below move up in one step. [Glance](#glance) lets the line go
  without waiting for the pane. The receipt of your answer always drops into
  its place beside "No decisions due" from the title bar, or from the top of
  the pane on a phone, and with reduced motion it is there at once. The same
  400 ms guard covers every card when the pane moves on screen, such as when a status
  change makes the header taller or shorter. Neither guard holds a card's
  Undo, so a pending reply can always be cancelled. When a card leaves the
  top row while a done notice floats over the top of the list, as it does
  on a phone, its dashed line stays above the cards and ends at the
  notice's bottom edge, so the cards that move up start below the notice
  and focus moves to the next card without scrolling the pane. If the
  answer to a card that left the top row is still on its way, the line keeps
  at least that card's own height until the answer lands, through any other
  change to the list, even one that empties it and brings new cards. The
  line grows when a turn of the screen or another change in the pane's
  width makes the notices wrap taller, and shrinks when the pane gets
  shorter, even while the list is scrolled. It always leaves at least
  48 px of the pane below it so the next row starts in view.
  While any of the line is in view, the notices end at its
  bottom edge, or at the newest notice's bottom when less of the line shows:
  a notice that shows later, or a stack too tall for the room, scrolls
  inside the notice stack, newest on top, rather than reach over a card.
  Dismissing a notice from the keyboard moves focus to the first card
  without scrolling the pane when that card's top is already in view.
  Showing, fading or dismissing a notice moves no card, so that line stays
  after the notice goes, until the list next changes. "N new" applies the
  held changes at once and focuses the first card. A changed card's dashed
  line has "Show the new card". A reply draft stays with the card it was
  written for, so the new version of that card offers "Use your earlier
  draft" in place of filling it in, and a draft whose card is gone or not
  shown, such as hidden by the filter or held behind "N new", stays under
  the cards with Copy and Discard.
  Answering a card sends the ticket one reply and resolves the card. A ticket
  that clears its gate, or sends a newer `gate` message, resolves its older
  gate cards, and its handoff resolves all of its open cards.
  A question does not resolve the card. A reply that is not one of the
  card's buttons, "hold", or an answer starting with "merge", and that ends
  with `?` or starts with a question word (what, why, how, when, where,
  who, which, can, could, should, would, is, are, does, do, will, explain,
  clarify), is a question. So is any text sent to
  `POST /api/cards/{id}/discuss`, which Discuss uses. Discuss opens the
  same box as Reply, labeled "Ask about this card", with an Ask button, and
  the question waits out the same Undo. The ticket gets "The user asks about
  `<card>`", the card stays open marked as asked, with the question and its
  time, and the ticket answers on the card with `wf.cardReply`, so the
  answer shows under the question. The card's top line carries an `Asked`
  tag, `Answered` once every question has its answer. Under the ask, the
  questions fold into one row, such as "2 questions asked · last 1h 38m",
  so the card stays short. A tap, or Enter on the
  focused row, opens the questions, and a second one folds them again. Each
  question then shows as one line with how long ago you asked it and
  whether it is answered, and a tap on that line opens the thread's answer
  with who sent it and when, or "Waiting for `<ticket>` to answer". A long
  answer folds to four lines, with "Show the whole answer" to open it.
  The card then waits for your answer as before, and its ticket and worker
  are not nudged meanwhile. A card holds at most 20 questions.
  Questions already on a card the first time this browser shows them
  start folded. A question or an answer that arrives while the page is
  open, or while it is closed on a card whose questions this browser has
  shown, opens the row with each question that has something new open
  under it, and a corrected answer counts as new. The page keeps what you
  opened or folded for each card in this browser, including a whole
  answer, so a live update, a card moving to another ticket, or a reload
  leaves it as it was.
  With [`decisions.replies`](config.md#board-decisions) on, a reply these
  rules leave as an answer is checked first, as
  [Ambiguous card replies](#ambiguous-card-replies) describes.
  A reply inspan sent as an answer can still turn out to be a question.
  The ticket, or the worker the card relays, then calls
  `wf.reviveCard("<id>", { answer })`. The card comes back on Needs you
  with the same text and buttons, and your reply shows as a question with
  the thread's answer under it. In Finished, the earlier resolution reads
  `revived: <your reply>`. Only the card's own ticket or worker can revive
  it, within 24 hours of your answer and while its gate is open. A newer
  merge card for the same PR replaces a merge card's gate. A revived
  card resolves like any other once you pick.
  A worker's blocker, or any gate it opens other than `merge` and
  `delivery:<id>`, comes to the board past its ticket, as
  [`relay`](config.md#workflow-layer) describes. Its card sits under the
  ticket and links to the worker's thread, or to none while the worker
  has no link yet. Answering it with one of its
  buttons or "hold" sends the worker the reply. Any other answer goes to the
  ticket, and so does an answer that starts with "merge". The worker resolves its own cards when it clears its gate or
  hands off, and a ticket's gate clear leaves them open. A question on such
  a card goes to the ticket, never to the waiting worker, and the card
  resolves once the ticket sends the worker its answer with `wf.reply`,
  naming the question's ask id. While one waits,
  neither the ticket nor a blocked worker is nudged.
  A pool thread that stops on a usage limit gets a `move`/`wait` card, unless
  its pool's [`moveOnLimit`](config.md#moving-a-limited-thread) is `auto`,
  which moves the thread with no card, or `never`, which leaves it. A failed
  automatic move falls back to the card. A subagent, such as a reviewer a
  worker delegated, gets no card and is never moved.
- **Issues in progress.** Each open ticket leads with its human title, the
  `humanTitle` in `/api/state`, beside its label as a code badge, and a status
  pill read from its workers: Paused, Failed, Stuck, Running, Launching,
  Ready, Attention, In review, Waiting or Idle. Select the arrow at the end of
  a row to unfold its details, where Pause (or Resume) and Close are, or Retry
  and Drop on a launch that has not joined yet ([stuck launches](#stuck-launches)).
  The row's [menu](#context-menus) has them too: right-click the row, or press
  and hold it on a touch screen.
  Each one's tooltip and accessible name say what it acts on, such as
  `Pause widgets#12`. A ticket split into pull requests shows
  `Step 3/4` beside the pill, and its tooltip adds how many have merged. When
  [`decisions.activity`](config.md#board-decisions) is enabled and the ticket's
  latest progress note classified clearly, a current activity chip
  (`Implementation`, `Testing`, `Review`, `Waiting for CI` or `Addressing
  feedback`) sits beside the state pill while the original note stays visible
  below. The row's mark repeats its state:

  | Mark | State |
  |---|---|
  | filled diamond | needs you: it has an open card |
  | cross | failed, or blocked |
  | half-filled ring, blue | running; the ring around it drains over the hour after its last report |
  | dashed ring with a dot, blue | launching: the launch has no thread yet, or its thread runs but has not joined |
  | dashed ring | waiting |
  | hollow ring | idle |
  | two bars, violet | paused ([pausing](#pausing)) |
  | check | done |

  Rows group by initiative, the same initiatives as
  [the flow's rollups](#initiatives-bottlenecks-and-waiting-causes): a flow
  run, then a root epic, then a `track:` label, then a milestone, with
  Standalone last on a receded background. While the flow is off or `/api/flow` has not answered, or for a
  Jira or GitLab ticket the flow does not cover, a ticket groups under its
  `parentIssue` epic, then its repository or project, then Standalone, and
  a renamed repository's old slug counts as its new one. The
  Initiative, State and Repo buttons in the pane header regroup every row
  without dropping any, and the board remembers the pick. By State, an issue
  silent past the stall threshold sits under Stalled, not under Running or Idle.

  Groups that hold a blocker come first, the one holding the most work
  downstream leading, then groups with another open card, then stalled
  initiatives, then healthy ones by execution slots used and nearest due date. Inside a
  group, rows sort blocked, needs you, failed, running, launching, waiting,
  paused, idle.
  A group with an open card or a failed ticket starts open. In Initiative,
  other groups open by themselves while they fit whole, pull requests to fix
  first. A folded header still names the initiative, its
  ticket count, the state tally, done of total when the flow knows it, and
  the tickets it holds. Open or folded, the header ends with the initiative's
  status, such as `Advancing`, or `Stalled` with `6h`; point at it for the
  reason. An open
  header leaves the state tally to its rows, except for tickets whose pull
  request's pill, such as In review, stands in for their state: `1 idle`
  stays. An open flow run's header
  leaves done of total to its watcher's run line while that line shows. An epic with no title reads
  `widgets#100 epic`, its reference named once. Click a
  header to open or fold it. A group you open or fold by hand stays that way
  while it still has, or still lacks, a blocked, failed or needs-you ticket,
  as it did when you clicked. The hand setting ends when a card that was open
  in the group when you clicked resolves, and the group goes back to its
  default, so a card that arrives later opens it again. Expand
  all opens every group, and Fold healthy folds each group with no blocked,
  failed or needs-you ticket. Both count as set by hand, so a folded group
  does not open by itself when there is room. In State and Repo every group
  starts open. An idle Standalone ticket with no card and no broken pull
  request folds into a one-line `1 idle` row that opens in place.

  An epic's watcher ticket, the one that watches its run, leads its group with
  an `epic watcher · run-1` chip. While grouped by initiative and with no
  card of its own, its pill takes the most urgent state of the epic's
  tickets: Blocked on you, Failed, Needs you, Running, Launching, Paused, then
  Idle. So a failed child, or a failed watcher, makes the watcher read Failed
  even while other tickets run, unless a ticket is blocked on you.
  The epic's sub-issue tickets sit indented under it. They show an
  `of widgets#100` chip only where the group holds more than one epic, while
  the pane is grouped by State or Repo, or in a narrow pane where a titled
  epic's heading drops its reference; otherwise screen readers still read
  it. A nested epic gets a one-line `Sub-epic widgets#110` header, and its
  tickets read `of widgets#110 → #100`. A ticket nests by its issue's parent
  in the issue graph, so one whose stored `parentIssue` names a renamed
  repository's old slug still sits under its sub-epic. A failed ticket with no card that
  holds other issues shows `Holds 5/6`: the issues it blocks directly, then in
  all.

  The ticket's pull request chip drops its state word, `open` or `review`
  beside In review and `ready` beside Ready, when the pill already says it.

  A ticket with an open card keeps its execution: its step, `Holds`, pull
  request pill and workers, and a status pill when its work is running, in
  review, ready or failing. Beside the title it shows a link to the card that
  asks its question in a word or two: `Merge?`, `Retry?`, both answers when
  they are short, such as `100 or 500?`, or else `Decide`, `Unblock` or
  `View report`. A ticket with two open cards gets one numbered link per card,
  such as `View decision 1` and `View decision 2`. Selecting a link moves focus
  to the card, and the browser's Back returns to the row.

  In Stacked Dispatch, an amber line can run up the left margin when a
  ticket starts waiting for a decision. The line plays once. It needs at
  least two visible stops, all near the left margin. A card in a later
  column can light up without a line. Moving into a pane on the route
  clears the line. To find the card again, hover over the ticket or focus
  it. To go straight to the card, select its link in the row, such as
  **Decide** or **Merge?**.

  Other rows show the latest message from the ticket or any of its workers,
  with that message's age. When a worker sent it, the worker's name, such as
  `PR 1/2:`, comes first, so a worker's note or opened pull request shows
  while the ticket stays quiet. A gate already answered reads "Answered:
  ...", or "Dismissed: ..." when you dismissed its card. A worker's gate
  that never had a card, such as a merge gate it sent its ticket, shows as
  the worker sent it. The workers sit at
  the end of
  the row, with finished ones folded into a count that expands. A pull request
  shows as a pill with its number, and on the ticket's own row its
  state: open, queued, merged or closed. In Issues in progress and PRs in
  progress, only a pill that needs you, failed or is paused keeps its
  outline; a healthy or waiting one shows its mark and word alone. Once a
  [GitHub reconcile](#github-reconcile) has read an open pull request's
  readiness, the pill says where it stands instead:

  | Pill | Mark | Means |
  |---|---|---|
  | `ready`, green | ringed check | not a draft, checks passing or none, no review held, and GitHub can merge it; a queued pull request is green too |
  | `review`, `CI`, `CI failing`, `draft`, `changes`, `conflict` or `behind`, blue | ringed clock | still in review or CI: the word names what holds it |
  | `failing`, red | triangle | approved, but a check at the head failed |

  A worker's pill shows the number with the same mark and color, and its
  tooltip says the state. A worker's pill for a PR that is `failing`, `CI
  failing` or in `conflict` turns red with the triangle and also shows that
  word, such as `#70 failing`.
- **PRs in progress.** One row per pull request on an open ticket, and one per
  worker still building with no pull request yet, keyed by the pull request's
  URL so two repositories never share a row. A row shows `PR #283` or
  `WIP 4/5`, a title, a pill from its `verdict`, the parent issue with its
  repository and step, such as `ledger#40 · Step 2/3`, its title when it
  differs, and its age. The title is the worker's `humanTitle` or
  `issueTitle`, else the ticket's, so it names the issue the pull request
  closes. A pull request waiting on a merge gate keeps its readiness pill
  and adds the same link back to the card, such as `Merge?`. When three or more rows
  of an open group of four or more share its most common state, the group's header counts
  them beside the state's mark, such as `5 ready`, and those rows show the
  mark alone. A pull request in
  another repository than its ticket's names its owner and repository, such
  as `PR acme/storefront#807` beside `catalog#48`, here, in a folded group's
  header and on the ticket's row in Issues in progress.

  A link back to Needs you, here and in the other panes, names the card's
  kind and its target in its accessible name, such as "View the decision for
  catalog#48 in Needs you". Selecting it
  expands Needs you, or switches to its tab on a phone, and moves focus to
  the card. The browser's Back then returns focus to the link you came from,
  on the same pane and tab, maximized again if it was, and leaves the board
  where it was. When the board's filter hides the card, the link says so and
  moves focus to Clear filters instead.

  A pull request from a thread inspan did not launch shows here too, when
  that thread reported an issue to [New issues](#new-issues) with
  `wf.issue` and either T3 links the pull request to the thread or the
  thread reports it with [`wf.pr`](globals.md#wfpr). Its row names the
  reported issue and its pill reads the same readiness as a worker's. It
  joins the group of an open ticket that works the same issue, and otherwise
  shows under **Standalone**, where clicking it opens no inspector. A pull
  request a ticket or worker already shows keeps one row. The board reads up
  to 8 such threads a pass, in turn, for at most 20 seconds, and skips any
  thread with an inspan link or whose reported issues you all dismissed. An
  issue launched as a ticket still counts as reported, and T3's
  `linkedPullRequest` counts when the thread lists no open pull request. A
  thread can have at most 10 such pull requests on the board, and the board
  at most 200 in all. A pull request T3 links goes to the thread's newest
  report in its repository, else its newest report. A row shows once a
  [GitHub reconcile](#github-reconcile) has read the pull request open, and
  leaves once it merges or closes. A T3 link that still reads open has the
  forge checked again at most once an hour, so a reopened pull request comes
  back, while both caps have room, and a merged one stays off. With `reconcileIdleMinutes` at `0` the
  board reads no forge, so a row shows as soon as it is reported or linked,
  with no readiness, and leaves when T3 lists the pull request merged or
  closed.

  A pull request no thread reports or links shows here too, when GitHub
  lists it as closing an issue the board knows: the GitHub issue of an open
  ticket or of a board launch still joining, or an issue New issues shows. GitHub lists a pull request that
  targets the default branch with a closing keyword such as `Closes #N`, or
  one linked to the issue by hand. Each
  [GitHub reconcile](#github-reconcile) asks GitHub which open pull
  requests close those issues, and skips the pull requests an open ticket or
  its workers already show. Once the board knows an issue's GitHub node id,
  it asks by that id. A rename or transfer keeps the pull request with its
  issue even if another issue takes the old address. The board sends the
  matching ticket's thread in `ticketThread`, or `null` when no open ticket
  matches. PRs in progress uses that thread to place the row. If the board
  learns the issue's node id after the thread reports the PR, both the row
  and its actions follow the original report to its current address.
  For PR rows without a filing number, the board checks the reporting
  thread and issue node id. If it lacks the node id too, it checks the
  original issue address. A PR with a verified node can follow that node
  across several filings. When the board can't tell which issue a PR
  belongs to, it leaves the issue link blank. If no ticket already owns
  the PR or matches a live closing reference, the board also refuses to
  launch a fix. The reporting thread can name the issue in `wf.pr` to
  resolve the ambiguity.
  Before routing a fix by a ticket's address alone, the board asks GitHub
  for the current address of the PR's verified issue. If GitHub can't
  confirm the node, the action stops and you can retry it.
  The row goes to the ticket, including a ticket
  joined with no `issue` whose label matches the report, or else to the
  thread that reported the issue, and counts toward that thread's 10. A
  row found while its issue sat in New issues moves to the ticket once the
  issue becomes one. A pull request that closes several of those issues
  stays with the thread it went to first while that thread still owns the
  issue it was found by. A thread that
  reports such a pull request with `wf.pr` against its own issue takes it
  over. The row leaves once the pull request merges or closes, even when the
  issue left the board first, and comes back on the next read that finds it
  open again, under whichever thread owns its issue by then. GitLab issues are not read this way yet, and
  with `reconcileIdleMinutes` at `0` no such read runs.

  An open pull request that no ticket, worker, link or issue claims shows
  here too, under **Standalone**, when you or the agents' GitHub App bot
  opened it in a repository the board watches. You are the login the
  service's own `gh` runs as, and the bot is the one that authors the pull
  requests of the App set as `githubApp`. The watched repositories are the
  flow's: `flow.repos`, else the GitHub repository of each T3 project, with
  `flow.includeRepos` added and `flow.excludeRepos` taken out
  ([Flow config](config.md#flow)). Each [GitHub reconcile](#github-reconcile) reads
  the open pull requests of one owner's repositories, up to 50 of them,
  taking the other owners and the rest in turn on later checks. The row
  carries the pull request's title, which search matches along with its
  number, and the same readiness, cards and caps as any other row: at most
  50 standalone rows, within the board's 200. A standalone row with no issue
  names its repository, such as `PR acme/gadgets#77`. A pull request already on the
  board some other way never becomes one, and a standalone row leaves once a
  ticket, worker or link shows its pull request, or once a thread reports it
  or T3 links it to a thread that reported an issue, which takes it over. It
  leaves when the pull request merges or closes, and comes back if a later
  read finds it open again. With `reconcileIdleMinutes` at `0` no such read
  runs.

  When a reconcile reads one of these pull requests open with a merge
  conflict, with a failing check that counts, or with unresolved review
  threads that block its merge, the board raises one report card for it. A
  review thread blocks the merge only when the base branch's protection or
  ruleset requires conversations resolved before merging, so a thread on a
  base that does not require it raises no card. The card names the pull
  request, the cause, its head, and a short cause-specific instruction, and
  its action line points at the pull request. Its message names the failing
  checks, and the thread that opened the pull request, or for one found by
  its closing reference the issue and the thread that reported it, when the
  board knows the link. It goes on the open ticket the row is grouped under,
  else on the board with no ticket, and moves when the row does: the card it
  leaves resolves as moved, so its history can show one per place. At most
  one card per head and cause is open at a time. A card you dismiss stays
  dismissed for that head while the row stays put, and a ticket that closes
  hands its card back to the board. A card resolves on its own once a later
  read finds the cause cleared, such as every review thread resolved, or the
  head moved, or the pull request merged or closed, or a ticket or worker
  came to track it. The board refuses a reply to such a card once the
  watcher has seen a ticket or worker track its pull request. A read that
  cannot tell,
  such as an `UNKNOWN` merge state, or more than 100 review threads, keeps
  the card. At most 8 such cards are open at once, and none is raised while 12
  or fewer card slots are free, so they never crowd out other cards. These
  pull requests get report cards only: no merge gate and no merge card. The
  cards come from the reconcile's batched read with no further GitHub call,
  so with `reconcileIdleMinutes` at `0` none is raised.

  An unticketed loose pull request card on **Needs you** shows a compact cause
  summary, a direct **Dismiss** button, and - when the pull request is
  eligible - a cause-specific fix button (**Rebase & resolve**, **Fix checks**,
  or **Address review**). Clicking the fix button first checks whether an open
  board ticket already covers the pull request's issue and routes the fix
  there if so. Otherwise it launches a focused T3 worktree thread in the
  matching project for the pull request's branch (choosing a non-colliding
  local branch starting from `origin/<branch>` if another worktree already
  holds that branch), links the pull request to the new thread, tracks it on
  the board, and resolves the loose card only once tracked. The click waits
  up to about 6 seconds for T3 to finish preparing the thread's worktree, so
  a quick setup is linked and resolved in the same reply. When the worktree
  is still preparing after that, the click is accepted with no error: the
  card stays open with its buttons, and inspan rechecks the thread for up to 90 seconds and
  finishes linking, tracking and resolving it as soon as the worktree is
  ready, without waiting for the next board pass. A click on another of the
  pull request's cards meanwhile waits for the first click. If the thread is
  still preparing, the click reuses it and queues its own instruction for it.
  If the first click already linked the thread, every loose card of the pull
  request is resolved, and the second click reports its card as already
  resolved. If launch or pull request
  linking fails, or T3 cannot be read back after the launch, the card stays
  open with that error, and a retry reuses any already-launched thread
  instead of launching a duplicate. When an accepted thread stops before it
  is linked, or T3 refuses to link it, an error card names the pull request
  and the reason, and the loose card stays open. The next click then links
  the same thread, or for a stopped thread launches a new one that also gets
  every instruction accepted for the stopped one on the current head, unless
  GitHub shows that its cause has cleared.
  Fork pull requests, external-author pull requests, and repositories without
  a matching T3 project or required `githubApp` installation omit the fix
  button, show a short reason, and keep the pull request link and **Dismiss**
  button directly accessible.

  Rows group under the same initiatives, in the same order, as Issues in
  progress, whatever that pane is grouped by. Inside a group, gates sort
  first, then failing, ready, in review and building. A group with a merge
  gate or a failing pull request starts open, and so does any other group
  with more than one pull request. A group with one quiet pull request, or
  only drafts, starts folded, and its header names each one with its parent,
  such as `PR #31 (gizmo#21)`, and its state tally. An open header counts
  its pull requests and leaves each one's state to its row. Click a header
  to open or fold it.

  Active, Merged and All pick which rows show. The heading counts the rows
  in the one picked, so that button carries no count and the other two do,
  and while Merged or All is picked the heading names it, such as
  `1 Merged`. Each button's accessible name gives its count. Merged and All open
  every group. Merged lists the merged pull requests on open tickets, newest
  first.

**Triage** is a full-width decision inbox for issues threads have filed
and reported with `wf.issue` that have no ticket yet. To triage, the
default, shows only reports waiting for a decision, while Unverified, Routed,
Closed and All keep unverified reports, active or queued work, and completed
history one click away by each entry's
[disposition](#where-each-entry-belongs). Each button shows its count (and
`matched/total` when a board filter is active), and the pane heading counts
reports needing a decision (showing `matched/total` when filtered while the
Triage tab keeps the global count), with a scope line explaining filtered
versus global counts and live arrivals versus backlog.
Repo groups rows under each repository, Thread under the thread that filed
them, and Newest lists them by age: the last 24 hours, the last 7 days, then
older. In the other groupings the group with the worst report comes first, and
inside a group the worst reports come first, then the newest. On a wide
screen, the arrow in a group header goes to the next group.
Every grouping keeps every row, and the board remembers the pick. Each row
shows a selection checkbox (on a phone, after you press Select), the issue's `repo#n` as a code badge linked to
GitHub, a status pill (such as `open`, `reopened`, `review status`,
`unverified`, `unchecked`, `open PR`, `in progress`, `queued` or `closed`),
a `Live` badge on reports that arrived during this session, its title, how
long ago it was filed, the thread that filed it, and the reason behind its
action. Routed and covered rows offer Follow work, View PR, View queue,
Answer or Review status in place of routine duplicate launches, and confirmed closed rows never offer
a launch action. A deliberate relaunch of an open issue whose prior coverage
ended lives in [the inspector](#the-inspector) and requires a current open
GitHub check and an explicit `owner/repo#n` target. Explicitly reviewed
selections can be dismissed locally without touching GitHub, with partial
failure recovery and Show dismissed/Restore. The row's second line
holds its reference and age, and adds the thread that filed it when you rest
the pointer on the row. A grey dot marks a report filed in the last 24 hours. The dot gives way to the checkbox when you
point at the row or start selecting.
[Triage](#triage) covers what each button does.

On a touch screen, drag a report left to **Dismiss** it, or left in the
dismissed list to **Restore** it. Drag right to **Launch** when the report
offers Launch. The icon and name appear as you drag. After you drag half
the width of the row, the color turns solid. Release there or flick in
that direction to act sooner. To cancel, drag back until the color recedes
and let go. Links, action buttons and selection mode keep their usual controls.

The other rows move up when you release. Tap **Undo** above the bottom
bar to put the report back, even if you switch views.
The board waits at least five seconds before sending the action, longer if
you set a longer `board.undoSecs`. Undo during that countdown prevents the
request, including a launch. A launch stays tied to the issue you swiped.
If GitHub transfers it during the countdown, check the new target and
swipe again. Once a dismissal goes through, choose
**Dismissed** and then **Restore** to put the report back. Dismissing it
leaves GitHub alone.

**Queue & Graph** opens on the flow slots and a short **Up next** summary
above its panels. They fit the first screen at every window size, phone
included, however many issues, initiatives or runs the board holds:

- **Flow slots.** The heading reads used/limit, then "full", "N free" or
  "N over", and counts the tickets by state. "0 free" below the limit means
  the ticket cap or the execution slots are full. While every slot is in use, a
  line under the heading says what frees one: a flow ticket finishes, is paused
  or stays idle for `flow.idleReleaseMinutes`, with idling left out when that
  is `0`. The line also counts the open tickets that take no slot, by reason,
  such as "3 open tickets take no slot: 2 idle past the limit, 1 paused." It
  goes away while the newest read is stale or failed. Below it, each ticket
  that holds a slot is a tile with its state, reference, age and up to two
  lines of its title, including on phones. If the tiles need scrolling,
  **N more** shows the next ones. At the end, **N above** returns to the
  first slot. Neither changes the selected ticket. The age of an idle ticket counts
  from its last progress. Blocked
  tickets and the ones that need you come first, then the ones idle past the
  stall threshold, and dashed tiles stand for free slots. A slot whose ticket
  the page cannot name yet counts under "N more in use". **N more** counts
  each of those slots. Press a tile and the
  line below names the ticket, says what it asks of you with a link to that
  decision, and lists the issues it holds up. For a merge request with a
  single known target, the line shows the same PR status as Needs you.
  On the tile, **In CI** means checks are running, **CI fail** means checks
  failed and **Ready** means the live board reports the change ready to
  merge. The amber diamond counts a decision even while checks run.
  **View the decision** opens the request without answering it.
  Until you press one, the line
  shows the issue that unblocks the most. Select an underlined title there
  to inspect that ticket or issue.
- **Launch mode and Plan work.** When the flow reports a mode, the heading
  shows **Ask first**, **Auto launch** or **Launch off**. On a live board
  with full settings access, select the mode to open Settings at the current
  choice. Opening it leaves the mode unchanged and starts no work. Escape
  returns to the button. **Plan work** opens [the planner](#planning-work).
- **What comes next.** The ready issue the flow moves on next, read from
  each issue's `wait` in `GET /api/flow` rather than worked out in the page:
  an issue whose launch card holds a slot first, then one a flow run starts
  next, then one the next flow pass launches or offers, then one whose
  launch is under way,
  then the rest in queue order. Its `repo#n` links to GitHub and its title
  opens it in [the inspector](#the-inspector). The line under it is the
  server's `next` for that issue, such as "Ready. Waits until a flow ticket
  finishes, is paused or stays idle for 120 minutes: 3 of 3 flow slots are in
  use.", and names no start time. An issue held by a paused or cancelled run,
  or a stalled run member, is passed over, and with launch off the summary
  says nothing starts on its own. When the Flow queue's first row already
  marks this issue as next, the summary leaves it to that row and keeps it for
  screen readers. A next issue further down the queue is named in both. With
  nothing ready, it says why:
  every ready issue is held by a flow run (marked Paused when paused runs
  hold them all, Held otherwise), every issue waits on other work
  (with the open runs and a button that says what the top bottleneck holds up), the flow skipped
  the rest, only runs are open, the queue is empty (which the
  Flow queue then says in one line), the flow queue is off or not
  enabled, or it could not be read (with Retry). A stale read that held
  nothing says "Queue unconfirmed", never that the queue is empty. A last read kept after a failed refresh, or one GitHub could not
  refresh, says so with the time of that read and offers Retry. Such a read
  names its next issue but promises no free slot and says to retry before you
  launch it; an open launch card still links to Needs you, and launch off
  still says nothing starts on its own. A fresh read gives its time, and
  while a refresh runs over it, it says Refreshing. When the filter hides every ready or skipped issue, it says so and
  offers Clear filters, rather than calling the queue empty, and when the
  filter matches only issues a flow run holds, it says that. When the next
  issue's launch card is open, **Answer in Needs you** goes to that card on
  Dispatch and works like the other links back to Needs you: Back returns
  focus to it, or to the summary once the card is gone, and when the filter
  hides the card it says so and moves focus to Clear filters.
- **Waiting and open runs.** The issues waiting on other work, a button that
  opens the column of that name and moves focus to its heading, and
  the open flow runs, a button that moves focus to Flow runs. While the filter
  is on, the waiting count reads visible/total, as the column does. A count
  with nothing to go to is plain text. On a wide screen, the waiting count
  stays out while the next issue is named only in its row and four or fewer
  issues are ready, because the Waiting on other work column then starts just
  below.
- **Dependencies** and **Routing,** which move focus to the Dependency graph
  and open Launch routing.

Until the first `/api/flow` read answers, the summary and panels keep the
shape they will have once it does. The summary holds placeholder lines where the
next issue and its slot will go, with Plan work and the other buttons ready,
the counts read unknown where a zero would be false, the Dependency graph keeps the
height it will draw in, and the Flow queue shows its Ready column with
placeholder rows. A first read that fails says so in each of them, with
Retry or Refresh, and the graph points to Dispatch for your open tickets
and draws no stand-in map of them. The summary and the Flow queue carry
`data-read` with the state they show, which is one of `first`, `failed`,
`partial` for a refresh that failed after a good read, `stale` when GitHub
could not be read and inspan served its last good read, `unconfigured` with
no flow queue, `disabled`, `manual` when launch is off, `empty` or `ready`.
They carry `data-refreshing` while a read runs over shown results.

After a good read, a stale or failed one keeps the two columns side by side
and marks the flow slots unknown: the tiles, the free slots and the limits
give no numbers until the next good read.

When a good read holds no ready, blocked or skipped issue and no filter is
on, the Flow queue folds to one line under the slot tiles and the Dependency
graph takes the full width. The line says "Nothing waiting" and how issues
join, and keeps the ticket and exec limits, Refresh, Routing and any open flow
runs. The fold holds still while the pointer or keyboard focus is anywhere in
Queue & Graph, or in the Flow queue pane where it stands alone. Issues that
join meanwhile turn the line into "Nothing was waiting" with a "Show N new"
button, and a queue that empties folds once you move away. A stale read never folds the queue. If the
read behind a held fold fails, the line says "Queue unconfirmed".

With the flow off, the summary says "Flow is off" and what that means, with
**Plan a manual launch** and, for whoever may change it, **Set the flow
ticket limit**, which opens that field in Settings. The Dependency graph
follows. A new board shows only that card, until it has a ticket, a
dependency, a graph warning or a DAG triage that waits for you.

A refresh never moves what you are about to press. While a pointer is down
on a queue row, a button in the summary, such as a slot tile or Plan work,
the Flow queue's limits line or Refresh, or a graph issue, or keyboard focus is on a queue
row, the next issue or a graph issue, Queue & Graph keeps showing
the read it had and takes in the new one when the pointer lifts or focus
moves on. In All issues, an issue that leaves the new read leaves the graph
at once, and focus moves to the graph. A refresh that fails holds its error
until the pointer lifts.
While keyboard focus holds the queue, the Ready rows it keeps showing take
their wait pills from the newest read and show none while that read is stale or
partial. A read that turns stale or partial under keyboard focus drops the
slot promise of the next issue at once, and a pointer hold shows both
changes when it lifts. Bulk Launch now in the graph, from the selection bar
or an issue's menu, checks the current read when you press it. If a refresh
changed the issues it would start since you selected them, it names them
under the graph and waits for a second press. A graph selection survives a
refresh, and a stale or failed read never drops issues from it. Refresh and
Retry cancel any pending flow read and start a new one. If the board is
saving a flow change, it starts the read after the save finishes. The board
treats a read that takes longer than 45 seconds as a failed read.

Switching to Queue & Graph with `3`, `g` then `q`, or the telemetry line's
Queue link puts focus on the summary at the top of the page; its tab keeps
focus on the tab. Plan work opens a dialog and the title a drawer, so Back or `Esc` closes them and puts focus back
on the button that opened them.

Under the summary, its panels, each the full width of the page, run top to
bottom:

![Dependency graph with critical-path trace and the Inspector drawer open on a blocked issue](screenshots/03-dependency-dag.png)

- **Dependency graph,** which on arrival sums the graph up by initiative and
  opens one initiative's dependencies in a click, or draws every open ticket
  and flow issue in track lanes with the links between them, as
  [The Queue & Graph view](#the-queue--graph-view) describes.
- **Flow queue,** when the config has a [`flow` block](config.md#flow): the
  Ready, Waiting on other work and Skipped issues side by side, Ready in the
  order the board launches it. [The flow queue](#the-up-next-panel) covers
  what each row shows. Without a `flow` block a one-line note in its place
  reads "Flow queue is off", names the Flow ticket limit under Settings → Flow queue as
  the way to turn it on, and Launch still starts work.
- **Flow runs,** while there is a [flow run](#launching-a-lane-or-an-epic)
  to show.
- **Launch routing,** once the watcher has read the routing, collapsed until
  you open it: where ticket launches go, over a time range you pick.
  [The routing panel](#the-routing-panel) covers what it shows.

**Activity & Settled** opens with the last hour, or the time since you last
looked, on one clock. Each kind of event has its own lane: Broken, Merged,
Waiting and Started. The number beside a lane is the number of events in it, and
a lane with nothing in it is left out. Events too close together to draw apart
share one mark with a small number above it. A question or a blocker draws a
line from when it was raised to Now, because it is still open. A broken mark
sits at the ticket's latest update. A plus after the number, such as `5+`, means
the board's record does not cover the whole time. Point at a mark, or focus the
lane and use the arrow keys, to read what it was. Press the lane's name for the
list, with links to the pull requests and an Answer button for what waits on
you. The list and the lanes keep their places while you use them: an item that
is no longer open stays with a note, and new ones are counted until you leave.
A dashed line marks your last look, and everything to its right is new. `Nothing failing now` appears when no ticket
has failed, no blocker is due, no open pull request has failing checks, a
conflict or changes asked for, every status could be refreshed, and no ticket's
latest update says something failed. It is left out while the board is offline or filtered, when it could
not know. When nothing changed,
the view says so. What a lane counts that has no row of its own ends the hour's
rows on one line, such as `3 more waiting` with a link to answer each, so the
lanes and the rows add up. It names three and opens the rest from its `+2`. The
line keeps its places while you use it. Below are the activity feed and the finished tickets:

- **Activity.** Notes and events from tickets, the latest `board.feed` (50)
  of them, under the ticket and worker that sent them. Runs from the same
  sender fold into one row that expands. The board drops kind prefixes and
  `Publishing:` tails, and shortens hashes to 7 characters and GitHub links to
  `#65`. When a launch picks from a pool in `models.ticket` or `board.pool`,
  each launch adds an entry that names the instance it went to and why. When
  [`decisions.activity`](config.md#board-decisions) is enabled, the board
  classifies new and previously saved progress notes in the background. It
  checks all retained notes, including those from closed tickets. With Hosted
  selected, TypeSafe can bill for each unclassified note. Inspan sends only
  a redacted excerpt of up to 400 characters and skips generated notices,
  structured events and notes outside the board.
  Each note keeps its original text and its own activity label. Only the
  latest message supplies the chip in Issues in progress and in
  [Glance](#glance)'s initiative rows, even if an older note gets its label
  later. Unclear answers, timeouts and errors leave the label blank.
- **Finished,** with Done and Settled tabs, and one search box over both once
  there are more than five items. It sits beside the feed when the window is
  wide enough and there is something in it, and folds to one line when there is
  not. Done
  holds the tickets that finished and wait for you to settle them, with
  Settle all done. The search matches a finished ticket's label, title and
  repository, and a settled ticket or ask's label, question and answer.
  [Settling](#settling) covers Settled.

**Launch and Ask** open from the command bar, or with `l` and `a`, in a
drawer that slides in from the right edge, 560 px wide, or the full width of
the window at 640 px and below. Like [the inspector](#the-inspector), it is modal: the board behind it
dims, Tab and Shift+Tab stay inside it, and the close button, a click on the
dimmed board, or `Esc` puts it away and returns focus to what opened it.
Only one drawer is open at a time. Launch and Ask keep what you typed while
closed, but closing drops any [This launch only](#this-launch-only) model
choice. An answer that arrives while Ask is closed puts a green dot on the Ask
button until you open Ask. Ctrl+Enter (Cmd+Enter on a Mac) in the Launch box
launches.

While you type, Launch says what each line will do before you press
the button: the issue's title when the board knows it, and whether the line
starts now, is on the board already, is past the ticket cap and would be
refused, or is read at launch. Below the box it lists the flow's ready issues
and the reports in Triage, each report with its age, its likely impact and any
running ticket that may already cover it. Pressing one only adds it to the
box. **Clear all** empties a box with several lines, and **Put them back**
undoes that until you type again. The foot of the drawer counts the open
tickets and busy worker slots, and how many tickets this launch adds.

In Ask, the tiles with live counts put their question in the box and send
nothing. A tile marked **At once** is one the board answers itself when
[`decisions.ask`](config.md#local-ask-answers) is on. Every other question
starts one thread, and the foot of the drawer says so.

Launch takes GitHub, GitLab, and
  Jira issue references (`owner/repo#41`, `PROJ-123`, or an issue URL) and
  makes each one a ticket thread. When a non-GitHub reference does not resolve
  to a T3 project through an origin remote or [`trackers`](config.md#trackers)
  mapping, Launch shows a project picker for that reference so you can choose
  its T3 project before launching. Launch reads a Jira key in any case, bare or
  after a host, so `c3-38035`, `C3-38035` and `jira.example.com/c3-38035` all
  launch Jira `C3-38035`. Everywhere else, such as a pull request's `Refs:`
  line, a bare or `host/KEY` Jira key counts only in upper case, so a word like
  `utf-8` is never read as one. A `/browse/` URL is read in any case
  everywhere.

Launch reads its box one line at a time, and each line is one entry. A line
splits into several entries only when every word on it, separated by spaces
or commas, is an issue reference on its own, so
`acme/widgets#1 acme/widgets#2, PROJ-3` launches three tickets. A line that
is not an issue reference can name a T3 project and an issue number:
`widgets issue 380`, `widgets #380` or `widgets#380`. The name is matched
without regard to case against each active T3 project's id, its title, its
repository path (`acme/widgets`) and the last part of that path (`widgets`),
and against the keys under [`trackers.jira`](config.md#trackers). When
exactly one project matches, Launch turns the line into that project's issue
reference (`acme/widgets#380`, `gitlab.acme.example/team/api#380`, or
`PROJ-380` for a Jira key) and launches it the same way as a typed
reference, with no model involved. A bare number (`issue 380`, `#380` or
`380`) launches in the one T3 project that has a git remote or a
[`trackers.jira`](config.md#trackers) key. A project with neither is not
launched.

Launch asks when a line could mean more than one project. A shorthand name
that matches several projects, or a bare number with several projects to
choose from, launches nothing. Its row in Launch results asks which project
you mean, with one button for each project that could fit, labelled with
the project and the issue it would launch. A button launches
that project's issue without retyping it. You can also answer in your own
words in the box under the question, such as `the twin repo`, or dismiss the
question.

Any other line goes to the board's model, the same model the
[Ask box](#settings) uses (`board.askPool`, or `board.askInstanceId`,
`askModel` and `askEffort`). A line whose project name matches no T3 project
goes there too. Lines that resolve without it launch at once, and the rest go
to the model together in one read-only scratch thread. The scratch thread
gets the lines, your T3 projects with the form of their issue references,
and your
[`trackers`](config.md#trackers) mappings, and runs no tools. While it works,
the line's row reads `Resolving the login bug with the board model...`. When
the model names the issue, the row turns into the usual `Launched ...` line,
and the ticket launches the same way as a typed reference, with the same
ticket cap, model and pool. A line the model cannot place exactly becomes a
question, as above, or a short error.

With [`decisions.launch`](config.md#launch-suggestions) on, a line that
names exactly one issue number, such as `the mobile client one, issue 380`,
is first offered to the board's decision model, with no thread. When it picks
a project, the line's row asks
`Jev suggests Mobile Client for issue 380. Launch it there?` with one button
for the exact project and issue, here `Mobile Client (acme/mobile#380)`.
The button checks the project again and launches it as a typed reference
would. You can also answer in your own words or dismiss it, which launches
nothing. A line the model does not place goes to the scratch thread as
above, and a launch whose lines all get a suggestion starts none.

Launch results shows one line per entry: the entry as you typed it, then why
it was not launched, such as `p-scratch#2: T3 project "p-scratch" has no git
remote to take issue numbers from`. A ticket launched from shorthand or by
the model reads `Launched widgets#380 from widgets issue 380`. When an entry
could not be read, a single note under the results lists the forms Launch
takes. The screen reader announcement gives the same short reasons in one
sentence.

A new launch puts its rows at the top of Launch results and keeps every
line of earlier launches that is still open: a line the board's model is
still resolving, and a question you have not answered. They move under
**Earlier launches**, keep the This launch only pair they were sent with,
and keep resolving, until each one settles or you dismiss it. Under each
open line is when you sent it and any pair it carries, such as
`Sent 2:04:31 PM · This launch only: Ticket: pool claude`, so lines from
different launches can be told apart. When you send the same batch again
while the board's model is still on it, the model carries on with the first
batch, and by its next status check the drawer shows each of the model's
lines once, a question keeping the answer you were typing. The lines of
earlier launches that already launched or failed leave the list. **Dismiss**
on a resolving line stops the drawer from following it, but the board's
model still works on it and may launch it.

  Before you launch, two badges show which models the launch will use:
  **Ticket** for the ticket thread and **Worker** for its PR workers. Each
  shows a pool name, or a short model name and its effort. Hover, focus or
  tap a badge to see what Settings shows for that role: the mode, the
  pool's driver, model, effort, strategy and member count or the
  instance, model and effort, and the source, one of `.inspan.json`,
  `AGENTS.md`, `user repo override`, `user project override`,
  `user config`, `board setting` or `default`. When the typed issues'
  project sets `models.ticket` or `models.worker` in its `.inspan.json`,
  its `AGENTS.md`, or a `repos` or `projects` entry in the user config,
  that badge shows the override and a dot. Save or clear a choice in
  [Settings](#settings) and the badges update for the issues you already
  typed. Each badge follows the project for that issue. When two projects
  share an origin, the first matching project in T3 supplies the default
  for an issue URL. A project name or ID in a shorthand launch can select
  the other project. If the choices differ, the badge shows `mixed` and
  its tooltip lists the choices by project. A badge whose slot has an error
  shows `error` with a red dot. Once issues are typed, both badges also get
  a red dot when the T3 projects behind repo overrides could not load. The
  Worker badge shows the project's worker setting. A
  [work profile](config.md#work-profiles) the ticket gives a PR can still
  pick another worker model for it.
  When a model that is not a pool runs on an instance inside its
  [reserve](config.md#instance-reserves), its Launch badge gets an amber
  dot and its tooltip says `At reserve: 6% left, 10% reserve`. The Ask
  model line and the current choices in Settings add the same dot and
  text. Launching stays allowed. While any
  such model has a reserve above 0, the board rereads the models every
  minute, so the warning comes and goes with usage without a reload.
  **This launch only**, after **Change**, picks the Ticket and Worker models
  for the next launch alone and saves nothing; see
  [This launch only](#this-launch-only).
  The model pickers in [Settings](#settings), which the **Change** links
  beside Launch and Ask open, offer two modes for both ticket launches and the
  ask box: a **specific model** (provider
  instance, model and effort from T3's `orchestrator_capabilities`) or a **pool**
  (only pools configured in Inspan). Saving the ticket model writes the user-config
  layer of `models.ticket` ([`workflow.json`](config.md#the-workflow-config)); saving the ask
  model writes `board.askInstanceId`, `board.askModel`, `board.askEffort` or
  `board.askPool` in Inspan's `config.json`. Both persist and take effect on the
  next launch or question with no restart. **Ask your agent** takes a question
  about the board or a request for work, and starts a short-lived scratch
  thread on the ask model. The thread gets the list of T3 projects (id, title
  and `owner/repo`). A question, such as "which tickets wait on me?", gets a
  read-only answer and launches nothing. The thread reads the board with
  `wf.board`, `wf.cards`, `wf.feed`, `wf.show` and `wf.flow.runs()`, which
  gives each flow run's state, progress and member status. It reads the runs
  in a call of their own and keeps only the fields it needs, since that call
  reads GitHub. Its brief says that a ticket on an epic whose gate starts with
  `epic_run` is watching its own run
  ([An epic's own ticket](globals.md#an-epics-own-ticket)) while its run is
  active or paused and no open card names the ticket. Its run is the active or
  paused run the gate names, such as `run-6` in `epic_run_run-6`, or else an
  active or paused run over the ticket's epic, under the repository's old or
  new name. The answer then gives
  that run's progress and never says the ticket waits on you. With the run card
  still open, the ticket waits on you. Once the run is done or cancelled, or
  after a serial split, the answer goes by the ticket's cards and last message,
  and tells a card you answered from one you dismissed. An open ticket counts
  as paused only after a pause ([pausing](#pausing)), and a paused watcher's
  answer reports both the pause and the run. A run member that is done has left the flow's open issues, which does
  not by itself mean its issue is closed. A
  request, such as "cut a new release for Inspan", is not done in the scratch thread: it picks the one
  project the request is about and calls [`wf.dispatch`](#from-a-thread),
  which launches a thread in that project. The launched thread joins the board
  and shows in Dispatch under Issues in progress, and the answer names it and its project. When no
  project fits, or more than one could, the answer asks which one and nothing
  is launched. The scratch thread writes its answer under Ask, and then gets
archived. With [`decisions.ask`](config.md#local-ask-answers) on, Ask answers
what needs you, which pull requests have failing checks, and how much room
you have from the board's own data, with no scratch thread: the answer shows
under Ask at once, marked **from the board** where a thread link would be,
and settles the same way. Any other question, and any request to do
something, starts a scratch thread as above.

Times show as ages (`36m`, `1h 32m`); hover one for the local time.

The page starts dark. The mode item in the top bar's Menu, or `t`, switches
it to System, which follows your system's setting, then Light, then back to
Dark, the same order as T3 Code's mode shortcut, and this browser remembers
the choice. A browser that blocks storage
still switches, but goes back to Dark on reload. That mode stays with the
browser. The service keeps the board's color theme in `store.db`, as one
theme or as a light and a dark one, and the `/api/board/theme` route in
[HTTP routes](#http-routes) picks it. The page links the picked theme as a
stylesheet before its first frame, so it opens in the theme's colors under
either skin, and each browser shows the light or dark half that its mode asks
for. With no pick, each skin keeps its own colors.

**Themes** in the top bar's Menu, or `Shift+T`, opens the theme picker: a
popover on a wide screen and a sheet along the bottom of a phone. Its **Mode**
row sets this browser's mode, System, Light or Dark, the same setting `t`
cycles, so following the system takes two steps from `Shift+T`, or three
clicks through Menu, against one `t` from Dark. Its **Theme for** row picks
which modes the next theme applies to: **Both modes**, or **Light** or
**Dark** alone. It starts on Both modes each time the picker opens, so going
back to Default takes two steps from a split pick too. Below them, the picker
lists Default, the built-in themes and the themes saved to the board, each
with a small preview of the board in the mode being picked, and a search box
that filters them by name, or a pack's palettes by the extension's name. A
pack of palettes from one Open VSX extension version, described under
[Themes](#themes), shows as one entry with its palettes below its name.
Pointing at a palette shows it, and a click applies it at once. Left and Right
on the entry, while the search box is empty, move between its palettes and
show each, as does **Next palette** at the foot of the picker, and Enter or a
click on the entry applies the one shown. While the search box holds text,
each matching palette is listed on its own, with the extension's version
beside palettes that share a name. A palette applies in place of the pack's
palette it replaces, by the Theme for row, as **Apply to** does in Settings,
and the page shows it in that mode. A check marks the current theme, beside a sun or a
moon when it is current for one mode only. Hovering a theme, or moving to it
with the arrow keys, shows it on the whole page in the mode being picked. A
click or Enter applies it at once, and Escape, a click outside or leaving the
picker puts the current theme back. Default goes back to each skin's own
colors, for the modes the Theme for row names. A pick for one mode leaves the
other mode's theme as the board stores it, even when another browser changed
it since this picker opened. Each apply shows a notice with Undo, which
restores the previous pick for the modes the apply changed, a separate light
and dark pick included; Tab from
the Menu button reaches it. **Import a theme…** at the foot of the picker
opens [Themes](#themes) in Settings with the Open VSX search box focused.
**Apply to** carries over the modes you selected under **Theme for**.
**Compact rows**, under [This
browser](#this-browser) in Settings, switches the rows between comfortable and
compact.

The button under the list edits the highlighted theme by hand: **Customize**
for Default or a built-in, which saves a copy under a new name and never
changes the built-in, and **Edit** for a theme saved to the board, which saves
over it. The foot of the picker stays on one row: the button fills the room the
other buttons leave, so its width does not follow the name under the pointer,
and a long name ends in an ellipsis, with the whole name in its tooltip. Dispatch and Workspace keep colors outside the checks, so a copy of
either starts from its canvas and accent, and some of its colors differ. The
editor sets the theme's name, its canvas and accent, and any single color role
by hand, for the mode its **Editing** row names, with a color swatch and a hex
field for each. The page shows the draft as it changes, as long as it passes
the checks below, so the editor itself stays readable. Each change runs the
board's contrast and signal checks, and a failing one is listed under the
fields with its mode, role, the pair it was measured on and the ratio it
reached, and Save and Export stay disabled until none is left, as they do
while a hex field holds something that is not a color. A refusal from the
service shows the same way. Save stores the theme and applies it to the modes
the Theme for row names, with a notice whose Undo restores the previous pick
and, for an edited theme, its earlier colors. Escape or Cancel puts the page
back without saving, except while a save or delete is still on its way. If
the board has not answered
after 10 seconds, both close the editor again, and the save or delete
may still go through after it closes. Save never replaces a different
theme. A copy that would land on a taken id takes the next free one, and an
edit or delete of a theme that another browser changed since the editor opened
is refused until the themes are reloaded. Export downloads the draft as its
theme file, made in the page. Delete removes a saved theme, with Undo in its
notice; the service refuses to delete the board's picked theme, and the editor
shows why.

An agent can propose a theme with
[`wf.theme.propose`](globals.md#wftheme). The service checks it as it checks
a theme you save, and a passing one joins the library as a draft with a new
id, so it never replaces a theme there. The picker marks it **Draft** in Your
themes. A draft does not change the board's colors until you pick it, which
applies it and clears its draft mark. The editor's Save applies it too, as it
does for any theme, and you can export or delete a draft like any theme you
saved.

**Describe a change**, under the list in the picker and under the fields in
the editor, asks an agent for a theme. `Shift+D` opens the picker with this
box focused, on a phone too, and focuses the open request instead when one is
waiting.
Type what you want, such as "warmer" or "more contrast", and press Enter. When the
picker has not loaded the saved theme it would change yet, the box says so
and keeps your words while the picker stays open, and Enter sends them once
the theme shows. The board sends your words and a theme file
to the agent that answers the [Ask box](#settings), with the same launch and
model setting. From the picker it sends the highlighted theme's file, or the
current theme's when the search matches nothing, and from the editor the file
being edited. The agent reads the board's theme rules, changes the
file and proposes it as a draft, and the question shows in Ask's list. While
the request is open, the box shows the newest draft that arrived since you
sent it, with a small preview of the board in its colors. In the picker the
draft is also highlighted, so the whole page previews it. The box names
the thread that proposed it, which is not always the agent you asked, because
any agent can propose. **Apply** picks the draft for the modes the Theme for
row names, with a notice whose Undo restores the previous pick, and
**Discard** deletes it, unless it was applied or saved in the meantime. In
the editor, both wait while a save is on its way, and Save and Delete wait
while Apply is on its way.
**Stop waiting**, there with or without a draft, ends the request and leaves
the library alone, so a draft it showed stays in Your themes. The request
lasts until one of the three, or until the page reloads, even while the
picker is closed. While the picker is open, the board checks for new drafts
every 3 seconds and again when the agent's answer comes in. When the agent
finishes without a draft, the box says so, with its answer, and **Dismiss**
ends the request. A draft that arrives with no request open changes
nothing. The box shows a quiet line that names it, with no Apply, no preview
and no card on the board.

A **theme session** keeps one agent on a theme change for several turns.
**Theme chat** in [Settings, Themes](#themes) starts one, sends it
follow-ups and ends it, through the [session routes](#http-routes).
The first turn launches the agent the way Describe a change does, with a
brief that tells it more changes may follow in the same thread. Each
follow-up, such as "more contrast on muted text", goes to that same thread
as a new message, and no new thread starts. The agent proposes a whole
updated file each turn. Each proposal is a numbered revision of the
session. The agent revises the session's draft in place while it is still
an unapplied draft, so the library keeps one draft per session. The session
keeps each revision's file, so a follow-up can start again from an earlier
revision. Each turn's status and the agent's one-line reply land in
`themeSessions` in `/api/state`, and `/api/events` pushes the change, so the
page does not have to poll for drafts. A session takes one turn at a time,
at most 20 turns and the last 12 revisions. The board keeps at most 8
sessions. Once T3 confirms a ninth session's launch, the board drops the
oldest session with no turn running, and a launch that fails drops none.
A session whose launch T3 never confirmed goes first, and its launch is
never sent again. A launch T3 confirms after it timed out revives the
session. The first turn's `board.askTimeoutMinutes` runs from the moment T3
confirms its launch.
The thread of a session stays open between turns, while a Describe a change
thread is archived once it answers. Ending a session archives its thread
and keeps its draft in Your themes.

If you end a session or the board drops it before T3 confirms the launch,
inspan stops resending the request. T3 may have started the thread even
though inspan never got the reply. The board checks the original request
with `t3_thread_launch_status` and archives the thread if T3 finds it.
If the launch is still in progress, the board checks again later. A status
check can reach T3 before the launch does, so the board checks again after
a miss. A rejection from the original T3 session ends the check.

If the status check fails, misses or uses a new T3 session, the board can look
up the exact thread ID that T3 assigns to the original session and request.
That lookup works even if T3 stopped before writing the first message.
Neither check starts a thread. If the board cannot verify a thread, the
check stays pending. Pending checks and archive retries survive a restart.

Older versions of inspan saved neither the T3 session nor the expected
thread ID. After an upgrade, the board looks for those pending launches
in the current T3 session and verifies the opening message. It cannot
safely resend them. If it cannot find the thread, the first turn fails
after the usual timeout. Start a new session to try again.

A pick from the picker or the editor carries the version of each saved theme
it shows, so a theme that changed since it was previewed, or a draft that
took a deleted theme's id, is not picked. Undo carries the versions of the
pick it restores in the same way, and a mode whose theme was already gone
goes back to the layout's colors. The notice says so, and reopening the
picker loads the themes again.

Some controls show only an icon. Hover one, or move keyboard focus to it, for
a tooltip with its name; Escape hides the tooltip. **Show text labels** in
the top bar's Menu puts each such control's name beside its icon, and this
browser remembers the choice. Ask, Launch and Menu in the top bar usually
show only an icon. The tooltips of Ask and Launch also show their
shortcut key. Text labels also apply to a card's Reply, Discuss, open-thread and `⋯` More buttons, the dismiss
button on a notice and the inspector's Full message button. The card's More menu keeps its words
and puts an icon beside each item. Status pills keep their words, so a state
never rests on a glyph or a color alone.

**Menu** at the end of the top bar holds the controls you set once and
leave: Edit layout, Show text labels, the mode, Themes, notifications,
Settings and Keyboard shortcuts, each with its icon and name. Edit layout
and Show text labels read On or Off. An item with a shortcut shows its key,
and the key works with the menu closed as before. While the menu is open,
`t`, `Shift+T` and `?` run their item. Enter, Space or Down on the Menu
button opens the menu on its first item, and Up on its last. The arrow keys,
Home and End move between items, a letter moves to the next item that starts
with it, and Escape closes the menu and puts focus back on Menu. The
notifications item reads Notify me until you answer the browser's prompt,
then shows whether notifications are on, blocked or unavailable.

**Layout**, under [This browser](#this-browser) in Settings, picks between
two looks of the same board. At **Board default**, the browser opens in the
layout `board.layout` names in [the config](config.md), Dispatch unless it
says `workspace`. Dispatch or Workspace there is this browser's own pick,
which wins over `board.layout` until you set it back to Board default. Both have the
command bar, telemetry line and views this page describes. **Workspace** uses
a calmer, neutral palette with one accent color for primary actions, and on
Dispatch, wider than 720 px, it adds a Workspace sidebar on the left:
Overview, then Needs you, Initiatives, Issues in progress and PRs in progress,
each with its count, then any pane you [docked](#dispatch-layouts) there.
Picking a pane brings it forward and opens it if it was folded. Overview puts
back a maximized pane, ends [Focus](#focus), and scrolls to the top one. The
highlight follows the pane you went to last. `[` or the sidebar's own button shrinks the sidebar to
a rail of icons. When the panes side by side need the sidebar's room to keep
their minimum widths, it shrinks to the rail by itself and opens again once
they fit. If you open it yourself while the panes are short of room, it stays
open. Both layouts render the same state and send the same answers, with the
same undo, so switching loses nothing.

![Workspace layout with the left navigation sidebar beside the same Dispatch panes](screenshots/04-workspace-layout.png)

Addresses from older versions of the page still open the right place:
`#decisions` and `#needs` open Needs you, `#prs` PRs in progress, `#tickets`
Issues in progress, `#tickets-graph` the dependency graph, and `#tickets-done`
and `#tickets-settled` Finished.

The top bar keeps every button on screen in both layouts. The update and
skills buttons drop their labels at 1279 px and below, or at 1799 px and below
while the update or skills button shows. With text labels on, no top bar button drops its label at any
width, and the top bar wraps its buttons onto more lines when they do not
fit.

Single-key shortcuts work while no field has focus and no modifier key other
than Shift is held: `/` focuses search, `a` opens Ask, `l` opens Launch, `t`
switches the mode, `f` turns Focus on or off, `Shift+T` opens the theme picker, `Shift+D` opens it
with Describe a change focused, `1` to `4` open Dispatch, Triage, Queue &
Graph and Activity, `g` then `d`, `t`, `p`, `n`, `q` or `a` goes to Needs you,
Issues in progress, PRs in progress, Triage, Queue & Graph or Activity, `g`
then `i`, `s` or `r` groups Issues in progress by Initiative, State or Repo, `j`
and `k` move between cards and rows, and `?` lists the rest. The list has a
switch that turns them off. In Issues in progress, PRs in progress and Triage,
`j` and `k` also stop on each group header. In Triage, `x` on a focused row
toggles its selection checkbox, and `e` dismisses or restores the focused
report, also in the lists Triage shows once nothing is left to sort, whose
rows have no checkbox. In Issues in progress and
PRs in progress, Enter or Space on a header folds or opens its group. `j` and
`k` also move through the flow queue's rows. Enter or Space on a focused card
or row, a flow queue row included, opens it in [the inspector](#the-inspector),
and Escape closes it and puts focus back on that row. While a card has focus, `1` to `9` pick its
options instead of switching views. While a drawer is open, the single-key
shortcuts stay off, except the `g` keys, which close it first, and `f`,
which docks the open inspector in Focus. While you
[dictate](#dictation), they stay off and `Esc` cancels the dictation.

Skip links lead the page and show when focused. On Dispatch they go to Needs
you, Issues in progress, PRs in progress and Initiatives, and on the other
views to their own panes. A screen reader hears each group-by switch and each
group you fold or open. While the pointer or focus is in Issues in progress,
or the top of its list is scrolled out of view, by the list's own scroll or
the pane's, a live update keeps its groups, and the tickets in each, in their order,
each ticket under the group and sub-epic it showed under with the same indent
and idle fold, a ticket that leaves and comes back in its old place, and each
group open or folded as it was. Each row also keeps its height: when an
update changes a ticket's content, such as a longer title that would wrap
onto a second line, the row shows the new text in the space it had, its
title cut short with an ellipsis, so the rows below it stay where they were
until the hold ends. A row you click into, such as its workers button, takes
its new height at once and then holds that one, and so does a row when
keyboard focus reaches a control it has cut off, or an update pushes the
focused control past its edge, and the list scrolls just enough to keep that
control in view. A scrollbar that comes or goes as rows change leaves the held
heights alone. A group whose card resolves folds only after
you leave the list. New tickets wait behind "Show N new" beside the group-by
buttons in the title bar. The pane shortens its title to make room. If the
button still won't fit, it appears below the list so the group-by buttons
stay put. The list runs to the bottom of the pane while the title bar has
room for the button, and keeps a strip free below the list for it only when
the button would have to appear there. While the list holds, the button
appears where that room is, even if the title bar has filled up since, so the
list keeps its height. As in Needs you,
switching to another window or hiding the tab lets go of the pointer and
focus left here, and in PRs in progress, Activity and Finished, until the pointer moves over
the list again or you come back to the window. When a live update
removes the row that has focus, focus moves to that group's header, and the
held changes, new tickets included, land at once.

PRs in progress holds the same way. While the pointer is in its list or on its
Active, Merged, All and "Show N new" buttons, or focus is anywhere in the
pane, its header buttons included, for a second after they leave, for a few
seconds after a touch or a scroll, or while the top of its list is scrolled
out of view, a live update keeps its groups, and the pull requests in each, in
their order, and each group open or folded as it was. A row's pill, decision
link and age still update in place, and each row keeps its height as in
Issues in progress, so a title that would now wrap waits for the hold to end
before it pushes the rows below down. A new pull request waits behind a "Show N
new" button, and selecting it shows the new pull requests, opens the group of
the first, and moves focus to it. As in Issues in progress, the button
appears in the title bar if it fits and below the list if it doesn't.
If the count changes while the button has keyboard focus, focus follows
the button and the pane scrolls it into view.
The pane heading still shows the live count. The counts on Active, Merged
and All update when the hold ends or you select "Show N new", so an extra
digit can't move a button under your pointer. A
pull request that leaves the list you picked, such as one that merges while
Active is picked, keeps a line of the same height in its place until the hold
ends, such as `PR #95 merged`, and one that comes back meanwhile waits behind
"Show N new" too. When a live update removes the row that has focus, a line
takes its place, focus moves to that group's header, and the list stays held.

Initiatives holds still the same way while a mouse or pen is over it or focus
is in it, its title bar included, while focus is in a menu or dialog it
opened, for 5 seconds after a touch or a scroll in it, and while it is
scrolled away from the top. A live update then keeps each Needs investigation row and each
initiative row where it is, showing what it showed when the hold began, so
its Inspect, Open ask and ask links keep their targets. A row that leaves
keeps a dashed line of its own height, such as
`themes#120 PR 1/1 no longer needs investigation` or `acme/themes is no
longer active`, and when it had focus, focus stays on that line, and goes
back to the row's Inspect if the row returns. The notes above the rows, such
as the offline note, stay as they were until the hold ends, and a new
row waits behind a "Show N new" button in the pane's title bar, or under the
rows when the bar has no room. One second after the pane stops being in use,
or at once when the browser tab is hidden, every held change lands together.
As in Needs you, switching to another window lets go of the pointer and
focus left in Initiatives, until the pointer moves over it again or you come
back to the window. "Show N new" lands held changes at once and focuses the
first new row.

At 720 px and below, and on a touch screen 500 px tall or less and no more
than 1120 px wide, such as a phone held sideways, Dispatch opens on **Needs you**
unless you picked **Glance**. The [Glance dashboard](#glance) puts progress,
decisions and the last hour in one scrolling view.
Tap a request to open its full card in Needs you. Back returns to that
request. To read all the cards in Glance, scroll down to **Show all**.
Drafts and pending replies keep their full cards. The browser remembers
Glance on this phone until you select another section. A jump to a card
leaves that preference alone.

One bar stays at the bottom of the screen in every view. Its first row reads the
whole board: the blockers and decisions that wait for you, initiatives blocked or
stalled, and workers running.
Below it are the four views, Search, Launch and **Menu**, which holds Ask,
Settings and the running version. The Dispatch badge counts the cards waiting
on you across the whole board, including each blocker once. Snoozed cards and
replies waiting for Undo stay out of the count. On Dispatch the tab names the
current section. **Needs you** keeps the badge. Other sections show their icon.
Tap it again to choose another: Glance, Needs you, Initiatives, Issues or PRs,
each with its count and what stands out in it. While a filter is on, a section
shows how many of its rows match. The Workspace sidebar and Edit layout are not offered there, and the desktop
layout, sidebar and preferences come back as they were when the window
widens again.

Swipe left or right through the middle of the screen to move between
Dispatch, Triage, Queue and Activity in bar order. The screen edges stay
free for the phone's Back gesture. Over a Triage report, use two fingers
moving together to change views. You can still pinch to zoom or tap a tab
directly. Tap the handle at the top of a sheet or pull it down to close
it. A short pull springs back. For a reminder, open **Menu** and choose
**Keyboard shortcuts**. **Touch gestures** comes first on a phone.

If your browser offers **Haptic feedback** there, turn it on to try a
short vibration. The board remembers your choice in this browser. It
starts off. Swipe a Triage report slowly for a light tap as the action
appears, a stronger tap halfway across and a double click when you release
into the **Undo** countdown. Drag back to cancel and feel a
lighter tap as you retreat. A quick flick gets one tap. You can also
feel a change of view, the point where a sheet will close, a tap on its
handle or a successful tap on **Undo**. The first gesture after loading
may stay quiet until you lift your finger. The visual cues work either way.

The top of the screen keeps only the telemetry
line, in one row: a dot for a live board, or the connection problem in
words, without the time of the last data while offline but with the T3 and
checks details the Workspace layout gives a live board with a problem, then capacity and the launch pool,
with Waiting moved into the capacity details and a full ticket cap shown as
"cap full". **Search** in the bottom bar shows how many filters are on, or how
many decisions they hide. Selecting it, or pressing `/`, opens a sheet with the
search box focused and the filters below it. In **Needs you** at 390 by 844 the first decision
starts under 200 px from the top, with its answers in view. To keep it
there and keep a held card still, a phone shows no "N new" line above the
cards: a dot on the Dispatch tab marks held new cards and card updates, red
for a blocker, and its accessible name says what waits. Selecting **Needs
you** in the list of sections while it is open shows them, as "N new" or "N
updates" does. A reply that was not sent turns the dot red too, and when
nothing new is held, selecting **Needs you** there opens the notices. The "Order updates when you move away"
note is left out. In a
narrow pane, a ticket row moves its status and buttons to a line under its
title. On a touch screen, a long press opens a row's
[menu](#context-menus), which has Pause and Close.

**Settings** in the top bar's Menu opens [Settings](#settings). What it shows
depends on who opened the board.

A `handoff` or `closed` message marks a ticket done.

### This launch only

**This launch only**, after **Change** on the badge line, opens an editor
inside the Launch drawer that picks the Ticket and Worker models for the
launch you are about to send, without changing a setting. It shows one role
at a time: pick **Ticket** or **Worker**, then one of three modes for it:

- **Inherit**, the default, keeps that role's usual resolution for each
  issue: the saved setting, a repository or project override, or a
  [work profile](config.md#work-profiles).
- **Pool** uses one of the pools configured in Inspan, picked when that
  role launches, as a saved pool would be.
- **Specific model** uses a provider instance, a model and an effort from
  T3's `orchestrator_capabilities`, the same lists Settings offers. An
  instance that cannot launch now, such as one that is not signed in, is
  marked `(unavailable)` and can't be picked, with the reason under the
  fields. The fields start from the role's saved model, or from the first
  instance that can launch and lists a model when the saved one can't. A
  refresh that marks an instance later leaves the fields where they are.
  Settings still offers a marked instance, because a saved choice is for
  later launches.

The two roles are independent, so you can change only the ticket, only its
workers, or both. A Worker choice reaches the ticket's own PR workers,
including workers it launches after a resume, and wins over the worker
setting, repository and project overrides, and profiles. Ask, the reviewer and other
tickets are not affected.

A role you changed shows its choice on its badge with a dashed outline and a
hollow dot, distinct from the solid dot of a repository or project override, and its
tooltip says what it replaces. A line under the badges states the scope
before you launch, such as `This launch only, for all 3 issues: Worker.
Saved settings stay as they are.`, and the editor lists the pair each issue
will launch with. A role left on Inherit keeps its usual badge, including
`mixed` when the typed issues resolve to different models. **Reset Ticket**
or **Reset Worker** puts one role back to Inherit and leaves the other.
**Done**, or `Esc` inside the editor, closes the editor and keeps the
choices. Everything works by tap and keyboard, with no hover.

The choices apply to every line of that launch and are kept with each line:
a line the board's model resolves later, and the answer you give to a line's
clarifying question, launch with the pair the line was sent with, even after
the editor has moved on or a later launch has started. A launch with no
failed line clears the choices it was sent with, unless you changed them
since, and so does closing the drawer, so the next launch uses your saved
settings. A launch you asked for
while dictation was still transcribing keeps the choices you had when you
asked. If you change the issues or pick another project before the
transcript comes in, or a Flow queue or graph row's Launch action adds an
issue, nothing launches until you press Launch again, and the drawer says why.
None of this writes to `workflow.json`, `config.json`, `.inspan.json` or
`AGENTS.md`.

An explicit choice is never swapped for another model. When the models
refresh and an instance, model, effort or pool you chose is gone, or the
instance can no longer launch, its badge reads `unavailable` with a red dot,
the editor shows the value marked `(unavailable)` and why, and Launch refuses
to send until you pick another or reset the role. An answer to a clarifying
question refuses the same way. The models refresh when you open the editor,
and again before Launch or an answer refuses, so once you sign in to an
instance the next press launches with it. A launch or an answer that carries
a choice also waits for a refresh still under way and checks its lists.
While T3's lists can't be read, the editor, the badges and these checks use
the last lists that could. If you change the issues, a project or a choice
during that second check, nothing launches until you press Launch again.
When the service refuses an explicit Ticket choice, that line's result says
why and launches nothing, and for a launch from the box the choice stays in
the editor so you can change it. When it refuses one for an answer to a
clarifying question, or for a line the board's model resolves later, the
refusal shows on that line, and you send the line again to choose another. A
Worker choice is checked when the ticket looks up its worker model: an
unavailable one comes back as a problem with no model to use, so the ticket
cannot fall back to the default.

### Focus

Focus is for working through the queue. The Focus button in the Needs you
header, or `f`, fills Dispatch with Needs you and docks
[the inspector](#the-inspector) beside it, with the selected item's details.
The selected item is the one open in the inspector, else the card with focus
or the one you focused last, even behind **Show all**, else the first card. Pick another card with a
click, or with `j`, `k` and Enter, and the details beside the queue follow it
while keyboard focus stays on the card. The docked inspector is not modal: the
queue stays usable, the single-key shortcuts stay on, and nothing dims. When
the selected card is answered elsewhere, the dock says so, or keeps showing
its ticket while that ticket runs. With no card
waiting, or a filter that hides them all, it says that too, and it shows the
selection again once a card is back in the queue. The
Focus button or `f` again, `Esc`, **Back to overview** in the dock, or the
browser's Back puts back the layout you had in one step: the same pane sizes,
the pane that was maximized before, the same folds, and the inspector open
only if it was open before. Selection, keyboard focus, reply drafts, each
pane's scroll and the filter carry over both ways, and Focus never saves or
changes a layout, the Workspace layout's sidebar or a preset of your own. New
asks and asks answered elsewhere update the queue in place but never switch
Focus on or off. Restoring Needs you, Overview in the Workspace sidebar, a
jump to another pane such as a `g` key, Edit layout or another view ends
Focus where that action leaves things. A reload starts in the overview. Focus
is not offered on the phone layout, at 720 px and
below or on a short touch screen such as a phone held sideways.

### Dispatch layouts

On Dispatch, the **Glance** button in the top bar switches to the compact
overview. Select it again to return to the previous preset for this width
in this browser, or Stacked Dispatch if there is no previous preset available.
Leave Focus to see the button. On a phone, tap the **Dispatch** tab and choose
**Glance** instead.
If the saved layouts fail to load, press **Try again** beside the message
to enable the button. If this browser can't keep a copy of your changes,
the button leaves your layout in place. Open **Menu** > **Edit layout**
and save the arrangement as a named preset before switching.
The board also remembers the return preset in this tab, so Back and
Forward keep your latest choice if local storage becomes unavailable.
If the tab can't save it either, the board tries the current history entry
for reloads. If that fails, use **Edit layout** > **Presets** to switch manually.

On larger screens, **Edit layout** in the top bar's Menu opens a bar
over the panes:

- **Presets** picks an arrangement. The built-in ones are Stacked Dispatch,
  which stacks Needs you, then Initiatives, then Issues in
  progress beside PRs in progress; Classic 3-Column, with Needs you, Issues in progress and
  PRs in progress as three columns; Split Triage, with Needs you beside
  Issues in progress; and Glance, the default, with a compact Needs you over Initiatives,
  and Issues in progress and PRs in progress as tabs behind Initiatives
  (see [Glance](#glance)). A width class with no saved layout opens in Glance.
  Once you pick a preset, change the arrangement or press **Reset**, the
  class keeps that preset, Stacked Dispatch included, through reloads and
  upgrades. A pane that a preset leaves out stays hidden until
  you show it. The presets you saved follow the built-in ones. Picking a
  preset you changed earlier in this bucket, such as by hiding a pane, brings
  those changes back; this browser keeps them. A preset you saved under a
  built-in's name shows as, for example, "Glance (saved)".
- **Save preset** saves the current arrangement under a name of up to 60
  characters. Saving under a name you already used replaces that preset.
  The changes you saved move to the saved preset, so the preset you started
  from comes back with its own arrangement when you pick it again.
- **Reset** puts the current preset's own arrangement back and forgets the
  changes kept for it. It waits until the board has first read the saved
  layouts, so it never saves the preset shown before they arrive, and if
  that read fails the bar says so and offers **Try again**.
- The pane buttons show or hide each Dispatch pane, and the board always
  keeps one. **Dock** brings a pane from another view into Dispatch: New
  issues, Activity, Finished, Dependency graph, Flow queue, Flow runs or
  Launch routing.
- **Done** or `Esc` ends editing.

#### Glance

On a phone, tap the **Dispatch** tab and choose **Glance**. On larger screens, select **Glance**
in the top bar. The desktop overview needs the **Initiatives** pane.
If you hid it, choose **Menu** > **Edit layout**, turn on **Initiatives**
and press **Done**. Finish editing and restore any maximized pane to
see the overview.

- Read the headline for the state of the work in view. A project can
  have a blocked task and a worker running on something else. Glance
  highlights the cause next to the blocked project. Open that row to
  see the work and its dependencies.
- The worker count covers the whole board. On busy boards, **Running**
  names the projects if they fit and account for every running worker.
  Select it to see the workers. A ticket can be active without a worker.
  A waiting ticket holds its execution slot until it has been
  [idle](config.md#idle-tickets) for `flow.idleReleaseMinutes`.
- **Last hour** counts recorded merges and ticket starts. A busy board
  can show just the latest event and its age. Open that event for the
  timeline and source links. A merge can have a title, a linked ticket
  or just a pull request reference. A merge alone never means that
  dependent work has resumed.
- **Current work** includes initiatives with open tickets or queued work.
  **All groups** adds unstarted and completed initiatives and one group
  for standalone work. Glance starts on All groups if only those groups
  remain. Glance also flags running standalone work and blockers
  outside Current work.
- Each project counts once. Follow the lines to the status labels. An
  arrow means moving, a stop means blocked, an exclamation mark means
  stalled, a circle means a request, two bars mean waiting and a check
  means done. Lines share a stroke when space is tight or more than 16
  groups are in view. The labels always give the counts. Select a count
  or its line to see matching projects under that count. The headline
  stays in place. Select a different status to switch lists. Select the
  same count again, choose **Clear filter** or press `Esc` in the overview
  to return. **See all** expands a short list.
- A line pulses briefly when the board reports running work. The text
  stays visible with reduced motion. If all Glance knows is how long a
  ticket has gone without progress, it says the cause is unknown.
  Known waits include PR checks and snoozes with wake times.
- On a larger screen, select a project to read its progress and blockers
  right there. **Collapse** or `Esc` closes those details. Choose
  **Open full inspector** to follow a dependency or see every ticket.
  On a phone, tapping the project opens the inspector. Use Back to
  return to the same project. **Initiative details** takes you to the
  list below. Progress counts issues done, such as `3/8`.
  A **+** marks a lower bound, as in `3/8+`. With no known total the
  row shows an open count instead. A progress bar appears only when the
  fraction is known and there's room. Glance shows **Completed** once
  the flow confirms completion. All counted issues can be done while
  a launch still waits.
- **For you** shows the first request, its target and how many are due.
  A single project can have several requests. On busy boards, scroll
  down for more or use **See all** to expand a longer list. The count
  includes requests outside Current work until you pick a status, which
  limits it to the selected groups.
- If a request accepts either a screenshot or a written answer, the
  preview may show just the written option. Open the request in **Needs
  you** to review the options and age. Use **Full message** there to
  check the original wording. Opening a request sends nothing. Back
  returns to the same request if it's still available. When nothing
  is due, snoozed requests stay separate.
- **Since your last visit** or **Since** followed by a time highlights
  changes to projects the browser saw on both visits. Expand it to see
  the previous and current states, including changes in worker count.
  A project can have fewer prerequisites and still be blocked. Glance
  compares those counts when both visits show the full list for the
  same issue and every prerequisite has a known status. Resolving an
  ambiguous blocker reference alone does not count as new work.
  Select a change to inspect the project.
  **Review** jumps to requests that are due now and were absent from
  the previous visit, even if merge history has gaps. A request moving
  to another ticket still counts as the same request. Counts for starts and
  merges require a complete history for that interval. Visits can miss
  intermediate changes.
- Glance remembers a visit after the heading stays in view for 1.5 seconds
  on a live, unfiltered board with no updates on hold. This browser keeps
  one local record of times, hashed identifiers, counts and states for
  up to 256 initiatives. It also remembers hashes for the open requests
  and for events recorded in the same second as the snapshot.
  It stores no request text or project names in that record.
  A different browser, a restart of the board service, a record older
  than seven days, blocked storage or unavailable browser digest support
  gives you a fresh view.
- Search and board filters narrow the work and the changes in Last hour.
  A matching initiative keeps its tickets, workers and blockers even
  when the filter hides a request. Glance says how many requests are
  hidden. The overview still counts workers board-wide.
- The **workers running** and **open tickets** links below the rows cover
  all matching groups, including Standalone. Open tickets include launches
  waiting to join and epic watchers. A ticket with two running workers
  adds one ticket and two workers. Select either count, then a ticket or
  worker to inspect it.
- **Board stale** means the flow needs a fresh read. **Board offline**
  marks the last known work. If Inspan fails to read a thread's status,
  a live board can say **Worker status unconfirmed** and label the
  worker count **Last known**. The running worker list
  leaves out an unconfirmed worker until its next successful read.
- While you hold the list, a group that leaves keeps its place and drops
  out of the counts. If someone else resolves the request you’ve focused,
  its link keeps focus and reads **Request changed**. Select **Show updates**
  to refresh the list.

On a phone, scroll below the overview for the cards, timeline and
initiative table. The **Initiatives** tab also opens the table.

- **Show all** opens the full cards in Glance and **Show fewer** folds
  them. Drafts and pending replies stay open so you can keep writing or
  press **Undo**.
- **Last hour** plots recorded merges above ticket starts in two-minute
  intervals. Drag across the bars for counts, then tap an interval for its
  changes. Once selected, use **Previous interval** and **Next interval**
  to step through the hour. With a keyboard use the arrow keys, Home or
  End, then Enter. Escape clears the selection. **Latest** lists the three
  newest changes.
  Tap a linked title for its source, or **See all** for the full list.
  The bars count only listed events. When you hold the list and the hour
  advances, the chart shows the original intervals in local clock time.
  Choose **N new** or release the hold to see arrivals in the chart and
  list together. A partial record can have more changes than the chart
  shows. **Unknown** means the record could not be read.

On larger screens, each width class with no saved layout opens in Glance.
Use **Glance** in the top bar to return to your previous preset. To go
straight to the full panes, choose **Menu** > **Edit layout**, pick
**Stacked Dispatch** under **Presets**, and press **Done** or `Esc`.
The board remembers the selected preset for this width class across browsers,
reloads and upgrades. **Reset** restores the current preset's arrangement.
To read every ask in full without leaving Glance, press **Show all** beside
the due count, or use Focus or Maximize on Needs you.

Scroll past the overview or choose **Board details** to reach the panes.
For a long request, the full card can extend below the first screen.
Scroll up over either pane. A long list scrolls first, then the page
moves when the list reaches its top. **Back to overview** in the Needs you
header returns to the top and clears the selected status. Your search
and the choice of Current work or All groups stay in place. If you hide
Needs you and keep Initiatives, the button appears above the panes.

- **Nothing due:** Needs you is one line, such as "Nothing needs you now",
  with the snoozed cards behind a disclosure such as **2 snoozed**. It only
  says that when it can tell: while the board is loading, offline or stale it
  says so instead, and when the filter hides due cards it says how many, such as
  "2 due, hidden by the filter". Replies the board did not send show as
  "Nothing due · 1 reply not sent" with the notice above.
- **Work due** shows the total, such as "3 due · 1 reply pending",
  counting the asks the filter hides. On larger screens the highest-priority
  ask opens in full below the line. It shows the target, age, answers and
  what each answer does. The [context menu](#context-menus) offers **Inspect**
  and either **Full message** or **Review exception**, depending on the card.
  A reply waiting to send keeps its card and Undo in place while it counts
  down, and the next ask is listed in full beside or below it; in a short
  window that can be below the area until the reply has gone. Then, once the
  pane is not in use, the next ask moves to the top. **Show all** lists every ask, and a card
  with a draft, a reply in flight, a refused reply or keyboard focus stays
  listed when the list folds back. An ask whose target is unclear says "Which one: …?"
  rather than picking one. Focus, or maximizing Needs you, turns the compact
  view off: Needs you shows its first asks and **Show all**, as in the other
  presets.
- On larger screens, until you drag its border, the area grows to fit the top ask, up to 60% of
  the dock or more when the top ask's answers need it, and gives the room back
  to Initiatives when the ask is answered. On a tall window, where every
  Initiatives row fits in less than the other 40%, the area can grow past 60%
  into the room Initiatives does not need, so **Show all** lists more asks
  before it scrolls while each initiative still shows whole. When the asks
  need more than that, Needs you scrolls.
  It holds still while the pointer or keyboard focus is in it: a new ask
  waits behind a "1 new" button. While the pointer rests on another pane,
  the area waits to grow, so nothing moves under the pointer. If the top
  ask has no room to show yet, such as the first ask arriving while you
  point at an initiative, the line names it with its action and target,
  and a click or Enter on that name brings the ask into view.
- **Last hour:** one line at the top of Initiatives says what moved in the
  last hour, such as "Last hour · 3 PRs merged · 3 tickets started · as of
  13:25", from `history` in `/api/state`. Merges and ticket starts count
  apart. A merge counts from when inspan saw it merged, which can be a few
  minutes after the forge merged it, and a start from when its ticket opened
  on the board, so a ticket that has since finished still counts. The time
  after "as of" is when inspan read the hour. Each event leaves the line an
  hour after inspan saw it, on its own timer, with no new update needed.
- The line counts only what the filter keeps, or says "No changes match the
  filter · 3 hidden", or "No listed changes match the filter" when inspan
  sent only the newest 50 of a kind and the filter cannot check the rest. It
  says "No recorded changes" when inspan read the hour and found nothing, and
  "Unknown" when the read failed; Needs you and the initiative rows work
  either way. "partial" after the counts means the record has a gap:
  recording started inside the hour, the last full merge check is too old,
  the board is offline, or a merge failed to save. A `+` after a count, such as `50+ PRs merged`, means
  at least that many: inspan sends the newest 50 events of each kind, so the
  filter cannot check older ones, and once the hour moves on the board cannot
  tell which of them have left it.
- When the Initiatives pane is wider than 760 px, the chart beside **Last
  hour** groups the listed merges and ticket starts into two-minute intervals.
  The "list capped" label means the chart can show only the newest 50
  events of each kind. It can appear alongside "partial". Hover over a bar
  for counts or select it to see the events and their links. The chosen
  interval holds its events while you read them. If the hour advances,
  the chart shows the original intervals in local clock time.
  With the chart focused, use the arrow keys, Home or End, then Enter.
  Press Escape to clear the selection. The chart stays blank if no changes
  were recorded and disappears if the history is unavailable.
- Click the line, or press Enter or Space on it, to list each event, newest
  first: when inspan saw it, with the forge's merge time in its tooltip;
  Merged or Started; and the work item, linked to its evidence. A merge links
  its PR and names the tickets it belongs to; a start links its ticket's
  thread, or its issue once the thread has left the board. Below the list,
  notes say what each gap leaves out, how many events the filter hides, and
  when the list shows only the newest 50 of a kind. While the pointer or
  keyboard focus is in Initiatives, or the pane is scrolled, the open list
  holds still: a new event waits behind an "N new" button, one that has
  passed the hour stays in place, marked "no longer in the last hour", and
  one that left the list for another reason, such as a newer event pushing it
  past the newest 50, is marked "no longer listed". The counts wrap rather
  than cut off, and while open the line keeps room for two lines, so a count
  that wraps does not move the list. Below 520 px the line leaves out "as
  of". While the board is offline, the open list says since when, and that
  changes after the last read are not shown.
- **Initiatives:** each initiative is one line of the same height at every
  width, with its name, its health, its issues done out of the known total,
  the constraint on it now, its milestone from the last hour, and its
  capacity. The total comes from
  [the flow's rollup](#initiatives-bottlenecks-and-waiting-causes), so a run
  or an epic reads like `3/8 done` while the flow is on, with a bar that
  fills toward the total, and an epic whose sub-issue list GitHub cut short
  reads `2/5+ done`. A ticket that reaches the board before the rollup
  counts it raises the total, so the bar and the count agree. A track, a
  milestone, a repository, an epic with the flow off, and a Jira or GitLab
  group read like `2 open · ? total`: the flow counts neither their closed
  issues nor their total, and a pull request's step never stands in for
  either. Standalone work counts its open tickets, such as `2 open`. An
  initiative with queued work and no open ticket has a row too, after the
  initiatives with open tickets: a run or an epic reads done over total, and
  any other counts its open issues with no ticket, such as `2 open · ? total`.
- The constraint gives, in this order and cut short to the line: what
  stopped, as Needs investigation names it, such as `Worker failed 1h ·
  widgets#50`; a link to an ask in Needs you that the stop does not already
  carry, or to a launch offer waiting on your answer; launches under way and
  the ready issues waiting to launch, with the wait Flow Queue gives the one
  it would lead with, such as `2 ready · execution slots full`, `ticket cap
  full`, `flow limit full`, `run slots full`, `run paused`, `run starts it`,
  `launch offered` or `launch off`, left out while the flow read is stale or
  failed; for an initiative with no open ticket, its issues blocked in the
  flow, with the wait of the first one Flow Queue lists, such as `1 blocked ·
  open blocker` or `2 blocked · open PR`, the wait again left out while the
  read is stale or failed; then the facts the full table's attention column
  gives, such as a snooze, leaving out a silence the stop already names. The
  whole line is in the constraint's tooltip. When the line is cut short, the
  launch state and the facts give way first, then the stop's issue, then the
  link, which keeps a short stub you can still click. The stop's reason stays
  whole unless the column is too narrow for it and that stub.
- When the constraint is down to one running ticket, and
  [`decisions.activity`](config.md#board-decisions) labeled that ticket's
  latest progress note, a chip with the label, such as `Waiting for CI`,
  follows the running fact, as Issues in progress shows it beside the state
  pill. Its tooltip says the label comes from that ticket's latest progress
  note. A line that names a stop, an ask, a launch offer, launches or ready
  work, or more than one fact shows no chip, and neither does a running fact
  two tickets share. Neither does a ticket that is
  paused, or a worker that is paused and sent the latest note. A latest
  message that is not a note, or a note with no valid label, shows none
  either: Glance never classifies text itself. The chip never takes room
  from the fact: when both do not fit, the chip drops out whole. The order,
  health, counts, done total, capacity, asks, snoozes, Needs investigation
  and every action read the same with labels present or absent.
- When the constraint is down to one quiet ticket's idle or silent fact,
  a chip may say what it waits on. An open pull request with pending
  checks gives `Waiting for CI`. A queued pull request gives `Merge queue`
  and the overview says `In the merge queue`. A ticket waiting for a
  readiness decision shows `PR readiness`. For that same PR the overview
  adds `Last known` and `CI pending` or `Queued for merge` only when the
  observed commit matches the one being checked.
  With no PR wait, if every open wait on the ticket and its open workers
  has the same sure [wait reason](config.md#wait-reasons) from the
  decision provider, the chip reads `Likely waiting for approval`, `input`,
  `CI` or `review`. A dashed border and italic text mark the inference.
  The tooltip names the source, such as the PR checks, queue status or
  the provider and the wait's own words. A ticket with a card, a paused
  ticket or worker, a snoozed ask, or a fact two tickets share shows no
  chip. Inspan skips the inference when the wait reasons disagree, the
  answer is uncertain or the ticket or worker has a protocol wait.
  A line that shows an activity chip keeps it. Like the activity chip,
  the wait chip drops out whole when space runs short. It leaves the
  order, health, counts, done total, capacity, asks, snoozes, Needs
  investigation and every action the same.
- The milestone, after the constraint, is the initiative's most useful change
  in the last hour, from the same record, filter and timers as the Last hour
  line: its newest merge, or with no merge its newest ticket start, such as
  `Merged widgets#81 +2 13:02`. A change the board can link to its evidence
  comes before one it cannot, and the work item links as in the Last hour
  list. `+2` counts the initiative's other changes in the hour, and the time
  is when inspan saw the change. The tooltip says the same, with "at least"
  when the Last hour line lists only part of the hour. A change shows on a
  row only when its ticket is confirmed on that initiative:
  - the board places the ticket on that row,
  - the flow's rollup lists its thread,
  - the flow's graph puts its issue on that initiative, or
  - with no graph entry, its recorded parent issue is the epic of exactly
    one row.

  Under a filter, a change shows only on the rows of the tickets the filter
  matches. Standalone work, a repository group, and a change no initiative
  claims show only in the Last hour line. A milestone never changes done
  over total, the bar or the health, so an effort at `3/9 done` that starts
  two tickets stays at `3/9 done`. The milestone takes its room from the
  name, never from the constraint: the constraint is as wide as it is with
  no milestone and keeps its order, so an ask, a stop, a silence, a snooze or
  a launch wait such as `2 ready · execution slots full` stays whole wherever
  it would with no milestone. When the column is narrow, the time and the
  `+2` give way first. Under 140 px it shows a merge or launch mark in place
  of `Merged` or `Started`, which a screen reader still reads. Narrower
  still, the rest of the reference, such as the repository name or Jira
  project key, gives way before the number, as in `widg…#81`, and a number
  of up to seven digits stays whole with a suffix such as ` (2)` from 881 px
  up. A milestone leaves its row
  when its change leaves the hour, and the next one takes its place. While
  the rows hold still, a held row keeps its milestone and your focus on its
  link as long as the change is still that row's, and its `+N` follows the
  hour. When the change leaves the hour or the row, the row shows its
  current milestone, which then holds in turn, or stays empty until the rows
  move again. A failed read empties the cell only until the next good read.
  When the link changes, focus moves to the row's inspect button without
  scrolling, so Enter never opens a different work item. When the hour reads
  Unknown, no row shows a milestone.
- The capacity, such as `2 workers · 3 slots`, counts the running workers
  apart from the execution slots the initiative's tickets hold, as the
  telemetry line does. Narrower panes narrow the health and done columns
  at 1120 px, drop the milestone and the capacity at 880 px, the bar and the
  health word at 640 px, keeping the health mark, and the constraint at
  420 px.
- The Needs investigation heading, with its count and a tally such as
  `1 failed · 1 silent`, stays at the top of the pane while the list
  scrolls, and the decision area stays above the pane. When the pane is too
  short to show its first row whole, such as at 150% zoom with an ask open,
  the heading scrolls with the rows, so a row with keyboard focus is never
  hidden under it. `j`, `k`, Enter and
  "Skip to Initiatives" reach the rows as in the other presets, and a live
  update holds the rows the same way. The other presets keep the full
  Initiatives table.
- In desktop Glance, click or tap a row or press Enter on it to read
  details directly below it. The row's **Inspect** button and **Open full
  inspector** both open [the inspector](#the-inspector). It shows the
  initiative's asks in Needs you, each snooze on its
  own, its stops, its tickets with their current step and latest note, its
  PR chain and its blockers. The decision area stays on the board behind it,
  and the inspector's top bar keeps the Needs you count, or says
  `Nothing due · 2 snoozed`. Closing it, with Close or `Esc`, puts focus back
  on the row, or on the row that took its place when a live update removed
  it, and leaves the filter, the snoozed list, reply drafts and the scroll as
  they were.
- On larger screens **Issues in progress** and **PRs in progress** are tabs behind
  Initiatives, below Needs you. Every ticket and pull request is a tab away,
  and the two lists take no room until you open one. Click or tap a tab, or
  move along the tabs with the arrow keys and press Enter. They are the same
  panes as in Stacked Dispatch, with the same rows, inspector and actions. A
  quiet group starts folded, as it does there, and a click or tap on its
  header opens it. Tickets that belong to no initiative are under Standalone
  in Issues in progress, and pull requests that no ticket claims are under
  Standalone in PRs in progress. `Esc` on the open tab or in its list brings
  Initiatives back and leaves focus on that tab, though while the inspector
  is open, `Esc` closes the inspector first. Each list keeps its own filter,
  grouping and scroll when you switch tabs or presets. A Glance layout saved
  before these tabs existed gets them when it loads, and a tab you take off
  under **Edit layout** stays off.

- On larger screens, Tab reaches the top ask's answers, **Show all** and
  the snoozed disclosure, and Enter or Space opens the disclosure.
  "Skip to Initiatives" moves focus to the first row, Needs investigation
  first; `j` and `k` move between rows, Enter opens the row's details and
  `Esc` closes them. On the tabs above Initiatives, the arrow keys move
  between Initiatives, Issues in progress and PRs in progress, Enter opens
  one, and `Esc` brings Initiatives back. Browser zoom shrinks the window
  the board lays out for: a 1280 by 800 window at 200% zoom is 640 px wide,
  so the board shows the phone's bottom bar.
- **Snoozes:** a snoozed ask leaves the Needs you count and waits behind the
  line's snoozed disclosure, such as **2 snoozed**. Opening it lists each
  snoozed ask with its ticket, when it wakes and its ready-when note, each
  with a **Wake now** button. An initiative whose only open asks are snoozed
  reads `Snoozed`, and its constraint says how many, such as `2 snoozed`.
  Its details list each snooze on its own line with its own wake time, so
  two asks snoozed for different spells on one initiative wake apart. At its
  wake time an ask comes back on its own. The line counts it, and it takes
  its place among the due asks, leading only when it outranks them. While
  the pane is in use, the ask on top stays where it is and the woken ask
  joins the list behind it, under **Show all**. An open snoozed list keeps
  the woken ask's row, marked **Awake**, until you move away, so nothing
  below it moves ([Snoozing a card](#snoozing-a-card)).
- The [filter bar](#filtering-the-page) narrows the work in Glance.
  The decision line keeps the total due and says how many of them the
  filter hides, such as "6 due · 4 hidden by the filter", or "1 due, hidden
  by the filter" when it hides them all, and the top ask is the first one the
  filter keeps. The snoozed disclosure counts only the snoozed asks the
  filter keeps. Initiatives, Needs investigation, the Last hour line and each
  row's milestone show only what the filter keeps, so "atlas" leaves the
  initiatives with `acme/atlas` work and counts only its merges and starts.
  Go to card in an initiative's details says when the filter hides that ask.
- **Timing:** the decision line, the Last hour line and the rows each
  follow their own clock. A new ask counts in the line at once; only its
  tile waits behind "1 new", while the pointer or keyboard focus is in Needs
  you. The Last hour line and the milestones follow the record and its
  timers as described above. Initiatives rows, their health and their order
  hold still while the pointer or focus is in the pane, for 5 seconds after
  a touch or a scroll in it, and while it is scrolled away from the top, as
  in every preset. So a row's health, such as `Blocked on you` after a
  blocker arrives, catches up once you scroll Initiatives back to the top
  and leave it, while the line above already counts the ask.
- **With inference off:** with `decisions.provider` set to `off`, or
  [`decisions.activity`](config.md#board-decisions) left off, the board
  labels no progress note and infers no wait reason. This removes the
  activity chip and the `Likely waiting for …` chip. The
  decision line, every ask and answer, the snoozes, Last hour and the
  milestones, each row's health, done total, constraint and capacity, Needs
  investigation, the details, the tabs, and `Waiting for CI` from a pull
  request's own checks all work the same.

Switching between Glance and another preset keeps the filter, reply drafts,
replies counting down to send, each pane's scroll and the changes you made to
the preset you left.

While you edit, drag a pane's tab to move it. Resizing works at any time.
Each pane keeps a minimum width. When the panes side by side need more room
than the window has, even with the Workspace sidebar folded to its rail, they
keep those widths and the dock scrolls sideways. Picking a pane in the sidebar
scrolls it into view.
The board saves every change at once, for the width class you made it at:
tablet up to 1120 px, desktop up to 2199 px, or ultrawide. Each class keeps its
own preset and arrangement in the service's `store.db`, so another browser on
the same board opens the same layout, and this browser keeps a copy to show
before the service answers. A saved preset is offered in every class. When a
save fails, the board shows "Layout not saved" and the reason. The
`/api/board/layouts` routes in [HTTP routes](#http-routes) read and write them.

## Dictation

**Ask your agent** and each decision card's own-words reply have a microphone
button. It records you, shows the words as T3 Code hears them, and puts the
text in at the cursor. The speech runs on the T3 Code server on this machine,
through Inspan, so the board needs no speech model of its own and the browser
never sees T3 Code's token.

Dictation needs:

- a T3 Code with its Voice API and a speech model installed, under Settings,
  Voice in T3 Code;
- a browser that can record from a microphone and run an AudioWorklet.
  Browsers allow the microphone only on `http://127.0.0.1`, on `localhost` and
  over HTTPS, so a remote board needs [Tailscale Serve](#tailscale-serve) or
  another HTTPS proxy. Over plain `http://` to a network address the button
  stays off;
- your permission to use the microphone, which the browser asks for the first
  time.

The board reads T3 Code's voice status when Ask or a reply first opens, and
again once it is 30 seconds old. When dictation cannot work, the button stays
visible but off, and hovering or focusing it says why: the browser cannot
record here, T3 Code cannot be reached, speech is not supported on the T3 Code
host, or no speech model is installed. A click on an off button checks again
and shows the reason under the field.

To dictate:

- Click the microphone. A **Recording** pill shows the time and a level bar
  while you speak. A line under the field shows the words: the settled ones in
  full, and the guesses that may still change in muted italics.
- **Stop**, or the microphone again, finishes. The board waits for the last
  words, then puts the text in at the cursor, or over the selected text, with a
  space on each side where one is missing. Text you typed stays, and if you
  typed while recording, the text goes where your cursor is now.
- **Cancel** or `Esc` drops the recording and leaves your text as it was. `Esc`
  cancels only the dictation and does not close the reply box or Ask.
- Enter, **Ask** or **Send** while recording stops the recording, waits for
  the text, and then sends once. In Ask, Shift+Enter adds a line, and the box
  grows with the text.
- While you record or the text is on its way, the single-key shortcuts stay
  off.
- A recording stops on its own at five minutes.

By default T3 Code cleans the transcript up before it goes in, with its default
cleanup instructions: punctuation, capitals, filler words and spoken
corrections. Untick **Clean up** in the recording bar to put the words in as
heard; this browser remembers the choice. **Skip cleanup** while the cleanup
runs puts the transcript in as heard at once. If the cleanup fails, the
transcript goes in as heard and a note says so. The names of the repositories,
projects and contexts on the board go along as vocabulary, so T3 Code spells
them right.

When T3 Code reports `supportsStreaming` or `supportsBufferedStreaming` for its
speech model, the board streams the audio in half-second chunks, at most two waiting for T3 Code at a time, and shows the words live.
Otherwise it records first, sends the whole recording when you stop, and the
line under the field says so. It falls back to the same one-shot path when the
live stream cannot open, as with a T3 Code served over `https://`, which Inspan
does not stream from.

A decision card you are dictating into keeps its reply box open, and a live
update does not clear it. If the decision changes while you dictate, your text
still goes in and the reply is not sent on its own. A note asks you to check
that the reply still fits, and it stays until you close it, whether the text
went in, you cancelled, or the transcription failed. Dictating again before you
edit the reply or close the note still holds the reply back from sending on its
own. A card answered elsewhere stays, dimmed, until you finish.

When something goes wrong, your typed text stays as it was and a message under
the field says what happened. A blocked or missing microphone says how to fix
it. When T3 Code reports `speech_busy` because another transcription is
running, **Retry** sends the same recording again. When the voice connection drops after it
opened, the recording stops, and **Retry** transcribes what you recorded in one go.

The audio comes from a small AudioWorklet that Inspan serves at
`/pcm-worklet.js`. It turns the microphone into 16 kHz mono samples and sends
nothing itself. It loads from the board's own origin, so the page's
Content-Security-Policy allows it with `script-src 'self'` and no `blob:` URL.
The voice routes are in [HTTP routes](#http-routes).

## Settings

Open **Menu** and choose **Settings**. On a wide screen, **Overview** shows
the shared launch models and whether each can run now, your browser
preferences and common board settings.
Choose a row to go straight to its controls. Use the sidebar to browse all
sections. Up and Down move between sections, Home and End go to the first
and last.

On a phone, choose a section from the list. Expand **Advanced** for providers,
the API key, runtime limits, tools and JSON. Use the back arrow to return to
the list, or tap the section name at the top to switch directly. Moving between
sections keeps your edits. On a phone, **All keys (JSON)** shows the service
file path at the top.

Use **Search settings** or press `/` outside a text field or selector.
Try `undo`, `reviewer model` or a key such as `board.feed`. Use the arrow keys
and Enter, or pick a match. Settings opens the section and focuses the
control, even inside a closed group, pool or workflow section. Esc clears
the search first.

Rows with an arrow show the current value or a short description. Open
**Board** → **Move to Settled** to change how long finished tickets stay in
view. Close the row to see the new duration. **Unsaved** marks a pending
change. **Needs attention** marks a problem. Saving with an invalid field
opens its group and takes you to it.

To change the layout for one browser, choose **Change only this browser**
beside **Default layout**. **Change the board default** takes you back to
the shared setting. Browsers following the board default pick it up on reload.

| Group | Section | What you can change |
|---|---|---|
| Board & appearance | This browser | [Appearance, density and layout](#this-browser) on this browser |
| | Themes | [Themes](#themes) for the board, including theme chat and imports |
| | Board | Default layout, link handling, undo time, activity feed and checks for pull requests and questions |
| | Access & pairing | Connection mode, origin, pairing, allowed logins and who can edit the service settings (`board.remote`) |
| Shared models & automation | Launches | Ticket, Worker and Ask models, repository and project overrides and launch permissions (`board.runtimeMode`) |
| | Workflow | Review, passes, credential renewal, delivery, tiers and role bindings in [the workflow config](config.md#the-workflow-config) |
| | Flow queue | Launch mode, open ticket and execution limits, repository discovery, opt-in filters and file conflicts |
| | Pools | [Model pools](config.md#pools), their members and [instance reserves](config.md#instance-reserves) |
| | Messages & nudges | Link timing, wake events, body and reply limits, digest length and the `roles` JSON editor |
| Advanced | Decisions & provider | The [decision provider](config.md#board-decisions), activity labels, reply checks, [launch suggestions](config.md#launch-suggestions) and the [local model](#local-model-sidepull) |
| | TypeSafe & API key | [TypeSafe](config.md#typesafe) access, model, region, timeout and [API key](#the-typesafe-key) |
| | Runtime | Timeouts, run limits, watcher interval, hold limits and update checks |
| | Tools & upstreams | Blocked tools (`deny`) and the `upstreams` JSON editor under **MCP servers** |
| | All keys (JSON) | The whole service file and a read-only view with defaults filled in |

A dot in the sidebar or **Unsaved** in the list marks sections with edits.
When there are service changes to apply, the footer shows **Save settings**.
It applies pending service edits together and lists the affected sections. Model pickers, workflow sections and the TypeSafe key
have their own save buttons. Browser preferences take effect immediately.
Applying a theme changes it for everyone using the board.

A loopback connection gives you the full settings dialog. A remote board
gets it only when its own `GET /api/settings` answers 200. All of the following
must hold.

- `board.remote.mode` is `"tailscale"`.
- The Tailscale login is in `board.remote.settingsUsers` or, when that list is
  empty, is the host's own Tailscale login.
- The request arrives over HTTPS with `X-Forwarded-Proto: https`, as
  Tailscale Serve sends it.

Any other remote board, including a pairing-mode session and an allowed
Tailscale user who is not a settings user, gets 403 from the
[settings API](#settings-api), and its Menu opens Settings with only the
Ticket, Worker and Ask model pickers, [This browser](#this-browser) and
[Themes](#themes). A 503 means the owner check could not read the host's
Tailscale login. The board shows the same limited settings and asks again
the next time Settings opens. When the check answers 200 while that
smaller dialog is open with focus in This browser,
the full dialog opens on This browser with the same control focused. See
[Board settings](security.md#board-settings) for why, and for what a remote
read returns.

When the server refuses the session while Settings has unsaved edits, the
board keeps them in the tab's session storage and puts them back in Settings after
you sign in again. Edits under `upstreams` and the raw text of the All keys
editor are never stored. When any other part of the draft looks like a secret
(a key name, a value or a pool name), none of the service settings are kept,
and a workflow slot whose text looks like one is left out; Settings says when it
left something out. A conflict with a file changed on disk stays open across
the sign-in, so Save stays blocked until you resolve it.

Use **All keys (JSON)** for a key with no control of its own, such as
`board.ticketModel`. Hover over a field label to see its key. **Reset** takes
an explicit value out of the file so the default applies again. Settings
keeps keys you leave alone and writes a list as a whole. In Pools, choosing
a member can fill in the pool's driver. **Mixed drivers** moves the model
and effort between the pool and its members.

**Flow queue** previews the launch mode, [ticket cap](config.md#the-ticket-cap)
and [execution slots](config.md#execution-slots) as you edit. A blank slot
limit follows the ticket cap. **Ask first** and **Automatic** require a
**Flow ticket limit**. A ticket you launch by hand always counts toward the
ticket cap, and toward the flow limit only when its issue is
[in the flow](config.md#flow-slots).
**Release idle slots after** sets how long a ticket and its workers may run
nothing before it [frees its slots](config.md#idle-tickets). Enter `0` to keep
them.
Open **Ticket cap & execution slots** to see the valid slot range and
adjust both limits. **Off** keeps the queue visible and stops new launches
from Flow, including those in runs. To turn the queue off too, choose
**Off** and clear **Flow ticket limit**. The graph still works.

Under **Messages & nudges**, **Nudge after** sets the default idle interval
in minutes. The minimum is one minute. To pause nudges and escalations for
one thread, [snooze its open card](#snoozing-a-card) from the **More** menu.

**Repositories** shows whether Flow discovers repositories or uses an
explicit list. **Label & milestone filters** narrows which issues can enter
the queue. Issues that don’t match still appear in the dependency graph.

**Launches** opens with one line that counts which jobs can run, then a row
each for Ticket, Worker and Ask with the saved model and whether it can run
now, such as **Ready**, **At reserve**, **Over limit**, **Signed out** or
**Not set**. A model at its reserve still launches. A pool never spends a
reserve, so it says how many of its members are ready and **Cannot run** once
none is. **Usage unknown** means the instance keeps a reserve and T3 has no
usage reading for it. **Not checked** means T3 did not answer.
The bar shows the usage left on an instance, with a tick at its
[reserve](config.md#instance-reserves). When a job cannot run, its row gives
the reason.

Choose **Change** to edit a row in place. After an edit, **Unsaved** shows
the old and the new choice with **Discard** and the Save button, and the row
stays open until you use one of them. Each model saves
separately and applies on the next launch or question. Ticket and Worker
write `models.ticket` and `models.worker` in the workflow config. Ask writes
`config.json`, so its Save waits until you save or discard pending service
edits. Other service fields wait while Ask saves.

**Launch permissions** sets the runtime mode for new Ticket and Ask threads.
The explanation follows your selection. Use **Save settings** to apply this
change. A model's Save button only saves that model. To decide when work
starts, follow **Choose when Flow launches issues** to **Launch mode**.

**Worker launches** sets the model a ticket launches its pull request workers
with, as a specific model or a pool, like the ticket picker. The open row
names where the saved choice comes from: `user config` when set and `default`
when `models.worker` is unset. The default is the same one `wf.slot("models")`
gives workers: `claude-opus-5-5` at high effort when T3 offers it on Claude,
and otherwise the provider's default model, shown as "provider default".
**Use workflow default** removes `models.worker` from the user config, as
`printf '{}\n' | inspan setup write --unset models.worker` does, so the default
applies again. Repository and project overrides still apply. A save keeps
every other key in the workflow config as it was. When the workflow config
fails its checks, or names a version other than 1, the save writes nothing
and shows the checker's message.

In **Launches**, expand **Repository and project overrides** to see the
Ticket and Worker choices in effect for each target. The summary shows how
many targets have overrides out of all targets, including those that inherit
both choices. When a model has overrides, the link beside it takes you to
them. Choose a repository to set a default across worktrees with that
origin. Choose a T3 project to change just that
project, even if it shares an origin with another project or has no origin.
The board saves the project ID, so renaming the project leaves its choices
in place.

Expand a row and choose an instance, model and effort or a configured pool.
**Save ticket** and **Save worker** each write one role to your `repos` or
`projects` entry in [`workflow.json`](config.md#the-workflow-config). Choosing
a pool leaves its members alone. If that role already has a list, saving
a single choice replaces that list. **Clear ticket** or **Clear worker**
removes just that personal choice. The row shows what you'll inherit and
where it comes from before you clear it. When worktrees share an origin,
the compact repository row names the project it uses for the preview.
The preview excludes project choices. Other worktrees can have different
checked-in defaults. You can still clear a
saved choice if T3 drops the model or the project.

A project choice wins over a repository choice, which wins over the
read-only settings in `.inspan.json` or `AGENTS.md`. The row also shows
which profiles replace a role and what each profile uses. A one-time
launch choice wins for that launch. If the workflow config changes while
you edit, Settings keeps your draft and loads the current choices so you
can review them before you try again.

The board checks usage every minute while a model in the override editor
has a [reserve](config.md#instance-reserves) above zero. This includes
inherited and checked-in choices and models only a profile uses. The
warning appears or clears as usage changes, and your draft stays open.

**Workflow** shows the current choices for four [slots](getting-started.md#slots),
plus Tiers and Roles. Open a row or choose **Expand all**. Each slot saves
separately in [`workflow.json`](config.md#the-workflow-config), the same
file the Worker picker writes. The summary identifies a saved value or a
default. **View resolved configuration** shows the full slot description.
Warnings and errors appear in the section that needs attention. Use
**Restore default** to remove a slot from your user config.

| Section | Edits |
|---|---|
| Review | `review`: one installed skill, or **None**, which saves `null` and turns the review off. Below it, **Reviewer model** sets `models.reviewer` and **Review arguments** sets `review.args` (see below). Changing the skill or restoring the default also removes `review.args`. |
| Passes | `passes`: an ordered list of installed skills. **Add pass**, **Up**, **Down** and **Remove** change the list, and an empty list turns passes off. |
| Credential renewal | `credentials`: rows of a `match` pattern and the skill that renews it. Patterns use Rust regex syntax, so a pattern the checks refuse shows its error under its row. |
| Delivery | `delivery`. **Mode** picks `merge`, or `tag-deploy` and its deploy skill. **Steps (JSON)** edits the whole block as JSON, for `steps` and `closeAfter`. A config that already uses `steps` or `closeAfter` opens in Steps. Switching from Mode to Steps fills in the steps that mode stands for. |

The skill lists hold the skills installed for your user, under
`~/.claude/skills`, `~/.agents/skills`, `~/.codex/skills`,
`~/.gemini/config/skills` and enabled plugins. **Restore default** removes the
key, just as `printf '{}\n' | inspan setup write --unset <slot>` does.

**Per-repo overrides (n)**, under each section and under Reviewer model and
Review arguments, lists the repositories that set that slot apart from the
user setting, as a fold you open. Each row names its repository (the T3
project's title and the key, when a project has that origin) and its layer:

- **your repo override** is an entry under `repos` in `workflow.json`
  ([per-repository overrides](config.md#the-workflow-config)), which beats
  every other layer for its repository. It has **Edit** and **Remove**.
  Remove takes the slot out of the entry, and an entry left empty is removed
  whole. A setting the workflow config checks refuse shows the checker's
  message in red under its value, with Edit, so you can fix it there. A
  problem with the entry as a whole shows on each of its rows; an entry with
  no row in any fold (one that is not an object, or that sets only keys the
  board does not edit) shows its problem only in the workflow config banner
  at the top of the page, and is fixed in the file. So is an entry whose key
  is not exactly `owner/name` or `host/path`: its rows say to fix the key in
  the file and have no Edit or Remove.
- `.inspan.json` or `AGENTS.md` is the repository's own setting, read-only
  here, with any problem in that file's setting. When your repo override
  hides it, the row says **Overridden by your repo override** and strikes
  through its value.

**Add override** opens an editor in the fold: a **Repository** list, a
**Setting** list (it starts on the section's slot and can pick any of them),
and the same controls the section uses for that slot. The repository list
holds the T3 projects with an `origin` remote, the repositories of board
tickets, and the repositories you already have an entry for. Picking one that
already overrides the setting loads its value. **Save override** writes
`repos.<key>.<slot>` (`models.reviewer` for Reviewer model, `review.args` for
Review arguments) and keeps every other key. Review arguments need the
entry's own review skill, so add a Review override for that repository first.
Each save names the revision of the workflow config the editor opened on;
when the file has changed since, through another save or an edit outside the
board, nothing is written, the editor
says so and the page reloads, so you can check the overrides and save again.
A delivery block that is not a plain mode (such as one that names only a
deploy skill) opens in the JSON form, so saving it unchanged keeps it. When
review is off in the user config, the Reviewer model and Review arguments
folds still show under Review. An open editor survives a sign-in round trip
like the other Settings drafts. A
value the checks refuse, or a skill that is not installed for that
repository, keeps the editor open with the checker's message.

**Reviewer model**, under Review, sets `models.reviewer`, the model the review
skill runs its reviewer on. It shows with any review skill and hides while
Review is **None**. Each row is a specific model (instance, model and effort)
or a pool, as in the launch pickers, and its Instance can also be **Any
instance with the model**, which saves the entry without a `provider`.
**Add reviewer**, **Up**, **Down** and **Remove** build an ordered fallback
list: Inspan takes the first entry that can run and is of another model family
than the worker, and when every entry that can run shares the worker's family,
it takes the first of them and warns that the review is not independent
([the workflow config](config.md#the-workflow-config)). Save writes one row
as a single model or pool, and more rows as a list. Each row is checked as the
launch pickers check theirs, and a row the checks refuse shows its error under
it. **Use skill default** removes `models.reviewer` so the skill picks its
own reviewer. When the active skill is `review-loop`, you can see its
bundled default beside the model controls. The Review summary includes
the reviewer. Open **View resolved configuration** for the full
`inspan slots` output for Review and its reviewer. If a project sets
`models.reviewer` in `.inspan.json` or `AGENTS.md`, its choice appears
under **Per-repo overrides** as read-only.

**Review arguments**, under Review, sets `review.args`, the arguments the
worker passes to the review skill. With `review-loop` saved as the review
skill, it shows **Rounds** and **Focus**, and saves them as
`rounds=<n> focus=<text>`; rounds must be a whole number of 1 or more.
Rounds is 3 unless set. The loop may add up to 2 more, only while a blocker or
should finding about security, permissions, auth, data loss, or state or
concurrency stays open with evidence, or when the user asks; its report then
names the extension and its reason, the open finding or the user's request.
Saved arguments that hold other keys, and any other review skill, open as one
raw **Arguments** field. Save writes `review` as `{"skill": ..., "args": ...}`
and **Remove arguments** writes it back as the bare skill name. Neither
changes the review skill. Saving the same review skill again keeps the arguments, and
choosing a different one removes them, since they were written for the old
skill. Arguments that span lines keep their line breaks; the browser's text
field turns a `\r\n` line ending into `\n`. While Review or Review arguments
is saving, the other one waits, and Save sends the skill the block shows: when
the file names another skill by then (a save from another tab, or a reply
that never arrived), the change is refused and the section reloads. The arguments go
with a review skill saved in the user config, so the block asks you to save
one first while Review is unset, and it hides while Review is **None**. A
project whose `.inspan.json` or `AGENTS.md` sets `review` is listed under it
with that file's arguments, or as review off, read-only.

**Tiers**, below Delivery, edits the user-level `tiers` map in `workflow.json`.
It lists the three built-in tiers, `senior`, `mid`, and `fast`, with their
defaults and every custom tier saved in `workflow.json`. Each row shows the
tier's resolved target, its source (`built-in default`, `user tier`, or
`inactive`), and any validation or capability problems. Top-level `tiers`
container problems show above the list. **Override** on an unset built-in tier,
**Edit** on a saved tier, and **Add tier** open an editor with **Specific
model**, **Pool**, and **Fallback list** pickers, with **Up**, **Down**, and
**Remove** for ordered fallbacks. **Reset** removes a built-in tier override so
its built-in default applies again, and **Clear** removes a custom tier. Inspan
refuses to delete a custom tier while any repository role binding still
references it and names those bindings. A tier whose saved key is not a valid
tier name shows read-only so you can fix its name in the file.

**Roles**, below Tiers, lists every T3 project whose `.inspan.json` declares
roles or has catalog problems, plus every saved-only `repos.<key>.roles` entry,
including unmatched case-duplicate repository keys kept visible for repair.
Each declared role row shows its description, `side` (`worker` or `reviewer`),
capability `needs`, declared `tier`, and `seats` and `minFamilies` when a role
uses multiple seats. Below the metadata, the row shows the current resolved
target, its resolution `source` and `via` (`roles.<role>`, `tiers.<tier>`, or
`models.<side>`), a fallback tag when it falls back to `models.worker`,
`models.reviewer`, or a built-in tier default, any fallback `info` notes, and
every per-role doctor warning and problem. Repository catalog problems show at
the top of the repository group, and saved bindings not declared by the
repository show under it as unused or saved bindings so you can edit or clear
them. **Bind** or **Edit** opens an editor with **Specific model**, **Pool**,
**Tier** across built-in and custom tiers, and **Fallback list** pickers writing
`repos["owner/name"].roles.<role>`, and **Clear** removes the binding so the
role falls back to its declared tier or side model. Both the Tiers and Roles
editors check `modelsRev` and `modelsSession` on save, reload on a 409 conflict
before retrying, and preserve unsaved non-secret edits across a sign-in round
trip.

A save writes nothing and shows the checker's message when the value fails the
workflow config checks: a pattern that is not a regular expression, a name
that is not a skill name, `tag-deploy` with no deploy skill, or a `delivery`
block that mixes `mode` or `skill` with `steps` or `closeAfter`. It also
refuses a skill that is not installed, or a bare name that matches more than
one installed skill, except that a Review arguments save does not re-check the
saved skill. A project whose `AGENTS.md` or `.inspan.json` says
`tag-deploy` but names no deploy skill takes the skill from the user config,
so a `delivery` change that would leave such a project with no deploy skill is
refused too, and names the project. That way `inspan doctor` still passes after
the save. A save keeps every other key in the file as it was, and it fails when another part of
the file fails its checks; clearing the broken slot fixes that. The roles pick
up a change the next time they look the slot up, with no restart.

**Save settings** writes the pending changes to `config.json` and pauses
service edits until it finishes. It then [reloads](config.md#reload) the
service, which also applies any hand edit that was waiting in the file. The
dialog lists those waiting keys before you save. The result depends on the
checks and the keys you changed.

- Settings flags invalid whole numbers as you edit. An edit that fails the
  service’s checks writes nothing. The error shows next to its field and at
  the top of the dialog, where a click takes you to the field.
  Validation reports the first error it finds, so the next save can show
  another. When T3 does not answer, the save goes on with pool members that
  Inspan could not check, and the dialog says so. That holds for a retry too. If
  T3 rejects a member and then stops answering, saving again without a change
  writes that member with the warning.
- Settings refuses to save when the file changed on disk since it read it. It
  finds the change when you save or when it reads the file again, lists the
  keys that changed and turns Save off until you discard your edits and load
  the file. You can copy your edits from All keys (JSON) first. An editor that
  saves the file while Inspan writes it can still lose its change, as
  [How Inspan writes the file](config.md#how-inspan-writes-the-file) explains.
- A change to `maxConcurrentRuns`, `upstreams`, `board.remote` or `harness`
  waits in the saved file for a [restart](config.md#restart-only-keys). The
  dialog marks the first three fields **Needs restart** and lists every key
  that still waits, earlier changes included.

In **Pools**, a summary shows each pool's model or mixed drivers, routing
strategy and which launch defaults use it. When live state is available for
the unchanged pool, you can see how many members are ready. Open the pool to
inspect its members. **New pool** takes you to the name field.
**Instance reserves** shows the percentages for a short list or a count
for a larger one. Open the row to edit them. When choosing a launch model, select **Pool**
and use **Manage pools** or **Create a pool** to reach these controls.

Add a pool by name and then choose its driver, model and members.
The lists hold what T3 offers now. **Type another value** takes one that is
missing, such as when T3 is down or leaves a model off its short list. The
states beside the members describe the pool the service runs, so they change
after you save. They refresh every 20 seconds while Pools is open. Member order
matters to the `priority` strategy, so each member has Up and Down buttons.

**Instance reserves**, below the pools, lists each instance T3 offers and each
one `instances` already names, with its default reserve. A member's
**Reserve** left blank shows the reserve it inherits from its instance, or
`0` when the instance has none. Any number typed there, `0` included,
overrides it for that pool, and **Inherit** clears the override so the member
takes its instance's reserve again.

**Rename** inside a pool takes a new name, which is trimmed and must not
match another pool. The rename also moves `board.askPool` and legacy
`board.pool` in the draft. When you save, Inspan moves `models.ticket` and
`models.worker` in the user workflow config too, if they name the pool. A
repository's own workflow config (`AGENTS.md` or `.inspan.json`) keeps
the old name, so the rename box lists the projects whose config names the
pool. Discard changes brings the old name back. Pick history and launch
routing start again under the new name, as [Pools](config.md#pools)
explains.

Esc closes the dialog when search is clear. Settings asks before dropping
unsaved service edits and tier or role changes. Save a model choice or a
workflow slot with its own button before closing. Reopening Settings
discards unsaved model and slot choices.

The dialog holds an edit it can't save as shown:

- Save writes nothing while a field fails the dialog's own checks, and takes
  you to it. The service checks the whole file again on each save.
- While All keys (JSON) holds text that isn't valid JSON, the other sections
  take no edits.
- While a field elsewhere fails the dialog's own checks, All keys (JSON) is
  read-only. The dialog names the field to fix first.
- A number field refuses text it would change, such as `12abc`, or `1,5` in a
  browser that reads only `.` as a decimal point. Clear the field and type the
  number again.
- Save waits while the pool name box holds a name you haven't added, or a
  rename box holds a name you haven't applied.

The dialog cannot repair a file that is broken JSON. It shows the error, and
`inspan config edit` repairs the file. The dialog also refuses an integer beyond
9007199254740991 in either direction, because a browser would round it. Edit a
file that holds one with `inspan config edit`. A whole number written with a
decimal, such as `25.0`, becomes `25` when Settings saves the file, even when
you did not edit it, and a number with more digits than a browser keeps is
rounded, so `700000.00000000001` saves as `700000`. When All keys (JSON) repeats
a key, the last one wins and Settings drops the others. When `link`, `board`,
`board.remote`, `flow` or `flow.optIn` holds a list with entries, the dialog
edits nothing until `inspan config edit` makes it an object. The JSON editors
show any literal credential in the file, so use an `${env:NAME}` or
`${file:path}` reference in `upstreams`. Under **Tools & upstreams**, open
**Example servers (disabled)** to see [HTTP and stdio entries](upstreams.md)
without changing the file. Both examples have `enabled` set to `false`.

### The TypeSafe key

The **API key** part of TypeSafe (Jev) saves on its own, like the ask picker,
so it is off while you have other unsaved changes, and the other fields wait
while it saves. Its line shows **Not set**, **Set** or **Unreadable**, with
why a key can't be read and where it comes from. The board never gets the key
back, so the field is always empty after a save.

- **Save key** and **Replace key** write the key to inspan's own key file,
  `secrets/typesafe-api-key` beside `config.json`. When `typesafe.apiKey` is
  not set, the save also points it at that file. A replaced key is used on
  the next call.
- **Remove key**, after you confirm it, takes `typesafe.apiKey` out of
  `config.json` and then deletes that file. When the config can't be saved,
  the key stays as it was. A file that can't be deleted shows as still on
  disk, and **Remove key** deletes it.
- **Test key** sends TypeSafe one made-up yes-or-no question with the running
  config and shows the answer or the error's code. It is off until TypeSafe
  is on and saved, and the test counts as a TypeSafe call.
- A key that `typesafe.apiKey` reads from an environment variable or from
  any other file shows where it comes from, and Settings neither replaces nor
  removes it. Change the reference in the config file instead.

### Local model (Sidepull)

Picking **Local (Sidepull)** as the Decisions provider shows **Local model
(Sidepull)** under it, where you install, test and run the model with no
terminal. It also shows whenever inspan has files to remove, such as an
installed model or what a failed install left, so you can clean up after
picking another provider. Nothing here asks TypeSafe or reads its key,
and picking Local with nothing installed sends nothing anywhere: until a model
is ready, each board question fails as unavailable and the feature uses its
own rules, never Hosted.

The section names the machine it installs on, which is the one this board's
inspan runs on, its platform, the install folder and its free disk space. It
installs on Linux x86-64 and on a Mac with Apple Silicon (`macos-arm64`). On a
machine Sidepull can't run on, such as an Intel Mac, an x86-64 inspan under
Rosetta, a Mac older than macOS 14, or a Linux without OpenMP's
`libgomp.so.1`, it says why and what to do, and its install buttons are off.
When only the other Sidepull server runs on the machine, it names the
[`decisions.unridden.server`](config.md#installing-sidepull) value to set.

- **Model cards.** Inspan offers Gemma 4 E4B (about 5.13 GB), Gemma 4
  26B-A4B (about 17 GB) and Muse Glimmer 1.5 30B (about 16.36 GB for
  NVFP4 or 15.69 GB for UD-Q4_K_XL). Each card shows its download size,
  the disk space an install needs now, the hardware it runs on (on a Mac, the
  Apple GPU through Metal), on a Mac the memory to leave free for it beside
  the Mac's own memory, its license,
  its source URL, and, under **Pinned files to download**, each pinned file
  the install would download with its size and license, leaving out files
  already downloaded. An interrupted install can also reuse a whole partial
  download or model file it finds, so it may fetch less. Inspan checks every
  file against its sha256 before use: a download that doesn't match is
  deleted and the install fails, and **Retry** fetches it again. The first
  install also fetches the runtime, so its list is longer; on the legacy
  `python` server path, when the install builds the runtime, the card notes
  that building it also downloads CPython and the Python packages Sidepull's
  lock file pins. All of this comes from the manifest built into inspan.
- **Quantization.** A model with more than one quant gets a **Quantization**
  picker. It starts on the installed quant, else on the quant the install
  record names when the worker's device runs it, else on the quant inspan
  picks for that device. Each option is marked "recommended here",
  "installed" or "not for this machine" when that applies. The card's size,
  disk space, memory and downloads follow the picked quant. A quant the
  device can't run says why, and its button is off. When the installed worker
  can't run the installed quant, **Make active** is off and the card says why.
  **Repair runtime** stays on when rebuilding the worker for this machine
  would run the quant, and is off, with the reason, when an install would refuse
  the quant. Picking another quant of
  an installed model offers **Download and install**, which replaces the
  installed quant once the new one is in place.
- **Download and install** starts the install and shows its stage, a
  progress bar and the bytes fetched. **Cancel** stops it and keeps whatever
  already worked. A failed install shows the error with what to do next, such
  as checking the network (a retry resumes the download) or that a file didn't
  match its pinned checksum and was deleted, and **Retry** starts it again. A
  card whose install doesn't fit the free disk space says so, and its button
  is off. On a Mac whose memory can't hold a model with 8 GiB to spare for
  macOS and your apps, that card says how much memory it needs, names the
  model that fits, and its button is off: a 24 GB Mac installs E4B and not
  26B-A4B. The runtime line shows the installed Sidepull version and worker
  flavor. When a model is installed but the next install would build the
  runtime, because it is missing, damaged or built for another worker flavor
  than this machine now needs, **Repair runtime** builds it again and keeps
  the model's file. The same happens when the runtime was built for another
  Sidepull release than the selected server uses, such as after a change of
  `decisions.unridden.server`. The runtime line then names the server and the
  release the repair fetches. Inspan checks the worker's executable and build
  metadata against the pinned release each time it starts the worker. If either
  differs, the worker line gives the reason and **Repair runtime** appears.
  A file that inspan can't read stops that start and leaves the runtime
  installed.
- **Make active** switches the active model, after you confirm, and restarts
  a running worker on it. **Remove** deletes the model file inspan recorded,
  after you confirm, as long as it is unchanged since inspan wrote it or still
  matches its sha256. **Remove Sidepull** deletes what inspan manages in the
  folder: the runtime folders and everything in them, downloads finished or
  not, staging folders, the record, each model file that is unchanged since
  inspan wrote it or matches its pinned sha256, and, in each run folder
  inspan made for the worker there or in the system's temporary folder, the
  socket and the log, then the folder once empty, as
  [Removing](config.md#installing-sidepull) says. Both stop the
  worker first when it runs those files. Other files in the folder stay.
- **Worker.** Once a model is installed the worker line shows **Installed,
  not running**, **Starting** (loading can take minutes), **Ready** with the
  model and device, **Unavailable** with its reason, or **Stopped**.
  **Start** loads the model, **Stop** keeps it stopped until the next Start,
  and **Unload** frees its memory until the next board question starts it.
- While it is open, the section rereads the install every second while one
  runs and every few seconds otherwise, and the worker's state every few
  seconds, so a worker that stops or a change made from another browser
  shows soon after. When an action's request fails, it rereads both, so an
  install the server started before its answer was lost still shows with
  its progress and **Cancel**.
- **Test** asks the ready worker a made-up question and shows how long it
  took, or the error and its code. It never starts the worker, so it is off
  until the worker is ready.

Save the settings to make Local the provider. The install, the worker and the
test don't wait for Save, and Save doesn't change them. See
[Local model install checks](unridden-checks.md) for measured install times,
start times, latency, and memory on an RTX 5090 and an M4 Pro Mac.

### This browser

This browser's own display choices sit in Settings under **This browser**:
**Appearance**, **Compact rows** and **Layout**. They are not part of
`config.json`. Appearance carries the same **Mode** row as the theme picker,
and **Choose themes…** under **Shared themes** opens the picker after
asking to discard any unsaved settings. Each
takes effect at once, is kept in this browser's local storage, and leaves
**Save settings** alone. Other open tabs of the board in the same browser
follow a change. Layout offers **Board default**, which follows
`board.layout` as it stood when the page loaded, and **Dispatch** and
**Workspace**, which pin this browser to one layout. A layout picked before
this control existed (the `t3board.layout` key) shows as this browser's pick,
and Board default clears it.

A remote board without access to the settings file still gets this group: its
Menu opens Settings with the model pickers, **This browser** and
[Themes](#themes) below them, so every browser that can open the board can set
its own mode, density and layout.

### Themes

**Themes** in Settings lists the board's themes and imports new ones into its
library. The theme picker's **Import a theme…** opens it too. Like a pick, an
imported theme is saved on the board for every browser, and nothing here
touches `config.json` or **Save settings**.

**Current themes** shows the light and dark choices side by side. Select
a name or preview to find that theme and its actions in the library.
This also works for one palette in a pack.
**Apply to** sets the scope of your next choice. Pick **Dark** to change
the board's dark theme for everyone and keep its light theme. Browsing
and changing this setting alone leave the board as it is. To change
which mode you see on your own device, use **This browser**.

Open **Your themes** to manage saved themes, **Built-in themes** to pick
a starting point, **Import a theme** to bring in a theme, or **Theme chat**
to describe a change. **Open VSX**, **From a file** and **Paste** take
you straight to their controls. In full Settings you can search for any
of these tasks or a built-in theme by name. Searching for `Fjord`, for
example, opens its previews without applying it.

**Theme chat** keeps one agent on one theme over several
turns. Type a change, such as "warmer", and Send to start a
[theme session](#what-the-page-shows) from the board's current theme for
the mode **Apply to** names. The chat lists each change you sent with the
agent's reply, or with its status while the agent works: waiting for T3 to
start it, working, or waiting on you in its thread, which the chat links
to. Each draft the agent proposes shows under the change it answered, with
a small preview. The newest draft colors the page in this browser while
the chat is open. Closing the row restores the board's colors and keeps
your conversation. Opening the import tools closes the chat row, and
opening chat closes the import row. The board pushes each reply and draft as it lands, so
nothing needs a reload. Send the next change, such as "more contrast on
muted text", and the same agent works from its latest draft. Pick an
earlier draft to step back: the page shows it, and the next change starts
from it. **Back to latest** returns to the newest draft, and **Preview**
turns the whole-page preview off and on.

**Apply** picks the shown draft for the modes Apply to names, with Undo.
When the library holds different colors under that draft's id, such as a
newer draft, Apply saves the shown colors as a new theme in Your themes and
picks that, so it never overwrites a draft or a theme you applied or
edited. When a theme in Your themes that no agent is still proposing
already holds those exact colors, Apply picks it instead of saving another
copy. If this page picks another theme while Apply is still reading Your
themes or saving, Apply stops and says so, though it cannot see a pick made
in another tab. The session stays open after Apply, so you can keep
adjusting. **Discard** reads Your themes, ends the session and deletes its
draft, but only while that draft is unapplied, still belongs to this
session and still holds the newest draft the chat shows, and the agent
has proposed no newer one; otherwise the draft stays, and the chat says
so.
**End session** ends the session and keeps its drafts in Your themes, and
**New session** leaves the current one open for later and starts afresh.
When the drafts' colors do not load, **Retry** asks the board again.

A session takes one change at a time, so the box waits while the agent
works, and it takes 20 changes at most, after which the chat asks you to
start a new session. It asks the same when T3 never started the session's
agent. A session keeps its last 12 drafts, and the chat says when older
ones are gone; when the draft you stepped back to is one of them, the box
waits until you pick another. The board keeps 8 sessions, so with no
session open the chat lists them with **Continue** and warns before you
start a ninth, and it says so when the board drops the session on screen.
When T3 refuses to archive the session's thread, ending the session fails,
the chat says why, and the session stays.

In the editor, opened with Edit or Customize, the same chat sits under the
fields and starts from the theme being edited. There it shows each draft's
small preview only and leaves the whole page to the editor.

**Your themes** lists imports, agent drafts and other saved themes.
**Built-in themes** includes **Default**, which follows the layout you use.
Open a row to compare the light and dark palettes and see its actions. A
single saved theme shows its actions immediately. If the file supplies
colors for only one mode, the board generates the other palette. The row
identifies that palette when it would be used. **Current**, **Current for
light mode** and **Current for dark mode** mark the board's choices.

**Apply** uses the modes selected under **Apply to**. It is disabled if the
theme already applies to those modes. **Edit** for a saved theme and
**Customize** for a built-in open the editor. Check the note beside
**Save** for which modes will change for everyone. Saving over a theme
also affects the other mode if it uses that file. Save or Cancel returns
you to the row you opened. If you search Settings during an edit, save or
cancel to open the result, or choose **Stay here** to keep editing.
**Export** downloads the theme file where available. Dispatch
and Workspace have no file. **Delete** removes a saved theme. The service
refuses to delete a theme the board is using.

Apply, Save and Delete each show a notice with Undo, as the picker does. A
theme saved before a newer check that it no longer passes cannot be saved back,
so Delete, here or in the editor, first asks you to choose **Keep it** or
**Delete for good**, with Keep it focused, and offers no Undo; export it first
to keep a copy. Saving an edit over such a theme asks the same way, with
**Keep editing** and **Save over it**, and its Undo can switch the theme back
but cannot restore the earlier version. The
list and the picker share one copy of the board's themes, so a change made in
either shows in the other without a reload.

Themes saved from the same Open VSX extension at the same version, such as
Catppuccin's Latte, Frappé, Macchiato and Mocha, form a pack (`source.pack`
below; the extension id ignores case, the version must match exactly). Your
themes show a pack as one entry: the extension's name and version, how many
of its palettes are saved, which of them is current, and a button for each
palette. A click on a palette applies it at once, in place of the pack's
palette it replaces: for the mode a palette of the pack holds when it holds
only one, for both modes when it holds both or none, and for Light or Dark
alone when **Apply to** names that mode. **Manage** lists the pack's saved
palettes, each with Apply, Edit, Export and Delete as above. When the board
can reach Open VSX, **Find the other palettes** fetches the extension again at
the pack's version, through the install route, with no search, and lists the
palettes not saved yet. **Save** saves one without applying it, under the next
free name when another theme has its name, and it joins the pack's buttons. A
palette saved from another version of the extension forms a pack of its own.
Themes with no pack show as before.

- **Open VSX.** Type in the search box to search Open VSX through the service,
  as the [Open VSX routes](#http-routes) describe. Each result shows its id,
  license and how many palettes it ships, with **Install**. While you type,
  the last results stay on screen under **Searching…**, keeping only the
  ones whose name, id or description is still within a few typos of the box,
  until the new search answers. **No theme extension matches** shows only once a search
  that found nothing has answered. When Open VSX finds nothing for a longer
  query, such as a misspelled `catpu`, the service answers with its closest
  matches, which the list labels **Closest matches**, with no **More
  results**. Install saves
  nothing. An extension with one palette opens the **Preview** below. An
  extension with several lists them with a small preview of each: pointing at
  one, or moving focus to it, shows it on the whole page, and a click opens it
  in the Preview, whose **Back** returns to the list. After **Save and apply**
  the list comes back too, so you can save another palette without searching
  again. A palette already saved from the same extension version reads **In your
  library**, or **In your library as** the name it was saved under, and a
  palette whose name another theme already has reads **Name in use**. **Save
  all palettes** saves every palette that passes the board's checks and is not
  in your library yet, without applying any; once some are saved it reads
  **Save the other N palettes**. When some of their names are taken, it first
  asks once for all of them: **Keep both** saves each under the next free
  name, and **Replace them** saves over the themes it names, or **Replace for good**
  when one of them no longer passes the board's checks, as a single Replace
  does below. A name that another theme in your library takes after you
  answer is kept as both. When another browser has meanwhile saved a theme
  under the id a palette would take, the save stops there, as below. Replacing a
  theme the board shows changes the board's colors, and the question says
  so. Undo after a save-all puts
  the replaced themes back, skipping any that changed since and saying so, and
  leaves the new ones in the library. A save that fails stops the rest, and the
  notice says how many were saved first. Every theme saved from Open VSX
  remembers its extension, the extension's version and the palette's label in
  it (`source.pack` below), so the list knows a palette you saved even after
  you rename it. After the extension updates, its palettes match no saved
  theme until you save them from the new version. Themes saved before the
  board kept this have no pack, still load and are matched by name only. A refused install says why: a
  license off the allowlist, an extension or version Open VSX does not have, an
  answer the service cannot use, or a timeout. Closing Settings during an
  install drops it.
- **From a file.** Drop a file on the panel, use **Choose a file…**, or paste
  into the text box: a VS Code theme (JSON with comments), a base16 or base24
  scheme, a T3 Code theme, or a board theme file. Files over 256 KiB are
  refused before they are read.

A file, a paste or a one-palette extension opens a **Preview**. Only this
browser previews the theme. Close the import row to see the board again,
then reopen it to resume. **Save and apply** saves a shared theme and
uses it for the mode or modes selected under **Apply to**. **Undo**
restores the previous choice for those same modes, even if you have
changed the selector since. If both modes use the same saved theme,
replacing its file changes both. Choose **Keep both and apply** to leave
the other mode alone. You can rename the theme. A list explains which
colors the import adjusted to fit the board, such
as a color moved in lightness to pass the contrast rules or a source color the
board kept its own color for. Nothing is saved until **Save and apply**. When
the library already holds a theme of the same name, ignoring case, the preview
says so and offers **Replace and apply**, which saves over that theme, and
**Keep both and apply**, which saves this one as the next free name, such as
"Dracula 2". When the theme in the library no longer passes the board's
checks, Undo could not save it back, so **Replace and apply** first asks you to
choose **Keep it** or **Replace for good**, with Keep it focused, and the Undo
after a replace like that only restores the previous pick. Renaming it to a
free name brings back **Save and apply**. An
import that cannot pass the board's checks lists each problem by the source
field it came from, such as `colors["editor.background"]`, and saves nothing.

A save never overwrites a theme the panel has not seen. A new theme is saved
only if its id is still free, and a replace only if the theme has the version
the panel loaded. When another browser got there first, the
panel saves nothing, reloads the library and says so, and the preview shows the
clash as it now stands. When that reload fails, the preview offers **Retry** and
saves nothing until the library loads. The panel sends `If-None-Match: *` for a
new theme and the clashing theme's `version` in `If-Match` for a replace, as
the [theme routes](#http-routes) describe. Closing Settings while
a save is under way keeps the save but does not apply it, and closing it
during an Undo keeps the restored file but does not send the earlier pick. Replacing the theme
the board already shows changes the board's colors as soon as it is saved,
whether or not it is applied after.

**Undo** leaves a new import in the library. After **Replace and apply**,
Undo also restores the previous file. When the panel sees a newer selection
for an affected mode, **Restore file** lets you recover the previous file
without changing the selection. For a new import, that newer selection
retires Undo. If someone has changed the file
since the import, the panel tells you and leaves their edits alone. If the
replace succeeded but applying the theme failed, Undo can still restore
the file. When switching back to a saved theme, Undo checks its version
so you don't apply someone else's changes by mistake.

## Updates

Open [Settings → Components & updates](components.md) to see the installed
and running versions, review a specific Inspan release, schedule or cancel
its restart, and manage optional Drawbar updates. The header follows the
latest Inspan release as described below.

To see which version of Inspan is running, hold the pointer over the Inspan
logo or name at the top left for two seconds, or click or tap it. From the
keyboard, move focus to the logo and press Enter or Space. The version comes
from the service, so it changes after an update without a reload, and a
release you have not installed never shows there. While the board is offline
it reads **Last seen running**, and before the service has reported a version
it says the version is not known yet. Escape, a click elsewhere or a second
click closes it. In the Workspace layout on Dispatch the logo is at the top of
the sidebar, so expand the sidebar if it is folded to icons. A phone has no
logo: open the **Menu** in the bottom bar, and its last line names the running
version in every view and section, Glance included.

When a newer Inspan release is out, the header shows **Update to vX.Y.Z**. It
opens a panel with an **Update now** button, the `inspan update` command, a
button that copies it, and a link to the release notes. Opening the offer
requests a fresh release check from the service on loopback or as the
Tailscale owner. If that check fails, the last known offer stays usable.
When a newer release arrives, the header, open panel, release notes and
confirmation follow it without a reload. **Hide until the next
release** hides the button until a later release comes out; the board
remembers that per browser. After the service restarts on a new version, the
page reconnects by itself. Once the service runs another version than the
loaded page, and the service reports no update in flight, the board reloads
itself to load the new board, whether the update ran from the board or in a
terminal.

The board holds that reload while the page has work a reload would lose: a
dialog or panel such as Settings or the launch box is open, a text field has
focus, a text field you edited since the page loaded is still on the page,
even in a collapsed pane or a closed launch box (until you save, send or
dismiss what it belongs to and the field goes away), a card reply or the
launch box keeps a draft, Plan work, even closed, keeps picks it has not yet
added or launched, a send is still in flight, dictation is live, or a
dictation note keeps a recording to retry. Searches and the filter bar's find boxes are
view state and hold nothing, even with focus, so a reload clears a search you
had not saved as a context. Meanwhile the header button reads **Reload for
vX.Y.Z**, and a click reloads at once. The board checks again every two
seconds and reloads once nothing is held.

The board reloads itself only once per version in a browser tab. When the
reloaded page still comes from the old version, for example because a cache
served it, **Reload for vX.Y.Z** stays in the header, its tooltip says the
board already reloaded once, and only a click reloads again. The tab
remembers each version it reloaded for in `sessionStorage` under
`t3board.update.reloaded`, and forgets them once the page matches the
service. When the tab cannot store it,
the board does not reload itself and leaves the button to you.

**Update now** asks first, because the update restarts the service. The
question names the release and links its release notes. Agent threads keep
running through the restart. Under systemd, tool calls in flight get up to 40
seconds to finish, and new ones are refused with a retry message until the
service is back. On macOS and Windows the restart ends tool calls in flight.
While any are running, the panel adds a line with their number and what the
restart does to them on this machine. The panel reads that number again every
two seconds while it asks (`GET /api/update/restart`), because a tool call
that starts or ends does not push the board state. Like `inspan update`, the
update installs the latest release, which may be newer than the version the
panel names if a release came out since the last check; the progress shows
the version it installs. **Update and restart** sends `POST /api/update` (below),
and the panel follows the update through each stage the service reports:
start, download and check, restart, done. The header button reads **Updating
to vX.Y.Z** meanwhile. While the service restarts, the board retries its
connection every two seconds instead of backing off, so it sees the new
version soon after it serves. Once the update is done, the board reloads
itself as above.

When another update is already running, the panel follows that update instead
of starting one; when no board update record names it (a terminal `inspan
update` holds the lock), the panel says another update is running, and
**Back** returns to the offer. A failed update shows its error, with the
`inspan update` command to run in a terminal. If that command would stop for
the same reason, such as a running Local check or install, the panel shows the
step that clears it instead. When the new release can't prepare Local, the
panel keeps the command, because the terminal prints the reason. The header
button reads **Update to vX.Y.Z failed**, even while the restarted service has
no release check to report yet; **Try again from the board** shows once the service
offers the release again. A failed update stays in the panel until you close
it, then the panel offers the update again; a `done` update gives way to any
release the service offers. When the service cannot
update itself (503), or the request fails (500, or the access check's own
503), the panel says so and shows the command to run in a terminal. When the
service restarted since the page loaded, so the page's CSRF token is stale,
the panel asks for a reload first. When the reply to the request is lost, the
panel says it cannot tell whether the update started, shows the command, and
follows the update if the board hears of one. Another browser's update in
flight shows in this board too, and this board keeps its result, unless this
browser hid that release. The panel does not show a `done` record's error (a
failed sync of the workflow skills) once the service runs the new version; the skills
button shows any drift the failed sync leaves. The panel and its button
stay hidden while the board needs a sign-in, as the rest of the update button
does.

Behind **Update now**, the service runs the update itself. `POST /api/update` answers only
the requests the [settings API](#settings-api) answers: a loopback request,
or the Tailscale owner over HTTPS, with the CSRF token. It hands
`inspan update --progress <id>` to a process that outlives the service's own
restart: a transient `systemd-run --user` unit on Linux, a one-off launchd job
(`com.ottoops.inspan.update`) on macOS, and an `inspan-update` scheduled task
on Windows. The job runs in the service's working directory, with the state
directory as an absolute path and the service's `PATH`, `HOME`, `gh` config
folder and Inspan settings. A `GH_TOKEN` or `GITHUB_TOKEN` in the service's
environment is not passed on, because a `systemd-run` argument is readable by
every local user; the provenance check uses `gh`'s own login and the
[GitHub App](github-app.md) instead. When the service had such a token, the
job gets a hidden `--strict-provenance` flag, and when neither of those can run
the check, the board update stops before it installs anything, rather than skip
the check. An [automatic update](#automatic-updates) and an update chosen in
Settings always get the flag. A second hidden flag, `--token-withheld`, tells
the job that the service kept a token back. If `gh` is installed but has no
login of its own, the error then asks for a terminal `inspan update`, which
can use that token.
On Windows the task runs with the user's own environment, as the service task
does, so it never gets the second flag. An
`INSPAN_RELEASES_URL` the update would refuse is refused by the route first,
so it never reaches the job's arguments. On Windows the board must
be on the port the `inspan` task serves (`INSPAN_PORT`, or 47731). A service started with `--port 0`
has no fixed port for the update to check, so it answers 503. That process
runs the same download, checksum and provenance checks, swap, restart and
rollback as `inspan update` in a terminal. Before it moves or downloads
anything, it checks that the board that asked is the managed service's own
listener, so a board run by hand on another port cannot restart the service.
It checks again after the download, before it swaps the binary, and stops if
the service has stopped, no longer owns that port, or is now set to start a
different binary. It leaves a legacy `t3-codemode.service` install for a
terminal `inspan update` to migrate. It records each stage in `update-progress.json`
in the state directory: `started`, `downloading`, `restarting`, then `done`
or `failed` with the error. An [automatic update](#automatic-updates) can also
record `waiting` before `restarting`, or end as `cancelled`. The service reads the file back, so the restarted
service still reports how the update ended. The record appears as `progress`
under `service.update` in `/api/state` and `update` in `/healthz`:
`{id, stage, from, to, error, note, at, automatic, notes, nextStep}`. `automatic` is
`true` when the service started the update by itself, and `notes` links the
release notes of `to`. `nextStep` is the step that clears a
failure, and is there only when a terminal `inspan update` would stop for the
same reason. A failed update leaves the old
binary serving, as `inspan update` does, and its `error` says why. A `done`
record with an `error` means the service runs the new release but the
workflow skills sync after it failed; the error names the command to run.
The board shows the error with tokens, URL passwords, URL query strings and
fragments removed and the home folder written as `~`; the file keeps it whole.

Only one update runs at a time. While a terminal `inspan update` or a board
update holds the update lock, a board update is being handed to the service
manager, or a board update has been started but has not taken the lock yet,
the route answers 409 `already updating` and starts nothing. An update also
takes the lock in the default state directory, and the route checks that lock
too, so a service with its own
state directory and a terminal update of the same binary do not run at once.
Each board update carries the `id` of its `started` record, and the process
it starts goes ahead only by moving that record from `started` to
`downloading` within two minutes of the request; later, the board has already
shown it as failed and the process does nothing. If the service manager reports a failed launch after that move,
the route reports the running update instead of a failure. A
terminal update that takes the lock first makes the board's update fail with
`another inspan update is running`. A record that stopped short of `done`,
`failed` or `cancelled` with no process holding the lock (two minutes for a `started`
record) shows as `failed`, with an error saying the update stopped before it
reported how it ended, and the next request starts a new update.

### Automatic updates

With **Install new releases automatically** on in the Runtime settings
([`autoUpdate`](config.md#updates), off by default), the service installs
each new release without a click. When its own release check finds one, it
waits until no tool calls are running, however long that takes, then starts
the same update as **Update now** and restarts. It never installs an older
release.

An automatic update installs a release only after `gh attestation verify`
confirms the release tag and the `OttoOps/inspan` release workflow. The
same requirement applies to an update selected in Components & updates and
to any update that prepares an active Local model. Other manual updates can
skip the check when `gh` cannot run it. Strict checks need a version of `gh`
supporting `--source-ref` and `--signer-workflow`, with `gh auth login` or a
[GitHub App](github-app.md) that can reach `OttoOps/inspan`. On Linux and
macOS, a `GH_TOKEN` or `GITHUB_TOKEN` in the service's environment doesn't
count, because an automatic update runs without them. On Windows the update
runs with your user environment, so a token set there does. Until `gh` can run
the check, the panel says what is missing and the release stays an offer. The
service looks again every five minutes, so automatic updates start soon after
you sign in.

While it waits, the header reads **Waiting to update to X.Y.Z**, even in a
browser that hid that release, and the panel counts the running calls.
**Update now** skips the wait after its usual question. Turning off the
setting or **Check for updates** cancels the wait.

Tool calls keep running during the download. If any are still running once the
release is downloaded and checked, the update waits for them in the `waiting`
stage. The service then refuses new calls with its usual retry message until
the restart, so an automatic update interrupts no call, on macOS and Windows
as well. That takes seconds, or a minute or more when the workflow skills sync
is slow. Turning the setting off during the download or this second wait ends
the update as `cancelled` with nothing installed. Once the updater starts
replacing the binary, the update can no longer be cancelled.

After the restart the header reads **Updated to X.Y.Z**, and its panel links
the release notes. A failure shows as it does for **Update now**, and also in
a board opened later or a browser that hid the release. Each browser shows
the result until you close its panel.

Each release gets one automatic attempt, which the service records in
`auto-update.json` in its state directory before the attempt starts. It never
retries a release that failed or rolled back, even after a restart or when the
cause was the network. **Update now** and `inspan update` still install that
release, and the next one installs by itself. A release that rolled back when
you updated by hand, or that you left for an older one with
`inspan update --version`, counts as tried. For a service with its own state
directory, pass the same `--state-dir` to `inspan update` so the service sees
that. A cancelled update does not count.

An install that can't update itself keeps the offer, and the panel says why.
That covers a build from a checkout, a platform without a release build, a
board that systemd, launchd or the Windows task doesn't run, and a machine
where `gh` can't check a release's build provenance. None of these counts as
the release's one attempt. A release that `gh` checks and refuses does.

While the setting is on and the service has checked whether it can install the
newer release, `service.update` carries `automatic`, whose `state` is `ready`,
`waiting`, `tried` or `unavailable`, the last with a `reason`.
[ADR 0105](https://github.com/OttoOps/inspan/blob/main/docs/adr/0105-install-releases-from-the-service.md)
records the design.

#### The one-time offer

While automatic updates are off, a strip under the connection line offers them
once, with **Enable auto-updates** and **Dismiss**. It appears whether or not
a newer release is out, and only when all of these hold:

- **Check for updates** is on.
- This install can update itself, as the previous section describes. When only
  `gh` isn't ready, the strip still shows and says what `gh` needs.
- Nobody has answered yet, and the service has never seen `autoUpdate` on.
- The browser may change settings: a loopback browser, or a remote one that
  gets the [full settings dialog](#settings).

**Enable auto-updates** saves `autoUpdate` through the
[settings API](#settings-api) and keeps every other key in the file. If the
save fails, the strip shows the error and you can try again. If the file
already has `updateCheck` off, the strip saves nothing and asks you to turn on
**Check for updates** first. **Dismiss** changes no setting, and the header
still shows new releases. You can turn automatic updates on later in the
Runtime settings.

The service stores the answer in `store.db`, so it holds for every browser,
after a restart and for later releases. Turning `autoUpdate` on anywhere, in
the settings dialog or the config file, also answers the offer, so turning it
off again doesn't bring the strip back.

The service checks whether the install can update itself in the background,
every five minutes until there is an answer. While the offer stands,
`service.autoUpdateOffer` in `/api/state` is `{ghProblem}`, where `ghProblem`
is `null` or says why `gh` can't check a release yet. The field is absent
otherwise. A browser that may not change settings gets the field too but
shows no strip.
[ADR 0107](https://github.com/OttoOps/inspan/blob/main/docs/adr/0107-keep-the-auto-update-answer-in-the-service.md)
records why the service keeps the answer.

When the Inspan workflow skills are behind this release, edited, installed by
`npx skills`, or a setup step is missing, the header shows a warning button
such as **Skills out of date** or **Setup step missing**. Its panel says what
drifted and lists each command that fixes it, such as `inspan skills update` or
`run inspan-setup: new slot models`, each with a copy button. The button
goes away on the next check after the fix. A machine with no skills installed
shows nothing. Skills are behind only when their files differ from this
release's, not when they carry an older release's stamp, so a release that
leaves the skills unchanged shows no button. `inspan update` brings the skills
to the new release before it restarts the service.

When the skills are newer than the release the service runs, the service is
the stale part, so the button reads **Service needs a restart** and its fix is
this platform's restart command, such as
`systemctl --user restart inspan`. `inspan doctor` reports the same
mismatch with the same command.

## Launch routing

![Flow queue, active Flow runs, and Launch routing pool shares](screenshots/02-flow-and-routing.png)

In the telemetry line, after the connection status, the board shows where
ticket launches go. It follows the ticket model the board resolves: `models.ticket`
in the user config, else legacy `board.pool` or the board ticket keys, else
the default.

- **With a pool**, it names the member with the largest share of the last 24
  hours' picks, such as `claude-b 75%`. When the
  pool made no picks in that time, the share is the member's configured
  weight. A limited member also shows its reset time, as in
  `claude-a 25% until 21:00`. A member whose usage left is at or below its
  [reserve](config.md#instance-reserves) adds both, as in
  `claude-b 75% · 12% left, 20% reserve`.
- **Without a pool**, it names the one instance launches run on, such as
  `claudeAgent (no pool)`. When that instance's usage left is at or below
  its [reserve](config.md#instance-reserves), it adds both, as in
  `claudeAgent (no pool) · 6% left, 10% reserve`, with an amber dot. In a
  narrow window the chip moves to its own line so the figures stay in view.
  Above 1180 px, when the toolbar's line runs short of room, the chip shows
  only its dot, and its name still carries the figures for a screen reader.
  Hover over or focus it to open the routing details.
  Launches still go there: the warning only tells you the instance is
  running low.

A dot before each member shows its state: filled green for ready, amber for
held at its reserve, a half-filled grey ring for usage unknown, a red square
for limited, grey for disabled or unable to run its model, and a grey ring
when T3 did not answer. Usage unknown means the member has a reserve but no
[usage](config.md#usage) reading, so the reserve keeps it for last-resort
picks; hovering over its dot says so. At reserve shows only for a
real reading at or below the reserve. Hovering over or
focusing the indicator opens a tooltip with the strategy, what the shares
count, and each member's state, reason, running threads and limit reset time.
Escape or a click elsewhere closes it, and clicking or tapping the indicator
opens the [routing panel](#the-routing-panel) in Queue & Graph. The
tooltip lists every member, and no panel above it clips it, on a desktop or
on a phone.

The watcher refreshes the indicator on each pass and pushes it to the page
over `/api/events` when a share, state or running count changes, so it
updates without a reload. [`wf.usageStats`](globals.md#wf) and
`GET /api/usage-stats` return the same view for any window.

### The routing panel

The Launch routing panel shows the same routing over a time range you pick.
It sits in Queue & Graph under the flow queue and starts collapsed. Clicking the
routing indicator in the telemetry line opens it, and so does its own Show
button. This browser remembers which range it shows.

- **Time range.** 1h, 24h, 7d or All, with 24h as the default. All covers
  every pick the store keeps.
- **Totals.** The picks in the range, any picks by former members, and the
  threads running now. With no picks in the range, the totals say the share is
  the configured weight.
- **Members.** One row per member, largest share first. Each row has the state
  dot, the share and its bar, the state, picks, running threads, and usage
  left with its reset time when the member reports
  [usage](config.md#usage). A limited member shows when its limit
  resets and why. Below that, the row counts the reasons picks chose the
  member, which are weight, priority, cheapest, headroom, last resort and moved, and the
  reasons picks passed it over, such as limited, at reserve, usage unknown
  and disabled.
- **Picks over time.** 24 bars across the range, each stacked by member, with
  a key.
- **Tokens over time.** The input and output tokens of the runs that ended in
  the range and have recorded counts, with the run count, then the same
  totals per provider. Below them, 24 bars cover the range, each stacked by
  instance in the picks chart's colors, with a key that gives each instance's
  total. When no token source reports counts, which is always the case against
  T3 today, the section says T3 reports no token counts yet and shows no
  numbers. When counts are reported but none fall in the range, it says so and
  shows no chart.
- **Pick and skip reasons.** The same counts for the whole pool.
- **Running now.** Running threads per instance, from the live board state.
- **Recent picks.** The last five, with the time, instance and reason.

Without a pool, the panel names the one instance with its model, effort and
running threads, and shows no picks chart. Its token section still shows.

The panel reads `GET /api/usage-stats?window=` when it opens, when you pick
another range, and when the routing in the board state changes, so a new
pick, a limit, a change in running threads or a newly counted run shows
without a reload. The running counts always come from the live board state,
even when a read fails. A collapsed panel reads nothing, and the panel stays
hidden until the watcher's first routing pass. A failed read shows under the
panel with a Retry button.

## One-time exceptions

When the normal process cannot handle an action, the requesting thread
can ask for one decision in **Needs you**, even without a ticket.
The card previews the action and target. Open **Review exception** on
the card or in the inspector to check the full target, reason and expiry.
Use **Open the thread** to inspect the work.

Choose **Approve once** for a process exception or **Push once** for a
GitHub push. **Deny** closes the request and tells the thread to follow
the usual rules. Closing the dialog leaves the request pending.

### Pair for approvals

From your own terminal on the host, run

```sh
inspan board pair --approvals
```

Open the private link or scan its QR code on your own device. Choose
**Trust this browser**. The link expires after five minutes and works
once. Keep it out of chat, logs and screenshots. This separate session
lasts 30 days. `inspan board sessions` marks it with `[approvals]`.
Use `inspan board revoke <session-id>` to remove it, including unclaimed
process approvals.

The command uses the configured Tailscale board when available. You
must already have settings access there. For a local board use
`inspan board pair --approvals --local`, adding `--port` for a custom
port. Open the link on the host at the exact loopback address it prints.
Remote pairing mode without a Tailscale owner cannot approve actions.
Normal board use needs no additional pairing.

### Process decisions

```js
async () => wf.exception({
  kind: "process",
  action: "Run a smoke test before the release window",
  target: "acme/widgets staging build 284",
  reason: "Staging shuts down before the scheduled run."
})
```

The response contains `status: "pending"`, `card`, `request` and
`expiresAt`. An identical request returns the same card. Each thread can
have one pending request, for up to 24 hours. Withdraw it with
`wf.exception.cancel({request})` if the target changes. The watcher
holds idle nudges while a thread waits. If a worker asks, its current
ticket shows that it needs you. The indicator follows the worker when
another ticket adopts it. Only the worker can claim the decision.

**Approve once** wakes the requesting thread. It has one hour to call
`wf.exception.take({request})`. Only `granted` carries the approved
scope. Check that it still matches before acting once. A second claim
returns `used`. A process decision records your permission for a procedure
you control. It gives no additional tool or account access.

### GitHub pushes

```js
async () => wf.exception({
  kind: "githubPush",
  repo: "acme/widgets",
  branch: "ci/check-inputs",
  head: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  before: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
  login: "owner",
  reason: "The GitHub App cannot push the workflow change."
})
```

The thread supplies the full local commit id and the expected remote tip.
For a new branch use `before: "new"`. The service checks the local branch
in the thread's T3 project, requires a single matching origin push URL
and calculates the commit range. For creation it uses the merge base
with the locally tracked `origin/HEAD`. Keep that ref up to date. Review
requires complete history. In a shallow checkout run `git fetch --unshallow`
before requesting a push.

Review the account, branch, full commit ids and the commits in the thread.
The file count describes the final diff. The workflow warning covers
intermediate commits too. A branch workflow can run before PR review.
**Push once** asks the service to perform this push immediately with
the named, active GitHub CLI login on the host. Only new branches and
fast-forwards are supported. The service stops on a changed target or an
account mismatch. It checks the remote default branch just before pushing
and refuses that branch. Git pins the destination commit. An administrator
can still change which branch is the default after the check. Keep a
repository rule requiring PRs on the default branch. The
[GitHub App rules](github-app.md#git-credential-helper) still govern
the agent's own commands.

The decision goes to the original thread. If delivery fails, the watcher
retries that notification only while the thread still has the same
workflow. A replacement thread needs its own request.
Check **Activity** for the start and outcome of a push, even after a
reload. For pushes, `wf.exception.take({request})` only reads status.

| Status | What happened |
| --- | --- |
| `pushing` | The service started the attempt. Wait for the outcome. |
| `pushed` | Git confirmed that this push updated the branch. |
| `unchanged` | The branch already pointed to the reviewed commit. Inspan made no update. |
| `stopped` | A check stopped the push before sending. Read `detail` for the reason. |
| `rejected` | Git or GitHub refused the update. Read `detail` and check the remote. |
| `unconfirmed` | The outcome is unknown. Check the remote before continuing. |

The service never retries a push, including after a restart. If it cannot
save the outcome, the watcher marks the attempt unconfirmed after five
minutes once storage is available again.
**Deny** closes either type of request and tells the thread to continue
within the normal rules.

## Reply buttons

A `gate`, `blocker` or `report` sent with `options` gets exactly those
buttons, and the board does not read the body for them:

```js
async () => wf.send({
  kind: "gate", gate: "merge",
  body: '**ACTION NEEDED:** reply "merge" to merge #81, or "hold" to wait, here: https://github.com/acme/widgets/pull/81',
  options: ["merge", "hold"],
})
```

Each option must be a single line of 1 to 60 characters once trimmed, no two
may match ignoring case, and a send carries at most 8. A send that breaks any
of these fails, names each bad entry by its index, and leaves no card. A
`note`, `event`, `handoff` or `closed` send with `options` fails too. A send
with an empty list gets a card with no buttons.

Without `options`, the board reads the buttons from the body.

When a message has an `**ACTION NEEDED:**` line, its buttons come from that
line alone, or from each such line when it has several. A quoted phrase
elsewhere in the message never becomes a button. On an action line, each quoted
answer after the first `reply`, `answer` or `say` becomes a button. The first
line below gives two buttons and the second gives three:

```text
**ACTION NEEDED:** reply "merge and deploy" to merge #81, or "merge" alone, here: https://github.com/acme/widgets/pull/81
**ACTION NEEDED:** reply how to track it: "advisory", "issue", or "nothing", here: https://github.com/acme/widgets/pull/37
```

Double quotes count whether they are straight or curly. Single quotes count
only when they open after a space or punctuation mark and close before one or
at the end of the line. That rule keeps the apostrophe in `user's` from
starting or ending an answer.

A message with no action line gets one button per `reply "X"` phrase anywhere
in it.

The board trims each answer and drops one that runs past 60 characters or onto
a second line. Answers that differ only in case share one button, and a card
shows at most 8.

A send that opens a card returns that card's buttons as `options`, so the
sender sees what the user will see. A gate whose card has no buttons also
returns a `warning`: the user can still type an answer, but the sender should
send it again with `options`, or quote each answer after `reply` on its action
line.

A button's face is meant for an answer of 1 to 3 words. A `wf.send` whose
answers include one over 24 characters still goes through, and its result
carries a `warning` that names each long answer and points at the
`- "<answer>": <consequence>` line in the body. The full message shows that
line beside the answer's button, and a cut-short button also shows it on
hover, on keyboard focus and when tapped. The check covers answers given as
`options` and, without them, the quoted answers the body offers, whether the
send goes to the board or to a parent thread. On a `merge` or `delivery:<id>`
gate, an answer shaped like a delivery answer gets no warning, because inspan
matches those word for word: stage ids joined by commas and "and", such as
`"merge, deploy, verify and publish"`, or `"skip <id>"`. The check goes by
shape, not by the configured stages. An answer with a space inside a part,
such as `"hold until the downstream checks pass"`, still warns there. The
merge cards inspan opens itself carry no warning.

### The full message

A card's **Full message** button opens its whole message in a dialog. The
top line says `Full message`, which tells it apart from the inspector, then
the card's verdict, its reference, the worker behind it when there is one, and
how long it has waited. The title under it is the ticket's name.

- **Your call** stays in view while you read on a window at least 900 px wide:
  beside the message, or under it on an exception card or when there is no
  message to show. On a narrower window the two scroll as one column, with the
  message first and **Your call** after it. On a window 480 px tall or less
  they scroll together at any width. It shows the checks behind a merge, the
  question, then one button per answer with what that answer does. Pressing
  anywhere on an answer, its description included, sends the same reply as the
  card's button, through the card's undo window. A link or button inside the
  description does its own job instead. Under the answers it says how much of
  the initiative is left. **Reply** and **Ask first** close the dialog and
  open the card's own box, so what you type stays on the card.
  The question is the body's `**Decide:**` line when it has one.
  Otherwise it is the body's ask, wherever it sits: the text after
  `ACTION NEEDED:` (bold or plain), else a `Your call:` sentence, read as a
  question when it names choices with "or", else the body's last question.
  A plain marker or question inside a fenced code block does not count.
  Only a body with none of these falls back to the card's own question, with
  the rest of the card's text under the answers. The answers
  replace the ask when every one has a consequence. A blocker sent with
  `ask` is the exception: **Your call** always shows that ask, a
  `**Decide:**` line stays in the message, and for an oversized message the
  plain text leaves the ask line out
  ([Blocker asks](#blocker-asks)).
- An answer's consequence is a body bullet that starts with the quoted
  answer, as in `- "merge": ships #81 now`. Without one, the board takes the
  words after that answer on the action line.
- **The message** is the rest of the body as markdown: `###` headings, lists
  nested one level, `- [x]` and `- [ ]` items as done and to-do, lists of
  `- **Label:** value` bullets as a two-column grid, inline code, fenced code
  blocks, `>` quotes, and pipe tables with numbers aligned right. The action line, the `**Decide:**` line,
  the `Your call:` sentence or question shown as the ask, and the answer
  bullets leave the message, since **Your call** shows them. When the card's
  text is already in the message, **Your call** does not repeat it.
- **Split plan** shows the plan a ticket bound to its split approval with
  [`wf.split`](globals.md#wfsplit): its PRs numbered in merge order, each
  with branch, scope, acceptance, sub-issue, dependencies and profile; the
  running ticket lead, the planned worker and reviewer with what selected
  each, any choice not applied and why, and who picks a deferred one; the
  labeled settings, with inferred ones marked; what approval writes or
  starts; and each launched worker, with any difference from the plan. The
  plan belongs to the card, so a newer message from the thread does not
  change it. The card itself shows only its ask. A gate relayed through a
  parent thread stores the plan's text in its message too; `GET
  /api/msg/{handle}` returns that text as `planText`, and the message leaves it
  out, so the plan shows once.
- **Thread's last message** shows what the thread said last. It is hidden,
  with a note, when it repeats the message: leaving out blank lines and
  table rows on both sides, its lines match a run of the message's lines
  exactly, with the same indentation, punctuation, links and code, and add
  up to at least 40 characters. When it shares few words with the message, a
  note says it is about something else, since the thread moved on after the
  card.

The `inspan-workflow` skill's `gate-bodies.md` gives the body shape that
fills each part.

The button sits under the ask on every card, and the card's `⋯` menu, its
[context menu](#context-menus) and the inspector's card items open the same
dialog. Opened from the inspector, the dialog sits over it: `Esc` or Close
closes only the dialog and puts focus back on the inspector's button. In a
browser without modal dialogs, the inspector closes before the dialog opens,
and closing the dialog puts focus on the card, or on the Needs you pane
when the filter removes the card's tile. An
answer from the dialog closes the dialog and the inspector, shows the card on
the board, and presses the card's own answer button, so the reply waits in
the card's undo window. When the board has no tile for the card, because the
filter hides it or the card has left the board, it says so and sends nothing.
A card the filter hides keeps its tile while a dictated reply to it is open,
and then the answer goes through that tile.

### Escalation cards

When a board ticket stays idle through its link's `miss` nudges, or its runs
keep ending `failed`, `interrupted` or `cancelled`, the watcher puts an
`escalate` card on Needs you, written in plain words with no code-mode calls
or thread ids.
Its first line says the ticket stopped and isn't responding. The next line says
what happened, such as "No activity since 14:05 MST, and 2 nudges went
unanswered." or "Its last 3 runs failed, and 2 nudges went unanswered." A
worker's escalation still goes to its ticket thread, with the steps an agent
follows.

The page shows that first line as the card's headline, and under it a line it
keeps up to date while the card is open: how long the ticket has been idle,
how many nudges went unanswered, and for a failed ticket how many runs failed
and how the latest one ended. The full message lists the same facts.

Each button runs on the service:

| Button | What it does |
|---|---|
| **Open thread** | Opens the ticket's thread from the page and sends no answer, so the card stays open. A client that sends it as an answer gets the thread link back, and the card stays open |
| **Nudge again** | Sends the ticket one more nudge and resolves the card. If the ticket stays idle for another `down` minutes, the watcher escalates it again on a new card |
| **Relaunch** | Closes the ticket and launches its issue again as a new ticket. Only a ticket with an issue gets this button |
| **Close link** | Closes the ticket, as its row's **Close** does |
| **Dismiss** | Resolves the card. It shows while the ticket's run is busy again or its link has closed, before the card retires on its own ([recovery](globals.md#wf)) |

**Relaunch** and **Close link** resolve the card along with the ticket's other
open cards. Any other answer goes to the ticket thread as a reply, as on any
card.

The card carries `escalation` for the page to render live:

- `reason`: `idle` or `failed`.
- `idleSince`: the ISO time of the thread's last activity, for a live idle age.
- `nudges`: how many nudges went unanswered.
- `failedRuns` and `ended`: on a `failed` escalation, how many runs failed in a
  row and how the latest one ended.
- `thread` and `recovered`: read fresh for each state. `thread` is the
  ticket's current thread.

The card's `link` follows the ticket too, so after a
[move to a new thread](config.md#moving-a-limited-thread) it opens the new one.
Until T3 gives the new thread a link, the card has no `link`, so the page
hides **Open thread** and an **Open thread** answer fails.

An escalate card saved by an older Inspan, with the agent's text and no
`escalation`, is rewritten in this form when Inspan starts.

### Open-issue cards

A ticket can finish while its GitHub issue stays open: its pull requests
merged, but none carried a closing reference such as `Closes #12`. A flow run
that holds the issue then waits on it, and shows it as **stalled** in the
**Flow runs** panel until the issue closes. So when a ticket's `handoff` or
`closed` message closes its link and its issue is still open, the service
puts a `report` card on Needs you for that ticket. Its headline names the
issue and links it, as in "acme/widgets#12 is still open
(https://github.com/acme/widgets/issues/12): close it and reply "closed it",
or reply what remains". The link comes before the instructions, so the
board's 400-character headline never cuts it. The card's label and thread
link are the ticket's. The service never closes the issue itself.

| Button | What it does |
|---|---|
| **closed it** | Reads the issue from GitHub. While it is still open, the answer fails and the card stays. Once it is closed, the card resolves and the issue's Status moves to Done or Not planned ([Issue Status](globals.md#issue-status)). When the ticket recorded the issue's GitHub node and the issue's `owner/repo#N` now answers with another node, because the repository moved and another took its name, the answer fails and nothing is written |
| **launch again** | Launches a new ticket for the issue, with the old ticket's parent issue, project and profile, and resolves the card once the launch starts. When the launch fails, the card stays |
| Any other reply | Launches a new ticket as **launch again** does, with the reply in its brief as what remains of the issue. A reply that ends in `?` fails, since no thread is left to answer a question. With [`decisions.replies`](config.md#board-decisions) on, a reply that reads as a question, a comment or neither asks you first, as [Ambiguous card replies](#ambiguous-card-replies) describes |
| **Dismiss** | Resolves the card and leaves the issue as it is |

When a launch is sent but T3 has not confirmed it yet, the card resolves too:
the launch shows as Launching and is resent until T3 confirms it. When another
ticket closes on the same issue, its card replaces the old one while the issue
is open, and resolves it once the issue is closed. When the board cannot add
the card, for example because the waiting list is full, the same message goes
to the activity feed under the finished ticket.

The card has no `ticket`, since its ticket's link has closed. It carries
`openIssue: {issue, ticket, node?}`, the issue as `owner/repo#N`, the
finished ticket's thread and, when the ticket recorded it, the issue's GitHub
node id. Every read and write for the card checks that node, so a slug that
now names another issue gets no Status write, no card and no launch of the
wrong node. It never carries a `pr`. Its `repo` and `project` come from that ticket, so the
project filter keeps it. Cards raised before an update that removes this card
stay until they are answered or dismissed.

### Ambiguous card replies

A question typed or dictated with no question mark, such as "Tell me what the
bootlog check guards first", does not start with a question word, so the
board's own rules send it as an answer and resolve the card. On a finished
ticket's [open-issue card](#open-issue-cards), "Why is this still open"
launches another ticket. Turn on
[`decisions.replies`](config.md#board-decisions), or **Check ambiguous card
replies** under Settings, Decisions, to have the board ask its decision
provider about such a reply first. The setting is off by default.

The board checks only a reply its own rules would send as free text. On a
card with a ticket, a button's answer, "hold", an answer starting with
"merge", a merge command the board acts on itself (`hold` or `fix` on a merge
gate, `requeue` on an approved card, `ok` on an approved report) and a reply
its question rule catches never wait for a check. On an open-issue card those
words are free text about what remains, so they are checked; only **closed
it**, **launch again** and a reply ending in `?` skip the check there. A
reply, ask or button that holds a credential field, Discuss, and a flow,
offer, run or escalation card's own answers never wait for one either. The provider sees the
card's short ask, the answers its buttons show (never **Open thread**, which
only opens a link) and your reply, with known secrets and credentials typed
into the text masked first. Text with a credential field such as
`password:`, `**API key:**` or `API_TOKEN=`, a key block, or a credential word
on the same line as an opaque value or a UUID (up to 40 characters before the
value, or 30 after it), as in a table row, is never sent, and the board's own
rules handle it. A word such as "secret" in a repository name doesn't count.
This is a short list of common shapes in front of the redaction, not a
guarantee: don't paste credentials into a card reply.
The provider says whether the reply asks for information, comments without
deciding, decides, or is unclear. A weak answer counts as unclear.

| The check says | On a card with a ticket | On an open-issue card |
|---|---|---|
| Asks | Goes as Discuss does: the card stays open marked as asked, and the ticket answers on it | The card asks you to confirm, below |
| Comments | Goes to the ticket as a comment that decides nothing yet, and the card stays open marked as asked | The card asks you to confirm |
| Decides | Goes to the ticket as your answer, word for word, with any condition in it. If the provider reads it as choosing one of the card's buttons, or isn't sure it chooses none, the card asks you to confirm instead | Launches a new ticket with your reply as what remains, or asks you to confirm when the provider reads it as choosing a button or isn't sure it chooses none |
| Unclear | The card asks you to confirm | The card asks you to confirm |

To confirm, the card shows what it could not settle under your reply, with
**Send as my answer** (**Launch with my reply** on an open-issue card), and
**Ask as a question** on a card with a ticket. When the provider says the
reply points to one of the card's buttons, the prompt names that button, and
you press the card's own button to choose it. Nothing is answered until you
press one of them, and your draft stays in the reply box. Editing or clearing
the draft drops the prompt, even while the check is still running, so a
confirmation never sends words you changed, and undoing
a confirmation brings the prompt back. The provider never presses a button for
you or authorizes a merge: a merge still needs an answer starting with "merge",
one of those merge commands, or the card's own button. On an
open-issue card, a reply starting with "merge" is checked like any other.

The provider has 850 ms to answer, and the check waits no more than 1.25
seconds in all. It holds no workflow lock while it waits. It then reads the
card again, and if the card was answered, replaced, moved to another ticket or
given other buttons meanwhile, the reply fails with
"changed while inspan read your reply" and nothing is done. When the check
fails or runs out of time, the board makes the same check of the card, then
answers by its own rules as before; that answer, and one the board's own rules
settle without a check, goes only to the card with the buttons, ticket and
worker inspan read. A confirmation (`decision: true` through the API) must
carry the `at` and `token` the prompt came with and its `check`, and **Ask as
a question** sends the same `check` to the discuss route, so neither answers a
newer card that reused the id, a card that moved to another ticket or worker,
or a card whose buttons changed. Editing the draft while either waits in its
Undo window cancels it. A reply the check sends to the ticket as a comment is announced as a comment, or as queued while the ticket can't
take it yet. Editing or clearing the draft also takes down the prompt's
notice, and a prompt dropped before it showed is announced only as "nothing
was answered".

### Delivery gates and chains

The board keeps no delivery wording of its own. `inspan-ticket` reads ordered
stages from `wf.slot("delivery", { files })` and passes explicit `options` on
each `wf.send({ kind: "gate", gate, body, options })` call. The builtin merge
stage keeps `gate: "merge"` so GitHub reconcile tracks the PR, holds approval
to `head <sha>`, and clears the merge gate once the PR lands. Every later
gated stage uses `gate: "delivery:<id>"`, such as `gate: "delivery:deploy"` or
`gate: "delivery:publish"`.

When a gated stage is followed by a consecutive run of `gate: "chain"` stages,
`inspan-ticket` passes one button per composable prefix, longest first, within the
board's 8-button and 60-character limits. For a pipeline with `merge`
(`always`), `deploy` (`chain`), and `verify` (`chain`), the merge gate sends:

```js
async () => wf.send({
  kind: "gate",
  gate: "merge",
  body: '**ACTION NEEDED:** reply "merge, deploy and verify", "merge and deploy", or "merge" to merge #81 at head d4db97c, here: https://github.com/acme/widgets/pull/81',
  options: ["merge, deploy and verify", "merge and deploy", "merge"],
})
```

Picking a shorter prefix runs that prefix and opens the next stage's own
`gate: "delivery:<id>"` card when reached, such as
`options: ["deploy and verify", "deploy", "skip deploy"]`. Stages with
`gate: "never"` run automatically once their predecessor succeeds; on the
builtin `merge` stage, `wf.pr` `ready` routes the PR to the ticket thread
instead of opening a human merge card, so the ticket runs the `inspan-merger`
verification checks before calling `wf.merge` or falling back to a human
merge card. Stages with
`scope: "post-handoff"` run outside the ticket. Under the default
`closeAfter: "ticket"`, the ticket posts a note on the issue and includes the
remaining checklist in a final `report` and its `handoff` body without keeping
the ticket open. Under `closeAfter: "all"`, each remaining `post-handoff`
stage opens a `delivery:<id>` gate before the ticket closes.
[ADR 0007](https://github.com/OttoOps/inspan/blob/main/docs/adr/0007-composable-delivery.md)
records the composable delivery design.

### Blocker asks

A `blocker` leads with `ask`, the decision as one question with the choices
named, and passes those choices as `options`:

```js
async () => wf.send({
  kind: "blocker",
  ask: "Fix main's red pools test first, or merge #946 past the failing check?",
  options: ["fix main first", "merge past it"],
  body: "check (ubuntu-latest) fails on `pools::the_default_claude_instance` on #946 and on main.",
})
```

inspan stores the blocker as `**ACTION NEEDED:** <ask>`, a blank line, then
`body`. The tile under **Needs you** and the full message's **Your call**
show the ask, the details show the body, and the options are the card's
buttons, with a typed reply as the fallback. The card also carries the ask
as its `ask` field, and **Your call** shows it ahead of any `**Decide:**`
paragraph in the body; a blocker sent without `ask` keeps the Decide
precedence above. On a worker's relayed blocker, a click comes back to the
worker, except an answer that starts with "merge", such as "merge past it"
above, which goes to the ticket because it owns merges. A thread parent
reads the ask first, whatever its `bodyCap`. A blocker with no `ask` and no `**ACTION NEEDED:**` line in its
body fails, so its ask is never left to be picked out of the evidence.

### Blockers with the same cause

When several tickets stop on one failure, such as a red test on `main`,
each blocker names that failure as its `cause`, a short stable string of 1
to 120 characters on one line:

```js
async () => wf.send({
  kind: "blocker",
  ask: "Fix main's red pools test first, or merge #946 past it?",
  options: ["fix main first", "merge past it"],
  cause: "OttoOps/inspan main red: pools::the_default_claude_instance_reads_usage_through_a_t3code_server",
  body: "check (ubuntu-latest) fails on the same test on #946 and on main.",
})
```

Name the failure, not the PR, so every worker it holds writes the same
string. Causes group across repositories, so a failure in one repository
starts with that repository and branch, such as `OttoOps/inspan main red:
<test>`, and one outside any repository names the service, such as
`HeyDeer out of credits`. inspan compares causes ignoring case and spacing. Open cards that
share a cause form a group, listed in `/api/state` as
`causes: [{ cause, cards: [<card ids>] }]`, and each card carries its own
`cause`. **Needs you** keeps a group's tiles together. Each tile shows a
**Same cause** line with a link to every other card in the group, which
moves to that card's tile. A card the filter hides is marked "hidden by the
filter" beside its link. The full message
adds a **Same cause** section with the same links.

Each card in a group is still answered on its own. A worker's ask and its
choices differ from card to card, and so does where an answer goes: on a
worker's relayed blocker, an answer that starts with "merge" goes to the
ticket, even when it is one of the card's own choices such as "merge past
it", because the ticket owns merges. Otherwise one of its own choices, or
"hold", goes back to the worker, a typed question opens a discussion, and
any other typed reply goes to the ticket. One answer sent to every card could
tell a thread something it never asked about. An answer reaches only the
card it was given on, and through it that card's worker or ticket. A card that resolves leaves its group;
the rest stay grouped, and a group left with one card shows as a plain
card again. A thread parent, which has no board, gets the cause as the
message's closing `Cause: <cause>` line, which a `bodyCap` never cuts from
the wake and which `wf.show` keeps, so a ticket can pass it on when it
sends the blocker to the board itself. `cause` applies only to a `blocker`; on any other kind, or
empty, over 120 characters or on two lines, the send fails.

## Filtering the page

The filter bar at the end of the telemetry line narrows the page to the work
you pick. Each filter applies to the decision cards, the ticket tree, the pull
requests, the activity feed, the Settled section, the
[flow queue](#the-up-next-panel) rows and the
[dependency graph](#the-queue--graph-view) at once.

- **Project, Status and Card kind** are multi-select dropdowns. Type in one to
  narrow its list, and Enter toggles the first value left. A project shows as
  the ticket's `owner/repo`, or as its T3 project's title while the repo is
  not known. The filter keeps the T3 project id, so a pick still holds once
  the repo arrives, and
  [ADR 0004](https://github.com/OttoOps/inspan/blob/main/docs/adr/0004-context-projects-by-id.md)
  has the reasoning. Status is running, ready to launch, needs you, blocked,
  blocked: external, paused, ready to merge, in review or CI, alert or done.
  A ticket can hold several: one whose worker runs while its pull request is
  in CI is both running and in review or CI, and a pick matches a ticket that
  holds any picked status. Ready to launch matches the flow queue's Ready rows.
  Blocked: external matches the tickets and flow queue rows that wait on
  something outside the covered repos, as
  [the dependency graph](#the-dependency-graph) defines it.
  Card kind narrows only the cards.
- **Search** narrows the page while you type, with no Enter. Every word must
  appear somewhere in the ticket label, the issue title or number, the repo, or
  the card or feed text. `Esc` clears it, and `/` focuses it when single-key
  shortcuts are on. While [the inspector](#the-inspector) is open, the first
  `Esc` closes it and the next one clears the search.

While a filter is on, each count reads visible/total. A new card the filter
hides shows up as "N hidden", and clicking it clears the filter.

### Contexts

A context is a named filter: a set of projects, statuses and card kinds, plus a
search if you want one. The service stores contexts, so every browser that
opens the board sees the same ones, and a change made in one browser reaches the
others as it happens.

The **Context** menu at the start of the filter bar switches between them.
Picking one applies its filter. **All** clears every filter, and so do **Clear
filters** and the "N hidden" button. While any filter is on, Clear filters
shows how many are on, and its name lists them, such as "Clear filters:
Status and Search on". The same menu edits contexts:

- **Save filter as a new context** names the filter you have on.
- **Save filter to** a context replaces its filter with the one you have on. A
  context whose filter you changed reads "(edited)" until you save or switch.
- **Rename** and **Delete** act on the context you are in. Delete asks for a
  second click.

Each browser remembers its own context and comes back to it after a reload. If
that context was deleted, the page falls back to All. A context changed in
another browser applies here too. A change that arrives while this browser is
saving a context applies when the save finishes, so the newer of the two edits
wins. A context you just saved stays on until the board sends a state that
includes the save, however long that takes.

While a context is on, a browser notification goes out only for a new card
inside it. A card outside it still counts toward "N hidden".

## The inspector

Click a ticket row, a worker, a pull request row or pill, a
card's ask or ticket line, a Triage row, a Settled ticket or an issue in
the [dependency graph](#the-queue--graph-view), or press Enter on a focused
card, row or issue, or a flow queue row,
and the inspector slides in from the right edge with that item's details, 540
px wide, or the full width of the screen when that is narrower. It is a modal
dialog: the board behind it dims, Tab and Shift+Tab cycle through its own
controls, and a click on the dimmed board closes it. In
[Focus](#focus) it docks beside Needs you instead, as a region that is not
modal, and **Back to overview** takes the place of Close. The view stays where it
was, and the lists keep their scroll and keep updating behind it. The row or
card it shows gets the hover shade in place, with nothing redrawn, so you find
it again when the inspector closes.

The inspector zooms in two levels. The `›` button at the end of an
[Initiatives](#initiatives-bottlenecks-and-waiting-causes) row, or a click
anywhere on the row, opens the initiative. From there, or straight from any
ticket, card or issue, it opens one item:

- **Initiative.** Its health and execution slots, its progress, then:
  - **Needs you:** every ask on it and every launch offer for one of its
    issues, then each snoozed ask on its own line with when it wakes and what
    it waits for, such as "Snoozed, wakes in 1h 0m, at 14:05 · ready when
    after the release". Each names its ticket, which opens that ticket (a
    launch offer names its issue, which opens that issue), and has Go to
    card, which closes the inspector and focuses that exact card in Needs
    you, opening the snoozed list when it is there. When the filter hides
    that card, Go to card says so and the inspector stays open. An ask that
    is due also has Full message.
  - **Needs investigation:** each of its stops as Needs investigation names
    it, such as `Worker failed 1h` on `widgets#50 PR 1/2`, with Inspect.
  - **Blocker chain:** each blocked ticket that holds other issues, with its
    card, the issues it holds directly, the ones it adds further down, an
    Inspect button and **Trace on Graph**, which opens that initiative on
    Queue & Graph with the blocker focused.
  - **Open tickets:** in the order Issues in progress shows them, each with
    its state, its current step, such as `PR 2/3` or `Step 2/3`, and the
    latest note, gate or handoff from it or its workers, naming the worker
    that sent it, with its age.
  - **PR chain:** its open pull requests, ticket by ticket in part order, each
    with its part, such as `PR 1/2`, its ticket, state and age.
  - **Backlog and done:** its other issues by standing: waiting on
    dependencies, ready, not started and done. An issue the flow holds
    blocked counts as waiting on dependencies, whatever holds it, and so,
    for an initiative with no open ticket, does an issue its run holds
    stalled.

  A ticket or pull request opens that item. Tickets, asks, stops and pull
  requests are named by repository and number, such as `widgets#12` and
  `PR widgets#81`, with the owner added, `acme/widgets#12`, when another
  repository of the same name has the same number, so two repositories'
  `#12` never read alike.
- **Item.** The sections below, plus **Downstream impact** when the item holds
  other issues: each issue it unlocks directly, then each one further down
  with the direct unlock it comes through, tagged when it sits in another
  repository or initiative.

A top bar over both levels holds a breadcrumb, `Initiatives / Sync engine v2 /
widgets#103`, a `Needs you 4` button and Close. The initiative in the
breadcrumb steps back to the initiative, and Initiatives closes the inspector.
`Needs you 4`, which the telemetry line also shows while the inspector is
open, closes it and focuses the top card in one click. With nothing due, the
top bar says so in its place, such as `Nothing due · 2 snoozed`,
`2 due, hidden by the filter` or `Board offline`. An ask that falls due while
the inspector is open brings the button back and is announced, and the
inspector stays where it was.

- **Header.** The ticket or issue as `repo#N`, the PR part such as `PR 2/5`
  only when opened from that worker, the same issue, pull request and parent
  chips as the row (or the worker's own when opened from a worker), the title,
  the live state and age, and the action buttons right below it (Issue, every
  open pull request up to three, T3 thread, and whichever of Pause or Resume,
  Restore, Retry launch, Drop launch, Launch epic or Trace on Graph
  apply; on a finished ticket, Settle sits beside `Ready for you to settle`). When a reviewer has requested changes and the pull request carries
  `readiness.requestedChanges`, the pull request pill splits in two on its
  worker row (or inside the current stage when no worker owns it). The `▸` half
  opens the list of requested changes below the pill, and `#405 changes · 3`
  opens the pull request on GitHub. Each item shows its summary, `path:line` or
  `PR review`, the reviewer, `replied` when the thread has a later comment, and
  `outdated · unresolved` on an outdated thread. A click on the summary shows
  the comment excerpt and the latest reply, while `path:line` or the
  external-link icon opens the thread on GitHub. When GitHub holds more than
  the 20 items the board keeps, a footer counts the rest and links to the pull
  request. Open lists and open items stay open while the board updates, and
  they close when the inspector moves to another item.
- **Needs you.** Open decision cards sit first, right under the header, each
  with inline answer buttons, undo countdown, Full message and Go to card. A
  card shown on its own has the same buttons. [One-time exceptions](#one-time-exceptions)
  use **Review exception** for both approval and denial.
- **Stage ribbon and progress deck.** One interactive ribbon (`Launch`,
  `Build`, `Review`, `Merge`) sits over the current stage's card: latest
  message (loading the full text from `GET /api/msg/{handle}` when cut short),
  active workers (with per-worker state, thread link, pull request pill and
  Pause or Resume; large crews show the first five with a toggle for the rest),
  and a `Before it can merge` section listing each unmet condition (with owner
  waits in amber) plus what merging unlocks. Pressing any stop on the ribbon
  (or using `ArrowLeft`/`ArrowRight`, `Home`/`End`) opens that stage's
  history; pressing the current stop returns to live work. Build shows how long
  it took or has run so far, and Review how long it has run so far, only while
  the board's feed still reaches back to the ticket's `PR 1 worker launched`
  note. Build runs from that note to the first review or CI report, where
  Review starts. Past stages show a neutral filled dot. A green tick means every open pull request is approved
  with passing checks, or every pull request merged. When a condition clears
  while the drawer is open and GitHub's answer proves it, it turns to a green
  tick in place and folds away once pointer and focus leave; without that proof
  it leaves with no tick. When the ticket advances, the ribbon marker travels
  to the new stop. Long commands wrap to fit the inspector. **Copy code**
  appears on fenced code blocks once the full message has loaded. It copies
  the block with its original line breaks. If the browser blocks clipboard
  access, the inspector selects the code for manual copying.
- **Split plan.** The ticket's latest plan from
  [`wf.split`](globals.md#wfsplit), laid out as in
  [the full message](#the-full-message), with each launched worker under its
  PR. While the ticket has an open card that holds a plan, including one
  relayed through a parent, the inspector shows that card's plan with its
  Full message button, and says when the ticket has made a newer plan
  since. Otherwise it loads the plan from `GET /api/plans/{id}`, and again
  whenever a launch report is stored on it.
- **Reports (Triage).** A Triage report leads with why it matters (severity
  guess), its GitHub verification check, ticket-slot capacity before `Launch`,
  the primary actions (`Launch`, `Relaunch…` with verified-identity
  confirmation, `Follow work`, `View PR`, `Dismiss` or `Restore`), the note
  from the filing thread, existing coverage, possible overlapping active
  tickets, and similar reports.
- **Flow standing, links and settings.** A graph issue with no ticket shows a
  flow ribbon (`Blocked`, `Ready queue`, `Launch`), live progress cards for
  each open blocker (stage, pull requests and latest note), and what happens
  next. For a ready issue that is the same wait reason Queue shows, with its
  place in line and the slots in use when a cap is full. For any issue or ticket in the graph, **Links &
  impact** unifies `Unlocks` (direct and further downstream counts) with
  `Blocked by`, `Parent`, `Sub-issues`, `PR stack`, `Stacked`, `File conflict`,
  `Trace on Graph` and collapsed **Suggested links (N)**. Destructive link
  removals, the `In flow` switch and metadata edits (blockers, parent, track
  and priority) sit quietly behind **Edit settings** at the bottom. A chip
  moves the inspector to that issue or its ticket while `Esc` still returns
  focus to the first opener.

The inspector follows its item while the board updates. If the item leaves the
board, the inspector says so, keeps the last details it had and disables its
buttons. In an initiative, an ask, stop, ticket or pull request that leaves
stays in its place at the same size, struck through, until the inspector moves to another item or closes. Its buttons do nothing
but say why, such as "widgets#13 left the board.", so a click never lands on
the item that would have moved into its place, and new ones join the end of
their list. Opening another item
replaces what it shows. Enter on a row that has
left the board but still holds focus opens nothing and announces that the item
is gone. `Esc` or the close button closes the inspector, puts the lists back
at the scroll offsets they had when it opened and puts focus back on the item
that opened it. When that row has left too, focus goes to the row that took
its place, or to the one above when it was the last. The filter, open
disclosures such as the snoozed list, and reply drafts stay as they were. The
next `Esc` clears an active search. While
the inspector is open, the single-key shortcuts stay off except the `g` jumps,
which close it before they move focus. Go to card closes it too.

## Context menus

Right-click a Needs you card, a ticket row, a pull request row, a Done row, a
Triage row, a flow queue row, or an issue, link or lane title in the
dependency graph to open a menu of its actions. The ContextMenu key or
Shift+F10 opens it on the focused item, and a long press of about half a
second opens it on a touch screen. Each menu lists only what applies to the
item now, and each entry does exactly what the matching button or link on the
item does:

- **Card:** its answer buttons, Reply, Discuss this card, Dismiss, Inspect, Show in Tickets, Full
  message, its review link and Open thread. The card's number is not a
  button, so this entry is the way to the ticket's row. An answer or Dismiss waits in the
  same undo window as the buttons, and while it waits the menu offers Undo.
- **Ticket row:** Inspect, Open thread, Open PR, Go to card, Pause or Resume,
  Close ticket on an idle, paused or failed ticket, Retry launch and Drop
  launch on a launch that has not joined, and the worker list toggles.
- **Pull request row:** Inspect and Open PR.
- **Done row:** Inspect, Open thread, Open PR and Settle.
- **Triage row:** Inspect (or Review status when prior coverage ended,
  coverage badges exist or verification failed), Open on GitHub, Open filing
  thread, Follow work or View PR when evidence exists, Launch on clean
  uncovered triage items, Dismiss or Restore, and Copy reference. Routed,
  covered and closed rows have no routine launch entry.
- **Flow queue row:** Inspect, Open on GitHub, Launch for an open issue with no
  ticket, its linked issues, and Copy reference.
- **Dependency graph issue:** Inspect, Open on GitHub, Open T3 thread, Launch,
  **Launch epic…** for an open epic, the dependency edits, Copy reference, its
  links and its lane.
- **Lane title:** **Launch lane…**, Go to first issue and Copy lane name.

The arrow keys, Home, End and the first letter of an entry move through the
menu, Enter or Space runs an entry, and `Esc` closes it and puts focus back on
the item. The single-key shortcuts stay off while it is open. A text field, and
selected text, keep the browser's own menu.

## From a thread

| Call | Does |
|---|---|
| `wf.launchTicket({ issue, parentIssue?, part?, project?, title?, model?, effort? })` | Launch a ticket thread for a GitHub issue. Its link stores `issue`, `parentIssue` and `part` ([issue identity](globals.md#wf)) |
| `wf.dispatch({ project, request, title? })` | Launch a ticket thread in a T3 project to carry out a request |
| `wf.cards({ all?, context?, projects? })` | The open cards, oldest first, each with its `repo` and `project`; `all` includes resolved ones |
| `wf.answer(id, text)` | Answer a card for the user, the same as a button on the page |
| `wf.feed({ limit?, context?, projects? })` | The latest notes and events, each with its `ticket`, `ticketLabel`, `ticketTitle`, `ticketStatus`, `repo` and `project` |
| `wf.board({ parent: "board", all: true })` | Every ticket on the board, with live status |
| `wf.issue({ url, title?, note? })` | Put an issue this thread just filed on the [new issues](#new-issues) list |

```js
async () => (await wf.cards()).map(c => `${c.id} ${c.label}: ${c.options.join(" | ")}`)
```

`context` and `projects` narrow `wf.cards` and `wf.feed` to the same projects
the page would show. `context` takes a saved [context](#contexts)'s id or its
name, and uses only its projects. Its statuses, card kinds and search stay on
the page. `projects` takes a list of T3 project ids. A repo or title value
from an older context works there too. Both follow the page's rule from
[ADR 0004](https://github.com/OttoOps/inspan/blob/main/docs/adr/0004-context-projects-by-id.md),
so a card or row matches by its project id, by the repo or title the board
knows for that id, or, with no project id, by a repo the board ties to the
picked id. A card or row with no project and no repo matches nothing. An
empty list, or a context with no projects, keeps everything. Giving both, or
a context that does not exist, throws. With a filter, `wf.feed` scans the
latest 200 rows and returns up to `limit` of the ones that match.

```js
async () => (await wf.cards({ context: "Widget work" })).map(c => `${c.id} ${c.repo}: ${c.text}`)
```

`wf.launchTicket` finds the T3 project whose workspace `origin` remote is the
issue's GitHub repo, unless `project` names one, resolves `models.ticket` for
that project through the service's slot resolver, and launches a thread that
works the issue and reports to the board. The ticket is labeled `repo#n`, or
`owner/repo#n` when a ticket for another owner's issue of the same name and
number already holds `repo#n`. Launching an issue that already has a ticket,
or a launch that has not joined yet, fails. Precedence for the launch model is:

1. `model` or `effort` passed to `wf.launchTicket`, reported as `modelSource: "argument"`.
2. A work profile named by `profile` that sets `models.ticket`, reported as `"profile <name>"`.
3. The project's entry under `projects` in the user config, reported as `"user project override"` ([per-project model overrides](config.md#per-project-model-overrides)).
4. The repository's entry under `repos` in the user config, reported as `"user repo override"`.
5. The repository's `.inspan.json` or `AGENTS.md`, reported as `".inspan.json"` or `"AGENTS.md"` (or `".t3-workflow.json"` while the repository still has only that older file).
6. The user config's `models.ticket`, reported as `"user"`.
7. Legacy `board.instanceId`, `ticketModel`, `ticketEffort` and `pool` in
   Inspan's config, reported as `"board"`.
8. The built-in default, reported as `"default"`.

The result always carries `instanceId`, `model`, `effort`, which is `null` when
none applies, and `modelSource`. When the resolved choice is a
[pool](config.md#pools) in `models.ticket` or legacy `board.pool`, the launch
picks a provider instance through `wf.pick`, adds `pool` and `reason` to the
result, and logs a feed entry with `instanceId` and `reason`. Every launch
checks its choice against T3's `orchestrator_capabilities`. An unmapped repo, a
missing or disabled instance, an unlisted model, an unsupported effort, an
unknown or exhausted pool, or a failed launch throws and leaves an error card,
never falling back to the built-in default. The launched thread is told to use
the `inspan-ticket` skill, which lives in this repo's `skills/` folder and is
installed as an agent skill, apart from the service.
[The workflow skills](getting-started.md#the-workflow-skills) covers installing
them. Without the skills installed, launched threads do not know the workflow.

`wf.dispatch` launches a thread for work that has no GitHub issue. `project`
names a T3 project by its id or title, ignoring case. The launch resolves
`models.ticket` for that project in the order above, pools included, and
applies `board.runtimeMode` the way `wf.launchTicket` does. The thread's brief
is `request` word for word, followed by a board link, so the thread joins the
board as a ticket. Its label and T3 title are the project title and `title`,
as in `inspan: release`. Without a `title`, the label uses the first
words of the request. When a ticket on the board, open or done, or a launch
still waiting to join already has that label, the label gets ` (2)`, ` (3)`
and so on. When the scratch thread of a question from Ask calls
`wf.dispatch`, the question records `dispatched: { thread, link, projectId,
project, label }`, where `project` is the project title. The result has
the same fields as `wf.launchTicket`'s. An unknown project or an empty request
throws and launches nothing. A model that does not resolve or a failed launch
throws and leaves an error card.

<a id="new-issues"></a>
## Triage

A thread that files a GitHub issue reports it with `wf.issue`, and the board
keeps it on a list of new issues until someone acts on it. Threads know to
report because `inspan-setup` installs a short rule that Claude Code and
Codex load in every session, so it reaches threads that run none of the
[workflow skills](getting-started.md#the-workflow-skills). Each entry records
the issue's URL, `repo` and `number`, and the `title` and `note` the thread
passed. It also records the filing `thread`, with its T3 `threadLink` and
`threadTitle`, and `at`, the time the thread reported it. An entry's id looks
like `n3`, and the list survives restarts. If T3 can't give the thread's link
and title when the issue is reported, the entry keeps them empty. The next
report of that issue fills them in.

An issue goes on the list once. Reporting it again, from any thread, changes
nothing. Neither does reporting an issue that already has a board ticket, open,
done or still waiting to join. When both sides have a GitHub node id, the
board matches by that id. Otherwise it uses the issue's full address or,
for a ticket without an issue, its `repo#n` label. Labels leave out the
owner, so the same label can match an issue in another owner's repository.
If a ticket's launch ends before the ticket joins, dropped by hand, by `inspan doctor
--repair`, or because its thread was archived, deleted, settled or ended
badly, the entry it took off the list comes back with its id, time, thread,
dismissal and `github` record, unless another open ticket or launch names the
issue, and the board note about the drop says so. That is the entry launched
last at the issue's address, unless a read showed it was another issue than
the one the launch names, as
[ADR 0075](https://github.com/OttoOps/inspan/blob/main/docs/adr/0075-return-a-launched-report-when-its-launch-ends-or-its-issue-reopens.md)
describes. A retry keeps it launched. An entry an older release left launched
after such a drop comes back when the issue is reported again. Reporting an
issue under the `owner/repo` and
number GitHub moved it to also matches its entry. `wf.fileIssues` gets the
node id when it creates the issue. `wf.issue` looks it up when reporting,
unless `sync` is `false`. When the report has a node id, only a launched
entry with that id comes back. A different issue at the same address gets
its own entry.

- **Launch** runs `wf.launchTicket` for the entry's issue, with its title as
  the ticket's title. When the launch succeeds, the entry leaves the list and
  the ticket shows in Dispatch under Issues in progress. A launch that fails leaves the entry in
  place and an error card, as any failed launch does. Launching the same issue
  from the Launch tickets box also takes its entry off the list.
- **Dismiss** takes an entry off the list without touching GitHub. Dismissed
  entries stay in the store, and **Restore** puts one back.

A worker or standalone thread that already took an entry's issue does not take
it off the list. Instead, the entry's `coveredBy` in `/api/state` names each
worker or standalone pull request whose `issue` is that issue, best first:

| `kind` | Means |
|---|---|
| `merged` | the worker's or standalone thread's pull request merged (`PR #N merged`) |
| `pr` | the worker's or standalone thread's pull request (`PR #N open` while open or queued, `PR #N closed` when a standalone pull request closed unmerged, or `PR #N ended` when it is no longer tracked as open, according to `pr.state`) |
| `worker` | the worker is still open and has no pull request yet |

Each entry also gives the `ticket` and `worker` labels, their threads as
`ticketThread` and `thread`, the worker's `link` and `status`, and its `pr`
(with `repository` and `number`, or `null`). A finished worker with no merged
pull request covers nothing. An entry no worker covers has an empty
`coveredBy`. [Where each entry belongs](#where-each-entry-belongs) says how
this coverage decides whether the entry still needs you.

Each entry also carries `github`, the record of what inspan last checked about
the issue on GitHub, as
[ADR 0069](https://github.com/OttoOps/inspan/blob/main/docs/adr/0069-verify-a-reported-issue-before-trusting-its-state.md)
describes:

| Field | Means |
|---|---|
| `state` | `open`, `closed` or `unknown`. An entry that no read has checked is `unknown`, which includes every entry filed before inspan kept this record until a read checks it |
| `checkedAt` | the ISO time of the read that last checked the issue, or `null`. The entry's `checkedAtLocal` gives the same time on the local clock |
| `stale` | `{since, last, reason}` while reads after `checkedAt` have not checked the issue, else `null`. `since` is when the earliest of those reads inspan still knows of was sent, and `last` when the newest was. inspan keeps only those two, so a checked read sent at or after `since` but before `last` moves `since` to `last`. `reason` is the kind of the newest: `failed` when the read failed or came back incomplete, `notFound` when GitHub could not find the issue, as when it was deleted or access to it was lost, or `identity` when GitHub answered about another issue. Of failed reads sent in the same second, the reason later in that list wins |
| `nodeId`, `repoId` | GitHub's node ids for the issue and its repository, from filing or reporting the issue, or from the first successful check if the ids were unknown |
| `repo`, `number` | the `owner/repo` and number GitHub gave at the last check. After a rename or transfer they differ from the entry's own |
| `closedAt` | GitHub's close time at the last close inspan saw. It stays when the issue reopens |
| `history` | each state change inspan saw, oldest first, as `{state, seenAt}`, up to the last 16 |

Only a read that checks the issue changes `state`, so nothing but GitHub's own
answer about this issue marks an entry closed. Once inspan has the issue's node
id, a read checks the issue only when it returns that id. Before then, the read
has to name the entry's own `repo` and number and describe an issue GitHub
created in the hour ending at the report, including the same second. If the
reporting machine's clock lags behind GitHub's, an issue that appears newer
than the report stays unverified. A retry that identifies that issue gets
its own entry. The board can follow a rename
through GitHub's redirect. Another owner's repo of the same name or a repo
that takes over the old name can hold a different issue at that number.
An issue reported more than an hour after filing can't be checked this way, so its
entry stays `unknown`. A read that fails, can't find the issue, or answers
about another issue keeps the last known state and sets `stale`, and a checked
read clears `stale` only when no failed read was sent after it. A read sent no
later than the last one that checked the issue changes nothing, so reads that
finish out of order never move the state back. A read applies only to an entry
filed in an earlier second than the read was sent, and only when it asked about
the entry's issue, at the place GitHub last gave or, before any read, at the
entry's own `repo` and number, or when it returned the entry's node id. Launching, dismissing and
restoring an entry keep its `github`, and so does a restart. Launching an entry
inspan has checked also hands the launch the node id, so the launch stops when
GitHub can't confirm that the entry's `repo#n` still names that issue.

Each [GitHub reconcile](#github-reconcile) reads the entries the list shows,
the ones not dismissed and with no open ticket, when each is due. An entry no read
has reached is due at once. After that, an entry is due 30 minutes after its
last read, or 6 hours after it while it reads `closed`, so an issue reopened
on GitHub reads `open` again. The last read is the newer of `checkedAt` and
`stale.last`, so an entry whose reads fail waits its turn too. Once a read
has given an entry its node id, later reads ask GitHub by that id, and
entries with the same node id share one read. A closed entry stays on the
list, and a merged pull request in `coveredBy` doesn't change `state`.
inspan skips dismissed entries and usually skips entries whose ticket is
open or still launching. If a loose PR depends on a verified issue and the
ticket matches only by address, inspan still checks the node when due.
That check can find a transfer without returning a covered report to the
list. An entry launched as a ticket
leaves the list, and once that ticket has finished, inspan reads it every 6
hours until GitHub has shown its issue closed for 30 days, by `closedAt` or
else by when inspan saw the close. When such a read finds the issue open
again after a close, the entry comes back on the list as `reopened`, and a
board note says so. An issue still open when its ticket finished stays off
the list, since its open-issue card asks about it. Showing the page reads only what inspan stored. With
`reconcileIdleMinutes` at `0`, inspan reads no entry, so each keeps the
`github` of its last read, or `unknown` if no read has run.

A covered entry's row carries a badge for each worker in `coveredBy`, with a
mark, a word and a color: PR #N merged in green for `merged`, PR #N open in
blue for `pr`, and Running in its worker in blue for `worker`. Routed entries
offer View PR or Follow work in place of Launch, entries with ended coverage
or unverified reads offer Review status, and confirmed closed entries never
offer a launch action, as [Where each entry belongs](#where-each-entry-belongs)
says.

The page gets a reported issue within seconds, on the same event stream as
everything else. Reports that arrive live during the current session carry a
`Live` badge so they stand out from the backlog already on the page, and live
arrivals are never implicitly selected. While the pointer or focus is in
Triage, a new entry waits behind an "N new" button in the toolbar, and an
entry that leaves, or moves out of the picked view, stays as a placeholder
("widgets#43 launched", "widgets#44 routed", "widgets#45 closed") until you
move away, so nothing under your pointer shifts. A held row whose
disposition, reason, route or action changes keeps its place, with its
primary action turned off and drawn as it was until you move away, and the
filter buttons and Show dismissed stay as they were until then too.

When no reports need a decision, To triage lists where each report went
instead of an empty page. The heading says "0 to triage" and how many reports
need a second look, and the groups below each carry their count:

| Group | Reports in it |
|---|---|
| Needs a second look | An open Needs you card asks about it, a ticket, worker or pull request that covers it needs you, is blocked or failed, its issue closed while work on it is still open, or GitHub no longer finds the issue or shows another one at its address |
| Covered on the board | A pull request, worker, ticket, flow run or the Flow queue holds it, with that work's own state |
| Dismissed here | Dismissed on this board, with Restore |
| Closed on GitHub | Closed there, latest first. "Seen closed" marks a report whose close GitHub gave no time for. A merged pull request that covered it shows as "PR #N merged", and the heading counts those reports |

Needs a second look comes first, in amber, and is left out when it is empty.
When several pull requests or workers cover a report, the row, its menu and
the inspector lead to the one that needs the look, on a closed report too. A
report GitHub no longer finds keeps its way to the card or work that covers it,
and offers Review status when nothing does.
A group of more than 11 shows its first 10 behind a "Show N earlier" button,
except Needs a second look, which always shows every report. A closed report
carries a neutral mark, since inspan does not know who closed the issue or
whether it was fixed. A failed GitHub check moves no report: its row says when
GitHub was last read, and the heading counts such reports as "unverified". A row's title opens the report in [the inspector](#the-inspector).
The list holds still under the pointer or focus as the other views do: a report
that arrives meanwhile waits behind "Show N new", and a route that no longer
goes where it says turns off. Each row has the same menu as in the other
views. On a phone or tablet the whole row opens the inspector, which holds the
links to the issue and its pull requests. On a
board with no reports at all, Triage says what lands there and offers
**Launch an issue**. When filtered, empty states and counts distinguish filtered matches from global
totals. When dismissed entries exist and `counts.newIssues` is zero, the
Finished search bar in Activity & Settled carries a Dismissed issues button
that opens Triage on the dismissed list, and Show triage closes it again.

Explicitly reviewed rows can be selected by checkbox (or `x` on a focused
row) and dismissed locally as a batch without closing or editing GitHub
issues. The selection bar states the exact scope in view before dismissing,
offers immediate recovery via Restore or Show dismissed, and keeps any failed
item selected and actionable with a per-item error list and Retry failed
action.

A triage row or ticket row that arrives on the event stream gets a green
tint that fades on its own over about four seconds. An entry held behind "N
new" gets it when you reveal it. Rows already there when the page loads, and
rows a filter change brings back, don't flash. With reduced motion set, the
tint holds still for a moment and then goes, with no fade.

### Where each entry belongs

Each entry also carries one `disposition`, the `reason` for it, a `why`
sentence that says it in words, and a `route` to the work when there is one,
as
[ADR 0074](https://github.com/OttoOps/inspan/blob/main/docs/adr/0074-give-each-reported-issue-one-disposition.md)
describes. The service works them out each time it reads the list, in this
order, so the first that applies wins:

| `disposition` | When | `reason` |
|---|---|---|
| `dismissed` | you dismissed the entry. Restore works as before | `dismissed` |
| `closed` | the last read that checked the issue found it closed, even while work on it is still open | `closed` |
| `routed` | something on the board already carries the work, best first: an open pull request from a worker or from a thread inspan did not launch, an open worker or one still starting under its ticket, the open ticket of a parent issue the flow holds this sub-issue back for, a Needs you card about the issue such as an open-issue card or a flow launch offer, a flow run that holds it, or the flow queue | `pr`, `worker`, `ticket`, `card`, `run` or `queued` |
| `triage` | nothing does, so the entry needs a decision | `reopened`, `coverageEnded`, `unverified`, `open` or `unchecked` |

A `triage` entry's `reason` says why it waits:

| `reason` | Means |
|---|---|
| `reopened` | GitHub reopened the issue after a close inspan saw |
| `coverageEnded` | a pull request for it merged or closed, its worker finished with none, or its ticket finished, and GitHub hasn't confirmed the issue closed. A merged pull request alone never closes an entry |
| `unverified` | GitHub could not find the issue, its `repo#n` now names another issue, or every read so far failed, so its state is unknown |
| `open` | GitHub shows the issue open |
| `unchecked` | no read has checked it yet |

`route` is `null` unless the entry is `routed`. A route's `kind` is `pr`,
`worker`, `ticket`, `card`, `run` or `queue`, and its `label` is the text to
show. A pull request route gives the pull request's `url`. A pull request,
worker, ticket or card route gives the `thread` and T3 `link` of the thread
that holds the work or raised the card, when there is one. A card or run
route gives its `id`, such as `b7` or `run-3`. The
entry's `coveredBy` and `github` stay as they are, so a routed or closed entry
still shows its evidence. Evidence matches an entry by its repository and
number, under both the entry's own slug and the one GitHub last gave, and
evidence that recorded another GitHub node id at that address is left out,
so a new repository that takes a renamed one's old name doesn't borrow its
issues' work. A pull request from a thread inspan did not launch takes the
node id of the entry its thread reported, and a flow launch card records the
node id of the issue it offers.

`counts.newIssues` in `/api/state` counts only the `triage` entries. The list
keeps every entry it had, so a routed or closed one stays findable. A board
ticket that is open or still launching keeps its issue's entry off the list,
as before. Once the ticket finishes, an entry still on the list, such as one
whose issue a thread took on by joining the board as its ticket, goes to the
open-issue card the ticket raised when its issue was still open, and to
triage once that card is gone. An entry you launched from the list left it
at launch and stays off after its ticket finishes, so the open-issue card is
where you decide what happens to the issue next. It comes back when its
launch ends before the ticket joins, or when GitHub reopens the issue after
its ticket finished. Runs, the queue, the
flow's parent holds and flow launch offers count only while the config has a
flow queue whose `launch` isn't `off`, since otherwise nothing launches them.
A cancelled run still holds the issues whose opt-in label it could not
remove. The flow queue is the one the last flow pass saw, ready or blocked,
together with each sub-issue that pass held back for its parent's open
ticket. inspan saves them with the flow settings of that pass, so a restart
keeps them and a change to those settings sets them aside until the next
pass. A parent hold routes the entry only while the parent's ticket or launch
is open. Until the watcher reads a worker's thread after a restart, the
entry uses the pull request the worker reported with `wf.pr`, in the state
the reconcile last saved. The watcher reads a closed worker again on each
pass while its pull request can still change, under a settled ticket too
while the worker's issue is on the list. A closed
worker that reported no pull request counts only once that read lands. An entry
that waits in triage comes back there as itself: after GitHub reopens the
issue, after its pull request closes or its worker or ticket finishes, or
after you restore it. A Needs you card about the issue routes the entry to
that card, so the same question doesn't wait in two places.

Triage opens with how many reports wait, how many are new today, how many
have similar titles, how many have waited four days or more, and, on a wide
screen, the newest one by name. Select the newest to go to its row. Kind, Repo,
Thread and Newest pick the grouping. Kind shows while
[`decisions.glance`](config.md#board-decisions) is on. It sorts reports into
broken, improvements and upkeep, and leaves any the model isn't sure about
under Not sorted yet. In Kind, Repo and Thread the group with the worst report
comes first, and the worst report leads its group.

The mark on each row says how bad the report looks. It is a guess from the
title, and from the model's sorting while `decisions.glance` is on:

| Mark | Means |
|---|---|
| Solid red triangle | Broken, and the title also mentions data loss, security, a crash, a hang, a loop or billing. A report that GitHub reopened gets it too |
| Outlined red triangle | Broken |
| Blue circle with an arrow | An improvement |
| Grey ring | Upkeep, or a report that is already handled |

Each group header counts its marks. The selected report, at first the top one,
opens beside the list on a wide screen and in place on a phone. It shows:

- the word in the title behind the guess, underlined in red
- when GitHub last confirmed that the issue is open
- the open tickets in the same repository that share a word with it, each
  with its state, its open pull requests and, on a wide screen, its latest
  note. The word is underlined in blue. This is a guess and holds nothing back
- the reports with a similar title, with a button to dismiss each one
- on a wide screen, the other tickets in that repository that need you, and
  its other waiting reports unless the list is grouped by repository
- whether a launch has room to start now, which depends on the
  [ticket cap](config.md#the-ticket-cap) alone. In the row of cells, blue is a
  ticket that is open and the bright cell is the one this launch takes. Above a
  cap of 30 the row still has 30 cells and shows the proportion; the number
  beside it is exact

While the pointer or focus is in the list, or for five seconds after a touch,
the selected report stays put. If it leaves the list in that time, the detail
says so and its buttons do nothing, so a click never lands on another report.

On the page, the Triage tab (`#issues`, shortcut `2` or `g n`) always shows the
global `counts.newIssues`, the `triage` entries, so a routed or closed entry
never adds to it. The view opens on To triage, and Unverified, Routed, Closed
and All show the other entries, each button with its count (or `matched/total`
when filtered). The pane heading counts `counts.newIssues` too, whichever button
is picked, and while a search filters the list it shows the matching entries to
triage out of that global total, with the scope line explaining filtered versus
global counts and live arrivals versus backlog. Dismissed entries keep their own
list behind Show dismissed, with Restore. Each non-dismissed row shows its
status pill, age, filing thread and `why` sentence, cut to one line with the
whole sentence in its tooltip, and the inspector shows the full status, GitHub
verification state and `why`. Row, context menu and inspector follow the same
action rules:

| State | Primary action | Goes to |
|---|---|---|
| Clean uncovered `triage` (`open`, `reopened`, `unchecked`) | Launch | starts a ticket for the report |
| `triage` with `coverageEnded`, `coveredBy` evidence, `unverified` or stale check | Review status | opens the inspector; if GitHub confirms current open state and an explicit `owner/repo#n` target, the inspector offers an inline `Relaunch…` confirmation bound to the report and its verified GitHub issue identity, which stops if the issue closes or changes before dispatch |
| `routed` (`pr`) or `closed` with a PR cover | View PR #N | the pull request on GitHub |
| `routed` (`worker`, `ticket`, `run`) | Follow work | the ticket in the inspector, worker thread in T3 or Flow run |
| `routed` (`card`) | Answer | the Needs you card |
| `routed` (`queue`) | View queue | the Flow queue |
| `closed` without a PR or worker cover | *(none)* | Dismiss is the only row action; never offers Launch |

A route with no link to follow shows its `label` as text. When the search
filter hides the card, the button says so. Following a flow run waits for
Flow runs to load, says so when the run has left it or Flow runs did not
load, and gives up once you click, type or change the address first.
Confirmed closed work never offers Launch or Relaunch on the row, menu or
inspector. `coveredBy` badges stay on every row as evidence.

## The flow

With a [`flow` block](config.md#flow) in the config, which you can set from
[Settings](#settings) under **Flow queue**, from `inspan-setup`, or with
`inspan config`, the board starts the next ready issue when a ticket slot opens.
A slot opens when a flow ticket sends its
handoff or `closed`, when its link closes because its thread is gone or
archived, and when its issue closes. The board also picks again on each
[GitHub reconcile](#github-reconcile) pass, so an issue whose last blocker
closed outside the board, or whose ticket's issue closed, is picked up within
one reconcile interval. With `board.reconcileIdleMinutes` at `0`, only a
ticket's handoff or close and `wf.flow.next()` pick.

Each pick reads the queue from GitHub, the same queue
[`wf.flow()`](globals.md#wfflow) returns, and fills the free slots in queue
order. What it does with each issue depends on `flow.launch`:

- **`ask`**, the default, raises a launch card such as "Launch widgets#60
  next? (priority: medium, unblocked by #115)", with **launch** and **skip**
  buttons and a link to the issue. **launch** starts the ticket through
  `wf.launchTicket`, with the same model choice as any board launch. The board
  reads the queue again first: when the flow is off, the issue is no longer
  ready, or no slot is free, the card closes and nothing launches. **skip**
  takes the issue out of the picks and offers the next ready issue in its
  place.
- **`auto`** launches the issue through `wf.launchTicket` and posts "Flow
  launched widgets#60 (priority: medium, unblocked by #115)" to the activity
  feed. `auto` treats a `priority: high` issue like any other. A launch that
  fails leaves its error card, posts a feed event, and skips the issue, so the
  board doesn't retry it on every pass.
- **`off`** launches nothing and reads nothing from GitHub.

An open launch card holds its slot, so a pick never raises more cards than
there are free slots. A pick resolves a launch card whose issue is no longer
ready, for example because it closed, gained an open blocker, or got a ticket
some other way. It also resolves the newest cards when tickets launched
elsewhere took their slots. Switching `flow.launch` to `off` or `auto` resolves every
open launch card on the next pick, and `auto` then launches into the freed
slots. Dismissing a launch card leaves the issue in
the queue, so the next pick offers it again.

A skipped issue stays out of the picks until its labels or blockers change:
adding or removing a label, adding or removing a blocked-by link, or a blocker
reopening puts it back in the queue once a pick sees the change. An issue that is still open after its own board ticket has
finished is skipped the same way, so a ticket that stopped short isn't
relaunched on its own. Skipped issues show in `wf.flow()`'s `skipped` list, and
the Launch tickets box still launches one by hand.

A [flow run](globals.md#flow-runs) over a lane or an epic's sub-issues
launches its members on each pick, ahead of the rest of the queue, within the
run's own slots and whatever `flow.launch` says. Its members raise no launch
cards while the run is active or paused, and every run launch counts against
`maxTicketsTotal`.

A ticket takes one `maxTickets` slot and one ticket slot, however many
sub-issues or workers it runs. The flow also needs a free
[execution slot](config.md#execution-slots) under `maxActiveWork`, where a
ticket takes one slot per open worker, and a paused or
[idle](config.md#idle-tickets) ticket none. Picks,
launch-card answers and every other ticket launch run one at a time, and a pick
holds the board lock while it counts the open tickets and decides, so two
launches can't both fill the same slot. A launch from the Launch tickets box
waits for a pick in progress to finish.

### The up-next panel

With a `flow` block in the config, the Flow queue panel opens Queue & Graph
and shows what the flow will launch next, with its Ready, Blocked and Skipped
columns side by side. They wrap under each other on a narrow screen. It reads `GET /api/flow`, which returns
what [`wf.flow()`](globals.md#wfflow) returns. Reading the panel never records
a skip, raises a card or launches anything.

- The heading counts the ready issues and shows the flow slots free now,
  such as "1 of 3 free". A closed line above the list, **Tickets and limits**,
  reads "Limits from the last read" while the newest read is stale or failed.
  Open it for the slots in words, "1 of 3 flow slots free · launch: ask", each
  limit as used/limit, such as "Flow 2/3 · Tickets 4/30 · Slots 6/40", the open tickets,
  which limit holds the queue when it is not the flow limit itself (the ticket
  cap or execution slots, when they leave less than the flow limit would), what
  the launch mode does with a free slot, and the scope of the rows. The open
  tickets come in two lists. **In flow slots** names the ones that count,
  working or idle. **Take no flow slot** names the rest, each with its reason:
  `idle past the limit`, `paused`, `watching a run`, `not in the flow` or `for
  a pull request`. Flow slots are `flow.maxTickets`, apart from the global caps
  the telemetry line counts. With nothing ready, the Ready column counts the
  open tickets, such as "8 tickets open.", idle ones included.
- The tab, the heading count and the Ready rows count the same list, the
  flow queue's Ready list across every covered repository. The scope line
  says so, and while the filter is on it reads "Filtered: 2 of 13 ready
  issues in the flow queue match. The Queue tab counts all 13.", since a
  filter never changes a tab count. The Ready column heading splits its
  count by who acts, such as `Ready (13 · 1 need you, 2 start next, 10
  wait)`.
- Each ready issue is a numbered row in queue order: its `repo#n` linked to
  GitHub, its title, its priority when it has a priority label, the
  blockers that closed (unblocked by #115), and its milestone and due date.
  A blocker in another repository shows as `repo#n`. The issue that starts
  next is tinted and tagged: **Offered next** or **Starts next** in green
  when a slot is free for it, **Offered** in amber when its launch card waits
  on you, and **Up next** while it waits for a slot.
- **Waiting on other work** lists the opted-in issues that still wait on
  something. Each issue the top bottleneck holds is marked in red. Each row
  names its open blockers from GitHub links or parsed issue bodies, with the
  live state of a blocker that holds a flow slot now, adds "and
  more" when GitHub lists more than 100, notes PR stack holds (with the base
  PR, branch or part), file conflicts with running tickets when
  `flow.serializeFileConflicts` is enabled, unresolved dependency references
  or an unlinked plain `blocked` label, or reads "blocked: external" for an
  issue with that label.
- **Skipped** lists the issues the flow skipped ([skip memory](#the-flow)),
  each with the same details as a ready row.

Waiting on other work and Skipped start open, and their headings fold them. Each row is one
stop for `j`, `k` and the arrow keys, keeps its focus when the queue reloads,
and opens its issue in [the inspector](#the-inspector) on a click or Enter.

A ready row carries no state pill, since the column already says ready.
Instead every ready, blocked and skipped row names its wait from the
issue's `wait` ([`wf.flow`](globals.md#wfflow) lists the kinds): a short
reason such as **Offered**, **Starts next**, **Flow limit full**, **Cap
full**, **Queued**, **Run full** or **Blocked**, then a line that says who
acts and the server's `next` sentence. **You act** marks a wait a person has
to clear; any other says **No action needed** and why: the flow acts on its
own, other work has to finish, or the launch is under way. A hold the
planner enforces reads "Waits until ...", one it does not "Moves on when
...". The line ends on a button for each thing to open:

- **Answer card a5** goes to that launch card in Needs you, as the summary's
  Answer in Needs you does,
- **Inspect #5** opens a blocker or the issue picked ahead in the
  inspector, or, for an issue the graph does not hold, **Open #5** opens it
  on GitHub in a new tab,
- **Run r2** moves focus to that run in Flow runs, opening History for a
  finished one. On a paused run focus lands on Resume, and on a cancelled
  run with labels left to remove, on Retry label removal,
- a setting, such as **Execution slots setting**, opens Settings at the
  Flow section and focuses that field once Settings has read it, unless
  you click or type first.

Back, or closing the inspector or Settings, puts focus back on the button in
the row. When a refresh has taken that button away by the time Back returns
from Needs you or Flow runs, Back lands on the row itself. When the filter
hides the launch card, or the card or run is gone, the row says so under its
buttons until the filter changes, and for a hidden card focus moves to Clear
filters. A reference into another repository reads `repo#n`, and
`owner/repo#n` when another owner has a repository of the same name, so two
issues that share a number never read alike. Advisory edges (`codeDep`, and
`fileConflict` while `flow.serializeFileConflicts` is off) show on their own
line, "Advisory, holds nothing", apart from the hold. A blocked row that
waits on something outside the covered repos also carries an **external**
pill. The filter
bar narrows these rows like the rest of the page, and while it is on, each
heading count reads visible/total.

The panel reads the queue when the page loads, when a ticket opens or
finishes, when a launch card opens or closes, and once a minute while the tab
is open. These reads reuse a flow read under 20 seconds old when no flow write
came after it. Refresh reads it again from GitHub now, and the line beside it
says when the shown read was made: Reading the flow queue, Read at a time,
Refreshing over that read, Last read at a time for a stale or partial read,
or Not read yet after a failed first read. A GitHub error shows under the
panel. A stale or partial read keeps its rows but drops the wait pills of its
Ready rows, since it cannot say which slots are free, and the panel's title reads Last
read at a time in place of the free slots. The
panel is gone while the config has no `flow` block, and the page then reads
nothing for it.

### Planning work

**Plan work** in the Queue summary opens the planner, a drawer beside the
queue that fills the screen on a phone. It queues issues or launches them now
without the dependency graph, and it changes nothing until you press an
action.

From top to bottom it shows the search box, the issues you picked, the issues
you can pick, and a bar that stays in view:

- how many tickets still fit, with one block per ticket the board allows. The
  ones your picks would start light up before you press;
- the flow's slots in use, as in `Flow 11/13`;
- **Add to the queue** and **Launch now**, each with what it will do: where the
  issues join the queue or what holds them, the first queued issue a launch
  skips ahead of, how many free places it uses, and in amber when it starts an issue whose blockers are
  still open.

The button at the top right says how the flow launches (Ask to launch, Auto
launch or Launch off, or that the flow or its queue is off). Press it to read
the rules under the current config:

- what `flow.launch` does when a flow slot frees: `ask` raises a launch card
  in Needs you for the first ready issue in the queue, while an active flow
  run's members launch with no card, `auto` launches the first ready issue
  with no card, so adding an issue to the queue can start work on its own,
  and `off` starts nothing;
- how an issue joins the queue: through the `flow.optIn.label` label, plus
  any other opt-in filter such as a milestone, through a milestone the board
  cannot set, or, with no `flow.optIn`, by being open in a covered
  repository;
- that the flow takes ready issues by priority, milestone due date and age,
  and that the order you pick issues in changes nothing;
- what a flow run does: it launches one epic's open sub-issues or one lane's
  issues in dependency order, in its own run slots and with no launch card,
  and only once you preview it and confirm. With `flow.launch` set to `off`,
  it says a run would launch nothing.

With the flow queue off or not enabled, it says there is no queue to add to
and only Launch now starts work. When the last flow read failed or came back
stale, it says the policy may be out of date, holds Add to the queue, and
offers **Read the flow again**.

**Issue, URL or search** takes `owner/repo#41`, a GitHub, GitLab or Jira
issue URL, or a Jira key such as `PROJ-123`, several at once separated by
spaces, commas or new lines (a comma inside one issue URL stays part of
it), or words to search the flow's open issues. The list under
it shows up to 40 matches you can act on from the flow's last read, which includes the
dependency graph of a `flow` block without `maxTickets`, each with its
reference, title and place (Ready,
Waiting, Skipped, Running, Not queued or Open); tap or click one to pick it,
and again to drop it. `Enter` picks the typed references, or picks or drops
the only match.

The list comes in groups, each with its full count: **Ready in the queue** in
the order the flow takes them, or the limit the queue waits on (a flow, ticket
or worker slot), **Not queued** with the place each would join at, **Held &
waiting** with what holds each one, and **Already on the board**, folded to its
counts until you open it or search.

An issue gets no place when the flow would hold it out of Ready after it gets
the label. The planner names the reason instead: open blockers, a stacked pull
request, a `blocked` label, a blocker the flow cannot find, or its parent's open
ticket. When it can only suspect a hold, it says so with "May": a file conflict
with a running ticket, or a milestone that every issue in the flow shares.
It can't see an open pull request that would hold an issue until that issue is
in the queue.

Each picked issue shows:

- its full `owner/repo#n` reference, so two repositories with the same
  short name stay apart;
- its place: its position in Ready among the issues no flow run holds, or
  the flow run that holds it (a paused run holds it until the run resumes
  or is cancelled), what holds it in Waiting on other work
  (blockers, stacked pull requests, file conflicts or unresolved
  references), skipped, held, not in the queue, running, closed, outside
  the covered repositories, or missing from the last flow read;
- its open blockers, priority, milestone and due date, and when the issue
  opened, even if it has yet to join the queue
- whether it can be added to the queue and whether it can launch now, with
  the reason when it cannot;
- the alternatives when it cannot: an issue outside the covered repositories
  can still launch now, and joins the queue once its repository is in
  `flow.repos` or `flow.includeRepos`; an issue missing from the last read
  offers **Read the flow again**, which says so when GitHub could not be read
  and the planner still shows the last read; an issue that has the opt-in
  label but misses the `flow.optIn.milestone` says to set the milestone; a
  Jira or GitLab issue offers **Open in Launch**, which closes the planner
  and fills it into Launch.

An issue with sub-issues is still one issue here: adding or launching it acts
on it alone. Its entry offers **Preview a run of epic owner/repo#n**, which
opens the [flow run preview](#launching-a-lane-or-an-epic) over its open
sub-issues. With several issues picked, the planner says each action acts on
every issue on its own, and that they are not an epic or a run.

**Run an epic or a lane** lists, from the flow's last read, each lane named by
a track and each open epic with at least one open sub-issue, up to 40 at a
time. The search box filters it too, and an epic's reference or URL finds it.
Each entry gives an epic's full `owner/repo#n` reference and title, so two
epics with the same title in different repositories stay apart, or a lane's
name, its open issues and the repositories they are in. A track with the same
name in two repositories is one lane, as it is in a run, while tracks whose
names differ only in case are two lanes. An entry with an open flow run names
the run and offers **Show run**, which closes the planner and moves focus to
that run in Flow runs. Tap or click an entry to open its preview, or type a
lane's name and press `Enter`. A run covers only that epic or lane, never the
issues picked above.

The preview is the same dialog as the graph's, on top of the planner, and it
names each issue by its full `owner/repo#n` reference. Closing it, with Close,
`Esc` or Back, writes nothing and puts focus back where it was in the planner.
**Start run** starts the run once:

- When the run starts as previewed, the preview says it is opening the run,
  then the planner closes and focus moves to the run in Flow runs, with its
  issues shown. If Flow runs does not show the run within 10 seconds, the
  preview stays open and says so, and moves to the run as soon as a later
  read of the flow shows it. **Show run** cancels any pending flow read and
  asks for a fresh one.
- When the run starts with a different plan, the preview stays open and says
  what changed: issues that left or joined the run, issues that moved between
  Starts now and Waits or now wait for another reason, issues that took the
  opt-in label or no longer needed it, issues that could not take it and stay out,
  and issues of the run that its first launch pass could not launch or put
  off. **Show run** then moves to the run.
- When the start fails, the preview says why and runs again before Start run
  can send another start. When no reply came back, it also says the run may
  have started, so check Flow runs first, and it keeps saying so through
  later previews until the next start.

Under the picked issues, the planner describes what each action would do with
the current picks:

- **Add to the queue** adds the opt-in label to each issue that can take it,
  through `POST /api/flow/bulk` with `addToFlow`. The issues join the queue in
  the flow's own order, and the description says what happens when one is
  first in line with a slot free under the current `flow.launch`. While the
  board is reading the flow again, Add to the queue waits for that read, so
  it never acts on a launch policy the new read could change. Add to the
  queue adds only the label, so an issue that also misses another opt-in
  filter, such as the milestone, stays out of the queue until it meets it.
- **Launch now** starts a ticket for each issue that can launch, through
  `POST /api/flow/bulk` with `launch`, outside the queue's order and whatever
  `flow.launch` says. The description gives the free ticket slots: the
  planner sends the issues in the order you picked them, and the board
  refuses the rest once it reaches its [ticket cap](config.md#the-ticket-cap).
  An issue on hold launches anyway, and the description names it.

Each issue then shows its own result, and the footer sums them up. When some
failed, **Retry N failed** sends the same action again for those issues only.
If the GitHub node ID changes or disappears, the planner holds that pick.
Remove it and pick it again to act on the issue now at that address.
When no reply comes back, each issue says it may or may not have applied.
A launch that T3 has not confirmed says so, since the board sends it again
itself. Neither offers a retry, and the planner will not send that action for
the issue again, whatever the other action does meanwhile, until you remove it
from the plan and pick it again. Closing the planner during a write or a
**Read the flow again** keeps the picks, and the results show when you open
it again.

### Launching a lane or an epic

A [flow run](globals.md#flow-runs) launches a whole lane, or the open
sub-issues of an epic, in dependency order. While the config has a `flow`
block, you start one from the dependency graph in Queue & Graph, or from
[the planner](#planning-work) with no graph at all:

- **Launch lane** sits at the right end of each lane heading that holds an
  open issue, and the lane title's [context menu](#context-menus) has the same
  action as **Launch lane…**.
- **Launch epic…** is in the context menu of an open issue that has at least
  one open sub-issue, and in [the inspector](#the-inspector) for that issue.

Either one opens a preview, which changes nothing. The preview calls
`POST /api/flow/runs/preview` and shows the four lists that call returns:

- **Opted in** lists the issues that the run labels with `flow.optIn.label`.
  The list is hidden when it is empty.
- **Starts now** lists the issues that the run launches at once.
- **Waits** lists the rest of the run, each with what it waits on, such as
  "Waits on widgets#1" or a free run slot.
- **Skipped** lists the issues that the run leaves out, each with the reason,
  such as closed, external, already running, in a dependency cycle or held by
  another open run.

**Run slots** sets how many of the run's tickets run at once. It starts at
`flow.maxTickets` and accepts no more than
[`maxActiveWork`](config.md#execution-slots), which the service enforces too,
and which is `maxTicketsTotal` when unset. Each change runs
the preview again, and **Start run** stays off until that preview returns.
Start run sends `POST /api/flow/runs` with the lane or epic and the slots that
the preview used. It also stays off when nothing in the preview can run, or
when `flow.launch` is `off`.

An epic's own ticket opens the same preview. When a ticket launches on a
GitHub issue with open sub-issues, or on a Jira map whose T3 project resolves
first ([ADR 0078](https://github.com/OttoOps/inspan/blob/main/docs/adr/0078-offer-a-jira-map-run-from-launch.md)),
the board raises a card for it once the ticket joins, in place of a serial
split: "start a flow run over the 2 open sub-issues of widgets#10 (1 start
now, 1 wait, 0 skipped), or split it into serial PRs" (or "over the 2 children
of PROJ-1" for a Jira map). **Preview run…** opens the preview above,
and **split serially** declines the run and goes to the ticket without
starting any children. For a GitHub epic, **start run** starts the run with
the default slots. For a Jira map with a selected project, **start run**
opens the preview so you can confirm the destination even in a narrow pane.
Starting the run answers the card. The ticket watches the epic or map while the run
launches its children, as
[An epic's own ticket](globals.md#an-epics-own-ticket) describes.

For a Jira map, Launch resolves the T3 project before reading Jira and asks
for the project whenever routing is unmapped or matches several T3 projects
with the same title. A mixed-case Jira key and its browse URL lead to the same
preview, which shows the child count, free slots, what starts now, each
waiting or skipped child's reason, and Jira links, with no **Opted in** list.
When Jira only answers in part, the preview explains what is missing and
offers **Retry**, keeping **Start run** off until the map's membership is read
in full. **Start run** passes that preview's `membership` fingerprint.

Before you start a run, check the T3 project for children on the same site
with the map's key prefix. Approve only if they all belong in that project.
If the full destination won't fit on the card, you must open **Preview run…**
to see it and start the run there.

If Launch finds unrouted children on a complete map and nothing can start or wait,
it lists those children in the brief and returns the full list in
`epicRun.preview.skipped` without offering a run card.

A standalone Jira ticket keeps its usual brief. If Launch cannot read the
ticket, it still opens the ticket thread and puts the reason in both the
brief and `epicRun.unread`. Launch cannot tell whether the ticket has
children, so it offers no run card. For a known map, the ticket reads it with
[`wf.flow.discover`](globals.md#discovering-a-jira-map), through its approved
Jira connector where the service has no access. Correct any read problem it
names, then retry `wf.flow.preview` with the original browse URL, including
the site's context path. Preview writes nothing to Jira, starts no children
and gives no approval to start a run.

The counts on a card can go stale. If every child has finished or already
has a ticket or run, the next flow pick closes the offer. You can also close
it from the board.

- For a Jira map, open **Preview run…** and choose **Close empty offer**.
  Inspan checks the card and reads the map again before closing the offer
  and notifying the watcher. If a child reopens or membership changes,
  the dialog refreshes the preview. Closing an offer never starts a run.
  **Close** alone leaves the offer open.
- For a GitHub epic, **start run** closes an empty offer and explains why
  there is nothing to run.

The watcher gets the reason and asks whether to split serially or stop.

The **Flow runs** panel sits below the Flow queue and lists every active or
paused run, plus the 10 most recent finished GitHub runs and the 10 most
recent finished Jira map runs, from `GET /api/flow`. Each
row shows the run's state, its lane or epic and its slots, with a bar and
counts for its done, running, blocked, stalled, ready and waiting issues. A blocked
issue has a running ticket waiting on a blocker, gate or
[one-time exception](#one-time-exceptions). A stalled issue's ticket closed while the issue stayed open, so the run
holds until you close the issue or launch it again; the
[open-issue card](#open-issue-cards) for it offers both. The counts change as the run launches issues and their tickets finish. **Show issues** lists each
issue with its status and the reason for it. In an open run, an issue that
waits says what it waits on and links to it, and none of these links opens a
new decision. A ticket's link opens its T3 thread the way the board's other
thread links do. The line starts with one of these words:

- **Needs you** means its running ticket has an open blocker, gate or exception.
  **View decision** or **View blocker** goes to that card in Needs you, and
  Back returns to the link.
- **Held** means it waits on other issues, each linked, or on the ticket for
  its parent issue. Two blockers with the same short name show their full
  `owner/repo#N`, and when GitHub lists more blockers than the flow read, the
  line says so and links the waiting issue. When a nested epic of an epic run
  holds it, the line names the epic's watcher ticket, which closes the nested
  epic once its sub-issues are done. While the epic's ticket is still
  launching, the line says it closes the nested epic once it joins, and when
  no ticket watches the epic, the line says to close the nested epic yourself.
- **Slot** means the issue is ready but the next pick does not launch it.
  The line gives the flow's reason, the one the Flow queue shows for the
  issue, and links what holds it: the issues that launch next or wait ahead
  of it, the launch card or issue that changes the same files, or the setting
  that caps tickets, which opens in Settings. Two issues with the same short
  name show their full `owner/repo#N`. When the run's own slots are full, it
  also names the running tickets and the members whose launch is under way.
  When the flow holds a ready issue on a dependency instead, such as its
  parent's ticket, the line starts with **Held**.
- **Paused** means the run is paused. Its **resume** link moves focus to the
  run's **Resume** button.
- **Stalled** means its ticket closed while the issue is still open. **View
  report** goes to the issue's open-issue card. With no card up, the issue's
  link opens it on GitHub.

A ready issue the next pick launches says so in place of a wait line, an
issue whose launch is under way says that, and while launch is off, each
ready issue says it waits for launch to come back on. The flow's reasons
appear only while the flow read is current. After a failed read, or once a
run's state changes before the next read, a ready issue shows the run plan's
reason until the flow is read again.

The row's buttons act on the run:

- **Pause** stops the run's launches until you press **Resume**, which runs a
  pick at once.
- **Cancel…** asks you to confirm first. Cancelling stops further launches
  from the run and leaves its running tickets alone. The run removes its
  opt-in label from the issues it labelled. When GitHub refuses to remove a
  label, the panel names the issue, and **Retry label removal** tries again.

A [Jira map run](globals.md#a-jira-map-run-in-wfflowruns) shows **Jira map**,
the map's key, which opens it in Jira, and its title, with the same bar and
counts over the map's children. A **Watcher** line names each board ticket on
the map itself, linked to its thread with its status. While the run is open
and that ticket has an open blocker, gate or exception, the line says it waits on
you and links **View decision** or **View blocker** to the card.
**Show children** lists each child: its key, which opens it in Jira, its
title, its board ticket when it has one, and the reason the run gives for it,
such as the blocker it waits on, another run holding it, a failed launch, no
read from Jira since inspan started, or no longer being in the map. In an
open run, a child whose ticket holds an open card says **Needs you** and
links the card. A stalled child says to close it in Jira or launch a ticket
for it yourself, and a ready child in a paused run says **Paused** with a
**resume** link. Pause, Resume and Cancel… act on a map run as on any run.
Cancelling one removes no label and changes nothing in Jira, and its
confirmation says so.

#### Setting up a Jira map run

You can run a Jira map from a single pasted key or browse URL with ordinary Jira
Task issues, with no extra issue types, Jira labels or mirrored GitHub issues.

**Routing.** Map the Jira project key to a T3 project and Jira site under
[`trackers.jira`](config.md#trackers), including any context path such as
`jira.acme.example/jira`. Add `terminal` statuses when Jira's done category
alone does not separate delivered work from cancelled work, and list any GitLab
host that delivers those tickets under [`forges`](config.md#forges) so `wf.pr`,
`wf.merge` and the reconcile track its merge requests:

```json
{
  "flow": { "maxTickets": 2, "launch": "ask" },
  "trackers": {
    "jira": {
      "PROJ": {
        "project": "p-widgets",
        "site": "jira.acme.example/jira",
        "terminal": { "delivered": ["Done"], "dropped": ["Won't Do"] }
      }
    },
    "sites": {
      "jira.acme.example/jira": {
        "cli": "jira",
        "config": "~/.config/.jira/acme.yml"
      }
    }
  },
  "forges": {
    "gitlab.acme.example": { "kind": "gitlab", "cli": "glab" }
  }
}
```

Launch resolves the T3 project before it reads Jira and prompts you when routing
is unmapped or matches several T3 projects with the same title. A bare key in
any case (`PROJ-1` or `proj-1`) and its browse URL
(`https://jira.acme.example/jira/browse/PROJ-1`) resolve to the same canonical
map target and reuse the same run when `trackers.jira` names the site.
Without that mapping, use the browse URL. Choosing a T3 project supplies
neither the missing site nor permission to read it.

When preview lists children as `unrouted`, check the destination of each
child in `skipped` against `trackers.jira` and `trackers.hosts`.
Passing `project` to preview and approved start routes
every child on the map's site with the map's key prefix to that T3 project.
Use it only when those children belong in one repository. If they span
repositories, leave them on hold until you confirm their destinations.

To read the map through an MCP server you already run, with no Jira CLI, list
the server under [`upstreams`](upstreams.md) and name it in the site's entry
instead of `cli` and `config`:

```json
"sites": {
  "jira.acme.example/jira": { "upstream": "atlassian", "adapter": "mcp-atlassian" }
}
```

[Reading through an MCP upstream](config.md#reading-through-an-mcp-upstream)
has the `upstreams` entry, the supported versions and what the account needs.
Restart inspan, run `inspan doctor`, then paste the map into Launch.

**Required tracker permissions.** Inspan writes nothing to Jira on its own. It
holds no Jira token, except one an upstream's config references.

- **Service access (`trackers.sites`, required for Launch to offer the run itself):**
  a cold paste into Launch reads the map before any watcher thread exists, so
  the site needs a `trackers.sites.<site>` entry, with a Jira CLI or an
  upstream, for Launch to raise the run card.
- **Upstream access:** the upstream's Jira account needs browse permission on
  the map, every child and every blocker. Launch, preview, start and the
  refreshes all read through the upstream and ask no agent. When it can't
  answer, they name the upstream and the cause. A child on another site needs
  that site's own access.
- **Jira CLI access:** the
  `jira-cli` account configured in `sites.<site>.config` needs browse and view
  permission on the map and every child ticket (`<cli> issue view <KEY> --raw`),
  plus JQL search permission on the map's project
  (`<cli> issue list --project <PROJECT> ... --raw`) to find backlinks. Give
  each configured Jira site its own `login`.
- **Agent connector access (no `trackers.sites` entry needed).** Paste the
  map's browse URL into Launch. The ticket opens without a run card, because
  Launch asks no agent. The ticket's thread then calls
  [`wf.flow.discover`](globals.md#discovering-a-jira-map), which asks it for
  the map, the backlink search and each child, and answers with
  [`wf.jira.answer`](globals.md#wfjiraanswer) through its approved connector,
  with the same view and JQL permissions as above. Once every read is
  complete it previews the map and asks you to approve the run in its own
  gate. An active run asks the same thread for its refreshes.
  Launch, `wf.flow.preview`, `wf.flow.start` and the board's **Preview run…**
  open no requests. They reuse answers less than five minutes old to Inspan's
  own requests, so if you approve later than that, the ticket discovers the
  map again before it starts the run. Reading Jira directly through a
  connector leaves Inspan's cache unchanged. If a configured CLI or upstream
  fails instead, check its sign-in and permissions for the site.
- **Forge delivery access:** for a GitLab-backed repository, sign `glab` in on
  the host listed under `forges` with permission to read merge requests, diffs,
  pipelines and merge them.
- **Jira writes:** comments, status transitions and closes follow the tracker's
  approvals. Inspan never substitutes `gh issue close` or `wf.issueStatus` for a
  Jira write.

**Sample map and matching child.** Create ordinary Jira Tasks on the mapped
site. List the children under a `Children` heading on the map task, and confirm
the parent and blockers on each child inside a `Flow` block (or a `Part of` /
`Blocked by` line). Copyable map (`PROJ-1`, Task, summary
`Map: Roll out widgets pipeline`):

```text
Coordinate the eight widgets rollout tasks.

h2. Children
* [PROJ-2|https://jira.acme.example/jira/browse/PROJ-2] - Task A: Prepare schema
* [PROJ-3|https://jira.acme.example/jira/browse/PROJ-3] - Task B: Add pipeline hook
* [PROJ-4|https://jira.acme.example/jira/browse/PROJ-4] - Task C: Migrate storage
* [PROJ-5|https://jira.acme.example/jira/browse/PROJ-5] - Task D: Wire ingest
* [PROJ-6|https://jira.acme.example/jira/browse/PROJ-6] - Task E: Wire transform
* [PROJ-7|https://jira.acme.example/jira/browse/PROJ-7] - Task F: Wire publish
* [PROJ-8|https://jira.acme.example/jira/browse/PROJ-8] - Task G: Verify end-to-end flow
* [PROJ-9|https://jira.acme.example/jira/browse/PROJ-9] - Task H: Cut over traffic
```

Copyable matching child (`PROJ-8`, Task, summary
`Task G: Verify end-to-end flow`):

```text
Deliver Task G: Verify end-to-end flow in the mapped GitLab repository.

h2. Flow
* Parent: [PROJ-1|https://jira.acme.example/jira/browse/PROJ-1]
* Blocked by: [PROJ-5|https://jira.acme.example/jira/browse/PROJ-5], [PROJ-6|https://jira.acme.example/jira/browse/PROJ-6], [PROJ-7|https://jira.acme.example/jira/browse/PROJ-7]
* Track: widgets-rollout
* Priority: medium
```

Children with no blockers (such as `PROJ-2` and `PROJ-3`) write
`* Blocked by: none`. Every child must confirm `PROJ-1` on the same Jira site
before the preview includes it as a runnable member.

**Expected preview.** Pasting `PROJ-1` or
`https://jira.acme.example/jira/browse/PROJ-1` into Launch opens the map's
watcher ticket and raises a run offer card with `start run`, `split serially`
and **Preview run…**. With `flow.maxTickets: 2` and the eight Tasks above
(`PROJ-4` on `PROJ-2`; `PROJ-5`, `PROJ-6` and `PROJ-7` on `PROJ-3`; `PROJ-8`
on `PROJ-5`, `PROJ-6` and `PROJ-7`; `PROJ-9` on `PROJ-8`), the preview reports
`verdict: "complete"`, `membershipConfirmed: true`, 8 children, 2 slots, 2 free
slots, a `sha256:` `membership` fingerprint, no skipped entries and no problems:

- **Starts now (2):** `PROJ-2` and `PROJ-3`.
- **Waits (6 children, 8 dependency edges):** `PROJ-4` waits on `PROJ-2`;
  `PROJ-5`, `PROJ-6` and `PROJ-7` each wait on `PROJ-3`; `PROJ-8` waits on
  `PROJ-5, PROJ-6, PROJ-7`; `PROJ-9` waits on `PROJ-8`.

Approving **Start run** in the preview dialog launches only
`PROJ-2` and `PROJ-3` while the map's own ticket stays open as the watcher and
takes no run slot. When `PROJ-3` delivers in Jira and its board ticket closes
while `PROJ-2` is still running, `PROJ-5`, `PROJ-6` and `PROJ-7` fill free
slots independently while `PROJ-4` keeps waiting on `PROJ-2`, `PROJ-8` waits
until all three finish, and `PROJ-9` waits on `PROJ-8`.

**Recovery.**

- **Service restart:** active map runs persist their latest refresh graph (used
  for up to 30 minutes) and per-child launch intents (`launchId` and
  `clientRequestId`) in `store.db`. On startup, recovery matches pending intents
  against board links, pending launches and T3 threads so no child launches
  twice and the run continues without re-approval.
- **Denied or failed Jira refresh (HTTP 401, 403 or unreachable):** when the
  map root read fails, the refresh drops the cached planning graph, holds all
  launches and never finishes the run prematurely. When the map root still
  reads but backlink search or a candidate read fails, the refresh keeps a
  partial graph that still prevents premature completion and skips unreadable
  children, while already-approved ready children whose own reads succeed can
  still launch. Restore Jira access (renew the `jira-cli` session, fix the
  config file or restore project permissions on the connector); the run resumes
  normal dispatch and completion after a successful refresh. On a site bound
  to an upstream, **Show children** gives the upstream's problem as the reason
  for each child it holds, and the run resumes at the first refresh that
  reads the map again. On a
  connector-only site, a stored denial (`httpStatus: 401` or `403` submitted
  through `wf.jira.answer`) has a 5-minute freshness window before the watcher
  is asked for a fresh connector answer again, though a child's ticket closing
  or a post-close refresh can invalidate that child's cached answer sooner. The
  watcher can also ask at once with `wf.flow.discover({ epic, retry: true })`.
- **Partial preview or membership drift:** on an open offer card,
  **Preview run…** opens the preview dialog. When Jira answers in part
  (`membershipConfirmed: false`) or the preview fails, fix access or the map in
  Jira and click **Retry**. When children join or leave the map before
  approval, **Start run** refuses the stale `membership` and refreshes the
  preview automatically so you can review and approve the updated plan. Once a
  run is already active, its offer card is closed: run
  `wf.flow.preview({ epic })` and `wf.flow.start({ epic, membership })` (or
  `POST /api/flow/runs/preview` and `POST /api/flow/runs`) with the fresh
  `membership` to take in new children without relaunching existing ones.
- **Stalled or failed child:** a child whose ticket closed while Jira still
  shows it open (`stalled`), or whose launch failed (`launchFailed`), never
  relaunches automatically. Call `wf.flow.retry({ run, child })` (or
  `POST /api/flow/runs/{id}/retry`) to relaunch it, `wf.flow.drop({ run, child })`
  (or `POST /api/flow/runs/{id}/drop`) to drop it from the run without editing
  Jira (holding dependents as `blockerDropped`), or finish or drop the ticket
  directly in Jira.
- **Pause, resume and cancel:** **Pause** stops further launches and clears the
  cached graph; **Resume** reads Jira again right away; **Cancel…** releases
  waiting children, leaves running tickets alone, writes nothing to Jira and
  sends the watcher a cancel report listing every child's outcome.
- **Completion:** the run turns `done` only after a complete Jira read started
  after the last approved child's board ticket closes, and sends the watcher
  one final report linking every approved child's Jira URL and outcome so the
  watcher can close the map under the tracker's approvals. When a large finish
  or cancel report exceeds `replyCap`, the wake ends with
  `full: wf.show("<handle>")`; its handle stays backed by the run's persisted
  outcomes even after older rows in `messages` are pruned. Because `execute`
  caps serialized outputs at 24,000 bytes and multi-byte characters or JSON
  escaping expand string lengths, read very large reports in fixed Unicode
  code-point chunks such as
  `const chars = Array.from((await wf.show("<handle>")).body); return { total: chars.length, chunk: chars.slice(0, 3000).join("") }`
  (advancing the offset by 3,000 until `total`) so no linked outcome is
  truncated or split across a surrogate pair.

### The dependency graph

`GET /api/flow` also returns `graph`, the issues across the covered repositories
and the board's open tickets with the links between them. With no `flow` block,
or when `flow.repos` is omitted, Inspan discovers covered repositories from active
T3 projects' GitHub remotes and applies optional `flow.includeRepos` and
`flow.excludeRepos` overrides. The graph reads every open issue across those
repositories, so transitive blocker chains stay intact across unlabelled
intermediates. Each open issue in a covered repo and each active board ticket is
a node with `tracked: true`. An issue they link to outside that set, such as a
closed blocker or an open blocker in an uncovered repository, is also a node
with `tracked: false` and what the link carries: `repo`, `number`, `label`,
`url`, `title` and `state`.

The graph reads each open issue's body and sub-issues alongside its blockers
and parent, so it makes no GitHub call per issue. The batched tickets query
reads only active board tickets and body-referenced issues that were not
already in that read, such as closed blockers or issues in uncovered
repositories. Viewing the graph never enables auto-launching. Without
`flow.maxTickets`, `enabled` stays `false` and the Flow queue panel stays hidden.

Inspan parses dependencies from each open issue's body outside fenced code
blocks, inline code spans and HTML comments:

- A canonical `## Flow` block with `Parent:`, `Blocked by:`, `Track:` and
  `Touches:`, or matching GitHub Issue Form sections: `### Parent / Epic`,
  `### Blocked by`, `### Track` and `### Affected files`. Inspan ignores blank
  `_No response_` fields.
- Standard prose directives: `Depends on #N`, `Blocked by #N`, `After #N`,
  `Part of #N`, `Phase P<k> of #N` or `Phase <k> of #N`, cross-repo references
  such as `owner/repo#N` or GitHub issue URLs, and tasklists `- [ ] #N`.
  Tasklists emit sub-issues by default, or blockers under a `## Dependencies`,
  `## Blockers` or `## Prerequisites` heading.
- Sibling title and phase references, such as `Depends on Phase 1` or
  `Blocked by "Setup auth"`, resolve against open and closed issues in the same
  epic or repository when unambiguous, so closing a referenced sibling unblocks
  its dependents cleanly. Inspan flags unresolved or ambiguous references with a
  diagnostic, and unresolved blocker references keep the issue out of the ready
  queue.

Inspan also infers git and file-overlap edges from open pull requests, local T3
worktrees, active ticket links and repository trees:

- **`prStack` (`source: "git"`).** Reads each covered repo's open pull requests
  (`baseRefName`, `headRefName`, `closingIssuesReferences`, `Refs #N` and
  `<type>/<n>-...` branch names) and inspects local worktree branch ancestry
  with `git merge-base`. When PR B targets PR A's head branch or descends from
  A's commits ahead of the default branch, Inspan emits a hard `prStack` edge
  between their issues. Active `inspan-ticket` / `inspan-worker` links carrying
  sequential `part: n/N` chains under the same parent emit `prStack` edges as
  well. A `prStack` edge holds the dependent issue out of `queue` until the
  base PR merges or the earlier part closes, and carries optional `branch`,
  `baseBranch`, `pr`, `basePr` and `part` details.
- **`fileConflict` (`source: "code"`).** Combines modified files from open pull
  requests and local worktrees with repo-relative paths from `Touches:` and
  issue bodies (verified against the repository tree when a local checkout
  exists). Open issues in the same repository whose path sets overlap get an
  undirected `fileConflict` edge carrying `files`. These edges are advisory by
  default; set [`flow.serializeFileConflicts`](config.md#flow) to `true` to
  hold conflicting issues while a colliding ticket is running and avoid
  launching conflicting issues at the same time.
- **`codeDep` (`source: "code"`).** Builds a bounded static dependency graph
  from the local repository checkout across Cargo workspace crates, Rust
  `use crate::` and `mod` edges, `package.json` workspaces, JavaScript and
  TypeScript imports, and Python imports, then maps those edges against each
  open issue's resolved target files and symbol references. When issue A touches
  a lower-level module or defines a unique symbol referenced by issue B's target
  files or body, Inspan emits an advisory `codeDep` edge from B to A carrying
  `modules` or `symbols`. `codeDep` edges are advisory only and never hold
  readiness, enter `blocked`, hold launches even when
  `flow.serializeFileConflicts` is enabled, or raise cycle warnings. Queue-only
  reads skip this pass.

`edges` lists each link once, from the issue that has it. Each edge carries
`source` as `github`, `body`, `git` or `code`, and native `github` wins when
both a native link and a body directive exist:

| `kind` | From, to | Read the other way |
|---|---|---|
| `blockedBy` | the blocked issue, its blocker | the blocker unlocks the issue |
| `parent` | the sub-issue, its parent | the parent's sub-issue |
| `prStack` | the stacked issue, its base issue | the base PR or part unblocks the stacked issue |
| `fileConflict` | an open issue, a conflicting open issue (undirected) | both issues touch the paths listed in `files` |
| `codeDep` | the dependent issue, the lower-level module issue | advisory hint from `modules` or `symbols` |

`warnings` lists graph-level diagnostics with `kind`, `message`, `nodes` and
optional `raw`. `kind` is `cycle` for dependency, parent or mixed cycles,
`unresolved` for unresolved or ambiguous body references, and `blockedLabel`
for open issues with a plain `blocked` label and no open blocker linked. A
mixed cycle reads each `parent` edge as the parent waiting on its sub-issue,
and leaves out `blockedBy` and `parent` links to closed issues. An epic blocked
by its own sub-issues is therefore no cycle. An open sub-issue blocked by an
ancestor is one when every issue on its parent chain up to that ancestor is
open.

Each node's `id` is `owner/name#N`, and its lists use those ids:

| Field | Holds |
|---|---|
| `blockedBy`, `unlocks` | Its blockers, open and closed, and the issues it blocks. `moreBlockers` is `true` when GitHub lists more than 100 blockers. |
| `parent`, `subIssues` | Its parent's id or `null`, and its sub-issues. `moreSubIssues` is `true` past 100. |
| `state` | `open` or `closed`, or `null` when nothing read it. |
| `labels`, `priority`, `milestone` | As GitHub gives them, with `priority` read from a `priority:` label. |
| `track`, `trackBy` | The lane it belongs to, by the rules below. |
| `flowList` | `queue`, `blocked` or `skipped` when it is in that list, else `null`. |
| `ready` | `true` while it is in the ready queue: opted in when `optIn` is set, no open blocker or `prStack` hold, no unowned open pull request closing or referencing it, no unresolved blocker reference, no `blocked` or `blocked: external` label, no active `fileConflict` hold when `flow.serializeFileConflicts` is enabled, and no ticket. |
| `external` | `true` when it is labelled `blocked: external`, or when it has open blockers, GitHub listed all of them, no blocker reference is unresolved, and none is in a covered repo. |
| `ticket` | Its board ticket's `thread`, `link` and `status`, or `null`. |
| `warnings` | Any `cycle`, `unresolved` or `blockedLabel` diagnostics affecting this node. |
| `optIn` | Present only when `flow.optIn` is set. `on` is `true` when the issue carries the `flow.optIn.label` label, and `inFlow` is `true` when it matches the whole `flow.optIn` filter. `locked` says why the board cannot toggle it: its repository is not covered, it is closed or was not read, a ticket is running for it, it is external, or `flow.optIn` sets no label. |

`external` here is wider than a `blocked` issue's `external`, which reports
the label alone.

A node's track follows the first rule that applies:

1. An explicit track label, checking `track:<name>` first, then `*-track`, then
   `area:<name>`, then `Track:` in the issue's `## Flow` block. For example,
   `track: board` maps to `board`, `workflow-track` maps to `workflow`, and
   `area: api` maps to `api`. Within each label form, alphabetical order wins.
   `trackBy` is `label`.
2. Its parent epic. A sub-issue inherits the nearest ancestor's explicit track
   label if one exists; otherwise it and its unlabelled root epic group under
   the root epic's label, such as `widgets#10`. `trackBy` is `epic`.
3. Its milestone's title. `trackBy` is `milestone`.
4. The track of its connected component, only when the component has at least
   two nodes. It inherits the highest-precedence track among its members,
   preferring `label`, then `epic`, then `milestone`, or else the label of the
   member with the lowest repo and number. `trackBy` is `component`.
5. One shared per-repo `Independent` lane named `<owner>/<repo>: Independent`
   for singleton unlinked issues with no track label, parent epic or milestone.
   `trackBy` is `independent`.

Ticket rows on the board carry an **external** pill when their node is
external, and the inspector shows the same pill.

### The Queue & Graph view

The Dependency graph panel in Queue & Graph reads the graph from
`GET /api/flow` even when `config.json` has no `flow` block. This browser
remembers the view you left the board on and opens it there after a reload;
`#queue` in the address opens Queue & Graph, and an older `#tickets-graph` link
still lands there.

When `/api/flow` groups the graph into
[initiatives](#initiatives-bottlenecks-and-waiting-causes), the panel heading
offers three zoom levels, **Grouped**, **Expand** with an initiative's name
and **All issues**. A graph of more than 20 issues across two or more
initiatives arrives Grouped and a smaller one arrives with every issue drawn;
once you pick Grouped or All issues, this browser keeps that choice.

- **Grouped.** One summary node per initiative, in the order the Initiatives
  table uses. Each shows its name, status, progress and reason, and the
  initiatives it holds up, such as `Holds up Billing`. Five or more
  initiatives with no ticket and nothing ready to start fold into one line, such as `16 quiet projects` with how many
  are blocked, waiting or done, and open in place. The filter opens the fold
  when a match is inside it. The tooltip and accessible name keep the rest:
  scope and graph node count, the execution slots its tickets hold (`+w`,
  titled `+ watcher`, when an epic watcher is among them, which holds none),
  the count of tickets in each state, and the blocker edges that cross into
  or out of it, such as
  `→ Holds 1 cross-group edge to Billing (widgets#103 → ledger#58)` or
  `← Waiting on Sync engine v2 (widgets#103 blocks ledger#58)`. A Jira or
  GitLab group reads `local state only (no GitHub dependency edges)`. Above
  them, one line names the critical holding edge: the top bottleneck, what it
  blocks directly and in all, and the initiative it crosses into, with Go to
  card for its Needs you card. The heading counts the issues, edges and
  active initiatives. Its issue count, and the 20-issue threshold that picks
  Grouped, leave out a finished epic's closed sub-issues.
- **Expanded.** Clicking a summary node, Expand, or **Critical path:
  widgets#103 (6 held)** folds the summaries into one strip and opens that
  initiative's dependencies in five columns: Root & epic watcher, Top
  bottleneck (`& active` when a running or waiting ticket sits beside it),
  Direct unlocks, Transitive, and Off the critical path, which lists the
  initiative's other open issues: waiting on dependencies, then ready, then
  not started. The top bottleneck has a red border, every issue it holds is
  highlighted, one held in another repository or initiative in red, and the
  rest are dimmed. With no bottleneck, the columns are Root & epic watcher,
  Active, Waiting on dependencies, Ready and Not started. A card that names
  its blocker reads `Blocked by widgets#103`. A line over the columns names
  the critical path, and a count beside it says how many done issues are
  left out. A node opens its item in
  [the inspector](#the-inspector). Collapse group, or the summary node again,
  goes back.
- **All issues.** The full SVG swimlane view below, where the sync, triage and
  trace controls live.

The graph takes the top 52% of the view above the Flow queue, or 67% while an
initiative is expanded. When the last GitHub read is stale, the heading shows
`GitHub sync 18m ago`; the live ticket states stay current.

The All issues view draws the dependency graph as an SVG swimlane view, with
no library:

- **Lanes.** Each lane is a track, by the rules in
  [the dependency graph](#the-dependency-graph): a track label, else a parent
  epic, else a milestone, else linked issues when a component has at least two
  issues, with unlinked singletons sharing one `Independent` lane per
  repository. Its heading names the track, what set it and how many issues it
  holds. Lanes holding a ticket come first, then label, epic, milestone, linked
  and independent lanes, each in name order.
- **Layout.** A blocker or `prStack` base sits to the left of what it blocks,
  and a parent to the left of its sub-issues, so work flows left to right.
  Advisory `fileConflict` and `codeDep` edges do not constrain column order.
  The same graph always lays out the same way. A wide graph scrolls inside the
  panel, never the page. Each issue shows its `repo#N`, title and state: a ticket's live
  state, or for an issue with no ticket ready, blocked, external, skipped,
  closed or open. Amber still marks only a ticket with an open card.
- **Links.** A solid arrow runs from a native GitHub blocker to the issue it
  blocks, while a dashed purple arrow marks a blocker parsed from an issue
  body. A solid teal arrow marks a `prStack` dependency (`source: "git"`), a
  dotted amber line marks a `fileConflict` (`source: "code"`), and a dashed
  blue arrow marks an advisory `codeDep` hint (`source: "code"`). A dashed line
  runs from a parent to its sub-issue, or a dotted purple line when parsed from
  a body. Adjacent-column links curve within the column gap in either
  direction. Links that span multiple columns in either direction route through
  the row and lane gutters so they do not pass behind intermediate cards, and
  parallel links in a shared gutter take separate tracks. Hovering an edge
  shows a tooltip naming its source, branch/PR or part chain for `prStack`,
  overlapping file paths for `fileConflict`, or the module edges and symbols
  for `codeDep`.
- **Advisory links.** At rest the graph draws only blockers, parents and PR
  stacks. An issue's `fileConflict` and `codeDep` links appear while it is
  hovered, focused or pinned. The **file conflict** and **code dep** legend
  entries are toggles, off by default: turning one on draws every link of
  that kind, except links between two closed issues. Each viewer's toggles
  are kept in the browser.
- **Sync parsed links.** When the graph holds `blockedBy` or `parent` links
  with `source: "body"` that are not yet on GitHub, the panel heading shows
  **Sync N parsed links to GitHub**. Clicking it calls
  `POST /api/flow/sync-links`, which writes each parsed link to GitHub through
  `addBlockedBy` and `addSubIssue` idempotently with `replaceParent: false`.
  The panel then refreshes the graph so synced edges render with native
  `source: "github"` styling, and shows a dismissible status strip that lists
  any per-link permission errors or parent conflicts.
- **Edit dependencies in the inspector.** Opening any issue from the dependency
  graph in [the inspector](#the-inspector) lets you edit its DAG metadata
  directly and refreshes the graph at once:
  - **Confirm or dismiss inferred edges.** Each `body` edge (`blockedBy` or
    `parent`) and advisory `fileConflict` or `codeDep` edge carries two labelled
    buttons. Each label says whether the button writes to GitHub. **Make
    blocker on GitHub** (or **Set parent on GitHub** for a `body` parent)
    writes the native GitHub `addBlockedBy` or `addSubIssue` link; on a
    `codeDep` edge it writes a native `blockedBy` link. On a symmetric
    `fileConflict` edge, **Review blocker for GitHub** previews the proposed
    blocker direction in the inspector (with **Confirm on GitHub**, **Flip**,
    and **Cancel**) before writing the native `blockedBy` link and hides the
    advisory hint once GitHub accepts the link. **Ignore (board only)**
    dismisses the edge without touching GitHub. Dismissing persists the edge in
    the `flow_dismissed_edges` table of `store.db` so it stops showing on the
    graph, stops blocking queue readiness or `flow.serializeFileConflicts`, and
    is skipped by `POST /api/flow/sync-links`. Dismissed edges incident to the
    selected issue appear under **Dismissed edges** with a **Restore (board
    only)** button. Native `source: "github"` edges are never suppressed by
    dismissals. A native `blockedBy` or `parent` link carries **Remove GitHub
    link**, which deletes it on GitHub.
  - **Add or remove GitHub links, tracks, and priority.** Add a native
    `blockedBy` link, set or clear the native `parent` link (with a **Replace
    parent** prompt on a single-parent conflict), remove existing native
    `blockedBy` or `parent` links, and set or clear an issue's `track: <slug>`
    or `priority: <high|medium|low>` label (`POST /api/flow/edge` and
    `POST /api/flow/issue`).
  - **Put an issue in the flow or take it out.** With `flow.optIn.label` set,
    the inspector shows an **In flow** switch for each issue in the graph.
    Turning it on adds the label on GitHub, creating the label when the
    repository lacks it, and turning it off removes it
    (`POST /api/flow/opt-in`). The Graph and the Ready queue refresh as soon
    as GitHub answers, so an issue with no open blocker goes straight into
    Ready. The switch works on open issues in covered repositories, and is
    disabled, with the reason beside it, for closed and external issues,
    issues with a running ticket, and repositories the flow does not cover.
    GitHub errors show under the switch. Graph nodes for open issues outside
    the flow carry a dashed **not in flow** tag, so they read differently
    from queued ones.
- **Triage DAG.** Clicking **Triage DAG** starts a short-lived read-only scratch
  thread (`POST /api/flow/triage`) launched with `runtimeMode: "approval-required"`
  and `interactionMode: "plan"` (and blocked from calling `inspan` `execute`
  operations) over the covered repositories' open issues, existing edges, and
  tracked file layout using the ask model. The thread proposes missing
  `blockedBy`, `parent`, `track`, and `priority` changes as a reviewable diff
  panel above the graph (`flowTriage` in `/api/state`). Nothing is written to
  GitHub until you confirm individual changes or **Confirm all**
  (`POST /api/flow/triage/{id}/apply`), which writes through the same GitHub
  mutations and refreshes the graph immediately. **Skip** or **Dismiss**
  (`POST /api/flow/triage/{id}/dismiss`) discards proposals (or cancels a
  running triage thread) without touching GitHub.
  If T3 has not confirmed the thread's brief, because inspan stopped before
  sending it or T3 did not answer, inspan sends it again on its next pass
  under the same request id, which lets T3 recognize a repeat.
- **Diagnostics.** Dependency or parent cycles, unresolved body references, and
  plain `blocked` labels with no open blocker linked appear in a warning banner
  above the graph, add a badge on each affected node, and show in the
  inspector.
- **Tracing.** Hover or focus an issue, and the chain of issues that block it
  (through `blockedBy` or `prStack`), however far back, turns red, and the
  chain it unlocks turns blue. A closed blocker no longer blocks, so the trace
  stops at it, and a parent link never counts as a blocker. Any incident `fileConflict` or `codeDep` edges
  and their peer issues stay highlighted, its parent and sub-issues keep their
  look, and everything else turns muted until the pointer leaves and focus
  moves out of the graph. The latest hover or focus picks the issue, and with
  the pointer off the graph, the focused issue keeps its trace. Clicking an
  issue pins its trace: it stays after the inspector closes and the pointer
  leaves, until **Clear trace** in the key bar removes it.
- **Filters.** The [filter bar](#filtering-the-page), a saved
  [context](#contexts) and search apply to the graph too. An issue they leave out stays in place with a dashed
  outline and muted text, so the layout never jumps, and the panel's count
  reads visible/total. A ticket matches as its row would; an issue with no
  ticket matches by repo, its ready, blocked, external or closed standing,
  and its label, title, track and milestone.
- **Inspector.** Click an issue, or press Enter or Space on it, to open it in
  [the inspector](#the-inspector).
- **Select several issues.** Ctrl-click, or Cmd-click on a Mac, adds an
  issue to the selection or takes it out. Shift-click adds the issues of its
  lane from the last one picked, in the order the arrow keys move; in another
  lane it adds only the clicked issue. **Select lane** in a lane heading's
  menu adds every issue in the lane. **Select** in the key bar turns on select
  mode for touch screens, where a tap adds or removes an issue instead of
  opening it, until **Done**. While single-key shortcuts are on, `x` selects
  or unselects the focused issue and Shift+`x` adds a range. Escape clears the
  selection. Only GitHub issues can be selected.
- **Bulk actions.** A bar above the graph counts the selection and offers
  **Add to flow** and **Remove from flow** when `flow.optIn.label` is set,
  **Set track…** and **Set priority…** in a flow graph (an empty track or
  None clears it), and **Launch now**, which launches the selected open issues
  that have no ticket. With two or more issues selected, right-click or
  Shift+F10 on one of them offers the same actions, with that issue's own
  actions one level down. Each action is one `POST /api/flow/bulk` request,
  and the graph draws its reply without another read. A strip under the bar
  says how many issues changed and lists each one that failed, by number,
  with the reason; the rest stay applied, and **Select failed** narrows the
  selection to the failures so you can retry them. The selection stays
  through live updates. An issue drops out of the selection if it leaves the
  graph or its GitHub node ID changes. **Select failed** skips it too.
  The grouped and expanded zoom levels hide the bar until All issues is back.
- **Keyboard.** The graph is one tab stop. The arrow keys move between
  issues lane by lane and left to right, as do `j` and `k` while single-key
  shortcuts are on, and Home and End jump to the first and last, and `x`
  selects the focused issue.
- **Live updates.** The graph follows each board update. While the pointer or
  focus is in the graph, a change that would move issues waits until it
  leaves, so nothing shifts under the pointer.

While `/api/flow` has not answered yet, the tab says it is reading the graph
in the space the graph will take, and when that first read fails it says so
there with Retry. When the read answers but no GitHub repositories are
discovered from T3 projects, the tab draws the open tickets with no links,
one lane per repository and a **Tickets** lane for those the board has not
placed, and says so above the graph. When a refresh fails after a good read,
the tab keeps the last graph it read and says so. It says so too when
`/api/flow` answers with `stale: true`. A graph that is not a fresh read
offers no Launch lane, Launch epic or bulk Launch now until a read succeeds.

### Initiatives, bottlenecks and waiting causes

`GET /api/flow` also groups the board's open tickets into initiatives and
ranks the issues that hold up the most other work. Every field below is
additive: an older client ignores it, and the flow route leaves it out when it
does not apply.

Each open ticket belongs to exactly one initiative, picked by the first rule
that matches:

1. **An active or paused flow run** whose epic, members or nested epics hold
   the ticket's issue: `run:<run id>`, kind `epic_run` or `lane_run`.
2. **A root epic** reached by walking the issue's parents: `epic:<epic id>`,
   kind `epic`. A ticket with no graph node, such as a Jira or GitLab one,
   follows its `parentIssue` up through the other open tickets and uses the
   top one as the epic key.
3. **A `track:` label**: `track:<slug>`, kind `track`.
4. **A milestone**: `milestone:<title>`, kind `milestone`.
5. **None of these**: `ad_hoc`, the Standalone row.

A `track:` label shared with a run's lane, a run's epic or a single epic folds
into that initiative, so an issue filed later on the same track joins it.

Graph nodes gain:

- `rootEpic`: the top-most epic above the issue, or the issue itself when it
  has sub-issues and no parent.
- `initiativeId`: the initiative key the rules above give the issue. Every
  open issue's key has a row in `initiatives`.
- `directUnlocksCount`: the length of `unlocks`.
- `transitiveUnlocksCount` and `transitiveUnlocks`: every issue reachable
  through `unlocks`, walked with a visited set so a cycle ends the walk.
- `crossScopeUnlocks`: the reachable issues in another repository or another
  initiative.

The top level gains:

- `initiatives`: one row per initiative that holds an open ticket or an open
  issue, with `id`, `name`, `kind`, `repo`, `runId`, `epicId`, `dueOn`,
  `progress`, `slots`, `health`, `nestedEpics`, `topBottleneckIssueId`,
  `crossGroupEdgesOut` and `completed`. A finished epic carries
  `completed: true` and health `done`, and its row comes after every other row
  except Standalone. An epic is finished when it has no open ticket, no run
  and no launch offer, its root is not in the flow queue, no sub-issue list
  the graph read was cut short, every sub-issue the graph knows is closed,
  including any another initiative holds, and `done` equals a `total` above
  zero. The flow reads a closed issue's parent but not its sub-issues, so an
  open issue under two closed levels of sub-issues is not linked to the epic
  and does not keep it from finishing.
  - `progress` counts `done`, `running`, `blocked`, `failed`, `needsYou`,
    `idle`, `paused`, `waiting`, `ready` and `skipped`. `skipped` counts a
    run's members the run skipped as external, in a dependency cycle (one
    that formed after the run started included), on a launch card, or as
    left open after its ticket finished, and any other issue the flow skipped on a
    launch card, none of which count as `waiting`. Each row counts only the
    issues whose `initiativeId` it is, so an issue a run holds counts in that
    run alone. A run counts its members, and an epic run also the rest of its
    epic's sub-issue tree. An epic counts its sub-issue tree. Every row also
    counts its other open issues, such as those a shared `track:` label folds
    in, and Standalone counts its open issues. Only runs and epics carry
    `total`, and only while the flow is on, because the graph does not read
    every closed issue on a track or milestone. `total` is the sum of the
    issues and tickets the row counts, so it equals `done` plus every other
    count. An issue that no open ticket on the
    board holds counts from the graph as `done`, `ready`, `waiting` or
    `skipped`, and `graphDone`, `graphReady`, `graphWaiting` and
    `graphSkipped` list the ids it counts that way. Every open ticket in the
    row counts by its own state instead, as Issues in progress counts it,
    even one whose issue the graph has not read yet, except an epic's
    watcher (`isEpicWatcher`), which counts for nothing. A ticket whose launch
    is stuck counts as `failed`. Otherwise a ticket with an open blocker card
    is `blocked`, never `running`, and one with any other open card is
    `needsYou`. With no card, a ticket whose thread or any unfinished worker
    has failed, is gone or is stuck counts as `failed`, even beside a live
    worker. Then a ticket whose thread or any unfinished worker is `running`
    or `launching` counts as `running`, and one that is only `waiting` counts
    as `waiting`, never `idle`.
  - `slots.used`, `slots.activeWork` and `slots.activeWorkers` sum across
    the rows to `capacity.slotsUsed`, `capacity.activeWorkUsed` and
    `capacity.activeRunningWorkers` in `/api/state`, with two exceptions: a
    flow launch claimed but not yet on the board counts in `capacity` only,
    and `slots.activeWorkers` counts tickets with a running worker, not
    workers. `slots.activeWork` is the sum of the row's tickets'
    `activeSlots`. A row with no open ticket has zero slots.
    `slots.includesWatcher` is `true` when the row holds an epic's own ticket.
    That watcher holds no slot, so `slots.used` leaves it out, as the
    [ticket cap](config.md#the-ticket-cap) does.
  - `health.state` is `blocked_on_operator` with an open blocker card, on
    any ticket, a failed one included,
    `needs_you` with any other open card, including a stuck launch's report
    that names no thread (matched by its label), or a launch offer for one
    of its issues, `advancing` with a ticket whose thread or any unfinished worker
    is running, launching or waiting, a `failed` ticket included,
    `stalled` when every ticket has
    been silent for at least `stallThresholdMins`, `done` for a finished
    epic, and otherwise `idle`. A
    stalled row carries `stalledMins`, the shortest silence among its
    tickets, each timed from its last progress or, with none yet, its
    launch. `health.reason` says why in a few
    words. An epic's watcher feeds neither liveness nor silence, the same
    way it counts for no work, while a card on the watcher still sets
    `blocked_on_operator` or `needs_you`.
  - The board's Initiatives pane and the Issues in progress group headers
    take health, stalls and every ticket count from the live tickets and
    cards in `/api/state`, by the rules above, and only `total` and the
    `graphDone`, `graphReady`, `graphWaiting` and `graphSkipped` ids no open
    ticket holds from this rollup. The Issues in progress header's done count uses the
    same ids. A ticket that only changes status, which does not make the board
    read `/api/flow` again, or a read that fails, so leaves the pane current,
    and a member that gains a ticket anywhere on the board counts once. A filter in Issues in
    progress hides rows but leaves a group's stall and its watcher's run
    line counting every ticket in it.
  - The Initiatives pane also gives a row, in Glance and the full table alike,
    to an initiative with no open ticket on the board that holds queued work:
    an issue no open ticket holds that this rollup counts in `graphReady`, or
    the epic's own root in Flow Queue when its graph node names the epic, each
    counted as ready; or an issue blocked in the flow or stalled in its run,
    each counted as blocked, never ready. A track whose issues wait in the
    flow queue before its first launch gets one, and so does an epic with
    queued work after its last ticket closed, or with only its root queued.
    Outside Glance, the desktop table leaves out finished epics and initiatives whose open
    issues are all outside the flow or skipped with no run stalled on them.
    It also leaves out a queued row if another row holds its ticket.
    Glance and the phone table include the rest of the flow's initiatives.
    Initiatives with tickets come first, then queued work, then the other
    initiatives. Standalone stays in the footer. A run or an epic reads done over
    total in Glance, the full table and the inspector alike, with a queued
    root counted in the total. Any other counts its open issues with no
    ticket, such as `2 open · ? total` in Glance and `2 open · ? total · 2
    ready` in the full table, whose attention column then gives the launch and
    blocked waits Glance's constraint gives, such as `1 blocked · run
    stalled`, even when no flow list holds the stalled issue. Each row counts
    once in the pane's count and summary, opens in the inspector on its
    progress and backlog, holds still with the other rows, and matches a
    search by its name, epic, run or repository, or by a queued issue's
    reference or title. A status filter matches it by its queued issues' flow
    state: ready, blocked or blocked: external, and the Project filter lists
    their repositories. When a ticket joins the initiative, its row turns into
    a ticketed one in place. Once the last ticket closes and no queued work
    remains, the row leaves the other desktop presets. Glance and the
    phone table keep it for as long as the flow lists the initiative.
  - The Initiatives table's attention column links each open card on the
    initiative back to Needs you by its ticket, such as `widgets#12
    decision` and `widgets#14 blocker`, so two asks stay apart. Two cards
    on one ticket are numbered, `widgets#12 decision 1` and `widgets#12
    decision 2`. It shows two
    links and counts the rest, then one more fact such as a silence. The
    reason for the initiative's status sits under its name. The
    progress text leaves the asks to this column. The
    graph's initiative notes keep naming the cards.
  - A **Needs investigation** group above the Initiatives table lists the
    work that has stopped. A ticket or worker that failed, is stuck or whose
    thread is gone gets a row, as does a ticket whose escalation card has
    not recovered, and a ticket with a blocker card whose open issue holds
    open work downstream. A ticket whose watcher report card has `watch`
    cause `busyStall` gets a Stalled row, timed from the card's
    `watch.since`, with the card as its ask, while that busy spell lasts:
    the ticket still has `busySince` and has sent nothing since the spell
    began. When the watcher sees the thread's run change between two busy
    reads that both name a run, it starts a new busy spell, so the earlier
    run's Stalled row leaves the group. A busy read that first names the
    run, such as the first one after an upgrade, keeps the spell it finds.
    An agent's own report card and an `awaitingAnswer` report get no row of
    their own. An initiative gets a Silent row when its silent
    tickets have gone `stallThresholdMins` without progress and no other
    ticket or worker is running, launching or waiting for a response.
    A PR wait for checks, readiness or the merge queue can appear alongside
    a silent ticket. A separate worker waiting for review can still keep
    the initiative out of the Silent list. Each row gives the reason and
    elapsed time. The marks are pause bars for Silent and Stalled, a
    cross for a failure, a stuck launch or a gone thread, and a triangle for
    a blocker or an escalation. Then come the initiative, the affected tickets, the open
    issues held downstream through open issues, and Inspect, plus Open ask
    when a card waits and Trace when the graph knows the issue. With the
    launch queue on, the impact also names each other initiative it
    reaches. A failed worker's time and ask are its own. The graph counts
    even with the launch queue off, and a stale graph's impact reads "Last
    known". A ticket appears once. An epic watcher, a paused ticket, a
    ticket with an open gate, a launch still joining, a ticket with a pull
    request whose checks are pending or that waits in a merge queue, and a
    ticket or worker whose ready waits on checks (`readyWait`) are expected
    waits, and a ticket or worker whose live state inspan could not read,
    or whose newest read failed (`statusStale`), is a stale read, so none
    of them counts as silence.
    While T3 is not connected the group judges no silence and says so. A
    blocker that holds nothing open downstream stays in Needs you alone.
    While the board is offline, times stop at its last read and the group
    says so. With nothing to investigate the group is gone. The group's
    heading counts what it lists, and a folded pane's summary adds the
    ones that none of its tallies counts.
- `topBottleneck`: the open issue that holds up the most open work. Only an
  issue that blocks at least one open issue is a candidate. An issue that
  touches active work ranks ahead of backlog: it holds at least one open issue,
  and it, or an open issue it unlocks through open issues, has
  an open ticket, sits in the flow queue or on a launch offer, or belongs to an
  initiative with an open ticket other than an epic watcher, an active run, or
  a queued issue. Standalone is not an initiative here, so only its issue's own
  ticket or queue entry counts. With no such issue the backlog's top
  bottleneck wins. Within each tier, an issue whose
  ticket holds a blocker card ranks first, then one with any other card, then
  one with none. Ties go to the higher transitive count, then the higher
  direct count, then the older card. It carries
  `issueId`, `cardId`, `initiativeId`, the direct and transitive issues with
  their counts, and `crossScopeIssues` with each issue's `repo` and
  `initiativeId`. The route leaves it out while the flow is off.
- `waitingByCause`: `personOpenTickets` and `personLaunchOffers` as
  `capacity` splits them, `dependency` and `slot`. `dependency` counts the
  `blocked` issues that wait on other work, leaving out those held only by a
  blocked label. `slot` is the queue less the launch offers. The route leaves
  `waitingByCause` out while the flow is off.
- `capacity` and each issue's `wait`: the flow's room split by limit, and
  the one reason each ready, blocked or skipped issue is not running, with
  who acts and what to open. [`wf.flow`](globals.md#wfflow) lists their
  fields. They come from the same plan the next flow pass runs and the same
  counts as the board's `capacity`, so a full cap and no eligible work can
  show together.
- `syncedAt`: when Inspan last read the flow from GitHub. The route serves a
  read under 20 seconds old again, with its own `syncedAt`, until a flow write
  or `?refresh=1`.
- `stale`: `true` when GitHub failed and the route served the last view it
  read. The initiative rows still use the live tickets and cards, so slot and
  health counts stay current while the dependency and queue counts are as of
  `syncedAt`.

## GitHub reconcile

The board checks what it believes against GitHub on a timer, so a pull request
merged, closed or dropped from a merge queue outside T3 still reaches the board
and its ticket. It tracks:

- each pull request of an open worker link,
- each pull request from a thread inspan did not launch that PRs in progress
  shows, until it merges or closes, each pull request found closing an
  issue the board knows, and each standalone pull request,
- each pull request an open card names, read once when the card opens: from
  its action line, or else from its whole message, and only when it names
  exactly one,
- each pull request `wf.merge` saved as waiting to be queued, or sent to
  GitHub,
- each pull request it last saw in a merge queue, until GitHub records why it
  left or until the first check 30 minutes after it left, so that a removal
  GitHub records late, or never records, still gets a report.

The board gives `gh` 60 seconds per batch of up to 100 pull requests.
It sends one GraphQL query per App installation and one for the repositories
that use your login. When the board tracks no pull requests, it skips this
read. The queries also read each pull request's first 100 review threads,
whether each is resolved, and whether its base branch's protection or
ruleset requires them resolved, for the
[review-thread cards](#what-the-page-shows) of loose pull requests.
`docs/adr/0040-card-review-threads-that-hold-a-loose-pull-requests-merge.md`
has the reasoning. A check runs every `board.reconcileActiveMinutes`, 2 by default, while
a tracked pull request is queued or waiting, and every
`board.reconcileIdleMinutes`, 10 by default, otherwise. Loading the page runs
one too, at most once every 30 seconds.
`docs/adr/0002-github-reconcile.md` in the repository has the reasoning.

Before it checks readiness, the board looks for closing pull requests,
standalone pull requests and changes to reported issues. Each of these
reads gets 60 seconds, including the time to check repository access.
The board queries the repositories the GitHub App can reach with the App
token and sends a separate query for the rest with your login.

Access checks get half the time left in the batch. If they run out of time,
the board keeps the completed checks and uses your login for the remaining
repositories. If GitHub returns `NOT_FOUND` under your login after an
access check failed or timed out, the board treats the result as a failed
read. Your login might lack access to a pull request the App can still see.
The board keeps results from completed queries and pages when a later one
fails or times out.

For a single owner, the board starts the App and login queries together
so a slow page on one doesn't delay the other. With multiple owners, it
runs up to eight queries at a time. When a ticket or worker links a pull
request that could match a closing row, or has already taken one over,
the board gives closing discovery up to 30 seconds of the minute.
That leaves time to check repository names and whether the pull request
should return to PRs in progress. The board checks up to four batches of
names at once so one slow owner can leave others time to answer. A failed
name check leaves a verified rename in place. The board drops an old name
when GitHub reports it missing or identifies a different repository.

The board takes up to 100 GitHub issues from open tickets and New issues
for one owner. It takes the remaining issues and other
owners in turn on later checks. It groups the issues by repository, reads
`closedByPullRequestsReferences` and adds any open pull requests the board
doesn't already show to PRs in progress. Each page holds up to 100 references
per issue, including merged pull requests. The board requests subsequent
pages only for issues with more references, up to 500 per issue, using the
same credential it used for the first page. It skips this read when it
knows of no issues.
`docs/adr/0037-read-closing-pull-requests-on-the-reconcile.md`,
`docs/adr/0041-page-closing-pull-requests-past-the-first-hundred.md` and
`docs/adr/0042-pin-one-github-identity-across-a-paged-read.md` have the
reasoning.

Each check that has a watched repository then looks for
[standalone pull requests](#what-the-page-shows). It reads one owner's
repositories, up to 50 of them, taking the other owners and the rest in turn
on later checks, for up to 100 open pull requests each with their title and
author, and the current names of that owner's repositories a ticket, worker
or loose row holds a pull request under, so a renamed repository's pull
request is not shown twice. The first such check also asks GitHub once who the service's `gh`
login is, and, with `githubApp` set, asks the App its bot's login, again after
the App's settings change or the read failed. A check with no watched
repository makes no such call.
`docs/adr/0039-show-the-boards-own-open-pull-requests-as-standalone.md` has
the reasoning.

When a [new issue](#new-issues) is due for a read, the board then asks
GitHub about the due entries of one repository owner, up to
100 of them in up to 20 repositories. The entry that has waited longest goes
first, counting from its last read or, before any read, from when it was
reported, and later checks take the other owners and the rest in turn. It
asks by the issue's node id once a read has verified one, and otherwise by
the `owner/repo` and number. inspan judges each entry's answer on its own: an
issue GitHub answered whole checks the entry, an answer that GitHub could not
find the repository, issue or node is `notFound`, and anything else is
`failed`, including a query that returns no data or no answer within 60
seconds. A check with no entry due makes no such call.
`docs/adr/0070-read-reported-issue-state-on-the-reconcile.md` has the
reasoning.

The pull request query reads each pull request's readiness: whether it is a draft, its
merge state, its review decision and its checks at the head, with whether
the pull request's base branch requires each one. A check counts when the
base requires it, and every check counts when the base requires none, as
[`wf.pr`](globals.md#wfpr) describes. The board keeps the last read and shows
it in `/api/state` as the pull request's `readiness`, with no further GitHub
call.

For an open pull request whose review decision is `CHANGES_REQUESTED`, and only
for those, each check of a pull request that a worker, a ticket's card or a
merge approval tracks runs one more GraphQL query for its unresolved review
threads, outdated ones included, and its reviewers' latest reviews. The board
keeps up to 20 items and the full count as `readiness.requestedChanges`,
`{items, total}`. Each item carries `id`, a one-line `summary`, an `excerpt`
of about 240 characters with HTML comments, images and `<details>` blocks
removed, `path` and `line` (`null` for a top-level review), `url`, `author`,
`outdated`, and `reply`, `{author, body}`, when the thread has a later
comment. A review that requested changes becomes its own item when its
reviewer has no open thread, or when a person wrote a review body beside
their threads; a bot's summary review beside its own threads does not. A
failed read keeps the last list. The list goes away once the pull request
leaves `CHANGES_REQUESTED`, merges or closes.
A pull request the board tracks only because PRs in progress shows it for a
thread inspan did not launch gets no such query, so its `readiness` carries
`reviewDecision` without `requestedChanges`.

It also reads each pull request's closing issue references, the issues its
`Closes #N` lines name. An open worker link with no `issue` takes the first
closing reference of the pull request its row shows, so a worker launched
without an `issue` still shows the issue it closes. A link that already has an
`issue` keeps it.

Each check compares what GitHub shows now with the board's state now, and
makes them agree:

| GitHub shows | The board |
|---|---|
| Merged | Resolves the pull request's cards opened before the merge, with the note "merged on GitHub at `<sha>`, `<time>`". In the same transaction, clears the ticket's `merge` gate when no other gate card stays open for it (later delivery stages use `gate: "delivery:<id>"`, so reconcile leaves those untouched). Sends each ticket tracking the pull request one `event` to run its post-merge steps. When the service approved the merge itself, or the ticket's merge card from `wf.pr` was still open, it runs the post-merge steps in code instead, as [The board's merge answer](globals.md#the-boards-merge-answer) says |
| Closed without merging | Resolves its cards opened before the close and sends each ticket one `event`. Reopening and closing it again sends another |
| Dropped from the merge queue for `merge_conflict`, `failed_checks` or `manual` removal | Opens a `report` card per ticket that gives the reason, with `requeue` and `hold` buttons, or one card with no buttons and the steps to take by hand when no ticket tracks it. An approval older than the removal is dropped, so the board never queues the pull request again on its own |
| Out of the merge queue for 30 minutes with no removal recorded, no saved approval and no earlier report of that exit | Opens a `report` card per ticket that says no reason was recorded, with `requeue` and `hold` buttons, or one card with no buttons and the steps to take by hand when no ticket tracks it. If GitHub records the removal while that card is open, a card with the reason replaces it. If a check sees the pull request back in the queue first, it resolves the card |
| Waiting to be queued or merged, now mergeable at the approved head | Sends `enqueuePullRequest` with the approved head as `expectedHeadOid`. On a repository with no merge queue, sends `mergePullRequest` the same way, with the approval's method or else the repository's default |
| Waiting to be queued, with a check that counts at the approved head that failed | Holds the approval and opens one `report` card per approval that names the failed checks, with a `fix` button. Queues the pull request and resolves the card once the check is re-run and passes. Resolves the card too when a check sees a new head, whatever that head's checks show |
| Approved at one head, now at another | Opens one new card per ticket: a `merge` gate for the new head, or a `report` when GitHub already has the new head in its queue. Resolves the old gate card, in one transaction with clearing the gate when the new card is a `report`, and drops the old approval |

A gate names its head with the word `head` and the SHA, such as
`head d4db97c`. The board holds a gate that names none to the head the first
check sees, so a push before that check goes unnoticed.

The board records each wake and each removal report per ticket, under the
merge commit, the close time or the removal time, so a later check never
repeats it. It saves a wake and its delivery in one transaction, so a T3 outage
delays a wake but never loses it. An event from before the board started tracking the pull
request, or from before this version of the service first started, stays
quiet. So does a removal dated before the last check that saw the pull request
in the queue, because it belongs to an earlier stay there.

When GitHub refuses the enqueue or the merge, or cannot find the pull request,
the approval stays for the next check. After 3 failures in a row the board
opens a `report` card with GitHub's last message and drops the approval. A pull
request sent to the queue that leaves it with no removal GitHub recorded gets
the same 3 checks. After that report the board keeps reading the pull request
for the rest of the 30 minutes, so that a reason GitHub records later still
gets a report. If no reason shows by then, it does not report that exit to the
same ticket again. The board never sends an approval whose number GitHub now
resolves to another pull request, such as after a repository rename. It drops
that approval and opens a `report` card. Every card the reconcile raises for an
approval carries that `approval` id, so `wf.cards()` callers can match it to
the `wf.merge` call that recorded it. Every fix goes on the activity feed
from `github`.

The tree shows a pull request in the merge queue as `queued`, next to `open`,
`merged` and `closed`. When `gh` cannot reach GitHub, the check logs a warning,
changes nothing, and runs again at the next interval. When one pull request
cannot be fixed, for example because the waiting list is full, the check still
fixes the others, and that pull request keeps its approval for the next check.
A read error for one pull request, other than GitHub's `NOT_FOUND`, changes
nothing for it either.

### GitLab merge requests

The reconcile follows a merge request on a host listed under
[`forges`](config.md#forges) the same way. It tracks a link of the form
`https://<host>/<group>[/<subgroup>...]/<project>/-/merge_requests/<iid>` from
a worker's thread, a card or a gate, and keys it by host and full path, so
`acme/widgets` on github.com and on a GitLab host never share a record. It
reads with `glab api` as the user the service runs as, with prompts off and a
30-second limit per call:

- one GraphQL query for every 10 tracked merge requests on a host, for the
  state, draft flag, head, `detailedMergeStatus`, merge time, merge commit and
  merge train car,
- the merge request's own pipelines for an open one, up to five pages of 100.
  The service judges readiness on the pipeline with the highest id at its
  head whose ref is not a merge train's,
- the merge request over REST for a merged one GraphQL gives no merge commit,
  such as a squash merge, and for a closed one, to read `squash_commit_sha`
  and `closed_at`.

The board shows `detailedMergeStatus` as GitHub's merge state words:
`mergeable` is `CLEAN`, `conflict` is `DIRTY`, `need_rebase` is `BEHIND`,
`draft_status` is `DRAFT`, `checking`, `unchecked`, `preparing` and
`approvals_syncing` are `UNKNOWN`, and every other status, pending pipelines
included, is `BLOCKED`. A merge request in a merge train shows as `queued`.
A merge, through a train or by hand, squash or not, wakes each ticket with
one `event` from `gitlab` that says "merged on GitLab" and names the commit on
the target branch. A close wakes it the same way. When `glab` fails, the
pull requests on GitHub are still checked.

[`wf.pr`](globals.md#wfpr) takes a merge request, so a worker's `ready`
opens its merge card, naming the merge request's URL. An answer to that card
merges it through [`wf.merge`](globals.md#gitlab-merge-requests), which joins
the merge train on a project that has one. The reconcile then merges a
waiting merge request, or adds it to the train, once GitLab shows it
mergeable at the approved head.

## Settling

The board settles finished tickets and answered asks and never deletes them. A ticket that
has been done, or an ask that has been closed, for `board.settleAfterHours`
leaves the main lists on the next watcher pass. The board also moves a settled
ticket off the thread list in T3 with `t3_thread_organize` and `settle`. When
T3 refuses that call, the ticket stays unsettled and the next watcher pass tries
again; **Settle** on a row shows the error.

A workflow thread settles itself at the end of its work by calling T3's
`t3_thread_organize` tool directly, with `settle` and no `threadId`, as its
turn's last call, and T3 applies it when the turn ends. A failed turn, or a
user message queued for the thread first, leaves it active. The role skills say to
do it that way, and to use `execute` only when the direct tool is not listed.

A thread can also settle itself through `execute` with
`t3.call("t3_thread_organize", { action: "settle" })`, with no `threadId` or
its own. inspan takes the caller from the `X-T3-Thread` header or the
`execute` call's `thread` argument. T3
refuses that mid-turn, so inspan records the settle with the turn's run,
keeps it across a restart, and settles the thread at the first watcher pass
after the turn ends. It drops the settle when the turn fails or is rolled back,
when a newer turn has started, when the thread unsettles itself through
`execute`, or when the turn has not ended in a day. When T3 cannot be read or
names no run for the turn, the call fails and the thread can try again.

It works the other way too. A done ticket whose thread you settle or archive in
T3, or whose thread is gone, settles on the board at the next watcher pass. A
ticket you restored on the board ignores a T3 settle older than the restore.

The **Settled** tab keeps them, with a filter and a
**Restore** button on each one. Restoring a ticket sends `unsettle` and
restarts its settle clock. **Settle** on a row and **Settle all done** do it by
hand. **Settle all done** shows while any ticket is done or any ask is closed
and unsettled, including an ask older than the 8 newest the board lists, and
it settles every one of them. An open ticket that is idle, paused or failed also shows **Close**, which
closes its link and moves it to **Done** so you can settle it without visiting
the thread.

## Stuck launches

A launch that has not joined yet holds a [ticket cap](config.md#the-ticket-cap)
slot and blocks a relaunch of its issue. Its row, its long-press menu and its
inspector offer two ways to clear it. Before T3 has made its thread, the
inspector is the one its node opens in the [queue graph](#the-queue--graph-view).

| Launch | Retry | Drop |
|---|---|---|
| Preparing: no thread yet | - | - |
| Joining: its thread is starting | - | yes |
| Stuck, with an issue | yes | yes |
| Stuck, a dispatch with no issue | - | yes |

**Drop** frees the slot and resolves the launch's never-joined card. **Retry**
launches its issue again with the same parent issue, part and project, and
swaps the stuck launch for the new one when the new one takes its label. Until
then the stuck launch keeps its row, its slot and its card, so a retry that
stops first, a crash or restart included, leaves it to retry again. Drop and
Retry each send the row's `launchId` to
[`POST /api/pending/{label}/drop` or `/retry`](#http-routes). When the service
refuses, for example while T3 has not answered the launch request yet, the
board shows its reason and keeps the row. When the new launch fails, the board
says whether the retry had already dropped the stuck launch. The never-joined
report card names the controls its launch has.

## Pausing

**Pause** on a ticket row or a worker marks its link as parked on purpose, and
**Resume** undoes it. A thread can do the same with `wf.pause()`, and a parent
with `wf.pause({ child })`. While a link is paused, the watcher sends it no
nudges, does not escalate it, and reports neither a long silence nor an
unanswered question. It still closes the link when the thread is archived or
gone. The row shows a `paused` pill and sorts under **Paused**, and `/api/state` gives the ticket or
worker `paused: true` and `pausedAt`. Its `status` reads `paused` where it
would read `idle`; a paused thread that runs, waits or fails shows that
status instead. Resuming starts the nudge count again from zero, so a link
that has sat idle past its `down` minutes gets its first nudge on the next
watcher pass. A link stored before pausing existed loads unpaused. A paused
ticket holds no [execution slot](config.md#execution-slots), and a paused
worker no slot of its own, so pausing one lets the flow launch again under
`maxActiveWork`. A paused ticket still counts against `maxTicketsTotal`.

## Snoozing a card

A card can be snoozed until a time, for an ask that only makes sense later,
through [`POST /api/cards/{id}/snooze`](#http-routes) with the card's `token`,
`until`, an ISO 8601 time still ahead, and an optional `readyWhen`, up to 500
characters saying what the card waits for. A time with a fraction of a second
rounds up to the next whole second. The `token` is the one `/api/state` gives
the card, so a request meant for an older card that had the same id does
nothing. The card stays open and carries `snoozedUntil` (an
ISO time) and `readyWhen` until it wakes. Snoozing answers nothing: the
card's gate stays open and its thread stays parked. While a link's open card
is snoozed, the watcher treats that link as it treats a paused one: no
nudges, no escalation, and no report of a long silence or an unanswered
question. A nudge to that link, or an escalation about it, queued earlier
waits in the outbox until the card wakes. A worker's card
holds the worker's link, and any other card its ticket's link.

A card wakes when its time passes: from then on it reads as an ordinary open
card with neither field, and the watcher's next pass clears the snooze from
the store. From that pass the watcher checks the link as usual again, with
the gate and nudge count it had before the snooze. `POST /api/cards/{id}/wake` with the card's `token`
wakes a card early. Answering or dismissing a snoozed card resolves it as usual, and a
revived card comes back awake. The snooze is stored with the card, so it
survives a board reload and a restart.

On the board, a card's `⋯` More menu offers **Snooze 1 hour**, **Snooze 4
hours**, **Snooze until tomorrow** at 09:00 local time, and **Snooze
until…**, which opens a form under the card for a wake time and an optional
**Ready when** note. A snoozed card leaves the Needs you list. It no longer
counts toward the Needs you count, the page title, or browser notifications.
It waits in a collapsed **Snoozed (N)** group under the list. Each row there
shows the card's ticket, its ask, its ready-when note and when it wakes, with
a **Wake now** button. At its wake time the card returns to Needs you on its
own, even before the next board update.

Every Dispatch count reads the same projection of the open cards, at the
same moment. A card counts once, by its id and instance, however many
tickets list it. A card is due when it is awake and no answer or dismissal
of yours is waiting out its undo or on its way. A reply that was refused,
and a question you asked on the card, leave it due. Needs you, the page
title, the view tab, initiative health, the Issues in progress pills and the
pane counts count only due cards. A filter hides due cards from those
counts without changing them for the cards it shows. A snoozed card stops
asking for attention and nothing else. An initiative whose only open cards
are snoozed reads `Snoozed` instead of Needs you, and its attention line
says how many, such as `2 snoozed`. A ticket whose only open cards are
snoozed shows a `Snoozed` pill. A blocker on another ticket still turns the
initiative red. A ticket waiting on its own snoozed card is never listed as
silent or stalled, but other quiet tickets in the same initiative still are,
and a quiet ticket with no card still shows under Needs investigation. At a
card's wake time every pane counts it again at once, also while the board is
offline.

### An ask that starts snoozed

A thread can ask a question that starts snoozed: a `gate` or `blocker` sent
with [`wf.send`](globals.md#wf) and `readyAt`, the time it becomes relevant,
and optionally `readyWhen`, the condition it waits for, such as "telemetry
has at least 5 fetches". The card is stored already snoozed until
`readyAt`, so it never shows in Needs you, the count or a notification
before then. The snooze behaves as one set from the menu: any gate the send
opened stays open, the watcher holds nudges and escalations about the
link, and the card wakes on its own at `readyAt` or early with **Wake now**.
A blocker opens no gate of its own on a ticket's link, so once a ticket's
blocker wakes, the watcher checks that link as usual again.

The board never checks `readyWhen`. The asking thread checks its own
condition and, once it holds, asks again with the fresh numbers. A new gate
from the same thread that reaches the board replaces its open gate card,
snoozed or awake, except a ready pull request's merge card, which stays, so
the new card shows in Needs you at once. A worker's re-ask sent with
`wake: false` is only stored and reaches no card, so it replaces nothing. A re-ask that carries its own `readyAt` starts snoozed
until that time instead. A blocker is a card of its own: a new blocker never
replaces an earlier one, so send an ask the thread will re-ask as a gate.

An ask that goes to a thread parent, such as a ticket under an overseer
thread or a worker whose ticket has [`relay`](config.md#workflow-layer) off,
makes no card, so nothing is snoozed and nothing waits for `readyAt`. The
message follows the link's usual wake policy. The stored message, and the
wake when the send makes one, carry `Ready at:` and `Ready when:` lines after
its body saying when it becomes relevant. A send that only lands in the
parent's digest shows the start of the body there, and `wf.show` returns the
whole message with its Ready lines.

## Remote access

The board is loopback-only by default. To open it from another device over
HTTPS, expose it with Tailscale Serve or put your own HTTPS reverse proxy in
front of `127.0.0.1:47731`, configure [`board.remote`](config.md#remote-board)
in `config.json`, and restart `inspan`. `/mcp`, `/healthz`, `/reload`,
`/update/ready`, `/capabilities`, `/slots` and `/upstream/*` stay
loopback-only.

The `inspan-setup` skill offers remote access as its last slot. It runs
the commands below, restarts the service and checks the result.

Five commands manage remote access from the host:

| Command | Does |
|---|---|
| `inspan board expose --tailscale` | Serves the board over Tailscale Serve and writes `board.remote` |
| `inspan board unexpose` | Removes the board's Tailscale Serve routes and sets `board.remote` to `{"mode": "off"}` |
| `inspan board pair` | Mints a single-use pairing link and QR code for one browser |
| `inspan board sessions` | Lists the paired browsers' active sessions |
| `inspan board revoke <ID>` or `--all` | Ends one session, or every session |

`board.remote` is a [restart-only key](config.md#restart-only-keys), so the
service keeps its old remote settings until it restarts. `expose` and
`unexpose` print the restart command for your platform, such as
`systemctl --user restart inspan` on Linux. `pair`, `sessions` and
`revoke` work on `store.db` in the state directory that `--state-dir` or
`INSPAN_STATE_DIR` sets, and each takes `--json`.

Pick the front end by who opens the board:

- **Tailscale Serve,** when every device that opens it is on your tailnet.
  Tailscale issues the certificate and tells `inspan` who each caller is, so no
  browser needs pairing.
- **Your own reverse proxy,** such as Caddy, nginx or Cloudflare Tunnel, when
  a device is not on your tailnet. You write `board.remote` yourself, with mode
  `"pairing"`, and pair each browser.

`inspan board expose` drives Tailscale only. Without `--tailscale` it stops and
points you at `config.json`.

### Tailscale Serve

Tailscale Serve terminates HTTPS with an automatic certificate on your
tailnet's MagicDNS hostname (`https://box.acme.ts.net:47732/`) and injects the
caller's `Tailscale-User-Login` header. Serve keeps the board on your tailnet;
Inspan never turns on Funnel. Inspan defaults to HTTPS port `47732` so it does
not collide with T3 Code's own `:443` binding.

1. Make sure `tailscale status` shows Tailscale up on the host, and that
   MagicDNS and HTTPS Certificates are enabled in your Tailscale admin
   console. `inspan board expose` checks all three and stops with the fix when
   one is missing.

   Inspan runs `tailscale serve` as your own user. Tailscale on Linux, and
   Tailscale installed inside a WSL distro, takes Serve changes only from root
   or its operator, so make your user the operator once:

   ```sh
   sudo tailscale set --operator=$USER
   ```

   Without it, `expose` fails with Tailscale's access-denied error and prints
   that command as a hint. Inspan finds the `tailscale` CLI on `PATH`, or at
   `INSPAN_TAILSCALE_BIN`. Under WSL with no Linux `tailscale`, it uses Windows'
   `tailscale.exe` through interop, and the operator step does not apply.

   While any Serve handler on the node serves a local path or a Unix socket,
   `tailscaled` refuses every Serve change from anyone but root, operator
   included. `expose` then names that handler and prints the
   `sudo tailscale serve ...` command that adds the board route as root. Run
   it and rerun `expose`, which reuses the board route it finds and writes
   `board.remote` without another Serve change.

2. Expose the board and write `board.remote` in `config.json`:

   ```sh
   inspan board expose --tailscale
   ```

   This runs `tailscale serve --bg --https=47732 http://127.0.0.1:47731` and
   writes `board.remote` with `mode: "tailscale"` and
   `origin: "https://box.acme.ts.net:47732"`. Restart the `inspan` service so the
   new config takes effect.

   Before it writes `board.remote`, `expose` checks the Serve port on this
   machine's Tailscale IPv4 address. The listener there must belong to
   `tailscaled`, and a TLS handshake for the board's origin must succeed. When
   another process holds that address and port, `tailscaled` may serve the
   port on IPv6 only, and HTTPS over IPv4 fails. `expose` then names the
   process when it can, removes the board route it added, and stops. Stop that
   process and rerun `expose` with the same flags. The rerun applies the Serve
   route again, so `tailscaled` binds the IPv4 listener. When the Tailscale
   address is not on this machine, as with Windows' `tailscale.exe` under WSL
   or `tailscaled` in userspace networking, there is nothing to check locally
   and `expose` skips the check.

   Optional flags:

   - `--https-port <PORT>`: serve on a port other than `47732` (refuses to
     overwrite a port already serving a different target).
   - `--port <PORT>`: target a non-default local `inspan` port (defaults to
     `INSPAN_PORT` or `47731`). Pass the same `--port` to `inspan status` and
     `inspan board unexpose`.
   - `--allow-user <LOGIN>`: repeatable explicit Tailscale login allowlist,
     written to `allowUsers`. Without it, only the host's own login, as
     `tailscale status --json` reports it, gets in. A list replaces that default, so
     include your own login to keep your access.
   - `--require-pairing`: also require a per-browser pairing cookie on top of
     `Tailscale-User-Login`. With this enabled, run `inspan board pair` for each
     remote browser.
   - `--json`: machine-readable output.

   This mode needs no pairing. Tailscale Serve authenticates each
   request and adds its `Tailscale-User-Login` header, and `inspan` admits the
   request when that login is allowed. Until you set `requirePairing`,
   `inspan board pair` refuses and says so.

3. Restart the service, then check the result:

   ```sh
   inspan status
   ```

   Its `remote` object, which loopback `GET /healthz` also returns, shows what
   the running service enforces. `enabled` is `true`, and `origin` is the URL to
   open on the other device:

   ```json
   "remote": {
     "mode": "tailscale",
     "enabled": true,
     "origin": "https://box.acme.ts.net:47732",
     "requirePairing": false,
     "allowUsers": ["alice@acme.example"],
     "allowUsersSource": "tailscale",
     "hostLogin": "alice@acme.example",
     "tailscaleError": null,
     "activeSessions": 0
   }
   ```

   `enabled: false` after an `expose` means the service has not restarted
   onto the new config. `allowUsersSource` is `"config"` when `allowUsers`
   comes from `config.json`, as `--allow-user` writes it, and `"tailscale"`
   when it is the host's own login. It is `"unavailable"` when the service
   could not read the host's login, and then `tailscaleError` says why and the
   service refuses every Tailscale caller. In `pairing` mode the object
   carries only `mode`, `enabled`, `origin`, `requirePairing` and
   `activeSessions`.

   - `inspan doctor` verifies that `config.json`, the running service, Tailscale
     status, MagicDNS, HTTPS certificates (`CertDomains`), and
     `tailscale serve status` agree, and flags any drift or accidental Funnel /
     raw-TCP exposure. It also runs the IPv4 listener and TLS check that
     `expose` runs.
   - `inspan serve` never mutates Tailscale state on start or restart; only
     `inspan board expose` and `inspan board unexpose` change `tailscale serve`.

4. To turn remote access back off:

   ```sh
   inspan board unexpose
   ```

   It removes the Serve routes that proxy to the board's local port on the
   port in `board.remote.origin`, or on `--https-port <PORT>`, and leaves
   other Serve handlers alone. When you exposed a non-default local port, pass
   the same `--port <PORT>`. Without it, `unexpose` does not recognize the
   board's Serve route, so it can turn `board.remote` off and leave the route
   in place, or refuse. It refuses, naming the command to run, when that port
   forwards the board over plain HTTP or raw TCP. Then it sets `board.remote`
   to `{"mode": "off"}` and prints the restart command. Restart the service to
   apply it.

### Pairing a browser

Use pairing mode behind Caddy, Cloudflare Tunnel, or nginx, or layer it on top
of Tailscale Serve with `requirePairing: true`:

1. Enable pairing mode with your public HTTPS origin in `config.json` (or run
   `inspan board expose --tailscale --require-pairing`) and restart the service:

   ```json
   {
     "board": {
       "remote": {
         "mode": "pairing",
         "origin": "https://board.example.com"
       }
     }
   }
   ```

   After the restart, `inspan status` shows `remote.enabled: true`, and
   `remote.origin` is the HTTPS origin you configured, such as
   `"https://board.example.com"` behind a proxy.

2. Mint a single-use 5-minute pairing URL and QR code on the host:

   ```sh
   inspan board pair --label "Phone"
   ```

   Pass `--no-qr` to print only the URL, or `--json` for machine-readable output.
   `inspan board pair` refuses while `board.remote` is off, and in `tailscale`
   mode without `requirePairing`.

3. Scan the QR code or open the `https://board.example.com/pair#<token>` link
   in the remote browser. The `/pair` page reads the token from the URL
   fragment, clears the fragment from browser history, and posts it to
   `POST /api/pair` so the raw token never appears in proxy logs or `Referer`
   headers. On success the service sets a 30-day
   `HttpOnly; Secure; SameSite=Strict; Path=/` session cookie and redirects to
   `/`.

4. List or revoke sessions from the host CLI:

   ```sh
   inspan board sessions
   inspan board revoke s1
   inspan board revoke --all
   ```

   Revoking a session cuts off its API calls immediately with 401 and closes any
   open `/api/events` stream. Both pairing tokens and session tokens are stored
   only as SHA-256 hashes in `store.db`.

### Using the board from a phone or laptop

Once remote access is enabled over HTTPS, the board adapts to remote devices
without changing direct loopback behavior:

- **Thread links open on the device you clicked from.** On direct loopback
  (`127.0.0.1`, `localhost`, or `[::1]`), clicking a T3 thread link still calls
  `POST /api/open` to focus the desktop app on the host (unless
  `board.openLinks` is `"tab"`). On any remote host, the browser opens the
  `https://app.t3.codes/threads/...` URL directly on that device and never calls
  `POST /api/open`; server-side, authenticated remote `POST /api/open` requests
  receive 403 while unauthenticated or disallowed requests receive the usual
  401/403 guard refusal.
- **Full Settings open for the Tailscale owner only.** In `"tailscale"` mode, the
  host's own login, or each login in `board.remote.settingsUsers`, sees the
  full [Settings](#settings) dialog over HTTPS. Every other remote board sees
  only the model pickers and [This browser](#this-browser) there, and the
  [settings API](#settings-api) refuses
  its requests with 403, reads included. The board's guard refuses an
  unauthenticated remote request with its usual 401 or 403.
- **Add to Home Screen.** The board serves one embedded
  `/manifest.webmanifest`, which the page links and which starts the app at
  `/`, and icons (`/icon.svg`, `/icon-192.png`, `/icon-512.png`) behind the
  same authentication guards and zero-external-request CSP. On iOS Safari, open the
  HTTPS board URL and tap **Share** -> **Add to Home Screen**. On Android Chrome
  or desktop Chromium, use the browser's **Install app** or **Add to Home
  screen** menu.
- **Phone layout and notifications.** At 1149 px and below the view tabs
  move to their own row under the command bar. At 720 px and below, and on a
  short touch screen held sideways, Dispatch shows Glance and four pane tabs
  with a shorter header, as [What the page shows](#what-the-page-shows) describes, and at 640 px and below Launch and Ask take the full width of the
  screen. Touch screens get larger controls.
  Because the remote board runs over HTTPS, browser notifications (**Notify
  me**) work on browsers that support direct page notifications (`new
  Notification()`, such as desktop browsers). Mobile browsers that require a
  service worker for notifications (such as Chrome on Android) mark
  notifications unavailable instead of failing silently.
- **Sign-in and expired sessions.** Opening `/` in a remote browser without an
  active session, or losing access while the tab is open (for example after
  `inspan board revoke`, 30-day session expiry, or a Tailscale login change that
  causes the `/api/events` live auth recheck to close the stream), stops
  background reconnect retries and displays a sign-in or access-denied screen
  explaining whether to pair again with `inspan board pair` or check Tailscale
  access. When the browser needs to pair, the screen reads "Run on the host, then scan the QR
  code or open the pairing link:" above the command, and its **Open pairing
  page** button goes to `/pair`. Pairing always brings you back to `/`.

### Reverse-proxy examples

Any proxy fronting the board must follow the rules in
[Security model](security.md#network): terminate TLS, refuse `/mcp`,
`/healthz`, `/reload`, `/update/ready`, `/capabilities` and `/slots`, strip client-supplied forwarding and identity headers, always inject
a trusted forwarding header, and reject or overwrite any `Host` that does not
match `board.remote.origin`. Do not configure the proxy to log `POST /api/pair`
request bodies, which carry the raw pairing token during redemption. Never front
the board with a raw TCP forwarder such as `ssh -L`, `socat`, or
`tailscale serve --tcp`.

#### Caddy

Caddy terminates TLS automatically, rejects requests whose `Host` does not match
the site address, preserves `Host`, and injects `X-Forwarded-For`,
`X-Forwarded-Proto`, and `X-Forwarded-Host` (replacing untrusted client values
by default). Strip `Tailscale-User-Login`, `Forwarded`, and `X-Forwarded-Port`,
block `/mcp`, `/healthz`, `/reload`, `/update/ready`, `/capabilities` and `/slots`, and set `flush_interval -1` for SSE:

```caddyfile
board.example.com {
    @blocked path /mcp /mcp/* /healthz /healthz/* /reload /reload/* /update /update/* /capabilities /capabilities/* /slots /slots/*
    respond @blocked 403

    reverse_proxy 127.0.0.1:47731 {
        flush_interval -1
        header_up -Tailscale-User-Login
        header_up -Forwarded
        header_up -X-Forwarded-Port
    }
}
```

#### Cloudflare Tunnel (`cloudflared`)

Place the `/mcp`, `/healthz`, `/reload`, `/update/ready`, `/capabilities` and `/slots` deny rule ahead of the board rule in your
tunnel's `config.yml`:

```yaml
ingress:
  - hostname: board.example.com
    path: ^/(mcp|healthz|reload|update|capabilities|slots)(/.*)?$
    service: http_status:403
  - hostname: board.example.com
    service: http://127.0.0.1:47731
  - service: http_status:404
```

Cloudflare terminates TLS, enforces `hostname`, preserves `Host`, and sets
`X-Forwarded-For` and `X-Forwarded-Proto: https`. To satisfy the proxy rules in
[Security model](security.md#network), also add a Cloudflare Request Header
Transform Rule on `board.example.com` that removes client-supplied
`Tailscale-User-Login`, `Forwarded`, `X-Forwarded-Host`, and `X-Forwarded-Port`
headers before requests reach `cloudflared`.

#### nginx

nginx's default `proxy_pass` rewrites `Host` to the upstream and sends no
forwarding header, so configure both a catch-all `default_server` that drops
unknown `Host` values and explicit `proxy_set_header` directives. At the edge,
set `X-Forwarded-For $remote_addr` so client-supplied headers are overwritten
rather than appended, and pass `Host $http_host` (or an explicit `host:port`
such as `board.example.com:47732` when serving on a non-443 port, since `$host`
drops the port):

```nginx
server {
    listen 443 ssl default_server;
    ssl_certificate     /path/to/fullchain.pem;
    ssl_certificate_key /path/to/privkey.pem;
    return 444;
}

server {
    listen 443 ssl;
    server_name board.example.com;

    ssl_certificate     /path/to/fullchain.pem;
    ssl_certificate_key /path/to/privkey.pem;

    location = /mcp { return 403; }
    location ^~ /mcp/ { return 403; }
    location = /healthz { return 403; }
    location ^~ /healthz/ { return 403; }
    location = /reload { return 403; }
    location ^~ /reload/ { return 403; }
    location = /update { return 403; }
    location ^~ /update/ { return 403; }
    location = /capabilities { return 403; }
    location ^~ /capabilities/ { return 403; }
    location = /slots { return 403; }
    location ^~ /slots/ { return 403; }

    location / {
        proxy_pass http://127.0.0.1:47731;
        proxy_http_version 1.1;
        proxy_set_header Connection "";
        proxy_set_header Host $http_host;
        proxy_set_header X-Forwarded-For $remote_addr;
        proxy_set_header X-Forwarded-Proto https;
        proxy_set_header X-Forwarded-Host "";
        proxy_set_header X-Forwarded-Port "";
        proxy_set_header Forwarded "";
        proxy_set_header Tailscale-User-Login "";
        proxy_buffering off;
        proxy_cache off;
        proxy_read_timeout 1h;
    }
}
```

## Settings API

`/api/settings` reads and saves all of Inspan's `config.json`. Its routes answer
direct loopback requests, and remote requests from the Tailscale owner as
[Settings](#settings) describes. Any other signed-in remote browser gets 403,
reads included. A remote request gets 503 when the owner check cannot read the
host's Tailscale login, under the conditions
[Board settings](security.md#board-settings) gives. A `PUT` needs the
`X-Inspan-CSRF` token either way. The service logs each remote save with the
Tailscale login and the keys it changed.

`GET /api/settings` returns these fields:

| Field | Holds |
|---|---|
| `path` | The config file |
| `revision` | An id for the file's content, which a save sends back |
| `file` | The file as parsed JSON, or `{}` when there is none. The file sets a key when the key is present here, even at its default. `null` when the file is invalid JSON. |
| `values` | The file merged over the defaults, as `inspan config get` prints it. A `null` in a child role inherits the top-level value. `null` when the file is invalid. |
| `defaults` | The built-in defaults in the shape of `values`. A key returns to its default when a save omits it. `decisions.provider` is absent here, because its default follows `typesafe.enabled`; `values` and `running` show the provider it gives. |
| `running` | The config the service runs. It differs from `values` after a hand edit, and while a [restart-only key](config.md#restart-only-keys) waits for a restart. |
| `restart` | Every restart-only key whose saved value differs from the running one. `null` when the file is invalid. |
| `errors` | Why the file is invalid, as `{field, message}`, or an empty list |

A client saves by changing a copy of `file` and sending `PUT /api/settings`
with `{"revision": "<revision>", "file": {...}}`. It starts from `file`
because a save of `values` would write every default into the file, and it
omits a key to return that key to its default.

A save that renames pools adds `"renames": {"<old>": "<new>"}`. Each old name
must be in the saved file's `pools`, and each new name must be in `file.pools`.
An old name must also be gone from `file.pools`, unless another rename takes
it, as when two pools trade names. Otherwise the save is a 422 that writes
nothing. After the file is saved, Inspan points `models.ticket`
and `models.worker` in the user workflow config that name an old pool at its
new name. If that write fails, the save still stands and `warnings` says so.

The route requires whole values and takes no edits by path, so a client adds
an item to a list by sending the whole list. When `file` lacks the list, the
client copies it from `values` first, because a list in the file replaces the
default one. A child role with no `wake` of its own copies the top-level
`wake`.

A save runs the checks of config load, keeps the layout of the values it does
not change and [reloads](config.md#reload) the service. It answers with one of
these:

| Status | Body | Means |
|---|---|---|
| 200 | `{revision, restart, warnings}` | The file is saved and `revision` is the one for the next save. `restart` lists every key that waits for a restart, earlier changes included. It is `null`, with a warning, when the save worked and the reload failed. |
| 400 | `{error}` | The body lacks a revision or a `file` object, or has a key other than `revision`, `file` and `renames`. |
| 409 | `{error}` | The file changed after the client read that revision, so Inspan wrote nothing and the client reads it again. |
| 422 | `{error, errors}` | The result is invalid, so Inspan wrote nothing. Each of `errors` is `{field, message}`, and `field` is a dotted path such as `board.feed` or `pools."gpt-6.1".members.0.weight`. |
| 500 | `{error}` | Inspan could not read or write the file. |

Config validation reports the first error it finds, and the member check
reports one error for each bad pool. The member check asks T3 about the pools
that the save adds or changes. It skips a pool the save leaves alone, including
when the save repairs an error elsewhere in the file. When T3 does not answer,
the save goes on and `warnings` says that Inspan did not check the members. The
route refuses to replace broken JSON, which `inspan config edit` can repair.

`GET /api/settings/pools` returns `{pools}`, which is the list `wf.pools()`
gives for the running config, with each member's live state. It is a separate
route so that a refresh leaves a form's revision alone and the settings still
load while T3 is down.

`/api/settings/typesafe-key` manages the [TypeSafe key](#the-typesafe-key)
with the same access rules and CSRF token as `/api/settings`. The key travels
only in the `PUT` body, never in a save of `file`, and no route sends it back.
Each route answers with the key's status, as these fields:

| Field | Holds |
|---|---|
| `state` | `notSet`, `set`, or `unreadable` when the reference fails to resolve or isn't a single reference |
| `source` | `managed` for inspan's own key file, also when it is still on disk with no reference and `DELETE` can delete it, `file` for any other file, `env` for an environment variable, or `null` |
| `editable` | Whether `PUT` and `DELETE` may change the key: `true` when no reference is set or it names inspan's own file, and `false` when that path is a folder or sits in a linked `secrets` folder |
| `enabled` | `typesafe.enabled` in the running config |
| `problem` | Why the key can't be read, naming the file or variable and never the key, or `null` |

`PUT` takes `{"key": "<the API key>"}`, trims it, and refuses with 422 an
empty key, a key over 4096 bytes, or one with a space, a control character or
any other character an HTTP header can't carry. `PUT` and `DELETE` answer 409
when `typesafe.apiKey` names a key inspan doesn't manage or isn't a single
reference, 422 when the config file isn't valid JSON or repeats a `typesafe`
field, when a change to the reference would leave it failing its checks, or when a `PUT` that replaces the
key finds it failing them, and 500 when a file can't be written or the key's path holds a folder. A
`PUT` that adds the reference puts the old key file back when the config save
fails. A failed test that got an answer it can't use says so in fixed text. `POST /api/settings/typesafe-key/test` sends one synthetic
question and answers `{ok, code, message, model, latencyMs}`, where `code` is
the [TypeSafe error code](config.md#typesafe) of a failed test.

A save of `file` that repeats `typesafe` or one of its keys is a 422 naming
that key, since JSON would keep only the last value.

### Sidepull install

`/api/settings/unridden` [installs Sidepull](config.md#installing-sidepull)
on the machine that runs inspan, with the same access rules and CSRF token as
`/api/settings`. Settings shows it under
[Local model (Sidepull)](#local-model-sidepull). Each route answers with the
install's status:

| Field | Holds |
|---|---|
| `machine`, `platform` | The host name and platform, such as `linux-x64`, that the install runs on |
| `supported`, `refused` | Whether this machine can install Sidepull, and why not |
| `folder` | The folder inspan installs into |
| `version`, `flavor` | The Sidepull version pinned for `server`, and the worker flavor (`cpu`, `cuda12`, `cuda13` or `metal`) an install would pick here |
| `free` | Free disk space in that folder, in bytes, or `null` |
| `memory` | This Mac's physical memory, in bytes, or `null` elsewhere and when inspan can't read it |
| `runtime` | The installed runtime's `{version, flavor}`, or `null` when none is ready to use, as when its worker failed the file check |
| `active` | The active model's id, or `null` |
| `models` | Each model's `id`, `name`, `quant` (the quant the file fields below describe: the installed one, else the one the install record names when this machine runs it, else the one inspan picks here; an install without `quant` takes the same quant, except that it replaces an installed quant this machine no longer runs), `recommended` (the quant inspan picks for the worker's device, or `null` when none runs there), `quants` (each quant as `{id, name, file, shards, size, required, license, source, sha256, memory, refused, runs, downloads, installed}`, with `refused` saying why an install of it would be refused here: the device of the worker an install builds can't run the quant, or it won't fit the memory, and `runs` saying whether the worker's device can run it, judged for the installed quant on the device of the installed worker), `file`, `size`, `required` (the disk space an install needs now), `license`, `source` URL, `sha256`, `hardware` (for this platform), `memory` (the bytes to leave free for it while it runs on a Mac's GPU, or `null` where Sidepull has not measured it), `refused` (why it won't fit this machine's memory, naming the model that does, or `null`), `downloads` (each pinned file an install of it would download now, as `{id, url, size, license}`: the runtime's files when the runtime isn't installed and the model's own file when it isn't, leaving out files already fully downloaded, and none on a machine that can't install; on the `python` server path, building the runtime also downloads CPython and the packages `uv.lock` pins, which this list doesn't name), `installed` and `active` |
| `job` | The latest install: `{id, model, quant, stage, artifact, done, total, error, note}`, with `stage` one of `downloading`, `verifying`, `unpacking`, `installing`, `done`, `failed` or `cancelled`, or `null` |
| `removable` | Whether removing Sidepull may delete anything: a record, a file of a pinned model's size at its name, a runtime or staging folder, or a download, such as the partial downloads a failed install leaves |
| `buildsRuntime` | Whether the next install builds the runtime: none is installed, a part of it is missing, its worker failed the file check, or it was built for another worker flavor, server path or pin set than this machine now needs. `false` when the platform is refused |
| `server` | The effective server path: `linked` (inspan's linked Rust worker server, needing no Python) or `python` (the legacy Python server) |

`POST /api/settings/unridden/install` `{"model": "e4b"}` starts an install in
the background and answers 202 with its `job`. Poll `GET` for progress. An
optional `quant`, such as `{"model": "e4b", "quant": "ud-q4-k-xl"}`,
installs that quant and replaces another quant of the model once it is in
place. Without it, inspan keeps the quant the install record names when the
worker's device runs it, repairing its files if they need it, or else installs
`recommended`, as
[ADR 0086](https://github.com/OttoOps/inspan/blob/main/docs/adr/0086-select-an-unridden-quant-by-the-workers-hardware.md)
describes. It
answers 404 for an unknown model or quant, 409 while another install runs, 422 for a
platform Sidepull doesn't support, a quant the worker's device can't run, a model the Mac's memory can't hold, or a managed folder that is on another disk
or that inspan can't read and write, and 507 when the disk is too full, each
before anything is downloaded. An install whose device can no longer run the
quant by the time its files are in, as when `decisions.unridden.device` changed
during the download, fails and keeps the installed quant and the downloaded
files. `POST /api/settings/unridden/cancel` stops the
running install and waits for it to clean up. With `{"job": "<id>"}` it
cancels only that install, and answers 409 when that install is no longer
running, so a page showing an old install can't stop a newer one. `PUT
/api/settings/unridden/active` `{"model": "26b-a4b"}` makes an installed model
the active one and restarts a running worker on it. It answers 404 for a model
that isn't installed, and 422 when the device the installed worker would run
on can't run the quant the model is installed as. `DELETE /api/settings/unridden/models/{model}`
deletes one model's weights, and `DELETE /api/settings/unridden` deletes
everything inspan installed. Both answer 409 while an install runs, here or in
another inspan process that shares the folder. An install, a switch or a model
removal answers 500 when `install.json` can't be read, and leaves the folder
alone. `DELETE /api/settings/unridden` still clears it.

### Sidepull worker

`/api/settings/unridden/worker` [runs the installed model](config.md#running-sidepull),
with the same access rules and CSRF token as `/api/settings`. Each route
answers with the worker's state:

| Field | Holds |
|---|---|
| `state` | `installed` (not running), `starting`, `ready`, `unavailable` or `stopped` |
| `reason` | Why it is `unavailable`, such as Sidepull not being installed, a start that failed, a device that can't run the installed quant, or the worker exiting, or `null` |
| `model`, `weights` | The model it runs, or would run, and that model's pinned sha256 |
| `device` | Where it runs: `cpu`, the GPU's index and name, `Apple GPU (Metal)` on a Mac, or `null` when it isn't running |
| `pid` | The worker process inspan started, or `null` |
| `limits` | Once ready, the model's `{questions, options, scoreLevels, contextTokens, requestBytes}`, or `null` |

`POST /api/settings/unridden/worker/start` answers 202 and loads the model in
the background. Poll `GET` until `ready` or `unavailable`. `POST
.../worker/unload` stops the worker and frees its memory, and the next board
question starts it again. `POST .../worker/stop` stops it and keeps it
stopped. `PUT .../worker/model` `{"model": "e4b"}` switches the active model
as `PUT /api/settings/unridden/active` does, and answers with the worker's
state, or 404.

`POST /api/settings/unridden/test` asks the running worker a fixed made-up
question set, whatever `decisions.provider` says, and answers `{ok, code,
message, latencyMs, answers, worker}`. `ok` is `false` with an error `code`
such as `unavailable` when the worker isn't ready. It never starts the
worker, and never restarts one left running on a model that is no longer
active. Like any question, a test that finds the worker's backend stopped, or
weights other than the pin, marks the worker unavailable and stops it.

`GET /api/models` supplies the instance, model and effort choices. A client
changes the ticket launch model with `PUT /api/models/ticket`, which writes
`models.ticket` and leaves the legacy `board` ticket keys alone, and the worker
model with `PUT` and `DELETE /api/models/worker`. Its `repoOverrides` and
`workerRepoOverrides` list each project whose ticket or worker choice comes
from its checkout or from its `repos` or `projects` entry in the user config.

Each entry in its `providers` list is an instance T3 has not disabled, as
`{id, driver, name, models, launchProblem}`. `launchProblem` is `null` when the
instance can launch now. Otherwise it is the reason T3 gives, such as `Provider
is not authenticated.`, and the same one a launch that names the instance is
refused with. T3 reports these per instance, so it covers every model the
instance lists. It is an empty string when T3 gives a blank reason.

`GET /api/models` also returns `askLocal`, which is `true` when the board can
answer some Ask questions without a thread
([local Ask answers](config.md#local-ask-answers)).

It returns `launchOverrides` too, the repository and project
choices for ticket and worker launches. Its `targets` list holds one entry for
each T3 project and one for each repository. A repository is the `origin` of a
T3 project, or the key of a saved `repos` entry that sets a launch role. A saved
`projects` entry that sets a launch role for a project T3 no longer lists gets
an entry too. `problems` lists the projects whose slots could not be read and
the checks the user workflow config fails. Each target holds:

| Field | Holds |
|---|---|
| `kind`, `key` | `repo` with the origin path as `key`, which is `owner/name` on GitHub and `host/path` elsewhere, or `project` with the T3 project id |
| `id` | `repo:<key>` or `project:<key>`, unique in the list |
| `label` | The repository key, or the project title. A title another project shares adds the project's origin or `no origin`, and also the id when that still repeats. A project T3 no longer lists reads `<id> (not a T3 project)`. |
| `title`, `repo` | The project title and its origin path, each `null` when absent. For a repository, `repo` is `key`. |
| `projects` | For a repository, the T3 projects with that origin as `{id, title}` |
| `overridden` | Whether the target's entry sets either role. For a repository, a checked-in choice counts too. |
| `editable` | Whether the routes below accept `key` |
| `missing` | Whether the target is a saved project id that T3 no longer lists |
| `ticket`, `worker` | The role as `{effective, saved, personal, inherited, checkedIn, profiles}` |
| `problems` | The workflow config checks that the target's saved entry fails |

`effective` is the choice a launch in the target uses for the role.
`inherited` is the choice it uses once the target's own entry no longer sets
the role. `checkedIn` is the choice the checkout's `.inspan.json` or
`AGENTS.md` sets, or `null`. Each choice is
`{mode, source, provider, instanceId, model, effort, pool, mixed, error, status, reason, reserve, usageLeft, limitedUntil}`,
shaped as the top-level `ticket` and `worker`, so a model T3 does not offer
shows its `error`. The board reports `reserve` and `usageLeft` as percentages.
A pool has `null` for both, and a model with no usage reading has `null` for
`usageLeft`.

`saved` says whether the target's `repos` or `projects`
entry sets the role, and `personal` is the role as the entry has it. `personal`
is `null` when the entry leaves the role out, and also when the value fails the
checks `problems` lists, so the view never serves a value the checks refuse.
`saved` stays true then, so the role can still be cleared. `profiles` lists each work profile that sets the role
as `{name, source, choice}`, where `choice` is what a launch with that profile
uses. A profile that sets the role to `null` launches with the built-in
choice, or for a ticket with the legacy `board` ticket keys when they are set,
and its `choice` shows that. A repository reads its choices from the checkout of its first project by
title, or from the user config alone when no project has that origin.

`PUT /api/models/repos/<role>` with `{"repo", "value", "rev", "session?"}` sets
`models.<role>` in the user config's `repos` entry for `repo`, and
`PUT /api/models/projects/<role>` with `{"project", "value", "rev", "session?"}`
sets it in the `projects` entry for `project`. `DELETE` on the same routes with
`{"repo", "rev", "session?"}` or `{"project", "rev", "session?"}` takes the role
out. `<role>` is `ticket` or `worker`. `value` takes the body of
`PUT /api/models/ticket` and gets the same checks, so the routes refuse a model
T3 does not offer and a pool Inspan's config does not define. A model with no
`effort` saves the default effort T3 lists for that model on that instance, so
the entry never takes the effort of a layer below it. If the instance offers
no efforts, the choice has no effort. When T3 lists efforts
for the model but no default, the route refuses a value with no `effort`. `repo` matches a
saved key the way `/api/settings/workflow/repos/<slot>` does. A `PUT` needs a
`project` that T3 lists, while a `DELETE` takes any saved id, so an entry for a
removed project can still be cleared. A write changes only that role: the
other role, the entry's other keys, the other entries, the user config's own
`models` and the pools in Inspan's config stay as they were. A `DELETE` that
empties the entry removes it, and removing the last one removes `repos` or
`projects`. `rev` and `session` work as on the workflow routes. Before it
compares them, a route reads the file again, so an edit made outside the board
also makes the revision stale, and a stale edit gets the 409 before the route
reads its value. Any other role, a key the
checks refuse, a body with another key, or a value the checks refuse is a 400
that writes nothing. The routes follow the access rules of `/api/settings`,
need the `X-Inspan-CSRF` token, and return the updated `GET /api/models` body.
The service logs a remote write at info level with the login, the key and the
role, never the value.

`/api/settings/workflow` reads and writes the `review`, `passes`,
`credentials` and `delivery` slots, `models.reviewer` (as the slot
`reviewer`) and `review.args` (as the slot `reviewArgs`) of the user workflow config for the
[Workflow](#settings) section, with the same access rules as
`/api/settings`. `GET` returns these fields:

| Field | Holds |
|---|---|
| `configPath` | The user workflow config |
| `configError`, `configProblems` | Why the file cannot be read, and the checks it fails. The roles ignore the file while either is set. |
| `slots` | For each of the four slots: `set` (whether the file sets the key), `value` (the key as the file has it, or `null`), `effective` (the slot as `wf.slot` resolves it from the user layer), `line` (the `inspan slots` line), and for `delivery`, `form`: `steps` when the block uses `steps` or `closeAfter`, else `mode`. `reviewer` holds `models.reviewer` the same way, with `effective` as `wf.slots` reports `models.reviewer`, and `skillDefault`, `review-loop`'s built-in reviewer from the bundled skill, or `null`. `reviewArgs` holds `review.args`: `set`, `value` (the args string or `null`), `effective` (`{args, source}` of the resolved review), `line` (`args: <args or none> [<source>]`, with ` (review off)` before the source when the user config sets `review` to `null`), and `skill`, the review skill the user config names, or `null` when it names none or turns review off |
| `tiers`, `tiersProblems` | `tiers` lists built-in (`senior`, `mid`, `fast`) and custom user tiers, each as `{name, builtin, set, editable, value, default, defaultLine, source, effective, target, line, problems}`. `tiersProblems` lists top-level `tiers` container validation problems |
| `roles` | Per-project and saved-only repository role groups, each as `{projectId, title, repo, key, editable, catalog, roles, unusedBindings, problems}`. Each declared role holds `{role, description, side, needs, tier, seats, minFamilies, set, binding, source, via, target, line, effective, info, problems, warnings}`; each unused or saved-only entry in `unusedBindings` holds `{role, binding, editable, unused, warning, problems}` |
| `skills` | Each installed skill as `{name, where, inline}`, sorted by name |
| `repoOverrides` | Each project whose `AGENTS.md`, `.inspan.json` or repo override in the user config wins for one of the slots or `models.reviewer` (`slot` `reviewer`), as `{projectId, title, repo, slot, source, layer, line}`, or with `error` in place of `line` for a setting the checks refuse. `layer` is `repo` for the repository's own files and `user` for an entry under `repos` in the user config, whose `source` is `user repo override` and which adds `key`, the entry's key, and `value`, the slot as the entry has it. `slot` is `null` for a problem with the whole `.inspan.json`. A project that sets `review` also gets a `reviewArgs` entry whose `line` is `args: <args or none>`, with ` (review off)` when it sets `review` to `null`. |
| `shadowedOverrides` | The `repo`-layer entries, shaped as in `repoOverrides` with `shadowed: true`, that a user repo override hides for the same project and slot |
| `userRepos` | Every entry under `repos` in the user config, project or not, as `{key, value, errors, editable}`. `editable` is `false` for a key that is not exactly `owner/name` or `host/path`, which the routes refuse, so the board shows its rows without Edit or Remove and it is fixed in the file. `errors` lists the workflow config checks the entry fails, each as `{slot, error}`; `slot` is the board slot the problem is about, or `null` for one about the whole entry |
| `repoChoices` | The repositories an override can be added for, sorted by key: each T3 project with an `origin` remote as `{key, title, kind: "project"}`, and each other repository a board ticket's issue names as `{key, title: null, kind: "ticket"}`. `key` is the origin path: `owner/name` on GitHub, `host/path` elsewhere |
| `projectsError` | Why T3 could not list projects, or `null` |
| `modelsRev`, `modelsSession` | The same counters as `GET /api/models`, which every workflow config write moves |

`PUT /api/settings/workflow/<slot>` with `{"value": ...}` sets the slot to
`value`, and `DELETE /api/settings/workflow/<slot>` drops it. A skill name
`PUT` to `review` keeps the saved `review.args` when the name is the one the
file already has, and drops them for another skill. For `reviewArgs`, `value`
is a `{skill, args}` object with both keys: the review skill the arguments
are for, and the arguments as a non-empty string, or `null` to clear them. They are saved as
`review: {"skill", "args"}` when the file names that skill, and `null` writes
`review` back as the bare skill name (or nothing when no args are saved); when
the file names another skill, or leaves `review` unset or `null`, the `PUT` is
a 400 that names what the file holds, for a clear too. It runs the workflow config checks but
not the installed-skill check, since it leaves the saved skill as it is.
`DELETE` on `reviewArgs` is a 400, since a clear has to name its skill too. For `reviewer`,
`value` is a non-empty list of `{mode: "model", provider?, model, effort?}` or
`{mode: "pool", pool}` entries, each checked as `PUT /api/models/worker`
checks its body, except that a model entry may leave out `provider` to run on
any instance that offers the model; one entry saves as a single model or pool, and more save as
a list. An entry the checks refuse names it as `reviewer <n>: `. Both need the
`X-Inspan-CSRF` token and return the updated view. Any other slot name, a body
with another key, or a value the checks refuse is a 400 that writes nothing.

`PUT /api/settings/workflow/repos/<slot>` with `{"repo", "value", "rev"}`
sets the slot in the user config's `repos` entry for `repo`, and
`DELETE /api/settings/workflow/repos/<slot>` with `{"repo", "rev"}` takes it
out. `repo` is the origin path, matched to the saved key of that spelling, or
else to one that differs only in case, so a saved `Acme/Widgets` keeps its
spelling. `<slot>` and `value` are as for
`/api/settings/workflow/<slot>`: `reviewer` writes `models.reviewer` and
`reviewArgs` writes `review.args` in the entry, and the installed-skill check
also counts the skills of the T3 project with that origin. `reviewArgs` needs
the entry's own review skill and is refused when the entry names none or
another one; its `DELETE` drops the arguments and keeps the skill, or drops a
`review` block that names no skill. A `DELETE` that empties the entry removes
it, and removing the last one removes `repos`. A `delivery` write is refused
when it would leave any T3 project with that origin on `tag-deploy` with no
deploy skill, or when T3 cannot list the projects to check. A `reviewer` write
replaces a `models` value that is not an object, and its `DELETE` removes one. `rev` is the `modelsRev` the client read when it began the edit,
and the optional `session` is the `modelsSession` it read with it. When another
write has moved `modelsRev` since, `workflow.json` changed outside the board, or
`session` names an earlier run of the service, the route answers 409 and writes
nothing. Every workflow route, the global slot routes included, also answers 409
and writes nothing when `workflow.json` changes while the route checks the
write. A repository that is not `owner/name` or `host/path`, an unknown slot,
a body with another key, a `PUT` with no `value`, or a value the checks refuse
is a 400 that writes nothing. The whole-file check refuses only problems the
write adds, so one broken entry can be fixed while another stays broken. A
remote write is logged at info level with the login, repository and slot,
never the value.

`PUT /api/settings/workflow/tiers` with `{"tier", "value", "rev", "session?"}`
sets `tiers.<tier>` in `workflow.json` to a single model or pool spec or an
ordered list of them, and `DELETE /api/settings/workflow/tiers` with
`{"tier", "rev", "session?"}` removes it, cleaning up an empty `tiers` object
and returning 400 when a custom tier is still referenced by a repository role
binding. `PUT /api/settings/workflow/repos/roles` with
`{"repo", "role", "value", "rev", "session?"}` sets `repos.<repo>.roles.<role>`
to a model, pool, `{tier}` reference, or ordered list of model or pool specs,
and `DELETE /api/settings/workflow/repos/roles` with
`{"repo", "role", "rev", "session?"}` removes it, cleaning up empty `roles`,
repository entries, and `repos`. All four routes enforce the same optimistic
`rev` and `session` 409 check, preserve malformed containers on leaf edits, and
return the updated workflow view.

## HTTP routes

| Route | Does |
|---|---|
| `GET /` | The web app's `index.html`, with the per-process CSRF token, the served version and the `board.layout` default filled in (unauthenticated remote browser navigations with `Accept: text/html` receive a 401/403 sign-in or access-denied page with no CSRF token). A binary built without `web/dist` answers 503 with a page that says how to build it |
| `GET /v2`, `GET /v2/` | 308 to `/`, keeping the query string, for addresses saved from older versions. Old `/v2/assets/` paths are 404 |
| `GET /assets/{path}` | The web app's hashed scripts, styles and images, embedded at build time and cached as immutable; 404 for a file the build does not have (same board auth guards) |
| `GET /manifest.webmanifest` | Embedded web app manifest for Add to Home Screen, with `start_url` `/` (same board auth guards, zero external requests) |
| `GET /icon.svg`, `/icon-192.png`, `/icon-512.png` | Embedded board icons for browser tabs, notifications, and Add to Home Screen (same board auth guards) |
| `GET /pcm-worklet.js` | The embedded AudioWorklet that [dictation](#dictation) records with: 16 kHz mono Float32 PCM in 8,000-sample chunks, a level reading, and a five-minute cap (same board auth guards) |
| `GET /pair` | Remote browser pairing page (enabled when `board.remote.mode` is `"pairing"`, or `"tailscale"` with `requirePairing: true`); reads the token from `#<token>`, clears the fragment, and posts to `POST /api/pair` |
| `POST /api/pair` `{token, label?}` | Redeem a single-use 5-minute pairing token (`Content-Type: application/json`) over the remote HTTPS origin and set a 30-day `HttpOnly; Secure; SameSite=Strict; Path=/` session cookie |
| `GET /api/state` | `{rev, cards, tree, feed, asks, settled, contexts, newIssues, dismissedIssues, loosePrs, flow, flowTriage, flowMaxTickets, maxTicketsTotal, maxActiveWork, openTickets, capacity, stallThresholdMins, counts, service, routing}`, with `counts.newIssues`, the number of new issues whose `disposition` is `triage`, which can be fewer than `newIssues` lists, and `counts.closedAsks`, the number of closed asks not yet settled, which can exceed the up to 8 unsettled asks `asks` lists. Each new or dismissed issue carries `coveredBy`, `github`, `checkedAtLocal`, `disposition`, `reason`, `why` and `route` ([new issues](#new-issues)). `loosePrs` lists the pull requests of threads inspan did not launch ([PRs in progress](#what-the-page-shows)): each is a `pr` as below, plus `thread`, `threadLink`, `threadTitle`, `issue` (the reported issue's URL), `issueRef` (`owner/repo#N`), `issueTitle`, `source` (`report` from `wf.pr`, `t3` from the thread's T3 links, `closes` from GitHub's closing references, or `standalone` from the read of the board's own open pull requests), `title` (the pull request's title, on a `standalone` row) and `at`. A `standalone` row's `thread`, `issue` and `issueRef` are `null`. `flow` is `true` when the config has a `flow` block. `flowTriage` holds the latest unsettled [Triage DAG](#the-queue--graph-view) run (`{id, status, summary, changes, counts, ...}`) or `null`. `flowMaxTickets` is that block's `maxTickets`, or `null` without one. `openTickets` is the count the [ticket cap](config.md#the-ticket-cap) checks: every open board ticket plus every launch still waiting to join. Such a launch is a `tree` row with `joined: false`, its `launchId`, `hasThread` (whether T3 has made its thread yet) and `launch`: `preparing` before a thread exists, `joining` once one does, and `stuck` once the never-joined report has fired or the launch has outlived its link's `down` minutes. Its `status` is `launching` while preparing or while its joining thread runs, and `stuck` once stuck; the board shows these as Launching and Stuck, never Running, and a stuck launch keeps its Stuck pill while its never-joined report card stays linked from the row. A ticket that joined with a `launchId` keeps it on its row, so a client can tell which launch it came from. `routing` is the [launch routing](#launch-routing) view from the watcher's last pass, the `wf.usageStats()` result for the default 24-hour window, or `null` before the first pass. `rev` is the board revision: it goes up with every change, keeps going up across a restart, and a state whose `rev` is at least a write's `rev` already holds that write; tickets, cards and feed items carry `repo` (`owner/repo`) and `project` (`{id, title}`), and tickets their thread `title`, with `last.dismissed` when the last message is a gate whose card you dismissed. A joined ticket's `last` is the ticket's own last message; its `latest` is the newest of that message and each of its workers' newest message sent to this ticket since the worker joined it, with the same fields plus `role`, `label` and `thread` of the node that sent it, or `null` when none of them has sent one. A worker the ticket adopted keeps the messages it sent its old ticket, and a ticket moved to a new thread keeps those its open workers sent the old thread. A finished worker stays with the old thread, as it does in `workers`. On equal times the ticket's own message wins. A gate in `last` or `latest` carries `answered: true` once its card was closed some way other than a dismissal: answered, settled by the ticket, or cleared by its sender. A `wf.pr` opened report that inspan checks itself and that repeats an earlier one word for word records no second event, so it leaves `latest` as it was. One that inspan hands to the ticket, such as in a repository with no CI, goes as a new event each time, as before. A ticket's or worker's open `pr` carries `readiness` once a [GitHub reconcile](#github-reconcile) has read it open: `isDraft`, `mergeStateStatus` and `reviewDecision` as GitHub gives them, and `checks`. `reviewDecision` is `null` when the repository requires no review. `requestedChanges` is there only while `reviewDecision` is `CHANGES_REQUESTED` ([GitHub reconcile](#github-reconcile)). `checks` reads only the checks that count ([GitHub reconcile](#github-reconcile)): `failing` when one at the head failed, `pending` while one runs, `passing` when every one succeeded or was cancelled, skipped or neutral, and `null` when the head has no checks or has more than 100 and none of the first 100 failed. A pull request that no reconcile has read yet has no `readiness`. Every `pr` also carries `verdict`, the board's one-word reading of its state and readiness, and `ready`, `true` when that word is `ready` or `queued`. `verdict` is `merged`, `closed` or `queued` from the state, `open` before a reconcile has read the pull request, and otherwise one of `ready`, `failing` (approved, but a check failed), `draft`, `changes`, `checksFailing`, `checksPending`, `conflict`, `behind` or `review`, the same order the pill words follow. Tickets and workers carry `humanTitle`, the thread title without its leading label when the rest reads as a title, or else the issue's title, or `null` when neither is known. A rest that is empty, a URL, an issue reference or one word with no spaces, such as a gate slug, does not read as a title. `issueTitle` is the title of the node's `issue`, as the board last read it from the flow, a `wf.issue` report, a launch title, or GitHub. On each pass the board reads GitHub for up to 8 issues of open tickets and workers that have neither title, and an issue GitHub cannot find is not read again until a restart. `step` is `part` as numbers, `{n, of}`, or `null`. A ticket's `progress` is `{step, of, merged}` across its workers: `step` from its last unfinished worker with a part (else the highest), `of` the largest total, and `merged` the number of workers whose pull request merged, or `null` when no worker has a part. Tickets and workers carry `issue`, `parentIssue` and `part` (each `null` when unset; see [`wf`](globals.md#wf)). When an open ticket's or worker's `issue` or `parentIssue` names a renamed repository by its old slug, it also carries `liveIssue` or `liveParentIssue`, the same reference under the new slug. inspan knows of a rename from a GitHub redirect or from an active or paused flow run's members, and a slug GitHub answered as a repository of its own is not renamed. The page groups tickets by these live references, so an old-slug ticket sits with its epic before `/api/flow` answers. Tickets and workers carry `paused`, `pausedAt` while paused, and `status: "paused"` in place of `idle` ([pausing](#pausing)). Times come as local clock strings with an ISO twin for ages: a ticket's `lastUp` and `upAt`, a settled ticket's `settledAt` and `settledIso`, and `service.watcher.lastPass` and `lastPassAt`. `service.update` is `null` while `updateCheck` is `false` or until a release check has answered, then `{current, latest, available, notes, command}`, plus `automatic` once the service has checked whether `autoUpdate` can install a newer release ([Automatic updates](#automatic-updates)). Once the board has started an update, it also carries `progress` ([Updates](#updates)); with no release offer it is `{progress}` alone. `service.autoUpdateOffer` is `{ghProblem}` while the board offers to turn on automatic updates, and absent otherwise ([The one-time offer](#the-one-time-offer)). `service.skills` is the skills check that `/healthz` also reports ([getting started](getting-started.md#install-the-skills-with-inspan)). `maxActiveWork` is the [execution cap](config.md#execution-slots), which equals `maxTicketsTotal` when the config leaves it unset. `capacity` reports both budgets: `slotsUsed` is `openTickets`, `slotsCap` is `maxTicketsTotal`, `slotsFree` is what is left; `activeWorkUsed` is the execution slots in use, `activeWorkCap` is `maxActiveWork`, `activeWorkFree` is what is left, never below zero; `activeRunningWorkers` counts the running workers under open tickets, `waitingPersonOpenTickets` counts open cards that are not flow launch cards, and `waitingPersonLaunchOffers` counts open flow launch cards. Each open ticket and each launch still waiting to join carries `activeSlots`, the execution slots it holds, which sum to `activeWorkUsed` (a launch claimed but not yet on the board is counted in `activeWorkUsed` only). `stallThresholdMins` is 120, the minutes since `lastProgressAt` after which a client treats a ticket as stalled. Tickets and workers on a link also carry `nudges` and `escalated` from the watcher, `busySince`, the start of the thread's busy spell, while the thread is busy (when two busy reads that both name a run see a different one, a new spell starts; the run is the active T3 run, or the latest run when none is active, and a read that first names the run keeps the spell it finds), `gateSince` while a gate is open, `isEpicWatcher: true` on an epic's own ticket that watches its run ([An epic's own ticket](globals.md#an-epics-own-ticket)), and `tracker`, one of `github`, `gitlab` or `jira`, when the `issue` parses. `lastProgressAt` is the node's `upAt`. On a ticket it is the latest of its `upAt`, its workers' `upAt` and the `at` of its open cards. Tickets, workers and launches still waiting to join carry `statusAt`, the ISO time of the last read of the thread from T3 that succeeded, or `null` while the board shows no status read from T3; `status` and `t3Status` come from that read, and its pull requests follow once inspan has listed the thread's closed ones. While the newest read T3 answered failed, they also carry `statusStale: {since, error}`: `since` is when the first failed read since the last successful one came back and `error` is the kind of the newest failure: `unavailable` (T3 could not be reached), `tool` (T3 answered with an error), `malformed` (T3's answer could not be read) or `unsupported` (the harness cannot read threads). A client can tell a cached status from a fresh one this way. A read T3 answers as not found counts as a successful read whose status is `gone`, as the watcher's thread-gone check reads it, never as a stale one. `statusAt` is when T3 answered the read. While a worker's or ticket's [`wf.pr` ready](globals.md#wfpr) waits on its pull request, the node carries `readyWait: {pr, head, since}`, with `pr` as `owner/repo#N`, `head` the commit it waits at, and `since` the ISO time of the first ready at that head, which survives a restart. A wait recorded before inspan stored that time has `since: null` until the worker's next ready. It goes when the merge card opens, a ready at that head is refused, or a newer head replaces it. A report card the watcher raised itself carries `watch: {cause, since}`: `cause` is `busyStall` for a thread busy past its link's `stall` minutes with nothing sent, with `since` the start of that busy spell, and `awaitingAnswer` for a thread waiting on an answer to a question or approval in its own thread, with `since` the thread's last update. Reports that agents send carry no `watch`. `wf.cards()` returns the same `watch` on each card. A snoozed open card carries `snoozedUntil`, the ISO time it wakes, and `readyWhen` when the snooze gave one ([Snoozing a card](#snoozing-a-card)). A ticket with a split plan from [`wf.split`](globals.md#wfsplit) carries `plan: {id, at, prs, launches, rev}` for its latest one, `rev` counting the launch reports stored on it, and a card whose gate was sent with `plan` carries that whole plan as `plan`. Each field is left out when it does not apply, so a client reads a missing one as unknown |
| `GET /api/events` | SSE: a `state` event on every change, carrying the same `rev`, and a `ping` event after 25 s with no other event (closes when a remote pairing session is revoked or expires, or when a Tailscale login is no longer allowed) |
| `GET /api/msg/{handle}` | One stored message in full |
| `GET /api/plans/{id}` | One split plan from `wf.split`, with its launches |
| `POST /api/cards/{id}/answer` `{text, decision?, check?}` | Reply to the card's ticket and resolve it, unless the text is a question, which goes as `discuss` does. With [`decisions.replies`](config.md#board-decisions) on, a reply the provider reads as a comment goes to the ticket, keeps the card open and answers with `asked: true` and `comment: true`. A free-text reply may instead answer `{card, at, token, clarify: {kind, prompt, suggest, discuss, check}}` and change nothing; `decision: true` sends the reply as your answer without the check, and needs that `at`, `token` and `check` ([Ambiguous card replies](#ambiguous-card-replies)); a flow launch card takes `launch` or `skip` instead ([The flow](#the-flow)), and an escalate card runs its buttons ([Escalation cards](#escalation-cards)) |
| `POST /api/cards/{id}/discuss` `{text, check?}` | Ask the card's ticket a question and keep the card open, marked as asked. `check`, from a clarification, needs the card's `at` and `token` from that clarification too, and refuses the question if the card was replaced, moved to another ticket or worker, or changed its buttons since ([Ambiguous card replies](#ambiguous-card-replies)) |
| `POST /api/cards/{id}/exception` `{at, token, request, decision}` | Decide a [one-time exception](#one-time-exceptions) with `deny`, `approve` for a process or `push` for a GitHub push. Requires settings access and, for approval, a paired approval browser. |
| `GET /pair-approvals`, `POST /api/pair-approvals` `{token, label?}` | [Pair for approvals](#pair-for-approvals) from loopback or an authorized Tailscale owner session. |
| `POST /api/cards/{id}/dismiss` | Resolve without messaging. Use **Deny** for a one-time exception. |
| `POST /api/cards/{id}/snooze` `{token, until, readyWhen?}` | Snooze the open card with that `token` until `until`, an ISO 8601 time still ahead, with an optional `readyWhen` of up to 500 characters; a second snooze replaces the first. Answers `{card, snoozedUntil, readyWhen}`; 400 for a missing `token`, a time that is not ahead or a field it does not know, and 404 when no open card has that id and `token` ([Snoozing a card](#snoozing-a-card)) |
| `POST /api/cards/{id}/close-empty-offer` `{at, token, membership}` | Close a Jira map offer and notify the watcher if the card and preview membership still match and a complete read confirms every child has finished or is already covered. Returns `{closed: true}`. A stale card returns 404. A changed map or unresolved work returns 400. |
| `POST /api/cards/{id}/wake` `{token}` | Wake the snoozed card with that `token` now. Answers `{card, woke}`, with `woke: false` when the card was not snoozed |
| `POST /api/launch` `{issues: [...], modelOverrides?}` | `wf.launchTicket` for each (at most 20 nonblank entries); each entry is an issue reference string or `{issue, project?, answer?, modelOverrides?}` with an explicit T3 project id or title, or `answer`, your reply to a question about that line. `modelOverrides` is `{ticket?, worker?}`, the [This launch only](#this-launch-only) choices, and each role is `{mode: "inherit"}` (the same as leaving it out), `{mode: "pool", pool}` or `{mode: "model", provider, model, effort?}`, with `provider` the exact provider instance id. The body's `modelOverrides` applies to every entry, and an entry's own replaces it whole, so `{}` on an entry inherits both roles. A blank `pool`, `provider`, `model` or `effort` in a choice an entry launches with, or an unknown field in an entry or in `modelOverrides`, is 400. Nothing is written to any config. A line launched with an explicit Ticket choice reports `modelSource: "launch"`, plus `pool` for a pool pick, and fails with `ok: false` and an `error` when that choice is unavailable, never falling back. A Jira key in any case, bare or after a host, is an issue reference here and launches under its upper-case key. A string that is not an issue reference is read as [project shorthand](#what-the-page-shows) (`widgets issue 380`), and the rest go to the board's model. Each result echoes the entry as `issue` and adds `resolution`: `ref` for a reference, `shorthand` with the reference it became under `resolved`, `clarify` with `ok: false`, a `question` and `options` (`{project, title, issue}`, each launchable as `{issue, project}`), `model` with `pending: true`, `resolve` and `slot` while the model works, or `unresolved` with `ok: false` and a short `error` when nothing was launched. A `model` line is also pending while T3 has not confirmed the model's thread, which inspan resends. Lines sent again, with the same answers and the same effective `modelOverrides`, while the same lines are still with the model get that model's `resolve` back, and no second model starts. When T3 has not confirmed that model's thread yet, sending them again also resends it. An entry refused at the [ticket cap](config.md#the-ticket-cap) comes back with `ok: false`, `atCap: true` and the error card |
| `GET /api/launch/{id}` | The lines that `POST /api/launch` gave the board's model under `resolve` `id` (404 for no such id): `{id, done, results}`, one result per line in `slot` order. Each result keeps its `resolve` and `slot` once it settles, here and when `POST /api/launch` follows the same model. The id is `l<n>`, or the launch's request id when T3 had not confirmed the model's thread, and that request id keeps answering after T3 confirms it. A line still waiting keeps `pending: true`, and its `resolve` becomes `l<n>` once T3 confirms the thread. If T3 has not confirmed the model's brief, because inspan stopped before sending it or T3 did not answer, inspan sends it again on its next pass under the same request id, which lets T3 recognize a repeat, and the lines stay pending until T3 confirms it. When T3 refuses to launch the model's thread, each line carries an `error`. A launched line has `resolution: "model"` and `launches`, one launch result per issue the model named, each with `resolved`. A line the model could not place is `clarify` or carries an `error` |
| `POST /api/ask` `{question}` | Ask a scratch thread about the board, or for work it launches with `wf.dispatch`, using `board.askPool` or `board.askInstanceId`/`askModel`/`askEffort`; returns the ask view with `instanceId`, `model`, `effort`, `modelSource` (and `pool`, `reason` for pools) |
| `GET /api/usage-stats?window=` | The `wf.usageStats({ window })` view of [launch routing](#launch-routing), computed fresh, which the [routing panel](#the-routing-panel) reads. `window` is optional: `all`, or a count of `m`, `h` or `d` such as `24h` (the default), and may be percent-encoded. Any other query parameter, a repeated `window`, or a bad duration is a 400 |
| `GET /api/models` | Current ticket, worker and ask model resolution (`ticket`, `worker`, `ask`; an unset `models.worker` shows the workflow default, or `worker.mode: "default"` when workers fall back to the provider default), enabled providers/models/efforts from `orchestrator_capabilities` (`providers`, each with a `launchProblem` that says why it can't launch now, or `null`), configured pools (`pools`), active T3 projects with parsed origin remotes (`projects`), `trackers` mappings (`trackers`), and per-project repo overrides of `models.ticket` (`repoOverrides`) and `models.worker` (`workerRepoOverrides`). Each target that is not a pool also carries `reserve` (its instance's [default reserve](config.md#instance-reserves)), `usageLeft`, `usageResetsAt` and `usageResetsAtLocal`, each `null` when unknown, and `status` and `reason`: `reserve` and a reason such as `inside its 10% reserve with 6% left` when the target has no `error`, its reserve is above 0 and its usage left is at or below it, else both `null`. `limitedUntil` and `limitedUntilLocal` say when the instance's recorded limit ends, or `null`. A `ticket`, `worker` or `ask` that is a pool carries `members` instead, or `null` when it has an `error` or T3 did not answer: each member's `instanceId`, `model`, `effort`, `reserve`, usage and limit fields, and the `status` and `reason` [`wf.usageStats`](globals.md#wf) gives, judged against that pool |
| `PUT /api/models/ticket` `{mode, ...}` | Persist `models.ticket` to the user workflow config (`mode: "model"` with `provider`, `model`, `effort?`, or `mode: "pool"` with `pool`) after validating against live capabilities or configured pools; returns the updated `/api/models` view |
| `PUT /api/models/worker` `{mode, ...}` | Persist `models.worker` to the user workflow config, with the same body and checks as `PUT /api/models/ticket`; keeps every other key in the file, and writes nothing when the result fails the workflow config checks; returns the updated `/api/models` view |
| `DELETE /api/models/worker` | Drop `models.worker` from the user workflow config (and an emptied `models` block), so the default applies to worker launches; returns the updated `/api/models` view |
| `PUT /api/models/ask` `{mode, ...}` | Persist the ask box mode to Inspan's `config.json` (`board.askInstanceId`/`askModel`/`askEffort` or `board.askPool`) and apply it live with no restart; returns the updated `/api/models` view |
| `GET /api/settings` | Loopback or the Tailscale owner: the config file, its revision, the saved, default and running values, the keys that need a restart, and any errors. See [Settings API](#settings-api) |
| `GET /api/settings/workflow` | Loopback or the Tailscale owner: the `review`, `passes`, `credentials` and `delivery` slots, `models.reviewer` and `review.args` of the user workflow config, the installed skills, and per-project repo overrides. See [Settings API](#settings-api) |
| `PUT /api/settings/workflow/<slot>` `{value}` | Loopback or the Tailscale owner: set one of those slots in the user workflow config after the workflow config checks and an installed-skill check (`reviewArgs` skips the installed-skill check); keeps every other key; returns the updated view |
| `DELETE /api/settings/workflow/<slot>` | Loopback or the Tailscale owner: drop one of those slots from the user workflow config, so its default applies; returns the updated view. `reviewArgs` refuses it and clears through `PUT` with `args: null` |
| `PUT /api/settings/workflow/tiers` `{tier, value, rev, session?}` | Loopback or the Tailscale owner: set a user tier in `workflow.json` to a model, pool, or ordered fallback list; 409 when `rev` or `session` is stale; returns the updated view |
| `DELETE /api/settings/workflow/tiers` `{tier, rev, session?}` | Loopback or the Tailscale owner: reset a built-in tier override or delete an unreferenced custom tier; 400 if a role binding still references it, 409 when stale; returns the updated view |
| `PUT /api/settings/workflow/repos/roles` `{repo, role, value, rev, session?}` | Loopback or the Tailscale owner: set `repos.<repo>.roles.<role>` to a model, pool, `{tier}`, or ordered fallback list; 409 when stale; returns the updated view |
| `DELETE /api/settings/workflow/repos/roles` `{repo, role, rev, session?}` | Loopback or the Tailscale owner: remove `repos.<repo>.roles.<role>`, cleaning up empty maps; 409 when stale; returns the updated view |
| `PUT /api/settings/workflow/repos/<slot>` `{repo, value, rev, session}` | Loopback or the Tailscale owner: set one of those slots in the user config's `repos` entry for one repository, after the same checks; 409 when `rev` is not the current `modelsRev`; returns the updated view. See [Settings API](#settings-api) |
| `DELETE /api/settings/workflow/repos/<slot>` `{repo, rev, session}` | Loopback or the Tailscale owner: take that slot out of the repository's entry, removing an emptied entry; 409 when `rev` is stale; returns the updated view |
| `PUT /api/settings` `{revision, file}` | Loopback or the Tailscale owner: check and save the whole config, then reload it; returns `{revision, restart, warnings}` (409 for a stale revision, 422 with per-field `errors` for an invalid result) |
| `GET /api/settings/pools` | Loopback or the Tailscale owner: `{pools}`, each pool's live member state as `wf.pools()` reports it |
| `GET /api/settings/typesafe-key` | Loopback or the Tailscale owner: the TypeSafe key's status, never the key. See [Settings API](#settings-api) |
| `PUT /api/settings/typesafe-key` `{key}` | Loopback or the Tailscale owner: write the key to inspan's own key file, and point `typesafe.apiKey` at it when no reference is set; 409 for a key inspan doesn't manage |
| `DELETE /api/settings/typesafe-key` | Loopback or the Tailscale owner: clear `typesafe.apiKey` and delete inspan's own key file; 409 for a key inspan doesn't manage |
| `POST /api/settings/typesafe-key/test` | Loopback or the Tailscale owner: send TypeSafe one synthetic question and return `{ok, code, message, model, latencyMs}` |
| `GET /api/settings/unridden` | Loopback or the Tailscale owner: the Sidepull install's status. See [Sidepull install](#sidepull-install) |
| `POST /api/settings/unridden/install` `{model}` | Loopback or the Tailscale owner: start installing the runtime and that model; 202 with the job, 404, 409, 422 or 507 before anything is downloaded |
| `POST /api/settings/unridden/cancel` `{job?}` | Loopback or the Tailscale owner: cancel the running install, keeping the last working one; 409 when the named `job` is no longer running |
| `PUT /api/settings/unridden/active` `{model}` | Loopback or the Tailscale owner: make an installed model the active one, restarting a running worker on it; 404 when it isn't installed |
| `DELETE /api/settings/unridden/models/{model}` | Loopback or the Tailscale owner: delete one installed model's weights; 409 while an install runs |
| `DELETE /api/settings/unridden` | Loopback or the Tailscale owner: delete everything inspan installed for Sidepull, and nothing else; 409 while an install runs |
| `GET /api/settings/unridden/worker` | Loopback or the Tailscale owner: the Sidepull worker's state. See [Sidepull worker](#sidepull-worker) |
| `POST /api/settings/unridden/worker/start` | Loopback or the Tailscale owner: start the worker in the background; 202 with its state |
| `POST /api/settings/unridden/worker/unload` | Loopback or the Tailscale owner: stop the worker to free its memory; the next board question starts it |
| `POST /api/settings/unridden/worker/stop` | Loopback or the Tailscale owner: stop the worker and keep it stopped |
| `PUT /api/settings/unridden/worker/model` `{model}` | Loopback or the Tailscale owner: make an installed model active and restart a running worker on it; 404 when it isn't installed |
| `POST /api/settings/unridden/test` | Loopback or the Tailscale owner: ask the running worker a fixed made-up question set |
| `GET /api/update/restart` | What a restart would do to the tool calls in flight now: `{calls, drainSecs}`. `calls` is how many are running, and `drainSecs` is how many seconds a restart gives them to finish, or `null` where it interrupts them. `/api/state` carries the same object as `service.restart`, as of its last push |
| `POST /api/update/check` | Loopback or the Tailscale owner with a CSRF header. Returns 202 `{}` and queues a release check when enabled. Concurrent requests can share a check. A changed offer arrives through the board event stream. This never installs an update. |
| `GET /api/settings/components` | Read the host, user, release results, installed and running versions, required worker, Drawbar routes and available actions. |
| `POST /api/settings/components/check` | Refresh each project's release result when checks are enabled. |
| `POST /api/settings/components/inspan` | Start the reviewed release with `{version, windowStart?}`. An optional timestamp with a zone selects a one-hour restart window in the next 24 hours. |
| `POST /api/settings/components/inspan/cancel` | Cancel the selected update with its progress `{id}` before the switch. A different or committed selection returns 409. |
| `POST /api/settings/components/drawbar` | Send `operation` and its argument. Use `preview` with `version`, `apply` or `cancel` with the review `id`, or `automatic` with `enabled`. Applying a review and granting automatic updates require host approval. |
| `POST /api/update` | Loopback or the Tailscale owner: start the same update `inspan update` runs, in a process outside the service. Returns 202 `{progress}` with the `started` record, 409 `{error: "already updating", progress}` while another update holds the update lock or a board update is still starting, 503 when the service was not started by `inspan serve` or was started with `--port 0`, and 500 `{error, progress}` when the update could not be started. See [Updates](#updates) |
| `POST /api/update/offer/dismiss` | Loopback or the Tailscale owner with a CSRF header: stop offering automatic updates on this board, for every browser. Returns 200 `{}`, also when the offer was already answered, and 500 `{error}` when the answer could not be stored, which leaves the offer up. It changes no setting. See [The one-time offer](#the-one-time-offer) |
| `POST /api/pending/{label}/drop` `{launchId}` | Drop a board launch that has not joined yet, keyed by its URL-encoded label, such as `widgets%239`. The drop frees the launch's [ticket cap](config.md#the-ticket-cap) slot, so the issue can launch again. It resolves the launch's never-joined card and gives back the pool pick the launch holds until T3 confirms it. Answers `{ok, label, issue, thread, link, picks, cards, report}`, or 404 when no launch with that label and `launchId` is waiting. `report` is the id of the New issues report the drop put back, such as `n3`, or `null` when it put none back (see [Where each entry belongs](#where-each-entry-belongs)). `launchId` is the launch row's `launchId` from `/api/state`. Each launch gets its own, so a repeated or stale request never drops a launch that replaced it, even one opened in the same second. A launch with no thread yet answers 400 while its launch request to T3 is still in flight. Once that call ends, the drop also stops Inspan from resending the request |
| `POST /api/pending/{label}/retry` `{launchId}` | Launch that launch's issue again through the same path as `POST /api/launch`, with its parent issue, part and project, and swap the stuck launch for the new one when the new one takes its label. Answers `{ok, dropped, launch}`; `dropped` is `null` when the new launch stopped before then, so the retry dropped nothing. Returns 404 when no such launch is waiting and 400 for a launch with no issue, such as a dispatch, which can only be dropped |
| `POST /api/tickets/{thread}/close` `{notify?}` | Close an idle, paused or failed open ticket's link, resolve its open cards, and move it to Done; with `notify: true`, also message the thread (404 if not a board ticket, 400 if running, waiting or already done, 503 if T3 cannot verify the thread) |
| `POST /api/tickets/{thread}/settle`, `/restore` | Settle a done ticket, or bring a settled one back (400 if open, or not settled; settle answers 502 when T3 refuses it) |
| `POST /api/links/{thread}/pause`, `/resume` | [Pause](#pausing) an open ticket or worker link, or resume it; returns `{thread, paused}` (404 for a thread that is neither, 400 for a done one) |
| `POST /api/asks/{id}/settle`, `/restore` | The same for a closed ask; `id` is `q<n>` |
| `GET /api/new-issues` | `{issues, dismissed}`, newest first, each entry with its `disposition`, `reason`, `why` and `route`, with the same redaction as `/api/state`; an issue that has an open or launching board ticket is in neither |
| `GET /api/flow` `?refresh=1` | What `wf.flow({ graph: true })` returns, `{enabled, launch, maxTickets, maxTicketsTotal, active, free, running, queue, blocked, skipped, runs?, capacity, graph}`, each issue with its `wait`, plus `initiatives`, `topBottleneck`, `waitingByCause`, `syncedAt` and `stale`, read-only ([The up-next panel](#the-up-next-panel), [the dependency graph](#the-dependency-graph), [initiatives](#initiatives-bottlenecks-and-waiting-causes)). Graph nodes include `node` for the GitHub node ID and `createdAt` for the date the issue opened when GitHub supplies them. When GitHub fails after a good read, it serves that read with `stale: true`. With no earlier read, or when Inspan has made a flow write since that read, it answers 502 with `error`. A flow write is any GitHub write Inspan sends, even one GitHub refuses, a dismissed or restored edge, a skip, a run change, or a config reload that changes the flow settings or the ticket caps. Concurrent requests share one GitHub read. A read under 20 seconds old, with no flow write, ticket or worker opened or closed since, answers again with fresh ticket and card details; `?refresh=1` skips it and reads GitHub now. 400 on any other query |
| `POST /api/flow/sync-links` | Write every current `source: "body"` `blockedBy` and `parent` edge in the dependency graph to GitHub through `addBlockedBy` and `addSubIssue` idempotently with `replaceParent: false`, refresh the graph, and return `{ok, total, synced, alreadyLinked, failed, results, errors, flow, refreshError?}` with per-link `permission`, `conflict` and `existingParent` fields; 400 on malformed JSON or unknown keys, 502 with `error` when GitHub cannot be read |
| `POST /api/flow/edge` `{action, from, to, kind, replaceParent?}` | Edit one graph edge and refresh the graph: `action` is `add`, `remove`, `confirm`, `dismiss` or `restore`; `kind` is `blockedBy`, `parent`, `fileConflict` or `codeDep` (`add`/`remove` apply to `blockedBy` and `parent` only). `confirm` writes native GitHub links (promoting `fileConflict`/`codeDep` to `blockedBy` and hiding the advisory hint on success); `dismiss`/`restore` update `flow_dismissed_edges` in `store.db`. Returns `{ok, action, from, to, kind, status, error?, permission?, conflict?, existingParent?, flow, refreshError?}` (400 on invalid input or unknown keys) |
| `POST /api/flow/issue` `{issue, track?, priority?}` | Set or clear (`null` / empty string) an issue's `track: <slug>` and/or `priority: <high\|medium\|low>` labels on GitHub (removing conflicting `track:`/`priority:` labels first without touching other labels), refresh the graph, and return `{ok, issue, track?, priority?, labels, errors, flow, refreshError?}` (400 when neither field is provided or on invalid input/unknown keys) |
| `POST /api/flow/opt-in` `{issue, on}` | Add (`on: true`) or remove (`on: false`) the `flow.optIn.label` label on an open issue in a covered repository, refresh the graph, and return `{ok, issue, on, label, status, error?, permission?, labels, errors, flow, refreshError?}`. `status` is `added`, `removed`, `unchanged` (a repeat toggle, which writes nothing), `refused` (closed, external, running or uncovered, with the reason in `error`) or `error` (GitHub's message in `error`). 400 when `flow.optIn.label` is not set, or on invalid input or unknown keys |
| `POST /api/flow/bulk` `{action, issues, track?, priority?}` | Apply one action to several issues, each through the same path as its one-issue route. `action` is `addToFlow` or `removeFromFlow` (as `POST /api/flow/opt-in`), `setTrack` with a required `track` or `setPriority` with a required `priority` (as `POST /api/flow/issue`; `null` or an empty string clears), or `launch` (as `POST /api/launch` does for an issue reference). Each entry in `issues` is a `<owner>/<repo>#<n>` reference, a GitHub issue URL, or `{issue, node}` with that string and the GitHub node ID from the graph. The Graph selection bar and Queue planner send the ID when available. If the reference now names another issue, the action fails for that entry without changing it. The request body limit is the only limit on batch size. Up to four GitHub writes run at a time, and launches run one at a time. `addToFlow` and `removeFromFlow` check every issue against one read of the flow: an issue missing from that read is refused as uncovered, and one whose board ticket opened since is refused as running. One issue failing never stops or undoes the others. After a launch is refused at the [ticket cap](config.md#the-ticket-cap), the next issues are not sent to the launch path while the cap stays full, so the board gets one cap card rather than one per issue. Returns `{ok, action, results, flow, refreshError?}` after one graph refresh. `ok` is true only when every issue succeeded. `results` keeps the request's order, one `{issue, ok, status, error?, permission, launch?}` per issue, where `issue` is the string as sent. `status` is the opt-in status for `addToFlow` and `removeFromFlow`, `updated` for `setTrack` and `setPriority`, `launched` for `launch`, `invalid` for a reference that is not a GitHub issue, and `error` otherwise, with the reason in `error`. 400 for an empty list, the same issue reference listed twice, an unknown action or key, a missing or invalid `track` or `priority`, or `addToFlow` and `removeFromFlow` when `flow.optIn.label` is not set |
| `GET /api/flow/runs` | `{runs}`, the [flow runs](globals.md#flow-runs) with their progress, as `wf.flow.runs()` returns them; 502 with `error` when GitHub fails |
| `POST /api/flow/runs/preview` `{lane?, epic?, slots?, project?, card?, at?, token?}` | What `wf.flow.preview` returns: for a GitHub lane or epic, the issues a run would opt in, start, hold and skip; for a Jira map key (any case) or browse URL in `epic`, the `MapPreview` with `target`, `children`, `membership`, `membershipConfirmed`, `verdict`, `read`, `search`, `slots`, `free`, `start`, `wait`, `skipped`, `problems` and `missing`. Optional `project` (Jira maps only) supplies the chosen T3 project for same-site, same-Jira-project children; optional `card` (with `at` and `token` when present) binds the preview to an open run offer card and resolves its stored project ID exactly. Changes nothing. 404 when the named card is missing or stale; 400 on invalid input or unknown keys, when the flow is off, when the lane or epic is not in the graph, when the named card is for another run or project, or when a Jira map cannot be read |
| `POST /api/flow/runs` `{lane?, epic?, slots?, membership?, project?, card?, at?, token?}` | Start a run, as `wf.flow.start` does, and return `{run, preview, optIn, pick}`; a Jira map in `epic` requires `membership` from its preview and may carry `project` for same-site, same-Jira-project children. Optional `card` (with optional `at` and `token`) binds a dialog start to its open run-offer card and refuses if the card was already answered or declined (404 when gone, 400 when stale or mismatched). 400 when `flow.launch` is `off`, nothing can run, membership is missing or changed, a map was not read in full, or on invalid input |
| `POST /api/flow/runs/{id}/pause`, `/resume`, `/cancel` | Pause, resume or cancel a run, as `wf.flow.pause`, `wf.flow.resume` and `wf.flow.cancel` do, and return `{run, pick?, optOut?}`; 404 for no such run or action, 400 when the run's state does not allow it |
| `POST /api/flow/runs/{id}/retry`, `/drop` `{child}` | Retry or drop a Jira map run's failed or stalled child (or retry a hand-dropped child), as `wf.flow.retry` and `wf.flow.drop` do, taking the child's Jira key or browse URL in `child` and returning `{run, child, pick?}`; 404 for no such run, 400 when the run or child state does not allow it or on invalid input |
| `POST /api/flow/triage` `{}` | Start a read-only scratch thread over open issues and tracked repo files to propose missing `blockedBy`, `parent`, `track`, and `priority` changes; writes nothing to GitHub. Returns the triage view (`{id, status, issueCount, repos, ...}`), 409 if a triage run is already active, or 400 when no open issues exist or unknown keys are sent |
| `POST /api/flow/triage/{id}/apply` `{changeIds?, all?, replaceParent?}` | Apply user-confirmed triage changes (`all: true` for all pending changes, or explicit `changeIds`) through GitHub mutations, update the triage row, refresh the graph, and return `{ok, applied, alreadySet, failed, results, triage, flow, refreshError?}` (404 for unknown `t<n>`, 400 while still running or on unknown keys/ids) |
| `POST /api/flow/triage/{id}/dismiss` `{changeIds?, all?}` | Skip specific triage proposals (`changeIds`) or dismiss/cancel the entire triage run (archiving a running scratch thread) without writing to GitHub; returns `{ok, dismissed, id, triage}` (404 for unknown `t<n>`) |
| `POST /api/new-issues/{id}/launch` | Launch a ticket for the entry, as `POST /api/launch` does for one issue; the result adds `id` (404 for no such entry) |
| `POST /api/new-issues/{id}/dismiss`, `/restore` | Dismiss the entry, or bring a dismissed one back (400 if already dismissed, or not dismissed) |
| `POST /api/settle-done` | Settle every done ticket and closed ask; returns `{tickets, asks}` counts |
| `GET /api/contexts` | `{contexts: [...]}`, sorted by name; each is `{id, name, spec, createdAt, updatedAt}`, and `spec` is `{projects, statuses, kinds, q?}`. Each project is a T3 project id, or, for an item with no project id, its lowercased `owner/repo` or title. A context saved before project ids holds an `owner/repo` or a project title instead, and an item matches it ignoring case |
| `PUT /api/contexts/{id}` `{name, spec}` | Create the context (201) or replace its name and filter (200), answering `{context, rev}`. Leave out `spec` to rename an existing context, or `name` to change only its filter; either form needs the context to exist (404 if it does not). `id` is 1 to 64 letters, digits, `-` or `_`. Names are unique ignoring case (409), at most 60 characters, and never "All". Statuses are `running`, `waiting`, `blocked`, `done`, `paused`, `pr-green`, `pr-review`, `alert`, `ready` and `external`, and kinds are the card kinds. The board keeps at most 100 contexts |
| `DELETE /api/contexts/{id}` | Delete the context (404 if there is none), answering `{deleted, rev}` |
| `GET /api/board/layouts` | The board's saved layouts, kept in `store.db`: `{version, defaultPreset, maxBytes, buckets, presets, discarded}`. `buckets` holds one `{bucket, active, defaultPreset, layout, updatedAt}` per viewport bucket (`phone`, `tablet`, `desktop`, `ultrawide`): `active` is the preset the bucket follows, `defaultPreset` the one it follows while nothing is saved for it (`glance` for `tablet`, `desktop` and `ultrawide`, and `stacked-dispatch` for `phone`, which uses browser-local section tabs including Glance independently of the preset), `layout` the bucket's own saved dockview document, or `null` for the preset's, and `updatedAt` when it was saved, or `null` when nothing is. `presets` lists the built-in presets (Stacked Dispatch, Classic 3-Column, Split Triage, Glance, with `builtin: true` and `layout: null`), then the custom ones by name, each `{id, name, builtin, bucket, layout, updatedAt}`. A stored document that is unreadable, or saved under another schema version, is left out and its id listed in `discarded`. The top-level `defaultPreset`, `stacked-dispatch`, is what a bucket with a saved row falls back to when that row was left out, or when its preset was deleted or is now scoped to another bucket |
| `PUT /api/board/layouts/{id}` | Save a layout, 201 when new and 200 when replaced. For a bucket id, the body is `{version: 1, preset, layout?}` and the answer `{bucket}`; `preset` must exist and be scoped to that bucket or to none (400). For any other id, it is a custom preset, `{version: 1, name, bucket?, layout}`, answering `{preset}`. `id` is 1 to 64 lowercase letters, digits, `-` or `_`. A `layout` is a dockview document of at most 256 KiB (400): a `panels` object and a `grid` whose `root` is a branch, where each branch's `data` is an array of branches and leaves and each leaf's `data` is an object; a larger body is refused with 413. Names are unique ignoring case, the built-in names included (409), and at most 60 characters. The built-in presets cannot be changed (403), and the board keeps at most 50 custom presets |
| `DELETE /api/board/layouts/{id}` | Delete a custom preset, or a bucket's saved layout so the bucket goes back to its `defaultPreset`, answering `{deleted}`; 404 if there is none, 403 for a built-in preset |
| `GET /api/board/themes` | The board's themes, kept in `store.db`: `{version, defaultTheme, maxThemes, builtins, themes, pick, active, rev, discarded}`. `builtins` lists Dispatch, Workspace and the seeded built-ins, each `{id, name, exact, file}`, where `exact` marks the two that keep today's skin colors and `file` is the seeded theme file (`null` for those two). `themes` lists the library, sorted by name, each `{id, name, file, updatedAt, version, proposal?}`, where `version` changes with every write to that theme. `proposal` marks a draft an agent proposed with [`wf.theme.propose`](globals.md#wftheme) that the user has not applied, as `{thread, basedOn, at}`, which hold the proposing thread, the theme it changes and the time it arrived, with `null` for a thread or theme the call did not name. Picking the theme applies the draft and removes the mark, and a save through `PUT /api/board/themes/{id}` or a delete removes it too. `pick` is the stored `{light, dark}` pick, or `null`, and `active` the ids the stylesheet paints for each mode, where `null` means the skin's own colors. `rev` names the current stylesheet, or `null` when nothing is picked. A stored theme or pick that is unreadable is listed in `discarded`, and a picked theme that no longer passes the checks falls back to the skin's colors |
| `PUT /api/board/themes/{id}` | Save a theme file to the library, 201 when new and 200 when replaced, answering `{theme, active, rev}`. The file is checked as the board checks it: `{version: 1, name, appearance, canvas, accent, colors?, variants?, source?}`, colors only, a name of 1 to 48 characters, a `source` of `{kind, label?, pack?}`, where `pack` is `{extension, version, palette}`: the Open VSX extension id (`namespace.name`), its version and the palette's label in it, kept only on a source of kind `openvsx`, opaque `canvas`, `surface`, `header` and `code`, a canvas that reads as its appearance, and hex or `rgb()` colors. Then every mode is resolved and must pass the contrast and signal-band checks. A refusal is 400 with `{error, problems, refusals}`: each problem names its `path`, and each refusal its `mode`, `role` and, for contrast, the `pair`, the `ratio` and the `min` it needed. Ids match `[a-z0-9][a-z0-9-]{0,47}`; a built-in id or `system`, `light`, `dark` or `t3-code` is refused with 403. A body over 32 KiB is refused with 413, and the board keeps at most 50 themes. A new theme whose id the stored pick still names, left by a delete from before deletes of the picked theme were refused, is a 400 until the board's theme is picked again. `If-Match` and `If-None-Match` take `*` or a list of quoted versions, as HTTP defines them: `If-None-Match: *` saves only a new theme, `If-Match` with a theme's `version` saves only over that version, and a failed condition is 412 |
| `DELETE /api/board/themes/{id}` | Delete a library theme, answering `{deleted, active, rev}`; 404 if there is none, 403 for a built-in or reserved id, and 400 while the pick names it for either mode, so a later theme saved under the same id is never painted without a new pick. `If-Match` with a theme's `version` deletes only that version, and a failed `If-Match` or `If-None-Match` is 412. With `?draft` (or `?draft=`, `?draft=1`, `?draft=true`), the delete goes through only while the theme still carries its `proposal` mark, and is 412 once it was applied or saved; any other query is a 400 that deletes nothing |
| `PUT /api/board/theme` | Pick the board's theme: `{version: 1, theme}` for one theme in both modes, `{version: 1, light, dark}` for one per mode, or `{version: 1, light}` or `{version: 1, dark}` to change one mode and keep the other. A `null` id sends that mode back to each skin's colors, so `{version: 1, theme: null}` clears the pick. The service merges a one-mode write with the stored pick in the same transaction, so a write from another browser to the other mode is kept. Each named id must be a built-in or a library theme that passes the checks (400). Answers `{pick, previous, active, rev}`, where `pick` and `previous` are `{light, dark}` with `null` for a mode on its skin's colors, and `previous` is the pick this write replaced. `previousVersions` maps each library theme in `previous` to its `version`, so a later pick can restore it with `versions`; it is left out when `previous` names no library theme. Picking a draft for either mode applies it, which removes its `proposal` mark. An optional `versions` object maps a picked library theme's id to the `version` the page showed; a theme whose version differs, or that no longer exists, fails the pick with 412, and an id the pick does not name is a 400. The stored pick keeps no versions. An optional `order` object, `{page, seq}`, keeps one page's picks in order. `page` is an id the page makes up when it loads, 1 to 64 letters, digits, `-` or `_`, and `seq` counts that page's picks from 1. A pick whose `seq` is not above the last one the service took from the same `page` fails with 409 and `{error, pick, active, rev}`, the pick the board holds. A pick the page stopped waiting for therefore cannot replace a newer one that landed first. Each page is ordered on its own, the service keeps a page's order for 24 hours after its last pick, and a pick without `order` is never refused for its order. The board page sends `order` with every pick |
| `POST /api/board/theme/describe` | Ask an agent for a theme change: `{request, basedOn, theme}`, where `request` is the user's words, `basedOn` the id of the theme it starts from, a built-in or a library theme, or `null`, and `theme` that theme's file. The service launches the request as an [Ask box](#settings) question, `Theme: <request>`, with the Ask model setting and a brief that tells the agent to read the theme rules with `wf.theme.read()`, change the file and propose it with `wf.theme.propose`. Answers the question as Ask's list holds it, with its `id`, `thread`, `link` and `at`, plus `since`, the time just before the launch: a draft that arrives after that second counts as the answer. When T3 does not confirm the launch, the answer is `{pending: true, request, question, note, since}` instead, and inspan resends the same launch until T3 answers, as it does for the Ask box. The question that launch adds to Ask's list carries the same `request`, which is how the box finds the agent's answer. A `basedOn` that names no theme is 404, and a file that fails the theme file's shape checks is 400 with `{error, problems, refusals}` |
| `POST /api/board/theme/sessions` | Start a theme session, which keeps one agent on a theme change for several turns: the same `{request, basedOn, theme}` as `POST /api/board/theme/describe`, with the same 404 and 400 answers. Launches the first turn's thread, with a brief that says more changes may follow, and answers 201 with the session: `{id, basedOn, thread, link, at, updatedAt, status, turns, revisions}`. `turns` lists each turn as `{n, text, at, status, reply, repliedAt}`, and `status` is the last turn's: `pending` until T3 confirms the launch, then `running` or `waiting`, and once the turn ends `answered`, `noAnswer`, `failed`, `timedOut` or `gone`. A turn whose launch or follow-up T3 never confirms ends `failed` or `timedOut` after `board.askTimeoutMinutes`. A reply goes through the service's redaction before it is stored. `revisions` lists each draft the session's thread proposed as `{n, turn, theme, name, at, file}`, where `theme` is the draft's library id. When T3 does not confirm the launch, `thread` is `null` and inspan retries the launch in the same T3 session. If the T3 session changes or an older version saved the request without its session, inspan only looks for the original thread. 409 when the board already holds 8 sessions and each has a turn running |
| `GET /api/board/theme/sessions/{id}` | One session, as its start answers, with each revision's `file`. `themeSessions` in `/api/state` lists every session the same way, newest first, without the files. 404 for an unknown id |
| `POST /api/board/theme/sessions/{id}/turns` | Send a follow-up turn to the session's thread: `{request, revision?}`, where `revision` names an earlier revision to start from, whose file goes with the message. Without it, the agent starts from its latest draft. The message goes in T3's `queue` mode, so it never steers a run still going, and it names the session's `basedOn` only while that theme still exists. Answers the session with the new turn `running`. 409 while the session's thread has not started, while its last turn is still running, once it has 20 turns, or when its thread is gone; 400 for an empty request or a revision the session does not keep |
| `DELETE /api/board/theme/sessions/{id}` | End a session, answering `{deleted}`. The service archives its thread and leaves its drafts in the library. When T3 refuses the archive, the answer is 400 and the session stays. If T3 has yet to confirm the launch, inspan stops resending it and checks its status in the background so it can archive any thread T3 started. 404 for an unknown id |
| `GET /api/board/theme.css` | The picked theme as a stylesheet that sets every `--theme-*` color for `data-theme="dark"` and `data-theme="light"`, or an empty one with no pick. The page links it as `/api/board/theme.css?rev=<rev>`; a request whose `rev` matches is cached as immutable, and any other is `no-store` |
| `GET /api/board/themes/openvsx/search?q=<text>&offset=<n>` | Search [Open VSX](https://open-vsx.org) for color themes through the service, which the page cannot reach itself. Answers `{query, offset, nextOffset, results, fallback}`; each result is `{namespace, name, version, displayName, description, license, downloads, themes, icon}`, where `themes` counts the extension's color themes and `icon` is a `data:` PNG, JPEG or WebP image of at most 128 KiB, or `null`. A result is listed only when its license is on the allowlist and the extension's manifest names the same license and contributes 1 to 40 color themes. An empty `q` lists the most downloaded themes. When Open VSX finds nothing for a first page of a `q` over 3 characters, as it does for a misspelled prefix such as `catpu`, the service searches again with shorter prefixes of `q`, down to 3 characters, and keeps only the hits whose display name, name, namespace or description is within a few typos of `q`. It stops at the first prefix that leaves a listable result, skipping a prefix whose search or lookups fail, and answers those results as one page with `fallback: true` and `nextOffset: null`. When no prefix leaves one, it answers with the empty page and `fallback: false`. When every lookup behind a page failed, the search answers with that failure, not an empty list. Unlike other reads, the search needs `X-Inspan-CSRF`, because it starts outbound requests; without it the answer is 403. `q` is at most 100 characters and `offset` at most 1,000 (400 otherwise). See [Security, Open VSX](security.md#open-vsx) for what the service fetches and the limits that refuse a reply with 422, 502 or 504 |
| `POST /api/board/themes/openvsx/install` | Fetch one Open VSX extension, `{namespace, name, version}` and nothing else, and read its color themes. Answers `{namespace, name, version, displayName, license, icon, themes}`, where each theme is `{label, uiTheme, theme}` and `theme` is VS Code theme JSON, `{name?, type?, colors}`, with `include` chains resolved and only the hex colors the page's importer reads. Every theme must have an opaque `editor.background` or `editorPane.background`. Nothing is saved: the page maps each theme and saves it with `PUT /api/board/themes/{id}`. An invalid name or version is 400, an extension Open VSX does not have is 404, and a refusal (license, checksum, size, archive or theme limits, or a redirect off the two Open VSX hosts) is 422 with `{error}` |
| `GET /api/voice/status` | T3 Code's speech status: `{available: true, state, modelId, model, supportsStreaming, supportsBufferedStreaming, supportsTranslation, supportsLanguageDetection, languages}`, where `state` is `ready`, `missing-model` or `transcribing` and a field T3 Code leaves out is left out, or `{available: false, reason}` when Inspan has no voice session, T3 Code is unreachable or has no voice API, or speech is unsupported on the host. Always 200 |
| `POST /api/voice/stream-ticket` | `{ticket, expiresAt}`: a single-use stream ticket that expires after 30 seconds and opens a stream only for the same loopback client or remote session that minted it. At most 32 wait at once (429) |
| `GET /api/voice/stream?ticket=` | WebSocket bridge to T3 Code's `/ws/voice`. The ticket is consumed on use; a missing, expired, reused or other session's ticket is a 403 before the upgrade. The client sends JSON `{"type":"start","options":...}`, binary 16 kHz mono Float32 PCM chunks of at most 64,000 bytes, and JSON `{"type":"finish"}`; T3 Code answers JSON `ready`, `update` `{revision, text: {committed, tentative}}`, `finished` `{text}` and `error` `{message}`. When T3 Code cannot open the stream, or the stream drops, Inspan shuts down, or a remote session ends, the board sends an `error` frame and closes |
| `POST /api/voice/transcribe` | One-shot transcription: the body is a 4-byte little-endian options length, the UTF-8 JSON options, then raw 16 kHz mono Float32 PCM, up to 20 MiB. Returns T3 Code's answer and status, such as `{text}`, or its error, such as `reason: "speech_busy"` while another transcription runs |
| `POST /api/voice/post-process` `{options, transcript, draft: {text, selection}}` | T3 Code's transcript cleanup pass; returns `{text}` |
| `POST /api/open` `{link}` | Loopback-only: open a T3 thread link in the running T3 Code desktop app. On Windows and WSL it finds the app with `tasklist.exe` and opens the link through `rundll32.exe`. On Linux it needs the app's own `t3code` process (not a helper or a headless server) and a handler for `x-scheme-handler/t3code` (`xdg-mime query default`), and opens the link with that handler's desktop entry only: `gio launch` on the entry file found by desktop ID as XDG does (data directories in order, subdirectories as `-`), or `gtk-launch <id>` when `gio` or the entry file is missing. An entry marked `Hidden=true` counts as no handler. On macOS it needs a running `T3 Code` process and opens the link with `open`, which fails when no app handles the `t3code` scheme. On Linux and macOS a check or launch that fails, or that takes longer than 2.5 seconds, counts as not opened; `opened: true` means the launcher accepted the link, not that the app handled it. Returns `{opened}`, and the page opens a new tab when it is `false` (400 for a link that is not a T3 thread; 403 for authenticated remote requests, or the usual 401/403 guard refusal otherwise) |

Direct loopback requests require `Host` to be `127.0.0.1:<port>`,
`localhost:<port>`, or `[::1]:<port>` with no proxy headers and refuse any other
`Origin`. When `board.remote` is enabled, remote requests must match the
configured `https://` `origin` and pass remote authentication (except `GET /pair`
and `POST /api/pair` in pairing mode, which sit before session auth). Every
mutating board route (except the two pairing endpoints, which require
`Content-Type: application/json`) also requires the `X-Inspan-CSRF` header, which
the page reads from its embedded token. See [Security model](security.md#network).
