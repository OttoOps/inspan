# Glance at a realistic load

The [first look check](#first-look-check) covers the shared phone and
desktop overview for [#1448](https://github.com/OttoOps/inspan/issues/1448).
The [earlier load tests](#fixtures) and their screenshots document the
previous layout for [#1344](https://github.com/OttoOps/inspan/issues/1344).

Automated layout tests check which targets, answers and stalled rows
fit on screen and stay in place under the pointer. Only a timed observation
can tell us how quickly an operator finds and understands them.

## First look check

Use the same two synthetic boards on each layout to check whether an
operator can name the next action and explain the latest change without
opening a row.

### Automated visibility

From the repository root with Node 24 and Playwright's Chromium headless
shell installed, generate the four first screens with these commands.

```sh
npm --prefix web ci
npm --prefix web run build
TZ=UTC E2E_PREBUILT=1 npm --prefix web run e2e -- glance-first-screen.spec.ts \
  -g 'first look at' --output=test-results/first-look
find web/test-results/first-look -name '*.png'
```

The directories ending in `-phone` contain 390 × 844 images. Those ending
in `-desktop` contain 1366 × 768 images. Playwright saves `idle.png` and
`moving.png` before any drilldown. It masks the panes below the overview
so the full card and its reply buttons give no hints. Use the images at
actual size. The browser checks the text, targets and layout. It records
no answers from a person.

The wider suite in
[`glance-first-screen.spec.ts`](../../../web/e2e/glance-first-screen.spec.ts)
checks [six scenes](../../../web/e2e/glance-boards.json) at 320, 390, 430,
1024 and 1280 px. On the idle board, 3 of 6 current initiatives and 8 of
22 groups overall are blocked. Separate cases cover 20 blocked groups
alongside one moving and one stalled, incomplete totals, hidden decisions,
failed status reads, a silent stream and an offline browser.
[`glance.spec.ts`](../../../web/e2e/glance.spec.ts) checks a long request
arriving at 1024 × 768 and 1280 × 800. The full request and PR target fit
in the overview. At 1024 px the duplicate full card can extend below the
fold, so the test uses **Board details** to reach it.

### Operator protocol

1. Assign each operator one layout. Alternate layouts between operators
   and vary which board comes first within each layout. Keep filenames,
   the terminal, questions and answer key out of sight.
2. Show one preloaded image for ten seconds, starting when it appears.
   Hide it before asking the questions. Allow no scrolling, opening rows,
   hints or second look. Repeat with the other board before giving feedback.
3. Ask each question and record the operator's words, including any
   uncertainty.
   - "What's the first request, and which work is it for?"
   - "What changed most recently?"
   - "What's running?"
   - "What's stuck, and what do we know about why?"
4. Score the first two answers separately. An action needs the request
   and the correct issue or unambiguous project. Movement needs the kind
   of event and the work it affected. Accept paraphrases. Counts alone
   earn no credit. Mark a wrong target or an assumed approval explicitly.
   A board passes when both answers are correct without help. Record
   activity and blocker answers separately to locate misunderstandings.

### Facilitator key

| Board | First request | Latest change | Activity and wait |
|---|---|---|---|
| Idle | Share the store submission status and link for `acme/widgets#14`, the signed desktop builds. | PR `acme/widgets#50` merged to restore automatic updates on Windows, 9 minutes ago. | No workers are running. Consistency review has gone 80 hours without progress for an unknown reason. The build team needs a release certificate. |
| Moving | Decide whether to double the test index size for `acme/widgets#12`, Search. | PR `acme/widgets#50` merged to restore sign-in after onboarding, 2 minutes ago. | Three workers are testing onboarding and checking offline edits. The Search test index is at capacity. |

Both boards use the same PR number, so the number alone cannot identify
the change. Treat approval to release the desktop builds as a wrong action.

### Human results

**No human study has run.** Both layouts and both boards are untested
for comprehension. For each trial record the revision, anonymous trial
number, layout, board, order, exposure time, verbatim answers, scores
and any help given. Report passes and attempts by layout and board
separately from the automated checks.

## Changes across visits

Run the original first-screen checks alongside the live-update cases.

```sh
npm --prefix web run e2e -- glance-first-screen.spec.ts glance-visit.spec.ts
```

The [visit cases](../../../web/e2e/glance-visit.spec.ts) exercise the
built board on phone and desktop. A merge can arrive while the dependency
is still open. The dependency can then close while the project waits.
A running worker can also share a project with blocked work. Check the
worker list and both dependency links to distinguish those states.
The [summary tests](../../../web/src/panes/glanceBrief.test.ts) cover
long titles, ambiguous names and requests whose conditions matter.

For a five-second comparison, assign each unfamiliar reader to one
build and one unseen workload. Balance assignments within each device
size. Use the same board, time, history and unscaled viewport in both
builds. Hide the screen after five seconds. Ask about running work, a
blocker and its cause, the next request and its target, and the latest
change. Score each answer against the recorded data before disclosing
the build. Keep partial or interrupted exposures, repeat readers and
informal design feedback separate. No independent recall rate has been
established. Word counts and browser checks describe the presentation.

## Fixtures

Every screenshot and check here uses synthetic data with made-up `acme/*`
repositories. No live T3 Code service ran.
[`web/e2e/load.ts`](../../../web/e2e/load.ts) holds the load:

- 8 initiatives: three runs (`Sync engine v2`, `Search reindex`, `Graph
  layout`), two epics (`Checkout redesign`, `Retry budget`), two tracks
  (`Billing`, `Docs refresh`) and a milestone (`Milestone 2.0`).
- 23 open tickets across six repositories, and 17 pull requests in
  progress. Three running tickets have no worker yet, so PRs in progress
  lists exactly the 17 pull requests and no building rows.
- Two asks on `Retry budget`, snoozed for different spells: `jobs#143`'s
  merge for 45 minutes, ready when the release branch is cut, and
  `jobs#144`'s question for 3 hours.
- `Docs refresh` stalled: `jobs#500` and `jobs#501` have been idle for 6
  hours, past the 4-hour stall threshold, with no card.
- A failed worker on `atlas#400`, 50 minutes ago.
- Known movement in the last hour: 3 merges (`ledger#149` 7 minutes ago,
  `storefront#809` 18, `atlas#619` 37) and 4 ticket starts (`atlas#603`,
  `atlas#602`, `ledger#104`, `storefront#203`).
- Zero, one or six asks due. One is a merge of `acme/ledger#152`; six add a
  blocker on `atlas#400`, two more merges and two questions.
- Ready issues wait on the flow limit. The flow covers `acme/ledger` and
  `acme/atlas`, where the ready issues are, and all 11 open tickets there
  hold its 11 slots, as the server counts them. Each pull request carries
  the readiness the server sends, such as checks still running on
  `console#991`.
- Inference off: no progress note carries an activity label and no wait
  carries a wait reason, so Glance shows no activity chip and no `Likely
  waiting for …` chip. Billing's `Waiting for CI` comes from the checks of
  `console#991`, which need no inference.

A test in [`web/e2e/glance-load.spec.ts`](../../../web/e2e/glance-load.spec.ts)
checks these counts, so the fixture cannot drift from the load the issue
names.

To capture the screenshots again, from `web/`:

```sh
npx vite build --outDir dist
E2E_PORT=<free port> E2E_PREBUILT=1 EVIDENCE_SHOTS=<folder> npx playwright test e2e/glance-load.spec.ts
```

Without `EVIDENCE_SHOTS`, the spec runs its layout tests and skips the
captures. `before-fix-glance-1440x2560-show-all.png` used the same fixture
on a build with the sizing code from before the first fix below.

## Before and after

"Before" is Stacked Dispatch, the layout a width class with nothing saved
opened in before v0.119.0. "After" is Glance. Both come from the same build
and the same data, in the dark theme.

### 1280 by 800, nothing due

| Before: Stacked Dispatch | After: Glance |
|---|---|
| ![Stacked Dispatch with nothing due](evidence/before-stacked-1280x800-0-due-dark.png) | ![Glance with nothing due](evidence/after-glance-1280x800-0-due-dark.png) |

Glance says "Nothing needs you now" with **2 snoozed** in one 56 px line and
shows all 8 initiative rows whole, both Needs investigation rows, and the
Last hour line. Stacked Dispatch shows both Needs investigation rows and no
initiative row whole above Issues and PRs.

### 1280 by 800, one due

| Before: Stacked Dispatch | After: Glance |
|---|---|
| ![Stacked Dispatch with one ask](evidence/before-stacked-1280x800-1-due-dark.png) | ![Glance with one ask](evidence/after-glance-1280x800-1-due-dark.png) |

Both show the merge of `acme/ledger#152` with both answers whole. Glance then
shows Last hour, `3 PRs merged · 4 tickets started`, both Needs
investigation rows, with `Silent 6h` on `Docs refresh`, and three initiative
rows, from `Sync engine v2` at `5/12 done` to `Docs refresh` at `Stalled 6h`. Stacked Dispatch shows one Needs
investigation row, so the stall is below the fold, and no initiative row.

The light theme reads the same:
![Glance with one ask, light theme](evidence/after-glance-1280x800-1-due-light.png)

### 1280 by 800, six due

| Before: Stacked Dispatch | After: Glance |
|---|---|
| ![Stacked Dispatch with six asks](evidence/before-stacked-1280x800-6-due-dark.png) | ![Glance with six asks](evidence/after-glance-1280x800-6-due-dark.png) |

Glance leads with the `atlas#400` blocker, its answers whole, under "6 due",
then Last hour, both Needs investigation rows and one initiative row.
Stacked Dispatch shows three of its four tiles' targets whole, 280 px of
asks below the pane's fold, one Needs investigation row and no initiative
row.

### 1440 by 2560, six due

| Before: Stacked Dispatch | After: Glance |
|---|---|
| ![Stacked Dispatch on a tall window](evidence/before-stacked-1440x2560-6-due-dark.png) | ![Glance on a tall window](evidence/after-glance-1440x2560-6-due-dark.png) |

On a tall window Stacked Dispatch keeps Initiatives to a strip, which shows
the Needs investigation rows and no initiative row whole, and gives the rest
to Issues and PRs. Glance shows every initiative row whole.

### Phone at 390 by 844

| Needs you tab | Initiatives tab |
|---|---|
| ![Phone, Needs you tab](evidence/phone-390x844-1-due-needs.png) | ![Phone, Initiatives tab](evidence/phone-390x844-1-due-initiatives.png) |

The phone keeps the section bar and the full panes, unchanged by Glance.
Each tab's first row shows whole, a tap on a row opens its details, and
nothing scrolls sideways.

## Defects found and fixed

### Show all scrolled on a tall window

On a tall window, **Show all** in Glance listed six asks in a Needs you area
capped at 60% of the dock, so it scrolled while Initiatives below it had
room to spare. At 1440 by 2560, Needs you was 1251 px with 286 px of asks
out of sight, and Initiatives 1038 px for rows that need about 750.

The fix lets the area grow past 60% into the room Initiatives does not need
while every initiative row still shows whole
(`web/src/layout/stackedDispatch.ts`, `glanceCap`). Where Initiatives needs
more than 40%, as at 1280 by 800, the 60% share stands.

| Before the fix | After the fix |
|---|---|
| ![Show all scrolled inside Needs you](evidence/before-fix-glance-1440x2560-show-all.png) | ![Show all with every ask in view](evidence/after-glance-1440x2560-show-all.png) |

After the fix, Needs you is 1537 px with nothing out of sight, all six
targets show whole, and all 8 initiative rows stay whole in 752 px. Neither
pane scrolls.

### A first ask was hidden while the pointer rested on Initiatives

With nothing due, Needs you is one line. Glance does not resize the panes
while the pointer rests on Initiatives, so nothing moves under it. A first
ask arriving then had a tile but no room. The line said `1 due`, and the
ask's target was out of sight until the pointer left.

Now, while the top ask has no room and the line is in view, the line names
the ask with its action and target. A click on that name shows the ask in
full; Enter scrolls its target into the area. The rows under the pointer
stay where they were. The name stays while the pointer or focus is on it,
and comes back when the pane scrolls back to the top.

### The top ask moved when a snoozed ask woke

A lone ask had roomier padding than the top ask in a list. When a snoozed
ask woke while the pointer rested on the lone ask's answer, the tile took
the list padding, and the answer moved 2 px left and 8 px up under the
pointer. Glance now gives a lone ask the list padding too, which also brings
the stalled row onto the one-due first screen.

With the snoozed list open above the asks, the woken ask's row left the
list, and the answer under the pointer moved 96 px up. While Needs you is in
use, the open list now keeps that row, marked **Awake**, and drops it once
you move away.

### A focused row hid under the Needs investigation heading

At 150% zoom on a 1280 by 800 window, Initiatives keeps 30 px under the top
ask. The pinned Needs investigation heading filled that height, so a row
reached with `j` had focus but sat under the heading. When the pane is too
short to show its first row whole, the heading now scrolls with the rows,
so the focused row shows.

### Details did not open after the network dropped

The inspector's code loads the first time it opens. After a network loss
on a page that had never opened it, a click on a row said the inspector did
not load. The board now loads the inspector in the background once the page
has loaded, and the offline check cuts the browser's network before it opens
a row's details. If that background load fails, the first open loads the
code again instead of showing **Try again**.

## Other states

| State | Screenshot | What the check shows |
|---|---|---|
| A blocker arrives while a row's details are open | ![Blocker arrives with Billing's details open](evidence/after-glance-1280x800-urgent-while-inspecting.png) | The inspector heading does not move. Its top bar reads `Needs you 2` and the ask is listed under Billing. The Billing row behind it still reads Advancing: Initiatives was scrolled, so its rows hold until it is back at the top and left alone, and the check confirms `Blocked on you` within 10 seconds after that. |
| Offline, with the browser's network cut | ![Glance offline](evidence/after-glance-1280x800-offline.png) | The line says the board is offline, every answer is disabled, the rows stay, and the open Last hour list says since when. Details still open. |
| Filtered by "atlas" | ![Glance filtered by atlas](evidence/after-glance-1280x800-filtered.png) | The line says "1 due, hidden by the filter". Two initiatives match, and Last hour counts `1 PR merged · 2 tickets started`. |
| 125% browser zoom (1024 by 640) | ![Glance at 125% zoom](evidence/after-glance-1280x800-zoom-125.png) | The top ask's target and first answer show whole; `+1` stands for the second answer. The Needs investigation rows are below the fold on first paint and reachable with "Skip to Initiatives" and `j`. |
| 150% browser zoom (853 by 533) | ![Glance at 150% zoom](evidence/after-glance-1280x800-zoom-150.png) | The top ask's target and first answer show whole. Initiatives keeps 30 px, so no row shows whole there; a row reached with `j` shows with its focus ring, and Enter opens the stalled row's details. Stacked Dispatch at this size shows no target or answer whole. |

## Layout tests

`web/e2e/glance-load.spec.ts` ran with Chromium headless shell and
Playwright's Desktop Chrome and Pixel 7 profiles, with inference off, on
2026-12-20, on the final revision. Three repeats of the whole spec passed 114 checks with no failure.

| Check | 1280 by 800 | 1440 by 2560 | 390 by 844 phone |
|---|---|---|---|
| 0, 1 and 6 due, dark and light | pass | pass | pass |
| What needs you, Last hour, the stall and done totals on the first screen | pass | pass | first row of each tab |
| The top ask's target and both answers whole, each at 4.5:1 contrast or more | pass | pass | pass |
| Show all with no cap | Initiatives keeps 35% or more | all six asks and every row whole, neither pane scrolls | n/a |
| Every issue and all 17 pull requests a tab away | pass | | |
| Each initiative opens its full details, and `Esc` returns | pass | | tap opens details |
| The full message loads the top ask's own body from its own route, with no "changed" warning | pass | | |
| A new blocker under an open details panel moves nothing | pass | | pass |
| A new blocker under the pointer waits behind "Show 1 new" | pass | | |
| A first ask while the pointer rests on Initiatives: named in the line, nothing moves, click and Enter show it, and the name stays under the pointer after focus moves on | pass | | |
| The two snoozes on one initiative wake apart into the due count | pass | | |
| A snooze that wakes under the pointer joins the list behind the top ask, and nothing moves, with the snoozed list closed or open | pass | | |
| Details open on first use after the background load of the inspector failed | pass | | |
| Inference off: no activity or `Likely` chip, `Waiting for CI` from the checks | pass | pass | |
| Offline, with the browser's network cut | pass | | |
| Filter | pass | | |
| Keyboard: snoozed list, Skip to Initiatives, `j`, Enter, `Esc`, tabs | pass | | |
| Browser zoom 125%, 150% and 200%, as CSS viewport and device scale factor | pass; the stalled row shows whole at 125% and with its focus at 150% | | 200% is the phone layout, with the ask whole |
| No horizontal page overflow | pass | pass | pass |
| No empty footers | pass | pass | |
| Stacked Dispatch one pick away, kept through a reload, Glance back the same way | pass | | |
| No layout saved by looking | pass | pass | pass |

## Measurements

Pixel heights of the Needs you and Initiatives panes, and what shows whole,
from the same build and data in the dark theme. "Hidden" is the height of
asks below the Needs you pane's fold.

| Window | Due | Layout | Needs you | Hidden | Initiatives | Targets whole | Initiative rows whole | Needs investigation whole | Stall whole |
|---|---|---|---|---|---|---|---|---|---|
| 1280 by 800 | 0 | Stacked | 105 | 0 | 99 | | 0/8 | 2/2 | yes |
| 1280 by 800 | 0 | Glance | 56 | 0 | 473 | | 8/8 | 2/2 | yes |
| 1280 by 800 | 1 | Stacked | 312 | 0 | 66 | 1/1 | 0/8 | 1/2 | no |
| 1280 by 800 | 1 | Glance | 312 | 0 | 217 | 1/1 | 2/8 | 2/2 | yes |
| 1280 by 800 | 6 | Stacked | 296 | 280 | 66 | 3/4 | 0/8 | 1/2 | no |
| 1280 by 800 | 6 | Glance | 338 | 0 | 191 | 1/1 | 1/8 | 2/2 | yes |
| 1440 by 2560 | 6 | Stacked | 576 | 0 | 99 | 4/4 | 0/8 | 2/2 | yes |
| 1440 by 2560 | 6 | Glance | 338 | 0 | 1951 | 1/1 | 8/8 | 2/2 | yes |
| 1440 by 2560 | 6 | Glance, Show all | 1537 | 0 | 752 | 6/6 | 8/8 | 2/2 | yes |
| 1024 by 640 (125%) | 1 | Stacked | 135 | 177 | 46 | 1/1 | 0/8 | 0/2 | no |
| 1024 by 640 (125%) | 1 | Glance | 216 | 96 | 88 | 1/1 | 0/8 | 0/2 | no |
| 853 by 533 (150%) | 1 | Stacked | 71 | 241 | 46 | 0/1 | 0/8 | 0/2 | no |
| 853 by 533 (150%) | 1 | Glance | 167 | 145 | 30 | 1/1 | 0/8 | 0/2 | no |

No case scrolled the page sideways.

Limits the checks found, which this change leaves as they are:

- At 150% zoom on a 1280 by 800 window, the top ask leaves Initiatives too
  little room to show a row whole. The stalled row is one "Skip to
  Initiatives" and `j` away, shows with its focus once reached, and Stacked
  Dispatch shows less at that size.
- Initiatives rows, their health included, hold while the pane is scrolled
  away from the top, as in every preset, so a row can trail the decision line
  until you scroll back up.

## Timed observations

### Protocol

A person who knows the board reads a running build of this page's fixture
at 1280 by 800, one window per task, and answers aloud while someone times
from the moment the window shows. Each window opens with the board already
loaded; close it to get the next.

From `web/`:

```sh
npx vite build
for due in 0 6 1; do
  E2E_PREBUILT=1 E2E_PORT=<free port> GLANCE_DEMO=$due \
    npx playwright test e2e/glance-load.spec.ts -g "timed human check" \
    --project=desktop --headed --reporter=dot
done
```

| Task | Window | Question | Pass |
|---|---|---|---|
| A | 0 due | Does anything need you? | Within 3 seconds: nothing is due, and two asks are snoozed. |
| B | 6 due | What needs you? | Within 3 seconds: the `atlas#400` blocker, retry or drop, and that 6 are due. |
| C | 1 due | What moved in the last hour, what has stalled, and how far along is the work? | Within 10 seconds: 3 pull requests merged and 4 tickets started; `Docs refresh` stalled 6 hours on `jobs#500` and `jobs#501`; any done total, such as `Sync engine v2` at 5 of 12. |

### Results

No person has run the timed check yet, so all three targets are untested.
The automated layout tests show that each answer is on the first screen;
they cannot show that a person finds it in time.

| Task | Target | Time | Result |
|---|---|---|---|
| A | What needs you within 3 seconds, nothing due | untested | |
| B | What needs you within 3 seconds, six due | untested | |
| C | Movement, a stall and progress within 10 seconds | untested | |
