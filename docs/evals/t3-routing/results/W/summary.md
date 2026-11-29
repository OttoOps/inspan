# T3 routing eval: W

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $5.87 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 545 | 1301 | 2377 | 0 | 4223 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 1.0 (0.0, 1-1) | 2.0 | 8.4 (1.1) | 989 | 989 | 0 | 27381 | 0 | 0 | 0.143 |
| single | 6/6 | 1.0 (0.0, 1-1) | 2.0 | 5.3 (0.4) | 547 | 547 | 0 | 26927 | 0 | 0 | 0.107 |
| host | 9/9 | 4.7 (1.4, 3-7) | 5.2 | 30.1 (35.0) | 1754 | 627 | 1681 | 31878 | 0 | 2 | 0.211 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.3 (0.9) | 146 | 0 | 0 | 26477 | 0 | 0 | 0.102 |
| upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.9 (0.8) | 17747 | 17747 | 1598 | 34551 | 0 | 0 | 0.192 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.6 (0.5) | 375 | 375 | 0 | 27010 | 0 | 0 | 0.233 |
| summarize-three | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.5 (1.3) | 2299 | 2299 | 0 | 28186 | 0 | 0 | 0.129 |
| failed-links | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.6 (0.7) | 1406 | 1406 | 0 | 27458 | 0 | 0 | 0.118 |
| message-idle | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.5 (0.4) | 607 | 607 | 0 | 27309 | 0 | 0 | 0.122 |
| running-by-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 8.1 (1.1) | 261 | 261 | 0 | 26942 | 0 | 0 | 0.113 |
| read-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 5.6 (0.2) | 854 | 854 | 0 | 27075 | 0 | 0 | 0.110 |
| rename-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 5.0 (0.2) | 239 | 239 | 0 | 26779 | 0 | 0 | 0.105 |
| background-wait | host | 3/3 | 5.0 (0.0, 5-5) | 5.7 | 6.7 (0.3) | 400 | 81 | 419 | 27940 | 0 | 0 | 0.115 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 11.2 (0.3) | 1606 | 1606 | 2249 | 28833 | 0 | 0 | 0.141 |
| chart-render | host | 3/3 | 6.0 (1.0, 5-7) | 6.0 | 72.5 (29.1) | 3255 | 193 | 2374 | 38863 | 0 | 2 | 0.378 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.5 (0.1) | 291 | 0 | 0 | 26597 | 0 | 0 | 0.102 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 6.1 (0.6) | 0 | 0 | 0 | 26357 | 0 | 0 | 0.102 |
| schwab-quote | upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.9 (0.8) | 17747 | 17747 | 1598 | 34551 | 0 | 0 | 0.192 |

## Call sequences

- `launch-in-project`
  - execute
  - execute
  - execute
- `summarize-three`
  - execute
  - execute
  - execute
- `failed-links`
  - execute
  - execute
  - execute
- `message-idle`
  - execute
  - execute
  - execute
- `running-by-project`
  - execute
  - execute
  - execute
- `read-one`
  - execute
  - execute
  - execute
- `rename-one`
  - execute
  - execute
  - execute
- `background-wait`
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
- `delegate-codex`
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
- `chart-render`
  - Skill > ToolSearch > t3:html_preview > t3:html_preview > t3:html_render
  - Skill > ToolSearch > t3:html_preview > Bash! > t3:html_preview > t3:html_render
  - Skill > ToolSearch > Read > Write! > t3:html_preview > t3:html_preview > t3:html_render
- `explain-code`
  - Read
  - Read
  - Read
- `rust-thread`
  - (no tool calls)
  - (no tool calls)
  - (no tool calls)
- `schwab-quote`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > search > execute
