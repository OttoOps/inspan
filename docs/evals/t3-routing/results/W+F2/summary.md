# T3 routing eval: W+F2

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $5.05 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 545 | 1301 | 2377 | 0 | 4223 | 62 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 1.0 (0.0, 1-1) | 2.0 | 8.5 (1.3) | 1030 | 1030 | 0 | 26355 | 0 | 0 | 0.111 |
| single | 6/6 | 1.0 (0.0, 1-1) | 2.0 | 5.4 (0.6) | 551 | 551 | 0 | 25863 | 0 | 0 | 0.099 |
| host | 9/9 | 4.6 (0.7, 4-6) | 4.9 | 24.4 (22.4) | 1046 | 847 | 1933 | 30331 | 0 | 1 | 0.189 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.4 (0.7) | 146 | 0 | 0 | 25401 | 0 | 0 | 0.093 |
| upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.5 (1.4) | 17465 | 17465 | 1598 | 33379 | 0 | 0 | 0.180 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.5 (0.9) | 481 | 481 | 0 | 26007 | 0 | 0 | 0.105 |
| summarize-three | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.5 (0.0) | 2052 | 2052 | 0 | 27039 | 0 | 0 | 0.119 |
| failed-links | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 8.1 (1.1) | 716 | 716 | 0 | 25998 | 0 | 0 | 0.106 |
| message-idle | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 10.0 (1.2) | 653 | 653 | 0 | 26337 | 0 | 0 | 0.115 |
| running-by-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 7.6 (0.7) | 1251 | 1251 | 0 | 26392 | 0 | 0 | 0.108 |
| read-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 5.3 (0.5) | 808 | 808 | 0 | 25945 | 0 | 0 | 0.099 |
| rename-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 5.5 (0.8) | 293 | 293 | 0 | 25780 | 0 | 0 | 0.099 |
| background-wait | host | 3/3 | 5.0 (0.0, 5-5) | 5.3 | 7.2 (0.2) | 400 | 81 | 419 | 26881 | 0 | 0 | 0.106 |
| delegate-codex | host | 3/3 | 4.0 (0.0, 4-4) | 5.0 | 13.9 (0.8) | 2321 | 2310 | 3007 | 28640 | 0 | 0 | 0.150 |
| chart-render | host | 3/3 | 4.7 (1.2, 4-6) | 4.3 | 52.2 (15.6) | 416 | 149 | 2374 | 35473 | 0 | 1 | 0.312 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.8 (0.2) | 291 | 0 | 0 | 25520 | 0 | 0 | 0.093 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 6.0 (0.4) | 0 | 0 | 0 | 25281 | 0 | 0 | 0.092 |
| schwab-quote | upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 12.5 (1.4) | 17465 | 17465 | 1598 | 33379 | 0 | 0 | 0.180 |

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
  - ToolSearch > search > execute > t3:delegate_task
  - ToolSearch > search > execute > t3:delegate_task
  - ToolSearch > ToolSearch > execute > t3:delegate_task
- `chart-render`
  - Skill > ToolSearch > t3:html_preview > t3:html_render
  - Skill > ToolSearch > t3:html_preview > t3:html_render
  - Skill > ToolSearch > Write! > t3:html_preview > t3:html_preview > t3:html_render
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
