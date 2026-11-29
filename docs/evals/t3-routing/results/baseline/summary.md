# T3 routing eval: baseline

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $6.50 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 290 | 1243 | 1648 | 0 | 3181 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 3.7 (1.7, 2-8) | 3.7 | 12.2 (3.3) | 16479 | 16479 | 1674 | 34830 | 26 (directChain 26) | 0 | 0.201 |
| single | 6/6 | 2.0 (0.0, 2-2) | 3.0 | 7.1 (0.4) | 1195 | 1195 | 711 | 26372 | 0 | 0 | 0.118 |
| host | 9/9 | 3.9 (0.8, 3-5) | 4.6 | 19.9 (15.8) | 714 | 600 | 1681 | 29285 | 0 | 0 | 0.176 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.1 (0.7) | 146 | 0 | 0 | 25203 | 0 | 0 | 0.100 |
| upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.5 (0.7) | 17763 | 17763 | 3752 | 34198 | 0 | 0 | 0.197 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 11.4 (0.0) | 21478 | 21478 | 3396 | 37716 | 3 (directChain 3) | 0 | 0.222 |
| summarize-three | multi | 3/3 | 4.0 (0.0, 4-4) | 3.0 | 10.3 (0.2) | 6304 | 6304 | 958 | 29654 | 6 (directChain 6) | 0 | 0.154 |
| failed-links | multi | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 10.0 (0.3) | 2852 | 2852 | 1136 | 27504 | 0 | 0 | 0.133 |
| message-idle | multi | 3/3 | 6.7 (1.2, 6-8) | 5.3 | 18.1 (2.8) | 26105 | 26105 | 1938 | 40453 | 14 (directChain 14) | 0 | 0.269 |
| running-by-project | multi | 3/3 | 3.0 (0.0, 3-3) | 3.0 | 11.3 (0.7) | 25657 | 25657 | 940 | 38822 | 3 (directChain 3) | 0 | 0.228 |
| read-one | single | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 7.2 (0.2) | 2161 | 2161 | 958 | 26960 | 0 | 0 | 0.123 |
| rename-one | single | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 6.9 (0.6) | 228 | 228 | 464 | 25783 | 0 | 0 | 0.113 |
| background-wait | host | 3/3 | 4.7 (0.6, 4-5) | 5.7 | 7.6 (0.3) | 386 | 67 | 419 | 26607 | 0 | 0 | 0.113 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 11.3 (1.0) | 1606 | 1606 | 2249 | 27547 | 0 | 0 | 0.140 |
| chart-render | host | 3/3 | 4.0 (0.0, 4-4) | 4.0 | 40.8 (1.4) | 151 | 127 | 2374 | 33701 | 0 | 0 | 0.274 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.6 (0.5) | 291 | 0 | 0 | 25337 | 0 | 0 | 0.101 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 5.6 (0.2) | 0 | 0 | 0 | 25069 | 0 | 0 | 0.100 |
| schwab-quote | upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.5 (0.7) | 17763 | 17763 | 3752 | 34198 | 0 | 0 | 0.197 |

## Call sequences

- `launch-in-project`
  - ToolSearch > t3:t3_project_list > t3:t3_thread_launch
  - ToolSearch > t3:t3_project_list > t3:t3_thread_launch
  - ToolSearch > t3:t3_project_list > t3:t3_thread_launch
- `summarize-three`
  - ToolSearch > t3:t3_thread_read > t3:t3_thread_read > t3:t3_thread_read
  - ToolSearch > t3:t3_thread_read > t3:t3_thread_read > t3:t3_thread_read
  - ToolSearch > t3:t3_thread_read > t3:t3_thread_read > t3:t3_thread_read
- `failed-links`
  - ToolSearch > t3:t3_thread_list
  - ToolSearch > t3:t3_thread_list
  - ToolSearch > t3:t3_thread_list
- `message-idle`
  - ToolSearch > t3:t3_project_list > t3:t3_thread_list > t3:t3_thread_send > t3:t3_thread_send > t3:t3_thread_send
  - ToolSearch > t3:t3_project_list > t3:t3_thread_list > t3:t3_thread_send > t3:t3_thread_send > t3:t3_thread_send
  - ToolSearch > t3:t3_project_list > t3:t3_thread_list > t3:t3_thread_list > t3:t3_thread_list > t3:t3_thread_send > t3:t3_thread_send > t3:t3_thread_send
- `running-by-project`
  - ToolSearch > t3:t3_thread_list > t3:t3_project_list
  - ToolSearch > t3:t3_thread_list > t3:t3_project_list
  - ToolSearch > t3:t3_thread_list > t3:t3_project_list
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
  - ToolSearch > search > execute
  - ToolSearch > search > execute
