# T3 routing eval: C

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $6.30 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 545 | 1301 | 2338 | 0 | 4184 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 2.7 (0.9, 2-4) | 3.7 | 12.5 (1.7) | 3420 | 3420 | 4212 | 29367 | 7 (executeRetry 6, directChain 1) | 0 | 0.159 |
| single | 6/6 | 2.0 (0.0, 2-2) | 3.0 | 7.0 (0.4) | 1195 | 1195 | 711 | 26537 | 0 | 0 | 0.121 |
| host | 9/9 | 4.2 (1.3, 3-7) | 4.9 | 28.3 (32.0) | 1302 | 603 | 1681 | 30716 | 0 | 2 | 0.214 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.2 (0.6) | 146 | 0 | 0 | 25274 | 0 | 0 | 0.101 |
| upstream | 3/3 | 4.0 (1.7, 3-6) | 5.0 | 14.9 (3.4) | 20195 | 20195 | 3007 | 35247 | 2 (executeRetry 2) | 0 | 0.217 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 2.7 (0.6, 2-3) | 3.7 | 11.1 (0.8) | 7705 | 7705 | 4139 | 31406 | 2 (executeRetry 1, directChain 1) | 0 | 0.171 |
| summarize-three | multi | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 11.7 (0.3) | 1612 | 1612 | 4511 | 28671 | 0 | 0 | 0.151 |
| failed-links | multi | 3/3 | 3.3 (1.2, 2-4) | 4.3 | 13.0 (2.7) | 3710 | 3710 | 3386 | 29021 | 2 (executeRetry 2) | 0 | 0.159 |
| message-idle | multi | 3/3 | 2.3 (0.6, 2-3) | 3.3 | 13.2 (0.9) | 846 | 846 | 4511 | 28375 | 1 (executeRetry 1) | 0 | 0.153 |
| running-by-project | multi | 3/3 | 3.3 (1.2, 2-4) | 4.3 | 13.4 (2.6) | 3228 | 3228 | 4511 | 29364 | 2 (executeRetry 2) | 0 | 0.163 |
| read-one | single | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 7.0 (0.3) | 2161 | 2161 | 958 | 27120 | 0 | 0 | 0.126 |
| rename-one | single | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 7.1 (0.5) | 228 | 228 | 464 | 25954 | 0 | 0 | 0.116 |
| background-wait | host | 3/3 | 4.3 (0.6, 4-5) | 5.3 | 6.4 (0.5) | 373 | 54 | 419 | 26587 | 0 | 0 | 0.113 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 11.3 (0.6) | 1606 | 1606 | 2249 | 27680 | 0 | 0 | 0.142 |
| chart-render | host | 3/3 | 5.3 (1.5, 4-7) | 5.3 | 67.1 (26.0) | 1927 | 149 | 2374 | 37880 | 0 | 2 | 0.387 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.7 (0.2) | 291 | 0 | 0 | 25392 | 0 | 0 | 0.101 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 5.7 (0.3) | 0 | 0 | 0 | 25156 | 0 | 0 | 0.101 |
| schwab-quote | upstream | 3/3 | 4.0 (1.7, 3-6) | 5.0 | 14.9 (3.4) | 20195 | 20195 | 3007 | 35247 | 2 (executeRetry 2) | 0 | 0.217 |

## Call sequences

- `launch-in-project`
  - ToolSearch > execute
  - ToolSearch > t3:t3_project_list > t3:t3_thread_launch
  - search! > ToolSearch > execute
- `summarize-three`
  - ToolSearch > execute
  - ToolSearch > execute
  - ToolSearch > execute
- `failed-links`
  - ToolSearch > t3:t3_thread_list
  - search! > ToolSearch > search > execute
  - search! > ToolSearch > search > execute
- `message-idle`
  - ToolSearch > execute
  - search! > ToolSearch > execute
  - ToolSearch > execute
- `running-by-project`
  - ToolSearch > execute
  - search! > ToolSearch > search > execute
  - search! > ToolSearch > search > execute
- `read-one`
  - ToolSearch > t3:t3_thread_read
  - ToolSearch > t3:t3_thread_read
  - ToolSearch > t3:t3_thread_read
- `rename-one`
  - ToolSearch > t3:t3_thread_update
  - ToolSearch > t3:t3_thread_update
  - ToolSearch > t3:t3_thread_update
- `background-wait`
  - Bash > ToolSearch > t3:t3_background_wait > Read
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read
- `delegate-codex`
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
- `chart-render`
  - Skill > ToolSearch > t3:html_preview > t3:html_render
  - Skill > ToolSearch > Write! > t3:html_preview > t3:html_render
  - Skill > ToolSearch > Bash > Write! > t3:html_preview > t3:html_preview > t3:html_render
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
  - search! > search > search > execute! > execute > execute
