# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.20.4](https://github.com/OttoOps/inspan/compare/v1.20.3...v1.20.4) - 2027-01-01

### Fixed

- *(flow)* stop rehashing LFS files on each scan

## [1.20.3](https://github.com/OttoOps/inspan/compare/v1.20.2...v1.20.3) - 2026-12-25

### Fixed

- *(board)* cut card and activity text outside Markdown

### Other

- *(board)* add a cut that keeps Markdown whole

## [1.20.2](https://github.com/OttoOps/inspan/compare/v1.20.1...v1.20.2) - 2026-12-25

### Fixed

- *(web)* render or strip Markdown everywhere

### Other

- pass map_old by value for clippy
- *(web)* make the launch results check cheap
- *(web)* shorten the slow autolinks case
- *(web)* cover a failed update's next step
- note where a bare URL can lose a mark
- say how the board shows Markdown
- *(web)* run a Markdown corpus over the board

## [1.20.1](https://github.com/OttoOps/inspan/compare/v1.20.0...v1.20.1) - 2026-12-24

### Fixed

- name the gh step when gh is missing
- *(web)* show the step that clears a refused update

### Other

- give the update test a real version on macOS
- run release checks in unit tests on CI

## [1.20.0](https://github.com/OttoOps/inspan/compare/v1.19.1...v1.20.0) - 2026-12-24

### Added

- *(queue)* show the selected PR verdict
- *(queue)* reveal slots below the fold
- *(queue)* expose launch mode and slot titles

### Fixed

- *(queue)* keep decisions marked during checks
- *(queue)* spell out checks in progress
- *(queue)* name the decision and check status
- *(board)* distinguish ticket and flow limits
- *(board)* date offline merge verdicts
- *(board)* keep actions in view on Up next
- *(board)* expose offscreen decisions and totals
- *(board)* draw flat filter selection lines
- *(board)* clarify filters and align updates
- *(board)* distinguish live actions and views
- *(unridden)* update Inspan while Local is stopped

### Other

- *(board)* hold the stream for routing hover
- *(board)* check the separate capacity labels

## [1.19.1](https://github.com/OttoOps/inspan/compare/v1.19.0...v1.19.1) - 2026-12-24

### Fixed

- compare Sidepull's moved native folder
- *(board)* send an answer pressed on its text
- *(board)* unpin Full message dock on phones

### Other

- say how to check a shifted zone file
- name the Sidepull archives checked
- hold Sidepull 0.11.1 as untested
- record a release's date and threads

## [1.19.0](https://github.com/OttoOps/inspan/compare/v1.18.0...v1.19.0) - 2026-12-24

### Added

- run Jira maps through a bound upstream

### Fixed

- say why more bound Jira map reads failed
- take true and false as upstream settings

### Other

- run public Jira maps through mcp-atlassian
- set up a Jira map with an upstream

## [1.18.0](https://github.com/OttoOps/inspan/compare/v1.17.0...v1.18.0) - 2026-12-23

### Added

- *(upstream)* refresh expired OAuth access

### Other

- keep OAuth expiry tests off slow clocks

## [1.17.0](https://github.com/OttoOps/inspan/compare/v1.16.0...v1.17.0) - 2026-12-23

### Added

- read Jira through a bound MCP upstream

### Fixed

- drop agent requests for an upstream site
- check the site before naming a moved ticket
- report a sign-in that forbids a Jira tool

### Other

- record Jira reads through an upstream

## [1.16.0](https://github.com/OttoOps/inspan/compare/v1.15.0...v1.16.0) - 2026-12-23

### Added

- *(dispatch)* tally every state in pane headers
- *(activity)* name what each lane counts
- *(triage)* make report counts add up
- *(queue)* name the waiting list one way
- *(board)* say workers, issues and room in one line
- *(upstream)* sign in to HTTP servers by OAuth

### Fixed

- keep the phone status line on one line
- count what a rail and the phone show

### Other

- describe the board's shared counts
- *(board)* check headers against their rows

## [1.15.0](https://github.com/OttoOps/inspan/compare/v1.14.1...v1.15.0) - 2026-12-23

### Added

- *(flow)* discover a Jira map before a run

## [1.14.1](https://github.com/OttoOps/inspan/compare/v1.14.0...v1.14.1) - 2026-12-23

### Fixed

- *(unridden)* keep Local after a skipped update

## [1.14.0](https://github.com/OttoOps/inspan/compare/v1.13.0...v1.14.0) - 2026-12-23

### Added

- *(web)* arm swipes halfway and click on drop
- *(web)* give slow swipes three tactile cues
- *(web)* add opt-in phone gesture feedback

### Fixed

- *(web)* fit gesture help on small phones
- *(web)* keep swiped rows out until refresh
- *(web)* space cues from actual pulse times

### Other

- *(web)* hold stream in routing popover test
- explain the half-row swipe and release
- *(web)* tap Queue routing on phones
- explain slow swipe feedback and timing
- *(web)* check contrast for both switches
- map gesture cues to phone haptics
- *(web)* cover first-touch haptic feedback

## [1.13.0](https://github.com/OttoOps/inspan/compare/v1.12.2...v1.13.0) - 2026-12-23

### Added

- *(web)* close phone sheets on handle taps
- *(web)* preview and undo Triage swipes
- *(web)* slide between phone views by touch

### Fixed

- *(web)* pin swipe launches to the chosen issue
- *(web)* keep Queue tiles scrollable on phones
- *(web)* keep the newest swipe Undo visible
- *(web)* require parallel two-finger drags
- *(web)* check finger position at release
- *(web)* keep the search handle still on input
- *(web)* keep focus on the active phone view
- *(web)* keep expanded cards when paging back

### Other

- *(web)* show touch gestures in phone help

## [1.12.1](https://github.com/OttoOps/inspan/compare/v1.12.0...v1.12.1) - 2026-12-23

### Fixed

- launch Sidepull by name (ADR 0112)
- default Sidepull to two CPU threads
- *(board)* level tools beside question threads
- *(board)* stack PR status above jump targets
- *(board)* align cards and keep controls visible

### Other

- cover repair of pinned Sidepull workers

## [1.12.0](https://github.com/OttoOps/inspan/compare/v1.11.0...v1.12.0) - 2026-12-23

### Added

- *(activity)* tell the last hour in lanes

### Fixed

- *(board)* clarify one-time exception review
- *(board)* preserve spaces in copied commands
- *(board)* wrap and copy inspector commands
- *(shell)* ignore hover from a sliding strip
- *(settings)* name the server a repair is for
- *(unridden)* pin the Python runtime separately
- *(unridden)* delete the unused update runtime
- *(components)* always show Local needs repair
- *(unridden)* repair workers that fail checks

### Other

- match 0.6.1 to its old repository name
- say which releases the old check blocked
- record the split Sidepull release checks
- check Sidepull against the linked runtime
- update a changed worker from its own pins
- say when an update rebuilds Python
- repair a changed worker from its own pins
- record separate Python pins in ADR 0110
- expect no prepared route without linking

## [1.11.0](https://github.com/OttoOps/inspan/compare/v1.10.0...v1.11.0) - 2026-12-23

### Added

- *(triage)* say what covers a sorted report
- *(queue)* fold an empty queue to one line
- *(triage)* list where sorted reports went
- *(dispatch)* refine calm queue, stalls and fit
- *(dispatch)* surface live work on calm boards

### Fixed

- *(triage)* name an unlinked ticket once
- *(dispatch)* recount held and grouped work
- *(dispatch)* keep one status, count tickets once

## [1.10.0](https://github.com/OttoOps/inspan/compare/v1.9.2...v1.10.0) - 2026-12-23

### Added

- let owners time or cancel a restart
- offer Drawbar with separate host consent
- wait for Local before finishing an update
- stage a pinned worker beside live Local
- show component versions and check releases
- *(inspector)* show what a ticket needs next

### Fixed

- check staged workers against the host probe
- report a missing Inspan installation
- protect pending Local health checks
- verify managed Inspan release identity
- keep Local starting through pair validation
- *(inspector)* count open PRs of finished workers
- *(needs)* keep phone row facts apart

### Other

- explain component updates and recovery
- prepare and gate paired Sidepull upgrades
- compile one Sidepull release manifest
- exercise live and deferred pair cutovers
- prove offline staging and worker identity
- propose component ownership in ADR 0109
- pin component replay and recovery criteria
- reproduce the Sidepull upgrade gap

## [1.9.2](https://github.com/OttoOps/inspan/compare/v1.9.1...v1.9.2) - 2026-12-23

### Fixed

- *(queue)* keep mobile count labels on one line

## [1.9.1](https://github.com/OttoOps/inspan/compare/v1.9.0...v1.9.1) - 2026-12-23

### Fixed

- *(board)* slide the inspector in from every row

## [1.9.0](https://github.com/OttoOps/inspan/compare/v1.8.0...v1.9.0) - 2026-12-23

### Added

- *(queue)* explain what holds flow slots
- *(flow)* report the idle limit in capacity

## [1.8.0](https://github.com/OttoOps/inspan/compare/v1.7.0...v1.8.0) - 2026-12-23

### Added

- *(triage)* judge a report at a glance
- *(board)* pair notice and section exits
- *(board)* pair menu and popover exits
- *(board)* pair phone sheet exits
- *(board)* pair dialog exits
- *(board)* let board layers leave with motion
- *(settings)* set the idle release limit
- *(flow)* release slots of long-idle tickets

### Fixed

- *(triage)* show only due asks and open PRs
- *(board)* hold drawers steady around exits

### Other

- *(triage)* wait for motion before measuring
- list every open and close pair
- *(board)* cover every open and close pair
- describe when idle tickets free slots

## [1.7.0](https://github.com/OttoOps/inspan/compare/v1.6.0...v1.7.0) - 2026-12-22

### Added

- *(queue)* show what holds each flow slot

### Fixed

- address HeyDeer findings on the queue

### Other

- hold done notices open while measured
- stop three browser tests from racing

## [1.6.0](https://github.com/OttoOps/inspan/compare/v1.5.1...v1.6.0) - 2026-12-22

### Added

- *(board)* slide drawers back out on close

## [1.5.1](https://github.com/OttoOps/inspan/compare/v1.5.0...v1.5.1) - 2026-12-22

### Fixed

- *(board)* settle Needs you in one move
- *(board)* keep inspector answers in the card

## [1.5.0](https://github.com/OttoOps/inspan/compare/v1.4.0...v1.5.0) - 2026-12-22

### Added

- *(models)* report each pool member's state
- *(settings)* line launch models up, say less
- *(settings)* answer-first launch models
- *(board)* preview what Plan work will start

### Fixed

- *(settings)* count the jobs that can run
- *(plan)* keep stack holds on closed issues
- *(board)* show both picks and where lists go on

### Other

- describe the new planner

## [1.4.0](https://github.com/OttoOps/inspan/compare/v1.3.0...v1.4.0) - 2026-12-22

### Added

- *(board)* offer auto-updates once

### Fixed

- *(flow)* count only flow tickets in flow slots
- *(board)* need update checks for the offer

### Other

- describe the automatic updates offer

## [1.3.0](https://github.com/OttoOps/inspan/compare/v1.2.0...v1.3.0) - 2026-12-22

### Added

- *(board)* show code and quotes in full messages
- *(board)* redesign full message reading room

### Fixed

- *(board)* wrap long code lines on phones
- *(board)* keep Full message's answers in view

### Other

- speed up release builds (ADR-0106)
- measure done notices once they settle
- compare settled sizes in whole pixels
- describe the new full message dialog

## [1.2.0](https://github.com/OttoOps/inspan/compare/v1.1.0...v1.2.0) - 2026-12-22

### Added

- split blockers from decisions in slots
- name each view beside its keys
- ask Merge early while checks still run
- trace live ticket changes across Dispatch
- shorten update and done notices
- group shortcuts by what they do
- lead the slots panel with room left
- grow menus from what opened them
- give the light theme its own depth
- ask each row's real question
- show report facts and Ask cost at launch
- say what a quiet board is doing
- lead a ticket's drawer with its decision
- show what a launch will do before it runs
- color each slot cell by its ticket
- put the phone board within thumb reach
- trace flow slots and issue dependencies
- *(triage)* sort reports at mail speed
- *(activity)* tell activity as a time story
- *(board)* set one ink system for type and state
- *(board)* dense ticket rows with a journey
- step the next decision into place
- show the evidence on each decision

### Fixed

- *(phone)* keep Glance's question whole at 640px
- keep popovers on screen as they grow
- *(web)* darken quiet Triage text on tints
- *(web)* outline the key hint on Launch
- *(web)* fit long verdicts in Up next rows
- say a ticket's span without cutting it off
- raise light and custom theme contrast
- *(menu)* place menus by their full size
- keep the PR link off a row's Merge button
- *(web)* fit issue rows in a narrow dock
- say what a filter hides in every pane offline
- keep drawer buttons put as its head grows
- *(web)* clip a shut story's hidden marks
- say what a filter hides while offline
- ask the card's own question in its drawer
- hold the drawer still when a card leaves
- open Launch with a draft and no flow
- keep a draft pull request grey on a decision
- *(triage)* keep faded facts off row actions
- *(phone)* fit the section sheet when short
- *(phone)* stop side scroll as sections slide
- *(queue)* hold the lead still on first read
- *(needs)* keep a card in place after Undo
- *(prs)* keep View decision clear of the PR link
- *(triage)* raise contrast of the Launch key
- *(triage)* keep row actions under the pointer
- count one hidden decision in the singular
- focus Search when a filter hides a card
- raise low contrast in Triage and Activity
- *(triage)* show row actions that hold the focus
- *(triage)* act on the row a press started on
- hold row heights after story toggles
- reserve space for held phone updates
- raise stalled issue label contrast
- hold phone decisions clear of notices
- keep Workspace Launch neutral
- fit answers on short desktop screens
- mark a failing pull request red in text
- show a blocker's place in red
- say how long a ticket's stage took
- mark a break only when the board was quiet
- tell open pull requests from running ones
- say how long a ticket has been silent
- keep amber off the phone's Launch
- age a gated pull request by its wait
- fit every initiative under six decisions
- teach each mark where its count shows
- slim the filter pills on touch
- tighten Activity rows and lead with trouble
- *(pools)* move a limited thread only once

### Other

- measure the board once it settles
- skip clipped words, ask while checks run
- probe the slots panel and drawer
- say issues left on a decision
- clearer Launch input and one-off button
- say where a phone shows the version
- follow the shorter phone board
- keep phone rows to two lines
- follow the phone bar and sheets
- drop the boxes on a quiet board
- share the compact flow slot grid

## [1.1.0](https://github.com/OttoOps/inspan/compare/v1.0.0...v1.1.0) - 2026-12-22

### Added

- require provenance for automatic updates
- install new releases automatically

### Fixed

- *(flow)* check renamed slugs at launch and join

### Other

- describe automatic updates

## [1.0.0](https://github.com/OttoOps/inspan/compare/v0.132.1...v1.0.0) - 2026-12-22

### Added

- show the running version on the logo
- line up stopped initiatives with the rest
- keep Queue causes and references shown
- name the ticket and event in Activity
- keep Triage references and words shown
- keep a pull request's issue and age shown
- keep key facts on issue rows at rest
- fold idle filters and calm shared chrome
- keep Queue to the next step and its limits
- lead Activity rows with what happened
- quiet initiative rows until they are read
- quiet pull request rows until they are read
- quiet issue rows until they are read
- draw time since a worker last reported
- show which way a state changed
- show Triage filing details on demand
- grow the inspector out of its row
- add shared springs and quiet detail lines
- reveal offscreen investigations by count
- distinguish parent issues from merge gates
- align decisions with their issue links
- pair initiative progress with ticket counts
- pair investigations with project progress
- keep handoffs and outcomes on one line
- show the actual review tradeoffs
- lift urgent PRs across projects
- pair inspector choices and outcomes
- distinguish worker and ticket controls
- reveal dependency forms on demand
- separate work stages from commands
- distinguish readiness from capacity
- lead empty panes to the next action
- put setup actions on the idle queue
- distinguish board filters from status
- link evidence and clarify Ask first
- measure only completed work in each bar
- show when flow slots fill and release
- show what each decision will do
- show decisions trading places on phones
- trace a ticket across Dispatch on focus
- show each dependency once with its action
- put the next decision beside each run
- keep progress beside project status
- align quiet projects and ticket counts
- show handoffs and choices in activity
- group common waits beside dependencies
- pair issue status with scoped actions
- separate building workers from PRs
- put progress on investigation rows
- put the reason beside each decision
- show queue limits beside dependencies
- distinguish similar reports in triage
- pair activity with impact and decisions

### Fixed

- keep the version button inside the header
- name each PR state and time each ring
- tint and fit a new Needs you card
- color the phone's decision count amber
- wrap issue decision links in narrow panes
- release a list hold when its scrollbar moves
- hold Triage rows still in wide fonts
- align blocked and active project rows
- center the empty inbox within its viewport
- keep paired options that fit on one row
- reveal decisions when arrivals are held
- skip redundant single ticket counters
- lead active PRs with a lone troubled group
- scope finished issue labels by repo
- unify project and inspector progress
- keep project rules on the trailing edge
- show a shared project wait once
- reconcile project bars with live totals
- steady queue controls on first read
- fit decision jumps and open stalled work
- keep project context on compact views
- keep answers in reach at high zoom

### Other

- say which facts a row always shows
- give every board signal one meaning
- fix the initial card in header tap check
- make board totals direct navigation
- retry the Rust toolchain download

## [0.132.1](https://github.com/OttoOps/inspan/compare/v0.132.0...v0.132.1) - 2026-12-22

### Fixed

- keep the phone's section tabs at the bottom
- keep the colon in a short name's port

### Other

- remove the fallback to a Mac release build

## [0.132.0](https://github.com/OttoOps/inspan/compare/v0.131.0...v0.132.0) - 2026-12-22

### Added

- *(unridden)* run linked worker without Python

### Fixed

- *(ci)* pass a release its Mac build rescued
- *(unridden)* read rewritten linked records
- *(unridden)* recheck live server before a stop
- *(unridden)* keep linked records readable

### Other

- compile for macOS on Linux
- *(adr)* renumber linked worker ADR to 0102
- *(unridden)* keep the server in Glance tests
- *(unridden)* say when a repair works offline
- *(unridden)* restart linked on prepared off
- *(unridden)* check worker pins with SHA256SUMS
- *(unridden)* add ADR 0101 and update docs

## [0.131.0](https://github.com/OttoOps/inspan/compare/v0.130.1...v0.131.0) - 2026-12-22

### Added

- *(board)* quiet the top bar and dialogs
- *(board)* lead Dispatch with what is stuck
- *(board)* open Activity with what changed
- *(board)* lead Queue with what can start
- *(board)* lead Triage with what is new
- *(board)* share short names, leads and motion
- *(board)* judge board text in the background
- give each project one status in every view

### Fixed

- count every launch in the board log

### Other

- replay a board and watch what moves
- describe the quieter board
- exempt Dependabot PRs from AI review

## [0.130.1](https://github.com/OttoOps/inspan/compare/v0.130.0...v0.130.1) - 2026-12-21

### Fixed

- *(pools)* fork a move from the stopped run

### Other

- wait for the refused worker to exit
- build releases on main before their tag

## [0.130.0](https://github.com/OttoOps/inspan/compare/v0.129.1...v0.130.0) - 2026-12-21

### Added

- [**breaking**] stop publishing Intel Mac builds
- *(board)* shorten the update confirmation

### Fixed

- *(ci)* recognize Copilot failure notices

### Other

- split browser tests over six shards
- lint and test in parallel jobs
- build one release target on most PRs

## [0.129.1](https://github.com/OttoOps/inspan/compare/v0.129.0...v0.129.1) - 2026-12-21

### Fixed

- *(ci)* preserve Copilot verdicts on retry
- keep row navigation on the open project
- avoid repeating work in Glance details
- explain projects in place on Glance
- keep Glance in view as status changes

## [0.129.0](https://github.com/OttoOps/inspan/compare/v0.128.0...v0.129.0) - 2026-12-21

### Added

- set Glance causes apart from running work
- simplify small and quiet Glance boards
- lead busy boards with one decision
- align live routes with work and quiet states
- show work affected by a recent merge
- surface changed work and new requests
- name recent changes and preserve context
- retain the title of an observed merge
- draw Glance from live project states
- compare Glance visits locally (ADR-0094)
- distill Glance dependencies with evidence
- *(issues)* route loose PRs by issue node

### Fixed

- call the local runtime Sidepull
- fetch the runtime source from its release
- fit requests on crowded Glance screens
- keep the first Glance request in view
- count stacked Glance prerequisites
- keep Glance stalls and workers in view
- distinguish workers on return to Glance
- distinguish ticket and worker activity
- match Glance taps to the painted route
- surface standalone work and snoozed asks
- preserve stall navigation and task context
- *(skills)* offer Jira map preview recovery
- *(board)* preserve Jira map unread reasons
- *(issues)* verify filings on retries and closes

### Other

- wire the pinned AI review gate (ADR 0097)
- evaluate all head reviews before fallback
- record the release asset source (ADR 0096)
- point worker check to Sidepull
- move Glance visit record to ADR-0095
- cover Glance causes and recall checks
- explain Glance and remembered visits

## [0.128.0](https://github.com/OttoOps/inspan/compare/v0.127.1...v0.128.0) - 2026-12-21

### Added

- *(issues)* key reports by GitHub node
- *(catalog)* type report fields in signatures

### Fixed

- *(unridden)* guard replaced file removal
- split owner-batched GitHub reads by App
- *(unridden)* report unlisted GPU settings
- keep target links on numbered merge gates
- scope PR merge gates to their repository
- *(board)* retain queued loose fix deliveries
- bind bulk flow writes to node id
- *(web)* give board flow reads a deadline
- keep most recently finished flow runs

### Other

- *(unridden)* unlock worker leases explicitly

## [0.127.1](https://github.com/OttoOps/inspan/compare/v0.127.0...v0.127.1) - 2026-12-21

### Other

- check Glance on phones and desktops

## [0.127.0](https://github.com/OttoOps/inspan/compare/v0.126.0...v0.127.0) - 2026-12-21

### Added

- explain Glance workers, waits and movement
- put action first in Glance decisions

### Fixed

- show every snoozed wait in Glance
- wrap Glance requests beneath the arrow
- fit Glance requests on narrow phones
- keep Glance decisions tied to evidence
- guard Glance quotes and clipped replies

## [0.126.0](https://github.com/OttoOps/inspan/compare/v0.125.1...v0.126.0) - 2026-12-21

### Added

- refresh release offers on push (ADR-0092)

### Fixed

- *(workflow)* pin PR leases and loose issues
- *(workflow)* require a confirmed PR watch
- align Glance count scope across widths
- refresh offer when reopening failed update
- *(unridden)* set Glimmer's measured Metal memory

### Other

- announce releases with OIDC (ADR-0092)
- *(unridden)* tighten Glimmer check wording
- *(unridden)* note unmeasured CUDA 12 inference
- *(unridden)* record Glimmer CUDA 12 installs

## [0.125.1](https://github.com/OttoOps/inspan/compare/v0.125.0...v0.125.1) - 2026-12-21

### Fixed

- open initiatives from Glance rings

## [0.125.0](https://github.com/OttoOps/inspan/compare/v0.124.0...v0.125.0) - 2026-12-21

### Added

- list ticketless initiatives with queued work

### Fixed

- share live initiative status across Glance
- share the phone dashboard with desktop Glance
- keep phone Glance status and events in sync

## [0.124.0](https://github.com/OttoOps/inspan/compare/v0.123.0...v0.124.0) - 2026-12-20

### Added

- explain how default follows the layout
- find active themes from their previews
- compare light and dark board palettes
- simplify theme choices and import scope

### Fixed

- reuse unchanged theme palettes
- expire obsolete theme undo actions
- keep theme changes clear and reversible

### Other

- stabilize TypeSafe logs and usage counts

## [0.123.0](https://github.com/OttoOps/inspan/compare/v0.122.0...v0.123.0) - 2026-12-20

### Added

- build a live phone Glance dashboard

### Other

- let graph focus scroll before Shift+F10

## [0.122.0](https://github.com/OttoOps/inspan/compare/v0.121.0...v0.122.0) - 2026-12-20

### Added

- explain Flow limits and nudge pauses
- simplify model choices and related settings
- group secondary settings by task

### Fixed

- flag errors in closed launch overrides
- reveal linked settings from the queue

### Other

- align settings guidance and queue labels

## [0.121.0](https://github.com/OttoOps/inspan/compare/v0.120.0...v0.121.0) - 2026-12-20

### Added

- surface owner approvals to loose threads
- approve one action on the board

### Fixed

- show exceptions on the waiting ticket
- preserve layouts and focus in Glance

### Other

- keep old requests off a new ticket
- verify the exact action and review labels
- revoke approval while checking the push
- guide one-time approvals (ADR 0093)

## [0.120.0](https://github.com/OttoOps/inspan/compare/v0.119.0...v0.120.0) - 2026-12-20

### Added

- surface Glance on Dispatch and phones
- open settings with a focused overview

### Fixed

- clarify shared settings and pairing
- let Glance asks grow into spare room
- keep taller phone done notices off the card

### Other

- release stale run previews in order
- wait for the requested run preview
- pin fonts in run overflow fixtures
- load labels before Preview run clicks
- prove palette hover changes selection
- move the pointer to the active palette
- record final Glance runs and wording
- record Glance load evidence and guide
- verify Glance under a realistic load
- check fixtures outside the source tree
- check the board by its inputs (ADR 0092)
- accept a dated wake time in Glance
- time Glance snoozes from the test's start

## [0.119.0](https://github.com/OttoOps/inspan/compare/v0.118.0...v0.119.0) - 2026-12-20

### Added

- clarify shared choices on paired devices
- preview Flow limits and upstream examples
- keep one model editor open on phones
- adapt model controls to small screens
- show active themes and link import tools
- surface pool use and availability
- make worker workflows scannable
- clarify model choices and setting scope
- group and search board settings
- default unset desktop layouts to Glance

### Fixed

- make shared settings and limits explicit
- release archive locks before dispatch
- refit the notice gap on phone rotation
- restore the nightly chaos fuzz target

### Other

- explain settings search and save behavior
- add ADR 0091 for the Glance default
- check both sides of the sandbox cap
- keep one listener across T3 restarts
- explain the browser test boundaries
- measure rotation after a layout pass
- control idle and undo windows in the board
- set private modes on launch fixtures
- control TypeSafe queue admission and expiry
- advance long board timers in Playwright
- balance Playwright across both viewports
- isolate concurrent TypeSafe deadlines
- track PR identity in chaos replays
- reserve ports across service restarts
- freeze row timestamps during live updates
- model verified PR report replays

## [0.118.0](https://github.com/OttoOps/inspan/compare/v0.117.0...v0.118.0) - 2026-12-20

### Added

- show each initiative's latest milestone
- *(board)* explain ambiguous waits via provider
- reach all issues and PRs from Glance

### Fixed

- *(board)* keep done notice off the next card
- reconcile workers and verify weights in place
- recover device changes during repair
- recheck the active quant on runtime reuse
- recheck Unridden devices before launch

## [0.117.0](https://github.com/OttoOps/inspan/compare/v0.116.0...v0.117.0) - 2026-12-20

### Added

- ship Unridden 0.6.1 and Glimmer (ADR 0089)
- link prepared Unridden activity (ADR 0085)
- compile fixed local rubrics per worker
- open Glance initiative details in place

### Fixed

- check the selected GPU during activation
- give Glimmer room to tokenize long inputs
- distinguish active work in prepared labels
- relabel prepared activity when the day turns
- bind activity keys to native runtime

### Other

- clarify when Activity waits for the worker
- record Glimmer setup and release checks
- pin Unridden to the v0.6.0 release tag
- point ADR 0088 at renumbered ADR 0087
- renumber the rubric ADRs to 0087 and 0088
- supersede the Unridden checkout step
- renumber the rubric ADR to 0086
- pin published Unridden Rust crate
- pin the completed Unridden Rust port
- show how to verify native prefix reuse
- verify prepared activity without a socket
- cover Glance initiative details end to end

## [0.116.0](https://github.com/OttoOps/inspan/compare/v0.115.0...v0.116.0) - 2026-12-20

### Added

- summarize the last hour of movement in Glance
- *(web)* show activity phase on Glance rows

## [0.115.0](https://github.com/OttoOps/inspan/compare/v0.114.0...v0.115.0) - 2026-12-20

### Added

- give Glance initiatives one scannable row each

### Fixed

- *(board)* wait for loose fix worktree readiness
- *(board)* keep next Needs you card in view
- keep Glance facts and ask numbers whole

## [0.114.0](https://github.com/OttoOps/inspan/compare/v0.113.0...v0.114.0) - 2026-12-19

### Added

- *(unridden)* select model quant by hardware
- add a Glance Dispatch preset

### Fixed

- keep the older kept layout on a refused write
- compare the run with a dated pick directly

### Other

- tighten ADR 0086 wording

## [0.113.0](https://github.com/OttoOps/inspan/compare/v0.112.0...v0.113.0) - 2026-12-19

### Added

- show the split plan on the board
- resolve and store a ticket's split plan

### Fixed

- show ignored config warnings in the plan
- set blind in map refresh test graph

### Other

- cover moved-plan owner and linked profile
- keep the fake T3 server's owner lock
- drive voice rejections through the router
- cover user config and repeated warnings
- describe wf.split and the board's plan
- *(skills)* resolve and report the split plan

## [0.112.0](https://github.com/OttoOps/inspan/compare/v0.111.0...v0.112.0) - 2026-12-19

### Added

- *(launch)* suggest projects with Jev

### Fixed

- hold launches on incomplete Jira maps
- bind Jira Cloud sites to cloud ids (ADR 0085)
- record wakes a board adoption deletes
- record wakes a move or adoption drops
- tie outbox stamps to a link epoch
- drop stale outbox wakes after rejoin

### Other

- count builtin schemas in the size budget
- mark a rebased guard test cloud checked
- renumber the Jira Cloud ADR to 0085
- cover stale Discuss wakes on adoption

## [0.111.0](https://github.com/OttoOps/inspan/compare/v0.110.2...v0.111.0) - 2026-12-19

### Added

- *(review)* suggest duplicate findings with Jev
- expose bounded dispatch history
- *(board)* check ambiguous replies with Jev
- *(ask)* answer board questions locally
- support sharded Unridden models

### Fixed

- *(review)* bound the duplicate cache wait
- honor Dispatch pane sizes and reclaim space
- never replace a file when placing a model
- unify Dispatch decision counts
- stabilize collapsed ticket summaries

### Other

- renumber the duplicates ADR to 0084
- *(review)* document duplicate suggestions
- renumber the Ask ADR to 0083
- drop a parenthetical in ADR 0082
- keep ADR 0081 immutable, see ADR-0082
- note shard pins change the API ID

## [0.110.2](https://github.com/OttoOps/inspan/compare/v0.110.1...v0.110.2) - 2026-12-18

### Fixed

- show stale-root map children as waiting
- reject stale Jira map roots
- read plain Jira directives in task items
- *(board)* harden loose PR review and stack usage
- *(board)* serialize loose PR slot updates in SQLite
- *(board)* enforce atomic loose PR state and cap
- *(board)* tighten loose PR launch recovery
- *(board)* close loose PR recovery and ref gaps
- *(board)* harden loose PR fix launch and layout
- *(board)* make loose PR cards actionable

### Other

- shard e2e suite across four jobs
- prove a one-paste Jira map run

## [0.110.1](https://github.com/OttoOps/inspan/compare/v0.110.0...v0.110.1) - 2026-12-18

### Fixed

- *(flow)* hold issues with open PRs

### Other

- record Unridden clean-install checks

## [0.110.0](https://github.com/OttoOps/inspan/compare/v0.109.0...v0.110.0) - 2026-12-18

### Added

- report a Jira map run to its watcher

### Fixed

- keep review-round commits out of changelog
- *(board)* backfill missing activity labels
- harden map watcher routing, accounting and dedup

## [0.109.0](https://github.com/OttoOps/inspan/compare/v0.108.0...v0.109.0) - 2026-12-18

### Added

- run Unridden 0.5.0 on Apple Silicon Macs
- recover Jira map runs across a restart
- *(web)* set up Local (Unridden) in Settings
- list Unridden downloads and cancel by job

### Fixed

- keep the exit watch on unreadable /proc
- launch the socket on the resolved path
- check the launch spec's pins and real path
- check ACLs on the socket path and pins
- refuse foreign runtimes and inherited ACLs
- harden macOS launch and drain checks
- address PR review findings on recovery
- close round-5 map launch and bind races
- close round-4 map launch and card races
- close round-3 map recovery and reauth races
- close round-2 map recovery race conditions
- harden map run launch guards and recovery

### Other

- cover Local on Apple Silicon Macs
- set up Local (Unridden) from Settings

## [0.108.0](https://github.com/OttoOps/inspan/compare/v0.107.0...v0.108.0) - 2026-12-18

### Added

- refresh Jira map runs in the background

### Fixed

- check rev before parsing model overrides
- enforce agent PR authorship

### Other

- isolate worker contention from timeout
- *(deps)* consolidate six Dependabot updates

## [0.107.0](https://github.com/OttoOps/inspan/compare/v0.106.0...v0.107.0) - 2026-12-18

### Added

- offer a Jira map run from Launch
- run board decisions on the Unridden worker
- *(web)* turn New issues into Triage

### Fixed

- preserve Jira site case and routing checks
- bind card map url and cap recheck timeout
- harden Jira map timeouts and card preview
- bind exact project ids and preview deadlines
- harden Jira map routing and spent-card reads
- address Jira map launch review findings
- key Unridden activity labels by weights
- trust temp folders and lease only when held
- guard Unridden temp folders and lease drain
- hold Unridden launch folders and lock open
- lock, limit and drain the Unridden worker
- harden Unridden worker stop, logs and answers
- *(web)* seed landed dismissed ids on batch done
- *(web)* prevent scroll jump on focus recovery
- *(web)* node-aware restore and triage alert cap
- *(web)* exclude launching rows from batch dismiss
- *(web)* seal launch lock and live store
- *(web)* harden retry, preflight, and resend
- *(web)* keep relaunch guards on retry and resend
- *(web)* harden relaunch, holds, and triage state
- *(web)* address triage review findings

### Other

- document Jira map offers and ADR 0078
- widen the Unridden busy window
- retry a busy copied binary in the cli test
- say activity labeling asks Unridden
- note the /proc fallback in ADR 0077
- note Unridden temp folder and log rules
- note Unridden entry points and temp rules
- note the inherited Unridden worker lock
- note the Unridden worker lock and memory
- update Unridden worker supervision notes
- document running the Unridden worker

## [0.106.0](https://github.com/OttoOps/inspan/compare/v0.105.0...v0.106.0) - 2026-12-18

### Added

- *(board)* label ticket activity with Jev

## [0.105.0](https://github.com/OttoOps/inspan/compare/v0.104.0...v0.105.0) - 2026-12-18

### Added

- show Jira map runs on the board

### Fixed

- show decisions on skipped map children
- sync skills before the update restart
- ignore the release stamp in skills drift

### Other

- show Jira map runs in the run list
- say skills drift ignores the release stamp

## [0.104.0](https://github.com/OttoOps/inspan/compare/v0.103.0...v0.104.0) - 2026-12-17

### Added

- *(web)* mark instances that cannot launch
- mark launch eligibility in /api/models
- install a pinned Unridden runtime and weights
- *(web)* count and filter New issues by disposition

### Fixed

- tighten Unridden record, runtime and link checks

### Other

- say why an instance cannot launch
- note Unridden link and runtime checks
- document the Unridden install

## [0.103.0](https://github.com/OttoOps/inspan/compare/v0.102.0...v0.103.0) - 2026-12-17

### Added

- start a Jira map run

### Fixed

- *(web)* keep earlier launch rows on a new launch
- *(launch)* keep resolve and slot on settled lines

### Other

- say a new launch keeps earlier open lines

## [0.102.0](https://github.com/OttoOps/inspan/compare/v0.101.0...v0.102.0) - 2026-12-17

### Added

- *(issues)* derive a triage disposition per report
- *(config)* add a board decision provider

### Fixed

- *(web)* hold reload for unapplied Plan work picks
- *(web)* keep hidden edits held, free searches
- *(web)* hold reload for any shown edited field
- *(web)* judge held fields by the user's edits
- *(web)* hold auto-reload for typed text and retry
- *(web)* reload the board after an update
- *(web)* release Needs you hold on pointer exit
- *(issues)* close the PR bot's review findings
- *(issues)* return reports, route held sub-issues
- *(issues)* match flow and refresh by node id
- *(issues)* close round 2 triage review gaps
- *(issues)* close triage disposition review gaps

### Other

- say Plan work picks hold the reload
- *(web)* keep the Reload layout test from reloading
- say a hold ends when the field goes away
- say collapsed edits hold the reload
- note searches do not hold the reload
- say edited fields hold the reload
- list what holds the board's reload
- describe the board's automatic reload
- correct report return and recovery
- renumber the triage ADRs to 0074 and 0075
- return launched reports on end or reopen
- *(issues)* cover a skip whose next pass fails
- record the triage disposition lifecycle
- record the board decision provider

## [0.101.0](https://github.com/OttoOps/inspan/compare/v0.100.0...v0.101.0) - 2026-12-17

### Added

- *(web)* add this-launch-only model overrides
- preview a Jira map run
- edit launch models by repo and project

### Fixed

- *(web)* show held launches, drop stale refusals
- *(web)* hold dictated launches on project changes
- *(web)* hold dictated launches on any draft change
- *(web)* clear only the launch choices it sent
- *(web)* name unknown models and allow default effort
- *(web)* keep launch choices tied to their request
- read board links and launches in one snapshot
- refresh reserve warnings for launch overrides
- restore override warnings and read-only lists
- identify repository previews and rows
- expire cached launch efforts on upgrade
- keep effort with the chosen launch model
- keep repo drafts and name preview projects
- normalize GitHub badge lookup to HTTPS

### Other

- name project overrides in This launch only
- *(web)* count repo and project model writes
- *(web)* settle the queue scroll before its menu
- say the drawer explains a held launch
- scope the dictated launch hold
- describe this-launch-only launch models
- reduce heap use in TypeSafe budget test

## [0.100.0](https://github.com/OttoOps/inspan/compare/v0.99.0...v0.100.0) - 2026-12-17

### Added

- *(web)* name why each run member waits
- *(flow)* serve ticket and epic issue nodes
- expose launch model overrides in board API
- *(web)* preview epic or lane runs from Plan work
- build a Jira map's child and edge graph
- add typesafe.ask sandbox namespace
- add the typesafe.sandbox opt-in

### Fixed

- *(web)* read run member waits as the queue does
- keep a stale read's gaps in a map graph
- read Flow lines in Jira task lists
- keep whole lines when a cut ends a line
- keep old-shape answers out of request opens
- close map graph review round 3 findings
- close map graph review round 2 findings
- address map graph review findings

### Other

- describe Held, launching and stale waits
- explain Flow run member wait lines
- name the noformat rule for ADF code blocks
- tighten the Jira map graph docs
- document typesafe.ask and agent access

## [0.99.0](https://github.com/OttoOps/inspan/compare/v0.98.0...v0.99.0) - 2026-12-17

### Added

- *(web)* link each wait to its unblocking action
- search Jira for issues that name a map
- *(reconcile)* read reported issue state

### Fixed

- *(web)* keep Queue usable during flow reads
- let a connector report a later page failing
- check Jira search access after every page
- stop a Jira search when its CLI config moves
- page Jira searches by key, not offset
- name resent Jira search wakes in the skill
- end a Jira search only on an empty page
- *(reconcile)* read at most 20 repos per query
- *(reconcile)* read at most 50 repos per query
- *(reconcile)* bound the report read, oldest first
- *(reconcile)* require closedAt in an issue read

### Other

- trim the padded line count on macOS
- record the Jira backlink search
- tighten the reported issue read docs
- describe the reported issue state read

## [0.98.0](https://github.com/OttoOps/inspan/compare/v0.97.0...v0.98.0) - 2026-12-17

### Added

- *(flow)* explain each waiting queue item
- *(web)* lead Flow runs with open runs
- *(web)* plan issues from Queue's Plan work
- add the TypeSafe section to Settings
- add TypeSafe key routes for Settings
- override ticket and worker models per launch
- *(issues)* record reported issue GitHub state

### Fixed

- allow worker refreshes on the same issue
- keep worker rejoins on their own issue
- guard worker bindings and launch recovery
- verify ticket joins and pin retry identity
- match ticket reservations and retry safely
- verify launch identity and retry selections
- enforce model choices across ticket joins
- *(issues)* restore a filed issue only by node
- *(issues)* ignore reads from the filing second
- *(issues)* follow a read by node, not before filing
- *(issues)* apply reads only where they asked
- *(issues)* match reports by node and keep order
- *(issues)* tighten report identity and staleness

### Other

- document the TypeSafe key in Settings

## [0.97.0](https://github.com/OttoOps/inspan/compare/v0.96.0...v0.97.0) - 2026-12-17

### Added

- parse Jira Flow blocks and map references
- list a cancelled run's held issues
- *(web)* lead Queue with next, waiting and plan
- add opt-in TypeSafe Jev client and config

### Fixed

- *(web)* ignore launch cards under auto launch
- *(web)* rank offers first and mark non-paused holds
- *(web)* keep ask origins across Forward
- *(web)* budget run picks on the global room
- *(web)* pick next in the scheduler's run order
- *(web)* count slots the scheduler leaves free
- *(web)* lead with what the scheduler starts
- tighten TypeSafe sums and question paths
- mask free-form 422 paths, bound sums
- bound TypeSafe prep and allowlist error codes
- close TypeSafe leak and validation gaps
- harden TypeSafe masking, usage and checks
- *(web)* keep 44px quick icons by the bottleneck

### Other

- note auto launch retires launch cards
- keep the flow catalog within its budget
- list held in the wf.flow() signature
- document the TypeSafe client and ADR 0068

## [0.96.0](https://github.com/OttoOps/inspan/compare/v0.95.0...v0.96.0) - 2026-12-17

### Added

- read Jira through an agent connector

### Fixed

- need the Jira id for a numbered self link
- keep a peer's Jira wake on a stale send
- queue one Jira wake per request send
- queue Jira wakes with their request state
- retire stale Jira requests with their wakes
- persist Jira connector answers and requests

## [0.95.0](https://github.com/OttoOps/inspan/compare/v0.94.2...v0.95.0) - 2026-12-16

### Added

- read Jira tickets through configured access
- *(web)* add open-thread quick button to cards

### Fixed

- fail closed on Jira login and cache gaps

### Other

- scope Jira cache drops to the read's site

## [0.94.2](https://github.com/OttoOps/inspan/compare/v0.94.1...v0.94.2) - 2026-12-16

### Fixed

- *(board)* show latest attributed ticket activity
- *(board)* list PRs when counts are missing
- *(web)* sync undo bar to undoSecs window

## [0.94.1](https://github.com/OttoOps/inspan/compare/v0.94.0...v0.94.1) - 2026-12-15

### Fixed

- honor watcher limits and peer snoozes
- release merge leases before handoff delivery
- recheck escalation and wake eligibility
- guard repeated closes and stale escalations
- scope retries and guard escalation enqueue
- recheck handoff routes under dispatch locks
- guard dispatch per recipient and retry wakes
- coordinate adoption with wake dispatch
- route handoffs to the adopting parent
- *(board)* retire claimed closing PR rows
- guard approvals during adoption and retry
- keep gate and forge decisions consistent
- preserve merge ownership across adoption
- guard recovered decisions through delivery
- bind merge recovery to the approved PR
- keep merge answer approval across restart
- *(flow)* guard alias and cache publication
- *(flow)* reject renamed duplicate reads
- *(flow)* reject conflicting repository reads
- *(flow)* guard sibling reads and renamed repos
- *(flow)* bind cursors to repository and PR IDs
- preserve flow retries and known paths
- recheck flow slots and missing issues
- recheck previewing cards before flow picks
- respect flow shutdown and partial errors
- guard launches and retries on issue refresh
- keep issue paths current across flow picks
- refresh issue paths before flow launches
- *(board)* verify launches and archive retries
- *(themes)* archive cancelled session launches
- keep buttons on multiline refusal cards
- *(board)* let resends survive failed notes
- *(store)* bind scratch picks atomically
- *(board)* bind scratch picks before briefing
- *(board)* detach triage and resolver launches

### Other

- crash after moving a handoff and approval

## [0.94.0](https://github.com/OttoOps/inspan/compare/v0.93.1...v0.94.0) - 2026-12-15

### Added

- register Codex over stdio (ADR 0066)

### Fixed

- *(board)* read the thread on watcher reports
- bind T3 ownership to the process lifetime
- verify T3 server runtime ownership
- guard Codex setup and outbox delivery
- *(flow)* defer on unreadable live issue bodies
- *(flow)* defer a pick on failed conflict check
- *(flow)* preserve retry results and free keys
- *(reconcile)* decode pending threads without PRs

### Other

- *(flow)* expose retryable picks in the catalog

## [0.93.1](https://github.com/OttoOps/inspan/compare/v0.93.0...v0.93.1) - 2026-12-15

### Fixed

- *(flow)* recheck ticket evidence before writes
- *(flow)* bind ticket closes to the current join
- *(flow)* address round 4 review findings
- *(flow)* address round 3 review findings
- *(flow)* address round 2 review findings
- *(flow)* address round 1 review findings
- *(flow)* pin closed ticket placement to issue

## [0.93.0](https://github.com/OttoOps/inspan/compare/v0.92.3...v0.93.0) - 2026-12-15

### Added

- reconcile launches via request id status

### Fixed

- handle pickPanel named-instance edge cases
- *(themes)* cancel launch on delete race

## [0.92.3](https://github.com/OttoOps/inspan/compare/v0.92.2...v0.92.3) - 2026-12-15

### Fixed

- carry process identity across t3 env lookup
- parse proc stat bytes and keep pid errors
- reject exited process on env read

### Other

- *(platform)* wait for child exit with waitid
- *(pools)* wait for fake t3 server startup

## [0.92.2](https://github.com/OttoOps/inspan/compare/v0.92.1...v0.92.2) - 2026-12-15

### Fixed

- close pool avoid-family reviewer gaps
- read CLI slots from an uncapped route

### Other

- *(slots)* bound the slot skill scan

## [0.92.1](https://github.com/OttoOps/inspan/compare/v0.92.0...v0.92.1) - 2026-12-15

### Other

- move icon to assets for T3 project icon

## [0.92.0](https://github.com/OttoOps/inspan/compare/v0.91.2...v0.92.0) - 2026-12-15

### Added

- *(web)* add Tiers editor and Roles settings

### Fixed

- *(web)* preserve role keys and drafts on 409
- *(web)* guard active drafts and pending writes
- *(web)* harden tiers and roles editor states
- address tiers and roles review findings

## [0.91.2](https://github.com/OttoOps/inspan/compare/v0.91.1...v0.91.2) - 2026-12-15

### Fixed

- *(board)* close round 5 redaction findings
- *(board)* close round 4 redaction findings
- *(board)* close round 3 redaction findings
- *(board)* close redaction edge cases from review
- *(board)* harden snapshot redaction and cutoffs
- *(board)* redact agent replies across snapshot

### Other

- install e2e fonts with deps on Linux
- *(web)* pin e2e fonts for width-tuned specs

## [0.91.1](https://github.com/OttoOps/inspan/compare/v0.91.0...v0.91.1) - 2026-12-15

### Fixed

- tighten launch match and PR status node checks
- require transcript fields and follow truncated openers
- verify transcript provenance and scan stability
- harden moved-launch thread lookup and pagination
- reconcile moved launches and read context atomically
- check issue node on launch resend

## [0.91.0](https://github.com/OttoOps/inspan/compare/v0.90.1...v0.91.0) - 2026-12-15

### Added

- *(board)* expose roles and tiers settings API

### Fixed

- *(board)* align role view origin and rev checks
- *(web)* keep pins across scrollbars, scroll focus
- *(web)* reveal a focused control a held row cuts
- *(web)* repin freed rows in their own commit
- *(web)* keep held rows still when content wraps

### Other

- *(web)* drive ShortcutsDialog r chord timers

## [0.90.1](https://github.com/OttoOps/inspan/compare/v0.90.0...v0.90.1) - 2026-12-15

### Fixed

- *(web)* keep held lists and card controls still
- *(web)* recheck controls on pane exit
- *(web)* refit idle panes and reveal focus
- *(web)* preserve pane focus and filter geometry
- *(web)* hold PR filter counts with the rows
- *(web)* keep pane controls still on new rows

## [0.90.0](https://github.com/OttoOps/inspan/compare/v0.89.0...v0.90.0) - 2026-12-15

### Added

- add user role bindings and tier aliases

### Fixed

- keep bound role pool choices consistent
- apply role needs to bound pools and lists

### Other

- add ADR 0065 for role bindings and tiers

## [0.89.0](https://github.com/OttoOps/inspan/compare/v0.88.0...v0.89.0) - 2026-12-15

### Added

- add capability tags and role needs

### Fixed

- *(web)* name late drafts after an unanswered delete
- *(web)* claim a discard only when acknowledged
- *(web)* confirm Discard's delete by reading back
- *(web)* exact color match, plain Discard notes
- *(web)* match drafts by file, report late drafts
- *(web)* match exact colors and bound Discard
- *(web)* check the session before Discard deletes
- *(web)* close theme chat Apply and Discard gaps

### Other

- add ADR 0064 for role capability needs
- *(web)* trim chat requests in linear time
- *(web)* reuse resolved palettes in Apply's match

## [0.88.0](https://github.com/OttoOps/inspan/compare/v0.87.0...v0.88.0) - 2026-12-15

### Added

- add role catalog and wf.slot("role")
- *(web)* add a theme chat to Settings
- add wf.pickPanel for multi-seat panel picks
- *(web)* add the theme session client
- *(themes)* continue a theme ask across turns
- accept fallback lists on every model role

### Fixed

- *(web)* flush the Up next pin only on change
- *(web)* hold Initiatives during live updates
- *(web)* stop holding cards out of empty Needs you
- *(web)* release pane holds when the window blurs
- *(web)* keep the theme picker footer on one row
- *(web)* show held PRs in display order
- *(web)* hold PRs while the pane header has focus
- *(web)* key held PR rows by identity
- *(web)* keep PR stand-ins until the hold ends
- *(web)* hold PRs across controls and departures
- *(web)* keep the PRs hold through review cases
- *(web)* hold PRs in progress during live updates
- *(web)* show only whole rows in Initiatives
- restore three dropped catalog qualifiers
- trim catalog decls 4500 below raw JSON
- trim catalog decls below raw tool JSON
- trim wf.slot catalog text to fit the budget

### Other

- *(web)* retry the wheel once the dock refits
- add ADR 0063 for the repo role catalog
- describe the theme chat in Settings
- *(web)* cover the theme chat end to end
- say what does not hold Needs you
- *(web)* cover PRs in progress after a blur
- say pane holds end when the window blurs
- update the PRs in progress hold
- *(web)* prove PRs in progress keeps group order
- describe the PRs in progress live hold
- *(web)* cover the PRs in progress live hold
- *(web)* ignore sash hits in the row hit-test
- *(web)* step the window into the short band
- *(web)* size the short-window test from layout
- drop the Initiatives partial-row caveat

## [0.87.0](https://github.com/OttoOps/inspan/compare/v0.86.2...v0.87.0) - 2026-12-14

### Added

- avoid a set of model families
- *(sandbox)* add wf.skill lookup for any skill

### Fixed

- judge a lone reviewer like a chain entry
- *(sandbox)* check slot folders before T3 reads
- *(sandbox)* read wf.skill's caller once
- *(sandbox)* check wf.skill's caller first
- *(sandbox)* fail wf.skill on an unknown driver
- *(sandbox)* match wf.skill to the slot scan

### Other

- *(web)* tighten evidence checks per review
- plain wording in Dispatch evidence
- record the Dispatch e2e suite result
- name the Initiatives hold gap and budget
- *(web)* charge evidence slots as the board does
- mark partial Dispatch checks plainly
- *(web)* check answer controls and menu order
- match Dispatch evidence to what ships
- *(web)* run the evidence fixture's four workers
- *(web)* check exact Dispatch targets and answers
- refresh Dispatch guide, screenshots, DESIGN
- record Dispatch verification evidence
- *(web)* capture Dispatch evidence screenshots
- *(web)* check the row stays held until scroll
- say Issues holds while scrolled down
- *(web)* scroll Issues back before held rows land

## [0.86.2](https://github.com/OttoOps/inspan/compare/v0.86.1...v0.86.2) - 2026-12-14

### Fixed

- *(web)* restore card-sized Needs you tiles
- *(web)* pin Up next inside a short Needs pane

### Other

- hide foreign repo names, read-only bypass read
- check the owner and read-only token in audit
- tighten the ruleset audit wording
- fail the audit when a loop cannot read
- exit the audit on every failed read
- isolate gh config in the ruleset audit
- harden the ruleset audit snippet
- audit every repo the App can push to

## [0.86.1](https://github.com/OttoOps/inspan/compare/v0.86.0...v0.86.1) - 2026-12-13

### Fixed

- *(web)* shrink picked filters before the bar wraps

## [0.86.0](https://github.com/OttoOps/inspan/compare/v0.85.2...v0.86.0) - 2026-12-13

### Added

- *(web)* surface waiting decisions in Dispatch

### Fixed

- *(web)* fold the cap note before the bar wraps
- *(web)* keep shortcuts on the focused decision
- *(web)* rearm early pane expiration timers
- *(web)* fit decision rows in tablet layouts
- *(web)* release a queue after an early wake
- *(flow)* show a run member stalled on an open issue
- *(github)* gate the gh fallback on gh 2.106.1
- *(github)* find refused gh commands as cobra does
- *(github)* refuse nested aliases when list fails

### Other

- *(web)* clarify board navigation and controls

## [0.85.2](https://github.com/OttoOps/inspan/compare/v0.85.1...v0.85.2) - 2026-12-13

### Other

- support multi-reviewer and review-loop fallback

## [0.85.1](https://github.com/OttoOps/inspan/compare/v0.85.0...v0.85.1) - 2026-12-13

### Fixed

- *(flow)* keep a newer read of the same repo
- *(issues)* drop issue locks nobody holds
- *(flow)* keep a newer repo read on a late write
- *(flow)* drop expired repo reads from the cache
- *(flow)* start no fsmonitor daemon from git reads
- *(web)* keep theme search results while typing
- *(board)* card a ticket that closes on an open issue

### Other

- attribute anon by RssAnon, check pressure
- say what anon and memory.events count
- *(flow)* survive fixture cleanup without git
- read unit memory with memory.events
- *(flow)* isolate the fsmonitor fixture

## [0.85.0](https://github.com/OttoOps/inspan/compare/v0.84.2...v0.85.0) - 2026-12-13

### Added

- route gate-never merges to inspan-merger

### Fixed

- harden inspan-merger checks and CODEOWNERS
- *(ci)* fail survivors on a legacy lookup error
- *(ci)* seed survivors from the old workflow
- *(ci)* move mutants-nightly to a new path
- *(ci)* take the posted mode from the trigger
- *(ci)* post mutants/full from trusted code only
- *(web)* keep the dock still when status grows

### Other

- pin the retirement probe to v0.84.1
- check the old workflow by id
- retire the old mutants-nightly path
- close the mutants dispatch path, ADR 0061

## [0.84.2](https://github.com/OttoOps/inspan/compare/v0.84.1...v0.84.2) - 2026-12-13

### Fixed

- *(ci)* ignore ai-review-skip removed after add
- *(ci)* honor ai-review-skip only from a maintainer
- *(github)* refuse a word after a gh help topic
- *(github)* add gh's missing built-ins
- *(web)* say a card left while its ticket runs
- *(theme)* fall back when Open VSX finds nothing

### Other

- *(github)* test topics with an inline --repo
- *(github)* run gh reference with no alias list

## [0.84.1](https://github.com/OttoOps/inspan/compare/v0.84.0...v0.84.1) - 2026-12-13

### Fixed

- drop Workflows write from the agent App
- *(wf)* reset busy spell when run id changes

### Other

- *(flow)* cache PR file lists between scans
- qualify what a passing ai-review proves
- list the dispatch path, add workflow scope
- name the dispatch path the App leaves open
- *(board)* qualify when a run change resets

## [0.84.0](https://github.com/OttoOps/inspan/compare/v0.83.0...v0.84.0) - 2026-12-13

### Added

- *(wf)* let an ask carry a ready-when time

### Fixed

- *(web)* drop nav diamonds, unify card controls
- *(wf)* keep earlier blockers on a new blocker

### Other

- *(wf)* scope ready-when re-ask and digest claims

## [0.83.0](https://github.com/OttoOps/inspan/compare/v0.82.1...v0.83.0) - 2026-12-13

### Added

- *(web)* snooze Needs-you cards from the board

## [0.82.1](https://github.com/OttoOps/inspan/compare/v0.82.0...v0.82.1) - 2026-12-13

### Fixed

- *(web)* count waiting children in watcher status

## [0.82.0](https://github.com/OttoOps/inspan/compare/v0.81.0...v0.82.0) - 2026-12-13

### Added

- *(web)* refine Dispatch visual hierarchy
- *(web)* collapse Q&A on Needs-you cards
- *(board)* store and serve card snoozes

### Fixed

- *(web)* keep held watcher status and run live
- *(web)* hold one Issues snapshot per hold
- *(web)* freeze the held Issues layout
- *(web)* hold sub-epic blocks, back the gate chip
- *(web)* hold Issues rows, chip the nav diamond
- *(web)* word failing worker PRs, tighten audits
- *(web)* hold Issues groups and keep gate cues
- *(serve)* bound and log each shutdown phase

### Other

- note quiet counts and investigation marks
- *(web)* hold the Dispatch hierarchy in e2e

## [0.81.0](https://github.com/OttoOps/inspan/compare/v0.80.1...v0.81.0) - 2026-12-13

### Added

- *(web)* add a focused triage mode to Dispatch

### Other

- record Focus in the board guide and ADR 0059

## [0.80.1](https://github.com/OttoOps/inspan/compare/v0.80.0...v0.80.1) - 2026-12-13

### Fixed

- *(web)* keep phone tabs on one row at 320 px

## [0.80.0](https://github.com/OttoOps/inspan/compare/v0.79.0...v0.80.0) - 2026-12-13

### Added

- *(web)* put Dispatch decisions in reach on phones
- *(web)* move pane controls into the title bar
- *(web)* size Overview panes to their first rows

### Fixed

- *(web)* shrink search before the filter wraps
- *(web)* keep filter controls inside the viewport
- *(web)* wrap filter controls instead of overlapping
- *(web)* count the thread's gap out of answer room
- *(web)* hold answer room until the pointer moves
- *(web)* keep filter controls on one row
- *(web)* leave question threads out of answer room
- *(web)* hold Needs room only while it is in use
- *(web)* wrap the filter bar for a miss notice
- *(web)* reserve the wider fold label
- *(web)* let Needs you yield to its answers
- *(web)* fit Issues controls without a reserve
- *(web)* keep title-bar placement while folded
- *(web)* shrink long facets instead of wrapping
- *(web)* hold Issues title-bar controls still
- *(web)* keep focus on the title-bar new button
- *(web)* keep the Dispatch fallback in the dock
- *(web)* keep the filter bar on one line
- *(board)* let the Ask agent read flow runs
- *(web)* doubt a cut or conflicting PR target

### Other

- *(web)* log phone header geometry on CI
- *(web)* check Needs answers with a long title
- *(web)* wait for PR controls and dock to settle
- *(web)* check every first-row tile on Overview
- say Needs you yields first on short screens
- describe first-row sizing on Dispatch
- *(web)* cover the Overview at four viewports

## [0.79.0](https://github.com/OttoOps/inspan/compare/v0.78.0...v0.79.0) - 2026-12-12

### Added

- *(web)* use new signals in Needs investigation

### Fixed

- *(web)* list a stall only for its busy spell
- *(web)* time a stall from its current spell

## [0.78.0](https://github.com/OttoOps/inspan/compare/v0.77.0...v0.78.0) - 2026-12-12

### Added

- *(web)* name the decision target on tiles
- *(board)* add statusAt, readyWait, watch

## [0.77.0](https://github.com/OttoOps/inspan/compare/v0.76.0...v0.77.0) - 2026-12-12

### Added

- *(web)* wrap Needs you answers before hiding
- *(web)* quiet redundant pane badges and counts

### Fixed

- *(web)* hold the sending row still as Undo ends
- *(web)* refit answers on row and maximize change
- *(web)* cap the answer band by the Needs you room
- *(web)* cap answer height, hold the age width
- *(web)* keep Preview run beside a short answer

## [0.76.0](https://github.com/OttoOps/inspan/compare/v0.75.0...v0.76.0) - 2026-12-12

### Added

- *(web)* give each Dispatch pane one job

## [0.75.0](https://github.com/OttoOps/inspan/compare/v0.74.0...v0.75.0) - 2026-12-12

### Added

- *(web)* size Dispatch's Needs you pane to content
- *(web)* name capacity budgets in telemetry

### Fixed

- *(web)* hold the Needs you fit under modals
- *(web)* hold the Needs you fit under dialogs
- *(web)* fit Needs you by whole rows, guard shifts

## [0.74.0](https://github.com/OttoOps/inspan/compare/v0.73.0...v0.74.0) - 2026-12-12

### Added

- *(web)* fit Needs you tiles to pending asks

## [0.73.0](https://github.com/OttoOps/inspan/compare/v0.72.1...v0.73.0) - 2026-12-12

### Added

- *(web)* surface stalled work in Dispatch
- *(web)* fold secondary header actions into a menu
- *(board)* group blockers with the same cause

### Fixed

- *(board)* pair launch results with their entries
- *(board)* match launch results by canonical key
- *(board)* show a failed launch entry as typed
- *(board)* accept Jira keys in any case
- *(wf)* box the send future to bound its stack

### Other

- *(board)* describe Needs investigation
- *(skills)* pass cause on shared-failure blockers
- prototype Dispatch overview and triage

## [0.72.1](https://github.com/OttoOps/inspan/compare/v0.72.0...v0.72.1) - 2026-12-12

### Fixed

- *(themes)* fit each palette's colors only once

## [0.72.0](https://github.com/OttoOps/inspan/compare/v0.71.0...v0.72.0) - 2026-12-12

### Added

- *(wf)* require a short ask on blocker sends

### Fixed

- *(board)* cycle t in T3 Code's order
- *(web)* reload the board's pick on a refused import
- *(web)* retry a failed theme recovery read

### Other

- *(skills)* lead blockers with ask and options

## [0.71.0](https://github.com/OttoOps/inspan/compare/v0.70.0...v0.71.0) - 2026-12-11

### Added

- *(themes)* switch a pack's variants in place

### Fixed

- *(themes)* keep a lone pack palette's button
- *(themes)* keep the picker foot inside the picker
- *(themes)* reach a pack's palettes off the list
- *(themes)* switch a pack's slot from the full pack

### Other

- *(themes)* cover switching a pack's palettes

## [0.70.0](https://github.com/OttoOps/inspan/compare/v0.69.0...v0.70.0) - 2026-12-11

### Added

- *(web)* order theme picks and show refusals
- *(themes)* refuse theme picks older than the board's
- *(theme)* open Describe a change from Shift+D
- *(web)* select hex color fields whole on focus
- *(wf)* warn on gate answers over 24 chars

### Fixed

- *(web)* clear older load errors on recovery
- *(web)* drop errors of overtaken library loads
- *(web)* order library loads with recovery reads
- *(theme)* say why an early ask did not send

### Other

- record the AI Apply click as an exception
- *(web)* type over a new override unselected
- count five steps for a hand edit
- *(skills)* keep gate answers to 1-3 words

## [0.69.0](https://github.com/OttoOps/inspan/compare/v0.68.0...v0.69.0) - 2026-12-11

### Added

- *(themes)* save all palettes of an extension
- *(themes)* keep Open VSX pack identity on import

### Other

- tighten theming parity prose
- name the hand-edit parity gap
- *(web)* count six steps for a hand edit
- count the swatch path for hand edits
- *(web)* end theme timings on visible results
- name both theming parity gaps
- *(web)* count focus steps and split parity starts
- record theming parity with T3 Code
- *(web)* assert theme step counts against T3

## [0.68.0](https://github.com/OttoOps/inspan/compare/v0.67.0...v0.68.0) - 2026-12-11

### Added

- *(board)* show full answer text on hover, tap
- *(themes)* list themes in Settings > Themes
- *(web)* describe a theme change from the picker
- describe a theme change to the Ask agent

### Fixed

- *(themes)* reload after a failed save apply
- *(themes)* confirm a lossy import replace
- *(board)* skip only table rows, keep CRLF asks
- *(board)* point the PR pill at the ask's PR
- *(board)* keep reworded thread messages visible
- hold editor Save while a draft applies
- hold draft actions while the editor saves
- keep editor edits and recovered theme asks
- harden theme undo, discard and asks
- guard theme undo, discard and draft preview
- *(board)* show the blocker's ask in Your call

### Other

- *(board)* describe the Settings theme list
- *(themes)* cover the Settings theme list in e2e
- *(themes)* share the theme library store
- update board screenshots and social preview
- *(web)* size the +N chip test by the answer floor
- draft-only discard, undo versions, since
- describe a theme change and versioned picks

## [0.67.0](https://github.com/OttoOps/inspan/compare/v0.66.0...v0.67.0) - 2026-12-10

### Added

- *(board)* edit repo overrides in Settings
- *(board)* set and clear repo overrides

### Fixed

- *(board)* truncate Needs-you answers before +N
- *(board)* state the review extension's conditions
- *(board)* refuse a write raced by an outside edit
- *(board)* run delivery checks off async workers
- *(board)* catch outside edits in override revs
- *(board)* check delivery in the written snapshot
- *(board)* refuse malformed override keys
- *(board)* serialize delivery override checks
- *(board)* tighten repo override conflicts
- *(board)* harden repo override edits

### Other

- *(review)* explain the +2 review round extension

## [0.66.0](https://github.com/OttoOps/inspan/compare/v0.65.2...v0.66.0) - 2026-12-10

### Added

- *(web)* add Update now to the update popover
- *(board)* let agents read and propose themes
- *(web)* add theme import with live preview

### Fixed

- *(web)* keep update results until dismissed
- *(web)* retire attempts only on a new offer
- *(web)* retire finished update attempts
- *(web)* tell newer update attempts from stale ones
- *(web)* follow board updates through edge cases
- *(board)* match pill MRs by full repo and host
- *(board)* show a PR pill on Needs-you tiles
- keep all-repo lookups out of the miss cache
- recheck fork sources past a cached miss
- tighten the gh link's stop reasons
- stop agent gh where the App cannot route
- *(web)* drop stale import work after close
- *(board)* show unread usage as unknown, held
- *(pools)* report unread usage as unknown

### Other

- fix CI races in config_paths and voice
- *(pools)* fake the t3code server with bash

## [0.65.2](https://github.com/OttoOps/inspan/compare/v0.65.1...v0.65.2) - 2026-12-10

### Fixed

- *(board)* keep Needs-you answers on one row
- keep agent PRs on the App despite opt-out
- *(web)* stop panes pulling focus back mid-move

### Other

- *(web)* wait for the launch retry POST

## [0.65.1](https://github.com/OttoOps/inspan/compare/v0.65.0...v0.65.1) - 2026-12-10

### Fixed

- *(board)* release hold past clipped pane edge
- *(board)* keep focused toast in view on arrival
- *(board)* track toast repeats and late tab strips
- *(board)* keep toast stack clear of holds and tabs
- *(board)* show done toast top-right under top bar
- *(usage)* read usage for the default Claude instance

### Other

- place done toasts top-right in DESIGN

## [0.65.0](https://github.com/OttoOps/inspan/compare/v0.64.0...v0.65.0) - 2026-12-10

### Added

- *(board)* guard theme writes with a version
- *(web)* edit a theme by hand with live preview
- *(board)* run inspan update from the service
- warn when gh hosts.yml holds a token
- *(slots)* add per-repo overrides to user config

### Fixed

- *(web)* drop a themes list older than a save
- *(board)* honor HTTP precondition lists
- *(web)* reconcile late editor writes safely
- *(web)* let a stalled editor write be closed
- *(web)* hold the editor open while it writes
- *(web)* close editor gaps from review round 2
- *(web)* guard editor writes and close its gaps
- *(web)* keep focus in the editor after a refusal
- *(setup)* refuse only this repo's ambiguous skill
- *(board)* show top bottleneck as a tile badge
- *(setup)* check skills in repo overrides
- *(slots)* keep repo override data across cache
- *(slots)* key repo overrides by host and path

### Other

- describe editor guards and per-mode Undo
- describe the theme editor
- *(web)* cover the theme editor end to end
- keyring login and rulesets that hold the App
- list the slots repoOverrides carries
- narrow doctor's repo override labels
- name the host in repo override keys
- describe per-repo user overrides

## [0.64.0](https://github.com/OttoOps/inspan/compare/v0.63.0...v0.64.0) - 2026-12-10

### Added

- proxy Open VSX theme search and install

### Fixed

- *(board)* follow moved threads on escalate cards
- keep agent sessions off the personal login

### Other

- describe agents' stop at the personal login

## [0.63.0](https://github.com/OttoOps/inspan/compare/v0.62.2...v0.63.0) - 2026-12-10

### Added

- *(web)* add Appearance to Settings
- pick light and dark themes separately

### Fixed

- *(board)* mark replaced merge cards as moved
- refuse lone surrogates in theme names by field

### Other

- describe theme modes and split picks
- *(web)* cover modes and split picks end to end

## [0.62.2](https://github.com/OttoOps/inspan/compare/v0.62.1...v0.62.2) - 2026-12-10

### Other

- relicense from MIT to Apache-2.0

## [0.62.1](https://github.com/OttoOps/inspan/compare/v0.62.0...v0.62.1) - 2026-12-10

### Fixed

- *(web)* close More when its focused item goes
- *(web)* keep escalate answers keyed by option
- *(web)* show escalate cards with a live idle age
- *(web)* give the watch chip a gated color pair

### Other

- *(web)* expect Discuss on escalate menus

## [0.62.0](https://github.com/OttoOps/inspan/compare/v0.61.0...v0.62.0) - 2026-12-10

### Added

- *(web)* edit review args in Settings
- *(board)* add Discuss to Needs you cards
- *(web)* add theme picker with previews
- *(board)* return the replaced theme pick
- *(web)* import VS Code, base16 and T3 themes

### Fixed

- *(board)* match own held questions by id
- *(board)* show own question in a held pane
- *(web)* close picker on window blur
- *(board)* give idle escalations a human card

### Other

- describe the theme picker
- [**breaking**] drop reviewer provider instances
- run reviewers on main provider instances

## [0.61.0](https://github.com/OttoOps/inspan/compare/v0.60.1...v0.61.0) - 2026-12-10

### Added

- *(board)* let threads revive an answered card
- *(web)* set the reviewer model in Settings
- persist board themes and serve theme.css

### Fixed

- *(board)* retire escalate cards on recovery
- refuse to delete the picked theme
- snapshot theme clears, keep layout delete
- answer theme writes from one snapshot
- tighten theme pick, gate and rounding

### Other

- say when an escalation retires
- *(web)* build parity fixture once per run
- queue ai-review gate runs, don't cancel

## [0.60.1](https://github.com/OttoOps/inspan/compare/v0.60.0...v0.60.1) - 2026-12-09

### Fixed

- *(watcher)* skip nudges for limit-stopped runs
- *(watcher)* nudge a failed run on an asked card
- *(board)* keep a card open when a reply asks
- *(github-app)* judge frontmatter by parsed keys
- *(github-app)* screen Claude Code settings env
- *(github-app)* accept Git's git-gui--askpass

### Other

- snapshot the #867 limit-stop replay rows
- give Windows Claude fixtures launch args
- add HeyDeer as an ai-review reviewer

## [0.60.0](https://github.com/OttoOps/inspan/compare/v0.59.0...v0.60.0) - 2026-12-09

### Added

- *(web)* add role-based theme model and presets
- *(github-app)* check reviewer Git Bash on Windows

### Fixed

- *(web)* fit strip and bar grounds to the board
- *(web)* gate the workspace bar hover and strip
- *(web)* keep workspace drift and header inks
- *(web)* gate theme states and backdrops
- *(board)* read hidden flag in the lookup pool
- *(board)* skip hidden handler entries
- *(board)* cap lookups and prefer gio entry
- *(board)* prefer gtk-launch for desktop IDs
- *(board)* resolve desktop IDs as XDG does
- *(board)* address review of desktop open
- *(board)* open thread links in app on Linux/macOS
- *(github-app)* refuse Codex reviewers on Windows
- *(board)* lift done toast out of Needs you pane
- *(flow)* swap a retried launch's row atomically

### Other

- restore the Triple-Encoded Status Rule
- describe theme roles in DESIGN.md
- *(web)* apply each built-in theme in e2e
- *(web)* paint the board from theme roles
- relay fork reviews from a separate workflow
- relay fork PR reviews to the ai-review gate
- keep the mutants label dispatcher
- gate merges on a configurable ai-review
- *(adr)* make the PR reviewer a free choice
- review PRs with CodeRabbit again
- *(github-app)* record the Windows shell check
- *(adr)* refuse Codex reviewers on Windows
- tolerate broken pipe on credential stdin

## [0.59.0](https://github.com/OttoOps/inspan/compare/v0.58.2...v0.59.0) - 2026-12-09

### Added

- *(board)* move density and layout into Settings

### Fixed

- *(github-app)* keep judging merged Codex pins
- *(github-app)* require Codex pins in launch args
- *(board)* portal Needs you card menu, add reply icon

### Other

- *(adr)* keep merged Codex pins in ADR 0049
- allow a shell that skips stdin to exit
- *(adr)* take Codex pins from launch args only
- *(deps)* bump rquickjs 0.15 and rustls 0.23.48
- *(adr)* adopt a role-based theme model
- *(research)* fix OpenUI note per review round 3
- *(research)* fix OpenUI note per review round 2
- *(research)* fix OpenUI note per review
- *(research)* tighten OpenUI note wording
- *(research)* evaluate OpenUI for the board

## [0.58.2](https://github.com/OttoOps/inspan/compare/v0.58.1...v0.58.2) - 2026-12-09

### Fixed

- *(flow)* recheck a launch's node after preview
- *(github-app)* find shells on the provider's PATH
- *(github-app)* resolve the shell each probe runs
- *(github-app)* stop and fail closed on screening
- *(github-app)* check the shell an instance names
- *(github-app)* close reviewer startup-file gaps
- *(github-app)* keep shell startup files off reviewers
- *(board)* dock done toast below Needs you cards
- *(board)* keep long press and drafts in hold
- *(board)* hold Needs you cards still while in use

### Other

- Bump fancy-regex from 0.20.2 to 0.21.0
- Bump sha2 from 0.11.1 to 0.11.3
- Bump jiff from 1.0.3 to 1.1.0
- *(github-app)* document reviewer shell startup
- *(board)* rewrap the done toast at wider widths
- *(web)* await view-switch focus before blur
- *(board)* describe the Needs you hold
- *(board)* check Needs you cards hold still

## [0.58.1](https://github.com/OttoOps/inspan/compare/v0.58.0...v0.58.1) - 2026-12-09

### Fixed

- *(board)* dock the done toast at the screen foot
- *(board)* keep chips inside card slots
- *(board)* give Needs you cards equal height
- *(pr)* hold ready on unresolved review threads
- *(board)* resend a scratch brief after a restart
- *(flow)* node-match replacement launches

### Other

- *(flow)* read flow repos concurrently

## [0.58.0](https://github.com/OttoOps/inspan/compare/v0.57.0...v0.58.0) - 2026-12-08

### Added

- *(board)* force a fresh flow read on Refresh
- *(board)* icon-first row, card and toolbar actions

### Fixed

- *(worker)* resolve threads a pushed fix answers
- *(board)* let Needs you done notices fade
- *(flow)* pass config to the notices build
- *(flow)* keep raw epic reads for preview reuse
- *(flow)* share board scans with epic previews
- *(flow)* recheck joined scans and bound retries
- *(flow)* close scan cache races
- *(reviewer-env)* refuse Codex reviewers that drop env
- *(flow)* read GitHub outside the board lock
- *(flow)* node-match pending rows and previews
- *(flow)* keep stored watchers on a reused slug
- *(flow)* match board tickets by GitHub node id
- drop -H from the skill copy command
- copy skill links as links, not targets
- copy link targets and stop option parsing
- print a copy command when linking fails

### Other

- *(flow)* note epic previews reuse flow reads
- *(flow)* cache and coalesce flow_view scans
- *(research)* survey stable live card layouts
- *(adr)* judge a Codex reviewer by its shell env

## [0.57.0](https://github.com/OttoOps/inspan/compare/v0.56.0...v0.57.0) - 2026-12-08

### Added

- *(board)* icon-only controls with a labels pref
- *(board)* show ticket and worker model badges

### Fixed

- *(board)* follow an unconfirmed launch resolver
- fingerprint the managed policy, not mtime

## [0.56.0](https://github.com/OttoOps/inspan/compare/v0.55.0...v0.56.0) - 2026-12-08

### Added

- *(board)* split drawer deps into holding, suggested

### Fixed

- stop move offers for review threads
- *(slots)* keep worker side off reviewer filter

## [0.55.0](https://github.com/OttoOps/inspan/compare/v0.54.0...v0.55.0) - 2026-12-08

### Added

- *(board)* label drawer dependency actions

### Fixed

- *(board)* name the real forge on cards

## [0.54.0](https://github.com/OttoOps/inspan/compare/v0.53.0...v0.54.0) - 2026-12-08

### Added

- match gh's -R, URL and remote parsing
- *(board)* show Full message on every card

### Fixed

- *(slots)* point credentialed chains at reviewer-env
- *(board)* place the fallback dialog by attribute
- *(board)* harden the Full message dialog
- *(flow)* read fresh before closing a run card
- *(flow)* keep run card on paginated sub-issues
- *(flow)* close run cards atomically and fully read
- *(flow)* keep run cards on partial reads
- *(flow)* close run cards with nothing to run

### Other

- *(board)* tie pane focus to a removed tile
- *(board)* note focus for a hidden card
- *(board)* drop :modal rules in fallback test
- *(board)* describe the non-modal Full message
- *(board)* note answers to a held hidden card
- *(adr)* add a Full message button to tiles
- *(skills)* call the settle tool directly

## [0.53.0](https://github.com/OttoOps/inspan/compare/v0.52.0...v0.53.0) - 2026-12-08

### Added

- route more repository-scoped gh commands
- *(graph)* select issues for bulk flow actions
- *(web)* add the bulk flow call to the store

### Fixed

- *(board)* wrap long Queue issue references
- *(board)* keep Queue columns a third wide
- *(board)* size Needs you cards to their content
- *(board)* keep Needs you cards card-sized
- *(board)* apply self-settles after the turn ends
- *(graph)* prune selection, skip locked opt-in

### Other

- *(research)* survey card open affordances

## [0.52.0](https://github.com/OttoOps/inspan/compare/v0.51.0...v0.52.0) - 2026-12-08

### Added

- *(flow)* add a bulk flow-issue endpoint

### Other

- *(flow)* split issue edits from the refresh

## [0.51.0](https://github.com/OttoOps/inspan/compare/v0.50.0...v0.51.0) - 2026-12-08

### Added

- route gh aliases through the App

### Fixed

- match T3's loaded policy and keep move flag
- recheck reviewer env per launch and server
- verify reviewer env as T3 applies it
- close reviewer credential gaps from review
- give review threads no GitHub credentials
- keep the App token off unserved gh forms
- *(flow)* walk a blocker's sub-issues in previews
- *(flow)* orient parent edges in graph cycles
- *(flow)* rank only issues holding open work
- *(flow)* walk open issues for the active tier
- *(flow)* tighten finished epics and active tier
- *(flow)* rank active work first in top bottleneck
- *(flow)* skip members of a cycle formed mid-run
- *(board)* show a background-waiting ask as running
- *(wf)* treat a background wait as busy
- *(flow)* reconcile initiative progress counts
- *(web)* stop dictation when the mic is lost
- *(update)* skip provenance on gh without attestation

### Other

- *(board)* pin the redirect checks a launch makes
- *(wf)* kill merge gate and brief survivors
- *(board)* kill repo redirect survivors
- *(reconcile)* kill tracking survivors
- *(board)* state the finished-epic read limit
- *(reconcile)* match loose sources exhaustively
- *(reconcile)* kill loose-card survivors
- *(web)* run Playwright in CI
- *(web)* wait for phone tabs before tile checks
- *(web)* let the dock settle before layout drags

## [0.50.0](https://github.com/OttoOps/inspan/compare/v0.49.0...v0.50.0) - 2026-12-08

### Added

- *(build)* build the web app in release builds
- *(board)* [**breaking**] serve the web app at /

### Fixed

- *(web)* keep the rail's signal words at 260px
- *(web)* name refused replies in the pane rail
- *(web)* keep refused replies seen and focusable
- *(flow)* recheck watchers before card answers
- *(board)* recheck watchers when cap is full
- *(board)* show / refusals whose card is gone
- *(web)* rename duplicate offline in Shell

### Other

- *(web)* cover a late refusal beside a newer reply
- *(web)* cover a refusal after its moved card goes
- describe the board as the web app at /
- *(board)* cover the launch cap recheck alone
- *(board)* cover the epic-preview cap recheck

## [0.49.0](https://github.com/OttoOps/inspan/compare/v0.48.0...v0.49.0) - 2026-12-05

### Added

- *(web)* hold ticket updates, mark rows leaving
- *(web)* hold Needs you while the pointer rests
- *(web)* add a card menu and bottleneck Inspect
- *(web)* add row menus to tickets, PRs and Done
- *(web)* leave stand-ins for settled rows
- *(web)* link a Done row's issue, PR and parent
- *(web)* draw Activity references as chips
- *(web)* add the graph's grouped zoom
- *(web)* add the graph's grouped zoom model
- *(web)* inspect a queued issue's ticket
- *(web)* title a stale graph sync with its time
- *(web)* open row menus on a touch long press
- *(web)* open the full board's older links
- *(web)* paint prefs early, honor server layout
- *(web)* port the board's shell cues
- *(web)* add the card, chord and list keys

### Fixed

- *(web)* check pool names for token shapes only
- *(web)* hold a dropped graph launch as gone
- leave launchId off rows that have none
- *(web)* keep a Settings draft whole or none
- carry a launch id onto its joined ticket
- *(web)* stash the conflict, keep pools whole
- *(web)* refocus the zoom after a grouped sync
- *(web)* pin clashes and pool text in drafts
- *(web)* take an older tab hash in Finished
- *(web)* bind the inspector to its launch id
- *(web)* show a held card before going to it
- *(web)* focus Dismiss after the last triage row
- *(web)* show triage and sync in every graph zoom
- *(web)* time each Needs you stand-in on its own
- *(web)* keep the Settled tab of an older link
- *(web)* open row menus on a touch hold
- *(web)* keep a dropped launch off a later ticket
- *(web)* stop retrying a failed chunk until asked
- *(web)* keep stashed Settings drafts safe
- *(web)* refocus after closing Finished's error
- *(web)* show the GitHub sync tip in local time
- *(web)* keep triage focus, hold it while saving
- *(web)* return focus when an error bar closes
- *(web)* re-preview a run when its slot cap moves
- *(web)* keep Settings drafts across sign-in
- *(web)* show a settled ask as a Settled row
- *(web)* follow a pending launch to its ticket
- *(web)* head a pending launch Ticket off flow
- *(web)* wrap Shift+Tab from the inspector title
- *(web)* render inspector messages as Markdown
- *(web)* lift dark Workspace muted text to AA
- *(web)* keep the Dispatch top bar on screen
- *(web)* say when no facet filter matches
- *(web)* follow reveals in the sidebar highlight
- *(web)* confirm card chip answers on the tile
- *(board)* refuse answers to a card adopt moved
- *(github)* pin one identity across paged reads
- *(flow)* revalidate redirects before briefs
- *(web)* grey the routing dot while offline
- *(web)* mark offline panes without filters
- *(web)* keep AA contrast in the offline dim
- *(web)* show data time and bind startup refusal
- *(web)* dim live panes while the board is offline
- *(web)* go offline when the v2 stream goes silent
- *(flow)* tell a late epic watcher a run finished

### Other

- note a joined ticket's launchId
- *(web)* restore Settings on a Tailscale retry
- *(web)* check top bar controls for overlap
- *(web)* load the graph and dockview late
- *(web)* check live holds under a real pointer
- *(web)* share the stand-in time
- *(web)* split the bundle and load drawers late
- note Settings edits survive sign-in
- *(web)* sweep views at three sizes and themes
- *(web)* wait for the fresh drawer entry
- *(adr)* pin a paged read's GitHub identity
- *(web)* cover a silent stream end to end

## [0.48.0](https://github.com/OttoOps/inspan/compare/v0.47.0...v0.48.0) - 2026-12-05

### Added

- *(board)* drop the Recently merged footer
- *(web)* drop the Recently merged footer

### Fixed

- *(board)* hold live refs in rollup counts
- *(web)* find card nodes by live issue too
- *(board)* match cached epic by watcher aliases
- *(board)* keep cached epic only on parent chain
- *(board)* verify watcher run, nest by known slug
- *(board)* match cached graph by both slugs
- *(board)* group old-slug tickets by live slug
- *(web)* keep Needs-you dictation across tabs
- *(flow)* match run members by GitHub node id
- *(review-loop)* keep reviewers inside cargo-lane
- *(flow)* drop the last-good view on flow writes
- *(board)* go offline when the stream goes silent
- *(board)* send the SSE keepalive as a ping event
- *(board)* page closing PRs past the first page
- *(board)* name closed asks in Finished summary
- *(board)* count closed asks for Settle all done

### Other

- drop the Recently merged footer
- *(review-loop)* match the brief line exactly
- *(review-loop)* require the line in every round
- *(review-loop)* anchor cargo-lane eval to briefs
- *(adr)* record the cargo-mutants pin
- *(mutants)* build cargo-mutants with field fix

## [0.47.0](https://github.com/OttoOps/inspan/compare/v0.46.2...v0.47.0) - 2026-12-05

### Added

- *(web)* dictate Needs-you card replies on /v2
- *(web)* render board reference tokens on /v2
- *(web)* close /v2 drawers on browser Back

### Fixed

- *(web)* match owner/repo#N refs in New issues
- *(web)* offer New-issues repos in Project picker

## [0.46.2](https://github.com/OttoOps/inspan/compare/v0.46.1...v0.46.2) - 2026-12-05

### Fixed

- *(board)* card review threads on loose PRs

### Other

- *(board)* read loose PR claims once per pass

## [0.46.1](https://github.com/OttoOps/inspan/compare/v0.46.0...v0.46.1) - 2026-12-05

### Fixed

- *(flow)* bound slug checks, unhold by live epic
- *(flow)* look up run watchers only on cancel
- *(flow)* resolve run-end notices before saving
- *(flow)* recheck cached old slugs before notices
- *(board)* prefer a placeholder's live parent
- *(flow)* fail closed on unverified rename slugs
- *(board)* nest renamed children by graph parent
- *(flow)* notify renamed run watchers at run end
- *(flow)* keep a run's epic past a recreated slug

## [0.46.0](https://github.com/OttoOps/inspan/compare/v0.45.1...v0.46.0) - 2026-12-05

### Added

- *(web)* port Settings and its dialogs to /v2

### Fixed

- *(board)* show unclaimed open PRs as standalone
- *(board)* count stacked-PR edges in graph zoom
- *(board)* make a failed owner lookup retryable
- *(board)* return devices paired from /v2 to /v2

## [0.45.1](https://github.com/OttoOps/inspan/compare/v0.45.0...v0.45.1) - 2026-12-05

### Fixed

- *(board)* name flow vs global slot caps

## [0.45.0](https://github.com/OttoOps/inspan/compare/v0.44.2...v0.45.0) - 2026-12-05

### Added

- *(web)* add Launch and Preview run entry points
- *(web)* port the Launch and Ask drawer
- *(web)* add streaming voice dictation
- *(web)* add launch, ask and voice API calls

### Fixed

- *(slots)* search only for a missing worker model
- *(slots)* search worker pool models only once
- *(slots)* search the catalog for worker pools
- *(slots)* skip worker pool members that can't run
- *(slots)* repeat reviewer warnings in wf.slots
- *(board)* show all ticket states on graph cards

## [0.44.2](https://github.com/OttoOps/inspan/compare/v0.44.1...v0.44.2) - 2026-12-05

### Fixed

- *(board)* keep expanded spacing to desktop
- *(board)* fit five direct unlocks when expanded
- *(board)* raise cards on loose PR trouble
- *(flow)* reconcile renamed repos in the rollup

### Other

- *(design)* expect the #659 banner wording in Z2

## [0.44.1](https://github.com/OttoOps/inspan/compare/v0.44.0...v0.44.1) - 2026-12-05

### Fixed

- *(board)* align initiative state with Issues pane

## [0.44.0](https://github.com/OttoOps/inspan/compare/v0.43.0...v0.44.0) - 2026-12-05

### Added

- *(slots)* fall back to a reviewer of another family
- *(pools)* skip same-family members on avoidFamily

### Fixed

- *(slots)* tell a refused pool from a failed read
- *(slots)* judge reviewer pools with a dry wf.pick
- *(slots)* judge reviewers by the caller's own kind
- *(slots)* pick reviewers the way wf.pick will

## [0.43.0](https://github.com/OttoOps/inspan/compare/v0.42.0...v0.43.0) - 2026-12-05

### Added

- *(web)* port Activity and Settled, dock panes
- *(board)* warn on direct targets inside reserve
- *(web)* port the dependency graph

### Fixed

- *(board)* drop self-links from direct unlocks
- *(board)* rebuild a reshown banner, count adds
- *(board)* fix holding-edge banner and zoom counts
- *(board)* fit a wrapped Workspace Initiatives row
- *(board)* keep Initiatives inside its pane
- *(board)* keep a 180px Issues and PRs floor
- *(board)* keep every Needs you card in view
- *(web)* keep stacked panes at content height
- *(board)* fix graph zoom overlap and compact strip
- *(ci)* credit the finish job only for its outcomes
- *(ci)* merge only planned mutants' outcomes
- *(ci)* count one classified outcome per mutant
- *(flow)* warn nested epics with open subs at finish
- *(flow)* warn nested epics skipped at finish
- *(flow)* re-notify warned nested epics after finish
- *(flow)* scope finished-run hold exemption
- *(flow)* address review of skipped-member finish
- *(flow)* finish a run left with skipped members
- *(board)* reopen a closing PR under its owner
- *(board)* keep closing PR owner, reopen at once
- *(board)* find PRs that close board issues
- *(skills)* wake review-loop at the round cap

### Other

- *(board)* drop the stacked split claim
- *(board)* say where the stacked panes split
- *(design)* measure reach under sticky heads
- *(design)* pass Initiatives rows in pane scroll
- *(board)* add graph zoom browser check
- *(adr)* describe outcome selection and stops
- *(adr)* record packed mutants shards
- *(mutants)* pack shards and finish leftovers

## [0.42.0](https://github.com/OttoOps/inspan/compare/v0.41.0...v0.42.0) - 2026-12-05

### Added

- *(web)* port the Queue view and launch routing
- *(slots)* default the review slot to review-loop
- *(skills)* bundle the review-loop skill
- *(web)* restore the ink fill the owner passed
- *(web)* fill the Needs you reply in ink
- *(web)* put the Needs you reply under the number
- *(web)* show Needs you as one tile per ticket
- *(routing)* report reserve status on direct targets

### Fixed

- *(board)* count waiting workers as active
- *(web)* drop focus ownership once used
- *(web)* refocus only a tile that held focus
- *(web)* parse here links as the board renders
- *(web)* read the here link from prose only
- *(web)* share one merge target, steady Undo
- *(web)* fix review findings on Needs you tiles
- *(usage)* read account homes independently

### Other

- *(board)* count health from ticket state
- *(adr)* renumber the tiles ADR to 0037
- *(design)* tighten the G1 record's prose
- *(design)* bound the G1 floor by the pane
- *(adr)* renumber the tiles ADR to 0036
- *(design)* record the owner's passing G1 look
- *(design)* redraw round 3 on the round 2 tiles
- *(design)* shorten the owner's timed G1 look
- *(web)* drop the ink fill on the reply
- *(adr)* record the ink reply in ADR 0035
- *(design)* record round 3 G1 readers
- *(design)* record the owner's second G1 look
- *(design)* record round 2 of the G1 look
- *(design)* record G1 readers on the tiles
- *(design)* exempt Needs you tiles from ochre
- *(web)* cover Needs you tiles end to end
- let only pushes cancel the codex-review gate
- split codex-review gate concurrency by event
- *(web)* cap local Playwright and vitest workers

## [0.41.0](https://github.com/OttoOps/inspan/compare/v0.40.2...v0.41.0) - 2026-12-04

### Added

- *(web)* port the New issues triage view
- *(board)* type the new issue views

### Other

- *(adr)* let a dispatch grade 55 wide
- *(mutants)* let a dispatch set its width

## [0.40.2](https://github.com/OttoOps/inspan/compare/v0.40.1...v0.40.2) - 2026-12-04

### Fixed

- route only repo commands the link can read
- keep unknown hosts and copilot off the App
- catch nested aliases and GitHub URL forms
- skip unusable remotes and gh aliases
- skip option values and match gh URL kinds
- match gh's -R, URL and remote rules
- *(board)* guard loose PR head clear
- *(mutants)* post the PR comment from the run

### Other

- *(adr)* post the mutants comment from the run

## [0.40.1](https://github.com/OttoOps/inspan/compare/v0.40.0...v0.40.1) - 2026-12-04

### Fixed

- *(mutants)* recheck the PR before writing
- *(mutants)* skip a comment when the range moved
- *(mutants)* stop on a failed compare call
- *(mutants)* check the PR base before commenting
- *(mutants)* fail survivors on a lookup error
- *(mutants)* dispatch after the codex status
- *(mutants)* bind PR comments to branch and head
- fall back when the App cannot reach the repo

### Other

- *(design)* match G1 targets, labels and lists
- *(design)* pair G1 answers by best match
- *(design)* tighten G1 scoring from review
- *(design)* record the owner's G1 approval
- *(design)* redefine G1 with the owner
- *(design)* add the Needs you tile brief
- *(mutants)* tighten the label and ADR wording
- *(mutants)* record review decisions
- *(mutants)* grade PRs by label, file survivors
- *(mutants)* grade PRs labelled mutants
- *(mutants)* comment survivors on graded PRs
- *(mutants)* file new nightly survivors

## [0.40.0](https://github.com/OttoOps/inspan/compare/v0.39.0...v0.40.0) - 2026-12-04

### Added

- *(web)* add j/k row navigation
- *(web)* add the Detail Inspector drawer
- *(web)* add facet filters, contexts and search
- *(web)* port the board top bar and telemetry
- *(web)* add context routes to the board API

### Fixed

- *(board)* show unlinked-thread PRs in panes
- *(board)* track PRs from unlinked threads
- keep the board up while runs drain on stop
- *(web)* take the page version from /v2 HTML
- *(web)* add Settle and Restore, keep picked PR
- *(web)* refit routing and bound URL numbers
- *(web)* find the card row by its instance key
- *(web)* pin the picked change and card instance
- *(web)* address second chrome review round
- *(web)* address chrome and inspector review

### Other

- *(mutants)* dispatch only on trusted branches
- *(mutants)* add mutants-nightly, dispatch only
- *(chaos)* drop the paused mutants jobs
- *(web)* reflow the inspector by container width
- *(web)* share single-key shortcut guards

## [0.39.0](https://github.com/OttoOps/inspan/compare/v0.38.0...v0.39.0) - 2026-12-04

### Added

- *(web)* port the scannable gate dialog
- *(board)* scannable gate full-message dialog

### Fixed

- *(board)* keep shared asks, route thread links
- *(board)* show huge messages as plain text
- *(board)* render a bare URL scheme
- *(board)* linear URL trim, cap action lines
- *(board)* end tables at list items
- *(board)* linear-time markdown block parsing
- *(board)* hold dialog answers offline
- *(board)* bound inline markdown parsing
- *(board)* keep every fact in the gate dialog
- *(board)* show list markers in the gate dialog
- *(board)* search every pane and say no match

### Other

- format the gate dialog tests
- *(skills)* add the gate body shape

## [0.38.0](https://github.com/OttoOps/inspan/compare/v0.37.1...v0.38.0) - 2026-12-04

### Added

- *(web)* port the Issues in progress pane
- *(web)* let a pane reveal another pane
- *(web)* add ticket actions to the board store
- *(web)* poll the flow snapshot every minute
- *(web)* port the Initiatives and PRs panes
- *(web)* port the Needs you pane

### Other

- *(web)* add Issues in progress e2e
- *(web)* cover Issues in progress grouping
- record mutant grading measurements
- *(mutants)* grade with the full test suite
- *(mutants)* grade a chosen diff in shards
- *(web)* add Initiatives and PRs reflow e2e
- *(web)* cover Initiatives and PR grouping
- *(web)* cover Needs you replies and reflow

## [0.37.1](https://github.com/OttoOps/inspan/compare/v0.37.0...v0.37.1) - 2026-12-03

### Other

- add Codex review guidelines

## [0.37.0](https://github.com/OttoOps/inspan/compare/v0.36.0...v0.37.0) - 2026-12-03

### Added

- *(web)* add Edit Layout, presets and saved layouts
- *(web)* add the dockview workbench shell
- *(board)* show times in the viewer's zone

### Fixed

- *(wf)* gate merges on required checks only
- *(clock)* default to the host's time zone

### Other

- let maintainers skip the Codex gate
- run the Codex gate on pull_request
- add Gemini 4 Neon to the brief benchmark
- draft the PR description before review
- gate merges on a Codex review status
- benchmark review-loop briefs on #461
- research AI reviewer quality
- say merges wait on required checks only

## [0.36.0](https://github.com/OttoOps/inspan/compare/v0.35.1...v0.36.0) - 2026-12-03

### Added

- *(web)* proxy /api in the Vite dev server
- *(board)* serve the embedded web app at /v2
- *(board)* scaffold the web/ frontend app

### Fixed

- *(web)* refuse cross-origin dev proxy requests
- *(board)* serve only /v2/assets/* as files

### Other

- tighten the web dev loop wording
- describe the web app build and dev loop
- share one web/dist build with Rust jobs
- check the web app in a web job

## [0.35.1](https://github.com/OttoOps/inspan/compare/v0.35.0...v0.35.1) - 2026-12-03

### Other

- track the triage dashboard as inspan

## [0.35.0](https://github.com/OttoOps/inspan/compare/v0.34.0...v0.35.0) - 2026-12-03

### Added

- *(board)* export API types to TypeScript

## [0.34.0](https://github.com/OttoOps/inspan/compare/v0.33.0...v0.34.0) - 2026-12-03

### Added

- wire the agent App from the installers
- route agent gh and git through the App
- *(board)* persist board layouts in SQLite

### Fixed

- *(install)* harden the legacy service move
- *(update)* harden the service move rollback

### Other

- route agents through the GitHub App
- *(adr)* record the bundled board frontend

## [0.33.0](https://github.com/OttoOps/inspan/compare/v0.32.0...v0.33.0) - 2026-12-03

### Added

- move release and docs links to OttoOps/inspan
- say inspan in the binary's messages and UI
- rename wire names to inspan, keep the old
- rename T3CM_* variables to INSPAN_*

### Fixed

- *(board)* cap Initiatives and fold landing panes

### Other

- add the t3-codemode to Inspan migration guide
- describe the crate as Inspan
- rebrand the docs and README to Inspan
- rename test fixtures and stubs to inspan
- *(design)* point the G1 follow-up at #568
- *(design)* record G1 on the #524 fixes
- *(design)* make the owner's cold look gate G1

### Migrating from t3-codemode

t3-codemode is now Inspan: the `t3cm` command is `inspan`, the service is
`inspan` (`inspan.service`, `com.ottoops.inspan`, the `inspan` logon task),
the MCP server and its tools are `inspan` and `mcp__inspan__*`, the skills are
`inspan-*`, the config lives in an `inspan` directory, and `T3CM_` variables
are `INSPAN_`. The repository moves to `OttoOps/inspan`.

To upgrade, run `t3cm update`, then `t3cm update` again if the service still
runs as t3-codemode, then `inspan migrate` and `inspan doctor`, and restart
the service. Change any permission allowlist or hook that names
`mcp__t3cm__*`; `inspan doctor` lists them. The `t3cm` command, `T3CM_`
variables and the old message markers keep working for one release. The full
guide, with every old and new name, is at
https://ottoops.com/inspan/migrate-to-inspan.html.

## [0.32.0](https://github.com/OttoOps/t3-codemode/compare/v0.31.0...v0.32.0) - 2026-12-02

### Added

- *(board)* lay out ticket answers as board rows
- *(board)* open a card's referenced context

### Other

- *(design)* refresh board captures
- *(design)* gate atlas#9's checklist in place

## [0.31.0](https://github.com/OttoOps/t3-codemode/compare/v0.30.0...v0.31.0) - 2026-12-02

### Added

- mint GitHub App installation tokens
- *(setup)* rename the filed-issues rule to inspan
- *(skills)* unlink the retired t3-* skills
- *(skills)* move installed.json to the inspan dir
- *(skills)* stamp inspan-release, keep the old
- *(skills)* [**breaking**] rename the workflow skills to inspan-*

### Fixed

- adapt to fancy-regex 0.20 Captures type

### Other

- add the agent GitHub App guide and ADR
- Bump fancy-regex from 0.14.0 to 0.20.2

## [0.30.0](https://github.com/OttoOps/t3-codemode/compare/v0.29.1...v0.30.0) - 2026-12-02

### Added

- teach threads ref tokens, drop URLs
- *(board)* render ref tokens as chips
- *(wf)* send inspan protocol markers
- *(board)* use ref chips in notes, cards, messages
- *(board)* show PR head and merge commit SHAs
- *(doctor)* flag configs that still name t3cm tools
- *(setup)* [**breaking**] register the MCP server as inspan
- *(mcp)* [**breaking**] identify the service as inspan
- *(board)* show both slot budgets
- *(board)* render ticket, card and PR refs as chips
- *(cli)* [**breaking**] rename the binary and service to inspan
- *(flow)* add maxActiveWork execution slots

### Fixed

- *(board)* cut codes repeated under Needs you
- *(board)* strip a ticket key set off by a colon
- *(board)* let the reply lead an epic-run card
- *(board)* fit both budgets in the phone strip
- *(test)* read card PR refs as state chips
- *(board)* drop the ticket key from answered rows
- *(board)* drop the ticket key before the rewrite
- *(board)* read single-quoted replies as replies
- *(board)* read refs outside quoted replies
- *(board)* bound card replies and keep quotes
- *(board)* keep the card's trailing clause
- *(board)* type card refs and span the detail
- *(board)* keep quoted replies and issue refs
- *(board)* name one ticket and reply per card

### Other

- *(design)* refresh board captures
- Bump anyhow from 1.0.104 to 1.0.105
- Bump jiff from 1.0.2 to 1.0.3
- Bump clap from 4.6.9 to 4.6.10
- Bump tokio-tungstenite from 0.29.0 to 0.30.0
- *(design)* refresh board captures on inspan
- *(design)* keep the meta fixture at one offer
- *(design)* key cardRead checks by card id
- *(design)* read every card in cardRead
- *(design)* refresh board captures after rebase
- *(design)* refresh board captures for cards
- *(judging)* fix landing marks, replay, opacity
- *(judging)* seat visual panel and perception tier
- *(judging)* build and score perception tier
- use the inspan crate path in flow tests
- [**breaking**] rename the crate to inspan
- *(adr)* count execution slots beside ticket cap
- *(flow)* document maxActiveWork execution slots
- *(board)* check group-by, folds and jump keys
- *(board)* expect watcher-free slot count in M3
- *(board)* describe fold lapse and Failed watcher
- *(design)* drop station tracks from DESIGN.md

## [0.29.1](https://github.com/OttoOps/t3-codemode/compare/v0.29.0...v0.29.1) - 2026-12-02

### Fixed

- *(board)* keep epic watchers flagged all run
- *(board)* resolve header clicks on shown layout
- *(board)* drop a fold when its card resolves
- *(board)* show a failed epic watcher as Failed
- *(board)* show the watcher's blocked state once

### Other

- *(judging)* survey perception-based UI judging

## [0.29.0](https://github.com/OttoOps/t3-codemode/compare/v0.28.0...v0.29.0) - 2026-12-02

### Added

- make the card undo window configurable

### Fixed

- *(judging)* parse to-go counts in M5 strings
- *(judging)* align scorer with corrected M5 key
- *(deploy)* put ~/.local/bin first in service PATH
- *(board)* show instance display names, not IDs
- *(judging)* pair slop flags by element
- *(board)* drop the slot bar and doubled marks

### Other

- *(design)* clarify round 2 comparison columns
- *(design)* record round 2 rescored verdict
- *(design)* rescore iter1 rounds 1 and 2
- *(design)* record owner Workspace G1 look
- *(design)* record owner G1 look as failing
- *(design)* split M5 penalty by reply
- *(design)* narrow round 2 rollup claim
- *(design)* record Iteration 1 round 2 verdict
- *(board)* record Iteration 1 blind round 2
- *(board)* capture Iteration 1 round 2 build

## [0.28.0](https://github.com/OttoOps/t3-codemode/compare/v0.27.0...v0.28.0) - 2026-12-01

### Added

- *(board)* disclose requested changes in drawer
- *(board)* retry and drop pending launches
- *(pools)* avoid a driver and bench subagent limits
- *(wf)* propagate workflow profiles through links

### Fixed

- *(board)* make initiative rollup counts truthful

### Other

- build with line-tables-only debug info
- *(skills)* eval review args for both invokes
- wire workflow profiles into role skills
- *(board)* gate truthful rollups in M1
- *(setup)* refuse probe on the reserved port
- run sentinel_acceptance in its own job
- install mold with setup-mold

## [0.27.0](https://github.com/OttoOps/t3-codemode/compare/v0.26.0...v0.27.0) - 2026-12-01

### Added

- *(reconcile)* expose itemized requested changes
- *(cli)* add migrate and legacy doctor checks
- *(slots)* add workflow profiles to the resolver

### Fixed

- *(board)* resend lost triage and resolver launches
- *(board)* name each initiative's open tickets
- *(board)* keep a later g chord from timing out
- *(t3)* follow no redirects from T3
- *(t3)* refuse a cleartext non-loopback T3 origin
- *(board)* keep open PRs visible beside merged
- *(launch)* retry only failed steps, once a pass
- *(launch)* retry failed post-launch steps

### Other

- *(adr)* record first-class workflow profiles
- *(board)* add scrolled issue slices to full tier
- *(board)* gate every open ticket on landing
- pause mutation grading until #494
- keep T3 tool names inside the harness
- read CLI capabilities from a route
- route T3 writes through the Harness

## [0.26.0](https://github.com/OttoOps/t3-codemode/compare/v0.25.1...v0.26.0) - 2026-12-01

### Added

- *(doctor)* find and repair stuck launches
- *(board)* drop and retry stuck pending launches
- *(slots)* move workflow config to workflow.json

### Fixed

- *(wf)* keep old briefs off new board launches
- *(doctor)* keep findings when a read fails
- *(board)* finish a retry when its note fails
- *(doctor)* never release a pick a launch holds
- *(board)* keep a launch that already joined
- *(slots)* note skipped steps and reload overlap

## [0.25.1](https://github.com/OttoOps/t3-codemode/compare/v0.25.0...v0.25.1) - 2026-12-01

### Fixed

- *(launch)* resend unconfirmed launches by id
- *(board)* keep the selected card ring inside
- *(board)* restore Reply on cards with options

### Other

- use macOS runners only for macOS changes
- *(design)* narrow full-tier C6 evidence claim
- *(design)* split C6 result by tier
- *(design)* mark Condition 1 incomplete
- *(design)* record Iteration 1 ship verdict
- *(board)* record Iteration 1 blind evaluation
- *(board)* capture Iteration 1 build for eval
- *(adr)* record resending unconfirmed launches
- *(design)* refresh board captures for Reply

## [0.25.0](https://github.com/OttoOps/t3-codemode/compare/v0.24.1...v0.25.0) - 2026-12-01

### Added

- *(board)* dictate into Ask and card replies
- *(web)* serve the PCM worklet under strict CSP
- *(board)* make Queue & Graph graph-first

### Other

- document board dictation
- install release-plz via install-action
- skip release PR churn and use CHANGELOG notes
- *(design)* gate graph-first queue on board

## [0.24.1](https://github.com/OttoOps/t3-codemode/compare/v0.24.0...v0.24.1) - 2026-12-01

### Fixed

- *(reconcile)* read pending threads as Thread

## [0.24.0](https://github.com/OttoOps/t3-codemode/compare/v0.23.0...v0.24.0) - 2026-12-01

### Added

- *(config)* move config and state to inspan
- *(board)* add semantic zoom drawer

### Fixed

- *(board)* keep PR row titles wide on phones
- *(reconcile)* clear unlinked on wf.init
- *(reconcile)* clear unlinked without upserts
- *(reconcile)* skip rows joined mid-pass
- *(reconcile)* isolate each pending row's errors
- *(reconcile)* keep launches opened after reinit
- *(reconcile)* reconcile launched pending rows

### Other

- drop macos-26 from the CI matrix
- cancel superseded PR runs
- *(adr)* record the scoped epic launch preview
- *(flow)* scope epic launch preview to its repos
- *(adr)* record how harness reads feed the core
- route T3 reads through the Harness
- record config file split in ADR-0024
- *(design)* gate zoom drawer on board

## [0.23.0](https://github.com/OttoOps/t3-codemode/compare/v0.22.0...v0.23.0) - 2026-12-01

### Added

- *(web)* proxy the T3 Code voice API

### Fixed

- *(web)* send voice only to loopback or https T3
- *(pools)* roll back picks of failed launches
- *(flow)* resolve epic preview before reserving

### Other

- *(web)* cover voice session end, cap and 502
- document the board voice routes
- *(adr)* record the epic preview launch claim

## [0.22.0](https://github.com/OttoOps/t3-codemode/compare/v0.21.0...v0.22.0) - 2026-12-01

### Added

- *(board)* add initiatives rollup pane
- *(board)* show true slots and rank Needs you
- *(issues)* land closed tickets on Done
- *(issues)* move Status on file, launch and PR
- *(board)* resolve Launch lines with board model
- *(board)* add board keyboard nav and phone bar
- *(board)* parse Launch input by line
- *(board)* group PRs and new issues by initiative
- *(board)* group issues in progress by initiative
- *(t3)* mint a scoped voice bearer session
- *(github)* add wf.issueStatus for native Status

### Fixed

- *(upstream)* record a refusal and fail under one lock
- *(upstream)* keep a refusal behind initialize
- *(upstream)* fail fast and redact auth refusals
- *(catalog)* list parked upstreams in search
- *(upstream)* show needs-login in the catalog
- *(upstream)* park upstreams that need login
- *(flow)* card opt-in failures after caller left
- *(board)* detach launches from request lifetimes
- *(board)* show truthful pending launch states
- *(issues)* lock the issue a merged part moves
- *(issues)* own Status lock, recheck parts in it
- *(issues)* lock Status writes and drain moves
- *(board)* poll Launch rows until they settle
- *(board)* resume Launch per issue after restart
- *(board)* resume unsent Launch lines on restart
- *(board)* match replies, expire stale claims
- *(board)* time out an unreadable Launch resolver
- *(board)* hold Launch resolver to its candidates
- *(board)* tighten Launch line model resolution

### Other

- *(upstream)* note the needs-login catalog prefix
- *(adr)* record the harness interface
- add a Harness trait over the T3 client
- *(design)* gate Initiatives rollup on board
- *(design)* gate Needs you and tele on board
- *(skills)* name each issue Status point
- *(design)* gate phone bar and keyboard on board
- *(design)* check PR and issue groups on board
- *(design)* check issue groups on built board
- *(adr)* record the voice session decision

## [0.21.0](https://github.com/OttoOps/t3-codemode/compare/v0.20.0...v0.21.0) - 2026-11-30

### Added

- *(flow)* add initiative rollups and bottlenecks
- *(board)* edit instance reserves in Settings
- *(pools)* inherit instance default reserves
- rename pools in Settings > Pools
- *(board)* add stall, capacity, blocked fields

### Other

- skip CodeRabbit on release-bot PRs
- add macos-26 to the CI matrix

## [0.20.0](https://github.com/OttoOps/t3-codemode/compare/v0.19.0...v0.20.0) - 2026-11-30

### Added

- add a Workflow tab to board Settings
- set the worker model from board Settings

### Fixed

- *(meta-work)* reconcile queue and Z1 restore
- *(meta-work)* sync expand label and card check
- *(meta-work)* tighten mockup gates and C2 check

### Other

- specify Iteration 1 meta-work design
- define meta-work rubric and blind judging

## [0.19.0](https://github.com/OttoOps/t3-codemode/compare/v0.18.0...v0.19.0) - 2026-11-30

### Added

- steer multi-call T3 work into execute

### Other

- record F levers stacked on variant W
- record routing variant E
- record routing variant D
- record routing variants S and F4
- record routing variants W and F3
- record routing variants L2 and F2
- record routing variants L and F1
- record routing variant C
- record routing variants A and B
- compare routing misroutes per run
- qualify the audit's rollup rows
- correct the audit's gap classes
- score the board on the cohort matrix
- audit the board under multi-initiative load
- add the multi-initiative board fixture
- record the T3 routing eval baseline
- add T3 routing eval suite
- map meta-work cohorts and judging anchors
- capture meta-work reference UIs

## [0.18.0](https://github.com/OttoOps/t3-codemode/compare/v0.17.0...v0.18.0) - 2026-11-29

### Added

- run an epic's sub-issues from its ticket
- launch lanes and epics from the board
- add flow runs for lanes and epics

### Fixed

- reconnect to T3 when it starts after t3cm

## [0.17.0](https://github.com/OttoOps/t3-codemode/compare/v0.16.1...v0.17.0) - 2026-11-28

### Added

- read Claude usage for pool headroom

### Other

- record the Claude usage source

## [0.16.1](https://github.com/OttoOps/t3-codemode/compare/v0.16.0...v0.16.1) - 2026-11-28

### Fixed

- close board drawer on back gesture

## [0.16.0](https://github.com/OttoOps/t3-codemode/compare/v0.15.0...v0.16.0) - 2026-11-26

### Added

- ask about the ticket cap in setup
- set the ticket cap in Settings
- show the ticket cap in the board header
- add context menus to board lists
- cap running tickets across every launch

### Fixed

- start the stall clock when a link goes busy
- treat a null link field as left out
- skip a close's wake when its link moved
- keep a peer's close in a link merge
- keep closes and moves intact in link merges
- merge a link's note and report sets
- finish an in-code merge after a crash
- close a link and queue its handoff at once
- draw pr_seen revisions from one sequence
- merge a peer's link changes on save
- keep wf.merge refusals and raced approvals
- lock wf.merge and CAS its merge waits
- skip PRs reconcile stopped tracking

### Other

- excuse only the fallback's own wakes
- keep handoffs out of the fallback excuse
- excuse fallback wakes only at the ticket
- assert each handoff write crashes
- tighten the sweep oracle's excuses
- excuse only a gated crash ticket link
- hold the #365 excuse to PR 7 and its ticket
- match #365 runs by their exact diff
- narrow what the sweep oracle excuses
- confirm all nine fault classes in Reach
- race serve and stdio on one store
- sweep N-th call faults and store crashes
- add a store write crash hook
- allow a null approval on a queued merge
- bound the approval race test's waits
- catch a resurrected wait before quiesce
- describe race tables and gate hooks
- add R1-R4 race tables and burst checks
- add race hooks to reconcile and fakes
- describe fake lifecycle and PR state
- drive chaos through a stateful FakeGitHub
- model thread lifecycle in FakeT3
- note the cap for flow limits above 8

## [0.15.0](https://github.com/OttoOps/t3-codemode/compare/v0.14.0...v0.15.0) - 2026-11-26

### Added

- toggle flow opt-in from the board
- add board context menus on the graph

### Fixed

- keep triage list scroll on repaint

### Other

- describe fake fault rules
- add fault rules and gates to the fakes

## [0.14.0](https://github.com/OttoOps/t3-codemode/compare/v0.13.5...v0.14.0) - 2026-11-25

### Added

- name upstreams in MCP instructions

### Fixed

- accept colon directives after a clause break
- parse inline dep refs without prose hits
- hide advisory graph edges until selected

## [0.13.5](https://github.com/OttoOps/t3-codemode/compare/v0.13.4...v0.13.5) - 2026-11-25

### Other

- record decode_ops fuzzing results
- add nightly decode_ops fuzz workflow
- add a decode_ops libFuzzer target

## [0.13.4](https://github.com/OttoOps/t3-codemode/compare/v0.13.3...v0.13.4) - 2026-11-25

### Other

- add project avatar and social preview

## [0.13.3](https://github.com/OttoOps/t3-codemode/compare/v0.13.2...v0.13.3) - 2026-11-25

### Fixed

- use jiff 1.0 to_zoned_datetime

### Other

- Bump jiff from 0.2.46 to 1.0.2
- Bump unicase from 2.9.0 to 2.10.0
- Bump webpki-roots from 1.0.9 to 1.0.12
- Bump clap from 4.6.8 to 4.6.9
- Bump rusqlite from 0.42.0 to 0.43.0
- split a colon-joined sentence
- summarize diff mutants only after grading
- pin diff prefixes for cargo-mutants
- describe the diff mutation check
- add advisory diff-mutation check on PRs

## [0.13.2](https://github.com/OttoOps/t3-codemode/compare/v0.13.1...v0.13.2) - 2026-11-25

### Other

- describe the nightly chaos workflow
- add nightly chaos sweep and mutation grading
- add cargo-mutants profile and config

## [0.13.1](https://github.com/OttoOps/t3-codemode/compare/v0.13.0...v0.13.1) - 2026-11-25

### Other

- limit GitLab status read to chosen pipeline

## [0.13.0](https://github.com/OttoOps/t3-codemode/compare/v0.12.0...v0.13.0) - 2026-11-25

### Added

- route board views in Workspace nav
- add a server default board layout
- route graph edges through lane gutters
- add Workspace board layout and switch
- edit graph dependencies from inspector
- merge GitLab MRs and merge trains

### Fixed

- keep board header buttons on screen
- guard non-GitHub and failed pending joins
- show pending tickets on the Graph tab
- keep board scrolling inside its panes
- block body thread fallback during triage
- address CodeRabbit review findings

### Other

- add Workspace view captures
- give the layout comparison a dark page
- let skipped and manual GitLab jobs pass
- tie merged-results pipelines to the head
- read merged-results pipelines and all pages
- fix GitLab review findings in skills
- add fake glab and GitLab skill evals
- route tracked GitLab hosts through wf.pr
- add Workspace layout captures
- keep the board layout design mocks
- document GitLab merges in wf.merge
- add ignored live GitLab merge tests
- run wf.merge chaos ops against GitLab

## [0.12.0](https://github.com/OttoOps/t3-codemode/compare/v0.11.0...v0.12.0) - 2026-11-24

### Added

- check for new releases every hour

## [0.11.0](https://github.com/OttoOps/t3-codemode/compare/v0.10.2...v0.11.0) - 2026-11-24

### Added

- verify GitLab merge requests in wf.pr
- move secondary board views to full-width tabs
- reconcile GitLab merge requests
- add Flow settings and setup interview
- port board to Swiss Railway Dispatch shell
- add advisory codeDep module hints
- enrich board titles and issue overlap
- infer PR-stack and file-conflict edges
- sync parsed links to GitHub from board
- wire GitHub dependencies in wf.issue

### Fixed

- tighten board PR rows and merge gates
- bound workspace globs and UTF-8 py escapes
- simplify stopword check for clippy
- isolate JS pkg dirs and regex/division scan
- scope JS bare imports and handle regex quotes
- harden codeDep scanner and curve routing
- suggest service restart when skills are newer
- restart launchd and schtasks services on update
- harden PR-stack and file-conflict analysis
- verify merged base PR commit on same repo
- address PR-stack and conflict edge cases
- pass fresh wait status to exited
- address CodeRabbit major review findings
- strip bold markers before backticked targets
- ignore inline-code keywords in form cue check
- route form tasklist directives and cues
- preserve form lists, parent race, poll queue
- address review findings in board link sync
- replace moved ready card with matching wait
- address CodeRabbit review findings
- keep reconcile idempotent on queue drops

### Other

- document GitLab merge requests in wf.pr
- run wf.pr chaos ops against GitLab
- document GitLab forges and their reconcile
- run the PR chaos suite against GitLab
- cover GitLab merge, train, squash and close
- record the CodeHost interface ADR
- add the CodeHost forge interface
- run untracked post-merge steps once
- watch merges on untracked forges
- recheck shrunk ops and keep full signatures
- shrink chaos failures with ddmin
- add board dispatch design artifacts
- cover sweep pending drops and probe lookup
- widen the sequential chaos op alphabet
- map created sub-issue numbers into split
- use as_chunks_mut in seed_bytes
- support per-PR read error recovery
- decode chaos ops with swarm weights
- add in-memory store for chaos soaks

## [0.10.2](https://github.com/OttoOps/t3-codemode/compare/v0.10.1...v0.10.2) - 2026-11-24

### Fixed

- sync gate_pr when gate cards resolve

## [0.10.1](https://github.com/OttoOps/t3-codemode/compare/v0.10.0...v0.10.1) - 2026-11-24

### Other

- plant runtime sentinels for chaos

## [0.10.0](https://github.com/OttoOps/t3-codemode/compare/v0.9.3...v0.10.0) - 2026-11-24

### Added

- discover graph repos from T3 projects

### Fixed

- use saved project for pending flow tickets
- revalidate aliases and preserve capacity
- harden repo discovery, renames, and capacity

### Other

- check raced forbidden wakes per op boundary
- parse wakes by delivery record boundaries
- require stored body after each wake header
- check GitHub attempts per reconcile pass
- match wake headers to message records
- tighten shadow oracle per review
- add shadow-model oracle to pr chaos

## [0.9.3](https://github.com/OttoOps/t3-codemode/compare/v0.9.2...v0.9.3) - 2026-11-24

### Other

- make chaos replayable and clock-paused

## [0.9.2](https://github.com/OttoOps/t3-codemode/compare/v0.9.1...v0.9.2) - 2026-11-23

### Fixed

- guard code_merged on pre-tracking merges
- clear gate_pr when closing board ticket

### Other

- add Reach reachability assertions to chaos
- add flow auto-launch isolation scenario

## [0.9.1](https://github.com/OttoOps/t3-codemode/compare/v0.9.0...v0.9.1) - 2026-11-23

### Fixed

- fold live ticket since in reconcile

### Other

- state the breaking-change version bump
- release from release-plz release PRs
- unblind pr_chaos dead zones
- add choose and queue_order property tests
