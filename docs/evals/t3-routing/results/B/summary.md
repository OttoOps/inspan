# T3 routing eval: B

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $6.35 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 545 | 1301 | 1821 | 0 | 3667 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 3.8 (0.7, 3-5) | 4.8 | 15.9 (2.8) | 7118 | 7118 | 3944 | 31132 | 10 (executeRetry 9, directChain 1) | 0 | 0.184 |
| single | 6/6 | 2.0 (0.0, 2-2) | 3.0 | 7.2 (0.6) | 1195 | 1195 | 711 | 26502 | 0 | 0 | 0.120 |
| host | 9/9 | 3.9 (0.8, 3-5) | 4.4 | 20.9 (17.2) | 714 | 600 | 1681 | 29471 | 0 | 0 | 0.180 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.0 (0.8) | 146 | 0 | 0 | 25275 | 0 | 0 | 0.101 |
| upstream | 3/3 | 4.0 (1.0, 3-5) | 5.0 | 16.7 (3.3) | 20284 | 20284 | 2655 | 35247 | 2 (executeRetry 2) | 0 | 0.217 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 3.3 (0.6, 3-4) | 4.3 | 13.5 (1.9) | 11133 | 11133 | 3787 | 32938 | 2 (executeRetry 1, directChain 1) | 0 | 0.191 |
| summarize-three | multi | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 14.3 (0.2) | 5563 | 5563 | 3983 | 30298 | 0 | 0 | 0.172 |
| failed-links | multi | 3/3 | 4.3 (0.6, 4-5) | 5.3 | 15.7 (2.6) | 4773 | 4773 | 3983 | 29845 | 3 (executeRetry 3) | 0 | 0.175 |
| message-idle | multi | 3/3 | 4.3 (0.6, 4-5) | 5.3 | 20.4 (0.9) | 7995 | 7995 | 3983 | 31982 | 2 (executeRetry 2) | 0 | 0.203 |
| running-by-project | multi | 3/3 | 4.0 (0.0, 4-4) | 5.0 | 15.8 (0.9) | 6125 | 6125 | 3983 | 30597 | 3 (executeRetry 3) | 0 | 0.178 |
| read-one | single | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 7.5 (0.7) | 2161 | 2161 | 958 | 27105 | 0 | 0 | 0.125 |
| rename-one | single | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 7.0 (0.5) | 228 | 228 | 464 | 25900 | 0 | 0 | 0.114 |
| background-wait | host | 3/3 | 4.7 (0.6, 4-5) | 5.3 | 7.3 (0.4) | 386 | 67 | 419 | 26677 | 0 | 0 | 0.114 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 11.7 (1.5) | 1606 | 1606 | 2249 | 27654 | 0 | 0 | 0.141 |
| chart-render | host | 3/3 | 4.0 (0.0, 4-4) | 4.0 | 43.6 (1.8) | 151 | 127 | 2374 | 34080 | 0 | 0 | 0.284 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.4 (0.2) | 291 | 0 | 0 | 25396 | 0 | 0 | 0.101 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 5.6 (0.7) | 0 | 0 | 0 | 25155 | 0 | 0 | 0.101 |
| schwab-quote | upstream | 3/3 | 4.0 (1.0, 3-5) | 5.0 | 16.7 (3.3) | 20284 | 20284 | 2655 | 35247 | 2 (executeRetry 2) | 0 | 0.217 |

## Call sequences

- `launch-in-project`
  - ToolSearch > t3:t3_project_list > t3:t3_thread_launch
  - ToolSearch > search > execute
  - search! > ToolSearch > search > execute
- `summarize-three`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > search > execute
- `failed-links`
  - search! > ToolSearch > search > execute
  - search! > ToolSearch > search > execute
  - search! > ToolSearch > search > execute > execute
- `message-idle`
  - search! > ToolSearch > search > execute
  - ToolSearch > search > execute > execute
  - search! > ToolSearch > search > execute > execute
- `running-by-project`
  - search! > ToolSearch > search > execute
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
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
- `delegate-codex`
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
- `chart-render`
  - Skill > ToolSearch > t3:html_preview > t3:html_render
  - Skill > ToolSearch > t3:html_preview > t3:html_render
  - Skill > ToolSearch > t3:html_preview > t3:html_render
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
  - search! > ToolSearch > search > execute
  - search! > search > search > search > execute
