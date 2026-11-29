# T3 routing eval: L2

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $5.90 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 545 | 1301 | 2338 | 0 | 4184 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 1.2 (0.6, 1-3) | 2.2 | 8.8 (1.9) | 1206 | 1206 | 0 | 28158 | 0 | 0 | 0.147 |
| single | 6/6 | 1.3 (0.5, 1-2) | 2.3 | 6.1 (1.8) | 908 | 908 | 0 | 27820 | 0 | 0 | 0.113 |
| host | 9/9 | 4.4 (1.1, 3-6) | 5.0 | 27.0 (27.9) | 1023 | 612 | 1681 | 32252 | 0 | 2 | 0.208 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.2 (1.0) | 146 | 0 | 0 | 27101 | 0 | 0 | 0.102 |
| upstream | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 11.2 (1.0) | 17102 | 17102 | 0 | 34237 | 0 | 0 | 0.177 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 6.5 (0.1) | 442 | 442 | 0 | 27620 | 0 | 0 | 0.237 |
| summarize-three | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.1 (1.2) | 2099 | 2099 | 0 | 28739 | 0 | 0 | 0.128 |
| failed-links | multi | 3/3 | 2.0 (1.0, 1-3) | 3.0 | 11.1 (2.0) | 2615 | 2615 | 0 | 28862 | 0 | 0 | 0.135 |
| message-idle | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 9.2 (1.1) | 653 | 653 | 0 | 27960 | 0 | 0 | 0.122 |
| running-by-project | multi | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 8.2 (0.6) | 222 | 222 | 0 | 27608 | 0 | 0 | 0.114 |
| read-one | single | 3/3 | 1.7 (0.6, 1-2) | 2.7 | 7.4 (1.7) | 1576 | 1576 | 0 | 28262 | 0 | 0 | 0.121 |
| rename-one | single | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.8 (0.3) | 239 | 239 | 0 | 27378 | 0 | 0 | 0.105 |
| background-wait | host | 3/3 | 5.0 (0.0, 5-5) | 5.7 | 6.4 (0.4) | 400 | 81 | 419 | 28553 | 0 | 0 | 0.114 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 11.2 (0.3) | 1606 | 1606 | 2249 | 29492 | 0 | 0 | 0.143 |
| chart-render | host | 3/3 | 5.3 (0.6, 5-6) | 5.3 | 63.4 (11.2) | 1064 | 149 | 2374 | 38711 | 0 | 2 | 0.367 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.3 (0.4) | 291 | 0 | 0 | 27221 | 0 | 0 | 0.102 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 6.1 (0.3) | 0 | 0 | 0 | 26981 | 0 | 0 | 0.102 |
| schwab-quote | upstream | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 11.2 (1.0) | 17102 | 17102 | 0 | 34237 | 0 | 0 | 0.177 |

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
  - search > execute
  - search > execute > execute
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
  - execute > execute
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
  - Skill > ToolSearch > Grep > t3:html_preview > t3:html_render
  - Skill > ToolSearch > Write! > t3:html_preview > t3:html_render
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
  - search > execute
  - search > execute
  - search > execute
