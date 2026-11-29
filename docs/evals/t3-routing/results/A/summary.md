# T3 routing eval: A

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $6.61 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 545 | 1243 | 1648 | 0 | 3436 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 3.9 (0.9, 2-5) | 4.9 | 18.1 (3.4) | 6259 | 6259 | 3578 | 30609 | 9 (executeRetry 9) | 0 | 0.181 |
| single | 6/6 | 2.0 (0.0, 2-2) | 3.0 | 8.7 (0.9) | 1195 | 1195 | 711 | 26551 | 0 | 0 | 0.121 |
| host | 9/9 | 4.2 (1.1, 3-6) | 4.8 | 30.9 (33.8) | 884 | 607 | 1681 | 30580 | 0 | 2 | 0.212 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.6 (0.9) | 146 | 0 | 0 | 25273 | 0 | 0 | 0.101 |
| upstream | 3/3 | 4.3 (1.5, 3-6) | 5.3 | 16.3 (4.9) | 20809 | 20809 | 2501 | 35280 | 2 (executeRetry 2) | 0 | 0.217 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 3.7 (0.6, 3-4) | 4.7 | 18.7 (3.7) | 6383 | 6383 | 3752 | 30553 | 2 (executeRetry 2) | 0 | 0.176 |
| summarize-three | multi | 3/3 | 3.3 (0.6, 3-4) | 4.3 | 16.6 (1.0) | 6039 | 6039 | 3752 | 30446 | 1 (executeRetry 1) | 0 | 0.175 |
| failed-links | multi | 3/3 | 3.7 (1.5, 2-5) | 4.7 | 15.1 (5.2) | 3957 | 3957 | 2880 | 29024 | 2 (executeRetry 2) | 0 | 0.161 |
| message-idle | multi | 3/3 | 4.7 (0.6, 4-5) | 5.7 | 22.0 (0.7) | 8598 | 8598 | 3752 | 32269 | 2 (executeRetry 2) | 0 | 0.208 |
| running-by-project | multi | 3/3 | 4.0 (1.0, 3-5) | 5.0 | 17.8 (0.7) | 6317 | 6317 | 3752 | 30754 | 2 (executeRetry 2) | 0 | 0.183 |
| read-one | single | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 8.8 (1.2) | 2161 | 2161 | 958 | 27135 | 0 | 0 | 0.126 |
| rename-one | single | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 8.6 (0.7) | 228 | 228 | 464 | 25967 | 0 | 0 | 0.116 |
| background-wait | host | 3/3 | 4.7 (0.6, 4-5) | 5.3 | 7.8 (0.8) | 386 | 67 | 419 | 26667 | 0 | 0 | 0.113 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.6 (1.4) | 1606 | 1606 | 2249 | 27607 | 0 | 0 | 0.140 |
| chart-render | host | 3/3 | 5.0 (1.0, 4-6) | 5.0 | 72.2 (26.6) | 658 | 149 | 2374 | 37468 | 0 | 2 | 0.384 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 5.0 (0.7) | 291 | 0 | 0 | 25391 | 0 | 0 | 0.101 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 6.2 (0.6) | 0 | 0 | 0 | 25154 | 0 | 0 | 0.101 |
| schwab-quote | upstream | 3/3 | 4.3 (1.5, 3-6) | 5.3 | 16.3 (4.9) | 20809 | 20809 | 2501 | 35280 | 2 (executeRetry 2) | 0 | 0.217 |

## Call sequences

- `launch-in-project`
  - ToolSearch > search > execute
  - search! > ToolSearch > search > execute
  - search! > ToolSearch > search > execute
- `summarize-three`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - search! > ToolSearch > search > execute
- `failed-links`
  - ToolSearch > t3:t3_thread_list
  - search! > ToolSearch > search > execute > execute
  - search! > ToolSearch > search > execute
- `message-idle`
  - ToolSearch > search > execute > execute
  - search! > ToolSearch > search > execute > execute
  - search! > ToolSearch > search > execute > execute
- `running-by-project`
  - search! > ToolSearch > search > execute > execute
  - search! > ToolSearch > search > execute
  - ToolSearch > search > execute
- `read-one`
  - ToolSearch > t3:t3_thread_read
  - ToolSearch > t3:t3_thread_read
  - ToolSearch > t3:t3_thread_read
- `rename-one`
  - ToolSearch > t3:t3_thread_update
  - ToolSearch > t3:t3_thread_update
  - ToolSearch > t3:t3_thread_update
- `background-wait`
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read
- `delegate-codex`
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
- `chart-render`
  - Skill > ToolSearch > t3:html_preview > t3:html_render
  - Skill > ToolSearch > Write! > t3:html_preview > t3:html_render
  - Skill > ToolSearch > t3:html_preview > t3:html_preview > Write! > t3:html_render
- `explain-code`
  - Read
  - Read
  - Read
- `rust-thread`
  - (no tool calls)
  - (no tool calls)
  - (no tool calls)
- `schwab-quote`
  - search! > ToolSearch > search > execute
  - search! > search > search > search > search > execute
  - ToolSearch > search > execute
