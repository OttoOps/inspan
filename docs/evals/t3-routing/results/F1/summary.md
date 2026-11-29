# T3 routing eval: F1

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $6.87 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 290 | 1243 | 1648 | 0 | 3181 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 3.5 (0.5, 3-4) | 4.5 | 15.0 (2.6) | 5822 | 5822 | 3752 | 30548 | 0 | 0 | 0.177 |
| single | 6/6 | 3.5 (0.5, 3-4) | 4.5 | 10.9 (2.5) | 2129 | 2129 | 3239 | 28315 | 0 | 0 | 0.149 |
| host | 9/9 | 4.7 (1.4, 3-7) | 5.2 | 33.5 (39.5) | 1575 | 619 | 1681 | 31616 | 0 | 3 | 0.236 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.2 (0.9) | 146 | 0 | 0 | 25372 | 0 | 0 | 0.102 |
| upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.3 (0.9) | 17730 | 17730 | 3752 | 34340 | 0 | 0 | 0.198 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 13.5 (0.5) | 5587 | 5587 | 3752 | 30237 | 0 | 0 | 0.167 |
| summarize-three | multi | 3/3 | 3.3 (0.6, 3-4) | 4.3 | 14.0 (1.1) | 5695 | 5695 | 3752 | 30412 | 0 | 0 | 0.175 |
| failed-links | multi | 3/3 | 3.7 (0.6, 3-4) | 4.7 | 14.7 (1.3) | 4277 | 4277 | 3752 | 29706 | 0 | 0 | 0.170 |
| message-idle | multi | 3/3 | 4.0 (0.0, 4-4) | 5.0 | 19.4 (0.6) | 7971 | 7971 | 3752 | 32000 | 0 | 0 | 0.201 |
| running-by-project | multi | 3/3 | 3.3 (0.6, 3-4) | 4.3 | 13.2 (2.5) | 5577 | 5577 | 3752 | 30387 | 0 | 0 | 0.171 |
| read-one | single | 3/3 | 4.0 (0.0, 4-4) | 5.0 | 13.1 (1.3) | 3416 | 3416 | 2725 | 28904 | 0 | 0 | 0.160 |
| rename-one | single | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 8.7 (0.1) | 842 | 842 | 3752 | 27727 | 0 | 0 | 0.137 |
| background-wait | host | 3/3 | 5.0 (0.0, 5-5) | 6.0 | 6.5 (0.5) | 400 | 81 | 419 | 26818 | 0 | 0 | 0.115 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 10.2 (1.1) | 1606 | 1606 | 2249 | 27693 | 0 | 0 | 0.140 |
| chart-render | host | 3/3 | 6.0 (1.0, 5-7) | 5.7 | 83.8 (22.8) | 2718 | 171 | 2374 | 40339 | 0 | 3 | 0.451 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.4 (0.1) | 291 | 0 | 0 | 25491 | 0 | 0 | 0.102 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 5.9 (0.5) | 0 | 0 | 0 | 25252 | 0 | 0 | 0.102 |
| schwab-quote | upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.3 (0.9) | 17730 | 17730 | 3752 | 34340 | 0 | 0 | 0.198 |

## Call sequences

- `launch-in-project`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > search > execute
- `summarize-three`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > ToolSearch > search > execute
- `failed-links`
  - ToolSearch > search > execute
  - ToolSearch > search > execute > execute
  - ToolSearch > search > execute > execute
- `message-idle`
  - ToolSearch > search > execute > execute
  - ToolSearch > search > execute > execute
  - ToolSearch > search > execute > execute
- `running-by-project`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > search > execute > execute
- `read-one`
  - ToolSearch > execute > execute > execute
  - ToolSearch > execute > execute > execute
  - ToolSearch > ToolSearch > search > execute
- `rename-one`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > search > execute
- `background-wait`
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
  - Bash > ToolSearch > t3:t3_background_wait > Read > t3:t3_background_wait
- `delegate-codex`
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
  - ToolSearch > t3:orchestrator_capabilities > t3:delegate_task
- `chart-render`
  - Skill > ToolSearch > Read > Write! > t3:html_preview > t3:html_render
  - Skill > ToolSearch > t3:html_preview > Bash! > t3:html_preview > t3:html_preview > t3:html_render
  - Skill > ToolSearch > Write! > t3:html_preview > t3:html_render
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
