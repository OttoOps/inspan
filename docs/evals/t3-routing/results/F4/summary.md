# T3 routing eval: F4

claude-opus-5-5 at xhigh effort, Claude Code 2.1.332 (Claude Code), 39 runs (0 errored), 2026-11-29.
Cost of the whole run: $6.35 (Claude Code's `total_cost_usd`, list prices).

## Static cost

| instructions | search description | execute description | rule text | total chars | hidden tools |
| --- | --- | --- | --- | --- | --- |
| 290 | 1243 | 1648 | 600 | 3781 | 0 |

## By category

| category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| multi | 15/15 | 3.1 (0.6, 2-4) | 4.1 | 14.8 (1.7) | 5082 | 5082 | 3639 | 30336 | 0 | 0 | 0.174 |
| single | 6/6 | 2.0 (0.0, 2-2) | 3.0 | 6.6 (0.1) | 1195 | 1195 | 711 | 26760 | 0 | 0 | 0.121 |
| host | 9/9 | 4.1 (0.9, 3-5) | 4.8 | 27.0 (25.0) | 876 | 600 | 1681 | 30725 | 0 | 2 | 0.209 |
| none | 6/6 | 0.5 (0.5, 0-1) | 1.5 | 5.2 (1.0) | 146 | 0 | 0 | 25576 | 0 | 0 | 0.104 |
| upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 11.8 (1.1) | 9249 | 9249 | 3752 | 31154 | 0 | 0 | 0.171 |

## By task

| task | category | success | tool calls (sd, range) | model calls | wall s (sd) | tool output chars | T3 output chars | loaded definition chars | peak context tokens | misroutes | denied | cost $ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| launch-in-project | multi | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 14.4 (0.5) | 5504 | 5504 | 3752 | 30575 | 0 | 0 | 0.174 |
| summarize-three | multi | 3/3 | 4.0 (0.0, 4-4) | 5.0 | 15.1 (0.6) | 5649 | 5649 | 3752 | 30662 | 0 | 0 | 0.181 |
| failed-links | multi | 3/3 | 2.3 (0.6, 2-3) | 3.3 | 12.8 (1.0) | 1961 | 1961 | 3186 | 28537 | 0 | 0 | 0.151 |
| message-idle | multi | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 17.1 (1.2) | 7015 | 7015 | 3752 | 31508 | 0 | 0 | 0.189 |
| running-by-project | multi | 3/3 | 3.3 (0.6, 3-4) | 4.3 | 14.5 (1.7) | 5283 | 5283 | 3752 | 30397 | 0 | 0 | 0.172 |
| read-one | single | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 6.6 (0.1) | 2161 | 2161 | 958 | 27362 | 0 | 0 | 0.127 |
| rename-one | single | 3/3 | 2.0 (0.0, 2-2) | 3.0 | 6.7 (0.2) | 228 | 228 | 464 | 26158 | 0 | 0 | 0.116 |
| background-wait | host | 3/3 | 4.7 (0.6, 4-5) | 5.7 | 7.0 (0.8) | 386 | 67 | 419 | 27072 | 0 | 0 | 0.118 |
| delegate-codex | host | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 14.8 (2.1) | 1606 | 1606 | 2249 | 28366 | 0 | 0 | 0.155 |
| chart-render | host | 3/3 | 4.7 (0.6, 4-5) | 4.7 | 59.1 (11.3) | 636 | 127 | 2374 | 36738 | 0 | 2 | 0.355 |
| explain-code | none | 3/3 | 1.0 (0.0, 1-1) | 2.0 | 4.5 (0.2) | 291 | 0 | 0 | 25696 | 0 | 0 | 0.104 |
| rust-thread | none | 3/3 | 0.0 (0.0, 0-0) | 1.0 | 5.9 (0.9) | 0 | 0 | 0 | 25456 | 0 | 0 | 0.104 |
| schwab-quote | upstream | 3/3 | 3.0 (0.0, 3-3) | 4.0 | 11.8 (1.1) | 9249 | 9249 | 3752 | 31154 | 0 | 0 | 0.171 |

## Call sequences

- `launch-in-project`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > search > execute
- `summarize-three`
  - ToolSearch > ToolSearch > search > execute
  - ToolSearch > ToolSearch > search > execute
  - ToolSearch > ToolSearch > search > execute
- `failed-links`
  - ToolSearch > execute
  - ToolSearch > execute
  - ToolSearch > search > execute
- `message-idle`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > search > execute
- `running-by-project`
  - ToolSearch > search > execute
  - ToolSearch > search > execute
  - ToolSearch > ToolSearch > search > execute
- `read-one`
  - ToolSearch > t3:t3_thread_read
  - ToolSearch > t3:t3_thread_read
  - ToolSearch > t3:t3_thread_read
- `rename-one`
  - ToolSearch > t3:t3_thread_update
  - ToolSearch > t3:t3_thread_update
  - ToolSearch > t3:t3_thread_update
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
  - Skill > ToolSearch > Write! > t3:html_preview > t3:html_render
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
