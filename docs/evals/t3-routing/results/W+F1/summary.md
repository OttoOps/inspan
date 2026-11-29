# T3 routing eval: W+F1

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $5.24 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 545 | 1301 | 2377 | 0 | 4223 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 1.1 (0.3, 1-2) | 2.1 | 8.8 (1.8) | 1010 | 1010 | 0 | 27668 | 0 | 0 | 0.123 |
| single | 6/6 | 1.0 (0.0, 1-1) | 2.0 | 5.0 (0.3) | 504 | 504 | 0 | 27048 | 0 | 0 | 0.108 |
| host | 9/9 | 4.1 (0.9, 3-5) | 4.6 | 18.3 (14.1) | 746 | 600 | 1681 | 30451 | 0 | 0 | 0.172 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.2 (0.5) | 146 | 0 | 0 | 26662 | 0 | 0 | 0.103 |
| upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 13.4 (0.8) | 17747 | 17747 | 1598 | 34739 | 0 | 0 | 0.193 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.5 (0.9) | 243 | 243 | 0 | 27179 | 0 | 0 | 0.115 |
| summarize-three | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.4 (0.0) | 1825 | 1825 | 0 | 28158 | 0 | 0 | 0.129 |
| failed-links | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.7 (0.7) | 726 | 726 | 0 | 27348 | 0 | 0 | 0.118 |
| message-idle | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.8 (0.7) | 653 | 653 | 0 | 27607 | 0 | 0 | 0.126 |
| running-by-project | multi | 3/3 | 1.3 (0.6, 1-2) | 2.3 | 9.8 (3.5) | 1604 | 1604 | 0 | 28050 | 0 | 0 | 0.129 |
| read-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 5.1 (0.3) | 768 | 768 | 0 | 27149 | 0 | 0 | 0.109 |
| rename-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.9 (0.2) | 239 | 239 | 0 | 26947 | 0 | 0 | 0.107 |
| background-wait | host | 3/3 | 4.7 (0.6, 4-5) | 5.3 | 6.8 (0.5) | 386 | 67 | 419 | 28046 | 0 | 0 | 0.116 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 11.6 (1.4) | 1606 | 1606 | 2249 | 29046 | 0 | 0 | 0.144 |
| chart-render | host | 3/3 | 4.7 (0.6, 4-5) | 4.3 | 36.4 (5.5) | 245 | 127 | 2374 | 34262 | 0 | 0 | 0.255 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.7 (0.3) | 291 | 0 | 0 | 26781 | 0 | 0 | 0.103 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 5.6 (0.2) | 0 | 0 | 0 | 26543 | 0 | 0 | 0.102 |
| schwab-quote | upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 13.4 (0.8) | 17747 | 17747 | 1598 | 34739 | 0 | 0 | 0.193 |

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
  - execute > execute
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
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
- `chart-render`
  - Skill > ToolSearch > Write > t3:html_preview > t3:html_render
  - Skill > ToolSearch > Write > t3:html_preview > t3:html_render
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
