# Stable card layout, December 2026

Survey for [#805](https://github.com/OttoOps/inspan/issues/805). Needs you
cards differ in height, and a refresh can move a card while the owner is
aiming at a button on it. On this board a click sends an answer to a worker,
so a card that moves under the pointer can send the answer to the wrong
ticket. This note surveys how other products keep a live list of actionable
items still, checks the board's existing hold against what they do, and
recommends what PR 2 (equal-height cards) and PR 3 (cards that hold still)
build.

## Summary

- **The board already holds Needs you, with gaps.** Since #545,
  [`liveEdge.ts`](../../web/src/panes/liveEdge.ts) marks the list held while
  the pointer is over it, focus is in it, or it is scrolled. While held, new
  cards wait behind an "N new" button, cards keep their order, and a resolved
  card leaves a stand-in line. Nine gaps still move a card while the owner is
  using the pane, from a stand-in that is shorter than a card and lasts 4
  seconds, to controls that appear above the list, to a hold that ends the
  instant the pointer leaves and never starts on touch.
- **Holding updates behind a control is the common pattern for feeds.**
  Instagram, X, Mastodon and Slack's Unreads view hold new items until the
  reader asks for them. Instagram's reason: a feed that refreshes on its own
  "bumps you to the top".
- **Freezing order while the user looks is rare in public docs.** Android's
  notification shade does part of it in code: SystemUI suppresses reranking
  of the notifications already shown while the shade is open. Jira boards
  refreshed on their own only when the window was unfocused. Airtable lets a
  view stop re-sorting until the user re-applies the sort. No vendor documents
  a placeholder slot for an item that leaves.
- **A controlled study names this exact failure.** Schmid et al. (UIST 2020)
  call it an interaction interference, with the example of a list that
  updates "immediately before the click, causing the wrong item to be
  selected". People could not stop a click once a change came too late, and
  the authors suggest delaying an update "until the cursor leaves the area or
  stops moving". web.dev's Cumulative Layout Shift (CLS) pages name the same
  harm, "click the wrong link or button". No study measures a misclick rate
  for a refreshing grid like this one.
- **Equal height should come from the card, not the grid.** Reserving the
  top line and the clamped title and ask slots gives every ordinary card the
  same height. Grid row matching (`align-items: stretch`,
  `grid-auto-rows: 1fr`, subgrid) either stretches cards to the tallest one
  or leaves gaps between rows, and the issue rules out the stretch.

**Recommendation.** Hold the pane while the owner is using it, by a wider
definition than today, and release it only after one second of idle. While
held, arrivals wait behind an "N new" control in reserved space, a card that
leaves or changes keeps a full-size stand-in until release, and reranks wait.
On release, apply every held change at once with a short FLIP move, no
motion under `prefers-reduced-motion`, and ignore clicks on a moved card for
400 ms. Give cards a fixed shape by reserving the top line and two lines each
for the title and the ask, and keep `align-items: start`. The
[recommendation](#recommendation) gives the full spec.

## Method

I read the board's code at `1b2eebd1` on `main`: the order in
[`needs.ts`](../../web/src/panes/needs.ts), the pane and its hold in
[`NeedsYou.tsx`](../../web/src/panes/NeedsYou.tsx) and
[`liveEdge.ts`](../../web/src/panes/liveEdge.ts), the card styles in
[`needs.css`](../../web/src/panes/needs.css), and the hold's tests in
`NeedsYou.hold.test.tsx` and [`live-hold.spec.ts`](../../web/e2e/live-hold.spec.ts).
For other products I used vendor help centres, vendor announcements,
changelogs, public issue trackers, open source code, design-system pages and
W3C and WICG specifications. Every quote below is from the page at its link.
A claim with only a secondary source says so.

**Limits.**

- Apple's Human Interface Guidelines (HIG), Material 3 and Fluent 2 render
  with JavaScript. Their quotes come from the rendered pages or the JSON
  behind them.
- No primary source says how Gmail, Trello, GitHub Projects, the GitHub
  notifications inbox or Linear behave when an item arrives or moves while
  the user is pointing into the list. The survey reports that as a gap
  rather than guessing from use.
- Android's hold is in the Android Open Source Project (AOSP) source, not in
  a public contract, and phone makers' builds can differ.
- iOS and macOS publish nothing on what a notification stack does when an
  item arrives while you touch another.

## What the board does today

**Order.** `sortCards` in [`needs.ts`](../../web/src/panes/needs.ts) (line
359) orders cards by kind (blockers, errors and escalations, then gates, then
reports), then transitive impact, then direct impact, then age. Impact comes
from the flow graph, which the store polls every minute while the board is
live and visible, and cards arrive and leave on the board's event stream. So
a rank can change on any card event or flow poll, with no input from the
owner.

**The hold.** `useLiveEdge` in [`liveEdge.ts`](../../web/src/panes/liveEdge.ts)
reports the list as live when it is scrolled to the top, no pointer is over
the `<ul>`, and focus is not inside it (line 71). While the list is not live,
the pane in [`NeedsYou.tsx`](../../web/src/panes/NeedsYou.tsx) (from line
607) keeps the previous order:

| Change while held | What happens now |
|---|---|
| A card arrives | It waits behind an "N new" button, with the blocker count (`1 new - 1 blocker`). The button scrolls to the top, shows the held cards and focuses the first. |
| A card leaves | A dashed stand-in ("c1 resolved", or "hidden by the filter") takes its slot for `GONE_MS`, 4 seconds, then goes. |
| A card changes rank | It keeps its slot. |
| A card's content changes | A card with the same id and a new instance swaps in at the old slot. |
| The pointer leaves, focus leaves, or the list scrolls back to the top | The list goes live at once: held cards are inserted by rank, stand-ins go, and every card takes its sorted slot. |

**Gaps against the issue.** Each of these moves a card while the owner is
using the pane:

1. **The stand-in is too short.** `.nc-gone` has a `min-height` of 64px
   ([`needs.css`](../../web/src/panes/needs.css) line 33). A card is taller,
   so in the narrow single column every card below a resolved card moves up
   at once, and in the wide grid a row loses height when its tallest card
   resolves.
2. **The stand-in lasts 4 seconds, not the hold.** After `GONE_MS` the
   stand-in goes while the pointer is still on the list, and the cards after
   it reflow.
3. **The "N new" button and notices push the list down.** Both render above
   the `<ul>` in the pane's `live` block. The first held arrival adds the
   button, and a refused reply adds a notice, so every card moves down by
   that height while the owner is aiming at one.
4. **Release is instant.** The list goes live on the same render as
   `pointerleave` or `blur`. A pointer that overshoots the pane, or crosses a
   gap on its way to a card, releases the hold, and a refresh in that moment
   moves the card it was heading for. A pointer that has just entered
   re-holds a layout that changed a moment earlier.
5. **The pane's own popups release it.** The row context menu is portalled
   outside the `<ul>` and takes focus, and the Full message dialog is a modal
   that takes focus and the pointer. Opening either drops the hold, so cards
   can reorder behind the menu or dialog, and the owner returns to a moved
   card.
6. **A focused card that resolves releases the hold.** When the focused card
   leaves the list, `focusLeft` (line 603) re-sorts the whole list, and an
   effect (line 715) focuses the card now at the old index. That covers the
   owner's own answer: the cards they were about to work through move. The
   key that `trackFocus` (line 709) records is not cleared on blur, so the
   same release fires when a card that had focus earlier resolves while the
   pointer holds the list. The index it records is the card's place in the
   sorted list, which can differ from its held slot.
7. **Touch has no pointer hold.** A touch pointer has no hover, so
   `pointerleave` fires after each tap ends
   ([Pointer Events](https://www.w3.org/TR/pointerevents3/#the-pointerleave-event)),
   and between taps only focus can hold the list. Safari does not focus a
   button on tap
   ([MDN](https://developer.mozilla.org/en-US/docs/Web/HTML/Element/button#clicking_and_focus)),
   so on an iPhone the list is live while the owner reads and aims.
8. **A changed card keeps its slot but not its height.** A new instance of a
   card swaps in at the old slot, and if its answers wrap onto more lines,
   or fewer, the cards after it move. No text reservation prevents this,
   because answer buttons are not clamped.
9. **The bottleneck line follows the live graph.** `bottleneckOf` (line 669)
   reads the live cards and flow, not the held order, so a flow poll can move
   the "Top bottleneck" line to another card. The card that loses it gets
   shorter and the one that gains it gets taller, and their rows change
   height.

**Card shape.** A card is a flex column
([`needs.css`](../../web/src/panes/needs.css) line 15): the top line (number,
repository, kind), the action row (answers, age, `⋯`), the title clamped to
two lines, the ask clamped to two lines, the Full message button, and on one
card the top bottleneck line. The list is
`repeat(auto-fill, minmax(min(340px, 100%), 1fr))` with `align-items: start`,
which #778 set so a short card keeps its own height. The title and ask take
one or two lines, and a card with no ask has no ask line, so cards in a row
end at different heights. The top line also has two heights: a card whose
label parses shows the 26px ticket number, and one whose label does not
shows 13px text on a 16px line in its place (`.nc-num` and `.nc-nokey`, line 49 on). The
action row sits second, so it lines up across a row only when the top lines
match and no card's answers wrap. ADR 0037 put it there on purpose, so that
"each number and its reply read together, in one band across the row"
([ADR 0037](../adr/0037-quiet-needs-you-tiles-on-v2.md)).

## Live feeds that hold new items

**Instagram.** In 2018 Instagram tested a "New Posts" button because "it can
feel unexpected when your feed refreshes and automatically bumps you to the
top". With the button, "Tap the button and you'll be taken to new posts at
the top of feed - don't tap, and you'll stay where you are."
([Instagram](https://about.instagram.com/blog/announcements/new-posts-button-to-improve-instagram-feed))

**X (Twitter).** In November 2021 the web timeline stopped inserting new
posts on its own after users reported posts vanishing mid-read. The support
account's post: "Now you can choose when you want new Tweets to load into
your timeline -- click the Tweet counter bar at the top." Secondary source:
the post as quoted by
[Engadget](https://www.engadget.com/twitter-disappearing-tweets-fix-web-225715336.html).

**Mastodon.** "Slow mode" will "Hide timeline updates behind a click instead
of automatically scrolling the feed", with a button that reads "# new items"
([setting text](https://github.com/mastodon/mastodon/blob/main/config/locales/simple_form.en.yml),
key `setting_use_pending_items`; [button text](https://github.com/mastodon/mastodon/blob/main/app/javascript/mastodon/locales/en.json),
key `load_pending`). It came from
[issue #7913](https://github.com/mastodon/mastodon/issues/7913), where a user
wrote that live updates make "it very hard to explore timelines, especially
when being disabled in some way" and "the movement alone makes my head
dizzy", and landed in [PR #9984](https://github.com/mastodon/mastodon/pull/9984).

**Slack.** The Unreads view does not insert new messages while you read it:
"the syncing arrows icon will appear in the header", and clicking it loads
them ([Slack](https://slack.com/help/articles/226410907-View-all-your-unread-messages)).
I found no Slack page on the channel's new-messages banner or on scroll
position when a message arrives.

**Facebook, a counterexample.** Facebook's 2016 engineering post ranks new
stories on the device and inserts them: "we can rank the story on the client
and insert it in the appropriate spot in your News Feed in real time"
([Engineering at Meta](https://engineering.fb.com/2016/10/20/networking-traffic/client-side-ranking-to-more-efficiently-show-people-stories-in-feed/)).
The post does not say whether a story can land above the one being read.

**GitHub notifications and Linear inbox.** GitHub's docs say **Done** removes
a notification from the inbox
([GitHub Docs](https://docs.github.com/en/subscriptions-and-notifications/how-tos/viewing-and-triaging-notifications/managing-notifications-from-your-inbox))
and do not say whether the list updates live. Linear sends notifications "in
real-time" ([Linear](https://linear.app/docs/notifications)), and its
[inbox docs](https://linear.app/docs/inbox) do not say how the list changes
when one arrives. Neither documents an "N new" control.

**What this says for the board.** Where a vendor explains the choice, the
reason is the reader's place in the list, and the control is a counter the
reader clicks. The board's "N new" button is that pattern. None of these
sources says where the counter goes, so placing it without moving the cards
is left to the board.

## Boards and inboxes where items reorder or leave

**Jira boards.** In 2012 Atlassian shipped "the first step in automatic
updating of the new boards" in GreenHopper, now Jira Software
([JRACLOUD-85662](https://jira.atlassian.com/browse/JRACLOUD-85662), comment
of 9 October 2012). As that page describes it, which I paraphrase rather
than quote, a board whose window lacked focus refreshed when the user came
back, and a board with focus showed a message with a link to refresh. A later
report shows the "This board has been updated" prompt
([JSWCLOUD-18755](https://jira.atlassian.com/browse/JSWCLOUD-18755)). I could
not confirm what Jira Cloud does today.

**Gmail and Outlook.** Both move the reader to the next message after an
archive or delete. Gmail's auto-advance "automatically opens the next
conversation after you archive/delete/mute the one you're on"
([Gmail blog, 2010](https://gmail.googleblog.com/2010/10/new-in-labs-auto-advance-to-next.html)),
and Outlook's setting lets you "return to your message list or move directly
to the message above or below this one"
([Microsoft Support](https://support.microsoft.com/en-US/Outlook/email-auto-advance-setting)).
Neither documents what the list does when a message leaves it or arrives
while the pointer is in it.

**Trello and GitHub Projects.** Both push other people's changes to the open
page. Trello's client will "re-render the model's HTML block to reflect
them" ([Trello tech stack](https://www.atlassian.com/blog/trello/the-trello-tech-stack)),
and GitHub Projects added presence because "you can see who on your team is
making updates to the same projects you are"
([GitHub changelog](https://github.blog/changelog/2021-12-02-the-new-github-issues-12-02-update/)).
Neither documents holding a change while the user is pointing at the board.

**Linear.** One changelog entry treats a jumping list as a bug: "Fixed a bug
where issues would jump in and out of the list if moved from triage to
another team" ([Linear changelog](https://linear.app/changelog/page/10),
12 October 2023).

**Sticky sort in tables.** Airtable views re-sort by default, so "records will
automatically sort themselves if a change occurs to a record that would cause
it to be ordered differently". With **Automatically sort records** off,
"records will only sort themselves when a sort has been re-applied", from a
Sort button ([Airtable](https://support.airtable.com/docs/sorting-records-in-airtable-views)).
This is a rerank held until the user asks, made a setting.

**Filters that move under the pointer.** Nielsen Norman Group observes that
results jumping while a user picks filters "increases the chances of an
accidental click on the wrong category if users are in the process of
selecting a filter and the page scrolls at the same time", and suggests
waiting while the user is still engaged
([NN/g](https://www.nngroup.com/articles/applying-filters/)). This is expert
observation, not a measured study.

**Placeholders.** No product above documents a placeholder slot for an item
that leaves. The closest pattern is the auto-advance in Gmail and Outlook,
which decides where the reader goes next rather than letting the list
decide.

## OS notification centres

**Android.** The shade holds the order of the notifications it already shows
while the user is looking at it. SystemUI's
[`VisualStabilityCoordinator`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/packages/SystemUI/src/com/android/systemui/statusbar/notification/collection/coordinator/VisualStabilityCoordinator.java)
"Ensures that notifications are visually stable if the user is looking at the
notifications. Group and section changes are re-allowed when the notification
entries are no longer being viewed." `isReorderingAllowed()` is false while
the panel is expanded, or, where the scene container flag is on, while the
lock screen shows. It is also false while the screen is pulsing. The
exceptions are a device that is both asleep and fully dozed, and the communal
view. When it
turns true, the coordinator invalidates the list with the reason "reorder
suppression ended", and the list is sorted again. What this governs is the
rank, group and section of entries already in the list. I could not confirm
that it holds back a new notification or keeps a slot for a removed one:
[`ShadeListBuilder`](https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/packages/SystemUI/src/com/android/systemui/statusbar/notification/collection/ShadeListBuilder.java)
builds each list from the current entries. Two of its per-entry exceptions matter here (there are others, some behind
feature flags):

- A heads-up entry may move only when it is not in a visible location.
- When "the user has directly changed something about the notification", its
  section may change for `ALLOW_SECTION_CHANGE_TIMEOUT = 500` milliseconds.
  A move the user caused may happen at once. Other moves wait.

The public docs describe the order and say nothing of the hold: the drawer
"typically shows notifications in reverse-chronological order, with
adjustments" for importance and recency
([Android Developers](https://developer.android.com/design/ui/mobile/guides/home-screen/notifications)).

**iOS.** New notifications "roll in from the bottom of the screen to minimize
distraction", and "Grouped notifications appear as stacks, with the most
recent notification on top"
([iPhone User Guide](https://support.apple.com/guide/iphone/view-and-respond-to-notifications-iph6534c01bc/ios)).
Since iOS 18.4, "Priority notifications appear at the top of the Notification
Center" ([Apple Support](https://support.apple.com/en-us/108781)). For apps,
the HIG suggests showing new data "in a way that's discoverable but not
distracting or invasive, such as incrementing a badge or subtly inserting new
data into the current view"
([HIG, Notifications](https://developer.apple.com/design/human-interface-guidelines/notifications)).
Apple does not say what a stack does when an item arrives while you touch
another.

**macOS.** Notification Center stacks an app's grouped notifications, which
you expand by clicking the top one
([Mac User Guide](https://support.apple.com/guide/mac-help/get-notifications-mchl2fb1258f/mac)).
I found no Apple statement on hover holding a banner or a stack.

**Windows.** Microsoft's guidance asks for "a consistent experience when
removing notifications so the user feels confident they aren't missing
information"
([Microsoft Learn](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/app-notifications-ux-guidance)).
Reminder and alarm notifications "stay on the user's screen till dismissed"
([schema](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/app-notifications-schema)).
The notification center orders by a priority the user sets per app: "High
priority notifications will appear above Normal ones in the notification
center"
([Microsoft Support](https://support.microsoft.com/en-us/windows/experience/notifications-and-do-not-disturb-in-windows?product=marketing)).
Microsoft does not say what the center does when a notification arrives or
leaves while the pointer is on another.

**Hover and timeouts.** Fluent UI's toaster has `pauseOnHover`, "Toast
timeout pauses while user cursor is on the toast", and `pauseOnWindowBlur`,
both off by default
([`@fluentui/react-toast` types](https://cdn.jsdelivr.net/npm/@fluentui/react-toast/dist/index.d.ts)).
Material 3 says "Snackbars with actions should remain on the screen until the
user takes an action on the snackbar, or dismisses it", because "auto-dismissing
snackbars are inaccessible for people with low vision or who require
additional time to perceive information"
([Material 3](https://m3.material.io/components/snackbar/guidelines)).
WCAG 2.2.1 asks that a time limit can be turned off, adjusted or extended
([WCAG 2.2.1](https://www.w3.org/WAI/WCAG22/Understanding/timing-adjustable.html)).
The board's 4-second stand-in is such a limit on content the owner may be
reading, which is a second reason to tie it to the hold instead.

**What this says for the board.** Android is the one system with a public
record of holding a rerank while the user looks: no rerank while the shade is
open, the list sorted again once it closes, and narrow exceptions for single
entries, for example a heads-up entry outside the visible area and an entry
the user just acted on. Its signal for "looking" is the shade being open.
The board's nearest signal is the pointer, focus, a recent touch or an open
popup in the pane. For arrivals and departures, no OS source here says what
to do, so the board's rules for those come from the feeds, CLS and the
interference studies.

## Published guidance

**Cumulative Layout Shift.** web.dev names the harm: unexpected shifts can
disrupt users "from causing them to lose their place while reading... to
making them click the wrong link or button", up to making a user confirm "a
large order they intended to cancel" ([web.dev, CLS](https://web.dev/articles/cls)).
It also draws the line: "A layout shift is only bad if the user isn't
expecting it", and a shift the user caused is fine "as long as the shift
occurs close enough to the interaction that the relationship is clear to the
user". The 500 ms rule: "Layout shifts that occur within 500 milliseconds of
user input will have the hadRecentInput flag set, so they can be excluded
from calculations." The session window groups shifts with "less than
1-second in between each shift and a maximum of 5 seconds for the total
window duration".

The [Layout Instability API](https://wicg.github.io/layout-instability/)
(a WICG draft) defines the inputs: "Excluding inputs generally include
mousedown, keydown, pointerdown, and change events", while "The mousemove and
pointermove events are also not excluding inputs", nor is a scroll. So hover
earns no exemption: a card that moves under a resting or moving pointer
counts as an unexpected shift. The exemption is by time, not cause: any
excluding input in the last 500 ms exempts any shift, even one a background
refresh caused. CLS scoring therefore cannot tell the board when a move is
safe. It only confirms which moves count as unexpected.

[Optimize CLS](https://web.dev/articles/optimize-cls) turns this into rules
the board can follow:

- "Avoid inserting new content without a user interaction".
- "Removing the space set aside for elements can cause just as much CLS as
  inserting content." This is the short stand-in, and the stand-in that
  expires.
- For live content: "Have the user initiate the load of new content... (for
  example with a 'Load more' or 'Refresh' button)", or replace content inside
  a fixed-size container and "disable any links and controls until the
  transition has completed to prevent accidental clicks or taps while the new
  content is coming in."
- "Composited animations using translate can't impact other elements, and so
  don't count toward CLS." A FLIP move uses `transform`.
- "If you can't reserve space for injected content, we recommend placing it
  later on the page."

**WCAG.** 3.2.5 Change on Request asks that "Changes of context are initiated
only by user request or a mechanism is available to turn off such changes",
with technique G76, an update button instead of automatic updates
([WCAG 3.2.5](https://www.w3.org/WAI/WCAG22/Understanding/change-on-request.html)).
The same page notes that "A change of content is not always a change of
context", so a reflowing list does not plainly fail 3.2.x. The case for
holding the list is CLS and misclicks, not conformance. 2.3.3 Animation from
Interactions (level AAA) asks that "Motion animation triggered by interaction can be
disabled, unless the animation is essential"
([WCAG 2.3.3](https://www.w3.org/WAI/WCAG22/Understanding/animation-from-interactions.html)),
and [`prefers-reduced-motion`](https://www.w3.org/TR/mediaqueries-5/) lets a
page "detect if the user has requested the system minimize the amount of
non-essential motion it uses".

**WAI-ARIA live regions.** A `polite` region's updates are "presented at the
next graceful opportunity", and `assertive` is "highest priority and should
be presented the user immediately"
([WAI-ARIA 1.2](https://www.w3.org/TR/wai-aria-1.2/)). MDN says assertive
"should only be used for time-sensitive/critical notifications"
([MDN](https://developer.mozilla.org/en-US/docs/Web/Accessibility/ARIA/Guides/Live_regions)).
A screen reader user does not see a held list, so the hold needs a polite
announcement of what is waiting.

**Apple HIG.** Motion: "Let people cancel motion... don't make people wait
for an animation to complete before they can do anything"
([HIG, Motion](https://developer.apple.com/design/human-interface-guidelines/motion)).
Under Reduce Motion, apps should reduce "automatic and repetitive animations"
and replace "transitions in x-, y-, and z-axes with fades"
([HIG, Accessibility](https://developer.apple.com/design/human-interface-guidelines/accessibility)).
The HIG has no rule against moving what the user is touching.

**Material 3.** "Avoid content shifting positions or instantly popping in as
it loads. It can be distracting and frustrating to use." Under reduced motion,
"Use subtle fades instead of intense sliding or scaling animations"
([Material 3, transitions](https://m3.material.io/styles/motion/transitions/applying-transitions)).

**Fluent 2.** "Keep the motion constrained to the element in focus. Adding
motion in other areas of the screen may distract from the task at hand", and
"Design for and include a 'no motion' setting"
([Fluent 2, Motion](https://fluent2.microsoft.design/motion)).

**Studies on misclicks.** Two controlled studies from one group address this
failure directly:

- Schmid, Malacria, Cockburn and Nancel, "Interaction Interferences:
  Implications of Last-Instant System State Changes" (UIST 2020,
  [open-access paper](https://hal.inria.fr/hal-02919168)), define the case
  where "a user tries to select an item in a list, but the list is
  automatically updated immediately before the click, causing the wrong item
  to be selected". Their experiment measured when people can still stop a
  click after a change: "The delay for which participants had a 50% chance
  to successfully refrain from selection was found to be around 350 ms", so a
  change that lands later than that before a click is more often clicked
  through than not. Separately, as a heuristic, they propose treating input that lands "400 ms or less (~75% of stop-successes
  in our case)" after a change on its target as a likely interference, and
  that an update to a widget "on which the user appears currently active...
  could be delayed until the cursor leaves the area or stops moving", with
  feedback "that interface updates are being withheld".
- Loizeau, Malacria and Nancel, "GUI Behaviors to Minimize Pointing-Based
  Interaction Interferences" (TOCHI 2024,
  [open-access paper](https://inria.hal.science/hal-04460441v1/document)),
  tested mitigations for elements that appear under the pointer with 20
  participants: "simple, low-requirement behaviors can already prevent or
  mitigate most Pop-up-style interferences", and most participants rated
  the default, with no mitigation, the worst.

Neither measures a misclick rate for a refreshing grid of cards, and Google's
CLS pages argue from examples, not error rates. Google's AdMob policy asks
that ads "do not cover or shift the other content to prevent accidental
clicks" ([AdMob](https://support.google.com/admob/answer/2936217)), without
publishing data. Older studies of menus that reorder themselves measured
speed, errors and preference:

- Mitchell and Shneiderman (1989): "The subjects that used adaptive dynamic
  menus for the first set of tasks were significantly slower", and "81 % of
  the subjects preferred static menus over dynamic". Menu style "did not
  significantly" change the number of errors
  ([paper](https://www.cs.umd.edu/~ben/papers/Mitchell1989Dynamic.pdf)).
- Findlater and McGrenere (CHI 2004): "The static menu was found to be
  significantly faster than the adaptive menu". Errors showed an interaction
  effect, but "no pair-wise comparisons were significant"
  ([paper](https://www.cs.ubc.ca/labs/edapt/papers/findlater2004.pdf)).

The menu studies show a self-reordering list costs time and is disliked, not
that it causes wrong clicks. The interference studies are the evidence for
wrong clicks, and their proposed fix is the one this note recommends: hold
the update while the pointer is active, and show that it is held.

## Equal-height card grids

Two families of technique give cards one height.

**Fixed card shape.** Each card reserves its text slots at their clamped
line counts, so short text leaves the slot's space and long text is cut.

- `-webkit-line-clamp` with `display: -webkit-box` and
  `-webkit-box-orient: vertical` works in every current browser. MDN: "Despite
  these prefixed properties being deprecated, the co-dependency of these three
  properties is a fully specified behavior and will continue to be supported"
  ([MDN, line-clamp](https://developer.mozilla.org/en-US/docs/Web/CSS/line-clamp)).
  The unprefixed `line-clamp` is not shipped in any stable browser.
- A clamp only cuts. The clamped box sizes to the lines it shows, so a
  one-line title is one line tall. Reserving the slot needs a floor:
  `min-block-size: 2lh`. The `lh` unit is "Equal to the computed value of the
  line-height property of the element on which it is used"
  ([CSS Values 4](https://drafts.csswg.org/css-values-4/#lh)), and has been
  Baseline widely available since May 2026. Because it follows
  `line-height`, the slot grows with a user's text-spacing override where a
  pixel height would not.
- Very long text is cut at the last reserved line with an ellipsis, and the
  card keeps its height. The cut text stays in the DOM, so a screen reader
  reads it in full: Primer notes that "Because truncation is done purely via
  CSS, screen reader users can still read the entire content"
  ([Primer](https://primer.style/product/components/truncate/accessibility/)).
  Sighted users need a route to the rest. WCAG 1.4.12 accepts an ellipsis "so
  long as the content is still available", for example when "the truncated
  text is revealed on the linked page"
  ([WCAG 1.4.12](https://www.w3.org/WAI/WCAG22/Understanding/text-spacing.html)).
  A `title` tooltip alone is not that route: "there is no browser-native
  mechanism to show title tooltips when navigating with a keyboard" (Primer,
  same page).
- Controls are not clamped. Primer: "Do not truncate text if it contains
  focusable elements such as links, buttons"
  ([Primer, truncation](https://primer.style/accessibility/patterns/truncation/)).
  A card whose answer buttons wrap onto a second line must grow. The same
  rule covers links inside clamped text: on this board the title and ask
  render reference chips through `RefText`, which can be links and buttons,
  and a chip past the second line stays in the tab order while hidden.
- MDN's card recipe pins the footer with a flexible track:
  "The third track, where the content lives, is set to `1fr`. This means it
  will fill any additional space"
  ([MDN, card cookbook](https://developer.mozilla.org/en-US/docs/Web/CSS/How_to/Layout_cookbook/Card)).

**Row matching.** The grid makes cards in a row, or in the grid, the same
height.

- **`align-items: stretch`** (the grid default) makes each card as tall as
  the tallest card in its row
  ([MDN, align-items](https://developer.mozilla.org/en-US/docs/Web/CSS/align-items)).
  One long card stretches its row. #778 moved the board off this to
  `align-items: start`, because short cards became mostly empty boxes.
- **`grid-auto-rows: 1fr`** with no definite height resolves every row to
  the largest one: "The maximum of those is used as the resolved 1fr length"
  ([CSS Grid 2](https://drafts.csswg.org/css-grid-2/#fr-unit)). With
  `stretch`, one long card stretches every card on the board. With the
  board's `align-items: start`, cards keep their own heights and the rows
  open gaps beneath the short ones instead, so it matches tracks, not cards.
- **`grid-auto-rows: minmax(X, auto)`** gives rows a floor of X and lets
  each row grow to its tallest card. It is a floor, not a shape, and it
  stretches nothing unless the card itself stretches.
- **Subgrid** (`grid-template-rows: subgrid` with `grid-row: span N`) lines
  the title, ask and action bands up across a row: the subgrid "will adopt
  the spanned portion of its parent grid"
  ([CSS Grid 2](https://drafts.csswg.org/css-grid-2/#subgrids)). It is
  Baseline widely available since March 2026. A long band in one card grows
  that band for the whole row, so an outlier still stretches its neighbours,
  band by band.

**Container queries.** The cards use `container-type: inline-size`, which
contains only the inline axis
([MDN, container-type](https://developer.mozilla.org/en-US/docs/Web/CSS/container-type)),
so block-size reservations are unaffected and the `@container pane` rules
from #775 keep working. `container-type: size` would collapse a card with no
explicit height and must not be used. The `repeat(auto-fill, minmax(..., 1fr))`
columns size from the track, not the card's content, so inline containment
does not change the column count.

**Design systems.** None I read requires equal card heights. Material 3
allows "staggered or mosaic grids" and says card content "taller than the
maximum card height is truncated"
([Material 3, cards](https://m3.material.io/components/cards/guidelines)).
Fluent 2 says "Card sizes are variable to accommodate a range of different
content needs"
([Fluent 2, card](https://fluent2.microsoft.design/components/web/react/core/card/usage)).
Atlassian: "Avoid truncation whenever possible", and if it can't be avoided,
"use a tooltip to display the full text"
([Atlassian](https://atlassian.design/foundations/content/language-and-grammar)).
MDN's card recipe states the goal the issue asks for: "Each card in the group
of cards should be the same height."

**Comparison for this board.**

| Technique | Ordinary cards | One very long card | Fits the issue |
|---|---|---|---|
| Fixed shape: reserved, clamped slots, `align-items: start` | Equal | Text is cut and the card keeps its height; wrapped buttons grow that card only | Yes |
| `align-items: stretch` | Equal within a row | Stretches its row | No: "no card stretched to an outlier's height" |
| `grid-auto-rows: 1fr` | Equal tracks; cards equal only with `stretch` | With `stretch`, stretches every card; with `start`, opens gaps in every row | No |
| `grid-auto-rows: minmax(X, auto)` | Equal only if all fit under X | Grows its row | Only as a floor |
| Subgrid bands | Bands align in a row | Grows that band for the row | No, for the same reason as stretch |

## Recommendation

### When the pane is in use

The pane is **held** while any of these is true. Each extends the current
`useLiveEdge` signal:

1. A mouse or pen pointer is over the pane's body: the list, the reserved
   strip above it, and any gap between cards, not only the `<ul>`.
2. Focus is in the pane, or in a popup the pane opened: the card `⋯` menu,
   the row context menu, the Full message dialog, a reply input, or a
   dictation that is recording. A saved draft whose input no longer has focus
   does not hold the pane.
3. A card in the pane has a reply or dismiss in its Undo window.
4. A touch or pen contact, or a scroll, happened in the pane in the last 5
   seconds. Touch has no hover, so recent contact is the only sign the owner
   is aiming.
5. The list is scrolled away from the top (as now).

The pane is **idle** once none of these has held for one continuous second.
A pointer that comes back inside the second keeps the hold and the layout.
When the document is hidden, the pane is idle at once, since nobody can be
aiming at it; the owner comes back to a list that has already settled, as
Jira did for an unfocused board.

The one second and the 5 seconds are product choices, not sourced numbers.
The second is well past the 350 ms at which Schmid et al. found people stop
a click only half the time, so a pointer that leaves and comes straight back
finds the layout it left. CLS scoring is no guide here, since
its 500 ms exemption follows any input, not the input that caused a shift.
Each belongs in one named constant, so PR 3 can tune them with a fake clock
in tests.

There is no time limit on a hold while the pointer or focus stays in the
pane. Android holds a rerank for as long as the shade is open. The "N new"
control already flags a held blocker in red, so the owner can see urgent work
without the list moving. Today it shows only arrivals. Schmid et al. call for
feedback "that interface updates are being withheld", so the strip also says
when only a rerank or a change waits ("Order updates when you move away").

### Arrive, leave, rerank

| Change while held | Behaviour |
|---|---|
| A card arrives | It waits behind the "N new" control, as now. A polite live region announces the count once per change ("2 new cards, 1 blocker"). |
| A card leaves | Its stand-in keeps the card's last measured block size and stays until the pane is idle, however long that is. It replaces the 4-second `GONE_MS` limit and the 64px `min-height`. |
| A card's content changes (a new instance) | The old card is replaced by a stand-in of its measured size that says the card changed, and the new instance waits for release, like an arrival. The old card's controls go with it, so a click aimed at the old answer lands on the stand-in, not on an answer the owner has not read. Activating the stand-in is a request: it shows the new card in place. A reply draft on the old card stays under the old card's key and is never prefilled into the new instance, which can be a different decision or ticket. The new card offers it with an explicit "Use your earlier draft" control until the owner uses or discards it. If the new card leaves first, its stand-in carries the draft with copy and discard controls and names the ticket and ask it was written for, so a kept draft is never out of reach. The store keeps such a draft instead of pruning it: today `pruneSettled` in `store.ts` deletes a stored draft whose key is gone. A dictation still recording or transcribing into the old card keeps that card in place, as the board already keeps a card whose dictation is running (`stale`), and the stand-in replaces it once the transcript lands in the old draft. |
| A card changes rank | It keeps its slot, as now. |
| The bottleneck moves | The "Top bottleneck" line and its text stay as they were at the start of the hold, on the card that had them, until release. `bottleneckOf` reads the live flow graph, so holding the cards alone is not enough. |
| The focused card leaves | Focus moves to its stand-in (already `tabIndex={-1}`), and that focus holds the pane like any other. This includes a card the owner's own answer resolved. On release, focus moves only if it is still on the stand-in, and then to the card now in the stand-in's displayed slot, not the sorted index `trackFocus` records today. When that slot no longer exists, focus goes to the nearest card before it, then to the focusable empty state, as the current fallback does. A card that had focus earlier but no longer does releases nothing. |
| A reply is refused | The pane notice announces through `role="alert"` as now, and shows as a count in the reserved strip ("1 reply refused") instead of as a full notice above the list. The card's own inline error (`.nc-err`, line 515) shows in the ask slot's two reserved lines in place of the ask while held, so the card keeps its height and the cards after it stay put. A refused reply in the owner's own words does not reopen the reply form on its own while held, as it does today; the error offers an "Edit reply" control, and reopening the form is the owner's action. |

**The reserved strip.** The "N new" control and the notice count share one
line above the list, of fixed height, present whenever the pane has cards,
empty when nothing waits. Its contents can change without moving a card.
Each control in it is a request: "N new" applies every held change, as now,
and the notice count releases the hold and shows the notices in full, with
their dismiss buttons, where they render today. When the pane is not held,
notices render as now.

**On release.** Apply every held change in one step: insert held arrivals by
`sortCards`, show changed cards, drop stand-ins, and move reranked cards.
Animate the moves with FLIP (measure, apply, `transform` from the old box to
the new) for at most 200 ms. A `transform` animation does not count toward
CLS. For 400 ms after a card moves or appears, its controls ignore a pointer
activation, which covers the animation as web.dev advises for content coming
in, and the window in which Schmid et al. treat a click as a likely
interference. Under `prefers-reduced-motion: reduce`, there is no slide:
cards take their new slots at once, and the existing arrival flash marks new
cards without motion.

**On request.** Clicking "N new" is the owner's request (WCAG technique G76):
it applies every held change at once, scrolls to the top and focuses the
first card, as now, with the same FLIP move.

Once idle, the order matches `sortCards` again, which is the issue's
acceptance line.

### Equal height

Use a fixed card shape and keep `align-items: start` on `.nc-list`:

- The top line gets one height whether it shows the ticket number or the
  label text: `min-block-size` equal to the number's line on both.
- `.nc-title`: keep the two-line clamp and add `min-block-size: 2lh`.
- `.nc-q`: keep the two-line clamp and add `min-block-size: 2lh`. Render the
  ask slot on every card, empty when the card has no ask, so the shape holds.
- The action row (`min-height: 44px` already) and the Full message button
  line are fixed already.
- Clamp the top bottleneck chain to one line, with Inspect as its route to the
  rest.
- Reference chips inside the clamped title and ask leave the tab order on the
  tile, so focus never lands on a hidden chip. Full message renders the whole
  ask with live chips, and PR 2 renders the title there with live chips too.
  Where the dialog's own content leaves out the tile's ask (it prefers a
  `Decide` paragraph, and drops the action line from the details), it also
  shows the tile's exact ask with live chips, so keyboard users reach every
  reference the tile hides.
- Full message shows the tile's title unclamped. Today its heading comes from
  the card's label and is cut to one line, while the tile's title can come
  from the ticket's live title, so PR 2 makes the dialog show the same title
  the tile clamps.
- Do not use `align-items: stretch`, `grid-auto-rows: 1fr` or subgrid. Each
  either stretches cards to the tallest one or leaves gaps between rows.
- Keep the band order. The issue's fix direction pins the action row to the
  bottom. ADR 0037 placed the reply under the number on purpose, and with the
  top line at one height the action row lines up across a row where it is.
  The reserved slots below it are what make the bottom edges match.

A card that cannot keep the shape grows alone: one whose answer buttons wrap
(buttons are never clamped), the card with the bottleneck line, a card with
its reply form or an error open. The rest of its row keeps the shared
height. The truncated title and ask reach the owner through Full message,
which every card already has
([ADR 0046](../adr/0046-a-full-message-button-on-every-needs-you-tile.md)).
The `@container pane` rules from #775 and the narrow single column keep
working, since nothing changes the inline axis.

### Tests for PRs 2 and 3

- **PR 2.** In `web/e2e/needs.spec.ts`, at a wide pane, cards whose titles
  and asks take one or two lines, have no ask, and do or do not show a ticket
  number have equal heights, and their answer buttons sit at the same height.
  The existing "keeps a short card at its own height beside a tall one" test
  still holds: the card with eight long answers stays taller, and the others
  share one height.
- **PR 3.** In `web/e2e/needs.spec.ts`, with the pointer resting on a card,
  and again with focus on a card's answer, a refresh that adds a higher-ranked
  card, one that removes an earlier card, and one that changes impact ranks
  each leave the hovered or focused card's box and its answer button where
  they were. A further case changes an earlier card's answers and moves the
  bottleneck to another row in the same refresh. After the pointer leaves and
  the idle second passes, the order matches `sortCards`. Unit tests with a
  fake clock cover the release delay, the stand-in outliving `GONE_MS`, the
  hold while a popup is open, touch's recent-contact hold, the 400 ms click
  guard, and a card that had focus earlier resolving while the pointer holds
  the list.

## Reproducing

The board code is at `1b2eebd1` on `main`. I read the sources on 2026-12-08.
The Android quotes are from the AOSP `main` branch on that date. Product help
pages change, and Baseline dates are from the `web-features` data as of
December 2026.
