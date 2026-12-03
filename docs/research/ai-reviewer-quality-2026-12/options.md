# AI PR reviewers to replace or supplement CodeRabbit - December 2026

> **Correction.** The 52.5% figure for the agentic `codex exec` review below came from a run given a later version of the pull request description, which described the fix for one major defect. Rerun with the description as it stood at review time, the same prompt scored 47.5% and 50.5%. See [benchmark.md](benchmark.md) for those reruns and the comparison of review briefs.

Every web source below was read on **2026-12-03** unless a different date is given. "Vendor" marks a benchmark run by a company that sells one of the tools it ranks. This survey does not repeat the adoption and security survey (`inspan/docs/research/ai-pr-reviewers-2026-11.md`), PR-Agent's internals, or the context methods in `bench/context-investigation.md`.

## The workload (measured with `gh`, 2026-12-03)

- **556 PRs in 30 days** (2026-11-03 to 2026-12-03) opened by one human identity across the org, plus 47 from the release bot and 16 from dependabot. That averages 18.5 a day. Daily counts last week were 9, 0, 9, 5, 23, **62**, **54**.
- 383 of the 619 PRs were in `inspan`, 178 in `meal-planner` and 25 in `drawbar`. 441 were in public repos, all with 0 stars.
- From a sample of the 40 most recent `inspan` PRs:
  - 2.5 commits per PR.
  - 1.5 CodeRabbit reviews per PR, with a maximum of 13 on one PR.
  - **12 of the 40 got a CodeRabbit rate-limit notice.**
- Changed files per PR: `inspan` median 7, mean 19.7; `meal-planner` median 4, mean 5.6.
- The `inspan` `.coderabbit.yaml` already sets `drafts: false`, `auto_pause_after_reviewed_commits: 2` and `ignore_usernames` for the release bot. `auto_incremental_review` is at its default (on).

## CodeRabbit: can the throttling be bought or configured away?

**It can be bought away, but not by upgrading the plan.** Paying for usage-based reviews removes it; a higher tier does not. Reconfiguring cuts the bill but cannot get this volume under the limits.

The binding limit is the **7-day Fair Usage band**, not the hourly cap ([rate limits](https://docs.coderabbit.ai/management/rate-limits)). After a rolling count of included PR reviews over 7 days, every self-serve plan falls to **1 review per hour, one at a time**:

| Plan | Price per seat (monthly / annual) | Full rate | Step-downs (by 7-day count) | Floor |
|---|---|---|---|---|
| Essentials (was Pro) | $30 / $24 | 5/hr at 0-29 | 4/hr at 30, 3 at 40, 2 at 50 | 1/hr at 60+ |
| Team (was Pro+) | $60 / $48 | 8/hr at 0-39 | 6 at 40, 4 at 50, 2 at 60 | 1/hr at 70+ |
| Advanced (new around 2026-09) | $90 / $72 | 10/hr at 0-49 | 8 at 50, 4 at 60, 2 at 70 | 1/hr at 80+ |
| Enterprise | sales | fixed 12/hr, or bands from 0-59 to 90+ only if enrolled in adaptive limits | | |

Sources: [plans](https://docs.coderabbit.ai/management/plans) and [rate limits](https://docs.coderabbit.ai/management/rate-limits). The rename and the Team cut from 10/hr to 8/hr around 2026-09-01 come from a third-party tracker only ([pricingsaas](https://pricingsaas.com/companies/coderabbit/diffs/2026D244)).

**What counts as a review event** ([rate limits](https://docs.coderabbit.ai/management/rate-limits), [when reviews run](https://docs.coderabbit.ai/pr-reviews/when-reviews-run)):

- One event each: opening a PR, each push, a force-push or rebase, "Update branch", marking a draft ready, `@coderabbitai review`, and `@coderabbitai full review`.
- Incremental reviews count the same as full ones.
- A superseded review (you push again while one is running) still counts.
- A rate-limited push counts zero, and so does a review continued with usage credits.
- When rate limited, CodeRabbit posts a passing "Review rate limited" check and **never retries by itself**. That is why reviews get skipped.
- Capacity follows **the identity that opened the PR**. "Adding seats does not help", and the docs name a single coding-agent identity opening every PR as the anti-pattern. That describes this setup exactly.

**The arithmetic for this workload:**

- At today's 1.5 events per PR, 18.5 PRs a day is about 195 events a week. Even at one event per PR it is about 130 a week.
- Every plan hits its floor within the first two or three days of a 7-day window and stays there. At the floor, the most it can deliver is 24 reviews a day, at a steady one per hour. A 54-62 PR day cannot fit on any plan.
- **Advanced instead of Team buys about 10 more included reviews a week**, which does not fix it.

**What does remove the throttle:**

1. **Usage-based reviews** on Essentials, Team or Advanced ([usage-based add-on](https://docs.coderabbit.ai/management/usage-based-addon)).
   - Price: $1 per credit, 4 files per credit, so **$0.25 per reviewed file**.
   - Modes: Automatic (continue and bill), On demand (a seated developer confirms each review) or Off.
   - The default spend cap is **Unlimited**, so set one.
   - Credit-continued reviews count as zero included reviews, so they do not push the Fair Usage band down further.
   - The docs do not say whether an incremental review bills only the files changed since the last review.
   - **Estimate for this workload:** at roughly 8 files a review ($2 each) and about 10-12 included reviews a day at the floor:
     - about **$400-450 a month** at one review per PR;
     - about **$900-1,000 a month** at today's 1.5 reviews per PR;
     - plus the seat.
   - This is an estimate built on the sampled file counts, not a quote.
2. **The CLI has its own hourly bucket:** 5, 8, 10 or 12 an hour by plan ([plans](https://docs.coderabbit.ai/management/plans)).
   - The rate-limit policy "does not change trial, CLI, IDE, or self-hosted limits", so the 7-day bands appear not to apply to CLI reviews. For self-serve plans this is implied, not stated outright.
   - Team's 8 an hour is 192 a day in theory, more than the 62-PR peak.
   - It runs headless with an API key, and `--agent` gives NDJSON output. In On-demand mode, headless runs return `awaiting_confirmation` rather than charging ([CLI](https://docs.coderabbit.ai/cli/index)).
   - Caveat: the CLI is "optimized for immediate feedback" and differs from a PR review even on the same code. No benchmark covers CLI quality.
3. **Enterprise** gives a fixed 12 an hour or custom limits, at an unpublished price.
4. **Self-hosted** (which is where bring-your-own-model lives) needs **500+ seats** ([self-hosted](https://docs.coderabbit.ai/self-hosted/overview)). The cloud product has no bring-your-own-key ([FAQ](https://docs.coderabbit.ai/faq)).

**Configuration that cuts usage** (all keys under `reviews.auto_review`; [configuration reference](https://docs.coderabbit.ai/reference/configuration)):

- **Review once per PR:**
  - `auto_incremental_review: false` reviews only the opening push.
  - Or `enabled: false` plus `labels: ["review-ready"]` (or `description_keyword`), so agents opt a PR in when it is ready.
  - Lower `auto_pause_after_reviewed_commits` from 2 to 1.
- **Skip PRs:** `ignore_title_keywords` and `ignore_usernames` (add `dependabot[bot]`).
- **Fewer files per review:** `reviews.path_filters` for lockfiles, generated code and `docs/`. This lowers the $/file bill, not the review count.
- `profile` and `high_level_summary` do not affect quota.
- **Recover skipped reviews:** agents can poll `@coderabbitai rate limit` or `coderabbit usage --agent`, then re-trigger with `@coderabbitai review` instead of skipping.

Getting to one review per PR plus the CLI for iteration is the cheap fix. Usage-based billing with a spend cap catches the overflow. Below about 6 PRs a day on Team, configuration alone would be enough. At 18.5 a day it is not.

## Comparison table

Martian is the Martian Code Review Bench online board (last 30 days, 15,205 PRs). Its metric is whether developers acted on a comment, judged by an LLM. It is the largest board, and its publisher sells none of these tools.

| Option | 1-seat price | Limits | Uses your ChatGPT or Claude plan? | Your own or local model | Context | Quality evidence | Pre-PR loop |
|---|---|---|---|---|---|---|---|
| **CodeRabbit** | $24-90/mo, plus $0.25/file over the limit | 5-12 PR reviews/hr, falling to 1/hr after 60-80 a week; CLI and IDE in separate buckets | No | Self-hosted only, 500+ seats | Code index, callers outside the diff, learnings, linked issues, MCP, web | Martian #4, F1 61.0 (P 67.0 / R 56.1). Your bench: 42% | CLI, IDE |
| **Codex cloud review** (`@codex review`, automatic) | Included in Plus ($20) and Pro ($100/200/500) | Separate "Code Review" allowance, size unpublished; credits after | **Yes (ChatGPT)**; not available with an API key | No (the model is not selectable) | Repo access; `AGENTS.md` review rules; posts P0/P1 only | Martian #11, F1 56.2 (P 73.5 / R 45.4). ReviewBench: Codex GPT-5.6 Sol Max F1 70.2 (GitHub ran it) | `/review`, `codex review` |
| **`codex exec` local agentic review** | $0 extra | Plan limits: Plus Sol 17-180 messages per 5 h; Pro has no 5-hour limit | **Yes (ChatGPT)** | Custom OpenAI-compatible provider possible | Full checkout, runs code, reads cross-repo | **Your bench: 52.5%** (best measured) | It is the loop |
| **Claude Code action / `/code-review`** | $0 extra on Pro $20 / Max $100 / Ultra $200 | Draws on the plan's 5-hour and weekly limits, shared with interactive use | **Yes (Claude)**, `CLAUDE_CODE_OAUTH_TOKEN` | Bedrock, Vertex, Foundry; no non-Claude models | Full checkout on your runner, `CLAUDE.md` | Martian #5 "Claude", F1 60.6 (P 69.9 / R 53.5) | `/code-review --fix` |
| Anthropic managed Code Review | Team or Enterprise seat, then **$15-25 per review** | Org monthly spend cap | No (usage credits) | No | Multi-agent with a verification pass | Anthropic's internal numbers only | `ultrareview` ($5-25 a run) |
| **Greptile** | No seat fee; $1 credits; reviews cost 1 (Base), 3 (Plus) or 10 (Apex) credits; Free is 50 credits/mo | None published; reviews pause when credits run out | No | Enterprise self-host only (OpenAI, Anthropic, Bedrock, Azure, Vertex) | Code graph of the repo, related repos | **Martian #1, F1 65.0 (P 83.9 / R 53.0)**; vendor bench 82% vs CodeRabbit 44% | CLI (same credits), MCP, plugins |
| Cursor Bugbot (now Grok Build) | Usage-based, about $1.00-1.50 a run | Per-team cap on bot-authored PRs; size skip | No | No | Agentic, tools, `BUGBOT.md` | Martian #9, F1 57.8; Cursor's own study puts it first | `/review` in the agent |
| Graphite Agent | Team $40/mo annual, unlimited reviews; the free tier covers personal repos only | Unlimited on Team | No | No | Opt-in code index | Weakest (6% on Greptile's bench, 18.3% on Macroscope's) | None |
| GitHub Copilot code review | Pro $10 (1,500 credits), Pro+ $39 (7,000), Max $100 (20,000) | A review costs about $0.25 (Lite), $1.50 (Balanced) or $10 (Max) in credits, plus Actions minutes on private repos | No | Not for PR review; the CLI `/review` takes a key or a local endpoint | Agentic, full project | Martian #6, F1 58.9; ReviewBench first (GitHub's own) | Copilot CLI `/review` |
| Gemini Code Assist | Consumer app shut down 2026-07-17; Enterprise preview has an unpublished price | Enterprise: at least 100 reviews a day per installation | No | No | Undocumented | Martian #14, F1 48.9 | Gemini CLI (needs a paid key) |
| Qodo (hosted) | $30/mo for 2,000 credits; about $1.55 a review | Credits; no rate limits stated | No | Enterprise only | Context engine, PR history | Martian #7, F1 58.6; first in Qodo's own and Martian offline | Review skill in Claude Code or Codex |
| Sourcery | Pro $15 / $12 annual | 1.5M diff characters per seat per 7 days | No | Enterprise only | File-by-file | None found | IDE, MCP |
| Ellipsis | Pivoted to a token-plus-10% agent platform | Spend budgets | No | Its own model list | Agentic sandbox | None | None |
| CodeAnt | Free tier: 50 reviews/mo; $24/mo annual | Unstated | No | Enterprise only | ctags/tree-sitter call graph | Martian #15 (last), F1 43.2 | CLI, IDE, MCP |
| Bito | $12-25 a seat, 5k lines/mo, then $5 per 1k lines | Line caps | No | No (needs a Bito key) | Symbol index, AST, embeddings | No usable data (zero comments in Martian's offline run) | CLI |
| Korbit | Acquired by Boost Security 2026-05-06; site stalled | - | - | - | - | Not ranked | - |
| **Kodus (Kody)** | Community: free, self-hosted or cloud; Teams $10/mo | **No PR caps** | No (keys only) | **Yes**: any OpenAI- or Anthropic-compatible endpoint; self-hosted allows internal http (vLLM, Ollama, LiteLLM named) | AST graph of the repo plus a sandbox with tools | Martian #3, F1 63.1, but only 363 PRs; level with CodeRabbit offline | `kodus review` CLI |
| cubic | Free 20 reviews/mo; $40/99/200 a seat with line caps, then $20 per 10k lines | Line caps on PRs; the CLI is "unlimited during alpha" | **CLI only**: `cubic auth connect codex` or `claude-code` | No | Whole codebase, learnings | **Martian #2, F1 63.5**; first or second offline | CLI on your own plan |
| Macroscope | Usage-based: $0.025-0.20 per KB of diff; Balanced has a $0.50 minimum | Monthly, per-review and per-PR caps | No | No | Undocumented | Martian #8, highest precision (85.8) | CLI, autoloop plugin |
| Augment Code Review | $20/mo plus usage at list price +40%; about $1.50 a PR | One GitHub org on self-serve | No | No | Context Engine index | Martian offline third; vendor bench F1 59 vs CodeRabbit 39 | IDE |
| PR-Agent (OSS) | Free, MIT | None | Via a LiteLLM `chatgpt/` shim (your bench) | Yes, anything LiteLLM reaches | Diff-based | Your bench: 27%. Martian #7 (as hosted Qodo) | CLI |
| OpenCode GitHub agent | Free, MIT | Provider limits | ChatGPT Plus/Pro login supported locally; CI docs show API keys only | Yes, OpenAI-compatible `baseURL` | Agentic checkout | None | Yes |

## Per-option notes

### CodeRabbit

Covered above. Other facts:

- Chat does not use PR review quota and has its own hourly window ([chat](https://docs.coderabbit.ai/guide/chat)).
- Each review is capped at 150 files on Essentials and 300 on Team and up.
- The OSS tier would not help: repos with fewer than 10 stars must trigger reviews by hand, and the limit is 1 an hour ([plans](https://docs.coderabbit.ai/management/plans)).
- Context goes beyond the diff: a vector code index, callers outside the diff, learnings, `AGENTS.md` and `CLAUDE.md`, linked issues, MCP servers and web search ([FAQ](https://docs.coderabbit.ai/faq), [knowledge base](https://docs.coderabbit.ai/knowledge-base/index)).
- Practitioner complaints about rate limits in 2026: Trustpilot 3.2/5, with complaints dated Jun 17, Jul 5 ("cut to one review per hour"), Oct 12 and Oct 26 ([Trustpilot](https://www.trustpilot.com/review/coderabbit.ai)). A GitHub issue reports 41 of 60 PRs rate-limited over 30 days ([issue](https://github.com/auerbachb/claude-code-config/issues/1303)).
- An HN commenter: "Nothing comes close to the depth of CodeRabbit reviews" ([HN](https://news.ycombinator.com/item?id=48408002)).

### OpenAI Codex: cloud review and `codex exec` / `codex review`

**Cloud review** ([Codex pricing](https://learn.chatgpt.com/docs/pricing), [GitHub integration](https://learn.chatgpt.com/docs/third-party/github)):

- Included in Plus and Pro. "Code Review usage applies only when Codex runs reviews through GitHub"; local reviews count toward the general limits. The size of the separate Code Review allowance is not published.
- API-key users get "No cloud-based features (GitHub code review...)".
- It posts only P0 and P1 findings, and `## Code Review Rules` sections in `AGENTS.md` steer it.
- A ChatGPT Business user reported review usage climbing sharply, with no option to pick a lighter model ([forum, 2026-06-17](https://community.openai.com/t/codex-github-code-review-usage-increased-significantly-on-chatgpt-business-can-i-lower-the-model-or-control-review-token-usage/1383969)).
- An HN report says automatic reviews could not be turned off once enabled ([HN, 2026-04](https://news.ycombinator.com/item?id=47759982)). Unverified.

**In CI** ([auth](https://learn.chatgpt.com/docs/auth), [CI/CD auth](https://learn.chatgpt.com/docs/auth/ci-cd-auth), [codex-action](https://github.com/openai/codex-action)):

- `openai/codex-action` takes an API key only. Attempts to add subscription login are closed or still in draft: [#35](https://github.com/openai/codex-action/pull/35), [#54](https://github.com/openai/codex-action/pull/54), [#118](https://github.com/openai/codex-action/pull/118).
- OpenAI documents an "advanced" path: `codex exec` with a persisted `auth.json`, one per runner or per serialized job stream, on trusted private infrastructure only. The doc says **"Do not use this workflow for public or open-source repositories."** That rules it out for `inspan` and `drawbar`, which carried 408 of last month's 619 PRs.
- The consumer terms forbid "programmatically extract[ing] ... Output". OpenAI's own docs describe the CI path anyway, and nothing I found reconciles the two ([terms](https://openai.com/policies/terms-of-use/)).

**Local review:** running `codex exec` on your own machine, inside the agent loop, avoids both CI problems. It is the 52.5% configuration from your bench.

**Published quality** is mixed against CodeRabbit:

- Martian online: Codex 56.2 vs CodeRabbit 61.0. Codex is more precise, with lower recall.
- On curated bug sets it beats CodeRabbit on F1:
  - Augment (vendor): Codex 41 vs CodeRabbit 39 ([Augment](https://www.augmentcode.com/blog/we-benchmarked-7-ai-code-review-tools-on-real-world-prs-here-are-the-results)).
  - Entelligence (vendor): 45.4 vs 33.0 ([Entelligence](https://entelligence.ai/code-review-benchmark-2026)).
  - DeepSource, security only (vendor): 77.7 vs 36.0 ([DeepSource](https://deepsource.com/benchmarks)).
- Your benchmark points the same way as the curated sets: 52.5% vs 42%, on one PR.
- OpenAI's own figure: 46% of Codex review comments on Codex-written PRs led to a code change ([OpenAI](https://alignment.openai.com/scaling-code-verification/)).

### Claude Code: GitHub Action, `/code-review`, managed Code Review

**GitHub Action and local review:**

- `CLAUDE_CODE_OAUTH_TOKEN` from `claude setup-token` works on Pro, Max, Ultra, Team and Enterprise: "runs use your Claude subscription instead of API billing" ([GitHub Actions](https://code.claude.com/docs/en/github-actions)).
- The terms allow your own token in the unmodified binary or action. But "Advertised usage limits ... assume ordinary, individual usage" ([legal](https://code.claude.com/docs/en/legal-and-compliance)), and there is no published per-PR figure.
- `claude -p` and the Agent SDK draw from the same plan limits, since the separate SDK credit was paused on 2026-06-15 ([support](https://support.claude.com/en/articles/15036540)).
- The review workflow runs the official `code-review` plugin, which skips drafts, trivial or automated PRs, and PRs it has already commented on.
- Locally, `/code-review` takes `--fix`, `--comment` and an effort setting ([local review](https://code.claude.com/docs/en/code-review-local)).

**Managed Code Review** (Team and Enterprise only):

- Averages $15-25 a review and takes about 20 minutes ([blog, 2026-03-09](https://claude.com/blog/code-review), [costs](https://code.claude.com/docs/en/code-review-costs)).
- At this volume that is five figures a month, so it is ruled out.

**Quality:**

- Martian online: "Claude" #5, F1 60.6, statistically level with CodeRabbit. The board does not say which Claude product that is.
- Martian offline: Claude Code Reviewer and the plugin rank below CodeRabbit.
- Augment (vendor): Claude Code 31, CodeRabbit 39.

### Greptile

- **Price:** credits only. Base costs 1 credit, Plus 3 and Apex 10; Auto picks per PR. Re-reviews after a push are billed. There are no published rate limits, and reviews pause when credits run out ([pricing](https://www.greptile.com/pricing), [tiers](https://www.greptile.com/docs/code-review/review-tiers.md)).
- **Context:** a code graph of the whole repo ([graph context](https://www.greptile.com/docs/how-greptile-works/graph-based-codebase-context.md)).
- **Local loop:** `greptile review` runs a local branch at the same credit cost. There are also MCP and Claude Code and Codex plugins ([CLI](https://www.greptile.com/docs/code-review/greptile-cli.md)).
- **Quality:**
  - Martian online #1 with the highest-precision large sample.
  - Greptile's own benchmark: 82% vs CodeRabbit 44% (vendor, July 2025). Augment's rerun scored Greptile 45.
  - A Sentry employee ran four tools on 146 PRs: Greptile had 0% false positives on 120 findings, CodeRabbit 2.3% on 281 ([dev.to](https://dev.to/_vjk/best-ai-code-reviewer-in-2026-we-ran-4-in-parallel-for-3-weeks-146-prs-679-findings-1c0f)).
- **Cost at this volume** (my arithmetic): about $555-1,700 a month for one review per PR at Base or Plus.

### Cursor Bugbot

- **Ownership:** SpaceX completed its acquisition of Cursor in August 2026 and renamed the app Grok Build on 2026-11-30. `@Cursor` mentions become `@Build` from December 7 ([The New Stack](https://thenewstack.io/spacex-cursor-grok-build/), [TNW](https://thenextweb.com/news/grok-build-cursor-rename-spacexsi-agents-window)).
- **Price:** usage-based since May 2026, about $1.00-1.50 a run ([Cursor blog](https://cursor.com/blog/may-2026-bugbot-changes), [docs](https://docs.grok.com/build/agents-window/bugbot)).
- **Bot cap:** there is a per-team cap on bot-authored PRs.
- **Quality:**
  - Cursor's own study: Bugbot 78.1% of comments resolved vs CodeRabbit 49.0% ([Cursor](https://cursor.com/blog/bugbot-learning)).
  - Martian: #9.
  - HN: "Best code review agent we've seen" ([HN](https://news.ycombinator.com/item?id=48555164)).

### Graphite Agent

- Team costs $40 a seat a month (annual) with unlimited reviews. The free Hobby tier covers personal repos only ([pricing](https://graphite.com/pricing)).
- Cursor acquired Graphite in December 2025 ([blog](https://graphite.com/blog/graphite-joins-cursor)), and the planned merge with Bugbot is unconfirmed.
- The quality evidence is the weakest of any candidate here.

### GitHub Copilot code review

- **Billing:** AI credits since 2026-06-01. A review averages about $0.25 (Lite), $1.50 (Balanced) or $10 (Max). On private repos it also uses Actions minutes ([code review](https://docs.github.com/en/copilot/concepts/agents/code-review), [changelog](https://github.blog/changelog/2026-04-27-github-copilot-code-review-will-start-consuming-github-actions-minutes-on-june-1-2026/)).
- Org billing becomes the default on 2026-12-30 ([changelog](https://github.blog/changelog/2026-11-25-copilot-code-review-billing-will-default-to-the-organization)).
- **Models:** PR review offers no model choice. The Copilot CLI `/review` accepts your own key or a local OpenAI-compatible endpoint ([changelog](https://github.blog/changelog/2026-04-07-copilot-cli-now-supports-byok-and-local-models/)).
- **ReviewBench** (GitHub and Microsoft, 2026-10-05; 219 PRs in 19 languages) puts Copilot Max at 75.7 and Codex GPT-5.6 Sol Max at 70.2. It does not list CodeRabbit ([ReviewBench](https://review-bench.ai/), [GitHub blog](https://blog.github.com/ai-and-ml/reviewbench-an-open-benchmark-for-ai-code-review/)).

### Gemini Code Assist

- The consumer GitHub reviewer stopped taking new installs on 2026-06-18 and ended on 2026-07-17 ([sunset](https://developers.google.com/gemini-code-assist/docs/deprecations/consumer-code-review)).
- The Enterprise app is a preview that needs GCP and Developer Connect, with an unpublished price ([quotas](https://docs.cloud.google.com/gemini/docs/quotas)).
- Gemini CLI login for consumers ended on 2026-06-18; it now needs a paid API key ([Google](https://developers.googleblog.com/an-important-update-transitioning-gemini-cli-to-antigravity-cli/)).
- It ranks last but one on Martian.

### Qodo, Sourcery, Ellipsis, CodeAnt, Bito, Korbit

- **Qodo** ([pricing](https://www.qodo.ai/pricing/)):
  - Pro Team costs $30 for 2,000 credits, about $1.55 a review.
  - Bring-your-own key and on-prem are Enterprise only.
  - The IDE plugin was retired on 2026-10-30, and local review moved to a skill inside Claude Code or Codex.
  - It is strong in Qodo's own benchmark and Martian offline, and #7 online.
- **Sourcery:** $12-15 a seat with a 7-day diff-character budget. No benchmark presence ([plans](https://docs.sourcery.ai/admin/plans/)).
- **Ellipsis** is now an agent platform billed at tokens plus 10%, not a review bot ([blog, 2026-07-28](https://www.ellipsis.dev/blog/the-ellipsis-agent-cloud)).
- **CodeAnt:**
  - Pricing: $24 a seat (annual). Its own `llms.txt` still says "$10/user, unlimited", which conflicts with the pricing page ([pricing](https://www.codeant.ai/pricing)).
  - Ranks last on Martian online.
- **Bito:**
  - Includes 5k lines a seat, then $5 per 1k lines.
  - Gave zero comments in Martian's offline run ([pricing](https://bito.ai/pricing/)).
- **Korbit** was acquired by Boost Security on 2026-05-06 ([Boost](https://boostsecurity.io/blog/announcing-two-acquisitions-and-a-funding-round)). Its pricing, blog and changelog pages return 404. Do not adopt it.

### Kodus (Kody)

- **Price and limits:** Community is free, self-hosted or cloud, with unlimited PRs and your own key. It is capped at 10 Kody Rules and 3 plugins, and has no heavy mode. Teams costs $8-10 a developer per month ([pricing](https://docs.kodus.io/how_to_use/en/pricing)).
- **Models:**
  - Any OpenAI- or Anthropic-compatible endpoint. Self-hosted accepts internal http URLs; vLLM, Ollama and LiteLLM are named and llama.cpp should work, but this is untested ([BYOK](https://docs.kodus.io/how_to_use/en/byok), [self-hosted](https://kodus.io/self-hosted-ai-code-review/)).
  - It will not sign in with a ChatGPT or Claude account.
- **Self-hosting:** AGPLv3 with an `ee/` carve-out. It needs Docker Compose with Postgres, MongoDB and RabbitMQ, at least 8 GB of RAM, and a **publicly reachable webhook on port 3332** ([repo](https://github.com/kodustech/kodus-ai)).
- **Context:** an ast-grep AST graph with Rust and TypeScript grammars, plus a tool sandbox.
- **Quality:** Martian online #3 on only 363 PRs. Offline it is level with CodeRabbit on F1, with higher precision and lower recall. Its quality depends on the model you plug in, and a 27B local model is unbenchmarked.
- **Local models generally:** in CR-Bench-v2 (Nutanix, 2026-11, Python only), Gemma 4 31B found about half the known defects GPT-5.2 found (14.0% vs 28.9% single-shot) ([arXiv 2611.02566](https://arxiv.org/abs/2611.02566)). Treat the local GPU as a first-pass filter, not the reviewer of record.

### Missed candidates worth knowing

- **cubic:**
  - Martian online #2, and first or second offline.
  - Its CLI runs on a ChatGPT or Claude Code login and is "unlimited during alpha" ([CLI](https://docs.cubic.dev/ide/cli-review)).
  - PR reviews are line-capped: 40k to 160k lines a seat, then $20 per 10k lines ([pricing](https://www.cubic.dev/pricing)).
  - The strongest subscription-backed pre-PR reviewer found, but it is alpha.
- **Macroscope:**
  - Priced per KB of diff, with per-review, per-PR and monthly spend caps ([pricing](https://docs.macroscope.com/pricing.md)).
  - Highest precision on Martian.
  - Its CLI has an autoloop of up to five review-and-fix rounds ([CLI](https://docs.macroscope.com/cli.md)).
- **Augment Code Review:**
  - About $1.50 a PR.
  - Third on Martian offline ([blog](https://www.augmentcode.com/blog/introducing-augment-code-review)).
- **Kilo Code Reviewer:**
  - Free with free models; frontier-model reviews cost about $0.73-1.34.
  - Diff plus changed files only. Martian #10 ([pricing](https://kilo.ai/code-reviewer-pricing)).
- **OpenCode GitHub agent** (`anomalyco/opencode`, MIT):
  - Reviews a PR by default on `pull_request` events.
  - Accepts OpenAI-compatible `baseURL` providers, which covers llama.cpp.
  - ChatGPT Plus/Pro login works locally, but the CI docs show API keys only ([GitHub](https://opencode.ai/docs/github/), [providers](https://opencode.ai/docs/providers/)).

## Benchmarks: how much weight each deserves

| Benchmark | Who ran it | CodeRabbit vs the others | Weight |
|---|---|---|---|
| Martian online (15k PRs/mo, "acted on" proxy) | Martian; sells no reviewer | Greptile 65.0 > cubic 63.5 > Kody 63.1 > **CodeRabbit 61.0** > Claude 60.6 > Copilot 58.9 > Qodo 58.6 > ... > Codex 56.2 | Medium-high. Rankings move month to month |
| Martian offline (50 PRs, golden comments) | Martian | Qodo, cubic and Augment lead; **CodeRabbit F2 51.1** (P 32.6 / R 59.5) is mid-table; Claude Code Reviewer 47.7 | Medium; the gold set is incomplete |
| ReviewBench (219 PRs, 19 languages) | GitHub and Microsoft | Copilot near the top, Codex 70.2; **CodeRabbit not listed** | Medium-high, less the conflict |
| Augment, Entelligence, Greptile, Macroscope, Qodo, DeepSource, Propel | Vendors | Each ranks itself first. CodeRabbit is mid or low on curated bug sets, except Macroscope's, where it is second and led on Rust | Low to low-medium |
| AIMultiple RevEval (309 PRs) | Analyst firm | **CodeRabbit #1**; Codex and Claude not tested | Low-medium |
| Your bench (1 PR, 22 defects) | You | `codex exec` 52.5% > CodeRabbit 42% > PR-Agent 27% | High relevance, n=1 |

Two consistent patterns across these:

- **CodeRabbit is high-recall and noisy.** It tends to find the most and has lower precision.
- **Codex is high-precision and lower-recall.**

Running the same reviewer twice flags different subsets of the same bugs ([HN](https://news.ycombinator.com/item?id=49746110)), and different tools "never fully overlap" ([HN](https://news.ycombinator.com/item?id=48500620)). That argues for two different reviewers rather than one premium reviewer.

## Self-review loop vs PR-time review

- **The pre-PR loop is where volume belongs.** It runs before the push, so findings are fixed before any PR-time reviewer spends quota, and the agent can iterate without generating review events.
  - Subscription-backed options: `codex exec` and `codex review` (ChatGPT), `/code-review` (Claude), and the cubic CLI (either plan, alpha).
  - Metered options: the CodeRabbit CLI (its own hourly bucket), Greptile CLI (credits), Macroscope CLI and Kodus CLI.
- **The PR-time review is the gate and the record.** It is visible on GitHub, gives the deployer session a check to read, and covers the final diff. It needs to run **once per PR** at this volume, not on every push.
- **CR-Bench-v2 found that a reflection loop raised every model's defect detection** (GPT-5.2 from 28.9% to 33.0%). That is direct evidence that review-fix-re-review beats a single pass ([arXiv](https://arxiv.org/abs/2611.02566)).

## Shortlist

1. **`codex exec` agentic review in the agent loop, plus Codex cloud review as the always-on PR-time reviewer.**
   - The best measured reviewer on your own code, at no extra cost on the plan you already pay for.
   - The cloud review has its own Code Review allowance and posts only P0 and P1, so it is quiet. On Martian it scores lower on recall than CodeRabbit, which is why it is not the only reviewer.
   - Run `codex exec` locally rather than on a GitHub runner: OpenAI's ChatGPT-login CI path is documented as not for public repos.
   - Pro removes the 5-hour window if Plus runs dry.
2. **CodeRabbit, kept and restructured as the once-per-PR gate.**
   - Stay on Team.
   - Opt PRs in with a `review-ready` label, or set `auto_incremental_review: false` and `auto_pause_after_reviewed_commits: 1`.
   - Turn on usage-based reviews in Automatic mode with a monthly cap, about $400-500 at one review per PR.
   - Have agents re-trigger rather than skip after a rate-limit notice.
   - Optionally move iteration onto `coderabbit review --agent`, which has its own hourly bucket and appears not to be subject to the 7-day bands.
   - This keeps the reviewer you rate best, and is the only setup that guarantees no skipped CodeRabbit review.
3. **Claude Code `/code-review` locally and claude-code-action with the subscription token, as the label-triggered second opinion on risky PRs.**
   - It is level with CodeRabbit on Martian online and already paid for.
   - Label-gating keeps it from draining the interactive Max quota and keeps it inside "ordinary, individual usage".
4. **Greptile on credits, if you would rather replace CodeRabbit than pay its overage.**
   - It has the highest-precision large-sample result on Martian, no seat fee and no published rate limit.
   - Auto tier selection and a CLI at the same price.
   - At one review per PR it costs about the same as CodeRabbit's overage (roughly $555-1,700 a month). It is the fallback if CodeRabbit's overage bill or quality disappoints.

**Watch list, not shortlisted:**

- **Kodus self-hosted:** uncapped and accepts any model. But it needs a public webhook, cannot use either subscription, and its quality on a local 27B model is unproven.
- **cubic CLI:** top-two quality on Martian and runs on your subscriptions, but it is alpha and its PR plans are line-capped.

## Gaps

- Not published anywhere: the size of Codex's Code Review allowance, Graphite's "limited" numbers, Bugbot's bot-PR cap, and Google's Enterprise review price.
- Unconfirmed:
  - Whether CodeRabbit bills an incremental review for the changed files only.
  - Whether the 7-day bands apply to the CLI on self-serve plans (the docs imply they do not).
- Martian's online numbers are a rolling 30-day snapshot. Read through a browser on 2026-12-03, the same figures were reported by four separate research passes.
