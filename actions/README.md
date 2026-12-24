# Board actions and flow slots

[Issue #1631](https://github.com/OttoOps/inspan/issues/1631) · [Candidate source](https://github.com/OttoOps/inspan/commit/da0959e8fb09601a58ecfe7c0d24302a7e413131)

The screenshots come from production Vite builds of v0.132.1, v1.19.1 and this candidate. Each trio uses the same synthetic board, clock, viewport, layout and theme. Chromium ran with mocked requests and no live board. The ready and offline phone examples select the sync endpoint PR from Up next. The default view starts with the oldest blocker. The offline captures hold the stream disconnected through a reconnect attempt.

Gemini 4 Neon, Gemini Helium and GPT-6.3 Astra each saw anonymized trios with positions shuffled separately. They judged where they were, what needed attention and what a safe next action would affect. Ties were allowed. We rejudged the four Queue scenes after revising the status labels and the offline phone scene after fixing the badge. Only the latest score per scene and judge counts. All 90 inputs match the published images byte for byte.

The candidate won 22 comparisons, tied eight and lost none against v1.19.1. It won all 30 against v0.132.1. These are screenshot preferences from model judges. The three- and ten-second goals have not been timed with human operators.

## Matched screens

Open each image at its original size. The three judge columns compare the candidate with v1.19.1.

| Screen | Original | Released | Current best | Neon | Helium | Astra |
| --- | --- | --- | --- | --- | --- | --- |
| Queue at 320 px | [v0.132.1](v0.132.1/phone-small.png) | [v1.19.1](v1.19.1/phone-small.png) | [Candidate](candidate/phone-small.png) | Win | Win | Win |
| Automatic launch | [v0.132.1](v0.132.1/phone-qauto.png) | [v1.19.1](v1.19.1/phone-qauto.png) | [Candidate](candidate/phone-qauto.png) | Win | Win | Win |
| Ask before launching | [v0.132.1](v0.132.1/phone-queue.png) | [v1.19.1](v1.19.1/phone-queue.png) | [Candidate](candidate/phone-queue.png) | Win | Win | Win |
| Offline with a merge selected | [v0.132.1](v0.132.1/phone-offline.png) | [v1.19.1](v1.19.1/phone-offline.png) | [Candidate](candidate/phone-offline.png) | Win | Win | Win |
| Live with a merge selected | [v0.132.1](v0.132.1/phone-ready.png) | [v1.19.1](v1.19.1/phone-ready.png) | [Candidate](candidate/phone-ready.png) | Tie | Win | Tie |
| Short Workspace | [v0.132.1](v0.132.1/workspace.png) | [v1.19.1](v1.19.1/workspace.png) | [Candidate](candidate/workspace.png) | Win | Win | Win |
| Queue on desktop | [v0.132.1](v0.132.1/desktop-auto-light.png) | [v1.19.1](v1.19.1/desktop-auto-light.png) | [Candidate](candidate/desktop-auto-light.png) | Win | Win | Win |
| Dispatch on desktop | [v0.132.1](v0.132.1/busy.png) | [v1.19.1](v1.19.1/busy.png) | [Candidate](candidate/busy.png) | Tie | Win | Tie |
| Triage on a phone | [v0.132.1](v0.132.1/phone-triage.png) | [v1.19.1](v1.19.1/phone-triage.png) | [Candidate](candidate/phone-triage.png) | Tie | Win | Tie |
| Activity on a phone | [v0.132.1](v0.132.1/phone-activity.png) | [v1.19.1](v1.19.1/phone-activity.png) | [Candidate](candidate/phone-activity.png) | Tie | Win | Tie |

## Desktop disconnect

This additional comparison is outside the ten scored scenes. The board starts live, then the mock stream stays disconnected through a retry. The released board keeps a green Merge fill on two disabled actions. Both lose that fill on the candidate.

[Original](v0.132.1/offline.png) · [Released](v1.19.1/offline.png) · [Candidate](candidate/offline.png)

## Interaction examples

- [Dispatch opens on the oldest blocker](candidate/phone.png)
- [Ready in the light theme](candidate/phone-light.png)
- [Launch mode in Settings](candidate/ask-mode.png)
- [Launch off](candidate/phone-manual.png)
- [Inspect a slot](candidate/phone-slot.png)
- [Last five slots](candidate/fit-small-last.png)
- [Up next in a short pane](candidate/fit-jump.png)
- [Show all initiatives](candidate/fit-ini.png)
- [Offline on desktop](candidate/offline.png)
- [Forced colors](candidate/fit-high-contrast.png)

## What to look for

- The live board uses green for an available merge. On disconnect a previously ready request shows its last read time. The Reply and Ask first controls still let you draft text. You have to reconnect to send it. The release already painted a live, ready button green. The earlier capture with gray buttons came from an inconsistent stylesheet order.
- In Queue the amber diamond marks a pending decision. Blue check text means CI is in progress. Opening the decision or the launch setting does not send a reply, save a setting or start work.
- At 320 pixels the additional titles leave six of eleven slots on the first screen. Select **5 more** to reach the remaining slots. Scrolling down reveals the waiting queue.
- The selected view is marked by a fill and an edge. For a switch from Dispatch to Triage, Chromium reported a 340 ms edge transition on desktop and 412 ms on a phone. With reduced motion it reported 0 ms on both and showed only the two endpoints.
