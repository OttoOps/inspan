# T3 routing eval: F2

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $6.81 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 290 | 1243 | 1648 | 0 | 3181 | 62 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 14/15 | 3.9 (1.2, 3-6) | 4.9 | 17.2 (3.1) | 12593 | 12576 | 4454 | 33777 | 2 (hostInCatalog 1, executeRetry 1) | 0 | 0.210 |
| single | 6/6 | 3.3 (0.5, 3-4) | 4.3 | 10.6 (1.1) | 6678 | 6667 | 3752 | 29150 | 0 | 0 | 0.153 |
| host | 9/9 | 4.3 (1.0, 3-6) | 4.9 | 23.0 (22.2) | 1213 | 141 | 1578 | 28681 | 0 | 1 | 0.181 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.0 (0.8) | 146 | 0 | 0 | 24110 | 0 | 0 | 0.091 |
| upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.1 (0.1) | 17763 | 17763 | 3752 | 33085 | 0 | 0 | 0.187 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 2/3 | 5.0 (1.7, 3-6) | 5.7 | 18.9 (1.4) | 14310 | 14235 | 5480 | 36784 | 1 (hostInCatalog 1) | 0 | 0.238 |
| summarize-three | multi | 3/3 | 3.7 (1.2, 3-5) | 4.7 | 15.0 (2.0) | 6005 | 5995 | 3752 | 29329 | 1 (executeRetry 1) | 0 | 0.168 |
| failed-links | multi | 3/3 | 3.7 (1.2, 3-5) | 4.7 | 15.5 (3.2) | 3785 | 3785 | 4730 | 28939 | 0 | 0 | 0.166 |
| message-idle | multi | 3/3 | 4.3 (0.6, 4-5) | 5.3 | 21.1 (1.8) | 20815 | 20815 | 4554 | 38509 | 0 | 0 | 0.262 |
| running-by-project | multi | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 15.7 (2.4) | 18049 | 18049 | 3752 | 35326 | 0 | 0 | 0.215 |
| read-one | single | 3/3 | 3.7 (0.6, 3-4) | 4.7 | 11.4 (0.9) | 5042 | 5021 | 3752 | 28473 | 0 | 0 | 0.151 |
| rename-one | single | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 9.8 (0.5) | 8313 | 8313 | 3752 | 29826 | 0 | 0 | 0.155 |
| background-wait | host | 3/3 | 4.7 (0.6, 4-5) | 5.7 | 7.3 (0.4) | 386 | 67 | 419 | 25511 | 0 | 0 | 0.104 |
| delegate-codex | host | 3/3 | 3.3 (0.6, 3-4) | 4.3 | 12.4 (0.3) | 260 | 228 | 1942 | 25859 | 0 | 0 | 0.131 |
| chart-render | host | 3/3 | 5.0 (1.0, 4-6) | 4.7 | 49.2 (19.8) | 2994 | 127 | 2374 | 34675 | 0 | 1 | 0.308 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.4 (0.4) | 291 | 0 | 0 | 24229 | 0 | 0 | 0.092 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 5.6 (0.6) | 0 | 0 | 0 | 23992 | 0 | 0 | 0.091 |
| schwab-quote | upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.1 (0.1) | 17763 | 17763 | 3752 | 33085 | 0 | 0 | 0.187 |

## Call sequences

- `launch-in-project`
  - ToolSearch > ToolSearch > ToolSearch > search > execute > execute
  - ToolSearch > ToolSearch > Bash
  - ToolSearch > ToolSearch > ToolSearch > search > execute > execute
- `summarize-three`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > search! > ToolSearch > search > execute
- `failed-links`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > ToolSearch > search > execute > execute
- `message-idle`
  - ToolSearch > search > execute > execute
  - ToolSearch > ToolSearch > search > execute > execute
  - ToolSearch > search > execute > execute
- `running-by-project`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > search > execute
- `read-one`
  - ToolSearch > search > execute
  - ToolSearch > ToolSearch > search > execute
  - ToolSearch > ToolSearch > search > execute
- `rename-one`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > search > execute
- `background-wait`
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read
- `delegate-codex`
  - ToolSearch > ToolSearch > t3:delegate_task
  - ToolSearch > ToolSearch > t3:orchestrator_capabilities! > t3:delegate_task
  - ToolSearch > ToolSearch > t3:delegate_task
- `chart-render`
  - Skill > ToolSearch > Write > t3:html_preview > t3:html_render
  - Skill > ToolSearch > t3:html_preview > t3:html_render
  - Skill > ToolSearch > Read > Write! > t3:html_preview > t3:html_render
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
