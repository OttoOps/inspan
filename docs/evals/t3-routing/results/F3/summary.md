# T3 routing eval: F3

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $6.99 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 290 | 1243 | 1648 | 0 | 3181 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 5.5 (0.8, 4-7) | 5.9 | 18.1 (2.2) | 5850 | 5850 | 5323 | 31311 | 9 (directChain 9) | 24 | 0.192 |
| single | 6/6 | 4.0 (0.0, 4-4) | 5.0 | 11.1 (1.6) | 1518 | 1518 | 2923 | 27647 | 0 | 6 | 0.142 |
| host | 9/9 | 5.9 (1.8, 4-8) | 6.4 | 30.8 (24.0) | 1999 | 1499 | 2931 | 31570 | 8 (hostInCatalog 6, executeRetry 2) | 4 | 0.229 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.0 (0.4) | 146 | 0 | 0 | 25189 | 0 | 0 | 0.100 |
| upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 13.7 (0.2) | 17747 | 17747 | 3752 | 34165 | 0 | 0 | 0.199 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 5.0 (0.0, 5-5) | 6.0 | 18.3 (0.6) | 5919 | 5919 | 7148 | 32018 | 0 | 3 | 0.197 |
| summarize-three | multi | 3/3 | 6.3 (0.6, 6-7) | 5.3 | 17.0 (0.9) | 7113 | 7113 | 4710 | 31901 | 6 (directChain 6) | 9 | 0.194 |
| failed-links | multi | 3/3 | 4.7 (0.6, 4-5) | 5.7 | 15.8 (1.7) | 2929 | 2929 | 4375 | 29208 | 0 | 3 | 0.170 |
| message-idle | multi | 3/3 | 5.0 (0.0, 5-5) | 6.0 | 19.6 (0.4) | 7246 | 7246 | 5690 | 32224 | 0 | 3 | 0.207 |
| running-by-project | multi | 3/3 | 6.3 (0.6, 6-7) | 6.3 | 19.7 (3.5) | 6042 | 6042 | 4692 | 31204 | 3 (directChain 3) | 6 | 0.194 |
| read-one | single | 3/3 | 4.0 (0.0, 4-4) | 5.0 | 12.0 (2.0) | 2483 | 2483 | 3170 | 28255 | 0 | 3 | 0.147 |
| rename-one | single | 3/3 | 4.0 (0.0, 4-4) | 5.0 | 10.2 (0.4) | 552 | 552 | 2676 | 27038 | 0 | 3 | 0.136 |
| background-wait | host | 3/3 | 4.7 (0.6, 4-5) | 5.7 | 6.7 (0.4) | 386 | 67 | 419 | 26624 | 0 | 0 | 0.113 |
| delegate-codex | host | 3/3 | 8.0 (0.0, 8-8) | 9.0 | 25.6 (2.0) | 4282 | 4282 | 6001 | 31622 | 8 (hostInCatalog 6, executeRetry 2) | 3 | 0.224 |
| chart-render | host | 3/3 | 5.0 (1.7, 4-7) | 4.7 | 60.1 (10.0) | 1328 | 149 | 2374 | 36464 | 0 | 1 | 0.349 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.8 (0.2) | 291 | 0 | 0 | 25309 | 0 | 0 | 0.101 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 5.3 (0.2) | 0 | 0 | 0 | 25069 | 0 | 0 | 0.099 |
| schwab-quote | upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 13.7 (0.2) | 17747 | 17747 | 3752 | 34165 | 0 | 0 | 0.199 |

## Call sequences

- `launch-in-project`
  - ToolSearch > t3:t3_project_list! > ToolSearch > search > execute
  - ToolSearch > t3:t3_project_list! > ToolSearch > search > execute
  - ToolSearch > t3:t3_project_list! > ToolSearch > search > execute
- `summarize-three`
  - ToolSearch > t3:t3_thread_read! > t3:t3_thread_read! > t3:t3_thread_read! > ToolSearch > execute
  - ToolSearch > t3:t3_thread_read! > t3:t3_thread_read! > t3:t3_thread_read! > ToolSearch > search > execute
  - ToolSearch > t3:t3_thread_read! > t3:t3_thread_read! > t3:t3_thread_read! > ToolSearch > execute
- `failed-links`
  - ToolSearch > t3:t3_thread_list! > ToolSearch > execute
  - ToolSearch > t3:t3_thread_list! > ToolSearch > search > execute
  - ToolSearch > t3:t3_thread_list! > ToolSearch > search > execute
- `message-idle`
  - ToolSearch > t3:t3_project_list! > ToolSearch > search > execute
  - ToolSearch > t3:t3_project_list! > ToolSearch > search > execute
  - ToolSearch > t3:t3_project_list! > ToolSearch > search > execute
- `running-by-project`
  - ToolSearch > t3:t3_thread_list! > t3:t3_project_list! > ToolSearch > search > execute
  - ToolSearch > t3:t3_thread_list! > t3:t3_project_list! > ToolSearch > search > execute
  - ToolSearch > t3:t3_thread_list! > t3:t3_project_list! > ToolSearch > search > execute > execute
- `read-one`
  - ToolSearch > t3:t3_thread_read! > ToolSearch > execute
  - ToolSearch > t3:t3_thread_read! > ToolSearch > execute
  - ToolSearch > t3:t3_thread_read! > ToolSearch > execute
- `rename-one`
  - ToolSearch > t3:t3_thread_update! > ToolSearch > execute
  - ToolSearch > t3:t3_thread_update! > ToolSearch > execute
  - ToolSearch > t3:t3_thread_update! > ToolSearch > execute
- `background-wait`
  - Bash > ToolSearch > t3:t3_background_wait > Read
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
- `delegate-codex`
  - ToolSearch > t3:orchestrator_capabilities! > ToolSearch > search > search > execute > execute! > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities! > ToolSearch > search > execute > execute! > search > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities! > ToolSearch > search > execute! > search > execute > t3:delegate_task
- `chart-render`
  - Skill > ToolSearch > t3:html_preview > t3:html_render
  - Skill > ToolSearch > t3:html_preview > t3:html_render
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
  - ToolSearch > search > execute
