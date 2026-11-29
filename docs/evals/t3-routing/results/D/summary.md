# T3 routing eval: D

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $5.68 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 545 | 1301 | 2489 | 0 | 4335 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 1.1 (0.3, 1-2) | 2.1 | 8.1 (1.4) | 1157 | 1157 | 0 | 27485 | 0 | 0 | 0.143 |
| single | 6/6 | 1.0 (0.0, 1-1) | 2.0 | 5.6 (0.2) | 547 | 547 | 0 | 26955 | 0 | 0 | 0.107 |
| host | 9/9 | 4.1 (0.9, 3-5) | 4.7 | 23.1 (21.9) | 726 | 612 | 1681 | 31020 | 0 | 0 | 0.190 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.4 (0.9) | 146 | 0 | 0 | 26513 | 0 | 0 | 0.101 |
| upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.9 (0.5) | 17771 | 17771 | 1598 | 34624 | 0 | 0 | 0.192 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 6.6 (0.3) | 401 | 401 | 0 | 26984 | 0 | 0 | 0.231 |
| summarize-three | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.1 (0.4) | 2173 | 2173 | 0 | 28167 | 0 | 0 | 0.128 |
| failed-links | multi | 3/3 | 1.3 (0.6, 1-2) | 2.3 | 9.8 (1.5) | 2455 | 2455 | 0 | 28263 | 0 | 0 | 0.130 |
| message-idle | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.8 (0.4) | 594 | 594 | 0 | 27150 | 0 | 0 | 0.116 |
| running-by-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.1 (0.6) | 162 | 162 | 0 | 26859 | 0 | 0 | 0.110 |
| read-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 5.6 (0.2) | 854 | 854 | 0 | 27087 | 0 | 0 | 0.109 |
| rename-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 5.5 (0.3) | 239 | 239 | 0 | 26822 | 0 | 0 | 0.106 |
| background-wait | host | 3/3 | 5.0 (0.0, 5-5) | 5.7 | 6.7 (0.6) | 400 | 81 | 419 | 27928 | 0 | 0 | 0.114 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 11.0 (0.8) | 1606 | 1606 | 2249 | 28866 | 0 | 0 | 0.141 |
| chart-render | host | 3/3 | 4.3 (0.6, 4-5) | 4.3 | 51.5 (9.5) | 173 | 149 | 2374 | 36265 | 0 | 0 | 0.315 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.8 (0.4) | 291 | 0 | 0 | 26634 | 0 | 0 | 0.102 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 6.0 (0.8) | 0 | 0 | 0 | 26393 | 0 | 0 | 0.101 |
| schwab-quote | upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.9 (0.5) | 17771 | 17771 | 1598 | 34624 | 0 | 0 | 0.192 |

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
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
- `delegate-codex`
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
- `chart-render`
  - Skill > ToolSearch > t3:html_preview > t3:html_render
  - Skill > ToolSearch > t3:html_preview > t3:html_render
  - Skill > ToolSearch > t3:html_preview > t3:html_preview > t3:html_render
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
