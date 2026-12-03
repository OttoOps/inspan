# How strong AI PR reviewers are built: methods and evidence

> **Correction.** The 52.5% figure for the agentic `codex exec` review below came from a run given a later version of the pull request description, which described the fix for one major defect. Rerun with the description as it stood at review time, the same prompt scored 47.5% and 50.5%. See [benchmark.md](benchmark.md) for those reruns and the comparison of review briefs.

Research date: 2026-12-03. Scope: what makes an AI pull-request reviewer catch real bugs at or above CodeRabbit's level, on frontier models, local models or both. Every claim carries a source and its date. "Vendor-reported" marks numbers a vendor published about its own product; "self-run" marks a benchmark where the publisher also competes.

Local context: on t3-codemode PR #461 (22 verified defects, severity-weighted recall) CodeRabbit round 1 scored 42%, PR-Agent diff-only 26-27%, a single 560k-token stuffed call 42%, and an agentic `codex exec` with the PR body and a whole-project prompt 52.5% (`../bench/context-investigation.md`).

Prompt copies fetched for this note: `dl/code-review.md` (Anthropic plugin, current), `dl/code-review-2025-11.md` (plugin v1 with the 0-100 confidence rubric), `dl/codex-rubric.md` (Codex review rubric), `dl/martian.json` (Martian offline results).


## 1. How the top commercial reviewers work

Common shape across every vendor that has published details: **(a) gather context beyond the diff, (b) generate candidates with one or more agents that can explore the repo, (c) filter candidates with a separate verification or judge step, (d) dedupe, rank by severity, post only the top tier.** They differ mainly in how agentic step (b) is and how they verify in (c).

### CodeRabbit

- **Context.** Each review clones the repo into an isolated sandbox and builds a fresh code graph (definitions and references) for that review, rather than relying only on a pre-built index. It also mines commit history for files that "frequently change together" to build a file-dependency map, and keeps "a semantic index (embeddings) of functions, classes/modules, tests, and prior PRs/changes" so it can search "by purpose, not just keywords" ([CodeRabbit, 2025-09-05](https://coderabbit.ai/blog/how-coderabbit-delivers-accurate-ai-code-reviews-on-massive-codebases)). Other sources it pulls: linked Jira/Linear/GitHub issues (checked against the PR), past PR titles and descriptions, path-scoped instructions, imported agent rules files (Cursor, Copilot, Cline, Windsurf), chat "learnings", and live web lookups of release notes. It claims "a 1:1 ratio of code-to-context in our LLM prompts" ([CodeRabbit, 2025-07-17](https://www.coderabbit.ai/blog/context-engineering-ai-code-reviews)). The May 2026 description adds cross-repo graph tracing and MCP-connected documents ([CodeRabbit, 2026-05-19](https://coderabbit.ai/blog/explainable-reviews-coderabbit-review-context-engine)).
- **Static analysis.** 20+ (2025-04) and later 40+ linters and SAST tools run in the sandbox; "Tool results are validated by a verification agent" to cut linter noise ([Google Cloud blog, co-written by CodeRabbit's CEO, 2025-04-22](https://cloud.google.com/blog/products/ai-machine-learning/how-coderabbit-built-its-ai-code-review-agent-with-google-cloud-run); [CodeRabbit, 2025-07-17](https://www.coderabbit.ai/blog/context-engineering-ai-code-reviews)).
- **Agency.** "CodeRabbit's AI agent creates shell scripts to navigate the code, search for specific patterns (using tools like cat, grep, and even ast-grep) ... It can even generate Python code for analysis." Reviews "often [take] 10-20 minutes" on 8 vCPU / 32 GiB instances ([Google Cloud, 2025-04-22](https://cloud.google.com/blog/products/ai-machine-learning/how-coderabbit-built-its-ai-code-review-agent-with-google-cloud-run)). CodeRabbit calls itself a hybrid: "a pipeline in a way, and a lot of the work goes into preparing the context" (CEO, quoted in [The AI Engineer, 2026-06-20, sponsored by CodeRabbit](https://theaiengineer.substack.com/p/how-coderabbit-actually-works)); agentic investigation happens inside fixed pipeline stages ([CodeRabbit, 2025-05-29](https://coderabbit.ai/blog/pipeline-ai-vs-agentic-ai-for-code-reviews-let-the-model-reason-within-reason)).
- **Verification.** "A review agent proposes possible comments. Verification agents then filter them against code guidelines, configuration, and team preferences"; the verifier generates "shell/Python checks (think grep, ast-grep) to confirm assumptions before posting" ([2026-05-19](https://coderabbit.ai/blog/explainable-reviews-coderabbit-review-context-engine); [2025-09-05](https://coderabbit.ai/blog/how-coderabbit-delivers-accurate-ai-code-reviews-on-massive-codebases)).
- **Models.** Routed by task: cheap models for simple work, frontier models for deep reasoning, "open models where they meet the quality bar" ([2026-05-19](https://coderabbit.ai/blog/explainable-reviews-coderabbit-review-context-engine)). A sponsored third-party write-up claims 7-8 models per review (small models compress context, a planner splits work, a judge verifies) but cites no primary source for that ([The AI Engineer, 2026-06-20](https://theaiengineer.substack.com/p/how-coderabbit-actually-works)).
- **Incremental and learnings.** Incremental review of only new commits is on by default; auto-review pauses after 5 reviewed commits by default. Learnings are stored from chat corrections and scoped per repo or org ([CodeRabbit docs, auto-review](https://docs.coderabbit.ai/configuration/auto-review); [learnings](https://docs.coderabbit.ai/knowledge-base/learnings)).
- **Security harness (2026).** CodeRabbit's security product runs map, hunt, verify, fix stages and argues the harness matters as much as the model; it reports 86.7% detection on an internal subset of known OSS vulnerabilities vs 62.0% for Codex Security and 40.0% for Claude Security (self-run) ([CodeRabbit, 2026-10-06](https://coderabbit.ai/blog/security-agent-benchmarks); [2026-11-24](https://coderabbit.ai/blog/how-we-build-a-security-harness-that-finds-real-vulnerabilities)).

### Cursor Bugbot

The most detailed public account of hill-climbing a reviewer ([Cursor, "Building a better Bugbot", 2026-01-15](https://cursor.com/blog/building-bugbot)):

- **v1 (July 2025):** eight parallel bug-finding passes, each "received a different ordering of the diff"; bucket similar bugs; **majority voting drops bugs found in only one pass**; merge each bucket; filter unwanted categories (compiler warnings, docs); **a validator model** catches false positives; dedupe against earlier runs. Running multiple passes with voting was "one of the most effective quality improvements we found early on".
- **Fall 2025: fully agentic.** "The largest gains came from" moving to an agent that calls tools and chooses where to look. Prompting flipped from restraining the model to **aggressive prompts, because the agent was "too cautious."** Context moved from static to dynamic. "Even small changes in tool design or availability had an outsized impact on outcomes." "Many changes, surprisingly, regressed our metrics."
- **Metric.** Resolution rate: an LLM judge decides at merge time whether the author fixed each flagged bug (spot-checked with authors). 40 major experiments took it from 52% to over 70% and bugs flagged per run from 0.4 to 0.7; offline eval is "BugBench", real diffs with human-annotated bugs.
- **Learning (2026-04-08).** Reactions, replies and human reviewers' comments about missed bugs become candidate rules; rules are promoted to active as signal accumulates and disabled on consistent negative signal. 44,000+ learned rules across 110,000+ repos. Resolution rate "nearing 80%" ([Cursor, 2026-04-08](https://cursor.com/blog/bugbot-learning)).
- **Cross-vendor resolution rates (Cursor-run, public repos, LLM judge):** Bugbot 78.13% (50,310 PRs), Greptile 63.49%, CodeRabbit 48.96%, Copilot 46.69%, Codex 45.07%, Gemini Code Assist 30.93% ([2026-04-08](https://cursor.com/blog/bugbot-learning)). Resolution rate is a precision proxy; it says nothing about bugs missed.
- **June 2026:** 3x faster, 22% cheaper, "finds 10% more bugs per review"; local `/review` before push ([Cursor, 2026-06](https://cursor.com/blog/bugbot-updates-june-2026)). Running code to verify its own reports was announced as next (Jan 2026); I found no confirmation it shipped.

### Greptile

- **v2 to v3 (2025-11-26): pipeline to agent.** v2 was a fixed flowchart (diff, codebase context, external context, comments); "The rigidity of the flowchart prevents the system from using new information that it gets from the search step." v3 runs a loop with codebase search, git history and learned rules, with "a very high limit on LLM inference and tool calls" for multi-hop search. Measured v2 to v3: upvote/downvote ratio 1.44 to 5.13, action rate 34.75% to 59.24%. It uses ~3x more context tokens but cost 75% less for self-hosted customers thanks to prompt-cache hits. Precision gain is attributed to the agent being able to "challenge its own hypothesis", letting low-confidence comments be dropped ([Greptile, 2025-11-26](https://www.greptile.com/blog/greptile-v3-agentic-code-review)). Built on the Claude Agent SDK, ~90% cache hit rate ([Anthropic case study](https://claude.com/customers/greptile)).
- **Context.** A repo graph of functions, classes, imports and dependencies ([Greptile docs](https://greptile.com/docs/code-review/key-features)).
- **Noise control by learning (2024-12-18).** 79% of comments were nits, 19% good, 2% wrong. Prompting, few-shot examples and an LLM severity judge all failed: "The LLMs judgment of its own output was nearly random." What worked: per-team embeddings of past comments labeled by upvote/downvote/addressed; block a new comment if it is close to 3+ downvoted ones. **Address rate rose from 19% to 55+% in two weeks** ([Greptile, "Make LLMs shut up", 2024-12-18](https://greptile.com/blog/make-llms-shut-up)).

### OpenAI Codex code review

- **A trained reviewer.** GPT-5-Codex "has been trained specifically for conducting code reviews"; "it navigates your codebase, reasons through dependencies, and runs your code and tests," and "matches the stated intent of a PR to the actual diff" ([OpenAI, 2025-09-15](https://openai.com/index/introducing-upgrades-to-codex/)). Human graders found 4.4% of GPT-5-Codex comments incorrect vs 13.7% for GPT-5 (high), and 52% high-impact vs 39% (OpenAI chart, as reported by [The New Stack, 2025-09](https://thenewstack.io/openai-launches-a-new-gpt-5-model-for-its-codex-coding-agent/)).
- **Design statement (2025-12-01).** Precision first: "modestly reduced recall in exchange for high signal quality and developer trust." Post a finding only when P(correct)·C_saved − C_verify − P(incorrect)·C_false_alarm > 0. Giving GPT-5 "repository access and code execution" made "a stronger reviewer," catching more critical issues with fewer false alarms; review-specific training helped further. Verification is cheaper than generation: a reviewer with a small fraction of the generator's token budget caught a large share of known high-severity issues; extra budget mostly improved calibration. Recall on Codex-written code fell faster than on human code as thinking budget shrank. Deployment: 52.7% of comments lead to a code change, 80%+ positive reactions, 100k+ external PRs/day ([OpenAI, "A Practical Approach to Verifying Code at Scale", 2025-12-01](https://openai.com/safety-alignment/scaling-code-verification/)).
- **The prompt is open source.** `codex-rs/prompts/templates/review/rubric.md` (last changed 2026-07-21): flag only discrete, actionable bugs introduced by the change that the author would fix; "It is not enough to speculate that a change may disrupt another part of the codebase ... one must identify the other parts of the code that are provably affected"; "Do not stop at the first qualifying finding"; P0-P3 tags, per-finding `confidence_score`, an overall-correctness verdict, and AGENTS.md rule attribution with line citations ([openai/codex](https://github.com/openai/codex/blob/main/codex-rs/prompts/templates/review/rubric.md)).
- **On GitHub it posts only P0 and P1.** Repo rules go in a `## Code Review Rules` section of the nearest AGENTS.md; OpenAI recommends starting with two or three rules and removing any that create noise ([OpenAI docs](https://learn.chatgpt.com/docs/third-party/github)).

### Anthropic Claude Code Code Review (managed), /code-review, ultrareview, and the open-source plugin

- **Managed service (2026-03-09).** Several agents search in parallel, a verification step filters false positives, findings are deduped and ranked by severity. Anthropic-internal: PRs with substantive review comments rose from 16% to 54%; large PRs (1,000+ lines) get findings 84% of the time (7.5 avg), small PRs (<50 lines) 31% (0.5 avg); "less than 1% of findings are marked incorrect"; ~20 min and $15-25 per review ([Anthropic, 2026-03-09](https://claude.com/blog/code-review)). The docs say it works "from reading the diff and the surrounding code, without building or running your code", reads `REVIEW.md` only from the base branch, and has Quick/Standard/Deep levels ([docs](https://code.claude.com/docs/en/code-review)).
- **Ultrareview** (`/code-review ultra`): a larger fleet in a cloud sandbox where "every reported finding is independently reproduced and verified"; 5-15 min, $5-25 ([docs](https://code.claude.com/docs/en/ultrareview)). Local `/code-review` trades coverage for confidence by effort level: at `low` it reports only its most confident findings; `medium` to `max` broaden coverage ([docs](https://code.claude.com/docs/en/code-review-local)).
- **Open-source plugin, version 1 (2025-10 to 2025-11).** Haiku gate, Haiku CLAUDE.md finder, a summary agent, then **5 parallel Sonnet specialists**: CLAUDE.md compliance, shallow diff-only bug scan, git blame/history, comments on previous PRs touching the same files, and code-comment compliance. Each issue then goes to a parallel Haiku scorer with a verbatim **0/25/50/75/100 confidence rubric**; issues under 80 are dropped ([anthropics/claude-code @ b85cc44, 2025-11-12](https://github.com/anthropics/claude-code/blob/b85cc4474f/plugins/code-review/commands/code-review.md)).
- **Current plugin (2025-12 onward, now in `claude-plugins-official`).** The numeric scorer was replaced by **per-issue validation subagents** (Opus for bugs, Sonnet for rules) that re-check each issue against the code with the PR title and description. Two Sonnet CLAUDE.md agents plus two Opus bug agents; one bug agent is told to "Focus only on the diff itself without reading extra context" and both are told to flag only compile failures, definite logic errors, and quotable rule violations: "If you are not certain an issue is real, do not flag it." Its false-positive list excludes pre-existing issues, linter-catchable issues, and "Potential issues that depend on specific inputs or state" ([claude-plugins-official](https://github.com/anthropics/claude-plugins-official/blob/main/plugins/code-review/commands/code-review.md)). This is a **precision-tuned, mostly diff-local design**. Its defaults suppress the cross-file, state-dependent defects that made up most of the gap in the local benchmark.
- `pr-review-toolkit` ships specialist subagents (silent-failure-hunter, type-design-analyzer, pr-test-analyzer, comment-analyzer, code-reviewer with a "report only ≥ 80" rubric) ([claude-plugins-official](https://github.com/anthropics/claude-plugins-official/tree/main/plugins/pr-review-toolkit/agents)).

### Graphite Diamond / Graphite Agent (Cursor since 2025-12)

- **Precision-first, measured by action rate.** A talk on lessons from millions of reviews: about 50% of human review comments lead to a change in the same PR, and Diamond reached 52% by restricting itself to comment classes developers accept (bugs, accidentally committed code, performance, security, doc mismatches, local-style issues) and pruning the rest. Downvote rate under 4%. "Model capability and developer receptiveness are separate axes." ([Tomas Reimers, AI Engineer World's Fair, 2025](https://www.ai.engineer/talks/TswQeKftnaw-ai-powered-entomology-lessons-from-millions-ai)).
- Evals are built from its own comments on internal PRs, labeled accepted or rejected, with scorers for line-range placement, similarity and thumbs ([Braintrust case study, undated](https://www.braintrust.dev/blog/graphite)).
- The cost of this precision: on Augment's offline benchmark Graphite had the highest precision (75%) but found 12 of 137 bugs (8.8% recall, 0.3 comments/PR) ([Augment, 2026-03-10](https://augmentcode.com/blog/how-we-built-high-quality-ai-code-review-agent)); Greptile's self-run benchmark had it at 6% catch rate ([Greptile benchmark](https://www.greptile.com/benchmarks)). Cursor acquired Graphite on 2025-12-19 ([TechCrunch](https://techcrunch.com/2025/12/19/cursor-continues-acquisition-spree-with-graphite-deal)).

### Qodo (PR-Agent / Qodo Merge / Qodo 2.0)

- **Qodo 2.0 (2026-02-04):** specialist agents, each "with its own dedicated context", plus a judge agent that "resolves conflicts, removes duplicates, and filters out low-signal results"; the context engine includes past PRs and accepted or rejected suggestions. Self-run benchmark (verified bugs injected into real OSS PRs): F1 60.1%, recall 56.7% ([Qodo, 2026-02-04](https://www.qodo.ai/blog/introducing-qodo-2-0/)). Competitors are not named in the text.
- **PR-Agent OSS** is a single pass plus a "self-reflection" re-score of suggestions on 0-10 ([Qodo docs](https://qodo-merge-docs.qodo.ai/core-abilities/self_reflection)); RAG context enrichment is enterprise-only (see `../bench/context-investigation.md`).

### Augment Code Review

- Uses its Context Engine (semantic retrieval) for dependencies and call sites; argues "precision is easy to raise with filtering, but recall depends on retrieval." Design lessons: minimally overlapping tools; **inject large known inputs (diff, existing comments) deterministically instead of making the agent retrieve them**; directory-scoped guidelines; model pairing matters ("GPT models performed best for Augment so far"). Self-run offline bench (10 PRs, 5 repos, 137 golden bugs): Augment F1 53.8% / recall 62.8% / precision 47.0%, Bugbot F1 44.9%. Production: 1.03 bugs fixed per PR vs 0.54 for humans; comment true-positive rate 45% vs 50% for humans ([Augment, 2026-03-10](https://augmentcode.com/blog/how-we-built-high-quality-ai-code-review-agent)).

### cubic

- A single generalist agent with one big prompt "quickly fell apart"; stacking per-case rules in one prompt failed because the agent "frequently overlooked many rules"; longer prompts, temperature and sampling changes gave "little meaningful improvement". What worked: **micro-agents** (planner, security, duplication, editorial), **reasoning before each finding** with a confidence field, and **cutting tools** to "a simplified LSP and a basic terminal". Result: 51% fewer false positives "without sacrificing recall", median comments per PR halved (vendor-reported, six weeks, hundreds of PRs) ([cubic, 2025-06-19](https://www.cubic.dev/blog/learnings-from-building-ai-agents)).

### In-house systems at large companies

- **Uber uReview (2025-08-12).** Three generators by concern (standard bugs, best practices, AppSec); a grader prompt scores quality and confidence, with thresholds per assistant, language and category; semantic dedupe; a category classifier suppresses categories developers historically rate low (readability nits, minor logging, low-impact perf, style). Best pairing: **Claude-4-Sonnet generator + o4-mini-high grader**, highest F1 of all setups (GPT-4.1 grader 4.5 F1 points lower). 75% of comments rated useful; 65% addressed vs 51% for human comments. "Single-shot prompting wasn't enough." "Addressed" is measured by re-running the reviewer 5 times on the final commit ([Uber, 2025-08-12](https://www.uber.com/us/en/blog/ureview/)).
- **Atlassian RovoDev (ICSE-SEIP 2026; deployed 2024-06 to 2025-06).** Claude 3.5 Sonnet zero-shot generation, then a factual-correctness LLM judge and a **ModernBERT actionability classifier trained on 50k+ of its own comments labeled by whether they led to a code change**. 38.7% code-resolution rate vs 44.45% for human comments; PR cycle time -30.8%. Ablations: the classifier added +20 points on location-matched alignment with human comments; the LLM factual judge had "minimal" effect; review guidelines were the largest prompt component (~5 points); PR and Jira info gave 1-3 points ([arXiv 2601.01129](https://arxiv.org/html/2601.01129v2)).
- **ByteDance BitsAI-CR (FSE 2025).** Two fine-tuned LLMs: RuleChecker over a 219-rule taxonomy, then ReviewFilter to verify. 75.0% precision; "Outdated Rate" (flagged lines later changed) 26.7% for Go; 12,000+ weekly users ([arXiv 2501.15134, 2025-01](https://arxiv.org/abs/2501.15134)).
- **Meta CQS (NeurIPS 2025 note).** Two fine-tuned Llama 3 models (one finds issues, one critiques generated reviews) plus hand-written filter rules; ~60% week-over-week user-reported helpfulness ([arXiv 2508.02732](https://arxiv.org/pdf/2508.02732)).
- **Mozilla and Ubisoft RevMate (2024-11).** GPT-4o with RAG and an LLM judge: only 8.1% (Mozilla) and 7.2% (Ubisoft) of comments accepted; functional comments 4.8-5.2% ([arXiv 2411.07091](https://arxiv.org/html/2411.07091v1)). Diff-plus-RAG single shot was weak in 2024.
- **Beko with Qodo (ICSE-SEIP 2025).** 73.8% of automated comments resolved, but average PR closure time rose from 5h52m to 8h20m ([arXiv 2412.18531](https://arxiv.org/abs/2412.18531)).

## 2. Techniques with measured effects

"Measured" means a controlled comparison or a before/after with numbers. "Asserted" means the source states the effect without a number or without a comparison. Relative changes are marked "rel."

| Technique | What it improved, by how much | Kind of evidence | Source (date) |
|---|---|---|---|
| **Stronger model / more reasoning** | Top-5 recall 47.7% (opus-4.6) to 71.9% (opus-5) in five months; gpt-5.6-luna 36% to 57% from low to max effort at 23x cost | Measured, independent of the reviewer vendors (Microsoft authors) | [CRBugBench, arXiv 2610.13668 (2026-10-09)](https://arxiv.org/html/2610.13668) |
| | Codex GPT-5.6 Sol grounded recall 9.7 / 13.7 / 15.8 / 18.5 at Low / Medium / High / Max | Measured (leaderboard) | [ReviewBench via BenchLM (2026-12-02)](https://benchlm.ai/md/benchmarks/reviewbench.md) |
| | Recall on agent-written code drops faster than on human code as thinking budget shrinks | Measured (figure only, no numbers in text) | [OpenAI (2025-12-01)](https://openai.com/safety-alignment/scaling-code-verification/) |
| **Agentic exploration instead of a fixed pipeline** | Bugbot: "the largest gains" of 40 experiments; Greptile v3: action rate 34.75% to 59.24%, upvote/downvote 1.44 to 5.13 | Measured online, vendor-run | [Cursor (2026-01-15)](https://cursor.com/blog/building-bugbot); [Greptile (2025-11-26)](https://www.greptile.com/blog/greptile-v3-agentic-code-review) |
| | Repo access + code execution gave GPT-5 "a stronger reviewer" with fewer false alarms than diff-only | Measured (human eval, figure only) | [OpenAI (2025-12-01)](https://openai.com/safety-alignment/scaling-code-verification/) |
| | **Counter-evidence:** Claude Code agent mode cut recall 42.9 to 10.1 (precision 8.7 to 39.9, F1 14.5 to 16.1); GLM-4.7 agent mode F1 16.0 to 6.7 | Measured, academic | [AACR-Bench, arXiv 2601.19494 (2026-01)](https://arxiv.org/html/2601.19494) |
| | Tool-using SWR-Agent ≈ plain LLM (F1 12.61 vs 12.49); single-turn PR-Agent best at 18.73 | Measured, academic | [SWR-Bench, arXiv 2509.01494 (2025-09)](https://arxiv.org/html/2509.01494v1) |
| | Reconciler: agents lose recall when their prompt rewards caution. Bugbot fixed this with "aggressive prompts" because the agent was "too cautious" | Asserted, vendor | [Cursor (2026-01-15)](https://cursor.com/blog/building-bugbot) |
| **Multiple samples, voting or aggregation** | 10 self-samples + LLM aggregation: Gemini-2.5-Flash F1 15.25 to 21.91 (+43.7% rel), recall 13.91 to 30.44 (+119% rel); Qwen-2.5-32B F1 +19% rel, Qwen-2.5-7B +26% rel | Measured, academic | [SWR-Bench (2025-09)](https://arxiv.org/html/2509.01494v1) |
| | Multi-model ensemble: recall +13.6% online (+12.88% offline, chart) | Measured, GitHub-run | [GitHub ReviewBench (2026-10-05)](https://blog.github.com/ai-and-ml/reviewbench-an-open-benchmark-for-ai-code-review/) |
| | 8 shuffled-diff passes with majority vote: "one of the most effective quality improvements" (no number) | Asserted, vendor | [Cursor (2026-01-15)](https://cursor.com/blog/building-bugbot) |
| | Candidate ensemble with orchestrator: +2.8% avg at 3.68x cost (paper also says +4.7% at 5.55x) | Measured, internally inconsistent | [CRBugBench (2026-10-09)](https://arxiv.org/html/2610.13668) |
| **Different model families (union)** | One provider 33.6% coverage, two providers 57.1%; 56.5% of 154 confirmed defects found by exactly one model; max single-model recall ~64% | Measured, single-org case study | [Zenodo preprint (2026-06-03)](https://zenodo.org/records/20519585) |
| | 93.4% of flagged locations caught by exactly one of 4 SaaS reviewers (146 PRs) | Measured, practitioner (author at Sentry) | [dev.to (2026-05)](https://dev.to/_vjk/best-ai-code-reviewer-in-2026-we-ran-4-in-parallel-for-3-weeks-146-prs-679-findings-1c0f) |
| | Counter-evidence: union of two models lowered F1 in every pairing (precision cost) | Measured, small (150 samples) | [arXiv 2606.15689 (2026-04)](https://arxiv.org/html/2606.15689) |
| **Separate verification / filter step** | Validator: FAR 87.8 to 75.4 but key-bug recall 31.1 to 20.0 (CPI 17.5 to 22.1) | Measured, ablation | [Kuaishou/ISCAS, arXiv 2505.17928 (2025-05)](https://arxiv.org/html/2505.17928v2) |
| | Fine-tuned ReviewFilter: precision 54.5 to 67.1 (another table: 57.0 to 65.6) | Measured | [BitsAI-CR, arXiv 2501.15134 (2025-01)](https://arxiv.org/html/2501.15134v1) |
| | Fine-tuned Llama-70B validator: precision 13.5% to 78.2%, recall 9.25% to 1.2% | Measured | [Meta CQS, arXiv 2508.02732 (2025-08)](https://arxiv.org/html/2508.02732) |
| | Cheap LLM factual-correctness judge: "minimal impact"; trained ModernBERT actionability classifier: +15-20 points alignment | Measured, ablation | [RovoDev, arXiv 2601.01129 (2026-01)](https://arxiv.org/html/2601.01129v2) |
| | LLM self-scoring of severity 1-10: "nearly random" | Measured informally, vendor | [Greptile (2024-12-18)](https://greptile.com/blog/make-llms-shut-up) |
| | Cross-model grader (Claude-4-Sonnet generator, o4-mini-high grader) beat GPT-4.1 grader by 4.5 F1 | Measured, Uber-internal | [Uber (2025-08-12)](https://www.uber.com/us/en/blog/ureview/) |
| | Reflexion-style self-critique: recall +5.8 to +9.2 points, signal-to-noise 5.11 to 1.95 | Measured, academic | [CR-Bench, arXiv 2603.11078 (2026-03)](https://arxiv.org/html/2603.11078v1) |
| | Adversarial refuter at ≥0.90: FP rate ~35% to ~6% at ~$0.05/PR | Measured, practitioner, unaudited | [dev.to (Jul, year not shown)](https://dev.to/kirandeepjassalcrypto/ai-code-review-that-engineers-actually-trust-the-pipeline-we-run-on-every-pull-request-21fp) |
| **Executing code or tests to confirm** | Agents execute code in ~8% of turns; Claude models execute more (9.7% vs 6.9%), which the authors link to a few extra bugs found | Measured, observational | [CRBugBench (2026-10-09)](https://arxiv.org/html/2610.13668) |
| | Ten LLM reviewers unanimously endorsed a nonexistent OpenSSL padding oracle until one empirical test killed it; 79-83% of candidates killed by refute gates | Measured case study (security) | [Refute-or-Promote, arXiv 2604.19049 (2026-04)](https://arxiv.org/abs/2604.19049) |
| | Ultrareview: "every reported finding is independently reproduced and verified"; CodeRabbit verification scripts; Bugbot planned it | Asserted, no numbers | [Anthropic docs](https://code.claude.com/docs/en/ultrareview); [CodeRabbit (2025-09-05)](https://coderabbit.ai/blog/how-coderabbit-delivers-accurate-ai-code-reviews-on-massive-codebases) |
| **Callers/callees and data-flow context** | Key-bug recall 23.7 (diff only) to 37.0 (left-flow slice) to 39.3 (full-flow slice), single reviewer | Measured, ablation | [arXiv 2505.17928 (2025-05)](https://arxiv.org/html/2505.17928v2) |
| **Bulk context (more files, retrieval, stuffing)** | All 8 models "degrade monotonically" as context grows from diff-only to full | Measured | [SWE-PRBench, arXiv 2603.26130 (2026-03)](https://arxiv.org/abs/2603.26130) |
| | BM25 top-3 context cut Claude-4.5-Sonnet F1 by 31%; embedding retrieval also lowered it | Measured | [AACR-Bench (2026-01)](https://arxiv.org/html/2601.19494) |
| | BM25 top-1 beat top-5 (Claude Sonnet 4 51.0 vs 41.9; Qwen3 47.3 vs 33.6) | Measured | [CodeFuse-CR-Bench, arXiv 2509.14856 (2025-10)](https://arxiv.org/html/2509.14856v3) |
| | Surrounding code lowered defect-localization Pass@1 by 2.7% (closed models) | Measured | [ContextCRBench, arXiv 2511.07017 (2025-11)](https://arxiv.org/html/2511.07017v1) |
| **PR description / linked issue** | Issue + PR text: quality-estimation F1 36.1 to 64.4 (closed models, +78% rel); defect localization +13-15% rel; issue text beat surrounding code | Measured | [ContextCRBench (2025-11)](https://arxiv.org/html/2511.07017v1) |
| | PR info and Jira info: 1-3 points each | Measured, ablation | [RovoDev (2026-01)](https://arxiv.org/html/2601.01129v2) |
| | **Hazard:** a misleading PR description and code comment made every model endorse the buggy condition | Measured case | [CRBugBench (2026-10-09)](https://arxiv.org/html/2610.13668) |
| **Repo rules / review guidelines** | Review guidelines were the largest prompt component, ~5 points | Measured, ablation | [RovoDev (2026-01)](https://arxiv.org/html/2601.01129v2) |
| | Many rules in one prompt were "frequently overlooked"; splitting into narrow agents worked | Asserted, vendor | [cubic (2025-06-19)](https://www.cubic.dev/blog/learnings-from-building-ai-agents) |
| | Start with 2-3 concise AGENTS.md review rules, drop noisy ones | Advice | [OpenAI docs](https://learn.chatgpt.com/docs/third-party/github) |
| **Learning from accepted and rejected comments** | Embedding filter against downvoted comment clusters: address rate 19% to 55+% in two weeks | Measured, vendor | [Greptile (2024-12-18)](https://greptile.com/blog/make-llms-shut-up) |
| | Classifier trained on 50k+ own comments labeled by "led to a code change": +15-20 points | Measured, ablation | [RovoDev (2026-01)](https://arxiv.org/html/2601.01129v2) |
| | Learned rules from reactions, replies and missed-bug comments (44k rules); resolution rate 52% to ~78% overall (not isolated) | Measured, not isolated | [Cursor (2026-04-08)](https://cursor.com/blog/bugbot-learning) |
| | Suppressing low-value categories (readability nits, logging, low-impact perf) kept usefulness above 75% | Measured online | [Uber (2025-08-12)](https://www.uber.com/us/en/blog/ureview/) |
| **Specialist sub-agents per concern** | 51% fewer false positives "without sacrificing recall", comments per PR halved | Measured, vendor, no ablation published | [cubic (2025-06-19)](https://www.cubic.dev/blog/learnings-from-building-ai-agents) |
| | Used by Uber (3 generators), Qodo 2.0, Cloudflare (up to 7), Anthropic's plugin; no controlled ablation found | Asserted | see section 1; [Cloudflare (2026-04-20)](https://blog.cloudflare.com/ai-code-review) |
| **Fine-tuning on review data** | GPT-5-Codex (review-trained): 4.4% incorrect comments vs 13.7% for GPT-5 high; high-impact 52% vs 39% | Measured, OpenAI chart via press | [The New Stack (2025-09)](https://thenewstack.io/openai-launches-a-new-gpt-5-model-for-its-codex-coding-agent/) |
| | Fine-tuned Qwen3-8B judging comment validity: 75.0% accuracy vs 51.3% for Gemini 2.5 Pro | Measured | [CodeFuse-CR-Bench (2025-10)](https://arxiv.org/html/2509.14856v3) |
| | SFT+DPO beat base Llama (precision 11.3% base) where SFT alone did not | Measured | [Meta CQS (2025-08)](https://arxiv.org/html/2508.02732) |
| | ContextCRBench as reward for a self-evolving reviewer: 0.2375 to 0.3847 (+62% rel) | Measured, ByteDance | [ContextCRBench (2025-11)](https://arxiv.org/html/2511.07017v1) |
| **Line-numbered diff format** | Inline "linenumber‖code" format: key-bug recall 30.4 to 37.0 | Measured, ablation | [arXiv 2505.17928 (2025-05)](https://arxiv.org/html/2505.17928v2) |
| **Bounded, deterministic harness** | OpenCodeReview vs Claude Code on the same model: SEM-F1 25.1 vs 11.6 (Opus 4.6), 20.4 vs 11.9 (GLM-5.1), 5-15x fewer tokens; no component ablation | Measured, whole-system | [arXiv 2608.09290 (2026-08-11)](https://arxiv.org/html/2608.09290) |

What the table says, taken together:

- **Recall comes from the model, its reasoning budget, and from sampling more than once.** Verification and learning buy precision and acceptance, and several verifiers measurably cost recall (Kuaishou 31 to 20, Meta 9.25% to 1.2%).
- **Agency is not automatically good.** Agents beat pipelines where the vendor tuned the prompt for finding things (Bugbot, Greptile, OpenAI). Off-the-shelf agent harnesses with cautious defaults lose recall (AACR-Bench Claude Code 42.9 to 10.1).
- **Targeted context beats bulk context.** Data-flow slices and callers help (23.7 to 39.3). Bulk retrieval and long stuffed prompts hurt in four independent studies. This matches the local run, where a 585k-token prompt got no more reasoning than a 208k-token one.
- **Intent text is cheap and strong, but it is a claim to check, not ground truth.**

## 3. Benchmarks and independent comparisons

**Rule of thumb from this section: every vendor-run benchmark ranks its author first** ([DeepSource, 2026-02-26](https://deepsource.com/blog/ai-code-review-benchmarks)). Greptile is 82% on its own run, 45% F on Augment's re-score of the same 50 PRs, 51.1 F1 on Martian offline, and 27.2 grounded F1 on GitHub's ReviewBench. Weight the multi-vendor, open-data sets highest.

### Tool-versus-tool

| Benchmark (who, date) | Construction | Headline results | CodeRabbit |
|---|---|---|---|
| **Martian Code Review Bench, offline** (research lab, open source; repo 2026-02-06, data updated 2026-11) | 50 PRs from Sentry, Grafana, Cal.com, Discourse, Keycloak; 173 human-verified golden comments (builds on the Greptile/Augment set); LLM judge, run under Opus 4.5, Sonnet 4.5 and GPT-5.2 | Core profile, Opus judge, P/R/F1: Qodo Extended 67.1/64.6/65.8; cubic 61.5/65.8/63.6; Augment 59.5/65.2/62.2; Qodo 55.4/62.0/58.5; Bugbot 56.9/46.8/51.4; Greptile v4.1 50.9/51.3/51.1; Copilot 38.5/66.5/48.7; Claude Code 46.3/48.1/47.2; Graphite 100/7.6/14.1 | **32.6 / 59.5 / 42.2** (94 TP, 194 FP) |
| Martian online | Up to 500 merged PRs per bot per day; an LLM matches bot comments to later developer fixes. Martian says it cannot make fair tool-to-tool comparisons because adoption correlates with repo type | Greptile cites itself #1 at F1 65.1 (P 84.3, R 53.0) as of 2026-12-01 | F1 60.8, P 66.8, R 55.8 (as cited by Greptile) |
| **GitHub ReviewBench** (GitHub/Microsoft, 2026-10-05; conflict for Copilot) | 219 PRs, 187 repos, 19 languages; gold set from human reviews, follow-up commits, static tools and several LLMs; senior-engineer relabel agreement 96.6%; Claude Sonnet 5 grader; headline = grounded recall | Small agent harnesses on frontier models lead (OhMyBug P81.7/R60.2/F69.3); Copilot Max R28.0; Qodo R22.1; Greptile R16.2. Precision 80-90% for nearly everyone, so recall decides | not listed |
| Greptile benchmark (Greptile, 2025-07) | 50 bug-fix PRs traced to the bug-introducing change; recall only, false positives not penalized | Greptile 82%, Bugbot 58%, Copilot 52-54%, Graphite 6% | 44% |
| Augment re-score (Augment, 2025-12-11, upd. 2026-06-18) | Same 50 PRs, golden comments "expanded and corrected" | Augment (GPT-5.2) P65/R55/F59; Bugbot 60/41/49; Greptile 45/45/45; Codex 68/29/41; Claude Code 23/51/31 | 36/43/39 |
| Entelligence (2026-01-15, upd. 2026-05-15) | Same 5 repos, 67 golden comments generated by an LLM ensemble then human-validated | Entelligence F1 47.2; Codex 45.4; Claude 42.8; Bugbot 39.4; Greptile 36.9 | F1 33.0, **highest recall 49.2**, P 24.8 |
| Macroscope (2025-09-17) | 118 self-contained runtime bugs, 45 repos | Macroscope 48.3%; Bugbot 42.4%; Graphite 18.3% | 45.8%, 10.84 comments/PR (Bugbot 0.91) |
| Qodo PR-Review-Bench (2026-02-04) | 100 PRs with LLM-**injected** bugs and rule violations | Qodo F1 60.1 (competitor numbers only in images) | - |
| Cursor resolution-rate comparison (2026-04-08) | LLM judge decides whether each comment was addressed by merge; public repos | Bugbot 78.1%; Greptile 63.5%; Copilot 46.7%; Codex 45.1% | 49.0% (a precision proxy) |
| AIMultiple RevEval (analyst, Nov 2025 tool versions) | 309 PRs, GPT-5 judge rubric plus 10 developers on 35 PRs; scores helpfulness and depth | CodeRabbit #1 on 50.8% of PRs, 1.18 bugs/PR; Greptile 0.85; Bugbot 0.74 | ranked first |

Sources: [Martian repo](https://github.com/withmartian/code-review-benchmark) (numbers above recomputed by me from `offline/analysis/benchmark_dashboard.json`); [Greptile on Martian online (2026-12-01)](https://www.greptile.com/content-library/greptile-martian-code-review-benchmark); [GitHub ReviewBench (2026-10-05)](https://blog.github.com/ai-and-ml/reviewbench-an-open-benchmark-for-ai-code-review/) and [BenchLM mirror (2026-12-02)](https://benchlm.ai/md/benchmarks/reviewbench.md); [Greptile benchmarks](https://www.greptile.com/benchmarks); [Augment (2025-12-11)](https://www.augmentcode.com/blog/we-benchmarked-7-ai-code-review-tools-on-real-world-prs-here-are-the-results); [Entelligence](https://entelligence.ai/code-review-benchmark-2026); [Macroscope (2025-09-17)](https://macroscope.com/blog/code-review-benchmark); [Qodo](https://qodo.ai/blog/how-we-built-a-real-world-benchmark-for-ai-code-review); [Cursor (2026-04-08)](https://cursor.com/blog/bugbot-learning); [AIMultiple](https://aimultiple.com/ai-code-review-tools).

**What the head-to-heads say about CodeRabbit.** It is consistently a **high-recall, low-precision** reviewer. Martian offline recall is 59.5, within about 6 points of the best (cubic 65.8, Copilot 66.5), but precision is the lowest of the established tools (32.6). Entelligence gives it the highest recall of all. It wins helpfulness-rubric scoring (AIMultiple) and loses precision-weighted and resolution-rate comparisons. **For a recall metric like the local bench, CodeRabbit is close to the commercial ceiling**. The tools that beat it on F1 do so mainly through precision. Only a few (Qodo Extended, cubic, Augment) match or beat it on recall at the same time.

**Why the offline winners win.** Qodo Extended, cubic and Augment keep recall at 64-66 without a precision collapse. Qodo cites parallel specialist agents plus a verification and judge step; Augment cites semantic retrieval; cubic cites micro-agents and reasoning-before-finding. None published an ablation that isolates the cause.

### Academic benchmarks

- **CRBugBench** (Microsoft and MSR, arXiv 2610.13668, 2026-10-09). 865 pre-merge human-caught bugs plus 689 SZZ-traced post-merge bugs, plus 800 proprietary tasks.
  - Best: claude-opus-5 on copilot-cli, 71.9% top-5 recall overall and 79.6% on pre-merge bugs.
  - The model is the dominant driver; reasoning effort adds up to 21 points at 23x cost; a "comprehensiveness" prompt adds up to 5.8% at 10% more cost; multi-agent adds 2.8% at 3.7x cost.
  - Proprietary code scores up to 25.5% lower. Diff-visible bugs are easier (OR 2.62); larger diffs are harder (OR 0.59).
  - A misleading PR description fooled every model.
  - ([arXiv](https://arxiv.org/html/2610.13668))
- **SWR-Bench** (arXiv 2509.01494, 2025-09, FSE 2026). 1,000 verified PRs, 12 Python repos. Best single tool: PR-Agent, F1 18.73. Agent baselines did not stand out. Ten-sample aggregation gave F1 +43.7% rel. "A primary factor limiting higher F1 ... is their low precision." Functional bugs are much easier than evolvability issues (logic F1 26.2 vs organization 16.5) ([arXiv](https://arxiv.org/html/2509.01494v1)).
- **CR-Bench** (Nutanix, arXiv 2603.11078, 2026-03). 584 tasks from SWE-bench, traced back to the bug-introducing PRs. Reflexion raised recall (GPT-5.2 27.0 to 32.8) but halved signal-to-noise; precision only 3-5%. CR-Bench-v2 (2611.02566): the best agents detect ~33% of known defects ([arXiv](https://arxiv.org/html/2603.11078v1)).
- **ContextCRBench** (HIT Shenzhen and ByteDance, arXiv 2511.07017, 2025-11). 67,910 entries. Textual intent (issue plus PR description) helps more than surrounding code ([arXiv](https://arxiv.org/html/2511.07017v1)).
- **AACR-Bench** (Nanjing University and Alibaba, arXiv 2601.19494, 2026-01). 200 PRs, 10 languages, 1,505 expert-verified comments. Agent mode and BM25/embedding retrieval often lower F1; the agent trades recall for precision ([arXiv](https://arxiv.org/html/2601.19494)).
- **SWE-PRBench** (arXiv 2603.26130, 2026-03). 350 PRs. Diff-only detection is 15-31%, and all 8 models degrade monotonically as context grows ([arXiv](https://arxiv.org/abs/2603.26130)).
- **CodeFuse-CR-Bench** (Ant Group, arXiv 2509.14856, 2025-10). 601 PRs. Gemini 2.5 Pro scores best (52.37); top-1 retrieval beats top-5 ([arXiv](https://arxiv.org/html/2509.14856v3)).
- **c-CRAB** (arXiv 2603.23448, 2026-03). Review findings are checked by executable tests; PR-Agent, Devin, Claude Code and Codex "taken together can solve only around 40%" ([arXiv](https://arxiv.org/abs/2603.23448)).
- **PROBE** (arXiv 2610.35987, 2026-10). Agent recall under 21% and precision under 9% against maintainer-fixed bugs, yet 85% of the "false positives" were judged valid. **Gold sets undercount real bugs, so measured precision is pessimistic** ([arXiv](https://arxiv.org/abs/2610.35987)).

I spot-checked CRBugBench, AACR-Bench, ReviewBench, SWE-PRBench and the Martian JSON against the primary pages; the figures above match. CRBugBench's multi-agent figure is internally inconsistent in the paper itself (+2.8% at 3.68x vs +4.7% at 5.55x).

## 4. Local and open-weight models

**Bottom line: no evidence that a ~27B dense model on one GPU is competitive as the reviewer of record. Open models that come close to the frontier are 10x+ larger MoEs. The best-supported roles for a local model are a fine-tuned filter, triage, and narrow low-stakes checks. An untuned local model is weak as a verifier too.**

### Benchmarks that include open models

- **Large open MoEs are close.** On Qodo's benchmark (125 PRs, 703 bugs traced to the PR that introduced them):
  - Claude Opus 5.5 56.8 F1; **GLM 5.3 52.1 at $0.76/PR**; DeepSeek V4 Pro 49.9; Kimi K3 49.0; GPT-6 Sol (medium) 48.7.
  - Smaller open models: 24-27.
  - Vendor-run ([Qodo, 2026-10-12](https://www.qodo.ai/blog/which-llm-should-review-your-code/)). None of these fit in 32 GB.
- **The harness matters more than open vs closed.** OpenCodeReview vs Claude Code, same backend model, SEM-F1:
  - GLM-5.1 20.4 vs 11.9; DeepSeek-V4-Pro 17.9 vs 10.9; Qwen3.7-Max 21.2 vs 12.2.
  - The design is rule-guided file dispatch, six bounded tools (no bash), and an independent reflection filter that sees only the diff.
  - No component ablation ([arXiv 2608.09290, 2026-08-11](https://arxiv.org/html/2608.09290)).
- **SWR-Bench:**
  - Qwen-2.5-32B F1 13.76 vs Gemini-2.5-Pro 19.38 and DeepSeek-R1 18.58.
  - Ten-sample self-aggregation lifted Qwen-32B to 16.41 (+19% rel) and Qwen-7B by +26% rel, mostly through recall ([arXiv 2509.01494](https://arxiv.org/html/2509.01494v1)).
  - **Cheap local samples are the one measured way a small model adds recall.**
- **CodeFuse-CR-Bench:**
  - Qwen3-235B 40.45 vs Gemini 2.5 Pro 52.37.
  - Qwen3 loses more than Gemini from extra retrieved context (47.3 at top-1 to 33.6 at top-5).
  - **A fine-tuned Qwen3-8B reward model judged comment validity at 75.0% accuracy / 80.6% F1, vs 51.3% / 61.4% for Gemini 2.5 Pro** ([arXiv 2509.14856](https://arxiv.org/html/2509.14856v3)).
- **MCR-Bench (multi-round review):** DeepSeek V3.2 F1 0.490 with the highest precision of the seven models (0.625); Qwen3 Max 0.357 ([arXiv 2608.27442, 2026-08](https://arxiv.org/html/2608.27442v1)).

### Field reports on local models (anecdotal, but concrete)

- **32B models on a 22 KB diff, against Codex.**
  - Codex: 9/9 actionable findings. deepseek-r1:32b: 0/6. qwen2.5-coder:32b: 0/3. qwen3-coder:30b: unparseable output.
  - Confound: the local models saw only the diff; Codex could read the repo and run tests.
  - Verdict: "Not a fit: reviewer of record, gate decisions, or pass/fail votes"; useful for JSON repair, summaries, dedup, and "naming risk areas as hypotheses for a harness to test."
  - "Their stated confidence (0.75–0.9) didn't match the quality of the evidence" ([GitHub issue, 2026-10-28](https://github.com/thurlow-research/HumanOversightSystem/issues/2196)).
- **Qwen3.6-35B-A3B Q4 on llama.cpp, one known real bug, 3 runs each.**
  - Sonnet 5: 3/3. Haiku 5.5: 2/3. Qwen: 0/3, even when given the function list. It read the right function and reasoned the bug away.
  - It also needed a 65k context and `max_tokens` cut to 45k ([TabNews, late 2026](https://www.tabnews.com.br/kenimo49/coloquei-a-revisao-de-codigo-com-ia-pra-rodar-num-llm-local-de-graca-funcionou-mas-ele-nao-encontrou-o-bug-que-o-claude-sonnet-5-pegou-nas-tres-rodadas)).
- **Local security review with Qwen3.6-35B-A3B and decomposed prompts.**
  - Finding counts were similar to Opus and GLM-5, but severity was miscalibrated and it marked broken OTP checks "Secure."
  - "Finding count parity is not capability parity" ([SRLabs, 2026-06-22](https://srlabs.de/blog/beyond-fable)).
- **Kimi K2.5 vs Opus 4.6 on real PRs (vendor).** Kimi cost $0.05-0.07 vs $0.73-1.34 per review, but missed the real TypeError that needed reading files outside the diff ([Kilo, Mar, year not shown](https://dev.to/kilocode/we-analyzed-how-much-kilo-code-reviewer-costs-on-real-life-coding-tasks-438c)).
- **"Frontier writes, local reviews" (DGX Spark, llama.cpp).**
  - Qwen3.6-35B-A3B passed 21/21 tasks; a dense 27B passed 19/21.
  - Synthesis, dedup and the verdict still go to a frontier model, and auth and concurrency code always get a frontier or human pass.
  - "Keep reviewer contexts short and stateless" ([SD Times, ~autumn 2026](https://sdtimes.com/sdt_dev/frontier-models-write-the-code-local-models-should-review-it/)).

### Hybrids in production that use open models

- **Cloudflare (2026-04-20).**
  - Coordinator on Opus 4.7 / GPT-5.4; code-quality, security and performance specialists on Sonnet 4.6 / GPT-5.3 Codex; **Kimi K2.5 on Workers AI for the docs, release and AGENTS.md reviewers**.
  - Risk tiers by diff size: trivial gets 2 agents, lite 4, full 7+.
  - Every specialist prompt has a "What NOT to Flag" section, and the coordinator reads source to verify uncertain findings.
  - 131,246 runs over 48,095 MRs in 30 days, mean $1.19 per review, 85.7% cache hit rate, ~1.2 findings per review. No precision or recall published ([Cloudflare](https://blog.cloudflare.com/ai-code-review); I verified these figures on the page).
- **Fine-tuned open models as the whole stack.**
  - Meta CQS: two fine-tuned Llama 3.1-70B models, collector plus validator; precision 13.5% to 78.2%, recall 9.25% to 1.2% ([arXiv 2508.02732](https://arxiv.org/html/2508.02732)).
  - ByteDance BitsAI-CR: two fine-tuned models ([arXiv 2501.15134](https://arxiv.org/html/2501.15134v1)).
  - Both are precision machines built on org-scale labeled data.
- **Uber** tried Llama-4 and DeepSeek R1; a frontier pair won ([Uber, 2025-08-12](https://www.uber.com/us/en/blog/ureview/)).

### What this means for a 32 GB GPU, llama.cpp, and a 27B model at 262k

| Role | Evidence | Verdict |
|---|---|---|
| Reviewer of record | Field reports 0/6, 0/3, 0/3; open models near the frontier are 10x larger | Not supported |
| Extra independent samples to union with frontier findings | Self-aggregation helps Qwen-32B (+19% rel F1, mostly recall); cross-family union adds coverage (Zenodo) | Plausible, cheap, **untested in a hybrid**. Worth one experiment on the local bench |
| Untuned verifier / false-positive judge | RovoDev: cheap LLM judge "minimal impact"; Greptile: self-scoring "nearly random"; local models reason real bugs away | Weak. Risk of killing true findings, which a recall metric punishes |
| Fine-tuned verifier or classifier | Qwen3-8B reward model beat Gemini 2.5 Pro at judging validity; ModernBERT actionability +15-20 points | Supported, but needs labeled data (thousands of fixed / not-fixed findings) |
| Triage, risk tiering, docs and rules checks, dedup, JSON repair | Cloudflare (Kimi), field reports | Supported |
| Using the 262k window for bulk context | Open models degrade more than closed with more retrieved context; SWE-PRBench monotonic decline | Counter-indicated. Feed short, targeted context |

No controlled PR-review numbers exist for Qwen3.x 27B dense, gpt-oss-20b/120b, Devstral or Qwen3-Coder. PR-Agent's local-model support was reported broken (silent fallback to OpenAI, issue #2098, Aug 2026, per [Augment's tool roundup](https://www.augmentcode.com/tools/open-source-ai-code-review-tools-worth-trying); not checked directly).

## 5. Practitioners who replaced CodeRabbit with their own pipeline

I verified the Cloudflare post and Anthropic's plugin source directly. The other entries below come from my research sub-agent's reading and are as reported; spot-check before relying on any one number.

- **Repo-owned Codex GitHub Action vs Codex Cloud vs CodeRabbit (assertive profile), two seeded defects.**
  - All three caught both defects on a clean PR. CodeRabbit missed both on a noisy PR that mixed in other bots' changes.
  - The Action is four files: workflow, prompt, a JSON schema (`summary/findings/validation/coverage/uncertainty`), and a publisher that fingerprint-dedupes findings and loads its own code from the base branch.
  - Cost: ~$0.11 / $0.29 / $0.75 per small / medium / large PR. CodeRabbit Pro allows 5 reviews per developer per hour.
  - "A dedicated code review product is not necessarily better because it has a different model." ([sreeni.blog, 2026-07-18](https://sreeni.blog/2026/07/18/ai-code-review-in-ci-codex-cloud-vs-github-actions-vs-coderabbit/))
- **Rate limits drove the switch.** CodeRabbit was dropped because it "is rate-limited on back-to-back auto-run PRs" with 30-55 min cooldowns, and "the flow spends more time waiting on it than it returns in findings"; Claude review became the review of record ([evoila/meho #2601, 2026-07-18](https://github.com/evoila/meho/issues/2601)).
- **claude-code-action replacing CodeRabbit.**
  - Read-only review job emitting JSON; a script makes every GitHub write.
  - A separate autofix workflow verifies findings, fixes them, runs tests, and stops after 3 rounds ([btxbtwn/anteroom #1794, 2026-11](https://github.com/btxbtwn/anteroom/pull/1794)).
  - A similar setup moved CodeRabbit's rules into the prompt, including "requiring a failing input" ([signaldock #202, 2026-10-24](https://github.com/HyeokjaeChoi/signaldock/pull/202)).
- **Codex reviewing Claude-written code for 6 months.**
  - 1,538 review sessions, 1,695 findings, 509 of them P1.
  - Review moved off Claude because each review spawned ~10 agents and hit rate limits.
  - Prompt: danger surfaces, repo footguns, an ignore list, and per-finding file:line, 0-100 confidence, severity, a concrete failure scenario and a fix; findings at 75 or above block the merge.
  - Rules are read from main so a PR cannot weaken its own review.
  - **A ledger of fixed and declined findings carried between rounds ended a 13-round churn of minor findings.** ([dev.to, Dec 1, year likely 2026](https://dev.to/sarbloc/how-i-prompt-codex-to-review-the-code-claude-writes-15j6))
- **Claude Agent SDK reviewer on Haiku 4.5.**
  - Median $0.028 per review over 60 PRs; 11 genuine bugs, 23 valid nits, 6 false positives.
  - Forcing a `submit_review` tool schema that says "line in the NEW file" raised inline-comment placement from ~60% to ~94%.
  - ([dev.to, Jun 2, year not shown](https://dev.to/_7fb6011b57d383122b5a/running-claude-in-ci-a-github-actions-claude-code-sdk-auto-pr-reviewer-that-costs-003-per-jam))
- **Adversarial refuter.** A separate model tries to refute each finding, and only findings it rates real at ≥0.90 are posted. FP rate fell from ~35% to ~6% at ~$0.05/PR, ~90 PRs/week ([dev.to, Jul 3, year not shown](https://dev.to/kirandeepjassalcrypto/ai-code-review-that-engineers-actually-trust-the-pipeline-we-run-on-every-pull-request-21fp)).
- **Claude Code skill filtering CodeRabbit's output on Martian's 50 PRs.** Kept 72 of 77 real bugs, removed 76 of 223 noise comments, F1 35.2 to 40.4 (95% CI +1.9 to +8.3) ([dev.to, Oct 3, likely 2026](https://dev.to/tanayk07/i-made-coderabbits-reviews-a-third-less-noisy-with-an-open-source-claude-code-skill-eho)).
- **In-house 480-PR comparison (consultancy).**
  - Accepted comments: Claude Code 62%, Copilot 71%, CodeRabbit 44%. Genuine bugs: 38% / 44% / 19%.
  - Only ~15% of genuine bugs were flagged by more than one tool ([pegotec, 2026-07-30](https://pegotec.net/ai-assisted-code-review-2026-benchmark-claude-code-copilot-coderabbit/)).
- **Counter-reports.**
  - A 5-person team chose cubic over CodeRabbit, BugBot and Claude Code Review, and found Claude's review "fluffy" ([markmarkoh.com, undated](https://markmarkoh.com/post/picking-an-ai-code-reviewer)).
  - HN on the $15-25 managed price: "very easy to rack up $100+ per pr"; Codex in a self-hosted Action is "basically free" on a subscription; "the only thing that really worked was adverserial review cycles... mechanically enforced"; and "Claude model plans/codes, OpenAI model reviews" ([HN, ~2026-10](https://news.ycombinator.com/item?id=50123907)).
- **Recurring structure in the setups that worked:**
  - review rules read from the base branch
  - an explicit "what NOT to flag" list
  - structured findings with file:line, severity, confidence, and a concrete failing input or scenario
  - a separate refute or verify pass
  - severity gating
  - fingerprint dedup plus a ledger across pushes
  - cross-vendor pairing (one lab writes, another reviews), partly to spread rate limits

None of these is a controlled before/after recall study against CodeRabbit. The local 22-defect bench is already more rigorous than any public migration report I found.

## 6. Design principles, ranked by strength of evidence

Ranked by how well the evidence supports each principle *for finding real bugs* (recall at tolerable noise). Tags:

- **Measured:** controlled or before/after numbers from more than one independent source.
- **Measured (single source / vendor):** numbers exist, but from one source or the vendor itself.
- **Asserted:** stated by credible builders without numbers.

1. **Spend on the model and its reasoning budget first.** *Measured.*
   - CRBugBench: +24 points top-5 recall from a model generation; +21 points from low to max effort.
   - ReviewBench: recall roughly doubles from Low to Max effort on one model.
   - OpenAI: recall falls fastest on agent-written code when the thinking budget shrinks.
   - This is the cheapest lever when the subscription absorbs the cost.
2. **Let the reviewer explore the repo and run probes, with a prompt that rewards finding things.** *Measured, conditional.*
   - For: Bugbot's largest gains; Greptile action rate 35% to 59%; OpenAI repo access plus execution; local bench 26% to 52.5%.
   - Against: off-the-shelf agents with cautious defaults lose recall (AACR-Bench, Claude Code: 42.9 to 10.1). Bugbot had to switch to "aggressive prompts" because its agent was "too cautious".
   - Agency helps only when the prompt pushes for coverage.
3. **Sample more than once, preferably across model families, and union the findings before verifying.** *Measured.*
   - SWR-Bench: 10 samples, F1 +43.7% rel and recall ×2.2.
   - ReviewBench: ensemble recall +13.6%.
   - Zenodo: a second provider took coverage from 33.6% to 57.1%.
   - 85-93% of findings are unique to one tool in two practitioner studies.
   - Union raises recall; majority voting (Bugbot v1) raises precision. Pick per goal.
4. **Give the reviewer the author's intent (PR description, linked issue), and make it check those claims rather than trust them.** *Measured.*
   - ContextCRBench: issue plus PR text +78% rel on quality estimation, +13-15% on localization, more than surrounding code.
   - RovoDev: 1-3 points.
   - CRBugBench: a misleading description fooled every model.
5. **Targeted context, not bulk context.** *Measured.*
   - Data-flow slices of callers and callees: key-bug recall 23.7 to 39.3.
   - Bulk retrieval or long prompts hurt in four studies (SWE-PRBench, AACR-Bench, CodeFuse, ContextCRBench).
   - Inject the known inputs (diff, description, rules) deterministically and let the agent fetch the rest on demand (Augment, CodeRabbit "1:1").
6. **Verify each candidate with a separate pass that must produce evidence, and set its threshold for your goal.** *Measured; mixed sign.*
   - Verifiers reliably raise precision: BitsAI 54.5 to 67.1; Meta 13.5% to 78.2%; RovoDev classifier +15-20; Uber cross-model grader +4.5 F1.
   - They often cut recall: Kuaishou 31.1 to 20.0; Meta 9.25% to 1.2%.
   - LLM self-scores are weak (Greptile "nearly random"; RovoDev LLM judge "minimal").
   - Evidence-based refutation by a different model, or an empirical test, is the strongest form: Refute-or-Promote killed a bug ten reviewers had endorsed. When a fixer agent consumes the findings, a false positive is cheap and a miss is expensive, so filter only refuted findings.
7. **Encode repo rules in short, scoped rules files.** *Measured (single source).* RovoDev: guidelines were the largest prompt component (~5 points). cubic: long stacked rule lists get ignored, so split them across agents. OpenAI: 2-3 rules to start.
8. **Learn from outcomes: fixed vs ignored, upvoted vs downvoted.** *Measured (vendor and industrial).*
   - Greptile address rate 19% to 55%; RovoDev classifier +15-20 points; Bugbot learned rules; Uber category suppression.
   - These gains are in precision and acceptance, not recall.
   - They need a few thousand labeled outcomes to train anything.
9. **Run code or tests to confirm findings.** *Asserted, with qualitative support.*
   - OpenAI (execution helps, figure only); Anthropic Ultrareview reproduces every finding; CodeRabbit verification scripts; CRBugBench links execution to a few extra bugs.
   - The local `codexpr` run reproduced the out-of-range worklet output (1.053) with Node.
   - No controlled recall number exists.
10. **Split into specialist sub-agents by concern.** *Asserted / vendor-measured only.*
    - cubic: -51% FP (vendor). Used by Uber, Qodo, Cloudflare and Anthropic.
    - CRBugBench: generic multi-agent buys only +2.8% at 3.7x cost.
    - No controlled ablation isolates specialisation itself.
11. **Fine-tune on your own review data.** *Measured, but org-scale only.*
    - GPT-5-Codex: 4.4% vs 13.7% incorrect comments. Fine-tuned 8B validity judge beats Gemini 2.5 Pro. BitsAI-CR, Meta CQS.
    - Out of reach for one person except a small classifier once outcome labels accumulate.
12. **Severity triage, dedup, incremental re-review, and a findings ledger across rounds.** *Asserted (universal practice), anecdotal numbers.* Codex posts only P0/P1 on GitHub; a ledger ended a 13-round churn (practitioner). These shape noise and loop convergence, not recall.

**Not supported by the evidence:**

- Whole-repo stuffing as a substitute for retrieval.
- A local 27B model as the reviewer of record.
- An untuned small LLM as the false-positive gate.
- Vendor single-benchmark rankings as proof of "best reviewer".

## 7. What this suggests for `sol-loop` / `review-loop`

These are inferences from the evidence above. They have not been tested on the local bench.

- The agentic `codexpr` run (52.5%) already beats CodeRabbit round 1 (42%) on recall. Per principles 1-3, the next gains most likely come from:
  - maximum reasoning effort;
  - at least two independent agentic reviews from different families (for example `codex exec` on Sol plus a Claude agentic review), unioned;
  - one evidence-requiring verify pass that drops only findings it can refute with code or a probe.
- Each of these can be scored on the existing 22-defect bench, one variable at a time.
- Prompts should push for coverage, which the precision-tuned templates do not:
  - Codex's rubric demands that affected code be "provably affected", and Anthropic's plugin excludes "issues that depend on specific inputs or state". Both suppress cross-file and stateful defects, the class where diff-only review lost on the bench.
  - Bugbot's "aggressive prompts" and the Codex rubric's "Do not stop at the first qualifying finding" point the other way.
- Hand the PR body to every reviewer as claims to verify, not as truth (CRBugBench).
- Keep a findings ledger across loop rounds (fixed / declined with reason) so the loop converges.
- Log, per finding, whether it was fixed. That is the outcome data that principle 8 and any later local classifier (section 4) need.
- The local 27B: at most an extra sample in the union, or a triage/dedup worker. Test it as a union member on the bench before giving it any gating role.
