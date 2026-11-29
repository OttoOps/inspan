# T3 routing eval: E

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $5.73 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 545 | 1301 | 2377 | 600 | 4823 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 1.0 (0.0, 1-1) | 2.0 | 9.3 (1.5) | 625 | 625 | 0 | 27687 | 0 | 0 | 0.123 |
| single | 6/6 | 1.8 (0.4, 1-2) | 2.8 | 7.1 (0.5) | 955 | 955 | 551 | 27902 | 0 | 0 | 0.121 |
| host | 9/9 | 4.8 (1.6, 3-7) | 5.1 | 28.2 (29.1) | 1288 | 619 | 1681 | 32205 | 0 | 2 | 0.215 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.6 (0.8) | 146 | 0 | 0 | 26867 | 0 | 0 | 0.105 |
| upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.9 (0.9) | 17468 | 17468 | 1598 | 34920 | 0 | 0 | 0.195 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.8 (0.3) | 243 | 243 | 0 | 27385 | 0 | 0 | 0.116 |
| summarize-three | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 11.1 (0.8) | 1390 | 1390 | 0 | 28172 | 0 | 0 | 0.131 |
| failed-links | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 10.2 (0.4) | 650 | 650 | 0 | 27776 | 0 | 0 | 0.126 |
| message-idle | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.6 (0.9) | 617 | 617 | 0 | 27731 | 0 | 0 | 0.126 |
| running-by-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.9 (1.3) | 226 | 226 | 0 | 27374 | 0 | 0 | 0.117 |
| read-one | single | 3/3 | 1.7 (0.6, 1-2) | 2.7 | 7.0 (0.7) | 1683 | 1683 | 639 | 28281 | 0 | 0 | 0.124 |
| rename-one | single | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 7.1 (0.3) | 228 | 228 | 464 | 27522 | 0 | 0 | 0.119 |
| background-wait | host | 3/3 | 5.0 (0.0, 5-5) | 5.7 | 7.1 (0.3) | 400 | 81 | 419 | 28378 | 0 | 0 | 0.118 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.1 (1.7) | 1606 | 1606 | 2249 | 29343 | 0 | 0 | 0.148 |
| chart-render | host | 3/3 | 6.3 (1.2, 5-7) | 5.7 | 65.5 (15.7) | 1857 | 171 | 2374 | 38893 | 0 | 2 | 0.379 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.9 (0.5) | 291 | 0 | 0 | 26988 | 0 | 0 | 0.105 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 6.2 (0.2) | 0 | 0 | 0 | 26747 | 0 | 0 | 0.105 |
| schwab-quote | upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.9 (0.9) | 17468 | 17468 | 1598 | 34920 | 0 | 0 | 0.195 |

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
  - ToolSearch > t3:t3_thread_read
  - ToolSearch > t3:t3_thread_read
  - execute
- `rename-one`
  - ToolSearch > t3:t3_thread_update
  - ToolSearch > t3:t3_thread_update
  - ToolSearch > t3:t3_thread_update
- `background-wait`
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
- `delegate-codex`
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
- `chart-render`
  - Skill > ToolSearch > Write > t3:html_preview > Edit > t3:html_preview > t3:html_render
  - Skill > ToolSearch > Bash > Write! > t3:html_preview > t3:html_preview > t3:html_render
  - Skill > ToolSearch > Write! > t3:html_preview > t3:html_render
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
