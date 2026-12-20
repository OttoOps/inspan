# Glance on a phone

Open [the interactive prototype](glance-prototype.html) directly in a browser. Pick **Demo** and choose **Waiting on you** to see a board with four decisions and no running workers. The demo uses six fixed examples, makes no network requests and keeps replies in memory. Changing examples resets replies and drafts.

- Each ring represents one initiative. The outer ring corresponds to the first name. The center counts completed tasks across the three initiatives. Select the rings for all three summaries, or a name for the work and blockers behind it.
- Select the amber question to review decisions, try a reply and undo it. No action affects an actual project.
- Drag across **Last hour** or use the arrow keys to inspect two-minute intervals. Tap a bar or press Enter to view the corresponding events. **See all** opens the complete hour. Bar height is relative to the busiest interval in that hour. A missing history feed has its own state.

## First-screen results

The benchmark counts five visible answers for each of six scenarios at 320 × 568, 390 × 844 and 430 × 932. Each row below covers 18 screens. The baseline uses the v0.120.0 web app with Glance already selected. Both views get the same sample counts, questions, progress and event times. The test checks visible words after layout and saves screenshots. It excludes hidden, clipped and offscreen text.

| Answer | v0.120.0 | Prototype |
| --- | ---: | ---: |
| Running worker count | 18 | 18 |
| First initiative name and completed fraction | 15 | 18 |
| A blocked initiative by name or explicit absence of blockers | 0 | 18 |
| Decision count and first question, or no decisions | 9 | 18 |
| Last-hour starts and merges, quiet or unknown | 18 | 18 |
| Total | 60 / 90 | 90 / 90 |

The release omits completed initiatives in the quiet example. It also shows a reference in place of a question and leaves the reader to infer blocker status. The prototype eliminated all 30 missing answers in these fixtures. This measures visibility. Timing how long a person takes to understand the display would require a separate reading test.

The prototype covers three initiatives per example, each with a known total. More initiatives, unknown totals, streaming updates, real replies and integration with Dispatch remain outside this design trial. Only the standalone preview uses the new styling. The installed board and its desktop layout are unchanged.

## Reproduce

Use this branch with Node 24 and Playwright Chromium installed. Commit `973973cd0` froze the fixtures and first-screen test before the dashboard was built. The fixture digest is checked on every run.

```sh
npm --prefix web ci
npm --prefix web run build
export E2E_PREBUILT=1 E2E_PORT=42861
GLANCE_BASELINE=1 npm --prefix web run e2e -- glance-first-screen.spec.ts --project=phone
npm --prefix web run e2e -- glance-first-screen.spec.ts --project=phone
npm --prefix web run e2e -- glance-prototype.spec.ts
npm --prefix web run typecheck
npm --prefix web run e2e:check-shards
npm --prefix web test -- --maxWorkers=3 --testTimeout=25000
npm --prefix web run e2e -- dispatch.spec.ts glance.spec.ts glance-load.spec.ts settings.spec.ts layouts.spec.ts focus.spec.ts --workers=4
```

The clean rerun reproduced both scores and passed all ten prototype interaction cases. The production build, typecheck, shard check and 2,767 unit tests passed. Six existing browser suites passed 252 cases and skipped 222 by device profile.
