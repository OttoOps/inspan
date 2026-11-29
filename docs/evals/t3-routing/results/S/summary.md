# T3 routing eval: S

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $5.50 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 400 | 1301 | 2377 | 0 | 4078 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 1.1 (0.4, 1-2) | 2.1 | 8.5 (1.7) | 1763 | 1763 | 0 | 27829 | 0 | 0 | 0.124 |
| single | 6/6 | 1.2 (0.4, 1-2) | 2.2 | 5.7 (1.3) | 952 | 952 | 0 | 27148 | 0 | 0 | 0.111 |
| host | 9/9 | 4.2 (1.0, 3-5) | 4.8 | 25.2 (25.8) | 881 | 605 | 1681 | 31314 | 0 | 2 | 0.200 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.0 (0.7) | 146 | 0 | 0 | 26430 | 0 | 0 | 0.101 |
| upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 13.0 (1.5) | 17730 | 17730 | 1598 | 34517 | 0 | 0 | 0.191 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 6.5 (0.1) | 656 | 656 | 0 | 27042 | 0 | 0 | 0.111 |
| summarize-three | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 8.5 (0.4) | 3612 | 3612 | 0 | 28817 | 0 | 0 | 0.132 |
| failed-links | multi | 3/3 | 1.3 (0.6, 1-2) | 2.3 | 9.1 (1.9) | 845 | 845 | 0 | 27265 | 0 | 0 | 0.121 |
| message-idle | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 10.1 (0.6) | 653 | 653 | 0 | 27374 | 0 | 0 | 0.124 |
| running-by-project | multi | 3/3 | 1.3 (0.6, 1-2) | 2.3 | 8.4 (2.2) | 3051 | 3051 | 0 | 28647 | 0 | 0 | 0.130 |
| read-one | single | 3/3 | 1.3 (0.6, 1-2) | 2.3 | 5.8 (1.5) | 1610 | 1610 | 0 | 27453 | 0 | 0 | 0.114 |
| rename-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 5.6 (1.3) | 293 | 293 | 0 | 26842 | 0 | 0 | 0.108 |
| background-wait | host | 3/3 | 5.0 (0.0, 5-5) | 5.7 | 6.9 (0.9) | 400 | 81 | 419 | 27865 | 0 | 0 | 0.114 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 11.0 (0.7) | 1606 | 1606 | 2249 | 28804 | 0 | 0 | 0.141 |
| chart-render | host | 3/3 | 4.7 (0.6, 4-5) | 4.7 | 57.7 (16.6) | 636 | 127 | 2374 | 37273 | 0 | 2 | 0.344 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.5 (0.2) | 291 | 0 | 0 | 26551 | 0 | 0 | 0.102 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 5.4 (0.8) | 0 | 0 | 0 | 26309 | 0 | 0 | 0.100 |
| schwab-quote | upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 13.0 (1.5) | 17730 | 17730 | 1598 | 34517 | 0 | 0 | 0.191 |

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
  - execute > execute
- `read-one`
  - execute
  - execute
  - execute > execute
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
  - Skill > ToolSearch > Bash! > t3:html_preview > t3:html_render
  - Skill > ToolSearch > Bash! > t3:html_preview > t3:html_render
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
