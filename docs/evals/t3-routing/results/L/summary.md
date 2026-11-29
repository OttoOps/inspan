# T3 routing eval: L

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $5.25 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 545 | 1301 | 2338 | 0 | 4184 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 1.0 (0.0, 1-1) | 2.0 | 8.6 (1.2) | 1111 | 1111 | 0 | 27482 | 0 | 0 | 0.121 |
| single | 6/6 | 1.2 (0.4, 1-2) | 2.2 | 6.2 (2.2) | 514 | 514 | 0 | 26991 | 0 | 0 | 0.111 |
| host | 9/9 | 3.9 (0.8, 3-5) | 4.6 | 18.7 (15.1) | 714 | 600 | 1681 | 30478 | 0 | 0 | 0.175 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.2 (0.7) | 146 | 0 | 0 | 26458 | 0 | 0 | 0.102 |
| upstream | 3/3 | 3.7 (0.6, 3-4) | 4.7 | 12.7 (1.2) | 18116 | 18116 | 1598 | 34718 | 2 (executeRetry 2) | 0 | 0.195 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.0 (0.5) | 485 | 485 | 0 | 27037 | 0 | 0 | 0.113 |
| summarize-three | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.8 (1.1) | 1765 | 1765 | 0 | 27981 | 0 | 0 | 0.129 |
| failed-links | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 8.6 (0.3) | 1468 | 1468 | 0 | 27558 | 0 | 0 | 0.121 |
| message-idle | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.1 (1.4) | 644 | 644 | 0 | 27300 | 0 | 0 | 0.122 |
| running-by-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 8.4 (0.9) | 1191 | 1191 | 0 | 27536 | 0 | 0 | 0.119 |
| read-one | single | 3/3 | 1.3 (0.6, 1-2) | 2.3 | 6.4 (2.6) | 769 | 769 | 0 | 27088 | 0 | 0 | 0.112 |
| rename-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 6.0 (2.2) | 258 | 258 | 0 | 26893 | 0 | 0 | 0.109 |
| background-wait | host | 3/3 | 4.7 (0.6, 4-5) | 5.7 | 6.7 (0.7) | 386 | 67 | 419 | 27898 | 0 | 0 | 0.116 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 10.7 (0.9) | 1606 | 1606 | 2249 | 28822 | 0 | 0 | 0.141 |
| chart-render | host | 3/3 | 4.0 (0.0, 4-4) | 4.0 | 38.7 (1.7) | 151 | 127 | 2374 | 34714 | 0 | 0 | 0.269 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.7 (0.2) | 291 | 0 | 0 | 26578 | 0 | 0 | 0.102 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 5.7 (0.7) | 0 | 0 | 0 | 26338 | 0 | 0 | 0.101 |
| schwab-quote | upstream | 3/3 | 3.7 (0.6, 3-4) | 4.7 | 12.7 (1.2) | 18116 | 18116 | 1598 | 34718 | 2 (executeRetry 2) | 0 | 0.195 |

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
  - execute > execute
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
  - search! > ToolSearch > search > execute
