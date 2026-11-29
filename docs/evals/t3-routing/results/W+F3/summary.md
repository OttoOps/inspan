# T3 routing eval: W+F3

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $5.45 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 545 | 1301 | 2377 | 0 | 4223 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 1.1 (0.3, 1-2) | 2.1 | 8.7 (1.4) | 1004 | 1004 | 0 | 27397 | 0 | 0 | 0.120 |
| single | 6/6 | 1.0 (0.0, 1-1) | 2.0 | 5.2 (0.5) | 887 | 887 | 0 | 27101 | 0 | 0 | 0.109 |
| host | 9/9 | 4.4 (0.7, 4-6) | 5.0 | 26.2 (25.9) | 914 | 718 | 1681 | 31427 | 0 | 4 | 0.203 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 4.9 (0.5) | 146 | 0 | 0 | 26479 | 0 | 0 | 0.101 |
| upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 13.1 (0.6) | 17467 | 17467 | 1598 | 34475 | 0 | 0 | 0.191 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.0 (0.2) | 656 | 656 | 0 | 27088 | 0 | 0 | 0.112 |
| summarize-three | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.5 (1.1) | 1970 | 1970 | 0 | 27963 | 0 | 0 | 0.127 |
| failed-links | multi | 3/3 | 1.3 (0.6, 1-2) | 2.3 | 9.7 (1.1) | 1506 | 1506 | 0 | 27646 | 0 | 0 | 0.124 |
| message-idle | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.9 (0.4) | 653 | 653 | 0 | 27390 | 0 | 0 | 0.124 |
| running-by-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.6 (0.4) | 232 | 232 | 0 | 26895 | 0 | 0 | 0.111 |
| read-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 5.4 (0.4) | 1535 | 1535 | 0 | 27403 | 0 | 0 | 0.111 |
| rename-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 5.1 (0.6) | 239 | 239 | 0 | 26800 | 0 | 0 | 0.106 |
| background-wait | host | 3/3 | 4.7 (0.6, 4-5) | 5.3 | 6.8 (0.4) | 386 | 67 | 419 | 27857 | 0 | 0 | 0.114 |
| delegate-codex | host | 3/3 | 4.0 (0.0, 4-4) | 5.0 | 14.6 (1.4) | 1939 | 1939 | 2249 | 29298 | 0 | 3 | 0.157 |
| chart-render | host | 3/3 | 4.7 (1.2, 4-6) | 4.7 | 57.2 (22.0) | 415 | 149 | 2374 | 37127 | 0 | 1 | 0.340 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.5 (0.1) | 291 | 0 | 0 | 26598 | 0 | 0 | 0.101 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 5.3 (0.2) | 0 | 0 | 0 | 26359 | 0 | 0 | 0.100 |
| schwab-quote | upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 13.1 (0.6) | 17467 | 17467 | 1598 | 34475 | 0 | 0 | 0.191 |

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
  - execute > execute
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
  - Bash > ToolSearch > t3:t3_background_wait > Read
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
- `delegate-codex`
  - ToolSearch > t3:orchestrator_capabilities! > execute > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities! > execute > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities! > execute > t3:delegate_task
- `chart-render`
  - Skill > ToolSearch > t3:html_preview > t3:html_render
  - Skill > ToolSearch > t3:html_preview > t3:html_render
  - Skill > ToolSearch > t3:html_preview > Bash! > t3:html_preview > t3:html_render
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
